//! 彩色簇的层合成：把一簇彩色字形摊平后的实色层压成一张直通 alpha 的 RGBA8 位图。
//!
//! 本模块是纯值层：不碰 COM、不碰 GPU、不依赖平台，可在无显示器环境单测。
//! 平台侧只负责把「一层实色 + 一份覆盖率 + 一个偏移」交进来，合成规则只有这一份。
//!
//! 坐标系与文本四边形一致：原点在簇的画笔原点（基线），Y 轴向下增长。
//!
//! 合成内部按预乘 alpha 做 over，写出前除回 alpha——图集契约是**直通 alpha**
//! （见 ADR 0017），`uber.frag` 的彩色分支直接取 `t.rgb`，不能喂预乘值。

use core::hash::{Hash, Hasher};
use core::ops::Range;

use crate::shaping::PositionedGlyph;

/// `1.0 / 255.0` 的预计算倒数，避免热循环内重复执行浮点除法。
const INV_255: f32 = 1.0 / 255.0;

/// 栈上可见性位图可覆盖的层数上限；超出时回退为按需重检，避免堆分配。
const VISIBILITY_MASK_BITS: usize = u64::BITS as usize;

/// 一层的实色，分量为 `0..=1` 的直通 alpha 颜色。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayerColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl LayerColor {
    /// 构造一层实色。
    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
}

/// 一层已光栅化的覆盖率位图，以及它在簇坐标系里的位置。
#[derive(Copy, Clone, Debug)]
pub struct ColorLayer<'a> {
    /// 该层的实色。
    pub color: LayerColor,
    /// 单通道覆盖率，长度必须是 `width * height`。
    pub coverage: &'a [u8],
    pub width: u32,
    pub height: u32,
    /// 位图左上角相对簇原点的水平偏移。
    pub left: i32,
    /// 位图左上角相对簇原点的垂直偏移（向下为正）。
    pub top: i32,
}

/// 一层已解码的彩色位图，以及它在簇坐标系里的位置。
///
/// 与 [`ColorLayer`] 的差别只在像素来源：位图层的颜色写在像素里，没有
/// 「实色 × 覆盖率」这层抽象。`rgba` 必须是**直通 alpha 的 RGBA8**，平台侧
/// 负责把 `BGRA` / 预乘的输入转到位（见 `directwrite::decode_bitmap_layer`）。
#[derive(Copy, Clone, Debug)]
pub struct BitmapLayer<'a> {
    /// 直通 alpha 的 RGBA8，长度必须是 `width * height * 4`。
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
    /// 位图左上角相对簇原点的水平偏移。
    pub left: i32,
    /// 位图左上角相对簇原点的垂直偏移（向下为正）。
    pub top: i32,
}

/// 一簇里的一层，按像素来源分两种。
///
/// 矢量层（COLR / `TrueType` 轮廓）是「实色 × 覆盖率」，位图层（CBDT / PNG /
/// JPEG）是「像素自带颜色与 alpha」。两者只在这一处不同，之后的拼装、over
/// 与包围盒计算完全共用。
#[derive(Copy, Clone, Debug)]
pub enum Layer<'a> {
    /// 实色 × 单通道覆盖率。
    Solid(ColorLayer<'a>),
    /// 已解码的彩色位图。
    Bitmap(BitmapLayer<'a>),
}

impl Layer<'_> {
    /// 层矩形是否可见。零尺寸层、长度不匹配层与全透明层不参与包围盒。
    ///
    /// 位图层没有「实色 alpha」可查，只能扫一遍像素：全透明的位图若参与
    /// 包围盒，会把合成结果的尺寸撑大而内容仍是空白，白占一块图集。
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

/// 计算 `width * height * channels`，防止畸形尺寸触发整数溢出。
#[inline]
fn expected_byte_len(width: u32, height: u32, channels: usize) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(channels)
}

/// 复用调用方输出缓冲时返回的合成位图尺寸与原点偏移。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CompositePlacement {
    pub width: u32,
    pub height: u32,
    /// 位图左上角相对簇原点的水平偏移。
    pub left: i32,
    /// 位图左上角相对簇原点的垂直偏移（向下为正）。
    pub top: i32,
}

/// 合成产物：直通 alpha 的 RGBA8 位图。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompositeBitmap {
    pub width: u32,
    pub height: u32,
    /// 行优先 RGBA8，直通 alpha。
    pub data: Vec<u8>,
    /// 位图左上角相对簇原点的水平偏移。
    pub left: i32,
    /// 位图左上角相对簇原点的垂直偏移（向下为正）。
    pub top: i32,
}

/// 合成结论。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompositeOutcome {
    /// 至少有一层可见。
    Color(CompositeBitmap),
    /// 没有任何可见层：调用方应把这一簇当作普通单色 run 处理，不计回退。
    NotColor,
}

/// 把一簇的层序列压成一张位图。
///
/// 包围盒取各层矩形的并集；完全透明的层（`a == 0`）与零尺寸层被跳过。
/// 重叠处按顺序做 over：靠后的层在上。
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

/// 把一簇的混合层序列（矢量层 + 位图层）压成一张位图。
///
/// 与 [`composite`] 同一套规则：并集包围盒、按序 over、内部预乘、落盘直通。
/// 位图层直接取像素里的 alpha，不再乘一个实色。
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

/// 把一簇的混合层序列（矢量层 + 位图层）合成并写入调用方复用的 `out`（直通 alpha RGBA8）。
///
/// 返回 `Some(placement)` 时，`out` 的长度恰好为 `width * height * 4`；
/// 返回 `None` 时表示没有任何可见层，`out` 会被清空但保留已分配容量。
///
/// 与 [`composite_layers`] 语义完全一致：并集包围盒、按序 over、内部预乘、落盘直通。
/// 热路径优化：
/// - 单次遍历同时完成可见性判定（前 64 层以栈上 `u64` 位图缓存）与包围盒计算，
///   避免对位图层重复扫描像素；
/// - 仅含 1 个可见层时直接写入 `out`，跳过临时 `f32` 预乘累加缓冲；
/// - 多层合成与反预乘均使用行切片迭代器，消除每像素边界检查并用 `* INV_255`
///   与单次 `1.0 / a` 替代逐通道浮点除法。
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

    // 单层快路径：直接写入调用方 `out`，完全跳过 `f32` 预乘累加缓冲分配。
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
    // 多层预乘累加缓冲：每像素 4 个 f32（r·a, g·a, b·a, a）。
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

/// 单实色层快路径：直通 RGB 对整层恒定，仅逐像素计算 alpha 后写入 `out`。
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

/// 把一层实色 × 覆盖率按行切片叠加到预乘累加缓冲，消除每像素边界检查。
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

/// 把一层直通 alpha RGBA8 位图按行切片叠加到预乘累加缓冲，消除每像素边界检查。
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

/// 把一层直通 alpha 的实色按 `sa` 叠加到单个预乘累加像素上（source-over）。
#[inline]
fn blend_pixel(dst: &mut [f32], r: f32, g: f32, b: f32, sa: f32) {
    let inv = 1.0 - sa;
    dst[0] = r * sa + dst[0] * inv;
    dst[1] = g * sa + dst[1] * inv;
    dst[2] = b * sa + dst[2] * inv;
    dst[3] = sa + dst[3] * inv;
}

/// 将预乘 RGBA f32 累加缓冲反预乘并写入直通 alpha RGBA8 输出缓冲。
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

/// 把「预乘 alpha 的 BGRA8」转成图集契约的「直通 alpha RGBA8」。
///
/// DirectWrite 的 `GetGlyphImageData` 对 PNG / JPEG 层返回的是预乘 BGRA——
/// 这是 WIC 的解码格式，与字体里存的是 PNG 无关。图集契约要求直通 alpha
/// （ADR 0017 第 6 条），因此在这里一次转到位：换通道 + 除以 alpha。
///
/// 输入长度不足或与 `width * height` 不符时返回空向量，由调用方按"解不出层"
/// 处理，而不是画出半张图。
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
        // 预乘 → 直通：分量除以 alpha。a == 255 时是恒等变换，跳过除法。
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

/// 彩色簇的缓存标识：簇内字形 id 的哈希。
///
/// 单字形簇返回 `0`——它的字形 id 已经唯一确定位图，不需要额外的簇维度。
/// 多字形簇的返回值保证非零，好让 `0` 在缓存键里始终只表示“单字形路径”。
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

/// 把一段字形按簇切成连续区间。
///
/// 同一簇的字形在塑形结果里必然相邻，因此只比对相邻项的 `cluster` 即可；
/// 不做全局分组，避免把不同位置的同簇字形误并到一起。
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
