//! 虚拟化十六进制查看器（HexView），支持百万字节级缓冲切片与按页回调。
//!
//! 每行渲染三列：偏移地址列（`0x00000000`）、16 字节分组对齐 Hex 列、ASCII 可打印字符列；
//! 支持结构体/字段字节范围高亮标注（[`HexFieldSpan`]）与选中字节/行偏移定位。

use std::sync::Arc;

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::code_editor::monospace_col_advance;
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};
use crate::primitive::{glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput, sanitize_widget_zoom};

/// 每行固定显示的字节数（16 字节分组对齐：前 8 字节 + 间隔 + 后 8 字节）。
pub const HEX_VIEW_BYTES_PER_ROW: usize = 16;
/// 默认正文字号（逻辑像素）。
pub const HEX_VIEW_DEFAULT_FONT_SIZE: f32 = 13.0;
/// 默认行高（逻辑像素）。
pub const HEX_VIEW_DEFAULT_LINE_HEIGHT: f32 = 20.0;
/// 顶部/底部内边距（逻辑像素）。
pub const HEX_VIEW_PADDING_Y: f32 = 6.0;
/// 左侧/列间水平内边距（逻辑像素）。
pub const HEX_VIEW_PADDING_X: f32 = 10.0;

const HEX_VIEW_RADIUS: f32 = 4.0;
const HEX_VIEW_BORDER: f32 = 1.0;
const HEX_VIEW_A11Y_MAX_BYTES: usize = 2048;

/// 分页读取回调类型别名。
pub type HexPageReader = Arc<dyn Fn(usize, usize) -> Vec<u8> + Send + Sync>;

/// 十六进制查看器数据源：支持零拷贝共享字节切片或按需分页读取回调。
#[derive(Clone)]
pub enum HexDataSource {
    /// 共享只读字节切片（适合百万字节级内存缓冲）。
    Bytes(Arc<[u8]>),
    /// 按页/按区间读取回调（适合超大流式缓冲或按页懒加载）。
    Paged {
        /// 数据总字节长度。
        total_len: usize,
        /// 给定 `(offset, len)` 返回对应字节切片的回调。
        read_range: HexPageReader,
    },
}

impl HexDataSource {
    /// 从共享字节切片构造数据源。
    #[must_use]
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::Bytes(bytes.into())
    }

    /// 从分页读取回调构造数据源。
    #[must_use]
    pub fn from_paged(
        total_len: usize,
        reader: impl Fn(usize, usize) -> Vec<u8> + Send + Sync + 'static,
    ) -> Self {
        Self::Paged {
            total_len,
            read_range: Arc::new(reader),
        }
    }

    /// 数据总字节数。
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Bytes(bytes) => bytes.len(),
            Self::Paged { total_len, .. } => *total_len,
        }
    }

    /// 数据源是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 按每行 16 字节计算总行数。
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.len().div_ceil(HEX_VIEW_BYTES_PER_ROW)
    }

    /// 读取 `[offset, offset + len)` 范围内的字节（自动钳制到总长度）。
    #[must_use]
    pub fn read_range(&self, offset: usize, len: usize) -> Vec<u8> {
        let total = self.len();
        if offset >= total || len == 0 {
            return Vec::new();
        }
        let clamped_len = len.min(total - offset);
        match self {
            Self::Bytes(bytes) => bytes[offset..offset + clamped_len].to_vec(),
            Self::Paged { read_range, .. } => {
                let mut chunk = read_range(offset, clamped_len);
                if chunk.len() > clamped_len {
                    chunk.truncate(clamped_len);
                }
                chunk
            }
        }
    }
}

impl core::fmt::Debug for HexDataSource {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Bytes(bytes) => f
                .debug_struct("HexDataSource::Bytes")
                .field("len", &bytes.len())
                .finish(),
            Self::Paged {
                total_len,
                read_range,
            } => f
                .debug_struct("HexDataSource::Paged")
                .field("total_len", total_len)
                .field("reader", &Arc::as_ptr(read_range))
                .finish(),
        }
    }
}

impl PartialEq for HexDataSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bytes(a), Self::Bytes(b)) => Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref(),
            (
                Self::Paged {
                    total_len: la,
                    read_range: ra,
                },
                Self::Paged {
                    total_len: lb,
                    read_range: rb,
                },
            ) => la == lb && Arc::ptr_eq(ra, rb),
            _ => false,
        }
    }
}

/// 字节范围/结构体字段高亮标注。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HexFieldSpan {
    /// 起始字节偏移（0-based）。
    pub offset: usize,
    /// 字段字节长度。
    pub len: usize,
    /// 字段语义标签（例如 `"Magic"`、`"Header.Flags"`）。
    pub label: String,
    /// 高亮颜色令牌。
    pub color_token: Token,
}

impl HexFieldSpan {
    /// 创建结构体字段高亮标注。
    #[must_use]
    pub fn new(offset: usize, len: usize, label: impl Into<String>, color_token: Token) -> Self {
        Self {
            offset,
            len,
            label: label.into(),
            color_token,
        }
    }

    /// 结束字节偏移（不含）。
    #[must_use]
    pub const fn end(&self) -> usize {
        self.offset.saturating_add(self.len)
    }

    /// 判断给定字节偏移是否落在该字段区间内。
    #[must_use]
    pub const fn contains(&self, byte_offset: usize) -> bool {
        self.len > 0 && byte_offset >= self.offset && byte_offset < self.end()
    }
}

/// 格式化偏移地址列（`0x00000000`）。
#[must_use]
pub fn format_hex_offset(offset: usize) -> String {
    format!("0x{offset:08X}")
}

/// 格式化单行（最多 16 字节）为分组对齐的 Hex 字符串（前 8 字节 + 双空格 + 后 8 字节）。
#[must_use]
pub fn format_hex_row_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(49);
    for i in 0..HEX_VIEW_BYTES_PER_ROW {
        if i == 8 {
            out.push(' ');
        }
        if i > 0 {
            out.push(' ');
        }
        if let Some(&b) = bytes.get(i) {
            use std::fmt::Write as _;
            let _ = write!(out, "{b:02X}");
        } else {
            out.push_str("  ");
        }
    }
    out
}

/// 格式化单行（最多 16 字节）为 ASCII 可打印字符列（不可打印字节显示为 `.`）。
#[must_use]
pub fn format_ascii_row(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(HEX_VIEW_BYTES_PER_ROW);
    for &b in bytes.iter().take(HEX_VIEW_BYTES_PER_ROW) {
        if (0x20..=0x7E).contains(&b) {
            out.push(b as char);
        } else {
            out.push('.');
        }
    }
    out
}

#[must_use]
fn effective_hex_line_height(line_height: f32, rect_height: f32) -> f32 {
    let base = if line_height.is_finite() && line_height > 0.0 {
        line_height
    } else {
        HEX_VIEW_DEFAULT_LINE_HEIGHT
    };
    if rect_height.is_finite() && rect_height > 0.0 {
        base.min((rect_height * 0.5).max(1.0))
    } else {
        base
    }
}

/// 按滚动偏移、视口高度与垂直内边距计算可见行区间 `[first_row, end_row)`（O(1) 虚拟裁剪）。
#[must_use]
pub fn visible_hex_row_range_with_padding(
    rect_height: f32,
    scroll_y: f32,
    line_height: f32,
    padding_y: f32,
    row_count: usize,
) -> (usize, usize) {
    if row_count == 0 {
        return (0, 0);
    }
    let line_h = effective_hex_line_height(line_height, rect_height);
    let pad_y = if padding_y.is_finite() && padding_y >= 0.0 {
        padding_y
    } else {
        HEX_VIEW_PADDING_Y
    };
    let sy = if scroll_y.is_finite() {
        scroll_y.max(0.0)
    } else {
        0.0
    };
    let first_row = ((sy / line_h).floor().max(0.0) as usize).min(row_count.saturating_sub(1));
    let view_h = if rect_height.is_finite() && rect_height > 0.0 {
        (rect_height - pad_y * 2.0).max(line_h)
    } else {
        line_h
    };
    let visible_rows = (view_h / line_h).ceil() as usize + 1;
    let end_row = first_row.saturating_add(visible_rows).min(row_count);
    (first_row, end_row)
}

/// 按滚动偏移与视口高度计算可见行区间 `[first_row, end_row)`（O(1) 虚拟裁剪）。
#[must_use]
pub fn visible_hex_row_range(
    rect_height: f32,
    scroll_y: f32,
    line_height: f32,
    row_count: usize,
) -> (usize, usize) {
    visible_hex_row_range_with_padding(
        rect_height,
        scroll_y,
        line_height,
        HEX_VIEW_PADDING_Y,
        row_count,
    )
}

/// [`HexViewDesc`] 的预计算列几何布局。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HexViewLayout {
    /// 偏移地址槽宽度。
    pub gutter_w: f32,
    /// 单字符等宽列步进。
    pub col_w: f32,
    /// 有效行高。
    pub line_h: f32,
    /// 有效水平内边距。
    pub padding_x: f32,
    /// 有效垂直内边距。
    pub padding_y: f32,
    /// 偏移地址列起始 X。
    pub offset_x: f32,
    /// Hex 数据列起始 X。
    pub hex_x: f32,
    /// ASCII 字符列起始 X。
    pub ascii_x: f32,
    /// 当前可见行范围 `[first_row, end_row)`。
    pub visible_rows: (usize, usize),
}

impl HexViewLayout {
    /// 计算给定描述符的列布局与可见行范围。
    #[must_use]
    pub fn compute(desc: &HexViewDesc) -> Self {
        let eff_font_size = desc.effective_font_size();
        let eff_line_height = desc.effective_line_height_unclamped();
        let padding_x = desc.effective_padding_x();
        let padding_y = desc.effective_padding_y();
        let col_w = monospace_col_advance(eff_font_size);
        let line_h = effective_hex_line_height(eff_line_height, desc.rect.height());
        let gutter_w = (10.0 * col_w + padding_x * 2.0).min((desc.rect.width() * 0.35).max(0.0));
        let scroll_x = if desc.scroll.x.is_finite() {
            desc.scroll.x.max(0.0)
        } else {
            0.0
        };
        let offset_x = desc.rect.origin.x + padding_x;
        let hex_x = desc.rect.origin.x + gutter_w + padding_x - scroll_x;
        // 16 字节分组 Hex 列共占 48 列字符宽（16*2 + 15 单空格 + 1 分组空格），留 2 列间距后接 ASCII 列。
        let ascii_x = hex_x + 50.0 * col_w;
        let visible_rows = visible_hex_row_range_with_padding(
            desc.rect.height(),
            desc.scroll.y,
            eff_line_height,
            padding_y,
            desc.row_count(),
        );
        Self {
            gutter_w,
            col_w,
            line_h,
            padding_x,
            padding_y,
            offset_x,
            hex_x,
            ascii_x,
            visible_rows,
        }
    }

    /// 第 `col_in_row`（`0..16`）个字节在 Hex 列中的字符起始列偏移（含 8 字节分组间隙）。
    #[must_use]
    pub const fn hex_char_col(col_in_row: usize) -> usize {
        col_in_row * 3 + if col_in_row >= 8 { 1 } else { 0 }
    }

    /// 第 `col_in_row`（`0..16`）个字节在 Hex 列中的 X 矩形区间 `(x, width)`。
    #[must_use]
    pub fn hex_byte_x_span(&self, col_in_row: usize) -> (f32, f32) {
        let x = self.hex_x + Self::hex_char_col(col_in_row) as f32 * self.col_w;
        (x, 2.0 * self.col_w)
    }

    /// 第 `col_in_row`（`0..16`）个字节在 ASCII 列中的 X 矩形区间 `(x, width)`。
    #[must_use]
    pub fn ascii_byte_x_span(&self, col_in_row: usize) -> (f32, f32) {
        let x = self.ascii_x + col_in_row as f32 * self.col_w;
        (x, self.col_w)
    }

    /// 将屏幕坐标命中测试为字节偏移（支持点击 Hex 列或 ASCII 列）。
    #[must_use]
    pub fn hit_test_byte_offset(
        &self,
        rect: Rect,
        scroll_y: f32,
        pos: Vec2,
        total_len: usize,
    ) -> Option<usize> {
        if total_len == 0 || !rect.contains_point(pos) {
            return None;
        }
        let sy = if scroll_y.is_finite() {
            scroll_y.max(0.0)
        } else {
            0.0
        };
        let rel_y = pos.y - (rect.origin.y + self.padding_y) + sy;
        if rel_y < 0.0 || !rel_y.is_finite() {
            return None;
        }
        let row = (rel_y / self.line_h).floor() as usize;
        let row_start = row.checked_mul(HEX_VIEW_BYTES_PER_ROW)?;
        if row_start >= total_len {
            return None;
        }
        let row_bytes = (total_len - row_start).min(HEX_VIEW_BYTES_PER_ROW);

        let hex_end_x = self.hex_x + 48.0 * self.col_w;
        let ascii_end_x = self.ascii_x + 16.0 * self.col_w;

        let col_in_row = if pos.x >= self.hex_x && pos.x < hex_end_x {
            let char_col = ((pos.x - self.hex_x) / self.col_w).floor().max(0.0) as usize;
            let adjusted = if char_col >= 25 { char_col - 1 } else { char_col };
            (adjusted / 3).min(row_bytes.saturating_sub(1))
        } else if pos.x >= self.ascii_x && pos.x < ascii_end_x {
            let char_col = ((pos.x - self.ascii_x) / self.col_w).floor().max(0.0) as usize;
            char_col.min(row_bytes.saturating_sub(1))
        } else {
            return None;
        };

        Some(row_start + col_in_row)
    }
}

/// [`HexViewDesc`] 的交互状态。
#[derive(Clone, Debug, PartialEq)]
pub struct HexViewState {
    /// 垂直滚动偏移（逻辑像素）。
    pub scroll_y: f32,
    /// 水平滚动偏移（逻辑像素）。
    pub scroll_x: f32,
    /// 当前选中的字节偏移（0-based）。
    pub selected_byte: Option<usize>,
    /// 当前选中的字节区间 `(start, end)`（不含 `end`）。
    pub selection_range: Option<(usize, usize)>,
    /// 行高（逻辑像素）。
    pub line_height: f32,
    /// 字号（逻辑像素）。
    pub font_size: f32,
    /// 局部缩放倍率（默认 `1.0`，钳制在 `0.5..=3.0`）。
    pub zoom: f32,
}

impl Default for HexViewState {
    fn default() -> Self {
        Self {
            scroll_y: 0.0,
            scroll_x: 0.0,
            selected_byte: None,
            selection_range: None,
            line_height: HEX_VIEW_DEFAULT_LINE_HEIGHT,
            font_size: HEX_VIEW_DEFAULT_FONT_SIZE,
            zoom: 1.0,
        }
    }
}

impl HexViewState {
    /// 创建默认十六进制查看器状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 选中单个字节偏移（自动钳制至合法范围）。
    pub fn select_byte(&mut self, offset: usize, total_len: usize) {
        if total_len == 0 {
            self.selected_byte = None;
            self.selection_range = None;
            return;
        }
        let clamped = offset.min(total_len - 1);
        self.selected_byte = Some(clamped);
        self.selection_range = Some((clamped, clamped + 1));
    }

    /// 选中字节区间 `[start, start + len)`（自动钳制至合法范围）。
    pub fn select_range(&mut self, start: usize, len: usize, total_len: usize) {
        if total_len == 0 || len == 0 || start >= total_len {
            self.selected_byte = None;
            self.selection_range = None;
            return;
        }
        let end = start.saturating_add(len).min(total_len);
        self.selected_byte = Some(start);
        self.selection_range = Some((start, end));
    }

    /// 返回当前选中字节所在的 0-based 行号。
    #[must_use]
    pub fn selected_row(&self) -> Option<usize> {
        self.selected_byte.map(|b| b / HEX_VIEW_BYTES_PER_ROW)
    }

    /// 计算当前状态在给定视口高度下的有效行高（含局部缩放）。
    #[must_use]
    fn effective_line_height(&self, viewport_height: f32) -> f32 {
        let zoom = sanitize_widget_zoom(self.zoom);
        let base = if self.line_height.is_finite() && self.line_height > 0.0 {
            self.line_height
        } else {
            HEX_VIEW_DEFAULT_LINE_HEIGHT
        };
        effective_hex_line_height(base * zoom, viewport_height)
    }

    /// 计算当前状态的有效垂直内边距（含局部缩放）。
    #[must_use]
    fn effective_padding_y(&self) -> f32 {
        HEX_VIEW_PADDING_Y * sanitize_widget_zoom(self.zoom)
    }

    /// 将视口滚动到指定字节偏移所在行。
    pub fn scroll_to_offset(&mut self, offset: usize, viewport_height: f32, total_len: usize) {
        if total_len == 0 {
            self.scroll_y = 0.0;
            return;
        }
        let row_count = total_len.div_ceil(HEX_VIEW_BYTES_PER_ROW);
        let row = (offset.min(total_len - 1)) / HEX_VIEW_BYTES_PER_ROW;
        let line_h = self.effective_line_height(viewport_height);
        let pad_y = self.effective_padding_y();
        let view_h = (viewport_height - pad_y * 2.0).max(line_h);
        let max_scroll = (row_count as f32 * line_h - view_h).max(0.0);
        let row_top = row as f32 * line_h;
        let row_bottom = row_top + line_h;
        if !self.scroll_y.is_finite() {
            self.scroll_y = 0.0;
        }
        if row_top < self.scroll_y {
            self.scroll_y = row_top.clamp(0.0, max_scroll);
        } else if row_bottom > self.scroll_y + view_h {
            self.scroll_y = (row_bottom - view_h).clamp(0.0, max_scroll);
        }
    }

    /// 按行数增量垂直滚动视口。
    pub fn scroll_by_rows(&mut self, delta_rows: f32, viewport_height: f32, row_count: usize) {
        if !delta_rows.is_finite() || row_count == 0 {
            return;
        }
        let line_h = self.effective_line_height(viewport_height);
        let pad_y = self.effective_padding_y();
        let view_h = (viewport_height - pad_y * 2.0).max(line_h);
        let max_scroll = (row_count as f32 * line_h - view_h).max(0.0);
        let base = if self.scroll_y.is_finite() {
            self.scroll_y
        } else {
            0.0
        };
        self.scroll_y = (base + delta_rows * line_h).clamp(0.0, max_scroll);
    }
}

/// 虚拟化十六进制查看器描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct HexViewDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 数据源（字节切片或分页回调）。
    pub data: HexDataSource,
    /// 地址列显示的基址偏移（默认 `0`）。
    pub base_address: usize,
    /// 结构体字段/字节范围高亮列表。
    pub field_spans: Vec<HexFieldSpan>,
    /// 当前选中的字节偏移。
    pub selected_byte: Option<usize>,
    /// 当前选中的字节区间 `(start, end)`。
    pub selection_range: Option<(usize, usize)>,
    /// 水平/垂直滚动偏移。
    pub scroll: Vec2,
    /// 正文字号（逻辑像素）。
    pub font_size: f32,
    /// 行高（逻辑像素）。
    pub line_height: f32,
    /// 局部缩放倍率（默认 `1.0`，钳制在 `0.5..=3.0`）。
    pub zoom: f32,
    /// 是否由调用方显式指定过行高（未显式设置时调整字号自动派生行高）。
    line_height_explicit: bool,
    /// 无障碍标签。
    pub label: String,
    /// 基础 z-index。
    pub z: u16,
}

impl HexViewDesc {
    /// 基于任意 [`HexDataSource`] 创建十六进制查看器描述符。
    #[must_use]
    pub fn new(rect: Rect, data: HexDataSource) -> Self {
        Self {
            rect,
            data,
            base_address: 0,
            field_spans: Vec::new(),
            selected_byte: None,
            selection_range: None,
            scroll: Vec2::ZERO,
            font_size: HEX_VIEW_DEFAULT_FONT_SIZE,
            line_height: HEX_VIEW_DEFAULT_LINE_HEIGHT,
            zoom: 1.0,
            line_height_explicit: false,
            label: "Hex View".to_owned(),
            z: 600,
        }
    }

    /// 从共享字节切片创建十六进制查看器描述符。
    #[must_use]
    pub fn from_bytes(rect: Rect, bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::new(rect, HexDataSource::from_bytes(bytes))
    }

    /// 设置地址列显示基址。
    #[must_use]
    pub fn with_base_address(mut self, base_address: usize) -> Self {
        self.base_address = base_address;
        self
    }

    /// 附加结构体字段/字节范围高亮列表。
    #[must_use]
    pub fn with_field_spans(mut self, field_spans: Vec<HexFieldSpan>) -> Self {
        self.field_spans = field_spans;
        self
    }

    /// 设置当前选中的字节偏移。
    #[must_use]
    pub fn with_selected_byte(mut self, selected_byte: Option<usize>) -> Self {
        self.selected_byte = selected_byte;
        self
    }

    /// 设置当前选中的字节区间 `(start, end)`。
    #[must_use]
    pub fn with_selection_range(mut self, selection_range: Option<(usize, usize)>) -> Self {
        self.selection_range = selection_range;
        self
    }

    /// 设置滚动偏移。
    #[must_use]
    pub fn with_scroll(mut self, scroll: Vec2) -> Self {
        self.scroll = scroll;
        self
    }

    /// 设置字号；若尚未显式调用 [`Self::with_line_height`]，按默认行高比自动派生行高。
    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        if !self.line_height_explicit && font_size.is_finite() && font_size > 0.0 {
            self.line_height =
                font_size * (HEX_VIEW_DEFAULT_LINE_HEIGHT / HEX_VIEW_DEFAULT_FONT_SIZE);
        }
        self
    }

    /// 设置行高（显式覆盖自动派生行高）。
    #[must_use]
    pub fn with_line_height(mut self, line_height: f32) -> Self {
        self.line_height = line_height;
        self.line_height_explicit = true;
        self
    }

    /// 设置局部缩放倍率（非有限值回退 `1.0`，钳制到 `0.5..=3.0`）。
    #[must_use]
    pub fn with_zoom(mut self, zoom: f32) -> Self {
        self.zoom = sanitize_widget_zoom(zoom);
        self
    }

    /// 返回归一化后的有效局部缩放倍率。
    #[must_use]
    pub fn effective_zoom(&self) -> f32 {
        sanitize_widget_zoom(self.zoom)
    }

    /// 返回按局部缩放倍率联动后的有效字号（逻辑像素）。
    #[must_use]
    pub fn effective_font_size(&self) -> f32 {
        let base = if self.font_size.is_finite() && self.font_size > 0.0 {
            self.font_size
        } else {
            HEX_VIEW_DEFAULT_FONT_SIZE
        };
        base * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的未钳制行高（逻辑像素）。
    #[must_use]
    pub fn effective_line_height_unclamped(&self) -> f32 {
        let base = if self.line_height.is_finite() && self.line_height > 0.0 {
            self.line_height
        } else {
            HEX_VIEW_DEFAULT_LINE_HEIGHT
        };
        base * self.effective_zoom()
    }

    /// 返回在当前矩形高度下钳制后的有效行高（逻辑像素）。
    #[must_use]
    pub fn effective_line_height(&self) -> f32 {
        effective_hex_line_height(self.effective_line_height_unclamped(), self.rect.height())
    }

    /// 返回按局部缩放倍率联动后的水平内边距（逻辑像素）。
    #[must_use]
    pub fn effective_padding_x(&self) -> f32 {
        HEX_VIEW_PADDING_X * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的垂直内边距（逻辑像素）。
    #[must_use]
    pub fn effective_padding_y(&self) -> f32 {
        HEX_VIEW_PADDING_Y * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的容器圆角半径（逻辑像素）。
    #[must_use]
    pub fn effective_radius(&self) -> f32 {
        HEX_VIEW_RADIUS * self.effective_zoom()
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 总行数（按每行 16 字节计算）。
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.data.row_count()
    }

    /// 计算当前视口可见行区间 `[first_row, end_row)`。
    #[must_use]
    pub fn visible_row_range(&self) -> (usize, usize) {
        visible_hex_row_range_with_padding(
            self.rect.height(),
            self.scroll.y,
            self.effective_line_height_unclamped(),
            self.effective_padding_y(),
            self.row_count(),
        )
    }

    /// 查询覆盖指定字节偏移的第一个字段高亮标注。
    #[must_use]
    pub fn field_at(&self, byte_offset: usize) -> Option<&HexFieldSpan> {
        self.field_spans
            .iter()
            .find(|span| span.contains(byte_offset))
    }

    /// 将屏幕坐标命中测试为字节偏移。
    #[must_use]
    pub fn hit_test_byte_offset(&self, pos: Vec2) -> Option<usize> {
        HexViewLayout::compute(self).hit_test_byte_offset(
            self.rect,
            self.scroll.y,
            pos,
            self.data.len(),
        )
    }
}

fn clip_x_span(x: f32, w: f32, clip_left: f32, clip_right: f32) -> Option<(f32, f32)> {
    if !x.is_finite() || !w.is_finite() {
        return None;
    }
    let lo = x.max(clip_left);
    let hi = (x + w).min(clip_right);
    (hi > lo).then_some((lo, hi - lo))
}

#[expect(clippy::too_many_arguments)]
fn emit_byte_range_strips(
    primitives: &mut Vec<unbound_gpu::data::GpuPrimitiveInstance>,
    layout: &HexViewLayout,
    row_start: usize,
    row_bytes: usize,
    y: f32,
    range_start: usize,
    range_end: usize,
    clip_left: f32,
    clip_right: f32,
    token: Token,
    alpha: f32,
    z: u16,
) {
    let row_end = row_start + row_bytes;
    let lo = range_start.max(row_start);
    let hi = range_end.min(row_end);
    if lo >= hi {
        return;
    }
    let col_start = lo - row_start;
    let col_end = hi - row_start;

    // Hex 列高亮条带（若跨越第 8 字节分组间隙则按连续覆盖条带绘制）。
    let (hx0, _) = layout.hex_byte_x_span(col_start);
    let (hx1_start, hx1_w) = layout.hex_byte_x_span(col_end - 1);
    if let Some((cx, cw)) = clip_x_span(hx0, (hx1_start + hx1_w) - hx0, clip_left, clip_right) {
        let mut prim = surface(
            Rect::new(cx, y + 1.0, cw, (layout.line_h - 2.0).max(4.0)),
            2.0,
            token,
            z,
        );
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha);
        primitives.push(prim);
    }

    // ASCII 列高亮条带。
    let (ax0, _) = layout.ascii_byte_x_span(col_start);
    let (ax1_start, ax1_w) = layout.ascii_byte_x_span(col_end - 1);
    if let Some((cx, cw)) = clip_x_span(ax0, (ax1_start + ax1_w) - ax0, clip_left, clip_right) {
        let mut prim = surface(
            Rect::new(cx, y + 1.0, cw, (layout.line_h - 2.0).max(4.0)),
            2.0,
            token,
            z,
        );
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha);
        primitives.push(prim);
    }
}

/// 发射虚拟化十六进制查看器图元（容器 + 偏移槽 + 可见行字段高亮/选区 + 焦点环 + 分桶字形）。
#[must_use]
pub fn emit_hex_view(
    node: u64,
    desc: &HexViewDesc,
    state: ControlState,
    colored_glyphs: &[(Token, Vec<GlyphQuad>)],
) -> WidgetOutput {
    let total_glyphs: usize = colored_glyphs.iter().map(|(_, q)| q.len()).sum();
    let mut primitives = Vec::with_capacity(8 + total_glyphs);
    let mut payloads = Vec::with_capacity(total_glyphs);

    let layout = HexViewLayout::compute(desc);
    let zoom = desc.effective_zoom();
    let radius = desc.effective_radius();
    let clip_inset = 4.0 * zoom;
    let total_len = desc.data.len();
    let scroll_y = if desc.scroll.y.is_finite() {
        desc.scroll.y.max(0.0)
    } else {
        0.0
    };
    let clip_left = desc.rect.origin.x + layout.gutter_w + clip_inset;
    let clip_right = (desc.rect.max().x - clip_inset).max(clip_left);

    let border = if state.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.phase == PointerPhase::Hovered {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE
    };
    primitives.push(outlined(
        desc.rect,
        radius,
        Token::CODE_BG,
        border,
        HEX_VIEW_BORDER,
        0.0,
        desc.z,
    ));

    // 地址槽底板。
    primitives.push(surface(
        Rect::new(
            desc.rect.origin.x + 2.0,
            desc.rect.origin.y + 2.0,
            layout.gutter_w,
            (desc.rect.height() - 4.0).max(8.0),
        ),
        2.0,
        Token::SURFACE_RAISED,
        desc.z + 1,
    ));

    // 仅针对当前可见行范围发射结构体字段与选区高亮条带（O(视口行数)）。
    let (first_row, end_row) = layout.visible_rows;
    let active_sel = desc
        .selection_range
        .filter(|(s, e)| s < e)
        .or_else(|| desc.selected_byte.map(|b| (b, b + 1)));

    for row in first_row..end_row {
        let row_start = row * HEX_VIEW_BYTES_PER_ROW;
        if row_start >= total_len {
            break;
        }
        let row_bytes = (total_len - row_start).min(HEX_VIEW_BYTES_PER_ROW);
        let y = desc.rect.origin.y + layout.padding_y + row as f32 * layout.line_h - scroll_y;
        if y + layout.line_h <= desc.rect.origin.y || y >= desc.rect.max().y {
            continue;
        }

        for span in &desc.field_spans {
            if span.len == 0 {
                continue;
            }
            emit_byte_range_strips(
                &mut primitives,
                &layout,
                row_start,
                row_bytes,
                y,
                span.offset,
                span.end(),
                clip_left,
                clip_right,
                span.color_token,
                0.28,
                desc.z + 1,
            );
        }

        if let Some((sel_start, sel_end)) = active_sel {
            emit_byte_range_strips(
                &mut primitives,
                &layout,
                row_start,
                row_bytes,
                y,
                sel_start,
                sel_end,
                clip_left,
                clip_right,
                Token::SELECTION,
                0.55,
                desc.z + 2,
            );
        }
    }

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, radius));

    for (token, quads) in colored_glyphs {
        if !quads.is_empty() {
            glyphs(
                quads,
                *token,
                desc.z + 4,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Text)
    });

    let hex_label = if desc.label.trim().is_empty() {
        "Hex view".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::TextInput, hex_label, desc.rect)
        .read_only(true)
        .disabled(state.disabled)
        .with_focusable(!state.disabled);
    if !state.disabled {
        a11y = a11y.with_actions(A11yActions::from_iter([
            A11yAction::Click,
            A11yAction::Focus,
        ]));
    }
    a11y.description = format!("{total_len} bytes, {} rows", desc.row_count());

    if first_row < end_row && total_len > 0 {
        let vis_offset = first_row * HEX_VIEW_BYTES_PER_ROW;
        let vis_len = (end_row - first_row) * HEX_VIEW_BYTES_PER_ROW;
        let chunk = desc.data.read_range(vis_offset, vis_len);
        let mut summary = String::new();
        for (i, row_slice) in chunk.chunks(HEX_VIEW_BYTES_PER_ROW).enumerate() {
            let line = format!(
                "{}  {}  {}\n",
                format_hex_offset(desc.base_address.saturating_add(vis_offset + i * HEX_VIEW_BYTES_PER_ROW)),
                format_hex_row_bytes(row_slice),
                format_ascii_row(row_slice)
            );
            if summary.len() + line.len() > HEX_VIEW_A11Y_MAX_BYTES {
                break;
            }
            summary.push_str(&line);
        }
        if !summary.is_empty() {
            a11y.value = summary;
        }
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

fn push_hex_token_quads(
    buckets: &mut Vec<(Token, Vec<GlyphQuad>)>,
    token: Token,
    quads: impl IntoIterator<Item = GlyphQuad>,
) {
    if let Some((_, existing)) = buckets.iter_mut().find(|(t, _)| *t == token) {
        existing.extend(quads);
    } else {
        let collected: Vec<GlyphQuad> = quads.into_iter().collect();
        if !collected.is_empty() {
            buckets.push((token, collected));
        }
    }
}

impl UiWidget for HexViewDesc {
    type State = HexViewState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::VirtualCollection { kind: unbound_input::VirtualCollectionKind::List };

    const SKELETON_CONTRACT: crate::skeleton::SkeletonContract =
        crate::skeleton::SkeletonContract::Custom {
            reason: "streaming hex byte view with block-cache placeholders",
        };

    fn initial_state(&self) -> Self::State {
        let mut state = HexViewState::new();
        state.selected_byte = self.selected_byte;
        state.selection_range = self.selection_range;
        if self.scroll.x.is_finite() {
            state.scroll_x = self.scroll.x.max(0.0);
        }
        if self.scroll.y.is_finite() {
            state.scroll_y = self.scroll.y.max(0.0);
        }
        if self.font_size.is_finite() && self.font_size > 0.0 {
            state.font_size = self.font_size;
        }
        if self.line_height.is_finite() && self.line_height > 0.0 {
            state.line_height = self.line_height;
        }
        state.zoom = self.effective_zoom();
        state
    }

    fn sync_state(&self, state: &mut Self::State) {
        if self.font_size.is_finite() && self.font_size > 0.0 {
            state.font_size = self.font_size;
        }
        if self.line_height.is_finite() && self.line_height > 0.0 {
            state.line_height = self.line_height;
        }
        state.zoom = self.effective_zoom();
        let total = self.data.len();
        if let Some(sel) = state.selected_byte
            && (total == 0 || sel >= total)
        {
            state.selected_byte = None;
            state.selection_range = None;
        }
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(560.0), self.rect.height().max(220.0))
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            let total_len = self.data.len();
            let row_count = self.row_count();
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    let mut desc = self.clone();
                    desc.rect = rect;
                    desc.scroll = Vec2::new(state.scroll_x, state.scroll_y);
                    desc.font_size = state.font_size;
                    desc.line_height = state.line_height;
                    desc.zoom = state.zoom;
                    if let Some(offset) = desc.hit_test_byte_offset(*pos) {
                        state.select_byte(offset, total_len);
                        state.scroll_to_offset(offset, rect.height(), total_len);
                        return WidgetReduceOutcome::consumed();
                    }
                    false
                }
                WidgetInputEvent::Wheel { delta } => {
                    let prev_y = state.scroll_y;
                    if delta.y.abs() > 1e-4 {
                        state.scroll_by_rows(-delta.y * 3.0, rect.height(), row_count);
                    }
                    (state.scroll_y - prev_y).abs() > 1e-4
                }
                WidgetInputEvent::Command { id, .. } => {
                    use unbound_input::commands::builtin_commands as bc;
                    if total_len == 0 {
                        return WidgetReduceOutcome::ignored();
                    }
                    let cur = state.selected_byte.unwrap_or(0).min(total_len - 1);
                    let next = match id.as_str() {
                        bc::NAV_LEFT => cur.saturating_sub(1),
                        bc::NAV_RIGHT => (cur + 1).min(total_len - 1),
                        bc::NAV_UP => cur.saturating_sub(HEX_VIEW_BYTES_PER_ROW),
                        bc::NAV_DOWN => {
                            cur.saturating_add(HEX_VIEW_BYTES_PER_ROW).min(total_len - 1)
                        }
                        bc::NAV_HOME => 0,
                        bc::NAV_END => total_len - 1,
                        bc::NAV_PAGE_UP => {
                            let line_h = state.effective_line_height(rect.height());
                            let pad_y = state.effective_padding_y();
                            let page_rows = ((rect.height() - pad_y * 2.0).max(line_h) / line_h)
                                .floor()
                                .max(1.0) as usize;
                            cur.saturating_sub(page_rows * HEX_VIEW_BYTES_PER_ROW)
                        }
                        bc::NAV_PAGE_DOWN => {
                            let line_h = state.effective_line_height(rect.height());
                            let pad_y = state.effective_padding_y();
                            let page_rows = ((rect.height() - pad_y * 2.0).max(line_h) / line_h)
                                .floor()
                                .max(1.0) as usize;
                            cur.saturating_add(page_rows * HEX_VIEW_BYTES_PER_ROW)
                                .min(total_len - 1)
                        }
                        _ => return WidgetReduceOutcome::ignored(),
                    };
                    state.select_byte(next, total_len);
                    state.scroll_to_offset(next, rect.height(), total_len);
                    true
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        desc.selected_byte = state.selected_byte.or(self.selected_byte);
        desc.selection_range = state.selection_range.or(self.selection_range);
        desc.scroll = Vec2::new(state.scroll_x, state.scroll_y);
        desc.font_size = state.font_size;
        desc.line_height = state.line_height;
        desc.zoom = state.zoom;

        let layout = HexViewLayout::compute(&desc);
        let zoom = desc.effective_zoom();
        let eff_font_size = desc.effective_font_size();
        let clip_inset = 4.0 * zoom;
        let (first_row, end_row) = layout.visible_rows;
        let total_len = desc.data.len();
        let scroll_y = if desc.scroll.y.is_finite() {
            desc.scroll.y.max(0.0)
        } else {
            0.0
        };
        let clip_left = rect.origin.x + layout.gutter_w + clip_inset;
        let clip_right = (rect.max().x - clip_inset).max(clip_left);

        let mut buckets: Vec<(Token, Vec<GlyphQuad>)> = Vec::with_capacity(6);
        if first_row < end_row && total_len > 0 {
            let vis_offset = first_row * HEX_VIEW_BYTES_PER_ROW;
            let vis_len = (end_row - first_row) * HEX_VIEW_BYTES_PER_ROW;
            let chunk = desc.data.read_range(vis_offset, vis_len);

            for (idx, row_slice) in chunk.chunks(HEX_VIEW_BYTES_PER_ROW).enumerate() {
                let row = first_row + idx;
                let row_offset = vis_offset + idx * HEX_VIEW_BYTES_PER_ROW;
                let y = rect.origin.y + layout.padding_y + row as f32 * layout.line_h - scroll_y;
                if y + layout.line_h <= rect.origin.y || y >= rect.max().y {
                    continue;
                }

                // 1. 偏移地址列（`0x00000000`）。
                let addr_str = format_hex_offset(desc.base_address.saturating_add(row_offset));
                let addr_r = Rect::new(
                    layout.offset_x,
                    y,
                    (layout.gutter_w - layout.padding_x).max(8.0 * zoom),
                    layout.line_h,
                );
                let addr_quads = text_ctx.shape_line_monospace(
                    &addr_str,
                    addr_r,
                    eff_font_size,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                );
                push_hex_token_quads(&mut buckets, Token::TEXT_SECONDARY, addr_quads);

                // 2. 16 字节 Hex 列（分组对齐）。
                let hex_str = format_hex_row_bytes(row_slice);
                let hex_r = Rect::new(
                    layout.hex_x,
                    y,
                    (clip_right - layout.hex_x).max(48.0 * layout.col_w),
                    layout.line_h,
                );
                let hex_quads = text_ctx
                    .shape_line_monospace(
                        &hex_str,
                        hex_r,
                        eff_font_size,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    )
                    .into_iter()
                    .filter(|q| q.rect.max().x > clip_left && q.rect.origin.x < clip_right);
                push_hex_token_quads(&mut buckets, Token::CODE_TEXT, hex_quads);

                // 3. ASCII 可打印字符列。
                let ascii_str = format_ascii_row(row_slice);
                let ascii_r = Rect::new(
                    layout.ascii_x,
                    y,
                    (clip_right - layout.ascii_x).max(16.0 * layout.col_w),
                    layout.line_h,
                );
                let ascii_quads = text_ctx
                    .shape_line_monospace(
                        &ascii_str,
                        ascii_r,
                        eff_font_size,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    )
                    .into_iter()
                    .filter(|q| q.rect.max().x > clip_left && q.rect.origin.x < clip_right);
                push_hex_token_quads(&mut buckets, Token::TEXT_SECONDARY, ascii_quads);
            }
        }

        emit_hex_view(node, &desc, control, &buckets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_formatting_matches_grouped_layout() {
        assert_eq!(format_hex_offset(0x0010_2030), "0x00102030");
        let row = [
            0x44, 0x58, 0x42, 0x43, 0x01, 0x02, 0x03, 0x04, 0x41, 0x42, 0x00, 0x7F, 0x20, 0x7E,
            0xFF, 0x10,
        ];
        assert_eq!(
            format_hex_row_bytes(&row),
            "44 58 42 43 01 02 03 04  41 42 00 7F 20 7E FF 10"
        );
        assert_eq!(format_ascii_row(&row), "DXBC....AB.. ~..");
    }

    #[test]
    fn paged_source_reads_only_requested_window() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        let src = HexDataSource::from_paged(1_048_576, move |offset, len| {
            calls_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            (offset..offset + len).map(|i| (i & 0xFF) as u8).collect()
        });
        assert_eq!(src.len(), 1_048_576);
        assert_eq!(src.row_count(), 65_536);
        let slice = src.read_range(32, 4);
        assert_eq!(slice, vec![32, 33, 34, 35]);
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);
    }
}
