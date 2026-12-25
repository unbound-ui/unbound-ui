//! 基于 `cosmic-text` 的文本塑形，配备两级缓存。
//!
//! * **一级 —— 塑形缓存**：以 `(text hash, style)` 为键。按钮标签或固定短语
//!   在进程生命周期内仅需塑形一次。
//! * **二级 —— 换行缓存**：以 `(text hash, style, max width)` 为键。将宽度
//!   纳入键中使面板缩放极其廉价：塑形结果直接复用，仅重新计算断行，
//!   且仅当宽度跨越量化分桶边界时才重新计算。
//!
//!
//! 缓存刻意按每个 `TextEngine` 独立持有而非全局共享：全局缓存每帧都需要
//! 加锁，而锁开销高于其省下的塑形计算。
//!

use std::sync::Arc;

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Weight, fontdb};
use rustc_hash::{FxHashMap, FxHashSet};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::settings::{InvalidationTier, LineBreakMode, TextRenderSettings};
use crate::shared_font_db::{
    FontSyncOutcome, SharedFontDb, SystemFontFamily, configure_default_families,
    enumerate_font_families, face_supports_cjk,
};

/// 排版字号上限（逻辑像素），防止畸形样式导致 `cosmic-text` 分配巨型度量。
const MAX_FONT_SIZE: f32 = 1024.0;
/// 排版行高上限（逻辑像素）。
const MAX_LINE_HEIGHT: f32 = 2048.0;
/// 排版折行宽度上限（逻辑像素），与 ¼ px 量化键对齐避免 `u32` 溢出。
const MAX_LAYOUT_WIDTH: f32 = 16_777_216.0;
/// 核心字体阶段记录待回退重塑键集合的条目上限，防止长周期运行无界增长。
const MAX_FALLBACK_KEYS: usize = 4096;

/// 将外部传入的字号收敛到合法有限区间 `[1.0, MAX_FONT_SIZE]`。
#[inline]
fn sanitize_font_size(font_size: f32) -> f32 {
    if font_size.is_finite() && font_size > 0.0 {
        font_size.clamp(1.0, MAX_FONT_SIZE)
    } else {
        14.0
    }
}

/// 将外部传入的折行/省略宽度收敛到合法有限区间 `[floor, MAX_LAYOUT_WIDTH]`。
#[inline]
fn sanitize_max_width(max_width: f32, floor: f32) -> f32 {
    if max_width.is_finite() {
        max_width.clamp(floor, MAX_LAYOUT_WIDTH)
    } else if max_width.is_sign_positive() {
        MAX_LAYOUT_WIDTH
    } else {
        floor
    }
}

/// 将字节下标向下对齐到合法的 UTF-8 字符边界。
#[inline]
fn floor_utf8_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// 将所有影响塑形的属性打包为单一可比较的值。
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub font_size: f32,
    /// `0.0` 表示“使用字体自然行高 × 1.2”。
    pub line_height: f32,
    pub letter_spacing: f32,
    pub weight: u16,
    pub italic: bool,
    /// `None` 表示选择系统 UI 字体。
    pub family: Option<String>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            line_height: 0.0,
            letter_spacing: 0.0,
            weight: 400,
            italic: false,
            family: None,
        }
    }
}

impl TextStyle {
    /// 指定字号的文本样式，其余字段保持默认值。
    #[must_use]
    pub fn sized(size: f32) -> Self {
        Self {
            font_size: size,
            ..Default::default()
        }
    }

    /// Create a monospace text style at the given font size.
    #[must_use]
    pub fn monospace(size: f32) -> Self {
        Self {
            font_size: size,
            family: Some("monospace".to_owned()),
            ..Default::default()
        }
    }

    /// 样式的默认度量（基于字号与行高推导，对非有限或越界输入做安全收敛）。
    #[must_use]
    pub fn metrics(&self) -> Metrics {
        let font_size = sanitize_font_size(self.font_size);
        let raw_line_height = if self.line_height.is_finite() && self.line_height > 0.0 {
            self.line_height
        } else {
            // WinUI 的行高约为字号的 1.4 倍：Segoe UI Variable 在 14px 下
            // 天然行高 20px，正是 Win11 界面里正文行距的观感来源。
            //
            // 旧值 1.2 过密——同一段文字在 Win11 与本渲染器里几乎少掉一整行
            // 的呼吸，是「界面不像 Win11」最容易被察觉、却最容易被忽略的一项。
            (font_size * 1.4).round()
        };
        let line_height = raw_line_height.clamp(1.0, MAX_LINE_HEIGHT);
        Metrics::new(font_size, line_height)
    }

    /// 样式的稳定哈希，用作缓存键的一部分。浮点数按位转换，
    /// 确保相同的 `14.0` 始终一致，且 `14.0` 与 `14.5` 绝不冲突。
    ///
    fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h ^= v;
            *h = h.wrapping_mul(0x100_0000_01b3);
        }
        mix(h, self.font_size.to_bits() as u64);
        mix(h, self.line_height.to_bits() as u64);
        mix(h, self.letter_spacing.to_bits() as u64);
        mix(h, u64::from(self.weight));
        mix(h, u64::from(self.italic));
        // 字体族名同时混入其长度与字节内容：缺失字体族与空字体族此前哈希相同，
        // 导致两种样式共享同一缓存条目并返回错误的塑形结果。
        //
        match &self.family {
            Some(family) => {
                mix(h, family.len() as u64);
                for b in family.bytes() {
                    mix(h, u64::from(b));
                }
            }
            None => mix(h, u64::MAX),
        }
    }
}

/// 富文本片段的前景或背景色，同时支持主题自适应 LUT 令牌与直接 sRGB RGBA8（ANSI 256 / 24-bit TrueColor）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SpanColor {
    /// 语义主题 LUT 令牌——切换主题时自动自适应，无需重新上传实例。
    Token(Token),
    /// 直接 sRGB RGBA8 颜色——经 `PrimFlags::DIRECT_RGBA_FILL` 在同一 GPU 批次发射。
    Rgba([u8; 4]),
}

impl Default for SpanColor {
    fn default() -> Self {
        Self::Token(Token::TEXT_PRIMARY)
    }
}

impl SpanColor {
    /// 当颜色完全透明（`Token::NONE` 或 `alpha == 0`）时返回 `true`。
    #[must_use]
    pub const fn is_transparent(self) -> bool {
        match self {
            Self::Token(t) => t.raw() == Token::NONE.raw(),
            Self::Rgba(rgba) => rgba[3] == 0,
        }
    }
}

impl From<Token> for SpanColor {
    #[inline]
    fn from(token: Token) -> Self {
        Self::Token(token)
    }
}

impl From<[u8; 4]> for SpanColor {
    #[inline]
    fn from(rgba: [u8; 4]) -> Self {
        Self::Rgba(rgba)
    }
}

/// 富文本中的单个行内片段（span）。
///
/// span 从不携带字体或已塑形文本段：它只携带某段字节范围的**样式策略**，
/// [`TextEngine::shape_rich`] 会在同一缓冲区中排版所有片段，
/// 使不同字号与字重的基线保持对齐。
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpan {
    /// 该片段覆盖的字节范围。
    pub range: std::ops::Range<usize>,
    /// 该范围内字形的文本样式。
    pub style: TextStyle,
    /// 调用方用于绘制字形的颜色（主题令牌或直接 sRGB RGBA8）。
    pub color: SpanColor,
    /// 该范围是否带下划线（用于链接、强调文本或 ANSI SGR 4m）。
    pub underline: bool,
    /// 该范围是否带删除线（用于 Markdown 删除线或 ANSI SGR 9m）。
    pub strikethrough: bool,
    /// SGR `2m` 弱化/暗淡属性（绘制时经字形不透明度 `0.58` 呈现）。
    pub dim: bool,
    /// 可选的行内背景色（主题令牌或直接 sRGB RGBA8，用于行内代码、高亮或 ANSI 背景）。
    pub background: Option<SpanColor>,
    /// 当该范围可交互时的链接标识。
    pub link_id: Option<u32>,
}

impl TextSpan {
    /// 构造默认无装饰的富文本片段。
    #[must_use]
    pub fn new(
        range: std::ops::Range<usize>,
        style: TextStyle,
        color: impl Into<SpanColor>,
    ) -> Self {
        Self {
            range,
            style,
            color: color.into(),
            underline: false,
            strikethrough: false,
            dim: false,
            background: None,
            link_id: None,
        }
    }

    /// 设置可选行内背景色。
    #[must_use]
    pub fn with_background(mut self, background: impl Into<SpanColor>) -> Self {
        self.background = Some(background.into());
        self
    }

    /// 启用或关闭下划线装饰。
    #[must_use]
    pub const fn with_underline(mut self, underline: bool) -> Self {
        self.underline = underline;
        self
    }

    /// 启用或关闭删除线装饰。
    #[must_use]
    pub const fn with_strikethrough(mut self, strikethrough: bool) -> Self {
        self.strikethrough = strikethrough;
        self
    }

    /// 启用或关闭弱化（dim）属性。
    #[must_use]
    pub const fn with_dim(mut self, dim: bool) -> Self {
        self.dim = dim;
        self
    }

    /// 设置可交互链接标识。
    #[must_use]
    pub const fn with_link_id(mut self, link_id: u32) -> Self {
        self.link_id = Some(link_id);
        self
    }
}

/// 单个已定位的字形，以相对于文本原点的逻辑像素表示。
///
/// 字体面通过 [`ShapedText::faces`] 的索引引用，而非 `fontdb::ID`：
/// 该 ID 类型不透明且非 `Pod`，保持字形为 POD 可使文本段无需转换趟
/// 即可直接上传至 GPU。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PositionedGlyph {
    pub glyph_id: u16,
    /// 在 [`ShapedText::faces`] 中的字体索引。
    pub face_index: u16,
    /// 字形左边缘的画笔 X 坐标。
    pub x: f32,
    /// 字形顶边缘的画笔 Y 坐标（Y 轴向下增长）。
    pub y: f32,
    /// 字形的步进宽度。
    pub w: f32,
    /// 塑形该字形时使用的字号（光栅缓存键的一部分）。
    pub font_size: f32,
    /// 在源字符串中的字节偏移量，用于命中测试与文本选择。
    pub cluster: u32,
    /// `BiDi` 嵌入层级：奇数表示从右到左（RTL）。
    pub level: u8,
    pub _pad: [u8; 3],
}

impl PositionedGlyph {
    #[must_use]
    pub fn is_rtl(&self) -> bool {
        self.level % 2 == 1
    }
}

/// 整段文本的塑形结果。
#[derive(Clone, Debug, Default)]
pub struct ShapedText {
    /// 本段文本用到的所有不重复字体面，由 `PositionedGlyph::face_index` 索引。
    pub faces: Vec<fontdb::ID>,
    pub glyphs: Vec<PositionedGlyph>,
    /// 与墨迹无关的布局宽度（最大行宽）。
    pub width: f32,
    pub height: f32,
    pub line_height: f32,
    pub ascent: f32,
    pub descent: f32,
    pub line_count: u32,
    /// 首行顶部偏移量，使单行标签能够精确居中。
    pub first_baseline: f32,
}

impl ShapedText {
    /// 当没有任何内容被排版时为 `true`（空字符串或仅含空白符）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// 当塑形结果中包含 `.notdef` 缺字字形（`glyph_id == 0`）时返回 `true`。
    #[must_use]
    pub fn has_missing_glyphs(&self) -> bool {
        self.glyphs.iter().any(|g| g.glyph_id == 0)
    }

    /// 覆盖 `byte` 所在字形簇（cluster）的字形字节范围。
    ///
    /// cluster 是字形首个字符在源字符串中的字节偏移量。因此覆盖 `byte` 的字形
    /// 是最后一个起始位置不晚于 `byte` 的字形——而非“8 字节窗口内的第一个”，
    /// 后者可能会误选下一个字形簇中的字形。
    ///
    #[must_use]
    pub fn glyph_at_byte(&self, byte: u32) -> Option<&PositionedGlyph> {
        self.glyphs.iter().rev().find(|g| g.cluster <= byte)
    }

    /// 距离局部坐标点最近的字形（用于命中测试与光标定位）。
    ///
    ///
    /// 返回的距离是到最近字形**边界**的距离，而非到字形左边缘的距离：
    /// 点击字符右半部分必须将光标放在该字符之后，而非之前。
    ///
    #[must_use]
    pub fn nearest_glyph(&self, p: Vec2) -> Option<(usize, f32)> {
        if !p.x.is_finite() || !p.y.is_finite() {
            return None;
        }
        let mut best: Option<(usize, f32)> = None;
        for (i, g) in self.glyphs.iter().enumerate() {
            let dx = (p.x - g.x).abs();
            let dy = (p.y - g.y).abs();
            // X 轴权重远大于 Y 轴：光标定位主要按列选择。
            let cost = dx + dy * 0.25;
            if best.map(|(_, c)| cost < c).unwrap_or(true) {
                best = Some((i, cost));
            }
        }
        best
    }

    /// 将局部坐标 `(x, y)` 映射到 `text` 中的 UTF-8 字节偏移量。
    ///
    /// 选取距离 `point.y` 最近的行，再将该行每个字形的水平中点与 `point.x` 比较，
    /// 使点击字形右半部分时将光标推进到下一个字符边界。
    ///
    #[must_use]
    pub fn hit_test_point(&self, point: Vec2, text: &str) -> usize {
        if self.glyphs.is_empty() || text.is_empty() || point.x.is_nan() || point.y.is_nan() {
            return 0;
        }
        let point = Vec2::new(
            point.x.clamp(-MAX_LAYOUT_WIDTH, MAX_LAYOUT_WIDTH),
            point.y.clamp(-MAX_LAYOUT_WIDTH, MAX_LAYOUT_WIDTH),
        );
        let line_h = if self.line_height.is_finite() {
            self.line_height.max(1.0)
        } else {
            1.0
        };
        // 按 Y 坐标将字形分组到各行；选取距离 point.y 最近的行。
        let mut best_line_y = self.glyphs[0].y;
        let mut best_dy = (point.y - (best_line_y + line_h * 0.5)).abs();
        for g in &self.glyphs {
            let dy = (point.y - (g.y + line_h * 0.5)).abs();
            if dy < best_dy {
                best_dy = dy;
                best_line_y = g.y;
            }
        }
        let next_boundary = |byte: usize| -> usize {
            let b = floor_utf8_boundary(text, byte);
            let mut idx = b.saturating_add(1).min(text.len());
            while idx < text.len() && !text.is_char_boundary(idx) {
                idx += 1;
            }
            idx.min(text.len())
        };
        let mut line_glyphs: Vec<&PositionedGlyph> = self
            .glyphs
            .iter()
            .filter(|g| (g.y - best_line_y).abs() < line_h * 0.45)
            .collect();
        if line_glyphs.is_empty() {
            return 0;
        }
        line_glyphs.sort_by(|a, b| a.x.total_cmp(&b.x));
        for g in &line_glyphs {
            let mid = g.x + g.w * 0.5;
            if point.x < mid {
                return if g.is_rtl() {
                    next_boundary(g.cluster as usize)
                } else {
                    floor_utf8_boundary(text, g.cluster as usize)
                };
            }
        }
        let last = line_glyphs[line_glyphs.len() - 1];
        if last.is_rtl() {
            floor_utf8_boundary(text, last.cluster as usize)
        } else {
            next_boundary(last.cluster as usize)
        }
    }

    /// 指定字节偏移量对应的文本光标位置。
    ///
    /// 光标位于该字节所属字形的起始处；当字节超出文本末尾时，
    /// 位于最后一个字形的末尾。
    #[must_use]
    pub fn caret_at_byte(&self, byte: u32) -> Option<f32> {
        if self.glyphs.is_empty() {
            return None;
        }
        Some(self.caret_rect_at(byte as usize).origin.x)
    }

    /// 将相对于文本原点的局部像素坐标 `(x, y)` 映射到最近的合法 UTF-8 字符边界字节偏移量。
    ///
    #[must_use]
    pub fn hit_byte_index(&self, text: &str, local_pos: Vec2) -> usize {
        let idx = self.hit_test_point(local_pos, text).min(text.len());
        if text.is_char_boundary(idx) {
            idx
        } else {
            let mut b = idx;
            while b > 0 && !text.is_char_boundary(b) {
                b -= 1;
            }
            b
        }
    }

    /// 计算 `byte_index` 处的局部光标矩形。
    #[must_use]
    pub fn caret_rect_at(&self, byte_index: usize) -> Rect {
        let line_h = self.line_height.max(14.0);
        if self.glyphs.is_empty() {
            return Rect::new(0.0, 0.0, 1.5, line_h);
        }
        let byte = u32::try_from(byte_index).unwrap_or(u32::MAX);
        if let Some((pos, glyph)) = self
            .glyphs
            .iter()
            .enumerate()
            .rev()
            .find(|(_, g)| g.cluster <= byte)
        {
            let next_glyph = self.glyphs.get(pos + 1);
            let next_cluster = next_glyph.map(|g| g.cluster).unwrap_or(u32::MAX);
            let next_on_new_line = next_glyph.is_some_and(|ng| (ng.y - glyph.y).abs() > 0.5);
            let at_end = byte > glyph.cluster && (next_cluster == u32::MAX || next_on_new_line);
            let x = if at_end { glyph.x + glyph.w } else { glyph.x };
            Rect::new(x, glyph.y, 1.5, line_h)
        } else {
            let first = &self.glyphs[0];
            Rect::new(first.x, first.y, 1.5, line_h)
        }
    }

    /// 为给定的 UTF-8 字节范围 `range` 生成逐行选区矩形。
    ///
    /// 将结果传给 [`crate::selection::merge_line_rects`] 即可获得无缝圆角高亮。
    #[must_use]
    pub fn selection_rects(&self, range: core::ops::Range<usize>) -> Vec<Rect> {
        if range.is_empty() || self.glyphs.is_empty() {
            return Vec::new();
        }
        let line_h = self.line_height.max(14.0);
        let start = u32::try_from(range.start).unwrap_or(u32::MAX);
        let end = u32::try_from(range.end).unwrap_or(u32::MAX);
        let mut lines: Vec<(f32, f32, f32)> = Vec::new();
        for g in &self.glyphs {
            if g.cluster >= start && g.cluster < end {
                let gx0 = g.x;
                let gx1 = g.x + g.w;
                if let Some(last) = lines.last_mut() {
                    if (last.0 - g.y).abs() < line_h * 0.45 {
                        last.1 = last.1.min(gx0);
                        last.2 = last.2.max(gx1);
                        continue;
                    }
                }
                lines.push((g.y, gx0, gx1));
            }
        }
        lines
            .into_iter()
            .filter_map(|(y, x0, x1)| {
                let w = (x1 - x0).max(0.0);
                (w > 0.0).then(|| Rect::new(x0, y, w, line_h))
            })
            .collect()
    }
}

/// 已折行的段落：各行字节范围及其测量宽度。
#[derive(Clone, Debug, Default)]
pub struct WrappedText {
    pub lines: Vec<TextLine>,
    pub width: f32,
    pub height: f32,
    pub line_height: f32,
}

/// 排版后的单行。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TextLine {
    /// 首字符的字节偏移量。
    pub start: u32,
    /// 末字符之后的字节偏移量（开区间）。
    pub end: u32,
    pub width: f32,
    pub baseline: f32,
}

/// 缓存统计信息，供调试浮层展示。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TextCacheStats {
    pub shape_hits: u64,
    pub shape_misses: u64,
    pub wrap_hits: u64,
    pub wrap_misses: u64,
    pub entries: usize,
    /// 当前缓存驻留估算字节数（含字形/行切片与条目索引开销）。
    pub resident_bytes: usize,
    /// 当前缓存总字节预算上限。
    pub budget_bytes: usize,
}

impl TextCacheStats {
    #[must_use]
    pub fn shape_hit_rate(&self) -> f32 {
        let total = self.shape_hits + self.shape_misses;
        if total == 0 {
            0.0
        } else {
            self.shape_hits as f32 / total as f32
        }
    }
}

/// `text` 中每个源文本行的起始字节偏移量。
///
/// cosmic-text 在 `\r`、`\n`、`\r\n` 和 `\n\r` 处断行，并将字形的 cluster
/// 上报为**行内**索引。要将 cluster 索引转换为源文本中的绝对字节偏移量，
/// 必须知道字形所属行的偏移量——本辅助函数即用于此，与 cosmic-text 自身的
/// 断行逻辑保持一致。
///
fn source_line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                // 仅标准 CRLF（`\r\n`）作为单次 2 字节换行；连续 `\r\r` 属于两个独立空行。
                if bytes.get(index + 1) == Some(&b'\n') {
                    index += 2;
                } else {
                    index += 1;
                }
                starts.push(index);
            }
            b'\n' => {
                index += 1;
                starts.push(index);
            }
            _ => index += 1,
        }
    }
    starts
}

/// 把文本切成「东亚 / 非东亚」的连续片段。
///
/// 返回的每个片段都是原文本的连续切片（按字符边界切分，不破坏 UTF-8），
/// 标记该片段是否应绑定 CJK 字体。
#[must_use]
fn split_east_asian(text: &str) -> Vec<(&str, bool)> {
    let mut result: Vec<(&str, bool)> = Vec::new();
    let mut start = 0usize;
    let mut current: Option<bool> = None;
    for (offset, ch) in text.char_indices() {
        let east_asian = is_east_asian_char(ch);
        match current {
            Some(previous) if previous == east_asian => {}
            Some(previous) => {
                if let Some(seg) = text.get(start..offset) {
                    result.push((seg, previous));
                }
                start = offset;
                current = Some(east_asian);
            }
            None => {
                start = offset;
                current = Some(east_asian);
            }
        }
    }
    if let Some(kind) = current {
        if let Some(seg) = text.get(start..) {
            result.push((seg, kind));
        }
    }
    result
}

/// `TextCache` 默认总字节预算上限（2 MiB）。
pub const DEFAULT_TEXT_CACHE_BUDGET_BYTES: usize = 2 * 1024 * 1024;

/// 单个缓存条目的索引与链表节点固定开销估算（字节）。
const TEXT_CACHE_ENTRY_OVERHEAD_BYTES: usize = 64;

/// 统一文本缓存键，隔离塑形、布局校正、折行与省略截断四个逻辑命名空间。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum TextCacheKey {
    Shape((u64, u64)),
    Layout((u64, u64)),
    Wrap((u64, u64, u32)),
    Elide((u64, u64, u32)),
}

/// 统一文本缓存值。
#[derive(Clone, Debug)]
enum TextCacheValue {
    Shaped(Arc<ShapedText>),
    Wrapped(Arc<WrappedText>),
}

impl TextCacheValue {
    fn estimated_bytes(&self) -> usize {
        let payload = match self {
            Self::Shaped(shaped) => core::mem::size_of::<ShapedText>()
                .saturating_add(
                    shaped
                        .faces
                        .len()
                        .saturating_mul(core::mem::size_of::<fontdb::ID>()),
                )
                .saturating_add(
                    shaped
                        .glyphs
                        .len()
                        .saturating_mul(core::mem::size_of::<PositionedGlyph>()),
                ),
            Self::Wrapped(wrapped) => core::mem::size_of::<WrappedText>().saturating_add(
                wrapped
                    .lines
                    .len()
                    .saturating_mul(core::mem::size_of::<TextLine>()),
            ),
        };
        payload.saturating_add(TEXT_CACHE_ENTRY_OVERHEAD_BYTES)
    }
}

struct LruNode {
    key: TextCacheKey,
    value: TextCacheValue,
    bytes: usize,
    prev: Option<usize>,
    next: Option<usize>,
}

/// 统一字节预算的文本缓存深度模块（`O(1)` 槽位链表 LRU）。
///
/// 将塑形、DirectWrite 布局校正、折行与省略截断四类缓存收口到同一字节预算池下：
/// - 任意写入后严格满足 `resident_bytes() <= budget_bytes()`；
/// - 单条数据体积超过总预算时直接跳过缓存，避免淘汰掉所有热项；
/// - 支持 `shrink_idle()` / `shrink_to_bytes()` 在窗口空闲或低水位信号下回收冷尾条目并收缩底层容器。
pub struct TextCache {
    index: FxHashMap<TextCacheKey, usize>,
    slots: Vec<Option<LruNode>>,
    free_slots: Vec<usize>,
    head: Option<usize>,
    tail: Option<usize>,
    budget_bytes: usize,
    resident_bytes: usize,
    shape_entries: usize,
    layout_entries: usize,
    wrap_entries: usize,
    elide_entries: usize,
}

impl core::fmt::Debug for TextCache {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TextCache")
            .field("entries", &self.index.len())
            .field("resident_bytes", &self.resident_bytes)
            .field("budget_bytes", &self.budget_bytes)
            .finish_non_exhaustive()
    }
}

impl Default for TextCache {
    fn default() -> Self {
        Self::with_default_budget()
    }
}

impl TextCache {
    /// 使用指定总字节预算创建统一文本缓存。
    #[must_use]
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            index: FxHashMap::default(),
            slots: Vec::new(),
            free_slots: Vec::new(),
            head: None,
            tail: None,
            budget_bytes,
            resident_bytes: 0,
            shape_entries: 0,
            layout_entries: 0,
            wrap_entries: 0,
            elide_entries: 0,
        }
    }

    /// 使用默认总字节预算（2 MiB）创建统一文本缓存。
    #[must_use]
    pub fn with_default_budget() -> Self {
        Self::new(DEFAULT_TEXT_CACHE_BUDGET_BYTES)
    }

    /// 返回当前总字节预算上限。
    #[inline]
    #[must_use]
    pub fn budget_bytes(&self) -> usize {
        self.budget_bytes
    }

    /// 动态调整总字节预算上限，并立即从冷尾淘汰超出预算的条目。
    pub fn set_budget_bytes(&mut self, budget_bytes: usize) {
        self.budget_bytes = budget_bytes;
        while self.resident_bytes > self.budget_bytes {
            if !self.evict_tail() {
                break;
            }
        }
    }

    /// 返回当前缓存驻留估算字节总数。
    #[inline]
    #[must_use]
    pub fn resident_bytes(&self) -> usize {
        self.resident_bytes
    }

    /// 返回当前缓存条目总数（跨四个命名空间）。
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// 缓存是否为空。
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// 返回塑形命名空间条目数。
    #[inline]
    #[must_use]
    pub fn shape_len(&self) -> usize {
        self.shape_entries
    }

    /// 返回布局校正命名空间条目数。
    #[inline]
    #[must_use]
    pub fn layout_len(&self) -> usize {
        self.layout_entries
    }

    /// 返回折行命名空间条目数。
    #[inline]
    #[must_use]
    pub fn wrap_len(&self) -> usize {
        self.wrap_entries
    }

    /// 返回省略截断命名空间条目数。
    #[inline]
    #[must_use]
    pub fn elide_len(&self) -> usize {
        self.elide_entries
    }

    /// 清空全部条目并收缩底层容器内存。
    pub fn clear(&mut self) {
        self.index.clear();
        self.index.shrink_to_fit();
        self.slots.clear();
        self.slots.shrink_to_fit();
        self.free_slots.clear();
        self.free_slots.shrink_to_fit();
        self.head = None;
        self.tail = None;
        self.resident_bytes = 0;
        self.shape_entries = 0;
        self.layout_entries = 0;
        self.wrap_entries = 0;
        self.elide_entries = 0;
    }

    /// 将驻留字节收缩至不超过 `target_bytes`，并回收空洞槽位与冗余哈希容量。
    ///
    /// 返回本次释放的估算字节数。
    pub fn shrink_to_bytes(&mut self, target_bytes: usize) -> usize {
        let before = self.resident_bytes;
        while self.resident_bytes > target_bytes {
            if !self.evict_tail() {
                break;
            }
        }
        if self.index.is_empty() {
            self.slots.clear();
            self.slots.shrink_to_fit();
            self.free_slots.clear();
            self.free_slots.shrink_to_fit();
            self.index.shrink_to_fit();
        } else {
            if !self.free_slots.is_empty() {
                self.compact_slots();
            }
            self.index.shrink_to_fit();
            self.free_slots.shrink_to_fit();
        }
        before.saturating_sub(self.resident_bytes)
    }

    /// 空闲收缩：将冷尾条目收缩至 `min(budget / 4, resident / 2)` 并归还冗余容器容量。
    ///
    /// 返回本次释放的估算字节数。
    pub fn shrink_idle(&mut self) -> usize {
        let target = (self.budget_bytes / 4).min(self.resident_bytes / 2);
        self.shrink_to_bytes(target)
    }

    fn get_shaped(&mut self, key: TextCacheKey) -> Option<Arc<ShapedText>> {
        let idx = *self.index.get(&key)?;
        self.move_to_head(idx);
        match self.slots.get(idx).and_then(Option::as_ref) {
            Some(node) => match &node.value {
                TextCacheValue::Shaped(shaped) => Some(Arc::clone(shaped)),
                TextCacheValue::Wrapped(_) => None,
            },
            None => None,
        }
    }

    fn get_wrapped(&mut self, key: TextCacheKey) -> Option<Arc<WrappedText>> {
        let idx = *self.index.get(&key)?;
        self.move_to_head(idx);
        match self.slots.get(idx).and_then(Option::as_ref) {
            Some(node) => match &node.value {
                TextCacheValue::Wrapped(wrapped) => Some(Arc::clone(wrapped)),
                TextCacheValue::Shaped(_) => None,
            },
            None => None,
        }
    }

    fn insert_shaped(&mut self, key: TextCacheKey, value: Arc<ShapedText>) -> bool {
        self.insert_entry(key, TextCacheValue::Shaped(value))
    }

    fn insert_wrapped(&mut self, key: TextCacheKey, value: Arc<WrappedText>) -> bool {
        self.insert_entry(key, TextCacheValue::Wrapped(value))
    }

    fn insert_entry(&mut self, key: TextCacheKey, value: TextCacheValue) -> bool {
        let _ = self.remove_key(&key);
        let bytes = value.estimated_bytes();
        if bytes > self.budget_bytes {
            return false;
        }
        while self.resident_bytes.saturating_add(bytes) > self.budget_bytes {
            if !self.evict_tail() {
                break;
            }
        }
        let node = LruNode {
            key,
            value,
            bytes,
            prev: None,
            next: None,
        };
        let slot_idx = if let Some(reused) = self.free_slots.pop() {
            if let Some(slot) = self.slots.get_mut(reused) {
                *slot = Some(node);
                reused
            } else {
                let idx = self.slots.len();
                self.slots.push(Some(node));
                idx
            }
        } else {
            let idx = self.slots.len();
            self.slots.push(Some(node));
            idx
        };
        self.push_head(slot_idx);
        self.index.insert(key, slot_idx);
        self.resident_bytes = self.resident_bytes.saturating_add(bytes);
        self.adjust_namespace_count(key, true);
        true
    }

    fn remove_key(&mut self, key: &TextCacheKey) -> bool {
        let Some(idx) = self.index.remove(key) else {
            return false;
        };
        self.unlink(idx);
        if let Some(node) = self.slots.get_mut(idx).and_then(Option::take) {
            self.resident_bytes = self.resident_bytes.saturating_sub(node.bytes);
            self.adjust_namespace_count(node.key, false);
        }
        self.free_slots.push(idx);
        true
    }

    fn evict_tail(&mut self) -> bool {
        let Some(idx) = self.tail else {
            return false;
        };
        self.unlink(idx);
        let Some(node) = self.slots.get_mut(idx).and_then(Option::take) else {
            return false;
        };
        self.index.remove(&node.key);
        self.free_slots.push(idx);
        self.resident_bytes = self.resident_bytes.saturating_sub(node.bytes);
        self.adjust_namespace_count(node.key, false);
        true
    }

    fn unlink(&mut self, idx: usize) {
        let (prev, next) = match self.slots.get(idx).and_then(Option::as_ref) {
            Some(node) => (node.prev, node.next),
            None => return,
        };
        if let Some(prev_idx) = prev {
            if let Some(Some(prev_node)) = self.slots.get_mut(prev_idx) {
                prev_node.next = next;
            }
        } else {
            self.head = next;
        }
        if let Some(next_idx) = next {
            if let Some(Some(next_node)) = self.slots.get_mut(next_idx) {
                next_node.prev = prev;
            }
        } else {
            self.tail = prev;
        }
        if let Some(Some(node)) = self.slots.get_mut(idx) {
            node.prev = None;
            node.next = None;
        }
    }

    fn push_head(&mut self, idx: usize) {
        let old_head = self.head;
        if let Some(Some(node)) = self.slots.get_mut(idx) {
            node.prev = None;
            node.next = old_head;
        } else {
            return;
        }
        if let Some(head_idx) = old_head {
            if let Some(Some(head_node)) = self.slots.get_mut(head_idx) {
                head_node.prev = Some(idx);
            }
        } else {
            self.tail = Some(idx);
        }
        self.head = Some(idx);
    }

    fn move_to_head(&mut self, idx: usize) {
        if self.head == Some(idx) {
            return;
        }
        self.unlink(idx);
        self.push_head(idx);
    }

    fn adjust_namespace_count(&mut self, key: TextCacheKey, added: bool) {
        let counter = match key {
            TextCacheKey::Shape(_) => &mut self.shape_entries,
            TextCacheKey::Layout(_) => &mut self.layout_entries,
            TextCacheKey::Wrap(_) => &mut self.wrap_entries,
            TextCacheKey::Elide(_) => &mut self.elide_entries,
        };
        if added {
            *counter = counter.saturating_add(1);
        } else {
            *counter = counter.saturating_sub(1);
        }
    }

    /// 按 MRU→LRU 顺序紧缩槽位数组，消除释放后的尾部空洞。
    fn compact_slots(&mut self) {
        let live_count = self.index.len();
        let mut compacted: Vec<Option<LruNode>> = Vec::with_capacity(live_count);
        let mut new_index = FxHashMap::with_capacity_and_hasher(live_count, Default::default());
        let mut cursor = self.head;
        while let Some(idx) = cursor {
            let next = self
                .slots
                .get(idx)
                .and_then(Option::as_ref)
                .and_then(|node| node.next);
            if let Some(mut node) = self.slots.get_mut(idx).and_then(Option::take) {
                let new_idx = compacted.len();
                node.prev = new_idx.checked_sub(1);
                node.next = next.map(|_| new_idx + 1);
                new_index.insert(node.key, new_idx);
                compacted.push(Some(node));
            }
            cursor = next;
        }
        if let Some(last) = compacted.last_mut().and_then(Option::as_mut) {
            last.next = None;
        }
        self.head = (!compacted.is_empty()).then_some(0);
        self.tail = compacted.len().checked_sub(1);
        self.slots = compacted;
        self.slots.shrink_to_fit();
        self.free_slots.clear();
        self.free_slots.shrink_to_fit();
        self.index = new_index;
    }
}

/// 塑形引擎：持有字体系统与统一字节预算的文本缓存。
pub struct TextEngine {
    font_system: FontSystem,
    /// 进程级共享字体库句柄（由 [`Self::new`] / [`Self::with_shared_font_db`] 绑定）。
    shared_db: Option<Arc<SharedFontDb>>,
    /// 当前引擎已同步到的共享字体库代际号。
    synced_font_epoch: u64,
    /// 引擎本地字体库修订号（共享字体同步或内存字体注入后递增，供字形缓存感知失效）。
    font_revision: u64,
    /// 当前字体库中已登记的所有字体族名称集合（跨引擎共享不可变快照，写时复制，提供 `O(1)` 可用性查询）。
    available_families: Arc<FxHashSet<String>>,
    /// 通过 [`Self::load_font_bytes`] 注入本引擎的自定义内存字体（全量合并时需重放）。
    custom_font_bytes: Vec<Arc<dyn AsRef<[u8]> + Send + Sync>>,
    /// 核心字体冷启阶段触发过缺字或字体族缺失回退的塑形缓存键（全量补全后精准标脏）。
    fallback_shape_keys: FxHashSet<(u64, u64)>,
    /// 核心字体冷启阶段触发过缺字或字体族缺失回退的折行缓存键（全量补全后精准标脏）。
    fallback_wrap_keys: FxHashSet<(u64, u64, u32)>,
    /// 核心字体冷启阶段触发过缺字或字体族缺失回退的省略截断缓存键（全量补全后精准标脏）。
    fallback_elide_keys: FxHashSet<(u64, u64, u32)>,
    /// 跨调用复用，避免每个标签都分配一个 `Buffer`。
    buffer: Option<Buffer>,
    buffer_metrics: Option<(f32, f32)>,
    /// 统一字节预算的文本缓存（涵盖塑形、DirectWrite 布局校正、折行与省略截断）。
    cache: TextCache,
    stats: TextCacheStats,
    /// 运行期文本渲染设置快照。
    settings: TextRenderSettings,
    /// 东亚文字显式绑定的系统字体族（`None` 表示按文本内容自动判定）。
    ///
    /// 见 [`east_asian_family`]：Windows 的 CJK 界面字体与拉丁界面字体是两套，
    /// 必须显式绑定，否则塑形器的回退会挑到日文或楷体字库。
    cjk_family_override: Option<String>,
    /// 平台符号字体解析策略（默认 [`SymbolFontPolicy::Auto`]）。
    symbol_font_policy: SymbolFontPolicy,
}

/// Windows 简体中文界面使用的 CJK 字体族。
///
/// 与 `Segoe UI Variable` 一样，Windows 11 的中文界面字体是
/// `Microsoft YaHei UI`（而非「微软雅黑」旧名），字形重心更低、笔画更均匀。
pub const MS_YAHEI_UI: &str = "Microsoft YaHei UI";
/// Windows 繁体中文界面使用的 CJK 字体族。
///
/// 繁体字形与简体不同（`設` / `计` 的写法差异），用简体字体会让整个界面
/// 在繁体语言下「字都对、但看着不像中文」。
pub const MS_JHENGHEI_UI: &str = "Microsoft JhengHei UI";
/// Windows 日文界面字体。
pub const YU_GOTHIC_UI: &str = "Yu Gothic UI";
/// Windows 韩文界面字体。
pub const MALGUN_GOTHIC: &str = "Malgun Gothic";

/// Windows 平台符号图标字体候选链（Win11 优先 `Segoe Fluent Icons`，Win10 回退 `Segoe MDL2 Assets`）。
pub const WINDOWS_SYMBOL_FALLBACKS: &[&str] = &["Segoe Fluent Icons", "Segoe MDL2 Assets"];
/// Windows 平台优先等宽字体候选链（Win11 优先 `Cascadia Mono`，缺省回退 `Consolas` 与 `Courier New`）。
pub const WINDOWS_MONO_FALLBACKS: &[&str] = &["Cascadia Mono", "Consolas", "Courier New"];

/// 平台符号字体解析策略。
///
/// 用于按操作系统能力自动解析系统符号字体，并在无头测试中确定性地切换
/// 强制指定字体族或禁用符号字体以验证矢量图标回退路径。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SymbolFontPolicy {
    /// 自动模式：Windows 按 [`WINDOWS_SYMBOL_FALLBACKS`] 顺序探测可用字体族，非 Windows 返回 `None`。
    #[default]
    Auto,
    /// 强制指定符号字体族名称（不依赖平台分支，主要用于测试与显式覆写）。
    Force(&'static str),
    /// 显式禁用符号字体，强制符号图标回退到解析矢量几何。
    Disabled,
}

/// Linux 优先 UI 无衬线字体候选链。
pub const LINUX_SANS_FALLBACKS: &[&str] = &["Noto Sans", "DejaVu Sans", "Liberation Sans"];
/// Linux 优先等宽字体候选链。
pub const LINUX_MONO_FALLBACKS: &[&str] =
    &["Noto Sans Mono", "DejaVu Sans Mono", "Liberation Mono"];
/// Linux 简体中文界面 CJK 字体族。
pub const NOTO_SANS_CJK_SC: &str = "Noto Sans CJK SC";
/// Linux 繁体中文界面 CJK 字体族。
pub const NOTO_SANS_CJK_TC: &str = "Noto Sans CJK TC";
/// Linux 日文界面 CJK 字体族。
pub const NOTO_SANS_CJK_JP: &str = "Noto Sans CJK JP";
/// Linux 韩文界面 CJK 字体族。
pub const NOTO_SANS_CJK_KR: &str = "Noto Sans CJK KR";
/// Linux 彩色 Emoji 字体族。
pub const NOTO_COLOR_EMOJI: &str = "Noto Color Emoji";

/// 从 Linux UI 无衬线候选链中选出首个系统已安装的字体族。
#[must_use]
pub fn select_linux_sans_family(is_available: impl Fn(&str) -> bool) -> &'static str {
    LINUX_SANS_FALLBACKS
        .iter()
        .copied()
        .find(|family| is_available(family))
        .unwrap_or(LINUX_SANS_FALLBACKS[0])
}

/// 从 Linux 等宽候选链中选出首个系统已安装的字体族。
#[must_use]
pub fn select_linux_mono_family(is_available: impl Fn(&str) -> bool) -> &'static str {
    LINUX_MONO_FALLBACKS
        .iter()
        .copied()
        .find(|family| is_available(family))
        .unwrap_or(LINUX_MONO_FALLBACKS[0])
}

/// 从 Windows 等宽候选链中选出首个系统已安装的字体族（`Cascadia Mono` → `Consolas` → `Courier New`）。
#[must_use]
pub fn select_windows_mono_family(is_available: impl Fn(&str) -> bool) -> &'static str {
    WINDOWS_MONO_FALLBACKS
        .iter()
        .copied()
        .find(|family| is_available(family))
        .unwrap_or(WINDOWS_MONO_FALLBACKS[0])
}

/// 按界面语言标签选出应当使用的东亚字体族（Windows 走微软系，Linux 走 Noto CJK）。
///
/// `None` 表示该语言不使用东亚文字（回退到按文本内容自动判定）。
#[must_use]
pub fn cjk_family_for_locale(tag: &str) -> Option<&'static str> {
    let t = tag.trim().to_ascii_lowercase();
    #[cfg(windows)]
    {
        if t.starts_with("zh") {
            if t.contains("tw") || t.contains("hk") || t.contains("mo") || t.contains("hant") {
                Some(MS_JHENGHEI_UI)
            } else {
                Some(MS_YAHEI_UI)
            }
        } else if t.starts_with("ja") {
            Some(YU_GOTHIC_UI)
        } else if t.starts_with("ko") {
            Some(MALGUN_GOTHIC)
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        if t.starts_with("zh") {
            if t.contains("tw") || t.contains("hk") || t.contains("mo") || t.contains("hant") {
                Some(NOTO_SANS_CJK_TC)
            } else {
                Some(NOTO_SANS_CJK_SC)
            }
        } else if t.starts_with("ja") {
            Some(NOTO_SANS_CJK_JP)
        } else if t.starts_with("ko") {
            Some(NOTO_SANS_CJK_KR)
        } else {
            None
        }
    }
}

/// 判断一个字符是否属于东亚文字（汉字、假名、谚文及其标点与全角形式）。
///
/// 东亚文字必须落到系统 CJK 字体上：拉丁界面字体 `Segoe UI Variable`
/// 根本没有这些字形，若交给塑形器回退，它会按「字重距离」挑到
/// `Yu Gothic UI`（日文）或 `LXGW WenKai Mono`（楷体）——
/// 标题因此变成日文/书法字，与 Windows 11 原生界面一眼可辨。
#[must_use]
fn is_east_asian_char(ch: char) -> bool {
    matches!(ch as u32,
        // 假名（平假名 / 片假名 / 竖排标点 / 半角片假名）
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9D
        // 谚文（谚文字母、兼容谚文、谚文音节）
        | 0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F
        | 0xAC00..=0xD7A3 | 0xD7B0..=0xD7FF
        // 汉字（部首、扩展 A、常用、兼容、表意文字补充）
        | 0x2E80..=0x2EFF | 0x3005 | 0x3007 | 0x3021..=0x3029
        | 0x3038..=0x303B | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF | 0x20000..=0x2FA1F
        // 中日韩标点与全角形式
        | 0x3000..=0x3037 | 0xFE10..=0xFE1F | 0xFE30..=0xFE4F
        | 0xFF01..=0xFF60 | 0xFFE0..=0xFFE6
    )
}

/// 判定一段文本应当绑定的东亚字体族。
///
/// 依据文本内出现的文字体系选择：出现假名即日文，出现谚文即韩文，
/// 否则按简体中文处理。返回 `None` 表示该字体在系统上不可用，
/// 此时回退到塑形器默认行为（可能落到非 CJK 字体，但不会崩溃）。
#[must_use]
fn east_asian_family(text: &str, is_available: impl Fn(&str) -> bool) -> Option<&'static str> {
    let mut has_kana = false;
    let mut has_hangul = false;
    for ch in text.chars() {
        match ch as u32 {
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9D => has_kana = true,
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7A3 => has_hangul = true,
            _ => {}
        }
    }
    #[cfg(windows)]
    let candidates: &[&'static str] = if has_kana {
        &[YU_GOTHIC_UI, MS_YAHEI_UI, MALGUN_GOTHIC]
    } else if has_hangul {
        &[MALGUN_GOTHIC, MS_YAHEI_UI, YU_GOTHIC_UI]
    } else {
        &[MS_YAHEI_UI, YU_GOTHIC_UI, MALGUN_GOTHIC]
    };
    #[cfg(not(windows))]
    let candidates: &[&'static str] = if has_kana {
        &[
            NOTO_SANS_CJK_JP,
            NOTO_SANS_CJK_SC,
            NOTO_SANS_CJK_TC,
            NOTO_SANS_CJK_KR,
            "WenQuanYi Zen Hei",
            YU_GOTHIC_UI,
            MS_YAHEI_UI,
            "Microsoft YaHei",
        ]
    } else if has_hangul {
        &[
            NOTO_SANS_CJK_KR,
            NOTO_SANS_CJK_SC,
            NOTO_SANS_CJK_TC,
            NOTO_SANS_CJK_JP,
            "WenQuanYi Zen Hei",
            MALGUN_GOTHIC,
            MS_YAHEI_UI,
            "Microsoft YaHei",
        ]
    } else {
        &[
            NOTO_SANS_CJK_SC,
            NOTO_SANS_CJK_TC,
            NOTO_SANS_CJK_JP,
            NOTO_SANS_CJK_KR,
            "WenQuanYi Zen Hei",
            MS_YAHEI_UI,
            "Microsoft YaHei",
            MS_JHENGHEI_UI,
            "SimHei",
        ]
    };
    candidates
        .iter()
        .copied()
        .find(|family| is_available(family))
}

impl core::fmt::Debug for TextEngine {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TextEngine")
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    /// 基于进程级共享字体库创建文本塑形引擎。
    ///
    /// 首次调用仅按已知系统路径同步直读 3–5 个核心 UI 字体（目标 `<5 ms`），
    /// 后续多窗口或重复构造仅做微秒级快照克隆，彻底消除重复全盘扫盘。
    #[must_use]
    pub fn new() -> Self {
        Self::with_shared_font_db(SharedFontDb::global())
    }

    /// 从字体库收集所有已登记的字体族名称，用于 `O(1)` 可用性查询。
    fn collect_available_families(db: &fontdb::Database) -> FxHashSet<String> {
        crate::shared_font_db::collect_available_families(db)
    }

    /// 基于指定的 [`SharedFontDb`] 构建文本塑形引擎（支持独立隔离测试与共享观测）。
    #[must_use]
    pub fn with_shared_font_db(shared_db: Arc<SharedFontDb>) -> Self {
        Self::with_shared_font_db_and_budget(shared_db, DEFAULT_TEXT_CACHE_BUDGET_BYTES)
    }

    /// 使用进程级共享字体库与指定初始缓存字节预算构建文本塑形引擎。
    #[must_use]
    pub fn with_cache_budget(budget_bytes: usize) -> Self {
        Self::with_shared_font_db_and_budget(SharedFontDb::global(), budget_bytes)
    }

    /// 基于指定的 [`SharedFontDb`] 与初始缓存字节预算构建文本塑形引擎。
    ///
    /// 适用于辅助窗口（如独立 DevTools 窗口）直接按目标预算创建，避免先按默认
    /// `2 MiB` 构造后再缩容。
    #[must_use]
    pub fn with_shared_font_db_and_budget(
        shared_db: Arc<SharedFontDb>,
        budget_bytes: usize,
    ) -> Self {
        let (font_system, available_families, synced_font_epoch) =
            shared_db.clone_font_system_with_families();
        Self {
            font_system,
            shared_db: Some(shared_db),
            synced_font_epoch,
            font_revision: synced_font_epoch,
            available_families,
            custom_font_bytes: Vec::new(),
            fallback_shape_keys: FxHashSet::default(),
            fallback_wrap_keys: FxHashSet::default(),
            fallback_elide_keys: FxHashSet::default(),
            buffer: None,
            buffer_metrics: None,
            cache: TextCache::new(budget_bytes),
            stats: TextCacheStats {
                budget_bytes,
                ..TextCacheStats::default()
            },
            settings: TextRenderSettings::default(),
            cjk_family_override: None,
            symbol_font_policy: SymbolFontPolicy::Auto,
        }
    }

    /// 创建零字体、零扫盘的空文本引擎（供纯几何控件占位上下文与隔离单测使用）。
    #[must_use]
    pub fn empty() -> Self {
        let font_system =
            FontSystem::new_with_locale_and_db("en-US".to_owned(), fontdb::Database::new());
        Self {
            font_system,
            shared_db: None,
            synced_font_epoch: 0,
            font_revision: 0,
            available_families: Arc::new(FxHashSet::default()),
            custom_font_bytes: Vec::new(),
            fallback_shape_keys: FxHashSet::default(),
            fallback_wrap_keys: FxHashSet::default(),
            fallback_elide_keys: FxHashSet::default(),
            buffer: None,
            buffer_metrics: None,
            cache: TextCache::with_default_budget(),
            stats: TextCacheStats {
                budget_bytes: DEFAULT_TEXT_CACHE_BUDGET_BYTES,
                ..TextCacheStats::default()
            },
            settings: TextRenderSettings::default(),
            cjk_family_override: None,
            symbol_font_policy: SymbolFontPolicy::Auto,
        }
    }

    /// 基于已有 `FontSystem` 构建（测试中可使用最小字体集）。
    #[must_use]
    pub fn with_font_system(mut font_system: FontSystem) -> Self {
        #[cfg(not(windows))]
        {
            let db = font_system.db_mut();
            // 仅在调用方传入了非空字体库但缺少 CJK 字体时，按需补充 WSL2 宿主机中文字体；
            // 传入空字体库（如符号字体策略单测）时不注入系统字体，保持测试隔离性。
            let has_any_face = db.faces().next().is_some();
            if has_any_face {
                let has_cjk = db.faces().any(|face| {
                    face.families.iter().any(|(family, _)| {
                        matches!(
                            family.as_str(),
                            NOTO_SANS_CJK_SC
                                | NOTO_SANS_CJK_TC
                                | NOTO_SANS_CJK_JP
                                | NOTO_SANS_CJK_KR
                                | "WenQuanYi Zen Hei"
                                | "WenQuanYi Micro Hei"
                                | MS_YAHEI_UI
                                | "Microsoft YaHei"
                                | MS_JHENGHEI_UI
                                | "SimHei"
                        )
                    })
                });
                if !has_cjk {
                    for candidate in [
                        "/mnt/c/Windows/Fonts/msyh.ttc",
                        "/mnt/c/Windows/Fonts/msyhbd.ttc",
                        "/mnt/c/Windows/Fonts/msyhl.ttc",
                        "/mnt/c/Windows/Fonts/simhei.ttf",
                    ] {
                        let path = std::path::Path::new(candidate);
                        if path.is_file() {
                            let _ = db.load_font_file(path);
                        }
                    }
                }
            }
        }
        configure_default_families(font_system.db_mut());
        let available_families = Arc::new(Self::collect_available_families(font_system.db()));
        Self {
            font_system,
            shared_db: None,
            synced_font_epoch: 0,
            font_revision: 0,
            available_families,
            custom_font_bytes: Vec::new(),
            fallback_shape_keys: FxHashSet::default(),
            fallback_wrap_keys: FxHashSet::default(),
            fallback_elide_keys: FxHashSet::default(),
            buffer: None,
            buffer_metrics: None,
            cache: TextCache::with_default_budget(),
            stats: TextCacheStats {
                budget_bytes: DEFAULT_TEXT_CACHE_BUDGET_BYTES,
                ..TextCacheStats::default()
            },
            settings: TextRenderSettings::default(),
            cjk_family_override: None,
            symbol_font_policy: SymbolFontPolicy::Auto,
        }
    }

    /// 触发关联共享字体库的后台全量系统字体补全（幂等）。
    ///
    /// 未绑定 [`SharedFontDb`] 时返回 `false`。
    pub fn trigger_background_font_scan(&self) -> bool {
        self.shared_db
            .as_ref()
            .is_some_and(|shared| shared.trigger_background_full_load())
    }

    /// 当前引擎关联的共享字体库是否已完成全量系统字体补全。
    ///
    /// 未绑定共享字体库的自定义引擎默认视为已完整就绪（返回 `true`）。
    #[must_use]
    pub fn is_full_fonts_loaded(&self) -> bool {
        self.shared_db
            .as_ref()
            .is_none_or(|shared| shared.is_full_loaded())
    }

    /// 当前引擎已追踪的、在核心字体冷启阶段触发过缺字回退的段落缓存键数量。
    #[must_use]
    pub fn fallback_paragraph_count(&self) -> usize {
        self.fallback_shape_keys.len()
            + self.fallback_wrap_keys.len()
            + self.fallback_elide_keys.len()
    }

    /// 返回当前引擎的字体库代际修订号，供字形缓存感知字体库同步或内存字体注入。
    #[inline]
    pub(crate) fn font_epoch(&self) -> u64 {
        self.font_revision
    }

    /// 检查并同步共享字体库的最新代际。
    ///
    /// - 无变更时仅执行一次原子读取（零锁、零分配）；
    /// - 后台全量字体合并完成时，无长锁切入最新全量 `fontdb` 快照（核心字体 `fontdb::ID`
    ///   严格不变），**仅逐出首帧曾触发缺字/缺族回退的段落缓存**，常规命中核心字体的段落
    ///   保持 100% 缓存命中、绝不触发无意义全量重排。
    pub fn sync_shared_fonts(&mut self) -> FontSyncOutcome {
        let Some(shared_db) = self.shared_db.as_ref() else {
            return FontSyncOutcome::unchanged(self.synced_font_epoch);
        };
        let latest_epoch = shared_db.epoch();
        if latest_epoch == self.synced_font_epoch {
            return FontSyncOutcome::unchanged(latest_epoch);
        }

        let (mut new_font_system, new_available_families, new_epoch) =
            shared_db.clone_font_system_with_families();
        if !self.custom_font_bytes.is_empty() {
            for bytes in &self.custom_font_bytes {
                let _ = new_font_system
                    .db_mut()
                    .load_font_source(fontdb::Source::Binary(Arc::clone(bytes)));
            }
            self.font_system = new_font_system;
            self.synced_font_epoch = new_epoch;
            self.font_revision = self.font_revision.wrapping_add(1);
            self.available_families =
                Arc::new(Self::collect_available_families(self.font_system.db()));
            let invalidated = self.fallback_shape_keys.len()
                + self.fallback_wrap_keys.len()
                + self.fallback_elide_keys.len();
            self.clear_caches();
            return FontSyncOutcome {
                synced: true,
                new_epoch,
                invalidated_fallback_entries: invalidated,
                full_reload: true,
            };
        }

        self.font_system = new_font_system;
        self.synced_font_epoch = new_epoch;
        self.font_revision = self.font_revision.wrapping_add(1);
        self.available_families = new_available_families;
        self.buffer = None;
        self.buffer_metrics = None;

        // 仅精准标脏并逐出曾触发缺字/缺族回退的段落，常规命中核心字体的缓存条目原样保留。
        let mut invalidated = 0usize;
        for key in self.fallback_shape_keys.drain() {
            let removed_shape = self.cache.remove_key(&TextCacheKey::Shape(key));
            let removed_layout = self.cache.remove_key(&TextCacheKey::Layout(key));
            if removed_shape || removed_layout {
                invalidated += 1;
            }
        }
        for key in self.fallback_wrap_keys.drain() {
            if self.cache.remove_key(&TextCacheKey::Wrap(key)) {
                invalidated += 1;
            }
        }
        for key in self.fallback_elide_keys.drain() {
            if self.cache.remove_key(&TextCacheKey::Elide(key)) {
                invalidated += 1;
            }
        }
        self.sync_cache_stats();

        FontSyncOutcome {
            synced: true,
            new_epoch,
            invalidated_fallback_entries: invalidated,
            full_reload: false,
        }
    }

    /// 当前是否处于仅核心字体冷启阶段（尚未同步到全量系统字体）。
    #[inline]
    fn is_core_only(&self) -> bool {
        self.shared_db
            .as_ref()
            .is_some_and(|shared| !shared.is_full_loaded())
    }

    /// 样式是否显式请求了当前核心字体集合中尚未加载的字体族。
    fn style_requests_unavailable_family(&self, style: &TextStyle) -> bool {
        let Some(family) = style.family.as_deref() else {
            return false;
        };
        if family.is_empty() || family.eq_ignore_ascii_case("monospace") {
            return false;
        }
        if (family.eq_ignore_ascii_case("Segoe UI Variable Text")
            || family.eq_ignore_ascii_case("Segoe UI Variable Display")
            || family.eq_ignore_ascii_case("Segoe UI Variable Small"))
            && self.font_family_available("Segoe UI Variable")
        {
            return false;
        }
        !self.font_family_available(family)
    }

    /// 判断给定字体族在当前字体库中是否已加载满足请求字重分桶的字体面。
    ///
    /// 用于避免冷启仅加载常规体（400）时把 `SemiBold(600)`/`Bold(700)` 误判为「已就绪」，
    /// 从而在后台全量扫描补齐粗体/细体后自动触发失效重排。
    fn family_has_weight_bucket(&self, family: &str, requested_weight: u16) -> bool {
        let mut has_any = false;
        let mut has_bold = false;
        let mut has_light = false;
        for face in self.font_system.db().faces() {
            if face
                .families
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(family))
            {
                has_any = true;
                if face.weight.0 >= 600 {
                    has_bold = true;
                }
                if face.weight.0 <= 350 {
                    has_light = true;
                }
            }
        }
        if !has_any {
            return false;
        }
        if requested_weight >= 600 {
            has_bold
        } else if requested_weight <= 300 {
            has_light
        } else {
            true
        }
    }

    /// 判断给定字体族在当前字体库中是否具备东亚（CJK）字形支持能力。
    fn family_supports_cjk(&self, family: &str) -> bool {
        self.font_system.db().faces().any(|face| {
            face.families
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(family))
                && face_supports_cjk(face)
        })
    }

    /// 东亚文本期望的首选系统 CJK 字体族（或对应字重面）是否在当前核心字体集合中缺失。
    fn east_asian_fallback_missing(&self, text: &str, style: &TextStyle) -> bool {
        if !text.chars().any(is_east_asian_char) {
            return false;
        }
        if let Some(override_family) = self.cjk_family_override.as_deref() {
            if !self.font_family_available(override_family)
                || !self.family_has_weight_bucket(override_family, style.weight)
            {
                return true;
            }
        }
        if let Some(explicit) = style.family.as_deref() {
            if !explicit.is_empty()
                && !explicit.eq_ignore_ascii_case("monospace")
                && self.cjk_family_override.is_none()
                && self.family_supports_cjk(explicit)
            {
                return !self.family_has_weight_bucket(explicit, style.weight);
            }
        }
        let mut has_kana = false;
        let mut has_hangul = false;
        for ch in text.chars() {
            match ch as u32 {
                0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9D => has_kana = true,
                0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7A3 => has_hangul = true,
                _ => {}
            }
        }
        #[cfg(windows)]
        let preferred = if has_kana {
            YU_GOTHIC_UI
        } else if has_hangul {
            MALGUN_GOTHIC
        } else {
            MS_YAHEI_UI
        };
        #[cfg(not(windows))]
        let preferred = if has_kana {
            NOTO_SANS_CJK_JP
        } else if has_hangul {
            NOTO_SANS_CJK_KR
        } else {
            NOTO_SANS_CJK_SC
        };
        !self.font_family_available(preferred)
            || !self.family_has_weight_bucket(preferred, style.weight)
    }

    /// 显式指定东亚文字使用的系统字体族。
    ///
    /// 界面语言切换或用户在设置中选定中文字体时调用；
    /// 传入 `None` 恢复为「按文本内容自动判定」。
    pub fn set_east_asian_family(&mut self, family: Option<&str>) {
        let normalized = family.map(str::trim).filter(|s| !s.is_empty());
        if self.cjk_family_override.as_deref() != normalized {
            self.cjk_family_override = normalized.map(str::to_owned);
            self.font_revision = self.font_revision.wrapping_add(1);
            self.clear_caches();
        }
    }

    /// 指定东亚文字使用的系统字体族（`None` 表示自动判定）。
    ///
    /// 见 [`Self::set_east_asian_family`]。
    pub fn set_cjk_family(&mut self, family: Option<&str>) {
        self.set_east_asian_family(family);
    }

    /// 返回当前显式覆写的东亚字体族名称（`None` 表示自动判定）。
    #[must_use]
    pub fn cjk_family(&self) -> Option<&str> {
        self.cjk_family_override.as_deref()
    }

    /// 枚举当前引擎字体库中可用的系统字体族列表（按 `locale` 本地化展示名）。
    #[must_use]
    pub fn list_system_font_families(&self, locale: &str) -> Vec<SystemFontFamily> {
        enumerate_font_families(self.font_system.db(), locale)
    }

    /// 返回当前生效的符号字体解析策略。
    #[must_use]
    pub fn symbol_font_policy(&self) -> SymbolFontPolicy {
        self.symbol_font_policy
    }

    /// 设置符号字体解析策略；策略变更时清空塑形与布局缓存。
    pub fn set_symbol_font_policy(&mut self, policy: SymbolFontPolicy) {
        if self.symbol_font_policy != policy {
            self.symbol_font_policy = policy;
            self.clear_caches();
        }
    }

    /// 返回当前平台与策略下可用的符号字体族名称；不可用或被禁用时返回 `None`。
    ///
    /// - [`SymbolFontPolicy::Auto`]：Windows 按 [`WINDOWS_SYMBOL_FALLBACKS`] 顺序探测首个已安装字体族，
    ///   非 Windows 恒返回 `None`；
    /// - [`SymbolFontPolicy::Force`]：直接返回指定的字体族名称；
    /// - [`SymbolFontPolicy::Disabled`]：恒返回 `None`。
    #[must_use]
    pub fn symbol_font_family(&self) -> Option<&str> {
        match self.symbol_font_policy {
            SymbolFontPolicy::Auto => {
                #[cfg(windows)]
                {
                    WINDOWS_SYMBOL_FALLBACKS
                        .iter()
                        .copied()
                        .find(|family| self.font_family_available(family))
                }
                #[cfg(not(windows))]
                {
                    None
                }
            }
            SymbolFontPolicy::Force(family) => Some(family),
            SymbolFontPolicy::Disabled => None,
        }
    }

    /// 当前平台与策略下是否存在可用的符号字体。
    #[must_use]
    pub fn has_symbol_font(&self) -> bool {
        self.symbol_font_family().is_some()
    }

    /// 系统上是否存在指定字体族（基于 `available_families` 的 `O(1)` 查询）。
    #[inline]
    fn font_family_available(&self, family: &str) -> bool {
        self.available_families.contains(family)
    }

    /// 提供可变访问以供字形光栅化（`SwashCache` 需要）。
    pub fn font_system_mut(&mut self) -> &mut FontSystem {
        &mut self.font_system
    }

    /// 从内存字节流注入字体。
    ///
    /// 注入的字体立即可供塑形器使用，同时清空两级缓存，防止任何标签保留
    /// 基于旧字体列表解析的塑形结果。返回字节流提供的字体面数量；
    /// 格式错误的字节块不会加载任何字体并返回 `0`，而不会 panic。
    ///
    pub fn load_font_bytes(&mut self, data: Vec<u8>) -> usize {
        let shared: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(data);
        let faces = self
            .font_system
            .db_mut()
            .load_font_source(fontdb::Source::Binary(Arc::clone(&shared)));
        if !faces.is_empty() {
            let db = self.font_system.db();
            let available_families = Arc::make_mut(&mut self.available_families);
            for &id in &faces {
                if let Some(info) = db.face(id) {
                    for (name, _) in &info.families {
                        available_families.insert(name.clone());
                    }
                }
            }
            self.custom_font_bytes.push(shared);
            self.font_revision = self.font_revision.wrapping_add(1);
        }
        self.clear_caches();
        faces.len()
    }

    /// 将内部统一缓存的条目数与字节数同步到统计快照。
    #[inline]
    fn sync_cache_stats(&mut self) {
        self.stats.entries = self.cache.len();
        self.stats.resident_bytes = self.cache.resident_bytes();
        self.stats.budget_bytes = self.cache.budget_bytes();
    }

    #[must_use]
    pub fn stats(&self) -> TextCacheStats {
        self.stats
    }

    /// 返回当前文本缓存驻留估算字节数。
    #[inline]
    #[must_use]
    pub fn cache_resident_bytes(&self) -> usize {
        self.cache.resident_bytes()
    }

    /// 返回当前文本缓存总字节预算上限。
    #[inline]
    #[must_use]
    pub fn cache_budget_bytes(&self) -> usize {
        self.cache.budget_bytes()
    }

    /// 动态调整文本缓存总字节预算上限并立即淘汰超限冷项。
    pub fn set_cache_budget_bytes(&mut self, budget_bytes: usize) {
        self.cache.set_budget_bytes(budget_bytes);
        self.sync_cache_stats();
    }

    /// 触发空闲收缩（窗口空闲/退后台时调用），返回本次释放的估算字节数。
    pub fn shrink_cache_idle(&mut self) -> usize {
        let freed = self.cache.shrink_idle();
        self.sync_cache_stats();
        freed
    }

    /// 清空全部文本缓存（主题/字体重载或收到内存压力信号时调用）。
    pub fn clear_caches(&mut self) {
        self.cache.clear();
        self.fallback_shape_keys.clear();
        self.fallback_wrap_keys.clear();
        self.fallback_elide_keys.clear();
        self.buffer = None;
        self.buffer_metrics = None;
        self.sync_cache_stats();
    }

    /// 获取当前应用的文本渲染设置快照。
    #[must_use]
    pub fn settings(&self) -> &TextRenderSettings {
        &self.settings
    }

    /// 比对新旧设置并在排版语义或位图变更时清空缓存，并同步更新当前设置。
    pub fn apply_settings(
        &mut self,
        old_settings: &TextRenderSettings,
        new_settings: &TextRenderSettings,
    ) -> InvalidationTier {
        let tier = old_settings.invalidation_tier(new_settings);
        if tier >= InvalidationTier::Typographic {
            self.clear_caches();
        }
        self.settings = new_settings.clone();
        tier
    }

    /// 综合局部样式与全局设置推导生效的排版度量。
    ///
    /// 对非有限或越界的 `font_size` / `line_height` 做安全收敛，防止
    /// `cosmic_text::Metrics::new` 触发 panic 或因 `NaN` 导致缓冲重建抖动。
    fn effective_metrics(&self, style: &TextStyle) -> Metrics {
        let font_size = sanitize_font_size(style.font_size);
        let raw_line_height =
            if self.settings.line_height.is_finite() && self.settings.line_height > 0.0 {
                self.settings.line_height
            } else if style.line_height.is_finite() && style.line_height > 0.0 {
                style.line_height
            } else {
                (font_size * 1.4).round()
            };
        let line_height = raw_line_height.clamp(1.0, MAX_LINE_HEIGHT);
        Metrics::new(font_size, line_height)
    }

    fn hash_text(text: &str) -> u64 {
        // FNV-1a；短标签占绝大多数，字节循环比随机每帧哈希器更快，
        // 且 64 位下的碰撞率可忽略不计。
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for b in text.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100_0000_01b3);
        }
        h
    }

    fn attrs<'a>(&self, style: &'a TextStyle) -> Attrs<'a> {
        let weight = Weight(style.weight);
        let mut attrs = Attrs::new().weight(weight);
        if style.italic {
            attrs = attrs.style(cosmic_text::Style::Italic);
        }
        if let Some(family) = &style.family {
            let resolved = if family.eq_ignore_ascii_case("monospace") {
                Family::Monospace
            } else if (family.eq_ignore_ascii_case("Segoe UI Variable Text")
                || family.eq_ignore_ascii_case("Segoe UI Variable Display")
                || family.eq_ignore_ascii_case("Segoe UI Variable Small"))
                && !self.font_family_available(family)
                && self.font_family_available("Segoe UI Variable")
            {
                // `fontdb` 将可变字体 `SegUIVar.ttf` 登记为 `Segoe UI Variable`，
                // 而调用方按 DirectWrite 光学子族名请求（如 `Segoe UI Variable Text`）；
                // 此处映射到 `Segoe UI Variable`，避免 `cosmic-text` 静默回退到旧版 `Segoe UI`。
                Family::Name("Segoe UI Variable")
            } else {
                Family::Name(family.as_str())
            };
            attrs = attrs.family(resolved);
        }
        // 连字开关：若全局设置禁用连字，向 font_features 禁用标准、上下文与交替连字
        if !self.settings.ligatures {
            let mut features = cosmic_text::FontFeatures::new();
            features.disable(cosmic_text::FeatureTag::STANDARD_LIGATURES);
            features.disable(cosmic_text::FeatureTag::CONTEXTUAL_LIGATURES);
            features.disable(cosmic_text::FeatureTag::DISCRETIONARY_LIGATURES);
            features.disable(cosmic_text::FeatureTag::CONTEXTUAL_ALTERNATES);
            attrs = attrs.font_features(features);
        }
        // 字距调整：全局设置优先（非零时使用全局值，否则回退到 style 局部值）。
        // `TextRenderSettings` / `TextStyle` 中的字距单位为逻辑像素，而 `cosmic_text::Attrs::letter_spacing`
        // 接收 `em` 单位，因此按当前字号换算为 `em`（`0.0` 保持 `0.0` 不变）。
        let spacing_px =
            if self.settings.letter_spacing.is_finite() && self.settings.letter_spacing != 0.0 {
                self.settings.letter_spacing
            } else if style.letter_spacing.is_finite() {
                style.letter_spacing
            } else {
                0.0
            };
        if spacing_px != 0.0 {
            let spacing_em = (spacing_px / sanitize_font_size(style.font_size)).clamp(-16.0, 16.0);
            attrs = attrs.letter_spacing(spacing_em);
        }
        attrs
    }

    /// 确保复用的 `Buffer` 与目标排版度量一致，避免重复分配。
    fn ensure_buffer(&mut self, metrics: Metrics) {
        let key = (metrics.font_size, metrics.line_height);
        if self.buffer_metrics != Some(key) {
            self.buffer = Some(Buffer::new(&mut self.font_system, metrics));
            self.buffer_metrics = Some(key);
        }
    }

    /// 统一解析指定文本与样式下东亚分段应当绑定的 CJK 字体族（供普通文本与富文本共用）。
    ///
    /// 规则：
    /// - 文本不含东亚字符时返回 `None`；
    /// - 样式显式指定了自带 CJK 能力的一体化字体且未单独覆写 `cjk_family_override` 时返回 `None`（直出主字体，保护一体化字距）；
    /// - 其余情况（默认字体、`monospace`、纯拉丁自定义字体或显式指定了 `cjk_family_override`）一律解析为
    ///   `cjk_family_override`（若系统可用）或按文本内容自动判定的系统 CJK 字体族。
    fn resolve_east_asian_family<'a>(&'a self, text: &str, style: &TextStyle) -> Option<&'a str> {
        if !text.chars().any(is_east_asian_char) {
            return None;
        }
        if let Some(explicit) = style.family.as_deref() {
            let trimmed = explicit.trim();
            if !trimmed.is_empty()
                && !trimmed.eq_ignore_ascii_case("monospace")
                && self.cjk_family_override.is_none()
                && self.family_supports_cjk(trimmed)
            {
                return None;
            }
        }
        if let Some(override_family) = self.cjk_family_override.as_deref() {
            if self.font_family_available(override_family) {
                return Some(override_family);
            }
        }
        east_asian_family(text, |family| self.font_family_available(family))
    }

    fn prepare_buffer(&mut self, text: &str, style: &TextStyle) {
        let metrics = self.effective_metrics(style);
        self.ensure_buffer(metrics);
        // 先构建 `Attrs` 与东亚字体族：均只借用不可变数据，随后再可变借用复用缓冲区。
        let attrs = self.attrs(style);
        let east_asian = self
            .resolve_east_asian_family(text, style)
            .map(str::to_owned);
        let buffer = self.buffer.as_mut().expect("buffer just created");
        // 复用缓冲区可能由折行路径设置过宽度限制，此处显式复位为无宽度限制的默认状态。
        // 采用 `WordOrGlyph`：优先按词折行，超长无空格 token（如 URL）按字形断行防越界。
        buffer.set_wrap(cosmic_text::Wrap::WordOrGlyph);
        buffer.set_size(None, None);
        match east_asian.as_deref() {
            Some(family) => {
                // 按「东亚 / 非东亚」把文本切成连续片段，每段单独给出字体族。
                // 同一段内不做更细的切分：中文标点与全角符号必须与相邻汉字同族，
                // 否则日文界面里的「。」会跳到中文字体上。
                let segments = split_east_asian(text);
                let mut spans: Vec<(&str, Attrs<'_>)> = Vec::with_capacity(segments.len());
                for (segment, is_east_asian) in segments {
                    let segment_attrs = if is_east_asian {
                        attrs.clone().family(Family::Name(family))
                    } else {
                        attrs.clone()
                    };
                    spans.push((segment, segment_attrs));
                }
                buffer.set_rich_text(spans, &attrs, Shaping::Advanced, None);
            }
            None => buffer.set_text(text, &attrs, Shaping::Advanced, None),
        }
        buffer.shape_until_scroll(&mut self.font_system, false);
    }

    /// 对 `text` 进行塑形（带缓存）。
    pub fn shape(&mut self, text: &str, style: &TextStyle) -> Arc<ShapedText> {
        let _ = self.sync_shared_fonts();
        let mut style_hash = 0u64;
        style.hash_into(&mut style_hash);
        let key = (Self::hash_text(text), style_hash);
        if let Some(cached) = self.cache.get_shaped(TextCacheKey::Shape(key)) {
            self.stats.shape_hits += 1;
            return cached;
        }
        self.stats.shape_misses += 1;
        let shaped = Arc::new(self.shape_uncached(text, style));
        if self.is_core_only()
            && self.fallback_shape_keys.len() < MAX_FALLBACK_KEYS
            && (shaped.has_missing_glyphs()
                || self.style_requests_unavailable_family(style)
                || self.east_asian_fallback_missing(text, style))
        {
            self.fallback_shape_keys.insert(key);
        }
        let _ = self
            .cache
            .insert_shaped(TextCacheKey::Shape(key), Arc::clone(&shaped));
        self.sync_cache_stats();
        shaped
    }

    /// 用 DirectWrite 文本布局校正单行字形的水平原点与总宽度。
    ///
    /// WinUI 的 `TextBlock` 按 DirectWrite 文本布局排布字形；`cosmic-text` 的
    /// 前进宽度累计在 14px 正文上与之一串可差零点几像素，并沿字串逐步累积。
    /// 该差异直接落在字形的亚像素相位上，会让整串标签的竖笔边缘相对参考
    /// 截图偏移。这里保持塑形（字形、簇、换行）不变，只把每个字形簇的水平
    /// 原点与布局宽度替换为 DirectWrite 的度量。
    ///
    /// 返回 `None` 表示 DirectWrite 不可用（非 Windows、字体缺失或簇数量
    /// 不一致），调用方应回退到 [`Self::shape`] 的原生结果。
    pub fn shape_laid_out(&mut self, text: &str, style: &TextStyle) -> Option<Arc<ShapedText>> {
        let _ = self.sync_shared_fonts();
        let mut style_hash = 0u64;
        style.hash_into(&mut style_hash);
        let key = (Self::hash_text(text), style_hash);
        if let Some(cached) = self.cache.get_shaped(TextCacheKey::Layout(key)) {
            return Some(cached);
        }
        let shaped = self.shape(text, style);
        #[cfg(all(windows, feature = "backend-directwrite"))]
        let corrected = if self.settings.letter_spacing != 0.0
            || style.letter_spacing != 0.0
            || shaped.line_count > 1
        {
            // DirectWrite 单行簇位置校正不接收字距参数且仅针对单行，其余情况保留 cosmic-text 结果。
            shaped
        } else {
            let face_id = shaped.faces.first().copied()?;
            let (family, weight) = {
                let face = self.font_system_mut().db().face(face_id)?;
                let resolved_weight = if style.weight != 0 {
                    style.weight
                } else {
                    face.weight.0
                };
                // 优先传递样式请求的精确光学子族名（如 `Segoe UI Variable Text`），
                // 使 DirectWrite 走与 WinUI 3 一致的光学实例与系统回退链（含 CJK 混排）。
                let resolved_family = match style.family.as_deref() {
                    Some(req) if !req.eq_ignore_ascii_case("monospace") => req.to_owned(),
                    _ => face.families.first().map(|(name, _)| name.clone())?,
                };
                (resolved_family, resolved_weight)
            };
            // `cluster` 是源字符串中的字节偏移；DirectWrite 的命中测试使用
            // UTF-16 下标，并且在非 BMP 字符前后两者并不等价，必须换算。
            let mut utf16_indices = Vec::with_capacity(shaped.glyphs.len());
            for glyph in &shaped.glyphs {
                let byte = usize::try_from(glyph.cluster).ok()?.min(text.len());
                let prefix = text.get(..byte)?;
                let index = prefix.encode_utf16().count();
                utf16_indices.push(u32::try_from(index).ok()?);
            }
            let (positions, width) = crate::directwrite::layout_cluster_positions(
                &family,
                weight,
                style.italic,
                style.font_size,
                text,
                &utf16_indices,
            )?;
            if positions.len() != shaped.glyphs.len() {
                return None;
            }
            let mut corrected = (*shaped).clone();
            for (glyph, x) in corrected.glyphs.iter_mut().zip(positions) {
                glyph.x = x;
            }
            corrected.width = width;
            Arc::new(corrected)
        };
        #[cfg(not(all(windows, feature = "backend-directwrite")))]
        let corrected = shaped;
        let _ = self
            .cache
            .insert_shaped(TextCacheKey::Layout(key), Arc::clone(&corrected));
        self.sync_cache_stats();
        Some(corrected)
    }

    /// 按文本段顺序返回塑形 `text` 所用到的系统字体族名称。
    ///
    /// 回退链对外部不可见：请求 UI 字体并不能说明 CJK 部分最终落在了
    /// `Microsoft YaHei UI` 还是阿拉伯文落在了 `Segoe UI`。字体检查器页面
    /// 需要此信息，因此直接从渲染器绘制的同一塑形段中提取。
    ///
    #[must_use]
    pub fn resolved_families(&mut self, text: &str, style: &TextStyle) -> Vec<String> {
        let shaped = self.shape(text, style);
        let ids = shaped.faces.clone();
        let db = self.font_system_mut().db_mut();
        let mut out: Vec<String> = Vec::new();
        for id in ids {
            let Some(face) = db.face(id) else {
                continue;
            };
            let name = face.families.first().map_or_else(
                || face.post_script_name.clone(),
                |(family, _)| family.clone(),
            );
            if !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }

    fn shape_uncached(&mut self, text: &str, style: &TextStyle) -> ShapedText {
        if text.is_empty() {
            return ShapedText::default();
        }
        self.prepare_buffer(text, style);
        let default_line_height = self.effective_metrics(style).line_height;
        let bidi_enabled = self.settings.bidi;
        let buffer = self.buffer.as_ref().expect("prepared");
        Self::extract(buffer, text, style, bidi_enabled, default_line_height)
    }

    /// 从已塑形的缓冲区中提取已定位的字形。
    ///
    /// 单行路径与折行路径共用：两者都会生成已完成塑形的 `Buffer`，且都需要
    /// 相同的字形提取逻辑。二者的区别仅在于缓冲区是否设置了宽度限制。
    fn extract(
        buffer: &Buffer,
        text: &str,
        _style: &TextStyle,
        bidi_enabled: bool,
        default_line_height: f32,
    ) -> ShapedText {
        let mut faces: Vec<fontdb::ID> = Vec::new();
        let mut glyphs = Vec::with_capacity(text.len());
        let mut width: f32 = 0.0;
        let mut height: f32 = 0.0;
        let mut line_count = 0u32;
        let mut first_baseline = 0.0;
        let mut line_height = default_line_height;
        let mut ascent = 0.0;
        let mut descent = 0.0;
        let line_starts = source_line_starts(text);

        for run in buffer.layout_runs() {
            let line_base = line_starts.get(run.line_i).copied().unwrap_or(0);
            line_count += 1;
            line_height = run.line_height;
            if line_count == 1 {
                first_baseline = run.line_y;
                ascent = run.line_y - run.line_top;
                descent = run.line_height - ascent;
            }
            width = width.max(run.line_w);
            height = height.max(run.line_y + (run.line_height - ascent).max(0.0));

            let mut run_glyphs: Vec<PositionedGlyph> = Vec::with_capacity(run.glyphs.len());
            for g in run.glyphs {
                let face_index = match faces.iter().position(|f| *f == g.font_id) {
                    Some(i) => i,
                    None => {
                        faces.push(g.font_id);
                        faces.len() - 1
                    }
                };
                run_glyphs.push(PositionedGlyph {
                    glyph_id: g.glyph_id,
                    face_index: u16::try_from(face_index).unwrap_or(0),
                    // HarfBuzz（通过 rustybuzz）将附加符号（mark）定位在文本段画笔流之外：
                    // 阿拉伯文音符、泰文声调符号或越南文双变音符的真实位置保存在
                    // `x_offset`/`y_offset`（以 em 为单位）中。忽略它们会导致所有附加符号
                    // 塌陷到基线上并叠在基础字母上方。
                    x: g.x + g.font_size * g.x_offset,
                    // 字形基线，相对于文本框顶部。
                    y: run.line_y + g.y - g.font_size * g.y_offset,
                    w: g.w,
                    font_size: g.font_size,
                    cluster: u32::try_from(line_base + g.start).unwrap_or(u32::MAX),
                    level: if bidi_enabled { g.level.number() } else { 0 },
                    _pad: [0; 3],
                });
            }

            if !bidi_enabled {
                // 禁用双向文本重排时按源文本逻辑顺序（cluster 递增）排布，并自左向右累加坐标
                run_glyphs.sort_by_key(|g| g.cluster);
                let mut cur_x = 0.0;
                for g in &mut run_glyphs {
                    g.x = cur_x;
                    cur_x += g.w;
                }
            }

            glyphs.extend(run_glyphs);
        }

        ShapedText {
            faces,
            glyphs,
            width,
            height: if height > 0.0 { height } else { line_height },
            line_height,
            ascent,
            descent,
            line_count,
            first_baseline,
        }
    }

    /// 对 `text` 进行塑形并按 `max_width` 折行，返回每条折行后的已定位字形。
    pub fn shape_wrapped(
        &mut self,
        text: &str,
        style: &TextStyle,
        max_width: f32,
    ) -> Arc<ShapedText> {
        let _ = self.sync_shared_fonts();
        let mut style_hash = 0u64;
        style.hash_into(&mut style_hash);
        let safe_width = sanitize_max_width(max_width, 1.0);
        let width_key = (safe_width * 4.0).round() as u32;
        let wrapped_hash = style_hash ^ u64::from(width_key).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let key = (Self::hash_text(text), wrapped_hash);
        if let Some(cached) = self.cache.get_shaped(TextCacheKey::Shape(key)) {
            self.stats.shape_hits += 1;
            return cached;
        }
        self.stats.shape_misses += 1;
        let shaped = Arc::new(self.shape_wrapped_uncached(text, style, width_key as f32 * 0.25));
        if self.is_core_only()
            && self.fallback_shape_keys.len() < MAX_FALLBACK_KEYS
            && (shaped.has_missing_glyphs()
                || self.style_requests_unavailable_family(style)
                || self.east_asian_fallback_missing(text, style))
        {
            self.fallback_shape_keys.insert(key);
        }
        let _ = self
            .cache
            .insert_shaped(TextCacheKey::Shape(key), Arc::clone(&shaped));
        self.sync_cache_stats();
        shaped
    }

    fn shape_wrapped_uncached(
        &mut self,
        text: &str,
        style: &TextStyle,
        max_width: f32,
    ) -> ShapedText {
        if text.is_empty() {
            return ShapedText::default();
        }
        let metrics = self.effective_metrics(style);
        self.ensure_buffer(metrics);
        let wrap = match self.settings.line_break {
            // 优先按词折行；遇到超长无空格 token（如 URL）回退到字形断行，杜绝卡片越界溢出。
            LineBreakMode::Word => cosmic_text::Wrap::WordOrGlyph,
            LineBreakMode::Anywhere => cosmic_text::Wrap::Glyph,
            LineBreakMode::None => cosmic_text::Wrap::None,
        };
        let width_limit =
            (self.settings.line_break != LineBreakMode::None).then(|| max_width.max(1.0));
        let bidi_enabled = self.settings.bidi;
        let attrs = self.attrs(style);
        let buffer = self.buffer.as_mut().expect("buffer just created");
        buffer.set_wrap(wrap);
        buffer.set_size(width_limit, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        Self::extract(buffer, text, style, bidi_enabled, metrics.line_height)
    }

    /// 将 `text` 按 `max_width` 折行（带缓存）。宽度量化为 ¼ px，
    /// 使平滑缩放面板时能够复用缓存结果。
    pub fn wrap(&mut self, text: &str, style: &TextStyle, max_width: f32) -> Arc<WrappedText> {
        let _ = self.sync_shared_fonts();
        let mut style_hash = 0u64;
        style.hash_into(&mut style_hash);
        let safe_width = sanitize_max_width(max_width, 0.0);
        let width_key = (safe_width * 4.0).round() as u32;
        let key = (Self::hash_text(text), style_hash, width_key);
        if let Some(cached) = self.cache.get_wrapped(TextCacheKey::Wrap(key)) {
            self.stats.wrap_hits += 1;
            return cached;
        }
        self.stats.wrap_misses += 1;
        let (wrapped, has_missing) =
            self.wrap_uncached_with_missing(text, style, width_key as f32 * 0.25);
        if self.is_core_only()
            && self.fallback_wrap_keys.len() < MAX_FALLBACK_KEYS
            && (has_missing
                || self.style_requests_unavailable_family(style)
                || self.east_asian_fallback_missing(text, style))
        {
            self.fallback_wrap_keys.insert(key);
        }
        let wrapped = Arc::new(wrapped);
        let _ = self
            .cache
            .insert_wrapped(TextCacheKey::Wrap(key), Arc::clone(&wrapped));
        self.sync_cache_stats();
        wrapped
    }

    #[cfg(test)]
    fn wrap_uncached(&mut self, text: &str, style: &TextStyle, max_width: f32) -> WrappedText {
        self.wrap_uncached_with_missing(text, style, max_width).0
    }

    fn wrap_uncached_with_missing(
        &mut self,
        text: &str,
        style: &TextStyle,
        max_width: f32,
    ) -> (WrappedText, bool) {
        let metrics = self.effective_metrics(style);
        if text.is_empty() {
            return (
                WrappedText {
                    lines: Vec::new(),
                    width: 0.0,
                    height: 0.0,
                    line_height: metrics.line_height,
                },
                false,
            );
        }
        self.ensure_buffer(metrics);
        let wrap = match self.settings.line_break {
            // 优先按词折行；遇到超长无空格 token（如 URL）回退到字形断行，杜绝卡片越界溢出。
            LineBreakMode::Word => cosmic_text::Wrap::WordOrGlyph,
            LineBreakMode::Anywhere => cosmic_text::Wrap::Glyph,
            LineBreakMode::None => cosmic_text::Wrap::None,
        };
        let width_limit =
            (self.settings.line_break != LineBreakMode::None).then(|| max_width.max(1.0));
        let attrs = self.attrs(style);
        let buffer = self.buffer.as_mut().expect("buffer just created");
        buffer.set_wrap(wrap);
        buffer.set_size(width_limit, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut lines = Vec::new();
        let mut height: f32 = 0.0;
        let mut width: f32 = 0.0;
        let mut line_height = metrics.line_height;
        let mut has_missing = false;
        let line_starts = source_line_starts(text);
        for run in buffer.layout_runs() {
            if !has_missing && run.glyphs.iter().any(|g| g.glyph_id == 0) {
                has_missing = true;
            }
            let run_line_h = if run.line_height.is_finite() && run.line_height > 0.0 {
                run.line_height
            } else {
                metrics.line_height
            };
            let run_w = if run.line_w.is_finite() {
                run.line_w.max(0.0)
            } else {
                0.0
            };
            let run_top = if run.line_top.is_finite() {
                run.line_top.max(0.0)
            } else {
                0.0
            };
            let run_baseline = if run.line_y.is_finite() {
                run.line_y
            } else {
                0.0
            };
            line_height = run_line_h;
            height = height.max(run_top + run_line_h);
            width = width.max(run_w);
            let line_base = line_starts.get(run.line_i).copied().unwrap_or(0);
            // `run.glyphs` 在 RTL / BiDi 段落中按视觉顺序排列，直接取首尾会导致
            // `first.start > last.end`；此处扫描整行取逻辑最小起点与最大终点，
            // 并对齐至合法 UTF-8 字符边界，确保 `start <= end <= text.len()` 恒成立。
            let (rel_start, rel_end) = if run.glyphs.is_empty() {
                (0, 0)
            } else {
                let mut min_start = usize::MAX;
                let mut max_end = 0usize;
                for g in run.glyphs {
                    min_start = min_start.min(g.start);
                    max_end = max_end.max(g.end);
                }
                (min_start, max_end)
            };
            let start = floor_utf8_boundary(text, line_base.saturating_add(rel_start));
            let end = floor_utf8_boundary(text, line_base.saturating_add(rel_end)).max(start);
            lines.push(TextLine {
                start: u32::try_from(start).unwrap_or(u32::MAX),
                end: u32::try_from(end).unwrap_or(u32::MAX),
                width: run_w,
                baseline: run_baseline,
            });
        }
        (
            WrappedText {
                lines,
                width,
                height,
                line_height,
            },
            has_missing,
        )
    }

    /// 对 `text` 进行塑形，并在超出 `max_width` 时以 `…` 省略截断。
    ///
    /// 结果按 `(text_hash, style_hash, width_key)` 缓存在 `elide_cache` 中，确保稳态帧 100% 命中；
    /// 截断位置优先基于已塑形字形步进线性前向计算，且中间试探绝不写入主 `shape_cache`。
    pub fn shape_elided(
        &mut self,
        text: &str,
        style: &TextStyle,
        max_width: f32,
    ) -> Arc<ShapedText> {
        let _ = self.sync_shared_fonts();
        let mut style_hash = 0u64;
        style.hash_into(&mut style_hash);
        let max_width = sanitize_max_width(max_width, 0.0);
        let width_key = (max_width * 4.0).round() as u32;
        let elide_key = (Self::hash_text(text), style_hash, width_key);
        if let Some(cached) = self.cache.get_shaped(TextCacheKey::Elide(elide_key)) {
            self.stats.shape_hits += 1;
            return cached;
        }

        let shaped = self.shape(text, style);
        let result = if shaped.width <= max_width || shaped.glyphs.is_empty() {
            shaped
        } else {
            let dots = self.measure("\u{2026}", style).x;
            let (cut, _) =
                self.elision_cut_with_shaped(text, style, max_width, dots, Some(&shaped));
            if cut == 0 {
                self.shape("\u{2026}", style)
            } else if cut >= text.len() {
                shaped
            } else {
                // 使用无缓存塑形避免将临时截断文本写入主 `shape_cache`，
                // 并在罕见字偶距导致总宽微超时逐字符回退确保不越界。
                let mut current_cut = cut;
                loop {
                    if current_cut == 0 {
                        break self.shape("\u{2026}", style);
                    }
                    let elided = format!("{}\u{2026}", text.get(..current_cut).unwrap_or(""));
                    let candidate = self.shape_uncached(&elided, style);
                    if candidate.width <= max_width {
                        break Arc::new(candidate);
                    }
                    let prev = text
                        .get(..current_cut)
                        .unwrap_or("")
                        .char_indices()
                        .next_back()
                        .map_or(0, |(idx, _)| idx);
                    if prev == current_cut {
                        break Arc::new(candidate);
                    }
                    current_cut = prev;
                }
            }
        };

        if self.is_core_only()
            && self.fallback_elide_keys.len() < MAX_FALLBACK_KEYS
            && (result.has_missing_glyphs()
                || self.style_requests_unavailable_family(style)
                || self.east_asian_fallback_missing(text, style))
        {
            self.fallback_elide_keys.insert(elide_key);
        }
        let _ = self
            .cache
            .insert_shaped(TextCacheKey::Elide(elide_key), Arc::clone(&result));
        self.sync_cache_stats();
        result
    }

    /// 对 `text` 折行并限制在 `max_lines` 行以内，超出时在末行执行省略截断。
    pub fn wrap_clamped(
        &mut self,
        text: &str,
        style: &TextStyle,
        max_width: f32,
        max_lines: usize,
    ) -> Arc<WrappedText> {
        if max_lines == 0 {
            return self.wrap(text, style, max_width);
        }
        let _ = self.sync_shared_fonts();
        let mut style_hash = 0u64;
        style.hash_into(&mut style_hash);
        let max_width = sanitize_max_width(max_width, 0.0);
        let width_key = (max_width * 4.0).round() as u32;
        let clamped_style_hash =
            style_hash ^ (max_lines as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let text_hash = Self::hash_text(text);
        let clamped_key = (text_hash, clamped_style_hash, width_key);
        if let Some(cached) = self.cache.get_wrapped(TextCacheKey::Wrap(clamped_key)) {
            self.stats.wrap_hits += 1;
            return cached;
        }

        let wrapped = self.wrap(text, style, max_width);
        if wrapped.lines.len() <= max_lines {
            if self.is_core_only()
                && self.fallback_wrap_keys.len() < MAX_FALLBACK_KEYS
                && self
                    .fallback_wrap_keys
                    .contains(&(text_hash, style_hash, width_key))
            {
                self.fallback_wrap_keys.insert(clamped_key);
            }
            let _ = self
                .cache
                .insert_wrapped(TextCacheKey::Wrap(clamped_key), Arc::clone(&wrapped));
            self.sync_cache_stats();
            return wrapped;
        }
        let mut out = (*wrapped).clone();
        out.lines.truncate(max_lines);
        let Some(last) = out.lines.last_mut() else {
            return Arc::new(out);
        };
        let start = floor_utf8_boundary(text, usize::try_from(last.start).unwrap_or(0));
        let tail = text.get(start..).unwrap_or("");
        let dots = self.measure("\u{2026}", style).x;
        let (cut, visible_width) = self.elision_cut_with_shaped(tail, style, max_width, dots, None);
        let end = floor_utf8_boundary(text, start.saturating_add(cut)).max(start);
        last.start = u32::try_from(start).unwrap_or(u32::MAX);
        last.end = u32::try_from(end).unwrap_or(u32::MAX);
        let line_w = visible_width + dots;
        last.width = if line_w.is_finite() {
            line_w.max(0.0)
        } else {
            0.0
        };
        out.width = out.lines.iter().map(|line| line.width).fold(0.0, f32::max);
        out.height = out.lines.len() as f32 * out.line_height;
        let out = Arc::new(out);
        if self.is_core_only()
            && self.fallback_wrap_keys.len() < MAX_FALLBACK_KEYS
            && self
                .fallback_wrap_keys
                .contains(&(text_hash, style_hash, width_key))
        {
            self.fallback_wrap_keys.insert(clamped_key);
        }
        let _ = self
            .cache
            .insert_wrapped(TextCacheKey::Wrap(clamped_key), Arc::clone(&out));
        self.sync_cache_stats();
        out
    }

    /// 在同一缓冲区中以分段样式排版 `text`。
    ///
    /// 每个 span 成为一个 `Attrs` 文本段，使 14 px 段落中的加粗词与段落共享基线，
    /// 而非单独塑形后强行拼贴。span 之间的空隙回退到 `base` 样式。
    ///
    pub fn shape_rich(
        &mut self,
        text: &str,
        base: &TextStyle,
        spans: &[TextSpan],
        max_width: Option<f32>,
    ) -> Arc<ShapedText> {
        if text.is_empty() {
            return Arc::new(ShapedText::default());
        }
        let _ = self.sync_shared_fonts();
        const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const FNV_PRIME: u64 = 0x100_0000_01b3;
        let mut style_hash = FNV_OFFSET;
        base.hash_into(&mut style_hash);
        style_hash = style_hash.wrapping_mul(FNV_PRIME) ^ (spans.len() as u64);
        for span in spans {
            // 塑形几何仅取决于字节范围与字体样式，排除颜色、背景、下划线、删除线、dim 与 link_id，
            // 使纯着色变化保持近 100% 塑形缓存命中；顺序混入避免单 span 与 base 同样式时异或抵消。
            style_hash = style_hash.wrapping_mul(FNV_PRIME) ^ (span.range.start as u64);
            style_hash = style_hash.wrapping_mul(FNV_PRIME) ^ (span.range.end as u64);
            span.style.hash_into(&mut style_hash);
        }
        let max_width = max_width
            .filter(|w| w.is_finite())
            .map(|w| sanitize_max_width(w, 1.0));
        let width_key = max_width.map_or(0, |width| (width * 4.0).round() as u32);
        style_hash = style_hash.wrapping_mul(FNV_PRIME) ^ u64::from(width_key);
        let key = (Self::hash_text(text), style_hash);
        if let Some(cached) = self.cache.get_shaped(TextCacheKey::Shape(key)) {
            self.stats.shape_hits += 1;
            return cached;
        }
        self.stats.shape_misses += 1;

        // 先收集逻辑文本段及其对应的东亚绑定族名，再构建借用它们的 `Attrs` 列表，
        // 确保富文本路径与普通文本路径 100% 共用同一套东亚分段与 CJK 字体绑定规则。
        let metrics = self.effective_metrics(base);
        let mut raw_runs: Vec<(&str, &TextStyle, Option<Metrics>, Option<String>)> = Vec::new();
        let mut cursor = 0usize;
        for span in spans {
            // 将 span 边界向下对齐到合法 UTF-8 字符边界，避免调用方传入非字符边界
            // 导致 `cursor` 停留在多字节字符中间、进而静默丢弃后续全部文本。
            let start = floor_utf8_boundary(text, span.range.start.min(text.len()));
            let end = floor_utf8_boundary(text, span.range.end.min(text.len()));
            // 忽略空范围或倒置范围（`start >= end`），避免提前输出间隙却未推进 `cursor` 造成重复文本。
            if end <= start {
                continue;
            }
            if start > cursor {
                if let Some(gap) = text.get(cursor..start) {
                    let ea = self.resolve_east_asian_family(gap, base).map(str::to_owned);
                    raw_runs.push((gap, base, None, ea));
                }
            }
            if end > start {
                if let Some(slice) = text.get(start..end) {
                    let span_metrics = self.effective_metrics(&span.style);
                    let custom_metrics = if (span_metrics.font_size - metrics.font_size).abs()
                        > 1e-3
                        || (span_metrics.line_height - metrics.line_height).abs() > 1e-3
                    {
                        Some(span_metrics)
                    } else {
                        None
                    };
                    let ea = self
                        .resolve_east_asian_family(slice, &span.style)
                        .map(str::to_owned);
                    raw_runs.push((slice, &span.style, custom_metrics, ea));
                }
            }
            cursor = end.max(cursor);
        }
        if cursor < text.len() {
            if let Some(gap) = text.get(cursor..) {
                let ea = self.resolve_east_asian_family(gap, base).map(str::to_owned);
                raw_runs.push((gap, base, None, ea));
            }
        }
        if raw_runs.is_empty() {
            let ea = self
                .resolve_east_asian_family(text, base)
                .map(str::to_owned);
            raw_runs.push((text, base, None, ea));
        }
        let mut runs: Vec<(&str, Attrs<'_>)> = Vec::with_capacity(raw_runs.len());
        for (slice, run_style, custom_metrics, east_asian) in &raw_runs {
            let mut base_attrs = self.attrs(run_style);
            if let Some(m) = *custom_metrics {
                base_attrs = base_attrs.metrics(m);
            }
            if let Some(cjk_family) = east_asian.as_deref() {
                for (segment, is_ea) in split_east_asian(slice) {
                    let seg_attrs = if is_ea {
                        base_attrs.clone().family(Family::Name(cjk_family))
                    } else {
                        base_attrs.clone()
                    };
                    runs.push((segment, seg_attrs));
                }
            } else {
                runs.push((*slice, base_attrs));
            }
        }
        let default = self.attrs(base);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        let wrap = match self.settings.line_break {
            // 优先按词折行；遇到超长无空格 token（如 URL）回退到字形断行，杜绝卡片越界溢出。
            LineBreakMode::Word => cosmic_text::Wrap::WordOrGlyph,
            LineBreakMode::Anywhere => cosmic_text::Wrap::Glyph,
            LineBreakMode::None => cosmic_text::Wrap::None,
        };
        buffer.set_wrap(wrap);
        if self.settings.line_break != LineBreakMode::None {
            buffer.set_size(max_width.map(|width| width.max(1.0)), None);
        }
        buffer.set_rich_text(runs, &default, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        let shaped = Arc::new(Self::extract(
            &buffer,
            text,
            base,
            self.settings.bidi,
            metrics.line_height,
        ));
        if self.is_core_only()
            && (shaped.has_missing_glyphs()
                || self.style_requests_unavailable_family(base)
                || self.east_asian_fallback_missing(text, base)
                || spans.iter().any(|span| {
                    self.style_requests_unavailable_family(&span.style)
                        || text
                            .get(span.range.start.min(text.len())..span.range.end.min(text.len()))
                            .is_some_and(|slice| {
                                self.east_asian_fallback_missing(slice, &span.style)
                            })
                }))
        {
            self.fallback_shape_keys.insert(key);
        }
        let _ = self
            .cache
            .insert_shaped(TextCacheKey::Shape(key), Arc::clone(&shaped));
        self.sync_cache_stats();
        shaped
    }

    /// 基于已塑形单行 LTR 字形步进执行线性前向截断，返回 `(cut_byte, prefix_width)`；
    /// 遇到多行、RTL 或非单调簇顺序时返回 `None`，由调用方回退至无污染二分查找。
    fn linear_elision_cut(text: &str, shaped: &ShapedText, budget: f32) -> Option<(usize, f32)> {
        if text.is_empty() || budget <= 0.0 {
            return Some((0, 0.0));
        }
        if shaped.line_count > 1
            || shaped.glyphs.iter().any(PositionedGlyph::is_rtl)
            || shaped
                .glyphs
                .windows(2)
                .any(|w| w[1].cluster < w[0].cluster)
        {
            return None;
        }
        let mut best_cut = 0usize;
        let mut best_width = 0.0f32;
        let mut acc = 0.0f32;
        let mut idx = 0usize;
        let glyphs = &shaped.glyphs;
        while idx < glyphs.len() {
            let cluster = glyphs[idx].cluster;
            let mut cluster_advance = 0.0f32;
            while idx < glyphs.len() && glyphs[idx].cluster == cluster {
                cluster_advance += glyphs[idx].w;
                idx += 1;
            }
            acc += cluster_advance;
            if acc > budget {
                break;
            }
            let next_byte = if idx < glyphs.len() {
                (glyphs[idx].cluster as usize).min(text.len())
            } else {
                text.len()
            };
            if next_byte >= best_cut && text.is_char_boundary(next_byte) {
                best_cut = next_byte;
                best_width = acc;
            }
        }
        Some((best_cut, best_width))
    }

    /// 计算使 `prefix + …` 恰好容纳于 `max_width` 内所需截断的 `(cut_byte, prefix_width)`。
    ///
    /// 优先利用已有（或单次无缓存）塑形结果的字形步进执行线性前向截断；
    /// 复杂多行/RTL 回退分支改用 `shape_uncached` 二分试探，彻底避免试探前缀污染 `shape_cache`。
    fn elision_cut_with_shaped(
        &mut self,
        text: &str,
        style: &TextStyle,
        max_width: f32,
        dots: f32,
        shaped: Option<&ShapedText>,
    ) -> (usize, f32) {
        if text.is_empty() || max_width <= 0.0 || dots > max_width {
            return (0, 0.0);
        }
        let budget = max_width - dots;
        if let Some(existing) = shaped {
            if let Some(linear) = Self::linear_elision_cut(text, existing, budget) {
                return linear;
            }
        } else {
            let single = self.shape_uncached(text, style);
            if let Some(linear) = Self::linear_elision_cut(text, &single, budget) {
                return linear;
            }
        }

        let mut boundaries: Vec<usize> = text.char_indices().map(|(index, _)| index).collect();
        boundaries.push(text.len());
        let chars = boundaries.len() - 1;
        let (mut low, mut high) = (0usize, chars + 1);
        let mut best_width = 0.0f32;
        while low < high {
            let mid = (low + high) / 2;
            let width = if mid == 0 {
                0.0
            } else {
                self.shape_uncached(text.get(..boundaries[mid]).unwrap_or(""), style)
                    .width
            };
            if width + dots <= max_width {
                best_width = width;
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        let best = low.saturating_sub(1).min(chars);
        let cut = boundaries.get(best).copied().unwrap_or(0);
        if cut == 0 {
            (0, 0.0)
        } else {
            (cut, best_width)
        }
    }

    /// 仅测量尺寸而不保留已塑形的字形（仍走缓存）。
    pub fn measure(&mut self, text: &str, style: &TextStyle) -> Vec2 {
        let shaped = self.shape(text, style);
        Vec2::new(shaped.width, shaped.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 东亚文字检测的测试夹具。它们必须是真的 CJK 文本——换成拉丁字母
    // 就没有被测对象了，因此逐条认证为例外。
    const MIXED: &str = "启动 universal-3d 预设"; // lang-ok: CJK fixture for East Asian run detection
    const HAN_HEAD: &str = "启动"; // lang-ok: CJK fixture for East Asian run detection
    const HAN_TAIL: &str = "预设"; // lang-ok: CJK fixture for East Asian run detection
    const HAN_PUNCT: &str = "启动。预设"; // lang-ok: CJK fixture for East Asian run detection
    const HAN_ONLY: &str = "启动预设"; // lang-ok: CJK fixture for script detection
    const JAPANESE: &str = "設定と地域"; // lang-ok: CJK fixture for script detection
    const KOREAN: &str = "설정과 지역"; // lang-ok: CJK fixture for script detection
    const LATIN_ONLY: &str = "只有拉丁 ASCII"; // lang-ok: CJK fixture for script detection

    fn engine() -> TextEngine {
        TextEngine::new()
    }

    #[test]
    fn east_asian_text_is_split_into_contiguous_runs() {
        let pieces = split_east_asian(MIXED);
        assert_eq!(pieces.len(), 3);
        assert!(pieces[0].1, "a Han run must be marked as East Asian");
        assert_eq!(pieces[0].0, HAN_HEAD);
        assert!(!pieces[1].1, "a Latin run must not be marked as East Asian");
        assert_eq!(pieces[1].0, " universal-3d ");
        assert!(pieces[2].1);
        assert_eq!(pieces[2].0, HAN_TAIL);
    }

    #[test]
    fn chinese_punctuation_stays_with_its_han_run() {
        let pieces = split_east_asian(HAN_PUNCT);
        assert_eq!(
            pieces.len(),
            1,
            "Chinese punctuation must stay in the same run as its neighbours"
        );
        assert!(pieces[0].1);
    }

    #[test]
    fn the_family_follows_the_scripts_inside_the_text() {
        let all_available = |_: &str| true;
        #[cfg(windows)]
        let (zh, ja, ko) = (MS_YAHEI_UI, YU_GOTHIC_UI, MALGUN_GOTHIC);
        #[cfg(not(windows))]
        let (zh, ja, ko) = (NOTO_SANS_CJK_SC, NOTO_SANS_CJK_JP, NOTO_SANS_CJK_KR);

        assert_eq!(east_asian_family(HAN_ONLY, all_available), Some(zh));
        assert_eq!(east_asian_family(JAPANESE, all_available), Some(ja));
        assert_eq!(east_asian_family(KOREAN, all_available), Some(ko));
        assert_eq!(east_asian_family(LATIN_ONLY, all_available), Some(zh));
    }

    #[test]
    fn a_missing_family_falls_back_to_the_next_available_one() {
        #[cfg(windows)]
        let ja_family = YU_GOTHIC_UI;
        #[cfg(not(windows))]
        let ja_family = NOTO_SANS_CJK_JP;

        let japanese_only = |family: &str| family == ja_family;
        assert_eq!(east_asian_family(HAN_ONLY, japanese_only), Some(ja_family));
        let none_available = |_: &str| false;
        assert_eq!(east_asian_family(HAN_ONLY, none_available), None);
    }

    #[test]
    fn windows_mono_family_follows_fallback_chain() {
        // 全部已安装时首选 Cascadia Mono。
        assert_eq!(select_windows_mono_family(|_| true), "Cascadia Mono");
        // 缺少 Cascadia Mono 时回退到 Consolas。
        assert_eq!(
            select_windows_mono_family(|f| matches!(f, "Consolas" | "Courier New")),
            "Consolas"
        );
        // 缺少前两项时回退到 Courier New。
        assert_eq!(
            select_windows_mono_family(|f| f == "Courier New"),
            "Courier New"
        );
        // 全部缺失时回退到首选项 Cascadia Mono，保持与 Linux 探测链一致的兜底契约。
        assert_eq!(select_windows_mono_family(|_| false), "Cascadia Mono");
    }

    #[cfg(windows)]
    #[test]
    fn chinese_headings_use_yahei_not_a_japanese_or_calligraphic_face() {
        // 回归防线：塑形器的自动回退按「字重距离」挑字体，
        // 半粗（600）会命中带 600 字重的 `Yu Gothic UI`，
        // 使中文标题渲染成日文或楷体——与 Windows 11 原生界面一眼可辨。
        let mut e = engine();
        let style = TextStyle::sized(28.0);
        let family = e.resolved_families(HAN_ONLY, &style);
        assert!(
            family.iter().any(|f| f == MS_YAHEI_UI),
            "Chinese text must land on {MS_YAHEI_UI}, actual {family:?}"
        );
        assert!(
            !family
                .iter()
                .any(|f| f.contains("Yu Gothic") || f.contains("LXGW")),
            "Chinese text must not land on a Japanese or calligraphic face, actual {family:?}"
        );
    }

    #[test]
    fn shaping_produces_one_glyph_per_visible_character() {
        let mut e = engine();
        let style = TextStyle::sized(16.0);
        let shaped = e.shape("Hello", &style);
        assert_eq!(shaped.glyphs.len(), 5);
        assert!(shaped.width > 10.0, "width = {}", shaped.width);
        assert_eq!(shaped.line_count, 1);
        assert!(shaped.first_baseline > 0.0);
    }

    #[test]
    fn shape_cache_returns_the_same_arc() {
        let mut e = engine();
        let style = TextStyle::sized(16.0);
        let a = e.shape("cache me", &style);
        let b = e.shape("cache me", &style);
        assert!(Arc::ptr_eq(&a, &b), "second call must hit the cache");
        assert_eq!(e.stats().shape_hits, 1);
        assert_eq!(e.stats().shape_misses, 1);
    }

    #[test]
    fn different_style_is_a_different_cache_entry() {
        let mut e = engine();
        let a = e.shape("same text", &TextStyle::sized(12.0));
        let b = e.shape("same text", &TextStyle::sized(24.0));
        assert!(!Arc::ptr_eq(&a, &b));
        assert!(b.width > a.width);
        assert_eq!(e.stats().shape_misses, 2);
    }

    #[test]
    fn eliding_stays_within_the_width_and_ends_with_a_dot() {
        let mut e = engine();
        let style = TextStyle::sized(16.0);
        let full = e.shape("M M M M M M M M M", &style);
        let limit = full.width * 0.5;
        let elided = e.shape_elided("M M M M M M M M M", &style, limit);
        assert!(elided.width <= limit + 0.5, "width = {}", elided.width);
        assert!(elided.glyphs.len() < full.glyphs.len());
        let last = elided.glyphs.last().expect("glyphs");
        assert_eq!(last.cluster, (elided.glyphs.len() - 1) as u32);
    }

    #[test]
    fn text_that_fits_is_not_elided() {
        let mut e = engine();
        let style = TextStyle::sized(16.0);
        let shaped = e.shape_elided("ok", &style, 500.0);
        assert_eq!(shaped.glyphs.len(), 2);
    }

    #[test]
    fn clamping_limits_lines_and_keeps_the_paragraph_width() {
        let mut e = engine();
        let style = TextStyle::sized(16.0);
        let text = "one two three four five six seven eight nine ten";
        let wrapped = e.wrap(text, &style, 60.0);
        assert!(wrapped.lines.len() > 2);
        let clamped = e.wrap_clamped(text, &style, 60.0, 2);
        assert_eq!(clamped.lines.len(), 2);
        assert!(clamped.lines[1].width <= 60.5);
        assert_eq!(
            e.wrap_clamped(text, &style, 60.0, 0).lines.len(),
            wrapped.lines.len()
        );
    }

    #[test]
    fn rich_spans_lay_out_in_one_run() {
        let mut e = engine();
        let base = TextStyle::sized(14.0);
        let bold = TextStyle {
            weight: 700,
            ..base.clone()
        };
        let spans = [TextSpan::new(0..1, bold.clone(), Token::PRIMARY)];
        let shaped = e.shape_rich("a b", &base, &spans, None);
        assert_eq!(shaped.glyphs.len(), 3);
        assert_eq!(shaped.line_count, 1);
        assert!(shaped.width > 0.0);

        // 仅变更颜色/装饰属性时应直接命中塑形缓存（零重新塑形）。
        let hits_before = e.stats().shape_hits;
        let recolored = [TextSpan::new(0..1, bold, [255, 80, 40, 255])
            .with_background(Token::CODE_BG)
            .with_underline(true)
            .with_strikethrough(true)
            .with_dim(true)
            .with_link_id(9)];
        let shaped_again = e.shape_rich("a b", &base, &recolored, None);
        assert!(Arc::ptr_eq(&shaped, &shaped_again));
        assert_eq!(e.stats().shape_hits, hits_before + 1);
    }

    /// 缺失字体族与空字体族是不同的样式。
    ///
    /// 字体族此前仅按字节混入哈希，导致 `family: None` 与 `family: Some("")`
    /// 哈希相同并共享缓存条目：返回了错误的塑形结果。
    ///
    #[test]
    fn an_absent_family_is_not_an_empty_family() {
        let mut e = engine();
        let without = e.shape("same text", &TextStyle::sized(12.0));
        let mut empty_style = TextStyle::sized(12.0);
        empty_style.family = Some(String::new());
        let empty = e.shape("same text", &empty_style);
        assert!(
            !Arc::ptr_eq(&without, &empty),
            "the two styles must not share a cache entry"
        );
        assert_eq!(e.stats().shape_misses, 2);
    }

    #[test]
    fn empty_text_shapes_to_nothing() {
        let mut e = engine();
        let shaped = e.shape("", &TextStyle::default());
        assert!(shaped.is_empty());
        assert_eq!(shaped.height, 0.0);
    }

    #[test]
    fn multiline_text_reports_the_right_line_count() {
        let mut e = engine();
        let shaped = e.shape("one\ntwo\nthree", &TextStyle::sized(14.0));
        assert_eq!(shaped.line_count, 3);
        assert!(shaped.height >= shaped.line_height * 2.5);
    }

    #[test]
    fn cjk_text_shapes_without_panicking() {
        let mut e = engine();
        let shaped = e.shape("中文排版测试", &TextStyle::sized(16.0)); // lang-ok: CJK shaping sample
        assert_eq!(shaped.glyphs.len(), 6, "one glyph per CJK character");
        assert!(shaped.width > 0.0);
    }

    #[test]
    fn wrapping_splits_at_word_boundaries() {
        let mut e = engine();
        let style = TextStyle::sized(14.0);
        let text = "the quick brown fox jumps over the lazy dog";
        let full = e.measure(text, &style);
        let wrapped = e.wrap(text, &style, full.x * 0.45);
        assert!(wrapped.lines.len() >= 2, "lines = {}", wrapped.lines.len());
        for line in &wrapped.lines {
            assert!(
                line.width <= full.x * 0.45 + 2.0,
                "line wider than the limit: {}",
                line.width
            );
            assert!(line.end >= line.start);
        }
    }

    #[test]
    fn wrap_cache_is_keyed_by_width_bucket() {
        let mut e = engine();
        let style = TextStyle::sized(14.0);
        let text = "alpha beta gamma delta epsilon";
        let a = e.wrap(text, &style, 100.0);
        let b = e.wrap(text, &style, 100.0);
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(e.stats().wrap_hits, 1);
        // 微小的宽度变化仍落在同一个 ¼px 分桶内。
        let c = e.wrap(text, &style, 100.04);
        assert!(Arc::ptr_eq(&a, &c), "sub-pixel width changes must reuse");
        // 真实跨桶变化则会未命中缓存。
        let d = e.wrap(text, &style, 80.0);
        assert!(!Arc::ptr_eq(&a, &d));
    }

    /// 折行段落必须返回每一行的字形，且每行字形定位在各自的行基线上。
    ///
    ///
    /// 换行缓存仅记录断行位置，缺失此接口时渲染器无法绘制折行段落。
    ///
    #[test]
    fn shape_wrapped_produces_multiline_positioned_glyphs() {
        let mut e = engine();
        let style = TextStyle::sized(14.0);
        let text = "the quick brown fox jumps over the lazy dog";
        let full = e.measure(text, &style);
        let shaped = e.shape_wrapped(text, &style, full.x * 0.45);
        assert!(
            shaped.line_count >= 2,
            "the paragraph must wrap: lines = {}",
            shaped.line_count
        );
        assert!(
            shaped.glyphs.len() > 1,
            "every wrapped line needs its own glyphs"
        );
        // 同一行内的字形共享一条基线；不同行之间则不共享。
        // 若整段共用单一基线，每一行都会叠画在第一行上方。
        //
        let mut baselines: Vec<f32> = shaped.glyphs.iter().map(|g| g.y).collect();
        baselines.sort_by(|a, b| a.total_cmp(b));
        baselines.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        assert_eq!(
            baselines.len(),
            shaped.line_count as usize,
            "each line needs its own baseline: {baselines:?}"
        );
        // 每一行都从文本框左边缘开始。
        let first_x = shaped
            .glyphs
            .iter()
            .map(|g| g.x)
            .fold(f32::INFINITY, f32::min);
        assert!(first_x < 1.0, "the first glyph must start at the left edge");
    }

    /// 折行文本段绝不能与未折行文本段发生缓存碰撞。
    #[test]
    fn a_wrapped_run_is_not_the_unwrapped_run() {
        let mut e = engine();
        let style = TextStyle::sized(14.0);
        let text = "alpha beta gamma delta epsilon";
        let plain = e.shape(text, &style);
        let wrapped = e.shape_wrapped(text, &style, 60.0);
        assert!(wrapped.line_count >= 2);
        assert_eq!(plain.line_count, 1);
        assert_ne!(plain.glyphs.len(), 0);
    }

    #[test]
    fn clusters_are_monotonic_for_ltr() {
        let mut e = engine();
        let shaped = e.shape("abcdef", &TextStyle::sized(16.0));
        let mut prev = 0;
        for g in &shaped.glyphs {
            assert!(g.cluster >= prev);
            prev = g.cluster;
        }
    }

    #[test]
    fn cache_clear_resets_statistics_targets() {
        let mut e = engine();
        let style = TextStyle::sized(16.0);
        e.shape("x", &style);
        e.clear_caches();
        let again = e.shape("x", &style);
        assert_eq!(again.glyphs.len(), 1);
        assert_eq!(e.stats().shape_misses, 2);
    }

    #[test]
    fn loading_a_malformed_font_blob_reports_no_faces_and_keeps_shaping() {
        let mut e = engine();
        assert_eq!(e.load_font_bytes(b"this is not a font".to_vec()), 0);
        // 缓存已被清空，但系统字体面依然可用。
        let shaped = e.shape("ok", &TextStyle::sized(16.0));
        assert_eq!(shaped.glyphs.len(), 2);
    }

    #[test]
    fn rtl_detection_follows_the_bidi_level() {
        let mut e = engine();
        let rtl = e.shape("שלום", &TextStyle::sized(16.0)); // lang-ok: Hebrew RTL sample
        assert!(!rtl.glyphs.is_empty());
        assert!(rtl.glyphs.iter().all(|g| g.is_rtl()), "Hebrew must be RTL");
        let ltr = e.shape("hello", &TextStyle::sized(16.0));
        assert!(ltr.glyphs.iter().all(|g| !g.is_rtl()));
    }

    /// 字形的 `y` 是其所在行的基线，相对于文本框顶部。
    ///
    ///
    /// cosmic-text 将行基线上报为 `line_y`，将字形在该行内的偏移上报为 `g.y`
    /// （水平文本下为零）。旧代码误将 `g.font_size` 当作 ascent，导致每个字形
    /// 高度错误且忽略了行位置——使第二行直接画在了第一行之上。
    ///
    ///
    #[test]
    fn glyph_baselines_follow_their_line() {
        let mut e = engine();
        let shaped = e.shape("one\ntwo", &TextStyle::sized(32.0));
        assert_eq!(shaped.line_count, 2, "the text must have two lines");
        assert!(
            shaped.glyphs.len() >= 6,
            "expected six glyphs, got {}",
            shaped.glyphs.len()
        );
        // 第一行的字形位于第二行字形上方。
        let first: Vec<f32> = shaped.glyphs[..3].iter().map(|g| g.y).collect();
        let second: Vec<f32> = shaped.glyphs[3..].iter().map(|g| g.y).collect();
        assert!(
            first.iter().all(|y| *y < second[0]),
            "the first line's baseline ({first:?}) must be above the second's ({second:?})"
        );
        // 第一行的基线即该行自身的基线。
        assert!(
            (first[0] - shaped.first_baseline).abs() < 0.01,
            "the first glyph's baseline {} must be the line's baseline {}",
            first[0],
            shaped.first_baseline
        );
    }

    /// 单行内的所有字形必须共享同一条基线。
    #[test]
    fn one_line_has_one_baseline() {
        let mut e = engine();
        let shaped = e.shape("Hello", &TextStyle::sized(16.0));
        let baselines: Vec<f32> = shaped.glyphs.iter().map(|g| g.y).collect();
        assert!(baselines.len() >= 4);
        let first = baselines[0];
        assert!(
            baselines.iter().all(|y| (*y - first).abs() < 0.01),
            "every glyph of a line shares the baseline, got {baselines:?}"
        );
    }

    /// 折行后的各行字节范围必须指向正确的字符。
    ///
    /// cosmic-text 的 `LayoutRun::text` 是**不含**换行符的行内容，因此直接累加
    /// run 长度曾跳过每个换行符，导致字节范围每行漂移一个字节。
    ///
    #[test]
    fn wrapped_lines_point_at_the_right_bytes() {
        let mut e = engine();
        let text = "one\ntwo\nthree";
        let wrapped = e.wrap(text, &TextStyle::sized(16.0), 1000.0);
        assert_eq!(wrapped.lines.len(), 3);
        let expected = [("one", 0u32, 3u32), ("two", 4, 7), ("three", 8, 13)];
        for (line, (content, start, end)) in wrapped.lines.iter().zip(expected) {
            assert_eq!(line.start, start, "line start for {content:?}");
            assert_eq!(line.end, end, "line end for {content:?}");
            assert_eq!(
                text.get(line.start as usize..line.end as usize),
                Some(content),
                "the range must select the line's text"
            );
        }
    }

    #[test]
    fn hit_test_point_maps_x_and_y_to_byte_offsets() {
        let mut engine = TextEngine::new();
        let text = "Hello world wrapped line";
        let shaped = engine.shape_wrapped(
            text,
            &TextStyle {
                font_size: 16.0,
                line_height: 22.0,
                ..TextStyle::default()
            },
            100.0,
        );
        let first_y = shaped.glyphs.first().map(|g| g.y).unwrap_or(0.0);
        let second_y = shaped
            .glyphs
            .iter()
            .map(|g| g.y)
            .find(|&y| (y - first_y).abs() > 1.0)
            .expect("wrapped text must have at least two lines");
        // 点击原点 -> 第一行起始处
        assert_eq!(
            shaped.hit_test_point(Vec2::new(0.0, first_y + 4.0), text),
            0
        );
        // 点击第一行最右侧 -> 第二行之前的字节偏移
        let first_end = shaped.hit_test_point(Vec2::new(500.0, first_y + 4.0), text);
        // 点击第二行起始附近 -> 大于或等于 first_end 的字节偏移
        let second_start = shaped.hit_test_point(Vec2::new(0.0, second_y + 4.0), text);
        assert!(
            second_start >= first_end && first_end > 0,
            "first_end={first_end}, second_start={second_start}"
        );
        // 点击第二行最右侧 -> 字符串末尾（或最后一行末尾）
        let last_y = shaped.glyphs.iter().map(|g| g.y).fold(first_y, f32::max);
        let last_end = shaped.hit_test_point(Vec2::new(500.0, last_y + 4.0), text);
        assert_eq!(last_end, text.len());
    }

    #[test]
    fn multiline_glyph_clusters_use_global_byte_offsets() {
        let mut e = engine();
        let text = "abc\ndef";
        let shaped = e.shape_wrapped(text, &TextStyle::sized(16.0), 400.0);
        let second_line_first = shaped
            .glyphs
            .iter()
            .find(|g| g.cluster >= 4)
            .expect("second line glyphs must carry global byte offsets >= 4");
        assert_eq!(second_line_first.cluster, 4);
    }

    #[test]
    fn consecutive_newlines_produce_distinct_line_starts() {
        let starts = source_line_starts("a\r\nb\n\nc\r\rd");
        assert_eq!(starts, vec![0, 3, 5, 6, 8, 9]);
    }

    #[test]
    fn symbol_font_policy_disabled_and_force_override_platform_detection() {
        let mut e = TextEngine::with_font_system(FontSystem::new_with_locale_and_db(
            "en-US".to_string(),
            cosmic_text::fontdb::Database::new(),
        ));
        assert_eq!(e.symbol_font_policy(), SymbolFontPolicy::Auto);
        // 空字体库下 Auto 在全平台均无可用符号字体。
        assert_eq!(e.symbol_font_family(), None);
        assert!(!e.has_symbol_font());

        e.set_symbol_font_policy(SymbolFontPolicy::Force("Segoe Fluent Icons"));
        assert_eq!(
            e.symbol_font_policy(),
            SymbolFontPolicy::Force("Segoe Fluent Icons")
        );
        assert_eq!(e.symbol_font_family(), Some("Segoe Fluent Icons"));
        assert!(e.has_symbol_font());

        e.set_symbol_font_policy(SymbolFontPolicy::Disabled);
        assert_eq!(e.symbol_font_policy(), SymbolFontPolicy::Disabled);
        assert_eq!(e.symbol_font_family(), None);
        assert!(!e.has_symbol_font());
    }

    #[test]
    fn symbol_font_policy_auto_respects_platform_and_clears_caches_on_change() {
        let mut e = engine();
        let _ = e.shape("abc", &TextStyle::sized(14.0));
        assert!(e.cache.shape_len() > 0);

        // 相同策略重复设置不应无谓清空缓存。
        e.set_symbol_font_policy(SymbolFontPolicy::Auto);
        assert!(e.cache.shape_len() > 0);

        #[cfg(not(windows))]
        {
            assert_eq!(e.symbol_font_family(), None);
            assert!(!e.has_symbol_font());
        }
        #[cfg(windows)]
        {
            if let Some(family) = e.symbol_font_family() {
                assert!(WINDOWS_SYMBOL_FALLBACKS.contains(&family));
            }
        }

        // 切换策略必须清空缓存，防止旧塑形结果残留。
        e.set_symbol_font_policy(SymbolFontPolicy::Disabled);
        assert!(e.cache.is_empty());
        assert_eq!(e.cache_resident_bytes(), 0);
        assert_eq!(e.symbol_font_family(), None);
    }

    /// 统一字节预算缓存应按 LRU 顺序保留热项并淘汰冷尾，严格守住字节预算上限。
    #[test]
    fn text_cache_promotes_hot_entries_and_enforces_byte_budget() {
        let entry = |glyph_count: usize| -> Arc<ShapedText> {
            Arc::new(ShapedText {
                glyphs: vec![PositionedGlyph::default(); glyph_count],
                ..ShapedText::default()
            })
        };
        let single_bytes = TextCacheValue::Shaped(entry(16)).estimated_bytes();
        let budget = single_bytes * 3;
        let mut cache = TextCache::new(budget);

        assert!(cache.insert_shaped(TextCacheKey::Shape((0, 1)), entry(16)));
        assert!(cache.insert_shaped(TextCacheKey::Shape((1, 1)), entry(16)));
        assert!(cache.insert_shaped(TextCacheKey::Shape((2, 1)), entry(16)));
        assert_eq!(cache.len(), 3);
        assert!(cache.resident_bytes() <= budget);

        // 访问最旧条目 0，应将其提升至 MRU 头部。
        assert!(cache.get_shaped(TextCacheKey::Shape((0, 1))).is_some());

        // 再写入第 4 项时，应淘汰冷尾条目 1，而非已提升的热项 0。
        assert!(cache.insert_shaped(TextCacheKey::Shape((3, 1)), entry(16)));
        assert!(cache.resident_bytes() <= budget);
        assert_eq!(cache.len(), 3);
        assert!(cache.get_shaped(TextCacheKey::Shape((0, 1))).is_some());
        assert!(cache.get_shaped(TextCacheKey::Shape((1, 1))).is_none());
    }

    #[test]
    fn wrap_text_single_line_height_matches_line_height() {
        let mut engine = TextEngine::new();
        let style = TextStyle::sized(14.0);
        let wrapped = engine.wrap_uncached("Settings title", &style, 400.0);
        assert_eq!(wrapped.lines.len(), 1);
        assert!(
            (wrapped.height - wrapped.line_height).abs() <= 1.0,
            "single-line wrapped text height ({}) should match line_height ({}), not inflate by ascent",
            wrapped.height,
            wrapped.line_height
        );
    }

    #[test]
    fn empty_text_engine_has_zero_faces_and_no_shared_db() {
        let mut e = TextEngine::empty();
        assert_eq!(e.font_system_mut().db().faces().count(), 0);
        assert!(e.is_full_fonts_loaded());
        assert!(!e.trigger_background_font_scan());
        assert_eq!(e.fallback_paragraph_count(), 0);
    }

    #[test]
    fn multiple_engines_share_process_font_db_without_rescanning() {
        let shared = Arc::new(SharedFontDb::new_system());
        let mut e1 = TextEngine::with_shared_font_db(Arc::clone(&shared));
        let mut e2 = TextEngine::with_shared_font_db(Arc::clone(&shared));
        let mut e3 = TextEngine::with_shared_font_db(Arc::clone(&shared));
        let style = TextStyle::sized(14.0);
        assert!(!e1.shape("Window A", &style).is_empty());
        assert!(!e2.shape("Window B", &style).is_empty());
        assert!(!e3.shape("Window C", &style).is_empty());
        let stats = shared.stats();
        assert_eq!(stats.core_load_count, 1);
        assert_eq!(stats.full_scan_count, 0);
    }

    #[test]
    fn background_merge_invalidates_only_fallback_paragraphs_and_preserves_normal_cache() {
        use std::time::Duration;

        let shared = Arc::new(SharedFontDb::new_system());
        let mut engine = TextEngine::with_shared_font_db(Arc::clone(&shared));

        // 1. 常规 UI 文本命中核心字体，不计入缺字回退集合。
        let normal_style = TextStyle::sized(14.0);
        let normal_first = engine.shape("Settings Overview", &normal_style);
        assert!(!normal_first.has_missing_glyphs());
        assert_eq!(engine.fallback_paragraph_count(), 0);

        // 2. 请求尚未加载的非核心字体族，触发冷启阶段回退追踪。
        let fallback_style = TextStyle {
            font_size: 14.0,
            family: Some("UnboundNonExistentFallbackFamily".to_owned()),
            ..TextStyle::default()
        };
        let fallback_first = engine.shape("Fallback Heading", &fallback_style);
        assert_eq!(engine.fallback_paragraph_count(), 1);

        // 3. 触发后台全量补全并等待完成。
        assert!(engine.trigger_background_font_scan());
        assert!(shared.wait_for_full_load(Duration::from_secs(15)));

        // 4. 同步共享字体代际：仅逐出缺字/缺族回退条目，常规缓存保持完整。
        let outcome = engine.sync_shared_fonts();
        assert!(outcome.synced);
        assert!(!outcome.full_reload);
        assert_eq!(outcome.invalidated_fallback_entries, 1);
        assert_eq!(engine.fallback_paragraph_count(), 0);

        // 常规段落必须直接命中旧缓存（同一 Arc 指针，零重排）。
        let hits_before = engine.stats().shape_hits;
        let normal_second = engine.shape("Settings Overview", &normal_style);
        assert!(
            Arc::ptr_eq(&normal_first, &normal_second),
            "normal core-font paragraph must not be reshaped after background full font merge"
        );
        assert_eq!(engine.stats().shape_hits, hits_before + 1);

        // 回退段落已被精准标脏，再次塑形应触发增量重排（新 Arc 指针）。
        let misses_before = engine.stats().shape_misses;
        let fallback_second = engine.shape("Fallback Heading", &fallback_style);
        assert!(
            !Arc::ptr_eq(&fallback_first, &fallback_second),
            "fallback paragraph must be dirtied and reshaped after background full font merge"
        );
        assert_eq!(engine.stats().shape_misses, misses_before + 1);
    }

    #[test]
    fn background_merge_with_zero_fallback_paragraphs_invalidates_nothing() {
        use std::time::Duration;

        let shared = Arc::new(SharedFontDb::new_system());
        let mut engine = TextEngine::with_shared_font_db(Arc::clone(&shared));
        let style = TextStyle::sized(15.0);
        let first = engine.shape("Fast Cold Start", &style);
        assert_eq!(engine.fallback_paragraph_count(), 0);

        assert!(engine.trigger_background_font_scan());
        assert!(shared.wait_for_full_load(Duration::from_secs(15)));

        let outcome = engine.sync_shared_fonts();
        assert!(outcome.synced);
        assert_eq!(outcome.invalidated_fallback_entries, 0);

        let second = engine.shape("Fast Cold Start", &style);
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn concurrent_shaping_across_threads_during_background_load_has_no_deadlock() {
        use std::time::Duration;

        let shared = Arc::new(SharedFontDb::new_system());
        let mut handles = Vec::new();
        for idx in 0..4 {
            let shared_clone = Arc::clone(&shared);
            handles.push(std::thread::spawn(move || {
                let mut engine = TextEngine::with_shared_font_db(shared_clone);
                let style = TextStyle::sized(14.0);
                for iter in 0..10 {
                    let text = format!("Worker {idx} line {iter}");
                    let shaped = engine.shape(&text, &style);
                    assert!(!shaped.is_empty());
                }
            }));
        }
        assert!(shared.trigger_background_full_load());
        for handle in handles {
            handle.join().expect("worker thread must not panic");
        }
        assert!(shared.wait_for_full_load(Duration::from_secs(15)));
    }

    #[test]
    fn shared_font_db_shares_available_families_arc_and_cow_isolates_custom_fonts() {
        let shared = Arc::new(SharedFontDb::new_system());
        let mut e1 = TextEngine::with_shared_font_db(Arc::clone(&shared));
        let e2 = TextEngine::with_shared_font_db(Arc::clone(&shared));
        assert!(
            Arc::ptr_eq(&e1.available_families, &e2.available_families),
            "engines backed by the same SharedFontDb snapshot must share available_families Arc"
        );

        let font_bytes = e1
            .font_system
            .db()
            .faces()
            .find_map(|face| match &face.source {
                fontdb::Source::File(path) | fontdb::Source::SharedFile(path, _) => {
                    std::fs::read(path).ok()
                }
                fontdb::Source::Binary(bytes) => Some((**bytes).as_ref().to_vec()),
            })
            .expect("system shared font db must expose at least one readable font face");

        let loaded = e1.load_font_bytes(font_bytes);
        assert!(loaded > 0);
        assert!(
            !Arc::ptr_eq(&e1.available_families, &e2.available_families),
            "load_font_bytes must detach available_families via copy-on-write"
        );

        let e3 = TextEngine::with_shared_font_db(Arc::clone(&shared));
        assert!(
            Arc::ptr_eq(&e2.available_families, &e3.available_families),
            "shared snapshot must remain untouched after CoW mutation in another engine"
        );
    }

    #[test]
    fn shape_elided_hits_elide_cache_without_polluting_shape_cache() {
        let mut e = engine();
        let style = TextStyle::sized(16.0);
        let text = "M M M M M M M M M M M M";
        let full = e.shape(text, &style);
        let limit = full.width * 0.5;
        let shape_entries_before = e.cache.shape_len();

        let first = e.shape_elided(text, &style, limit);
        assert!(first.width <= limit + 0.5, "width = {}", first.width);
        // 仅允许最多新增省略号本身（"…"）一条主缓存，绝不写入任何试探或截断前缀。
        assert!(
            e.cache.shape_len() <= shape_entries_before + 1,
            "elision must not pollute shape cache: before={shape_entries_before}, after={}",
            e.cache.shape_len()
        );

        let hits_before = e.stats().shape_hits;
        let second = e.shape_elided(text, &style, limit);
        assert!(
            Arc::ptr_eq(&first, &second),
            "steady-state shape_elided call must hit elide cache"
        );
        assert_eq!(e.stats().shape_hits, hits_before + 1);
    }

    #[test]
    fn wrap_clamped_hits_cache_on_steady_state_without_polluting_shape_cache() {
        let mut e = engine();
        let style = TextStyle::sized(16.0);
        let text = "one two three four five six seven eight nine ten";
        let first = e.wrap_clamped(text, &style, 60.0, 2);
        assert_eq!(first.lines.len(), 2);
        assert!(first.lines[1].width <= 60.5);
        // 仅允许省略号本身写入 shape 命名空间，不写入末行可见前缀。
        assert!(e.cache.shape_len() <= 1);

        let hits_before = e.stats().wrap_hits;
        let second = e.wrap_clamped(text, &style, 60.0, 2);
        assert!(
            Arc::ptr_eq(&first, &second),
            "steady-state wrap_clamped call must hit wrap cache"
        );
        assert_eq!(e.stats().wrap_hits, hits_before + 1);
    }

    #[test]
    fn reused_buffer_does_not_leak_wrap_width_into_unwrapped_shape() {
        let mut e = engine();
        let style = TextStyle::sized(14.0);
        let wrapped = e.shape_wrapped(
            "alpha beta gamma delta epsilon zeta eta theta",
            &style,
            50.0,
        );
        assert!(wrapped.line_count >= 2);
        let single = e.shape("alpha beta gamma delta epsilon zeta eta theta", &style);
        assert_eq!(
            single.line_count, 1,
            "unwrapped shape must reset buffer width and remain single-line"
        );
    }

    #[test]
    fn text_cache_skips_entry_larger_than_budget_without_evicting_hot_items() {
        let small = Arc::new(ShapedText {
            glyphs: vec![PositionedGlyph::default(); 4],
            ..ShapedText::default()
        });
        let huge = Arc::new(ShapedText {
            glyphs: vec![PositionedGlyph::default(); 4096],
            ..ShapedText::default()
        });
        let small_bytes = TextCacheValue::Shaped(Arc::clone(&small)).estimated_bytes();
        let mut cache = TextCache::new(small_bytes * 4);

        assert!(cache.insert_shaped(TextCacheKey::Shape((1, 1)), Arc::clone(&small)));
        let resident_before = cache.resident_bytes();
        assert!(!cache.insert_shaped(TextCacheKey::Shape((2, 1)), huge));
        assert_eq!(cache.resident_bytes(), resident_before);
        assert!(cache.resident_bytes() <= cache.budget_bytes());
        assert!(cache.get_shaped(TextCacheKey::Shape((1, 1))).is_some());
    }

    #[test]
    fn text_cache_set_budget_bytes_evicts_cold_tail_immediately() {
        let entry = |n: usize| {
            Arc::new(ShapedText {
                glyphs: vec![PositionedGlyph::default(); n],
                ..ShapedText::default()
            })
        };
        let single_bytes = TextCacheValue::Shaped(entry(16)).estimated_bytes();
        let mut cache = TextCache::new(single_bytes * 6);
        for id in 0..6u64 {
            assert!(cache.insert_shaped(TextCacheKey::Shape((id, 0)), entry(16)));
        }
        assert_eq!(cache.len(), 6);

        let new_budget = single_bytes * 2;
        cache.set_budget_bytes(new_budget);
        assert!(cache.resident_bytes() <= new_budget);
        assert_eq!(cache.len(), 2);
        // 仅最近写入的两条（4、5）保留。
        assert!(cache.get_shaped(TextCacheKey::Shape((0, 0))).is_none());
        assert!(cache.get_shaped(TextCacheKey::Shape((4, 0))).is_some());
        assert!(cache.get_shaped(TextCacheKey::Shape((5, 0))).is_some());
    }

    #[test]
    fn bulk_shaping_large_paragraphs_stays_within_2mib_budget() {
        let mut e = engine();
        assert_eq!(e.cache_budget_bytes(), 2 * 1024 * 1024);
        assert_eq!(e.stats().budget_bytes, DEFAULT_TEXT_CACHE_BUDGET_BYTES);

        let style = TextStyle::sized(14.0);
        // 生成足够多的大段落，远超 2 MiB 总缓存预算。
        let unit = "The quick brown fox jumps over the lazy dog 0123456789. ";
        for idx in 0..160usize {
            let paragraph = format!("Paragraph {idx}: {}", unit.repeat(12));
            let _ = e.shape(&paragraph, &style);
            let _ = e.wrap(&paragraph, &style, 320.0);
            assert!(
                e.cache_resident_bytes() <= DEFAULT_TEXT_CACHE_BUDGET_BYTES,
                "resident_bytes ({}) exceeded 2 MiB budget at idx={idx}",
                e.cache_resident_bytes()
            );
            assert_eq!(e.stats().resident_bytes, e.cache_resident_bytes());
        }
        assert!(e.cache_resident_bytes() > 0);
        assert!(e.cache_resident_bytes() <= DEFAULT_TEXT_CACHE_BUDGET_BYTES);

        // 触发空闲收缩后驻留字节必须显著回落（<= 原驻留字节的一半且 <= budget / 4）。
        let before_shrink = e.cache_resident_bytes();
        let freed = e.shrink_cache_idle();
        let after_shrink = e.cache_resident_bytes();
        assert!(freed > 0, "shrink_cache_idle must release cold entries");
        assert_eq!(before_shrink - after_shrink, freed);
        assert!(
            after_shrink <= before_shrink / 2,
            "expected resident bytes to drop by at least 50%: before={before_shrink}, after={after_shrink}"
        );
        assert!(
            after_shrink <= DEFAULT_TEXT_CACHE_BUDGET_BYTES / 4,
            "expected resident bytes <= budget/4 after idle shrink: after={after_shrink}"
        );

        // 清空缓存后驻留字节必须归零。
        e.clear_caches();
        assert_eq!(e.cache_resident_bytes(), 0);
        assert_eq!(e.stats().entries, 0);
        assert_eq!(e.stats().resident_bytes, 0);
    }

    #[test]
    fn with_shared_font_db_and_budget_initializes_target_budget_directly() {
        let target_budget = 512 * 1024;
        let engine =
            TextEngine::with_shared_font_db_and_budget(SharedFontDb::global(), target_budget);
        assert_eq!(engine.cache_budget_bytes(), target_budget);
        assert_eq!(engine.stats().budget_bytes, target_budget);
        assert_eq!(engine.cache_resident_bytes(), 0);

        let via_global = TextEngine::with_cache_budget(target_budget);
        assert_eq!(via_global.cache_budget_bytes(), target_budget);
        assert_eq!(via_global.stats().budget_bytes, target_budget);
    }

    #[test]
    fn set_cjk_family_bumps_revision_clears_cache_and_binds_in_shape_rich() {
        let mut e = engine();
        let rev_before = e.font_revision;
        let style = TextStyle::sized(14.0);
        let _ = e.shape("Warmup", &style);
        assert!(e.cache_resident_bytes() > 0);

        // 动态设置 CJK 字体族应立即递增版本并清空缓存。
        e.set_cjk_family(Some("Noto Sans CJK SC"));
        assert_eq!(e.cjk_family(), Some("Noto Sans CJK SC"));
        assert!(e.font_revision > rev_before);
        assert_eq!(e.cache_resident_bytes(), 0);

        // 富文本混合样式（加粗标题 + 等宽 + 常规中文）必须复用统一东亚拆段链路。
        let text = "\u{5B89}\u{88C5}\u{9009}\u{9879} (\u{5FC5}\u{9009}, 45.5 MB)"; // lang-ok
        let split_at = "\u{5B89}\u{88C5}\u{9009}\u{9879}".len(); // lang-ok
        let spans = [
            TextSpan::new(
                0..split_at,
                TextStyle {
                    font_size: 14.0,
                    weight: 600,
                    ..TextStyle::default()
                },
                SpanColor::Rgba([255, 255, 255, 255]),
            ),
            TextSpan::new(
                split_at..text.len(),
                TextStyle {
                    font_size: 14.0,
                    family: Some("monospace".into()),
                    ..TextStyle::default()
                },
                SpanColor::Rgba([200, 200, 200, 255]),
            ),
        ];
        let shaped = e.shape_rich(text, &style, &spans, None);
        assert!(shaped.width > 0.0);
        assert!(!shaped.glyphs.is_empty());

        // 清除自定义 CJK 字体族后恢复为 None。
        e.set_cjk_family(None);
        assert_eq!(e.cjk_family(), None);
    }

    #[test]
    fn resolve_east_asian_family_preserves_cjk_fallback_for_latin_and_mono_families() {
        let mut e = engine();
        let installed = e
            .list_system_font_families("en-US")
            .into_iter()
            .next()
            .expect("system must expose at least one font family")
            .family;
        e.set_cjk_family(Some(&installed));
        let sample = "\u{5B89}\u{88C5}\u{9009}\u{9879}"; // lang-ok
        let mono_style = TextStyle {
            font_size: 14.0,
            family: Some("DejaVu Sans Mono".into()),
            ..TextStyle::default()
        };
        assert_eq!(
            e.resolve_east_asian_family(sample, &mono_style),
            Some(installed.as_str())
        );

        // 未安装的自选字体族应平滑回退，绝不返回不存在的字体名。
        e.set_cjk_family(Some("NonExistentFontFamilyXYZ_404"));
        assert_ne!(
            e.resolve_east_asian_family(sample, &mono_style),
            Some("NonExistentFontFamilyXYZ_404")
        );
    }

    #[test]
    fn non_finite_style_and_width_do_not_panic() {
        let mut e = engine();
        let bad_style = TextStyle {
            font_size: f32::NAN,
            line_height: f32::INFINITY,
            letter_spacing: f32::NAN,
            ..TextStyle::default()
        };
        let shaped = e.shape("hello world", &bad_style);
        assert!(shaped.width.is_finite() && shaped.height.is_finite());

        let wrapped = e.shape_wrapped("hello world", &bad_style, f32::NAN);
        assert!(wrapped.width.is_finite() && wrapped.height.is_finite());

        let lines = e.wrap("hello world", &bad_style, f32::INFINITY);
        assert!(lines.width.is_finite() && lines.height.is_finite());

        let elided = e.shape_elided("hello world", &bad_style, f32::NAN);
        assert!(elided.width.is_finite());

        let clamped = e.wrap_clamped("hello world", &bad_style, f32::NAN, 1);
        assert!(clamped.width.is_finite());
    }

    #[test]
    fn shape_rich_aligns_mid_utf8_span_boundaries_without_dropping_tail() {
        let mut e = engine();
        let style = TextStyle::default();
        let text = "\u{4e2d}\u{6587}tail"; // lang-ok
        // 故意传入落入 3 字节 UTF-8 字符内部的字节边界 `1..4`。
        let spans = [TextSpan::new(
            1..4,
            TextStyle {
                weight: 700,
                ..TextStyle::default()
            },
            SpanColor::Rgba([255, 255, 255, 255]),
        )];
        let rich = e.shape_rich(text, &style, &spans, None);
        let tail_only = e.shape("tail", &style);
        assert!(rich.width >= tail_only.width);
        assert!(rich.glyphs.len() >= tail_only.glyphs.len());
    }

    #[test]
    fn empty_string_across_all_text_entry_points_is_zero_and_deterministic() {
        let mut e = engine();
        let style = TextStyle::sized(14.0);
        let widths = [
            0.0,
            -10.0,
            1.0,
            120.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];

        let shaped = e.shape("", &style);
        assert!(shaped.is_empty());
        assert_eq!(shaped.width, 0.0);
        assert_eq!(shaped.height, 0.0);
        assert_eq!(shaped.line_count, 0);
        assert_eq!(e.measure("", &style), Vec2::ZERO);
        assert_eq!(
            shaped.hit_test_point(Vec2::new(f32::NAN, f32::INFINITY), ""),
            0
        );
        assert_eq!(shaped.hit_byte_index("", Vec2::new(-10.0, 5.0)), 0);
        assert_eq!(shaped.caret_at_byte(0), None);
        assert!(shaped.selection_rects(0..10).is_empty());

        for &w in &widths {
            let sw = e.shape_wrapped("", &style, w);
            assert!(sw.is_empty());
            assert_eq!(sw.width, 0.0);
            assert_eq!(sw.height, 0.0);

            let wr = e.wrap("", &style, w);
            assert!(wr.lines.is_empty());
            assert_eq!(wr.width, 0.0);
            assert_eq!(wr.height, 0.0);
            assert!(wr.line_height.is_finite() && wr.line_height > 0.0);

            let wc = e.wrap_clamped("", &style, w, 2);
            assert!(wc.lines.is_empty());
            assert_eq!(wc.width, 0.0);
            assert_eq!(wc.height, 0.0);

            let el = e.shape_elided("", &style, w);
            assert!(el.is_empty());
            assert_eq!(el.width, 0.0);

            let rich = e.shape_rich(
                "",
                &style,
                &[TextSpan::new(0..5, style.clone(), Token::PRIMARY)],
                Some(w),
            );
            assert!(rich.is_empty());
            assert_eq!(rich.width, 0.0);
        }
    }

    #[test]
    fn ultra_long_spaceless_word_wraps_and_elides_without_panic() {
        let mut e = engine();
        let style = TextStyle::sized(14.0);
        let long_word = "a".repeat(2048);
        let widths = [
            0.0,
            -5.0,
            1.0,
            24.0,
            64.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];

        for mode in [
            LineBreakMode::Word,
            LineBreakMode::Anywhere,
            LineBreakMode::None,
        ] {
            let prev = e.settings().clone();
            let next = TextRenderSettings {
                line_break: mode,
                ..prev.clone()
            };
            e.apply_settings(&prev, &next);

            for &w in &widths {
                let wrapped = e.wrap(&long_word, &style, w);
                assert!(wrapped.width.is_finite() && wrapped.width >= 0.0);
                assert!(wrapped.height.is_finite() && wrapped.height >= 0.0);
                assert!(!wrapped.lines.is_empty());
                for line in &wrapped.lines {
                    let s = line.start as usize;
                    let end = line.end as usize;
                    assert!(s <= end && end <= long_word.len());
                    assert!(long_word.is_char_boundary(s));
                    assert!(long_word.is_char_boundary(end));
                    assert!(long_word.get(s..end).is_some());
                    assert!(line.width.is_finite() && line.width >= 0.0);
                }

                let shaped = e.shape_wrapped(&long_word, &style, w);
                assert!(shaped.width.is_finite() && shaped.width >= 0.0);
                assert!(shaped.height.is_finite() && shaped.height >= 0.0);

                let clamped = e.wrap_clamped(&long_word, &style, w, 2);
                assert!(clamped.lines.len() <= 2);
                assert!(clamped.width.is_finite() && clamped.width >= 0.0);

                let elided = e.shape_elided(&long_word, &style, w);
                assert!(elided.width.is_finite() && elided.width >= 0.0);
            }

            if mode == LineBreakMode::Anywhere {
                let multi = e.wrap(&long_word, &style, 64.0);
                assert!(
                    multi.lines.len() > 2,
                    "Anywhere mode must split ultra-long spaceless word into multiple lines"
                );
            }
        }
    }

    #[test]
    fn multibyte_unicode_cjk_combining_rtl_and_emoji_wrap_without_panic() {
        let mut e = engine();
        let style = TextStyle::sized(16.0);
        // 覆盖 CJK、组合变音符、希伯来语 RTL/BiDi、4 字节 Emoji、旗帜与 ZWJ 复合 Emoji。
        let samples = [
            "\u{4E2D}\u{6587}\u{6392}\u{7248}\u{8FB9}\u{754C}\u{6D4B}\u{8BD5}\u{65E0}\u{7A7A}\u{683C}\u{957F}\u{53E5}", // lang-ok
            "caf\u{0065}\u{0301} na\u{0069}\u{0308}ve r\u{0065}\u{0301}sum\u{0065}\u{0301}",
            "Hello \u{05E9}\u{05DC}\u{05D5}\u{05DD} \u{0645}\u{0631}\u{062D}\u{0628}\u{0627} World 123", // lang-ok
            "\u{1F680}\u{1F525}\u{1F389}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}\u{1F1FA}\u{1F1F8}",
            "prefix-\u{1F468}\u{200D}\u{1F4BB}-\u{4E2D}\u{6587}-\u{05E9}\u{05DC}\u{05D5}\u{05DD}-suffix", // lang-ok
        ];
        let widths = [0.0, 1.0, 20.0, 48.0, 120.0, f32::NAN, f32::INFINITY];

        for text in samples {
            for &w in &widths {
                let wrapped = e.wrap(text, &style, w);
                assert!(wrapped.width.is_finite() && wrapped.width >= 0.0);
                assert!(wrapped.height.is_finite() && wrapped.height >= 0.0);
                for line in &wrapped.lines {
                    let s = line.start as usize;
                    let end = line.end as usize;
                    assert!(
                        s <= end && end <= text.len(),
                        "invalid line range {s}..{end} for len={} in {text:?}",
                        text.len()
                    );
                    assert!(text.is_char_boundary(s));
                    assert!(text.is_char_boundary(end));
                    assert!(text.get(s..end).is_some());
                }

                let clamped = e.wrap_clamped(text, &style, w, 1);
                assert!(clamped.lines.len() <= 1);
                for line in &clamped.lines {
                    let s = line.start as usize;
                    let end = line.end as usize;
                    assert!(s <= end && end <= text.len());
                    assert!(text.is_char_boundary(s));
                    assert!(text.is_char_boundary(end));
                }

                let shaped = e.shape_wrapped(text, &style, w);
                assert!(shaped.width.is_finite() && shaped.width >= 0.0);
                assert!(shaped.height.is_finite() && shaped.height >= 0.0);
                for g in &shaped.glyphs {
                    assert!(g.x.is_finite() && g.y.is_finite() && g.w.is_finite());
                }
                // 命中测试在非有限坐标下必须返回合法 UTF-8 字符边界。
                for pt in [
                    Vec2::new(f32::NAN, 0.0),
                    Vec2::new(0.0, f32::NAN),
                    Vec2::new(f32::INFINITY, f32::INFINITY),
                    Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
                ] {
                    let idx = shaped.hit_test_point(pt, text);
                    assert!(idx <= text.len() && text.is_char_boundary(idx));
                }

                let elided = e.shape_elided(text, &style, w);
                assert!(elided.width.is_finite() && elided.width >= 0.0);
            }

            // 倒置 span 与非字符边界 span 不得导致 panic 或文本重复。
            let spans = [
                TextSpan::new(text.len()..1, style.clone(), Token::PRIMARY),
                TextSpan::new(
                    1..text.len().saturating_sub(1),
                    style.clone(),
                    Token::PRIMARY,
                ),
            ];
            let rich = e.shape_rich(text, &style, &spans, Some(48.0));
            assert!(rich.width.is_finite() && rich.width >= 0.0);
            assert!(rich.height.is_finite() && rich.height >= 0.0);
        }
    }

    #[test]
    fn text_style_metrics_and_degenerate_inputs_are_sanitized_and_deterministic() {
        for (fs, lh) in [
            (0.0, 0.0),
            (-16.0, -24.0),
            (f32::NAN, f32::NAN),
            (f32::INFINITY, f32::NEG_INFINITY),
            (f32::MAX, f32::MAX),
        ] {
            let style = TextStyle {
                font_size: fs,
                line_height: lh,
                ..TextStyle::default()
            };
            let m = style.metrics();
            assert!(m.font_size.is_finite() && m.font_size >= 1.0 && m.font_size <= MAX_FONT_SIZE);
            assert!(
                m.line_height.is_finite()
                    && m.line_height >= 1.0
                    && m.line_height <= MAX_LINE_HEIGHT
            );
        }

        let mut e1 = engine();
        let mut e2 = engine();
        let style = TextStyle::sized(15.0);
        let sample = "Deterministic \u{4E2D}\u{6587} \u{1F680} wrap check"; // lang-ok

        let s1 = e1.shape_wrapped(sample, &style, 72.0);
        let s2 = e2.shape_wrapped(sample, &style, 72.0);
        assert_eq!(s1.width.to_bits(), s2.width.to_bits());
        assert_eq!(s1.height.to_bits(), s2.height.to_bits());
        assert_eq!(s1.line_count, s2.line_count);
        assert_eq!(s1.glyphs.len(), s2.glyphs.len());
        for (g1, g2) in s1.glyphs.iter().zip(s2.glyphs.iter()) {
            assert_eq!(g1.glyph_id, g2.glyph_id);
            assert_eq!(g1.x.to_bits(), g2.x.to_bits());
            assert_eq!(g1.y.to_bits(), g2.y.to_bits());
            assert_eq!(g1.w.to_bits(), g2.w.to_bits());
            assert_eq!(g1.cluster, g2.cluster);
        }

        let w1 = e1.wrap(sample, &style, 72.0);
        let w2 = e2.wrap(sample, &style, 72.0);
        assert_eq!(w1.lines, w2.lines);
        assert_eq!(w1.width.to_bits(), w2.width.to_bits());
        assert_eq!(w1.height.to_bits(), w2.height.to_bits());
    }

    #[test]
    fn word_wrap_breaks_long_unbroken_url_within_max_width() {
        let mut engine = TextEngine::new();
        let style = TextStyle::sized(14.0);
        let long_url =
            "Release note: https://github.com/unbound-ui/unbound-engine-demo-swarm/pull/1234567890";
        let max_width = 240.0;
        let wrapped = engine.shape_wrapped(long_url, &style, max_width);
        assert!(
            wrapped.line_count >= 2,
            "unbroken URL must wrap across multiple lines, got {} line(s)",
            wrapped.line_count
        );
        assert!(
            wrapped.width <= max_width + 2.0,
            "wrapped width {} must not overflow card max_width {}",
            wrapped.width,
            max_width
        );
    }
}
