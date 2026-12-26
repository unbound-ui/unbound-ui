use std::collections::{HashMap, VecDeque};

use crate::transfer::{AssetError, AssetId};

pub const BC7_BLOCK_DIM: u32 = 4;

pub const BC7_BLOCK_BYTES: usize = 16;

pub const BC7_ATLAS_PAGE_SIZE: u32 = 2048;

pub const BC7_ATLAS_PAGE_BYTES: u64 = (BC7_ATLAS_PAGE_SIZE as u64) * (BC7_ATLAS_PAGE_SIZE as u64);

pub const DEFAULT_COMPRESSED_ATLAS_THRESHOLD: u32 = 512;

pub const DEFAULT_COLUMN_WIDTHS: [u32; 5] = [64, 128, 256, 512, 1024];

const MAX_COALESCE_PASSES: usize = 16;

pub const BC7_MODE6_TRANSPARENT_BLACK_BLOCK: [u8; 16] =
    [0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

const DEFAULT_MAX_UPLOADS_PER_FRAME: usize = 16;

const DEFAULT_MAX_BYTES_PER_FRAME: usize = 2 * 1024 * 1024;

const DEFAULT_UPLOAD_QUEUE_CAPACITY: usize = 4096;

const BC7_WEIGHTS4: [u16; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CompressedPixelFormat {
    Bc7Unorm,
}

impl CompressedPixelFormat {
    #[must_use]
    pub const fn block_dim(self) -> u32 {
        match self {
            Self::Bc7Unorm => BC7_BLOCK_DIM,
        }
    }

    #[must_use]
    pub const fn block_bytes(self) -> usize {
        match self {
            Self::Bc7Unorm => BC7_BLOCK_BYTES,
        }
    }

    #[must_use]
    pub fn expected_byte_len(self, width: u32, height: u32) -> Option<usize> {
        let dim = self.block_dim();
        if width == 0 || height == 0 || width % dim != 0 || height % dim != 0 {
            return None;
        }
        let blocks_x = usize::try_from(width / dim).ok()?;
        let blocks_y = usize::try_from(height / dim).ok()?;
        blocks_x
            .checked_mul(blocks_y)?
            .checked_mul(self.block_bytes())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompressedTextureError {
    ZeroDimension {
        width: u32,
        height: u32,
    },
    UnalignedDimension {
        width: u32,
        height: u32,
        block_dim: u32,
    },
    ByteLengthMismatch {
        expected: usize,
        actual: usize,
        width: u32,
        height: u32,
    },
    InvalidRegion {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        page_size: u32,
    },
}

impl core::fmt::Display for CompressedTextureError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ZeroDimension { width, height } => {
                write!(
                    f,
                    "compressed texture dimensions must be non-zero, got {width}x{height}"
                )
            }
            Self::UnalignedDimension {
                width,
                height,
                block_dim,
            } => {
                write!(
                    f,
                    "compressed texture dimensions {width}x{height} are not aligned to {block_dim}x{block_dim} blocks"
                )
            }
            Self::ByteLengthMismatch {
                expected,
                actual,
                width,
                height,
            } => {
                write!(
                    f,
                    "compressed texture byte length mismatch for {width}x{height}: expected {expected} bytes, got {actual}"
                )
            }
            Self::InvalidRegion {
                x,
                y,
                width,
                height,
                page_size,
            } => {
                write!(
                    f,
                    "invalid atlas region ({x}, {y}, {width}x{height}) for page size {page_size}"
                )
            }
        }
    }
}

impl std::error::Error for CompressedTextureError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompressedTexturePayload {
    format: CompressedPixelFormat,
    width: u32,
    height: u32,
    logical_width: u32,
    logical_height: u32,
    pre_rotated_cw90: bool,
    debug_label: Option<String>,
    bytes: Vec<u8>,
}

impl CompressedTexturePayload {
    pub fn new(
        format: CompressedPixelFormat,
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    ) -> Result<Self, CompressedTextureError> {
        if width == 0 || height == 0 {
            return Err(CompressedTextureError::ZeroDimension { width, height });
        }
        let block_dim = format.block_dim();
        if width % block_dim != 0 || height % block_dim != 0 {
            return Err(CompressedTextureError::UnalignedDimension {
                width,
                height,
                block_dim,
            });
        }
        let Some(expected) = format.expected_byte_len(width, height) else {
            return Err(CompressedTextureError::ByteLengthMismatch {
                expected: usize::MAX,
                actual: bytes.len(),
                width,
                height,
            });
        };
        if bytes.len() != expected {
            return Err(CompressedTextureError::ByteLengthMismatch {
                expected,
                actual: bytes.len(),
                width,
                height,
            });
        }
        Ok(Self {
            format,
            width,
            height,
            logical_width: width,
            logical_height: height,
            pre_rotated_cw90: false,
            debug_label: None,
            bytes,
        })
    }

    #[must_use]
    pub const fn with_pre_rotated_cw90(mut self, pre_rotated: bool) -> Self {
        self.pre_rotated_cw90 = pre_rotated;
        if pre_rotated && self.logical_width == self.width && self.logical_height == self.height {
            self.logical_width = self.height;
            self.logical_height = self.width;
        }
        self
    }

    #[must_use]
    pub const fn with_logical_size(mut self, logical_width: u32, logical_height: u32) -> Self {
        if logical_width > 0 && logical_height > 0 {
            self.logical_width = logical_width;
            self.logical_height = logical_height;
        }
        self
    }

    #[must_use]
    pub const fn pre_rotated_cw90(&self) -> bool {
        self.pre_rotated_cw90
    }

    #[must_use]
    pub const fn logical_width(&self) -> u32 {
        self.logical_width
    }

    #[must_use]
    pub const fn logical_height(&self) -> u32 {
        self.logical_height
    }

    #[must_use]
    pub const fn stored_content_size(&self) -> (u32, u32) {
        let (cw, ch) = if self.pre_rotated_cw90 {
            (self.logical_height, self.logical_width)
        } else {
            (self.logical_width, self.logical_height)
        };
        let clamped_w = if cw > 0 && cw <= self.width {
            cw
        } else {
            self.width
        };
        let clamped_h = if ch > 0 && ch <= self.height {
            ch
        } else {
            self.height
        };
        (clamped_w, clamped_h)
    }

    pub fn bc7_unorm(
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    ) -> Result<Self, CompressedTextureError> {
        Self::new(CompressedPixelFormat::Bc7Unorm, width, height, bytes)
    }

    #[must_use]
    pub const fn format(&self) -> CompressedPixelFormat {
        self.format
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    #[must_use]
    pub fn with_debug_label(mut self, label: impl Into<String>) -> Self {
        let label = label.into();
        if !label.is_empty() {
            self.debug_label = Some(label);
        }
        self
    }

    #[must_use]
    pub fn debug_label(&self) -> Option<&str> {
        self.debug_label.as_deref()
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        self.bytes.len() as u64
    }
}

#[must_use]
pub fn bc7_solid_mode6_block(r: u8, g: u8, b: u8, a: u8) -> [u8; 16] {
    let r7 = u128::from(r >> 1);
    let g7 = u128::from(g >> 1);
    let b7 = u128::from(b >> 1);
    let a7 = u128::from(a >> 1);

    let lsb_ones = (r & 1) + (g & 1) + (b & 1) + (a & 1);
    let p = u128::from(lsb_ones >= 2);

    let bits: u128 = (1u128 << 6)
        | (r7 << 7)
        | (r7 << 14)
        | (g7 << 21)
        | (g7 << 28)
        | (b7 << 35)
        | (b7 << 42)
        | (a7 << 49)
        | (a7 << 56)
        | (p << 63)
        | (p << 64);

    bits.to_le_bytes()
}

#[must_use]
pub fn decode_bc7_to_rgba8_fallback(payload: &CompressedTexturePayload) -> Vec<u8> {
    let width = payload.width() as usize;
    let height = payload.height() as usize;
    let blocks_x = width / (BC7_BLOCK_DIM as usize);
    let blocks_y = height / (BC7_BLOCK_DIM as usize);
    let Some(rgba_len) = width.checked_mul(height).and_then(|n| n.checked_mul(4)) else {
        return Vec::new();
    };
    let mut rgba = vec![0u8; rgba_len];

    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            let block_idx = by * blocks_x + bx;
            let offset = block_idx * BC7_BLOCK_BYTES;
            let mut block = [0u8; BC7_BLOCK_BYTES];
            block.copy_from_slice(&payload.bytes()[offset..offset + BC7_BLOCK_BYTES]);
            let pixels = decode_bc7_block_rgba8(block);

            for py in 0..4usize {
                for px in 0..4usize {
                    let dst_x = bx * 4 + px;
                    let dst_y = by * 4 + py;
                    let dst_offset = (dst_y * width + dst_x) * 4;
                    rgba[dst_offset..dst_offset + 4].copy_from_slice(&pixels[py * 4 + px]);
                }
            }
        }
    }

    rgba
}

fn decode_bc7_block_rgba8(block: [u8; 16]) -> [[u8; 4]; 16] {
    let bits = u128::from_le_bytes(block);
    let mode = bits.trailing_zeros();

    if mode == 6 {
        let r0 = ((bits >> 7) & 0x7F) as u8;
        let r1 = ((bits >> 14) & 0x7F) as u8;
        let g0 = ((bits >> 21) & 0x7F) as u8;
        let g1 = ((bits >> 28) & 0x7F) as u8;
        let b0 = ((bits >> 35) & 0x7F) as u8;
        let b1 = ((bits >> 42) & 0x7F) as u8;
        let a0 = ((bits >> 49) & 0x7F) as u8;
        let a1 = ((bits >> 56) & 0x7F) as u8;
        let p0 = ((bits >> 63) & 1) as u8;
        let p1 = ((bits >> 64) & 1) as u8;

        let ep0 = [
            (r0 << 1) | p0,
            (g0 << 1) | p0,
            (b0 << 1) | p0,
            (a0 << 1) | p0,
        ];
        let ep1 = [
            (r1 << 1) | p1,
            (g1 << 1) | p1,
            (b1 << 1) | p1,
            (a1 << 1) | p1,
        ];

        let mut out = [[0u8; 4]; 16];
        for (i, pixel) in out.iter_mut().enumerate() {
            let idx = if i == 0 {
                ((bits >> 65) & 0x7) as usize
            } else {
                ((bits >> (68 + (i - 1) * 4)) & 0xF) as usize
            };
            let w = BC7_WEIGHTS4[idx];
            for ch in 0..4 {
                let interpolated =
                    ((64 - w) * u16::from(ep0[ch]) + w * u16::from(ep1[ch]) + 32) >> 6;
                pixel[ch] = interpolated as u8;
            }
        }
        return out;
    }

    if mode >= 8 {
        return [[0, 0, 0, 0]; 16];
    }

    let r = block[1] ^ block[5];
    let g = block[2] ^ block[6];
    let b = block[3] ^ block[7];
    [[r, g, b, 0xFF]; 16]
}

#[must_use]
pub const fn align_up_bc7_block(dim: u32) -> u32 {
    if dim == 0 {
        0
    } else {
        dim.div_ceil(BC7_BLOCK_DIM).saturating_mul(BC7_BLOCK_DIM)
    }
}

pub fn pad_rgba8_edge_replicate_for_bc7(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<(u32, u32, Vec<u8>), CompressedTextureError> {
    if width == 0 || height == 0 {
        return Err(CompressedTextureError::ZeroDimension { width, height });
    }
    let width_usize =
        usize::try_from(width).map_err(|_| CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        })?;
    let height_usize =
        usize::try_from(height).map_err(|_| CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        })?;
    let expected = width_usize
        .checked_mul(height_usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        })?;
    if rgba.len() != expected {
        return Err(CompressedTextureError::ByteLengthMismatch {
            expected,
            actual: rgba.len(),
            width,
            height,
        });
    }

    let aligned_width = align_up_bc7_block(width);
    let aligned_height = align_up_bc7_block(height);
    if aligned_width == width && aligned_height == height {
        return Ok((width, height, rgba.to_vec()));
    }

    let aligned_w_usize =
        usize::try_from(aligned_width).map_err(|_| CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        })?;
    let aligned_h_usize = usize::try_from(aligned_height).map_err(|_| {
        CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        }
    })?;
    let out_len = aligned_w_usize
        .checked_mul(aligned_h_usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        })?;

    let mut out = vec![0u8; out_len];
    let src_row_bytes = width_usize * 4;
    let dst_row_bytes = aligned_w_usize * 4;

    for y in 0..height_usize {
        let src_start = y * src_row_bytes;
        let dst_start = y * dst_row_bytes;
        let src_row = &rgba[src_start..src_start + src_row_bytes];
        out[dst_start..dst_start + src_row_bytes].copy_from_slice(src_row);
        let right_edge_pixel = &src_row[src_row_bytes - 4..src_row_bytes];
        for x in width_usize..aligned_w_usize {
            let px_off = dst_start + x * 4;
            out[px_off..px_off + 4].copy_from_slice(right_edge_pixel);
        }
    }

    let last_valid_row_start = (height_usize - 1) * dst_row_bytes;
    let last_valid_row_end = last_valid_row_start + dst_row_bytes;
    for y in height_usize..aligned_h_usize {
        let dst_start = y * dst_row_bytes;
        out.copy_within(last_valid_row_start..last_valid_row_end, dst_start);
    }

    Ok((aligned_width, aligned_height, out))
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CompressedTextureRoute {
    AtlasPage,
    ExternalStandalone,
}

#[must_use]
pub const fn route_compressed_texture(
    width: u32,
    height: u32,
    threshold: u32,
) -> CompressedTextureRoute {
    if width <= threshold && height <= threshold {
        CompressedTextureRoute::AtlasPage
    } else {
        CompressedTextureRoute::ExternalStandalone
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AtlasPageId(pub u32);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum AtlasPlacement {
    Column { width: u32 },
    Row { height: u32 },
    Guillotine,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtlasAllocation {
    pub page: AtlasPageId,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub page_size: u32,
    placement: AtlasPlacement,
}

impl AtlasAllocation {
    #[must_use]
    pub fn uv_bounds(&self) -> [f32; 4] {
        if self.page_size == 0 {
            return [0.0, 0.0, 0.0, 0.0];
        }
        let inv = 1.0 / (self.page_size as f32);
        [
            self.x as f32 * inv,
            self.y as f32 * inv,
            self.x.saturating_add(self.width) as f32 * inv,
            self.y.saturating_add(self.height) as f32 * inv,
        ]
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Span1D {
    offset: u32,
    len: u32,
}

#[derive(Clone, Debug)]
struct AtlasColumn {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    tier_idx: usize,
    free_spans: Vec<Span1D>,
    max_free_span: u32,
}

impl AtlasColumn {
    fn recompute_max_free_span(&mut self) {
        self.max_free_span = self.free_spans.iter().map(|s| s.len).max().unwrap_or(0);
    }

    const fn as_rect(&self) -> FreeRect {
        FreeRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    fn is_empty(&self) -> bool {
        self.free_spans.len() == 1
            && self.free_spans[0].offset == self.y
            && self.free_spans[0].len == self.height
    }
}

#[derive(Clone, Debug)]
struct AtlasRow {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    tier_idx: usize,
    free_spans: Vec<Span1D>,
    max_free_span: u32,
}

impl AtlasRow {
    fn recompute_max_free_span(&mut self) {
        self.max_free_span = self.free_spans.iter().map(|s| s.len).max().unwrap_or(0);
    }

    const fn as_rect(&self) -> FreeRect {
        FreeRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    fn is_empty(&self) -> bool {
        self.free_spans.len() == 1
            && self.free_spans[0].offset == self.x
            && self.free_spans[0].len == self.width
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FreeRect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl FreeRect {
    const fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.height
            && other.y < self.y + self.height
    }

    const fn area(self) -> u64 {
        (self.width as u64) * (self.height as u64)
    }
}

const fn try_merge_shared_edge(a: FreeRect, b: FreeRect) -> Option<FreeRect> {
    if a.y == b.y && a.height == b.height {
        if a.x + a.width == b.x {
            return Some(FreeRect {
                x: a.x,
                y: a.y,
                width: a.width + b.width,
                height: a.height,
            });
        }
        if b.x + b.width == a.x {
            return Some(FreeRect {
                x: b.x,
                y: a.y,
                width: a.width + b.width,
                height: a.height,
            });
        }
    } else if a.x == b.x && a.width == b.width {
        if a.y + a.height == b.y {
            return Some(FreeRect {
                x: a.x,
                y: a.y,
                width: a.width,
                height: a.height + b.height,
            });
        }
        if b.y + b.height == a.y {
            return Some(FreeRect {
                x: a.x,
                y: b.y,
                width: a.width,
                height: a.height + b.height,
            });
        }
    }
    None
}

fn coalesce_free_rect_frontier(free_rects: &mut Vec<FreeRect>, mut current: FreeRect) {
    for _ in 0..MAX_COALESCE_PASSES {
        let mut merged = None;
        for (idx, candidate) in free_rects.iter().enumerate() {
            if let Some(combined) = try_merge_shared_edge(current, *candidate) {
                merged = Some((idx, combined));
                break;
            }
        }
        if let Some((idx, combined)) = merged {
            free_rects.swap_remove(idx);
            current = combined;
        } else {
            break;
        }
    }
    free_rects.push(current);
}

fn free_span_1d(spans: &mut Vec<Span1D>, offset: u32, len: u32) -> bool {
    let Some(end) = offset.checked_add(len) else {
        return false;
    };
    let idx = spans.partition_point(|span| span.offset < offset);
    if idx > 0 {
        let prev = spans[idx - 1];
        if prev.offset + prev.len > offset {
            return false;
        }
    }
    if idx < spans.len() {
        let next = spans[idx];
        if end > next.offset {
            return false;
        }
    }

    let merge_prev = idx > 0 && spans[idx - 1].offset + spans[idx - 1].len == offset;
    let merge_next = idx < spans.len() && end == spans[idx].offset;

    match (merge_prev, merge_next) {
        (true, true) => {
            let next_len = spans[idx].len;
            spans[idx - 1].len += len + next_len;
            spans.remove(idx);
        }
        (true, false) => {
            spans[idx - 1].len += len;
        }
        (false, true) => {
            spans[idx].offset = offset;
            spans[idx].len += len;
        }
        (false, false) => {
            spans.insert(idx, Span1D { offset, len });
        }
    }
    true
}

fn guillotine_split_sas(
    free_rects: &mut Vec<FreeRect>,
    rect_idx: usize,
    width: u32,
    height: u32,
    page_size: u32,
    min_tier: Option<u32>,
) -> (u32, u32) {
    let rect = free_rects.swap_remove(rect_idx);
    let rem_w = rect.width - width;
    let rem_h = rect.height - height;
    if rem_w == 0 && rem_h == 0 {
        return (rect.x, rect.y);
    }
    if rem_w == 0 {
        free_rects.push(FreeRect {
            x: rect.x,
            y: rect.y + height,
            width: rect.width,
            height: rem_h,
        });
    } else if rem_h == 0 {
        free_rects.push(FreeRect {
            x: rect.x + width,
            y: rect.y,
            width: rem_w,
            height: rect.height,
        });
    } else {
        let protect_full_height_strip = rect.y == 0
            && rect.height == page_size
            && min_tier.is_some_and(|min_col| rem_w >= min_col);
        let protect_full_width_strip = !protect_full_height_strip
            && rect.x == 0
            && rect.width == page_size
            && min_tier.is_some_and(|min_row| rem_h >= min_row);
        if protect_full_height_strip || (!protect_full_width_strip && rem_w > rem_h) {
            free_rects.push(FreeRect {
                x: rect.x + width,
                y: rect.y,
                width: rem_w,
                height: rect.height,
            });
            free_rects.push(FreeRect {
                x: rect.x,
                y: rect.y + height,
                width,
                height: rem_h,
            });
        } else {
            free_rects.push(FreeRect {
                x: rect.x + width,
                y: rect.y,
                width: rem_w,
                height,
            });
            free_rects.push(FreeRect {
                x: rect.x,
                y: rect.y + height,
                width: rect.width,
                height: rem_h,
            });
        }
    }
    (rect.x, rect.y)
}

#[derive(Clone, Debug, Default)]
struct PageBitmap {
    words: Vec<u64>,
}

impl PageBitmap {
    fn set(&mut self, index: usize) {
        let word_idx = index / 64;
        let bit = index % 64;
        if word_idx >= self.words.len() {
            self.words.resize(word_idx + 1, 0);
        }
        self.words[word_idx] |= 1u64 << bit;
    }

    fn clear(&mut self, index: usize) {
        let word_idx = index / 64;
        if let Some(word) = self.words.get_mut(word_idx) {
            *word &= !(1u64 << (index % 64));
        }
    }

    fn set_bool(&mut self, index: usize, value: bool) {
        if value {
            self.set(index);
        } else {
            self.clear(index);
        }
    }

    fn clear_all(&mut self) {
        self.words.clear();
    }

    fn word_at(&self, word_idx: usize) -> u64 {
        self.words.get(word_idx).copied().unwrap_or(0)
    }

    fn first_set(&self) -> Option<usize> {
        for (word_idx, &word) in self.words.iter().enumerate() {
            if word != 0 {
                return Some(word_idx * 64 + word.trailing_zeros() as usize);
            }
        }
        None
    }
}

#[derive(Clone, Debug)]
struct PageAvailabilityHint {
    max_col_span_by_tier: Vec<u32>,
    max_row_span_by_tier: Vec<u32>,
    max_free_rect_area: u64,
    max_free_rect_w: u32,
    max_free_rect_h: u32,
}

impl PageAvailabilityHint {
    fn new_empty(tier_count: usize, page_size: u32) -> Self {
        Self {
            max_col_span_by_tier: vec![0; tier_count],
            max_row_span_by_tier: vec![0; tier_count],
            max_free_rect_area: (page_size as u64) * (page_size as u64),
            max_free_rect_w: page_size,
            max_free_rect_h: page_size,
        }
    }

    fn reset_empty(&mut self, page_size: u32) {
        self.max_col_span_by_tier.fill(0);
        self.max_row_span_by_tier.fill(0);
        self.max_free_rect_area = (page_size as u64) * (page_size as u64);
        self.max_free_rect_w = page_size;
        self.max_free_rect_h = page_size;
    }

    fn can_fit_free_rect(&self, width: u32, height: u32, req_area: u64) -> bool {
        self.max_free_rect_area >= req_area
            && self.max_free_rect_w >= width
            && self.max_free_rect_h >= height
    }
}

#[derive(Clone, Debug)]
struct AtlasPage {
    id: AtlasPageId,
    active_count: usize,
    columns: Vec<AtlasColumn>,
    rows: Vec<AtlasRow>,
    free_rects: Vec<FreeRect>,
    hint: PageAvailabilityHint,
}

impl AtlasPage {
    fn new_empty(id: AtlasPageId, page_size: u32, tier_count: usize) -> Self {
        Self {
            id,
            active_count: 0,
            columns: Vec::new(),
            rows: Vec::new(),
            free_rects: vec![FreeRect {
                x: 0,
                y: 0,
                width: page_size,
                height: page_size,
            }],
            hint: PageAvailabilityHint::new_empty(tier_count, page_size),
        }
    }

    fn reset_empty(&mut self, page_size: u32) {
        self.columns.clear();
        self.rows.clear();
        self.free_rects.clear();
        self.free_rects.push(FreeRect {
            x: 0,
            y: 0,
            width: page_size,
            height: page_size,
        });
        self.hint.reset_empty(page_size);
    }

    fn refresh_col_tier_hint(&mut self, tier_idx: usize) {
        let max_span = self
            .columns
            .iter()
            .filter(|c| c.tier_idx == tier_idx)
            .map(|c| c.max_free_span)
            .max()
            .unwrap_or(0);
        if let Some(slot) = self.hint.max_col_span_by_tier.get_mut(tier_idx) {
            *slot = max_span;
        }
    }

    fn refresh_row_tier_hint(&mut self, tier_idx: usize) {
        let max_span = self
            .rows
            .iter()
            .filter(|r| r.tier_idx == tier_idx)
            .map(|r| r.max_free_span)
            .max()
            .unwrap_or(0);
        if let Some(slot) = self.hint.max_row_span_by_tier.get_mut(tier_idx) {
            *slot = max_span;
        }
    }

    fn refresh_free_rect_hint(&mut self) {
        let mut max_area = 0u64;
        let mut max_w = 0u32;
        let mut max_h = 0u32;
        for rect in &self.free_rects {
            max_area = max_area.max(rect.area());
            max_w = max_w.max(rect.width);
            max_h = max_h.max(rect.height);
        }
        self.hint.max_free_rect_area = max_area;
        self.hint.max_free_rect_w = max_w;
        self.hint.max_free_rect_h = max_h;
    }
}

#[derive(Clone, Debug)]
pub struct HybridMultiPageAtlasAllocator {
    page_size: u32,
    column_widths: Vec<u32>,
    next_page_id: u32,
    pages: Vec<AtlasPage>,
    empty_pages_bitmap: PageBitmap,
    col_tier_ready: Vec<PageBitmap>,
    row_tier_ready: Vec<PageBitmap>,
    free_rect_ready: PageBitmap,
}

impl Default for HybridMultiPageAtlasAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl HybridMultiPageAtlasAllocator {
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(BC7_ATLAS_PAGE_SIZE, DEFAULT_COLUMN_WIDTHS.to_vec())
    }

    #[must_use]
    pub fn with_config(page_size: u32, column_widths: Vec<u32>) -> Self {
        let mut normalized: Vec<u32> = column_widths
            .into_iter()
            .filter(|&w| w > 0 && w % BC7_BLOCK_DIM == 0 && w <= page_size)
            .collect();
        normalized.sort_unstable();
        normalized.dedup();
        let tier_count = normalized.len();
        Self {
            page_size,
            column_widths: normalized,
            next_page_id: 0,
            pages: Vec::new(),
            empty_pages_bitmap: PageBitmap::default(),
            col_tier_ready: vec![PageBitmap::default(); tier_count],
            row_tier_ready: vec![PageBitmap::default(); tier_count],
            free_rect_ready: PageBitmap::default(),
        }
    }

    fn sync_page_bitmaps(&mut self, page_idx: usize) {
        let Some(page) = self.pages.get(page_idx) else {
            return;
        };
        let is_active = page.active_count > 0;
        self.empty_pages_bitmap.set_bool(page_idx, !is_active);
        self.free_rect_ready
            .set_bool(page_idx, is_active && page.hint.max_free_rect_area > 0);
        for (tier_idx, bitmap) in self.col_tier_ready.iter_mut().enumerate() {
            let ready = is_active
                && page
                    .hint
                    .max_col_span_by_tier
                    .get(tier_idx)
                    .copied()
                    .unwrap_or(0)
                    > 0;
            bitmap.set_bool(page_idx, ready);
        }
        for (tier_idx, bitmap) in self.row_tier_ready.iter_mut().enumerate() {
            let ready = is_active
                && page
                    .hint
                    .max_row_span_by_tier
                    .get(tier_idx)
                    .copied()
                    .unwrap_or(0)
                    > 0;
            bitmap.set_bool(page_idx, ready);
        }
    }

    fn rebuild_page_bitmaps(&mut self) {
        self.empty_pages_bitmap.clear_all();
        self.free_rect_ready.clear_all();
        for bitmap in &mut self.col_tier_ready {
            bitmap.clear_all();
        }
        for bitmap in &mut self.row_tier_ready {
            bitmap.clear_all();
        }
        for page_idx in 0..self.pages.len() {
            self.sync_page_bitmaps(page_idx);
        }
    }

    pub fn allocate(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<(AtlasAllocation, bool), CompressedTextureError> {
        if width == 0 || height == 0 {
            return Err(CompressedTextureError::ZeroDimension { width, height });
        }
        if width % BC7_BLOCK_DIM != 0 || height % BC7_BLOCK_DIM != 0 {
            return Err(CompressedTextureError::UnalignedDimension {
                width,
                height,
                block_dim: BC7_BLOCK_DIM,
            });
        }
        if self.page_size == 0 || width > self.page_size || height > self.page_size {
            return Err(CompressedTextureError::InvalidRegion {
                x: 0,
                y: 0,
                width,
                height,
                page_size: self.page_size,
            });
        }

        let col_tier = self.column_widths.binary_search(&width).ok();
        let row_tier = self.column_widths.binary_search(&height).ok();
        let req_area = u64::from(width) * u64::from(height);
        let word_count = self.pages.len().div_ceil(64);

        for word_idx in 0..word_count {
            let mut candidate_word = self.free_rect_ready.word_at(word_idx);
            if let Some(ct) = col_tier {
                candidate_word |= self.col_tier_ready[ct].word_at(word_idx);
            }
            if let Some(rt) = row_tier {
                candidate_word |= self.row_tier_ready[rt].word_at(word_idx);
            }
            while candidate_word != 0 {
                let bit = candidate_word.trailing_zeros() as usize;
                candidate_word &= candidate_word - 1;
                let page_idx = word_idx * 64 + bit;
                if page_idx >= self.pages.len() {
                    break;
                }
                let hint = &self.pages[page_idx].hint;
                let can_col = col_tier.is_some_and(|t| hint.max_col_span_by_tier[t] >= height);
                let can_row = row_tier.is_some_and(|t| hint.max_row_span_by_tier[t] >= width);
                let can_free = hint.can_fit_free_rect(width, height, req_area);
                if !can_col && !can_row && !can_free {
                    continue;
                }
                if let Some(alloc) = self.try_allocate_in_page_index(
                    page_idx, width, height, col_tier, row_tier, req_area,
                ) {
                    return Ok((alloc, false));
                }
            }
        }

        if let Some(empty_idx) = self.empty_pages_bitmap.first_set()
            && empty_idx < self.pages.len()
            && let Some(alloc) = self
                .try_allocate_in_page_index(empty_idx, width, height, col_tier, row_tier, req_area)
        {
            return Ok((alloc, false));
        }

        let page_id = AtlasPageId(self.next_page_id);
        self.next_page_id += 1;
        let new_idx = self.pages.len();
        self.pages.push(AtlasPage::new_empty(
            page_id,
            self.page_size,
            self.column_widths.len(),
        ));
        self.sync_page_bitmaps(new_idx);
        if let Some(alloc) =
            self.try_allocate_in_page_index(new_idx, width, height, col_tier, row_tier, req_area)
        {
            return Ok((alloc, true));
        }

        self.pages.pop();
        self.rebuild_page_bitmaps();
        Err(CompressedTextureError::InvalidRegion {
            x: 0,
            y: 0,
            width,
            height,
            page_size: self.page_size,
        })
    }

    fn try_allocate_in_page_index(
        &mut self,
        page_idx: usize,
        width: u32,
        height: u32,
        col_tier: Option<usize>,
        row_tier: Option<usize>,
        req_area: u64,
    ) -> Option<AtlasAllocation> {
        let page_size = self.page_size;
        let min_tier = self.column_widths.first().copied();
        let page = self.pages.get_mut(page_idx)?;

        let mut best_col: Option<(usize, usize, u32)> = None;
        if let Some(ct) = col_tier
            && page.hint.max_col_span_by_tier[ct] >= height
        {
            for (col_idx, col) in page.columns.iter().enumerate() {
                if col.tier_idx != ct || col.max_free_span < height {
                    continue;
                }
                for (span_idx, span) in col.free_spans.iter().enumerate() {
                    if span.len < height {
                        continue;
                    }
                    let waste = span.len - height;
                    if best_col.is_none_or(|(_, _, best_waste)| waste < best_waste) {
                        best_col = Some((col_idx, span_idx, waste));
                        if waste == 0 {
                            break;
                        }
                    }
                }
                if best_col.is_some_and(|(_, _, w)| w == 0) {
                    break;
                }
            }
        }

        let mut best_row: Option<(usize, usize, u32)> = None;
        if let Some(rt) = row_tier
            && page.hint.max_row_span_by_tier[rt] >= width
        {
            for (row_idx, row) in page.rows.iter().enumerate() {
                if row.tier_idx != rt || row.max_free_span < width {
                    continue;
                }
                for (span_idx, span) in row.free_spans.iter().enumerate() {
                    if span.len < width {
                        continue;
                    }
                    let waste = span.len - width;
                    if best_row.is_none_or(|(_, _, best_waste)| waste < best_waste) {
                        best_row = Some((row_idx, span_idx, waste));
                        if waste == 0 {
                            break;
                        }
                    }
                }
                if best_row.is_some_and(|(_, _, w)| w == 0) {
                    break;
                }
            }
        }

        let prefer_existing_row = match (best_col, best_row) {
            (None, Some(_)) => true,
            (Some((_, _, cw)), Some((_, _, rw))) => rw < cw || (rw == cw && height < width),
            _ => false,
        };

        if prefer_existing_row && let Some((row_idx, span_idx, _)) = best_row {
            let row = &mut page.rows[row_idx];
            let span = row.free_spans[span_idx];
            let alloc_x = span.offset;
            let alloc_y = row.y;
            let rt = row.tier_idx;
            if span.len == width {
                row.free_spans.remove(span_idx);
            } else {
                row.free_spans[span_idx] = Span1D {
                    offset: span.offset + width,
                    len: span.len - width,
                };
            }
            row.recompute_max_free_span();
            page.active_count += 1;
            page.refresh_row_tier_hint(rt);
            let page_id = page.id;
            self.sync_page_bitmaps(page_idx);
            return Some(AtlasAllocation {
                page: page_id,
                x: alloc_x,
                y: alloc_y,
                width,
                height,
                page_size,
                placement: AtlasPlacement::Row { height },
            });
        }

        if let Some((col_idx, span_idx, _)) = best_col {
            let col = &mut page.columns[col_idx];
            let span = col.free_spans[span_idx];
            let alloc_x = col.x;
            let alloc_y = span.offset;
            let ct = col.tier_idx;
            if span.len == height {
                col.free_spans.remove(span_idx);
            } else {
                col.free_spans[span_idx] = Span1D {
                    offset: span.offset + height,
                    len: span.len - height,
                };
            }
            col.recompute_max_free_span();
            page.active_count += 1;
            page.refresh_col_tier_hint(ct);
            let page_id = page.id;
            self.sync_page_bitmaps(page_idx);
            return Some(AtlasAllocation {
                page: page_id,
                x: alloc_x,
                y: alloc_y,
                width,
                height,
                page_size,
                placement: AtlasPlacement::Column { width },
            });
        }

        if !page.hint.can_fit_free_rect(width, height, req_area) {
            return None;
        }

        let min_other = min_tier.unwrap_or(BC7_BLOCK_DIM);
        let mut best_new_col: Option<(usize, bool, u32, u32)> = None;
        if col_tier.is_some() {
            for (rect_idx, rect) in page.free_rects.iter().enumerate() {
                if rect.width < width || rect.height < height {
                    continue;
                }
                let full_height = rect.y == 0 && rect.height == page_size;
                if !full_height && rect.height < height.saturating_add(min_other) {
                    continue;
                }
                let waste_w = rect.width - width;
                let better = best_new_col.is_none_or(|(_, bf, bh, bw)| {
                    (full_height, rect.height, core::cmp::Reverse(waste_w))
                        > (bf, bh, core::cmp::Reverse(bw))
                });
                if better {
                    best_new_col = Some((rect_idx, full_height, rect.height, waste_w));
                }
            }
        }

        let mut best_new_row: Option<(usize, bool, u32, u32)> = None;
        if row_tier.is_some() {
            for (rect_idx, rect) in page.free_rects.iter().enumerate() {
                if rect.height < height || rect.width < width {
                    continue;
                }
                let full_width = rect.x == 0 && rect.width == page_size;
                if !full_width && rect.width < width.saturating_add(min_other) {
                    continue;
                }
                let waste_h = rect.height - height;
                let better = best_new_row.is_none_or(|(_, bf, bw, bh)| {
                    (full_width, rect.width, core::cmp::Reverse(waste_h))
                        > (bf, bw, core::cmp::Reverse(bh))
                });
                if better {
                    best_new_row = Some((rect_idx, full_width, rect.width, waste_h));
                }
            }
        }

        let open_row = match (best_new_col, best_new_row) {
            (None, Some(_)) => true,
            (Some((_, col_full, _, _)), Some((_, row_full, _, _))) => {
                if row_full != col_full {
                    row_full
                } else {
                    height < width
                }
            }
            _ => false,
        };

        if open_row && let (Some(rt), Some((rect_idx, _, _, _))) = (row_tier, best_new_row) {
            let strip = page.free_rects.swap_remove(rect_idx);
            if strip.height > height {
                page.free_rects.push(FreeRect {
                    x: strip.x,
                    y: strip.y + height,
                    width: strip.width,
                    height: strip.height - height,
                });
            }
            let mut free_spans = Vec::new();
            let max_free_span = strip.width - width;
            if max_free_span > 0 {
                free_spans.push(Span1D {
                    offset: strip.x + width,
                    len: max_free_span,
                });
            }
            page.rows.push(AtlasRow {
                x: strip.x,
                y: strip.y,
                width: strip.width,
                height,
                tier_idx: rt,
                free_spans,
                max_free_span,
            });
            page.active_count += 1;
            page.refresh_row_tier_hint(rt);
            page.refresh_free_rect_hint();
            let page_id = page.id;
            self.sync_page_bitmaps(page_idx);
            return Some(AtlasAllocation {
                page: page_id,
                x: strip.x,
                y: strip.y,
                width,
                height,
                page_size,
                placement: AtlasPlacement::Row { height },
            });
        }

        if let (Some(ct), Some((rect_idx, _, _, _))) = (col_tier, best_new_col) {
            let strip = page.free_rects.swap_remove(rect_idx);
            if strip.width > width {
                page.free_rects.push(FreeRect {
                    x: strip.x + width,
                    y: strip.y,
                    width: strip.width - width,
                    height: strip.height,
                });
            }
            let mut free_spans = Vec::new();
            let max_free_span = strip.height - height;
            if max_free_span > 0 {
                free_spans.push(Span1D {
                    offset: strip.y + height,
                    len: max_free_span,
                });
            }
            page.columns.push(AtlasColumn {
                x: strip.x,
                y: strip.y,
                width,
                height: strip.height,
                tier_idx: ct,
                free_spans,
                max_free_span,
            });
            page.active_count += 1;
            page.refresh_col_tier_hint(ct);
            page.refresh_free_rect_hint();
            let page_id = page.id;
            self.sync_page_bitmaps(page_idx);
            return Some(AtlasAllocation {
                page: page_id,
                x: strip.x,
                y: strip.y,
                width,
                height,
                page_size,
                placement: AtlasPlacement::Column { width },
            });
        }

        let mut best_rect: Option<(usize, u32, u32)> = None;
        for (rect_idx, rect) in page.free_rects.iter().enumerate() {
            if rect.width < width || rect.height < height {
                continue;
            }
            let rem_w = rect.width - width;
            let rem_h = rect.height - height;
            let short_side = rem_w.min(rem_h);
            let long_side = rem_w.max(rem_h);
            if best_rect.is_none_or(|(_, best_short, best_long)| {
                (short_side, long_side) < (best_short, best_long)
            }) {
                best_rect = Some((rect_idx, short_side, long_side));
                if short_side == 0 && long_side == 0 {
                    break;
                }
            }
        }
        if let Some((rect_idx, _, _)) = best_rect {
            let (alloc_x, alloc_y) = guillotine_split_sas(
                &mut page.free_rects,
                rect_idx,
                width,
                height,
                page_size,
                min_tier,
            );
            page.active_count += 1;
            page.refresh_free_rect_hint();
            let page_id = page.id;
            self.sync_page_bitmaps(page_idx);
            return Some(AtlasAllocation {
                page: page_id,
                x: alloc_x,
                y: alloc_y,
                width,
                height,
                page_size,
                placement: AtlasPlacement::Guillotine,
            });
        }

        None
    }

    pub fn free(&mut self, alloc: AtlasAllocation) -> bool {
        if alloc.width == 0 || alloc.height == 0 {
            return false;
        }
        if alloc.x % BC7_BLOCK_DIM != 0
            || alloc.y % BC7_BLOCK_DIM != 0
            || alloc.width % BC7_BLOCK_DIM != 0
            || alloc.height % BC7_BLOCK_DIM != 0
        {
            return false;
        }
        if alloc.page_size != self.page_size {
            return false;
        }
        let Some(alloc_x2) = alloc.x.checked_add(alloc.width) else {
            return false;
        };
        let Some(alloc_y2) = alloc.y.checked_add(alloc.height) else {
            return false;
        };
        if alloc_x2 > self.page_size || alloc_y2 > self.page_size {
            return false;
        }

        let page_size = self.page_size;
        let Some(page_idx) = self.pages.iter().position(|p| p.id == alloc.page) else {
            return false;
        };
        if self.pages[page_idx].active_count == 0 {
            return false;
        }

        let freed_ok = match alloc.placement {
            AtlasPlacement::Column { width: col_width } => {
                if alloc.width != col_width {
                    return false;
                }
                let page = &mut self.pages[page_idx];
                let Some(col_idx) = page.columns.iter().position(|c| {
                    c.x == alloc.x
                        && c.width == col_width
                        && alloc.y >= c.y
                        && alloc_y2 <= c.y + c.height
                }) else {
                    return false;
                };
                let tier_idx = page.columns[col_idx].tier_idx;
                if !free_span_1d(&mut page.columns[col_idx].free_spans, alloc.y, alloc.height) {
                    return false;
                }
                page.columns[col_idx].recompute_max_free_span();

                page.active_count -= 1;
                if page.active_count == 0 {
                    page.reset_empty(page_size);
                } else {
                    if page.columns[col_idx].is_empty() {
                        let reclaimed = page.columns.swap_remove(col_idx);
                        coalesce_free_rect_frontier(&mut page.free_rects, reclaimed.as_rect());
                        page.refresh_free_rect_hint();
                    }
                    page.refresh_col_tier_hint(tier_idx);
                }
                true
            }
            AtlasPlacement::Row { height: row_height } => {
                if alloc.height != row_height {
                    return false;
                }
                let page = &mut self.pages[page_idx];
                let Some(row_idx) = page.rows.iter().position(|r| {
                    r.y == alloc.y
                        && r.height == row_height
                        && alloc.x >= r.x
                        && alloc_x2 <= r.x + r.width
                }) else {
                    return false;
                };
                let tier_idx = page.rows[row_idx].tier_idx;
                if !free_span_1d(&mut page.rows[row_idx].free_spans, alloc.x, alloc.width) {
                    return false;
                }
                page.rows[row_idx].recompute_max_free_span();

                page.active_count -= 1;
                if page.active_count == 0 {
                    page.reset_empty(page_size);
                } else {
                    if page.rows[row_idx].is_empty() {
                        let reclaimed = page.rows.swap_remove(row_idx);
                        coalesce_free_rect_frontier(&mut page.free_rects, reclaimed.as_rect());
                        page.refresh_free_rect_hint();
                    }
                    page.refresh_row_tier_hint(tier_idx);
                }
                true
            }
            AtlasPlacement::Guillotine => {
                let freed = FreeRect {
                    x: alloc.x,
                    y: alloc.y,
                    width: alloc.width,
                    height: alloc.height,
                };
                let page = &mut self.pages[page_idx];
                if page.free_rects.iter().any(|r| r.overlaps(freed))
                    || page.columns.iter().any(|c| c.as_rect().overlaps(freed))
                    || page.rows.iter().any(|r| r.as_rect().overlaps(freed))
                {
                    return false;
                }

                page.active_count -= 1;
                if page.active_count == 0 {
                    page.reset_empty(page_size);
                } else {
                    coalesce_free_rect_frontier(&mut page.free_rects, freed);
                    page.refresh_free_rect_hint();
                }
                true
            }
        };

        if freed_ok {
            self.sync_page_bitmaps(page_idx);
        }
        freed_ok
    }

    #[must_use]
    pub fn active_page_count(&self) -> usize {
        self.pages.len()
    }

    #[must_use]
    pub fn page_ids(&self) -> Vec<AtlasPageId> {
        self.pages.iter().map(|p| p.id).collect()
    }

    #[must_use]
    pub fn page_active_count(&self, page: AtlasPageId) -> usize {
        self.pages
            .iter()
            .find(|p| p.id == page)
            .map_or(0, |p| p.active_count)
    }

    #[must_use]
    pub fn is_page_empty(&self, page: AtlasPageId) -> bool {
        self.pages
            .iter()
            .find(|p| p.id == page)
            .is_some_and(|p| p.active_count == 0)
    }

    #[must_use]
    pub fn empty_pages(&self) -> Vec<AtlasPageId> {
        self.pages
            .iter()
            .filter(|p| p.active_count == 0)
            .map(|p| p.id)
            .collect()
    }

    pub fn remove_empty_page(&mut self, page: AtlasPageId) -> bool {
        if let Some(pos) = self
            .pages
            .iter()
            .position(|p| p.id == page && p.active_count == 0)
        {
            self.pages.remove(pos);
            self.rebuild_page_bitmaps();
            true
        } else {
            false
        }
    }

    pub fn remove_page(&mut self, page: AtlasPageId) -> bool {
        if let Some(pos) = self.pages.iter().position(|p| p.id == page) {
            self.pages.remove(pos);
            self.rebuild_page_bitmaps();
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.pages.clear();
        self.rebuild_page_bitmaps();
    }

    #[must_use]
    pub fn page_free_span_count(&self, page: AtlasPageId) -> Option<usize> {
        self.pages.iter().find(|p| p.id == page).map(|p| {
            let col_spans: usize = p.columns.iter().map(|c| c.free_spans.len()).sum();
            let row_spans: usize = p.rows.iter().map(|r| r.free_spans.len()).sum();
            col_spans + row_spans + p.free_rects.len()
        })
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UploadPacingBudget {
    pub max_uploads: usize,
    pub max_bytes: usize,
}

impl Default for UploadPacingBudget {
    fn default() -> Self {
        Self {
            max_uploads: DEFAULT_MAX_UPLOADS_PER_FRAME,
            max_bytes: DEFAULT_MAX_BYTES_PER_FRAME,
        }
    }
}

impl UploadPacingBudget {
    #[must_use]
    pub const fn new(max_uploads: usize, max_bytes: usize) -> Self {
        Self {
            max_uploads,
            max_bytes,
        }
    }

    #[must_use]
    pub const fn unlimited() -> Self {
        Self {
            max_uploads: usize::MAX,
            max_bytes: usize::MAX,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCompressedUpload {
    pub id: AssetId,
    pub payload: CompressedTexturePayload,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompressedAtlasUploadBatch {
    pub items: Vec<PendingCompressedUpload>,
    pub total_bytes: usize,
}

#[derive(Clone, Debug)]
struct QueuedCompressedUpload {
    upload: PendingCompressedUpload,
    order_seq: u64,
}

#[derive(Clone, Debug)]
pub struct CompressedUploadQueue {
    capacity: usize,
    next_generation: u64,
    next_order_seq: u64,
    order: VecDeque<(AssetId, u64)>,
    entries: HashMap<AssetId, QueuedCompressedUpload>,
}

impl Default for CompressedUploadQueue {
    fn default() -> Self {
        Self::new(DEFAULT_UPLOAD_QUEUE_CAPACITY)
    }
}

impl CompressedUploadQueue {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            next_generation: 0,
            next_order_seq: 0,
            order: VecDeque::new(),
            entries: HashMap::new(),
        }
    }

    pub fn enqueue(
        &mut self,
        id: AssetId,
        payload: CompressedTexturePayload,
    ) -> Result<u64, AssetError> {
        if let Some(existing) = self.entries.get_mut(&id) {
            self.next_generation = self.next_generation.wrapping_add(1);
            existing.upload.payload = payload;
            existing.upload.generation = self.next_generation;
            return Ok(self.next_generation);
        }

        if self.entries.len() >= self.capacity {
            return Err(AssetError::QueueFull);
        }

        self.next_generation = self.next_generation.wrapping_add(1);
        let generation = self.next_generation;
        self.next_order_seq = self.next_order_seq.wrapping_add(1);
        let order_seq = self.next_order_seq;
        self.order.push_back((id, order_seq));
        self.entries.insert(
            id,
            QueuedCompressedUpload {
                upload: PendingCompressedUpload {
                    id,
                    payload,
                    generation,
                },
                order_seq,
            },
        );
        Ok(generation)
    }

    pub fn cancel(&mut self, id: AssetId) -> bool {
        if self.entries.remove(&id).is_some() {
            if self.entries.is_empty() {
                self.order.clear();
            } else if self.order.len() > self.entries.len().saturating_mul(2).max(64) {
                self.compact_order();
            }
            true
        } else {
            false
        }
    }

    fn compact_order(&mut self) {
        let entries = &self.entries;
        self.order
            .retain(|&(id, seq)| entries.get(&id).is_some_and(|e| e.order_seq == seq));
    }

    #[must_use]
    pub fn contains(&self, id: AssetId) -> bool {
        self.entries.contains_key(&id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.entries.clear();
    }

    pub fn drain_batch(&mut self, budget: UploadPacingBudget) -> CompressedAtlasUploadBatch {
        let mut total_bytes = 0usize;

        if budget.max_uploads == 0 || budget.max_bytes == 0 || self.entries.is_empty() {
            return CompressedAtlasUploadBatch {
                items: Vec::new(),
                total_bytes,
            };
        }

        let mut items = Vec::with_capacity(budget.max_uploads.min(self.entries.len()));

        while items.len() < budget.max_uploads {
            let Some(&(front_id, front_seq)) = self.order.front() else {
                break;
            };
            let Some(entry) = self.entries.get(&front_id) else {
                self.order.pop_front();
                continue;
            };
            if entry.order_seq != front_seq {
                self.order.pop_front();
                continue;
            }
            let entry_bytes = entry.upload.payload.bytes().len();
            let exceeds_budget = total_bytes.saturating_add(entry_bytes) > budget.max_bytes;
            if exceeds_budget && !items.is_empty() {
                break;
            }
            self.order.pop_front();
            if let Some(removed) = self.entries.remove(&front_id) {
                total_bytes = total_bytes.saturating_add(entry_bytes);
                items.push(removed.upload);
            }
            if exceeds_budget {
                break;
            }
        }

        CompressedAtlasUploadBatch { items, total_bytes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid_bc7_payload(
        width: u32,
        height: u32,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    ) -> CompressedTexturePayload {
        let block = bc7_solid_mode6_block(r, g, b, a);
        let block_count = ((width / BC7_BLOCK_DIM) * (height / BC7_BLOCK_DIM)) as usize;
        let mut bytes = Vec::with_capacity(block_count * BC7_BLOCK_BYTES);
        for _ in 0..block_count {
            bytes.extend_from_slice(&block);
        }
        CompressedTexturePayload::bc7_unorm(width, height, bytes).unwrap()
    }

    #[test]
    fn payload_rejects_zero_unaligned_and_mismatched_byte_lengths() {
        assert_eq!(
            CompressedTexturePayload::bc7_unorm(0, 4, Vec::new()),
            Err(CompressedTextureError::ZeroDimension {
                width: 0,
                height: 4,
            })
        );
        assert_eq!(
            CompressedTexturePayload::bc7_unorm(4, 0, Vec::new()),
            Err(CompressedTextureError::ZeroDimension {
                width: 4,
                height: 0,
            })
        );
        assert_eq!(
            CompressedTexturePayload::bc7_unorm(6, 4, vec![0; 32]),
            Err(CompressedTextureError::UnalignedDimension {
                width: 6,
                height: 4,
                block_dim: 4,
            })
        );
        assert_eq!(
            CompressedTexturePayload::bc7_unorm(4, 5, vec![0; 32]),
            Err(CompressedTextureError::UnalignedDimension {
                width: 4,
                height: 5,
                block_dim: 4,
            })
        );
        assert_eq!(
            CompressedTexturePayload::bc7_unorm(8, 8, vec![0; 60]),
            Err(CompressedTextureError::ByteLengthMismatch {
                expected: 64,
                actual: 60,
                width: 8,
                height: 8,
            })
        );

        let valid = make_solid_bc7_payload(128, 64, 10, 20, 30, 255);
        assert_eq!(valid.format(), CompressedPixelFormat::Bc7Unorm);
        assert_eq!(valid.width(), 128);
        assert_eq!(valid.height(), 64);
        assert_eq!(valid.vram_bytes(), 128 * 64);
        assert_eq!(
            CompressedPixelFormat::Bc7Unorm.expected_byte_len(2048, 2048),
            Some(BC7_ATLAS_PAGE_BYTES as usize)
        );
        assert_eq!(
            CompressedPixelFormat::Bc7Unorm.expected_byte_len(0, 4),
            None
        );
        assert_eq!(
            CompressedPixelFormat::Bc7Unorm.expected_byte_len(5, 4),
            None
        );
    }

    #[test]
    fn bc7_mode6_transparent_black_and_fallback_decode_roundtrip() {
        assert_eq!(
            bc7_solid_mode6_block(0, 0, 0, 0),
            BC7_MODE6_TRANSPARENT_BLACK_BLOCK
        );

        let black_payload = make_solid_bc7_payload(4, 4, 0, 0, 0, 0);
        let black_rgba = decode_bc7_to_rgba8_fallback(&black_payload);
        assert_eq!(black_rgba.len(), 4 * 4 * 4);
        assert!(black_rgba.chunks_exact(4).all(|px| px == [0, 0, 0, 0]));

        let white_payload = make_solid_bc7_payload(4, 4, 255, 255, 255, 255);
        let white_rgba = decode_bc7_to_rgba8_fallback(&white_payload);
        assert!(
            white_rgba
                .chunks_exact(4)
                .all(|px| px == [255, 255, 255, 255])
        );

        let target = [200u8, 121, 64, 255];
        let color_payload =
            make_solid_bc7_payload(8, 4, target[0], target[1], target[2], target[3]);
        let decoded = decode_bc7_to_rgba8_fallback(&color_payload);
        assert_eq!(decoded.len(), 8 * 4 * 4);
        for px in decoded.chunks_exact(4) {
            for ch in 0..4 {
                let diff = px[ch].abs_diff(target[ch]);
                assert!(diff <= 1, "channel {ch} diff {diff} exceeded 1 LSB");
            }
        }

        let mode0_payload = CompressedTexturePayload::bc7_unorm(
            4,
            4,
            vec![0x01, 0x22, 0x44, 0x66, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        )
        .unwrap();
        let mode0_rgba = decode_bc7_to_rgba8_fallback(&mode0_payload);
        assert_eq!(mode0_rgba.len(), 64);
        assert!(mode0_rgba.chunks_exact(4).all(|px| px[3] == 0xFF));

        let reserved_payload = CompressedTexturePayload::bc7_unorm(4, 4, vec![0u8; 16]).unwrap();
        let reserved_rgba = decode_bc7_to_rgba8_fallback(&reserved_payload);
        assert!(reserved_rgba.chunks_exact(4).all(|px| px == [0, 0, 0, 0]));
    }

    #[test]
    fn route_compressed_texture_splits_atlas_and_external_at_threshold() {
        assert_eq!(
            route_compressed_texture(512, 512, DEFAULT_COMPRESSED_ATLAS_THRESHOLD),
            CompressedTextureRoute::AtlasPage
        );
        assert_eq!(
            route_compressed_texture(256, 512, DEFAULT_COMPRESSED_ATLAS_THRESHOLD),
            CompressedTextureRoute::AtlasPage
        );
        assert_eq!(
            route_compressed_texture(516, 256, DEFAULT_COMPRESSED_ATLAS_THRESHOLD),
            CompressedTextureRoute::ExternalStandalone
        );
        assert_eq!(
            route_compressed_texture(256, 516, DEFAULT_COMPRESSED_ATLAS_THRESHOLD),
            CompressedTextureRoute::ExternalStandalone
        );
        assert_eq!(
            route_compressed_texture(1024, 1024, DEFAULT_COMPRESSED_ATLAS_THRESHOLD),
            CompressedTextureRoute::ExternalStandalone
        );
    }

    struct DeterministicRng {
        state: u64,
    }

    impl DeterministicRng {
        const fn new(seed: u64) -> Self {
            Self { state: seed }
        }

        fn next_u64(&mut self) -> u64 {
            self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn next_f64(&mut self) -> f64 {
            ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
        }

        fn range_u32(&mut self, lo: u32, hi_inclusive: u32) -> u32 {
            let span = u64::from(hi_inclusive - lo) + 1;
            lo + (self.next_u64() % span) as u32
        }
    }

    fn align4(v: u32) -> u32 {
        v.div_ceil(BC7_BLOCK_DIM).max(1) * BC7_BLOCK_DIM
    }

    fn assert_invariants(allocs: &[AtlasAllocation], page_size: u32) {
        for (i, a) in allocs.iter().enumerate() {
            assert_eq!(a.x % BC7_BLOCK_DIM, 0, "unaligned x: {a:?}");
            assert_eq!(a.y % BC7_BLOCK_DIM, 0, "unaligned y: {a:?}");
            assert_eq!(a.width % BC7_BLOCK_DIM, 0, "unaligned width: {a:?}");
            assert_eq!(a.height % BC7_BLOCK_DIM, 0, "unaligned height: {a:?}");
            assert!(a.width > 0 && a.height > 0, "zero dim: {a:?}");
            assert_eq!(a.page_size, page_size);
            assert!(a.x + a.width <= page_size, "x out of bounds: {a:?}");
            assert!(a.y + a.height <= page_size, "y out of bounds: {a:?}");

            for b in &allocs[i + 1..] {
                if a.page != b.page {
                    continue;
                }
                let overlaps = a.x < b.x + b.width
                    && b.x < a.x + a.width
                    && a.y < b.y + b.height
                    && b.y < a.y + a.height;
                assert!(!overlaps, "overlap on {:?}: {a:?} vs {b:?}", a.page);
            }
        }
    }

    fn sample_aspect(rng: &mut DeterministicRng) -> f64 {
        const CHOICES: [(f64, f64); 8] = [
            (16.0 / 9.0, 0.25),
            (3.0 / 2.0, 0.25),
            (4.0 / 3.0, 0.15),
            (1.0, 0.10),
            (16.0 / 9.0, 0.10),
            (3.0 / 2.0, 0.08),
            (21.0 / 9.0, 0.04),
            (3.0, 0.03),
        ];
        let r = rng.next_f64();
        let mut acc = 0.0;
        for (ar, prob) in CHOICES {
            acc += prob;
            if r <= acc {
                let jitter = if (ar - 1.0).abs() < f64::EPSILON {
                    1.0
                } else {
                    0.98 + rng.next_f64() * 0.04
                };
                return (ar * jitter).max(1.0);
            }
        }
        1.5
    }

    fn gen_regular_width_items(
        count: usize,
        rng: &mut DeterministicRng,
        p512: f64,
    ) -> Vec<(u32, u32)> {
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            let long_edge: u32 = if rng.next_f64() < p512 { 512 } else { 256 };
            let ar = sample_aspect(rng);
            let h = align4((f64::from(long_edge) / ar).round().max(4.0) as u32).min(long_edge);
            items.push((long_edge, h));
        }
        items
    }

    fn gen_generic_items(count: usize, rng: &mut DeterministicRng) -> Vec<(u32, u32)> {
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            let kind = rng.next_f64();
            let (w, h) = if kind < 0.50 {
                (
                    align4(rng.range_u32(32, 512)),
                    align4(rng.range_u32(32, 512)),
                )
            } else if kind < 0.75 {
                let long_e = align4(rng.range_u32(128, 512));
                let ar = sample_aspect(rng);
                let short_e = align4((f64::from(long_e) / ar).round().max(32.0) as u32).min(long_e);
                if rng.next_f64() < 0.5 {
                    (short_e, long_e)
                } else {
                    (long_e, short_e)
                }
            } else if rng.next_f64() < 0.5 {
                (
                    align4(rng.range_u32(256, 512)),
                    align4(rng.range_u32(32, 96)),
                )
            } else {
                (
                    align4(rng.range_u32(32, 96)),
                    align4(rng.range_u32(256, 512)),
                )
            };
            items.push((w, h));
        }
        items
    }

    #[test]
    fn allocator_packs_arbitrary_aspects_expands_pages_and_coalesces_free_spans() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();

        assert_eq!(
            alloc.allocate(0, 64),
            Err(CompressedTextureError::ZeroDimension {
                width: 0,
                height: 64,
            })
        );
        assert_eq!(
            alloc.allocate(66, 64),
            Err(CompressedTextureError::UnalignedDimension {
                width: 66,
                height: 64,
                block_dim: BC7_BLOCK_DIM,
            })
        );
        assert_eq!(
            alloc.allocate(2052, 64),
            Err(CompressedTextureError::InvalidRegion {
                x: 0,
                y: 0,
                width: 2052,
                height: 64,
                page_size: BC7_ATLAS_PAGE_SIZE,
            })
        );

        let (wide, created0) = alloc.allocate(512, 32).unwrap();
        assert!(created0);
        assert_eq!(wide.uv_bounds(), [0.0, 0.0, 0.25, 32.0 / 2048.0]);

        let (tall, created1) = alloc.allocate(20, 300).unwrap();
        assert!(!created1);
        assert_eq!(tall.page, wide.page);
        assert_invariants(&[wide, tall], BC7_ATLAS_PAGE_SIZE);

        assert!(alloc.free(wide));
        assert!(!alloc.free(wide));
        assert!(alloc.free(tall));
        assert!(!alloc.free(tall));
        assert!(alloc.is_page_empty(wide.page));
        assert_eq!(alloc.empty_pages(), vec![wide.page]);
        assert_eq!(alloc.page_free_span_count(wide.page), Some(1));
        assert!(alloc.remove_empty_page(wide.page));
        assert_eq!(alloc.active_page_count(), 0);

        let mut page0_items = Vec::new();
        for i in 0..16 {
            let (entry, created) = alloc.allocate(512, 512).unwrap();
            assert_eq!(created, i == 0);
            page0_items.push(entry);
        }
        assert_invariants(&page0_items, BC7_ATLAS_PAGE_SIZE);
        assert_eq!(alloc.active_page_count(), 1);
        let page0 = page0_items[0].page;
        assert_eq!(alloc.page_active_count(page0), 16);

        let (entry17, created_page1) = alloc.allocate(512, 512).unwrap();
        assert!(created_page1);
        assert_ne!(entry17.page, page0);
        assert_eq!(alloc.active_page_count(), 2);

        for item in page0_items {
            assert!(alloc.free(item));
        }
        assert!(alloc.is_page_empty(page0));
        assert!(!alloc.is_page_empty(entry17.page));
        assert!(alloc.remove_empty_page(page0));
        assert!(!alloc.remove_empty_page(entry17.page));
        assert_eq!(alloc.page_ids(), vec![entry17.page]);
    }

    #[test]
    fn allocator_repeated_alloc_free_cycles_produce_zero_fragmentation_or_extra_pages() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();
        let (seed, created) = alloc.allocate(256, 128).unwrap();
        assert!(created);
        let page = seed.page;
        assert!(alloc.free(seed));
        assert_eq!(alloc.page_free_span_count(page), Some(1));

        for _ in 0..2000 {
            let (a, c1) = alloc.allocate(128, 100).unwrap();
            let (b, c2) = alloc.allocate(256, 128).unwrap();
            let (c, c3) = alloc.allocate(384, 96).unwrap();
            let (d, c4) = alloc.allocate(512, 120).unwrap();
            assert!(!c1 && !c2 && !c3 && !c4);
            assert_invariants(&[a, b, c, d], BC7_ATLAS_PAGE_SIZE);

            assert!(alloc.free(b));
            assert!(alloc.free(d));
            assert!(alloc.free(a));
            assert!(alloc.free(c));
        }

        assert_eq!(alloc.active_page_count(), 1);
        assert_eq!(alloc.page_active_count(page), 0);
        assert_eq!(alloc.page_free_span_count(page), Some(1));
    }

    #[test]
    fn allocator_rejects_double_free_and_invalid_regions_without_state_corruption() {
        let mut alloc = HybridMultiPageAtlasAllocator::with_config(
            BC7_ATLAS_PAGE_SIZE,
            vec![0, 62, 64, 128, 128, 256, 512, 4096],
        );

        let (col_a, _) = alloc.allocate(256, 200).unwrap();
        let (col_b, _) = alloc.allocate(256, 200).unwrap();
        let (guil_a, _) = alloc.allocate(180, 140).unwrap();
        let (guil_b, _) = alloc.allocate(180, 140).unwrap();
        let page = col_a.page;
        assert_eq!(alloc.page_active_count(page), 4);

        assert!(alloc.free(col_a));
        assert!(!alloc.free(col_a));
        assert_eq!(alloc.page_active_count(page), 3);

        assert!(alloc.free(guil_a));
        assert!(!alloc.free(guil_a));
        assert_eq!(alloc.page_active_count(page), 2);

        let mut bad_zero = col_b;
        bad_zero.width = 0;
        assert!(!alloc.free(bad_zero));

        let mut bad_unaligned = col_b;
        bad_unaligned.y += 2;
        assert!(!alloc.free(bad_unaligned));

        let mut bad_oob = guil_b;
        bad_oob.x = BC7_ATLAS_PAGE_SIZE - 4;
        assert!(!alloc.free(bad_oob));

        let mut bad_page_size = guil_b;
        bad_page_size.page_size = 1024;
        assert!(!alloc.free(bad_page_size));

        let mut bad_page = guil_b;
        bad_page.page = AtlasPageId(999);
        assert!(!alloc.free(bad_page));

        let mut bad_col_width = col_b;
        bad_col_width.width = 128;
        assert!(!alloc.free(bad_col_width));

        let mut guil_overlap_col = guil_b;
        guil_overlap_col.x = col_b.x;
        guil_overlap_col.y = 1000;
        assert!(!alloc.free(guil_overlap_col));

        assert_eq!(alloc.page_active_count(page), 2);
        assert!(alloc.free(col_b));
        assert!(alloc.free(guil_b));
        assert_eq!(alloc.page_active_count(page), 0);
        assert!(alloc.is_page_empty(page));
        assert_eq!(alloc.page_free_span_count(page), Some(1));
    }

    #[test]
    fn allocator_reclaims_empty_columns_into_coalesced_free_rects_and_resets_empty_pages() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();

        let (keep_col, _) = alloc.allocate(512, 2048).unwrap();
        let mut cols_256 = Vec::new();
        for _ in 0..6 {
            let (item, created) = alloc.allocate(256, 2048).unwrap();
            assert!(!created);
            cols_256.push(item);
        }
        assert_eq!(alloc.active_page_count(), 1);
        assert_invariants(
            &[keep_col]
                .into_iter()
                .chain(cols_256.iter().copied())
                .collect::<Vec<_>>(),
            BC7_ATLAS_PAGE_SIZE,
        );

        assert!(alloc.free(cols_256[0]));
        assert!(alloc.free(cols_256[1]));

        let (reclaimed_512, created_new) = alloc.allocate(512, 2048).unwrap();
        assert!(
            !created_new,
            "coalesced empty columns must fit a 512 column on the same page"
        );
        assert_eq!(reclaimed_512.page, keep_col.page);

        assert!(alloc.free(keep_col));
        assert!(alloc.free(reclaimed_512));
        for item in &cols_256[2..] {
            assert!(alloc.free(*item));
        }
        assert!(alloc.is_page_empty(keep_col.page));
        assert_eq!(alloc.page_free_span_count(keep_col.page), Some(1));
    }

    #[test]
    fn allocator_protects_full_height_strip_from_nonstandard_small_allocations() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();

        let (small, created0) = alloc.allocate(100, 100).unwrap();
        assert!(created0);
        assert_eq!((small.x, small.y), (0, 0));

        let (c1, created1) = alloc.allocate(512, 344).unwrap();
        let (c2, created2) = alloc.allocate(512, 400).unwrap();
        assert!(!created1 && !created2);
        assert_eq!(c1.page, small.page);
        assert_eq!(c2.page, small.page);
        assert_eq!(c1.x, 100);
        assert_eq!(c1.y, 0);
        assert_eq!(c2.x, 100);
        assert_eq!(c2.y, 344);
        assert_invariants(&[small, c1, c2], BC7_ATLAS_PAGE_SIZE);
    }

    #[test]
    fn allocator_isolates_cooling_empty_pages_and_reuses_only_when_active_pages_full() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();

        let mut page0_items = Vec::new();
        for _ in 0..16 {
            let (item, _) = alloc.allocate(512, 512).unwrap();
            page0_items.push(item);
        }
        let page0 = page0_items[0].page;
        let (p1_seed, created_p1) = alloc.allocate(512, 512).unwrap();
        assert!(created_p1);
        let page1 = p1_seed.page;
        assert_eq!(alloc.active_page_count(), 2);

        for item in page0_items {
            assert!(alloc.free(item));
        }
        assert!(alloc.is_page_empty(page0));
        assert_eq!(alloc.page_active_count(page1), 1);

        let mut page1_items = vec![p1_seed];
        for _ in 0..15 {
            let (item, created) = alloc.allocate(512, 512).unwrap();
            assert!(!created);
            assert_eq!(
                item.page, page1,
                "active page must be filled before waking cooling empty page"
            );
            page1_items.push(item);
        }
        assert!(alloc.is_page_empty(page0));
        assert_eq!(alloc.page_active_count(page1), 16);

        let (reused, created_extra) = alloc.allocate(512, 512).unwrap();
        assert!(
            !created_extra,
            "must reuse cooling empty page instead of creating page 2"
        );
        assert_eq!(reused.page, page0);
        assert_eq!(alloc.active_page_count(), 2);
        assert!(!alloc.is_page_empty(page0));
        assert_invariants(
            &page1_items
                .into_iter()
                .chain(core::iter::once(reused))
                .collect::<Vec<_>>(),
            BC7_ATLAS_PAGE_SIZE,
        );
    }

    #[test]
    fn allocator_bounded_coalescing_handles_extreme_fragmentation() {
        let mut alloc = HybridMultiPageAtlasAllocator::with_config(BC7_ATLAS_PAGE_SIZE, Vec::new());
        let mut items = Vec::with_capacity(256);
        for _ in 0..256 {
            let (entry, _) = alloc.allocate(64, 64).unwrap();
            items.push(entry);
        }
        let page = items[0].page;
        assert_eq!(alloc.active_page_count(), 1);
        assert_invariants(&items, BC7_ATLAS_PAGE_SIZE);

        for item in items.iter().step_by(2) {
            assert!(alloc.free(*item));
        }
        let remaining: Vec<AtlasAllocation> = items.iter().skip(1).step_by(2).copied().collect();
        assert_invariants(&remaining, BC7_ATLAS_PAGE_SIZE);

        for item in remaining {
            assert!(alloc.free(item));
        }
        assert!(alloc.is_page_empty(page));
        assert_eq!(alloc.page_free_span_count(page), Some(1));
    }

    #[test]
    fn allocator_w1_to_w5_deterministic_benchmarks_meet_gates() {
        const SEED: u64 = 20_261_214;

        {
            let w1_items = [
                (256, 172),
                (256, 172),
                (256, 192),
                (256, 172),
                (256, 204),
                (256, 256),
                (256, 172),
                (512, 344),
                (512, 364),
                (512, 264),
                (512, 388),
                (512, 352),
                (512, 512),
            ];
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let live: Vec<_> = w1_items
                .into_iter()
                .map(|(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            assert_invariants(&live, BC7_ATLAS_PAGE_SIZE);
            assert_eq!(alloc.active_page_count(), 1);
        }

        {
            let mut rng = DeterministicRng::new(SEED ^ 0x02);
            let items = gen_regular_width_items(200, &mut rng, 0.85);
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let live: Vec<_> = items
                .into_iter()
                .map(|(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            assert_invariants(&live, BC7_ATLAS_PAGE_SIZE);
            assert!(
                alloc.active_page_count() <= 8,
                "W2 regular-width static 200 items exceeded 8 pages: got {}",
                alloc.active_page_count()
            );
        }

        {
            let mut rng = DeterministicRng::new(SEED ^ 0x03);
            let items = gen_regular_width_items(80 + 20 * 50, &mut rng, 0.85);
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let mut live: VecDeque<AtlasAllocation> = VecDeque::with_capacity(80);
            let mut cursor = 0usize;
            for _ in 0..80 {
                let (w, h) = items[cursor];
                cursor += 1;
                live.push_back(alloc.allocate(w, h).unwrap().0);
            }
            let mut steady_pages_sum = 0usize;
            let mut steady_samples = 0usize;
            for round in 0..50 {
                for _ in 0..20 {
                    let old = live.pop_front().unwrap();
                    assert!(alloc.free(old));
                }
                for empty in alloc.empty_pages() {
                    assert!(alloc.remove_empty_page(empty));
                }
                for _ in 0..20 {
                    let (w, h) = items[cursor];
                    cursor += 1;
                    live.push_back(alloc.allocate(w, h).unwrap().0);
                }
                for empty in alloc.empty_pages() {
                    assert!(alloc.remove_empty_page(empty));
                }
                if round % 10 == 0 || round == 49 {
                    let snapshot: Vec<_> = live.iter().copied().collect();
                    assert_invariants(&snapshot, BC7_ATLAS_PAGE_SIZE);
                }
                if round >= 25 {
                    steady_pages_sum += alloc.active_page_count();
                    steady_samples += 1;
                }
            }
            let steady_avg = (steady_pages_sum as f64) / (steady_samples as f64);
            assert!(
                steady_avg <= 4.0,
                "W3 dynamic churn steady-state pages exceeded 4.0: got {steady_avg:.2}"
            );
        }

        {
            let mut rng = DeterministicRng::new(SEED ^ 0x04);
            let t256_init = gen_regular_width_items(80, &mut rng, 0.0);
            let t512_mid = gen_regular_width_items(80, &mut rng, 1.0);
            let t256_end = gen_regular_width_items(80, &mut rng, 0.0);
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let mut live_256: VecDeque<_> = t256_init
                .into_iter()
                .map(|(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            let mut peak_pages = alloc.active_page_count();

            for _ in 0..40 {
                assert!(alloc.free(live_256.pop_front().unwrap()));
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            let mut live_512: VecDeque<_> = t512_mid[..40]
                .iter()
                .map(|&(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            peak_pages = peak_pages.max(alloc.active_page_count());

            for _ in 0..40 {
                assert!(alloc.free(live_256.pop_front().unwrap()));
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            for &(w, h) in &t512_mid[40..] {
                live_512.push_back(alloc.allocate(w, h).unwrap().0);
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            peak_pages = peak_pages.max(alloc.active_page_count());

            for _ in 0..40 {
                assert!(alloc.free(live_512.pop_front().unwrap()));
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            let mut live_256_end: VecDeque<_> = t256_end[..40]
                .iter()
                .map(|&(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            peak_pages = peak_pages.max(alloc.active_page_count());

            for _ in 0..40 {
                assert!(alloc.free(live_512.pop_front().unwrap()));
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            for &(w, h) in &t256_end[40..] {
                live_256_end.push_back(alloc.allocate(w, h).unwrap().0);
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            let final_snapshot: Vec<_> = live_256_end.iter().copied().collect();
            assert_invariants(&final_snapshot, BC7_ATLAS_PAGE_SIZE);
            assert!(
                peak_pages <= 4,
                "W4 tier-switch peak pages exceeded 4: got {peak_pages}"
            );
            assert!(
                alloc.active_page_count() <= 2,
                "W4 tier-switch final pages exceeded 2: got {}",
                alloc.active_page_count()
            );
        }

        {
            let mut rng = DeterministicRng::new(SEED ^ 0x05);
            let items = gen_generic_items(200, &mut rng);
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let live: Vec<_> = items
                .into_iter()
                .map(|(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            assert_invariants(&live, BC7_ATLAS_PAGE_SIZE);
            assert!(
                alloc.active_page_count() <= 4,
                "W5a generic static 200 items exceeded 4 pages: got {}",
                alloc.active_page_count()
            );
        }

        {
            let mut rng = DeterministicRng::new(SEED ^ 0x5B);
            let items = gen_generic_items(80 + 20 * 50, &mut rng);
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let mut live: VecDeque<AtlasAllocation> = VecDeque::with_capacity(80);
            let mut cursor = 0usize;
            for _ in 0..80 {
                let (w, h) = items[cursor];
                cursor += 1;
                live.push_back(alloc.allocate(w, h).unwrap().0);
            }
            let mut steady_pages_sum = 0usize;
            let mut steady_samples = 0usize;
            for round in 0..50 {
                for _ in 0..20 {
                    let old = live.pop_front().unwrap();
                    assert!(alloc.free(old));
                }
                for empty in alloc.empty_pages() {
                    assert!(alloc.remove_empty_page(empty));
                }
                for _ in 0..20 {
                    let (w, h) = items[cursor];
                    cursor += 1;
                    live.push_back(alloc.allocate(w, h).unwrap().0);
                }
                for empty in alloc.empty_pages() {
                    assert!(alloc.remove_empty_page(empty));
                }
                if round % 10 == 0 || round == 49 {
                    let snapshot: Vec<_> = live.iter().copied().collect();
                    assert_invariants(&snapshot, BC7_ATLAS_PAGE_SIZE);
                }
                if round >= 25 {
                    steady_pages_sum += alloc.active_page_count();
                    steady_samples += 1;
                }
            }
            let steady_avg = (steady_pages_sum as f64) / (steady_samples as f64);
            assert!(
                steady_avg <= 3.0,
                "W5b generic dynamic churn steady-state pages exceeded 3.0: got {steady_avg:.2}"
            );
        }
    }

    #[test]
    fn upload_queue_enforces_count_and_byte_budgets_dedup_cancel_and_capacity() {
        let mut queue = CompressedUploadQueue::new(3);
        let p_small = make_solid_bc7_payload(64, 64, 10, 20, 30, 255);
        let p_updated = make_solid_bc7_payload(64, 64, 40, 50, 60, 255);
        let p_large = make_solid_bc7_payload(128, 128, 70, 80, 90, 255);

        let g1 = queue.enqueue(AssetId(1), p_small.clone()).unwrap();
        let g2 = queue.enqueue(AssetId(2), p_large.clone()).unwrap();
        let g3 = queue.enqueue(AssetId(3), p_small.clone()).unwrap();
        assert!(g1 < g2 && g2 < g3);
        assert_eq!(queue.len(), 3);

        assert_eq!(
            queue.enqueue(AssetId(4), p_small.clone()),
            Err(AssetError::QueueFull)
        );

        let g1_overwrite = queue.enqueue(AssetId(1), p_updated.clone()).unwrap();
        assert!(g1_overwrite > g3);
        assert_eq!(queue.len(), 3);

        assert!(queue.cancel(AssetId(2)));
        assert!(!queue.contains(AssetId(2)));
        assert!(!queue.cancel(AssetId(2)));
        queue.enqueue(AssetId(4), p_large.clone()).unwrap();
        assert_eq!(queue.len(), 3);

        let batch1 = queue.drain_batch(UploadPacingBudget::new(10, 8192));
        assert_eq!(batch1.items.len(), 2);
        assert_eq!(batch1.total_bytes, 8192);
        assert_eq!(batch1.items[0].id, AssetId(1));
        assert_eq!(batch1.items[0].generation, g1_overwrite);
        assert_eq!(batch1.items[0].payload, p_updated);
        assert_eq!(batch1.items[1].id, AssetId(3));
        assert_eq!(queue.len(), 1);

        let batch_blocked = queue.drain_batch(UploadPacingBudget::new(4, 0));
        assert!(batch_blocked.items.is_empty());
        assert_eq!(batch_blocked.total_bytes, 0);
        assert_eq!(queue.len(), 1);

        let batch2 = queue.drain_batch(UploadPacingBudget::new(1, 32768));
        assert_eq!(batch2.items.len(), 1);
        assert_eq!(batch2.items[0].id, AssetId(4));
        assert_eq!(batch2.total_bytes, 16384);
        assert!(queue.is_empty());
    }

    #[test]
    fn upload_queue_drain_batch_admits_oversized_front_entry_without_deadlock() {
        let mut queue = CompressedUploadQueue::new(4);
        let p_small = make_solid_bc7_payload(64, 64, 10, 20, 30, 255);
        let p_oversized = make_solid_bc7_payload(128, 128, 70, 80, 90, 255);

        queue.enqueue(AssetId(1), p_oversized.clone()).unwrap();
        queue.enqueue(AssetId(2), p_small.clone()).unwrap();
        queue.enqueue(AssetId(3), p_small.clone()).unwrap();

        let batch1 = queue.drain_batch(UploadPacingBudget::new(4, 8192));
        assert_eq!(batch1.items.len(), 1);
        assert_eq!(batch1.items[0].id, AssetId(1));
        assert_eq!(batch1.total_bytes, 16384);
        assert_eq!(queue.len(), 2);

        let batch2 = queue.drain_batch(UploadPacingBudget::new(4, 8192));
        assert_eq!(batch2.items.len(), 2);
        assert_eq!(batch2.items[0].id, AssetId(2));
        assert_eq!(batch2.items[1].id, AssetId(3));
        assert_eq!(batch2.total_bytes, 8192);
        assert!(queue.is_empty());

        queue.enqueue(AssetId(10), p_small.clone()).unwrap();
        queue.enqueue(AssetId(11), p_oversized).unwrap();
        queue.enqueue(AssetId(12), p_small).unwrap();

        let batch3 = queue.drain_batch(UploadPacingBudget::new(4, 8192));
        assert_eq!(batch3.items.len(), 1);
        assert_eq!(batch3.items[0].id, AssetId(10));
        assert_eq!(batch3.total_bytes, 4096);
        assert_eq!(queue.len(), 2);

        let batch4 = queue.drain_batch(UploadPacingBudget::new(4, 8192));
        assert_eq!(batch4.items.len(), 1);
        assert_eq!(batch4.items[0].id, AssetId(11));
        assert_eq!(batch4.total_bytes, 16384);
        assert_eq!(queue.len(), 1);

        let batch5 = queue.drain_batch(UploadPacingBudget::new(4, 8192));
        assert_eq!(batch5.items.len(), 1);
        assert_eq!(batch5.items[0].id, AssetId(12));
        assert_eq!(batch5.total_bytes, 4096);
        assert!(queue.is_empty());
    }

    #[test]
    fn allocator_packs_landscape_exact_height_rows_and_reclaims_coalesced_free_rects() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();

        let (r1, c1) = alloc.allocate(340, 256).unwrap();
        let (r2, c2) = alloc.allocate(400, 256).unwrap();
        let (r3, c3) = alloc.allocate(500, 256).unwrap();
        assert!(c1 && !c2 && !c3);
        assert_eq!(r1.page, r2.page);
        assert_eq!(r1.page, r3.page);
        assert_eq!((r1.x, r1.y), (0, 0));
        assert_eq!((r2.x, r2.y), (340, 0));
        assert_eq!((r3.x, r3.y), (740, 0));

        let (v1, cv1) = alloc.allocate(256, 340).unwrap();
        let (v2, cv2) = alloc.allocate(256, 400).unwrap();
        let (g1, cg1) = alloc.allocate(180, 140).unwrap();
        assert!(!cv1 && !cv2 && !cg1);
        assert_eq!(v1.page, r1.page);
        assert_eq!(v2.page, r1.page);
        assert_eq!(g1.page, r1.page);
        assert_eq!(
            v1.x, v2.x,
            "vertical POT items should stack in the same exact-width column"
        );
        assert_eq!(v2.y, v1.y + v1.height);
        assert_invariants(&[r1, r2, r3, v1, v2, g1], BC7_ATLAS_PAGE_SIZE);

        assert!(alloc.free(r2));
        assert!(!alloc.free(r2));
        let mut bad_row_height = r1;
        bad_row_height.height = 128;
        assert!(!alloc.free(bad_row_height));
        for item in [r1, r3, v1, v2, g1] {
            assert!(alloc.free(item));
        }
        assert!(alloc.is_page_empty(r1.page));
        assert_eq!(alloc.page_free_span_count(r1.page), Some(1));

        let (keep_row, _) = alloc.allocate(2048, 512).unwrap();
        let mut rows_256 = Vec::new();
        for _ in 0..6 {
            let (item, created) = alloc.allocate(2048, 256).unwrap();
            assert!(!created);
            rows_256.push(item);
        }
        assert_eq!(alloc.active_page_count(), 1);
        assert_invariants(
            &[keep_row]
                .into_iter()
                .chain(rows_256.iter().copied())
                .collect::<Vec<_>>(),
            BC7_ATLAS_PAGE_SIZE,
        );

        assert!(alloc.free(rows_256[0]));
        assert!(alloc.free(rows_256[1]));
        let (reclaimed_512, created_new) = alloc.allocate(2048, 512).unwrap();
        assert!(
            !created_new,
            "coalesced empty rows must fit a 2048x512 row on the same page"
        );
        assert_eq!(reclaimed_512.page, keep_row.page);

        assert!(alloc.free(keep_row));
        assert!(alloc.free(reclaimed_512));
        for item in &rows_256[2..] {
            assert!(alloc.free(*item));
        }
        assert!(alloc.is_page_empty(keep_row.page));
        assert_eq!(alloc.page_free_span_count(keep_row.page), Some(1));
    }

    #[test]
    fn allocator_thirty_plus_active_pages_index_stays_consistent_across_churn() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();
        let mut live: Vec<AtlasAllocation> = Vec::new();

        for _ in 0..(32 * 16) {
            let (entry, _) = alloc.allocate(512, 512).unwrap();
            live.push(entry);
        }
        for _ in 0..24 {
            live.push(alloc.allocate(256, 300).unwrap().0);
            live.push(alloc.allocate(300, 256).unwrap().0);
            live.push(alloc.allocate(180, 140).unwrap().0);
        }
        let initial_pages = alloc.active_page_count();
        assert!(
            initial_pages >= 33,
            "expected at least 33 active pages, got {initial_pages}"
        );

        let page_ids = alloc.page_ids();
        let p3 = page_ids[3];
        let p10 = page_ids[10];
        let p20 = page_ids[20];

        let mut freed_p3 = false;
        let mut freed_p20 = false;
        live.retain(|item| {
            if item.page == p10 {
                assert!(alloc.free(*item));
                false
            } else if item.page == p3 && !freed_p3 {
                assert!(alloc.free(*item));
                freed_p3 = true;
                false
            } else if item.page == p20 && !freed_p20 {
                assert!(alloc.free(*item));
                freed_p20 = true;
                false
            } else {
                true
            }
        });
        assert!(alloc.is_page_empty(p10));

        let (re1, created1) = alloc.allocate(512, 512).unwrap();
        let (re2, created2) = alloc.allocate(512, 512).unwrap();
        assert!(!created1 && !created2);
        assert_eq!(
            re1.page, p3,
            "Page-First index must hit lowest active page with space"
        );
        assert_eq!(
            re2.page, p20,
            "Page-First index must hit next active page with space"
        );
        assert!(
            alloc.is_page_empty(p10),
            "cooling empty page must stay isolated"
        );
        live.push(re1);
        live.push(re2);

        assert!(alloc.remove_empty_page(p10));
        assert_eq!(alloc.active_page_count(), initial_pages - 1);

        let tail_row_idx = live
            .iter()
            .position(|item| item.width == 300 && item.height == 256)
            .unwrap();
        let tail_row = live.swap_remove(tail_row_idx);
        let tail_row_page = tail_row.page;
        assert!(alloc.free(tail_row));
        let (re_row, created_row) = alloc.allocate(300, 256).unwrap();
        assert!(!created_row);
        assert_eq!(re_row.page, tail_row_page);
        live.push(re_row);

        assert_invariants(&live, BC7_ATLAS_PAGE_SIZE);
        for item in live {
            assert!(alloc.free(item));
        }
        assert_eq!(alloc.empty_pages().len(), alloc.active_page_count());
    }

    #[test]
    fn allocator_default_1024_tier_packs_exact_columns_and_rows_with_clean_reclaim() {
        assert_eq!(DEFAULT_COLUMN_WIDTHS, [64, 128, 256, 512, 1024]);

        let mut alloc = HybridMultiPageAtlasAllocator::new();

        let (c1, created1) = alloc.allocate(1024, 576).unwrap();
        let (c2, created2) = alloc.allocate(1024, 768).unwrap();
        let (c3, created3) = alloc.allocate(1024, 1024).unwrap();
        assert!(created1 && !created2 && !created3);
        assert_eq!(c1.page, c2.page);
        assert_eq!(c1.page, c3.page);
        assert_eq!(c1.placement, AtlasPlacement::Column { width: 1024 });
        assert_eq!(c2.placement, AtlasPlacement::Column { width: 1024 });
        assert_eq!(c3.placement, AtlasPlacement::Column { width: 1024 });
        assert_eq!((c1.x, c1.y), (0, 0));
        assert_eq!((c2.x, c2.y), (0, 576));
        assert_eq!((c3.x, c3.y), (1024, 0));

        let (c4, created4) = alloc.allocate(1024, 1024).unwrap();
        assert!(!created4);
        assert_eq!(c4.page, c1.page);
        assert_eq!(c4.placement, AtlasPlacement::Column { width: 1024 });
        assert_invariants(&[c1, c2, c3, c4], BC7_ATLAS_PAGE_SIZE);
        assert_eq!(alloc.active_page_count(), 1);

        for item in [c1, c2, c3, c4] {
            assert!(alloc.free(item));
        }
        assert!(alloc.is_page_empty(c1.page));
        assert_eq!(alloc.page_free_span_count(c1.page), Some(1));

        let (r1, rc1) = alloc.allocate(576, 1024).unwrap();
        let (r2, rc2) = alloc.allocate(768, 1024).unwrap();
        assert!(!rc1 && !rc2);
        assert_eq!(r1.page, r2.page);
        assert_eq!(r1.placement, AtlasPlacement::Row { height: 1024 });
        assert_eq!(r2.placement, AtlasPlacement::Row { height: 1024 });
        assert_eq!((r1.x, r1.y), (0, 0));
        assert_eq!((r2.x, r2.y), (576, 0));
        assert_invariants(&[r1, r2], BC7_ATLAS_PAGE_SIZE);

        assert!(alloc.free(r1));
        assert!(alloc.free(r2));
        assert!(alloc.is_page_empty(r1.page));
        assert_eq!(alloc.page_free_span_count(r1.page), Some(1));
    }

    #[test]
    fn allocator_1024_mixed_aspect_ratios_improve_fragmentation_over_legacy_tiers() {
        let mixed_variants: [(u32, u32); 6] = [
            (1024, 576),
            (1024, 768),
            (1024, 684),
            (1024, 1024),
            (576, 1024),
            (768, 1024),
        ];
        let mut rng = DeterministicRng::new(20_261_741);
        let items: Vec<(u32, u32)> = (0..400)
            .map(|_| {
                let idx = (rng.next_u64() as usize) % mixed_variants.len();
                mixed_variants[idx]
            })
            .collect();
        let total_used_pixels: u64 = items
            .iter()
            .map(|&(w, h)| u64::from(w) * u64::from(h))
            .sum();

        let mut alloc_1024 = HybridMultiPageAtlasAllocator::new();
        let live_1024: Vec<AtlasAllocation> = items
            .iter()
            .map(|&(w, h)| alloc_1024.allocate(w, h).unwrap().0)
            .collect();
        assert_invariants(&live_1024, BC7_ATLAS_PAGE_SIZE);
        let strip_1024_hits = live_1024
            .iter()
            .filter(|alloc| {
                matches!(
                    alloc.placement,
                    AtlasPlacement::Column { width: 1024 } | AtlasPlacement::Row { height: 1024 }
                )
            })
            .count();
        assert!(
            strip_1024_hits * 10 >= live_1024.len() * 8,
            "expected >= 80% of 1024px items to hit 1024 exact strip tier, got {strip_1024_hits}/{}",
            live_1024.len()
        );

        let mut alloc_legacy = HybridMultiPageAtlasAllocator::with_config(
            BC7_ATLAS_PAGE_SIZE,
            vec![64, 128, 256, 512],
        );
        let live_legacy: Vec<AtlasAllocation> = items
            .iter()
            .map(|&(w, h)| alloc_legacy.allocate(w, h).unwrap().0)
            .collect();
        assert_invariants(&live_legacy, BC7_ATLAS_PAGE_SIZE);

        let pages_1024 = alloc_1024.active_page_count();
        let pages_legacy = alloc_legacy.active_page_count();
        let capacity_1024 = (pages_1024 as u64) * BC7_ATLAS_PAGE_BYTES;
        let capacity_legacy = (pages_legacy as u64) * BC7_ATLAS_PAGE_BYTES;
        let frag_1024 = 1.0 - (total_used_pixels as f64) / (capacity_1024 as f64);
        let frag_legacy = 1.0 - (total_used_pixels as f64) / (capacity_legacy as f64);

        assert!(
            pages_1024 < pages_legacy,
            "1024 tier should require fewer pages than legacy tiers: 1024={pages_1024}, legacy={pages_legacy}"
        );
        assert!(
            frag_1024 < frag_legacy,
            "1024 tier should reduce fragmentation ratio: 1024={frag_1024:.4}, legacy={frag_legacy:.4}"
        );
        assert!(
            pages_1024 <= 104,
            "400 mixed 1024px items should fit in <= 104 pages, got {pages_1024} (frag={frag_1024:.4})"
        );
        assert!(
            frag_1024 <= 0.25,
            "1024 tier mixed-aspect fragmentation should stay <= 25%, got {frag_1024:.4}"
        );
    }

    #[test]
    fn pad_rgba8_edge_replicate_for_bc7_replicates_outermost_texels_and_validates_inputs() {
        assert_eq!(align_up_bc7_block(0), 0);
        assert_eq!(align_up_bc7_block(1), 4);
        assert_eq!(align_up_bc7_block(4), 4);
        assert_eq!(align_up_bc7_block(5), 8);
        assert_eq!(align_up_bc7_block(13), 16);

        assert_eq!(
            pad_rgba8_edge_replicate_for_bc7(&[], 0, 3),
            Err(CompressedTextureError::ZeroDimension {
                width: 0,
                height: 3,
            })
        );
        assert_eq!(
            pad_rgba8_edge_replicate_for_bc7(&[], 5, 0),
            Err(CompressedTextureError::ZeroDimension {
                width: 5,
                height: 0,
            })
        );
        assert_eq!(
            pad_rgba8_edge_replicate_for_bc7(&[0u8; 12], 5, 3),
            Err(CompressedTextureError::ByteLengthMismatch {
                expected: 5 * 3 * 4,
                actual: 12,
                width: 5,
                height: 3,
            })
        );

        let mut src = Vec::with_capacity(5 * 3 * 4);
        for y in 0..3u8 {
            for x in 0..5u8 {
                src.extend_from_slice(&[20 + x * 40, 30 + y * 60, 100 + x * 10 + y, 255]);
            }
        }
        let (aw, ah, padded) = pad_rgba8_edge_replicate_for_bc7(&src, 5, 3).unwrap();
        assert_eq!((aw, ah), (8, 4));
        assert_eq!(padded.len(), 8 * 4 * 4);
        for y in 0..4usize {
            let sy = y.min(2);
            for x in 0..8usize {
                let sx = x.min(4);
                let dst_off = (y * 8 + x) * 4;
                let src_off = (sy * 5 + sx) * 4;
                assert_eq!(
                    &padded[dst_off..dst_off + 4],
                    &src[src_off..src_off + 4],
                    "pixel ({x}, {y}) must replicate ({sx}, {sy}) rather than transparent black"
                );
            }
        }

        let px1 = [180u8, 90, 45, 255];
        let (w1, h1, pad1) = pad_rgba8_edge_replicate_for_bc7(&px1, 1, 1).unwrap();
        assert_eq!((w1, h1), (4, 4));
        assert!(pad1.chunks_exact(4).all(|px| px == px1));

        let aligned_src = vec![77u8; 8 * 4 * 4];
        let (w2, h2, pad2) = pad_rgba8_edge_replicate_for_bc7(&aligned_src, 8, 4).unwrap();
        assert_eq!((w2, h2), (8, 4));
        assert_eq!(pad2, aligned_src);
    }

    #[test]
    fn upload_queue_cancel_and_reenqueue_preserves_fifo_and_compacts_tombstones() {
        let mut queue = CompressedUploadQueue::new(128);
        let p = make_solid_bc7_payload(4, 4, 10, 20, 30, 255);

        let a = AssetId(1);
        let b = AssetId(2);
        let c = AssetId(3);

        queue.enqueue(a, p.clone()).unwrap();
        queue.enqueue(b, p.clone()).unwrap();
        assert!(queue.cancel(a));
        assert!(!queue.cancel(a));
        queue.enqueue(a, p.clone()).unwrap();
        queue.enqueue(c, p.clone()).unwrap();

        let batch = queue.drain_batch(UploadPacingBudget::new(8, usize::MAX));
        let ids: Vec<AssetId> = batch.items.iter().map(|item| item.id).collect();
        assert_eq!(ids, vec![b, a, c]);
        assert!(queue.is_empty());

        queue.enqueue(a, p.clone()).unwrap();
        for raw in 10u32..200 {
            let id = AssetId(raw);
            queue.enqueue(id, p.clone()).unwrap();
            assert!(queue.cancel(id));
        }
        assert!(queue.order.len() <= 64);
        assert_eq!(queue.len(), 1);
    }
}
