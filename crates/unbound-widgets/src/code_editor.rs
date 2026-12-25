//! 可编辑代码编辑器（CodeEditor），支持行号槽、当前行高亮、单行/跨行选区、括号匹配、
//! 多语言增量语法高亮缓存（[`SyntaxHighlightCache`]）、只读/可编辑模式边界、键盘光标移动、
//! 鼠标点击与拖拽选区、滚轮/翻页视口滚动、IME 预编辑与提交、外部词法高亮钩子、
//! 行内查找高亮与撤回/重做栈。

use std::sync::Arc;

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::syntax::{LineHighlightState, SyntaxHighlightCache, SyntaxLanguage, SyntaxSpan};
use unbound_text::{GlyphQuad, SpanColor};
use unbound_theme::Token;

use crate::code_block::{
    CODE_LINE_HEIGHT, CodeLanguage, CodeSpan, SyntaxToken, highlight_line_for_language,
    highlight_line_with_state, prescan_block_comments,
};
use crate::primitive::{glyphs, glyphs_colored, outlined, surface, surface_colored};
use crate::rich_text_line::{ColoredGlyphQuad, SpanDecoration};
use crate::soft_wrap::{
    SoftWrapLayout, SoftWrapMode, SoftWrapStrategy, VisualSubLine, compute_soft_wrap_max_cols,
    grapheme_display_cols, subline_visual_cols_up_to,
};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput, sanitize_widget_zoom};

/// 编辑器容器圆角，对齐 WinUI `ControlCornerRadius`（4）。
const EDITOR_RADIUS: f32 = 4.0;
/// 编辑器描边宽度，对齐 WinUI `TextControlBorderThemeThickness`（1）。
const EDITOR_BORDER: f32 = 1.0;
/// 默认正文字号（逻辑像素）。
pub const CODE_EDITOR_DEFAULT_FONT_SIZE: f32 = 13.0;
/// 编辑器顶部/底部文本内边距（逻辑像素）。
pub(crate) const CODE_EDITOR_PADDING_Y: f32 = 6.0;
/// 行号槽右边缘到代码首列的水平间距（逻辑像素）。
pub(crate) const CODE_EDITOR_TEXT_GAP_X: f32 = 10.0;
/// 制表符视觉对齐宽度（列数）。
pub(crate) const CODE_EDITOR_TAB_WIDTH: usize = 4;
/// 无障碍节点文本值最大字节数（避免每帧整文档拼接）。
const CODE_EDITOR_A11Y_MAX_BYTES: usize = 2048;

/// 撤销/重做栈最大快照条数上限（防止长会话无限增长）。
pub const CODE_EDITOR_MAX_UNDO_SNAPSHOTS: usize = 128;
/// 撤销/重做栈累计文本字节上限（16 MiB，防止大文本编辑期内存雪崩）。
pub const CODE_EDITOR_MAX_UNDO_TOTAL_BYTES: usize = 16 * 1024 * 1024;

/// 计算等宽字体的单列水平步进（逻辑像素）。
#[must_use]
pub fn monospace_col_advance(font_size: f32) -> f32 {
    let fs = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        CODE_EDITOR_DEFAULT_FONT_SIZE
    };
    (fs * 0.6).max(4.0)
}

/// 根据行号位数、字号与局部缩放倍率计算行号槽自然宽度（逻辑像素）。
#[must_use]
pub fn gutter_width_for_digits_zoomed(digits: usize, font_size: f32, zoom: f32) -> f32 {
    let z = sanitize_widget_zoom(zoom);
    let col_w = monospace_col_advance(font_size);
    (digits.max(1) as f32 * col_w + 16.0 * z).max(32.0 * z)
}

/// 根据行号位数与字号计算行号槽自然宽度（逻辑像素）。
#[must_use]
pub fn gutter_width_for_digits(digits: usize, font_size: f32) -> f32 {
    gutter_width_for_digits_zoomed(digits, font_size, 1.0)
}

/// 根据总行数与字号计算行号槽自然宽度（逻辑像素）。
#[must_use]
pub fn gutter_width_for_lines(line_count: usize, font_size: f32) -> f32 {
    let digits = (line_count.max(1).ilog10() as usize + 1).max(3);
    gutter_width_for_digits(digits, font_size)
}

/// 无状态纯函数：计算代码编辑器在给定视口宽度、行号位数、基础字号与缩放倍率下的正文可用视口宽度（逻辑像素）。
#[must_use]
pub fn compute_code_editor_text_view_width(
    rect_width: f32,
    gutter_digits: usize,
    font_size: f32,
    zoom: f32,
) -> f32 {
    if !rect_width.is_finite() || rect_width <= 0.0 {
        return 0.0;
    }
    let z = sanitize_widget_zoom(zoom);
    let base_font = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        CODE_EDITOR_DEFAULT_FONT_SIZE
    };
    let eff_font = base_font * z;
    let natural_gutter = gutter_width_for_digits_zoomed(gutter_digits, eff_font, z);
    let gutter_w = natural_gutter.min((rect_width * 0.35).max(0.0));
    let text_gap_x = CODE_EDITOR_TEXT_GAP_X * z;
    let clip_inset = 4.0 * z;
    (rect_width - gutter_w - text_gap_x - clip_inset).max(0.0)
}

/// 无状态纯函数：计算代码编辑器在给定视口宽度、行号位数、基础字号与缩放倍率下的软换行最大等宽列数（预留 2 列防右溢边距，保底 1 列）。
#[must_use]
pub fn compute_code_editor_wrap_max_cols(
    rect_width: f32,
    gutter_digits: usize,
    font_size: f32,
    zoom: f32,
) -> usize {
    let z = sanitize_widget_zoom(zoom);
    let base_font = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        CODE_EDITOR_DEFAULT_FONT_SIZE
    };
    let eff_font = base_font * z;
    let view_w = compute_code_editor_text_view_width(rect_width, gutter_digits, font_size, zoom);
    let col_w = monospace_col_advance(eff_font);
    compute_soft_wrap_max_cols(view_w, col_w)
}

/// 计算单个 Unicode 字符在等宽代码视图中的显示列宽（ASCII 为 1，CJK/全角/Emoji 为 2，零宽/控制字符为 0）。
#[must_use]
pub fn char_display_cols(ch: char) -> usize {
    if ch == '\t' {
        return CODE_EDITOR_TAB_WIDTH;
    }
    if ch.is_control() {
        return 0;
    }
    let cp = ch as u32;
    if matches!(
        cp,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200F
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0xFEFF
    ) {
        return 0;
    }
    if matches!(
        cp,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x303E
            | 0x3040..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    ) {
        2
    } else {
        1
    }
}

/// 计算单行从行首至字符列 `char_col`（不含）的累计视觉列宽（正确处理制表符对齐与宽字符）。
#[must_use]
pub fn line_visual_cols_up_to(line: &str, char_col: usize) -> usize {
    let mut col = 0usize;
    for ch in line.chars().take(char_col) {
        if ch == '\t' {
            col += CODE_EDITOR_TAB_WIDTH - (col % CODE_EDITOR_TAB_WIDTH);
        } else {
            col += char_display_cols(ch);
        }
    }
    col
}

/// 在给定矩形高度下计算安全的有效行高。
#[must_use]
pub(crate) fn effective_line_height(line_height: f32, rect_height: f32) -> f32 {
    let base = if line_height.is_finite() && line_height > 0.0 {
        line_height
    } else {
        CODE_LINE_HEIGHT
    };
    if rect_height.is_finite() && rect_height > 0.0 {
        base.min((rect_height * 0.5).max(1.0))
    } else {
        base
    }
}

/// 在给定矩形宽度下计算钳制后的有效行号槽宽度。
#[cfg(test)]
#[must_use]
pub(crate) fn effective_gutter_width(rect_width: f32, line_count: usize, font_size: f32) -> f32 {
    let natural = gutter_width_for_lines(line_count, font_size);
    if rect_width.is_finite() && rect_width > 0.0 {
        natural.min((rect_width * 0.35).max(0.0))
    } else {
        0.0
    }
}

/// 按滚动偏移、视口高度与垂直内边距计算可见行区间 `[first_line, end_line)`。
#[must_use]
pub(crate) fn visible_line_range_with_padding(
    rect_height: f32,
    scroll_y: f32,
    line_height: f32,
    padding_y: f32,
    line_count: usize,
) -> (usize, usize) {
    let total = line_count.max(1);
    let line_h = effective_line_height(line_height, rect_height);
    let pad_y = if padding_y.is_finite() && padding_y >= 0.0 {
        padding_y
    } else {
        CODE_EDITOR_PADDING_Y
    };
    let sy = if scroll_y.is_finite() {
        scroll_y.max(0.0)
    } else {
        0.0
    };
    let first_line = ((sy / line_h).floor().max(0.0) as usize).min(total.saturating_sub(1));
    let view_h = if rect_height.is_finite() && rect_height > 0.0 {
        (rect_height - pad_y * 2.0).max(line_h)
    } else {
        line_h
    };
    let visible_rows = (view_h / line_h).ceil() as usize + 1;
    let end_line = first_line.saturating_add(visible_rows).min(total);
    (first_line, end_line)
}

/// 单行内的词法高亮片段（按字符列区间 `[start_col, end_col)` 着色）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CodeHighlightSpan {
    /// 起始字符列（含）。
    pub start_col: usize,
    /// 结束字符列（不含）。
    pub end_col: usize,
    /// 该片段使用的主题颜色令牌。
    pub token: Token,
}

/// 外部词法高亮器钩子接口，允许宿主按行注入自定义语法着色。
pub trait CodeHighlighter: Send + Sync + 'static {
    /// 对第 `line_index` 行（0-based）的源码文本 `line` 返回高亮片段列表。
    fn highlight_line(&self, line_index: usize, line: &str) -> Vec<CodeHighlightSpan>;
}

/// 可克隆、可比较的外部词法高亮提供器封装。
#[derive(Clone)]
pub struct CodeHighlightProvider {
    inner: Arc<dyn CodeHighlighter>,
}

impl CodeHighlightProvider {
    /// 从实现 [`CodeHighlighter`] 的类型构造高亮提供器。
    #[must_use]
    pub fn new<H: CodeHighlighter>(highlighter: H) -> Self {
        Self {
            inner: Arc::new(highlighter),
        }
    }

    /// 从已共享的 `Arc<dyn CodeHighlighter>` 构造高亮提供器。
    #[must_use]
    pub fn from_arc(inner: Arc<dyn CodeHighlighter>) -> Self {
        Self { inner }
    }

    /// 对指定行执行词法高亮。
    #[must_use]
    pub fn highlight_line(&self, line_index: usize, line: &str) -> Vec<CodeHighlightSpan> {
        self.inner.highlight_line(line_index, line)
    }
}

impl core::fmt::Debug for CodeHighlightProvider {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("CodeHighlightProvider")
            .field("ptr", &Arc::as_ptr(&self.inner))
            .finish()
    }
}

impl PartialEq for CodeHighlightProvider {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

/// 内置多语言词法高亮器，支持 Rust/HLSL/GLSL/MSL/SPIR-V/JSON 与跨行 `/* */` 注释状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageHighlighter {
    language: CodeLanguage,
    line_in_block_comment: Vec<bool>,
}

impl LanguageHighlighter {
    /// 创建单行模式的多语言高亮器。
    #[must_use]
    pub fn new(language: CodeLanguage) -> Self {
        Self {
            language,
            line_in_block_comment: Vec::new(),
        }
    }

    /// 基于完整行切片预扫描跨行 `/* */` 注释状态并创建高亮器。
    #[must_use]
    pub fn from_lines<S: AsRef<str>>(language: CodeLanguage, lines: &[S]) -> Self {
        let line_in_block_comment = if matches!(
            language,
            CodeLanguage::Rust | CodeLanguage::Hlsl | CodeLanguage::Glsl | CodeLanguage::Msl
        ) {
            prescan_block_comments(lines)
        } else {
            Vec::new()
        };
        Self {
            language,
            line_in_block_comment,
        }
    }

    /// 基于完整源码文本预扫描跨行 `/* */` 注释状态并创建高亮器。
    #[must_use]
    pub fn from_source(language: CodeLanguage, source: &str) -> Self {
        if matches!(
            language,
            CodeLanguage::Rust | CodeLanguage::Hlsl | CodeLanguage::Glsl | CodeLanguage::Msl
        ) && source.contains("/*")
        {
            let lines: Vec<&str> = source.split('\n').collect();
            Self::from_lines(language, &lines)
        } else {
            Self::new(language)
        }
    }

    /// 返回当前绑定的高亮语言。
    #[must_use]
    pub const fn language(&self) -> CodeLanguage {
        self.language
    }
}

impl CodeHighlighter for LanguageHighlighter {
    fn highlight_line(&self, line_index: usize, line: &str) -> Vec<CodeHighlightSpan> {
        let in_block_comment = self
            .line_in_block_comment
            .get(line_index)
            .copied()
            .unwrap_or(false);
        let spans = highlight_line_with_state(line, self.language, in_block_comment);
        let mut result = Vec::with_capacity(spans.len());
        let mut cursor_byte = 0usize;
        let mut cursor_col = 0usize;
        for span in spans {
            if span.token == SyntaxToken::Plain {
                continue;
            }
            let s_byte = span.range.start.clamp(cursor_byte, line.len());
            let e_byte = span.range.end.clamp(s_byte, line.len());
            if e_byte == s_byte {
                continue;
            }
            cursor_col += line.get(cursor_byte..s_byte).unwrap_or("").chars().count();
            let start_col = cursor_col;
            let span_cols = line.get(s_byte..e_byte).unwrap_or("").chars().count();
            cursor_col += span_cols;
            cursor_byte = e_byte;
            result.push(CodeHighlightSpan {
                start_col,
                end_col: start_col + span_cols,
                token: span.token.token(),
            });
        }
        result
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EditorSnapshot {
    source: String,
    cursor_line: usize,
    cursor_col: usize,
    /// 快照对应的内容状态代际号（用于撤销/重做精准命中 `save_point`）。
    content_generation: u64,
}

/// `emit_laid_out` 阶段使用的内部可变软换行缓存载荷（保证布局宽度变化时仅重建一次，后续静帧零开销）。
#[derive(Clone, Debug)]
pub(crate) struct WrapRenderCacheInner {
    pub(crate) layout: SoftWrapLayout,
    pub(crate) revision: u64,
    pub(crate) max_cols: usize,
    pub(crate) strategy: SoftWrapStrategy,
    pub(crate) initialized: bool,
    pub(crate) build_count: u64,
}

impl Default for WrapRenderCacheInner {
    fn default() -> Self {
        Self {
            layout: SoftWrapLayout::new("", 1, SoftWrapStrategy::Grapheme),
            revision: 0,
            max_cols: 0,
            strategy: SoftWrapStrategy::Grapheme,
            initialized: false,
            build_count: 0,
        }
    }
}

/// 线程安全的内部可变软换行渲染缓存包装（实现 `Clone + Debug + Default + Send + Sync`）。
#[derive(Debug, Default)]
pub(crate) struct WrapRenderCache(std::sync::Mutex<WrapRenderCacheInner>);

impl Clone for WrapRenderCache {
    fn clone(&self) -> Self {
        let inner = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        Self(std::sync::Mutex::new(inner))
    }
}

impl WrapRenderCache {
    pub(crate) fn lock_inner(&self) -> std::sync::MutexGuard<'_, WrapRenderCacheInner> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn invalidate(&self) {
        let mut guard = self.lock_inner();
        guard.initialized = false;
        guard.max_cols = 0;
        guard.revision = 0;
    }
}

/// [`CodeEditorDesc`] 的交互状态。
#[derive(Clone, Debug)]
pub struct CodeEditorState {
    /// 源码缓冲区。
    pub source: String,
    /// 0-based 当前光标所在行。
    pub cursor_line: usize,
    /// 0-based 当前光标所在列（按字符索引）。
    pub cursor_col: usize,
    /// 可选选区 `(start_line, start_col)..(end_line, end_col)`。
    pub selection: Option<((usize, usize), (usize, usize))>,
    /// 只读模式标志（为 `true` 时允许移动光标、选区复制与查找，禁止文本写入与撤回/重做）。
    pub read_only: bool,
    /// 当前查找关键词。
    pub search_query: String,
    /// 查找命中列表 `(line, start_col, end_col)`。
    pub search_matches: Vec<(usize, usize, usize)>,
    /// 当前激活的查找命中索引。
    pub active_match: Option<usize>,
    /// 惰性增量语法高亮状态缓存（随每次编辑自动从受影响行失效）。
    pub highlight_cache: SyntaxHighlightCache,
    /// 当前 IME 预编辑组合文本。
    pub ime_preedit: Option<String>,
    /// 当前 IME 预编辑光标字节区间 `(start, end)`。
    pub ime_cursor: Option<(usize, usize)>,
    /// 垂直滚动偏移（逻辑像素）。
    pub scroll_y: f32,
    /// 水平滚动偏移（逻辑像素）。
    pub scroll_x: f32,
    /// 当前是否处于鼠标拖拽选区会话。
    pub drag_selecting: bool,
    /// 行高（逻辑像素）。
    pub line_height: f32,
    /// 字号（逻辑像素）。
    pub font_size: f32,
    /// 局部缩放倍率（默认 `1.0`，钳制在 `0.5..=3.0`）。
    pub zoom: f32,
    /// 拖拽选区起始锚点 `(line, col)`。
    pub drag_anchor: Option<(usize, usize)>,
    /// 单调递增文本变更版本号（每次文本修改、撤销、重做自增，用于宿主零分配脏态检测）。
    pub revision: u64,
    /// 连续纵向视觉行移动期间保留的目标视觉列（横向移动、点击或编辑时清空）。
    pub preferred_visual_col: Option<usize>,
    /// 已同步的文档代际键（`None` 表示尚未绑定外部代际）。
    pub(crate) synced_source_epoch: Option<u64>,
    /// 软换行边界尾亲和标记（`true` 表示光标停留在前一条视觉子行末尾）。
    pub(crate) cursor_wrap_end: bool,
    /// 当前交互与导航方法复用的软换行折行策略（由 `sync_state` 同步，也可通过 [`Self::set_wrap_strategy`] 设置）。
    pub(crate) wrap_strategy: SoftWrapStrategy,
    /// 软换行布局缓存（惰性构建与单行增量更新）。
    pub(crate) wrap_layout: Option<SoftWrapLayout>,
    /// 缓存构建时对应的 `revision` 版本号。
    pub(crate) wrap_layout_revision: u64,
    /// 缓存构建时对应的最大折行列数。
    pub(crate) wrap_layout_max_cols: usize,
    /// 缓存构建时对应的软换行策略。
    pub(crate) wrap_layout_strategy: SoftWrapStrategy,
    /// 全量构建/重建软换行缓存的累计次数（用于验证静帧与局部编辑零全量重建）。
    pub(crate) wrap_layout_build_count: u64,
    /// 布局后渲染期内部可变软换行缓存（当布局实测宽度与描述符宽度不一致时避免每帧重建）。
    pub(crate) emit_wrap_cache: WrapRenderCache,
    /// 当前缓冲区内容对应的唯一状态代际号（初始或文档重置为 `0`）。
    content_generation: u64,
    /// 下一次新编辑分配的内容状态代际号（严格单调递增，确保分叉后永不与旧保存点碰撞）。
    next_content_generation: u64,
    /// 上次保存点对应的内容状态代际号（`None` 表示保存点已因编辑分叉或栈裁剪失效）。
    saved_generation: Option<u64>,
    undo_stack: Vec<EditorSnapshot>,
    redo_stack: Vec<EditorSnapshot>,
}

impl Default for CodeEditorState {
    fn default() -> Self {
        Self {
            source: String::new(),
            cursor_line: 0,
            cursor_col: 0,
            selection: None,
            read_only: false,
            search_query: String::new(),
            search_matches: Vec::new(),
            active_match: None,
            highlight_cache: SyntaxHighlightCache::new(SyntaxLanguage::Rust),
            ime_preedit: None,
            ime_cursor: None,
            scroll_y: 0.0,
            scroll_x: 0.0,
            drag_selecting: false,
            line_height: CODE_LINE_HEIGHT,
            font_size: CODE_EDITOR_DEFAULT_FONT_SIZE,
            zoom: 1.0,
            drag_anchor: None,
            revision: 0,
            preferred_visual_col: None,
            synced_source_epoch: None,
            cursor_wrap_end: false,
            wrap_strategy: SoftWrapStrategy::Grapheme,
            wrap_layout: None,
            wrap_layout_revision: 0,
            wrap_layout_max_cols: 0,
            wrap_layout_strategy: SoftWrapStrategy::Grapheme,
            wrap_layout_build_count: 0,
            emit_wrap_cache: WrapRenderCache::default(),
            content_generation: 0,
            next_content_generation: 1,
            saved_generation: Some(0),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }
}

impl PartialEq for CodeEditorState {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
            && self.cursor_line == other.cursor_line
            && self.cursor_col == other.cursor_col
            && self.selection == other.selection
            && self.read_only == other.read_only
            && self.search_query == other.search_query
            && self.search_matches == other.search_matches
            && self.active_match == other.active_match
            && self.highlight_cache.language() == other.highlight_cache.language()
            && self.ime_preedit == other.ime_preedit
            && self.ime_cursor == other.ime_cursor
            && self.scroll_y == other.scroll_y
            && self.scroll_x == other.scroll_x
            && self.drag_selecting == other.drag_selecting
            && self.line_height == other.line_height
            && self.font_size == other.font_size
            && self.zoom == other.zoom
            && self.drag_anchor == other.drag_anchor
            && self.revision == other.revision
            && self.preferred_visual_col == other.preferred_visual_col
            && self.content_generation == other.content_generation
            && self.next_content_generation == other.next_content_generation
            && self.saved_generation == other.saved_generation
            && self.undo_stack == other.undo_stack
            && self.redo_stack == other.redo_stack
    }
}

impl CodeEditorState {
    /// 使用源码文本创建可编辑状态（默认 Rust 语法高亮）。
    #[must_use]
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            ..Self::default()
        }
    }

    /// 切换语法高亮语言（语言变更时自动失效增量缓存）。
    pub fn set_language(&mut self, language: SyntaxLanguage) {
        self.highlight_cache.set_language(language);
    }

    /// 替换全部源码文本并重置光标、选区与语法高亮缓存（只读模式下不执行）。
    pub fn set_text(&mut self, text: impl Into<String>) -> bool {
        if self.read_only {
            return false;
        }
        self.push_undo_snapshot();
        self.source = text.into();
        self.cursor_line = 0;
        self.cursor_col = 0;
        self.selection = None;
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.revision = self.revision.saturating_add(1);
        self.highlight_cache.invalidate_from_line(0);
        self.invalidate_wrap_layout();
        true
    }

    /// 失效软换行布局缓存（在整文档替换、撤销/重做或切换文档代际时调用）。
    pub(crate) fn invalidate_wrap_layout(&mut self) {
        self.wrap_layout = None;
        self.wrap_layout_max_cols = 0;
        self.wrap_layout_revision = 0;
        self.emit_wrap_cache.invalidate();
    }

    /// 返回当前交互态使用的软换行折行策略。
    #[must_use]
    pub const fn wrap_strategy(&self) -> SoftWrapStrategy {
        self.wrap_strategy
    }

    /// 更新当前交互态使用的软换行折行策略（供 9 个 `*_wrapped` 方法复用）。
    pub fn set_wrap_strategy(&mut self, strategy: SoftWrapStrategy) {
        self.wrap_strategy = strategy;
    }

    /// 获取或按需构建/重建软换行布局缓存（缓存键 `(revision, max_cols, strategy)` 任一变化时更新，无 `.expect`）。
    pub fn ensure_wrap_layout(
        &mut self,
        max_cols: usize,
        strategy: SoftWrapStrategy,
    ) -> &SoftWrapLayout {
        let limit = max_cols.max(1);
        let source = &self.source;
        let revision = self.revision;
        let mut just_created = false;
        let layout = self.wrap_layout.get_or_insert_with(|| {
            just_created = true;
            SoftWrapLayout::new(source, limit, strategy)
        });
        if just_created {
            self.wrap_layout_max_cols = limit;
            self.wrap_layout_revision = revision;
            self.wrap_layout_strategy = strategy;
            self.wrap_layout_build_count = self.wrap_layout_build_count.saturating_add(1);
        } else if self.wrap_layout_max_cols != limit
            || self.wrap_layout_revision != revision
            || self.wrap_layout_strategy != strategy
        {
            layout.rebuild(source, limit, strategy);
            self.wrap_layout_max_cols = limit;
            self.wrap_layout_revision = revision;
            self.wrap_layout_strategy = strategy;
            self.wrap_layout_build_count = self.wrap_layout_build_count.saturating_add(1);
        }
        layout
    }

    /// 在不可变渲染路径（`emit_laid_out`）中按需复用或刷新内部可变软换行缓存（缓存键 `(revision, max_cols, strategy)`）。
    pub(crate) fn ensure_emit_wrap_cache(
        &self,
        max_cols: usize,
        strategy: SoftWrapStrategy,
    ) -> std::sync::MutexGuard<'_, WrapRenderCacheInner> {
        let limit = max_cols.max(1);
        let mut guard = self.emit_wrap_cache.lock_inner();
        if !guard.initialized
            || guard.revision != self.revision
            || guard.max_cols != limit
            || guard.strategy != strategy
        {
            guard.layout.rebuild(&self.source, limit, strategy);
            guard.revision = self.revision;
            guard.max_cols = limit;
            guard.strategy = strategy;
            guard.initialized = true;
            guard.build_count = guard.build_count.saturating_add(1);
        }
        guard
    }

    /// 返回当前已缓存的软换行布局（不触发重建）。
    #[must_use]
    pub fn cached_wrap_layout(&self) -> Option<&SoftWrapLayout> {
        if self.wrap_layout_revision == self.revision {
            self.wrap_layout.as_ref()
        } else {
            None
        }
    }

    /// 返回累计全量构建/重建软换行缓存的次数（含主缓存与渲染期内部缓存，用于静帧零重建校验）。
    #[must_use]
    pub fn wrap_layout_build_count(&self) -> u64 {
        self.wrap_layout_build_count
            .saturating_add(self.emit_wrap_cache.lock_inner().build_count)
    }

    /// 单行编辑后若已有同步的软换行缓存，直接原地局部重折行并推进缓存版本号。
    pub(crate) fn incremental_update_wrap_line(&mut self, logical_line: usize) {
        let line_count = self.line_count();
        let line_owned = self.line_str(logical_line).unwrap_or("").to_owned();
        if let Some(layout) = &mut self.wrap_layout
            && layout.logical_line_count() == line_count
            && self.wrap_layout_revision.saturating_add(1) == self.revision
        {
            layout.update_line(logical_line, &line_owned);
            self.wrap_layout_revision = self.revision;
        }
        let mut guard = self.emit_wrap_cache.lock_inner();
        if guard.initialized
            && guard.layout.logical_line_count() == line_count
            && guard.revision.saturating_add(1) == self.revision
        {
            guard.layout.update_line(logical_line, &line_owned);
            guard.revision = self.revision;
        }
    }

    /// 跨行插入、删除或选区替换后若已有同步的软换行缓存，通过 `replace_lines` 局部重算并推进缓存版本号。
    pub(crate) fn incremental_replace_wrap_lines(
        &mut self,
        start_line: usize,
        old_count: usize,
        new_count: usize,
    ) {
        let new_lines_owned: Vec<String> = if self.source.is_empty() {
            vec![String::new()]
        } else {
            self.source
                .split('\n')
                .skip(start_line)
                .take(new_count)
                .map(ToOwned::to_owned)
                .collect()
        };
        let new_refs: Vec<&str> = new_lines_owned.iter().map(String::as_str).collect();
        if let Some(layout) = &mut self.wrap_layout
            && self.wrap_layout_revision.saturating_add(1) == self.revision
        {
            layout.replace_lines(start_line, old_count, &new_refs);
            self.wrap_layout_revision = self.revision;
        }
        let mut guard = self.emit_wrap_cache.lock_inner();
        if guard.initialized && guard.revision.saturating_add(1) == self.revision {
            guard.layout.replace_lines(start_line, old_count, &new_refs);
            guard.revision = self.revision;
        }
    }

    /// 文档代际键（`source_epoch`）变更时原子重置文本缓冲、版本号、撤销/重做栈、选区与 IME 状态。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn reset_for_source_epoch(
        &mut self,
        epoch: u64,
        new_source: String,
        cursor_line: usize,
        cursor_col: usize,
        selection: Option<((usize, usize), (usize, usize))>,
        search_matches: Vec<(usize, usize, usize)>,
        active_match: Option<usize>,
        scroll: Vec2,
    ) {
        self.source = new_source;
        self.revision = 0;
        self.content_generation = 0;
        self.next_content_generation = 1;
        self.saved_generation = Some(0);
        self.undo_stack.clear();
        self.redo_stack.clear();
        let max_line = self.line_count().saturating_sub(1);
        self.cursor_line = cursor_line.min(max_line);
        let max_col = self
            .line_str(self.cursor_line)
            .map_or(0, Self::line_char_len);
        self.cursor_col = cursor_col.min(max_col);
        self.selection = selection;
        self.drag_selecting = false;
        self.drag_anchor = None;
        self.ime_preedit = None;
        self.ime_cursor = None;
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.search_matches = search_matches;
        self.active_match = active_match;
        self.scroll_x = if scroll.x.is_finite() {
            scroll.x.max(0.0)
        } else {
            0.0
        };
        self.scroll_y = if scroll.y.is_finite() {
            scroll.y.max(0.0)
        } else {
            0.0
        };
        self.highlight_cache.invalidate_from_line(0);
        self.invalidate_wrap_layout();
        self.synced_source_epoch = Some(epoch);
    }

    /// 切换只读/可编辑模式（保持滚动偏移、光标位置、选区、撤销栈与保存点状态完全连续）。
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// 将当前缓冲区内容代际标记为已保存（`save_point`）。
    ///
    /// 后续通过 `undo()` / `redo()` 回到该保存点时 [`Self::is_dirty`] 自动归零；
    /// 若在撤销后产生新编辑分叉覆盖该保存点，则保存点失效并持续保持 `is_dirty() == true`。
    pub fn mark_saved(&mut self) {
        self.saved_generation = Some(self.content_generation);
    }

    /// 返回当前缓冲区是否存在相对上次保存点未保存的变更。
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        match self.saved_generation {
            Some(saved) => self.content_generation != saved,
            None => true,
        }
    }

    /// 返回当前缓冲区内容对应的状态代际号。
    #[must_use]
    pub const fn content_generation(&self) -> u64 {
        self.content_generation
    }

    /// 返回当前仍可达的保存点代际号（若已因编辑分叉或撤销栈容量裁剪而不可达则返回 `None`）。
    #[must_use]
    pub const fn save_point_generation(&self) -> Option<u64> {
        self.saved_generation
    }

    /// 在外部只读数据源整体替换后重置保存点为洁净态。
    pub(crate) fn reset_save_point_clean(&mut self) {
        self.content_generation = 0;
        self.next_content_generation = 1;
        self.saved_generation = Some(0);
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// 返回源码总行数（空源码计为 1 行，零堆分配）。
    #[must_use]
    pub fn line_count(&self) -> usize {
        if self.source.is_empty() {
            1
        } else {
            self.source
                .as_bytes()
                .iter()
                .filter(|&&b| b == b'\n')
                .count()
                + 1
        }
    }

    /// 按 0-based 行号获取单行切片（越界返回 `None`，零堆分配）。
    #[must_use]
    pub fn line_str(&self, line: usize) -> Option<&str> {
        if self.source.is_empty() {
            (line == 0).then_some("")
        } else {
            self.source.split('\n').nth(line)
        }
    }

    /// 按行切分源码（空源码返回单空行）。
    fn split_lines(&self) -> Vec<&str> {
        if self.source.is_empty() {
            vec![""]
        } else {
            self.source.split('\n').collect()
        }
    }

    fn line_char_len(line: &str) -> usize {
        line.chars().count()
    }

    fn line_col_to_byte(&self, target_line: usize, target_col: usize) -> usize {
        let mut offset = 0usize;
        for (idx, line) in self.source.split('\n').enumerate() {
            if idx == target_line {
                let col_byte = line
                    .char_indices()
                    .nth(target_col)
                    .map_or(line.len(), |(b, _)| b);
                return offset + col_byte;
            }
            offset += line.len() + 1;
        }
        self.source.len()
    }

    #[must_use]
    fn effective_zoom(&self) -> f32 {
        sanitize_widget_zoom(self.zoom)
    }

    #[must_use]
    fn effective_font_size(&self) -> f32 {
        let base = if self.font_size.is_finite() && self.font_size > 0.0 {
            self.font_size
        } else {
            CODE_EDITOR_DEFAULT_FONT_SIZE
        };
        base * self.effective_zoom()
    }

    #[must_use]
    fn effective_line_height_for_rect(&self, rect_height: f32) -> f32 {
        let base = if self.line_height.is_finite() && self.line_height > 0.0 {
            self.line_height
        } else {
            CODE_LINE_HEIGHT
        };
        effective_line_height(base * self.effective_zoom(), rect_height)
    }

    #[must_use]
    fn effective_padding_y(&self) -> f32 {
        CODE_EDITOR_PADDING_Y * self.effective_zoom()
    }

    #[must_use]
    fn effective_text_gap_x(&self) -> f32 {
        CODE_EDITOR_TEXT_GAP_X * self.effective_zoom()
    }

    /// 将屏幕指针坐标命中测试为 `(line, char_col)`（正确处理滚动偏移、制表符与 CJK 宽字符）。
    #[must_use]
    pub fn hit_test_line_col(&self, rect: Rect, pos: Vec2) -> (usize, usize) {
        let digits = (self.line_count().max(1).ilog10() as usize + 1).max(3);
        let natural = gutter_width_for_digits_zoomed(
            digits,
            self.effective_font_size(),
            self.effective_zoom(),
        );
        let gutter_w = if rect.width().is_finite() && rect.width() > 0.0 {
            natural.min((rect.width() * 0.35).max(0.0))
        } else {
            0.0
        };
        self.hit_test_line_col_with_gutter(rect, pos, gutter_w)
    }

    /// 按显式行号槽宽度将屏幕指针坐标命中测试为 `(line, char_col)`（供 `start_line`/`min_gutter_digits` 等扩展槽宽复用）。
    #[must_use]
    pub(crate) fn hit_test_line_col_with_gutter(
        &self,
        rect: Rect,
        pos: Vec2,
        gutter_w: f32,
    ) -> (usize, usize) {
        let count = self.line_count();
        let line_h = self.effective_line_height_for_rect(rect.height());
        let pad_y = self.effective_padding_y();
        let text_gap_x = self.effective_text_gap_x();
        let sy = if self.scroll_y.is_finite() {
            self.scroll_y.max(0.0)
        } else {
            0.0
        };
        let sx = if self.scroll_x.is_finite() {
            self.scroll_x.max(0.0)
        } else {
            0.0
        };
        let rel_y = (pos.y - (rect.origin.y + pad_y) + sy).max(0.0);
        let raw_line = if rel_y.is_finite() {
            (rel_y / line_h).floor() as usize
        } else {
            0
        };
        let line_idx = raw_line.min(count.saturating_sub(1));

        let text_origin_x = rect.origin.x + gutter_w + text_gap_x;
        let rel_x = (pos.x - text_origin_x + sx).max(0.0);
        let col_w = monospace_col_advance(self.effective_font_size());
        let line = self.line_str(line_idx).unwrap_or("");
        let mut visual_col = 0usize;
        let mut char_idx = 0usize;
        for ch in line.chars() {
            let w_cols = if ch == '\t' {
                CODE_EDITOR_TAB_WIDTH - (visual_col % CODE_EDITOR_TAB_WIDTH)
            } else {
                char_display_cols(ch)
            };
            let char_start_x = visual_col as f32 * col_w;
            let char_mid_x = char_start_x + (w_cols as f32 * col_w) * 0.5;
            if rel_x < char_mid_x {
                return (line_idx, char_idx);
            }
            visual_col += w_cols;
            char_idx += 1;
        }
        (line_idx, char_idx)
    }

    fn push_bounded_snapshot(
        stack: &mut Vec<EditorSnapshot>,
        snapshot: EditorSnapshot,
        saved_generation: Option<u64>,
    ) -> bool {
        let mut evicted_saved = false;
        stack.push(snapshot);
        // 双重上限裁剪：同时约束快照条数与累计源码字节数（始终至少保留最新 1 条）。
        while stack.len() > CODE_EDITOR_MAX_UNDO_SNAPSHOTS {
            let removed = stack.remove(0);
            if saved_generation == Some(removed.content_generation) {
                evicted_saved = true;
            }
        }
        let mut total_bytes: usize = stack.iter().map(|s| s.source.len()).sum();
        while stack.len() > 1 && total_bytes > CODE_EDITOR_MAX_UNDO_TOTAL_BYTES {
            let removed = stack.remove(0);
            total_bytes = total_bytes.saturating_sub(removed.source.len());
            if saved_generation == Some(removed.content_generation) {
                evicted_saved = true;
            }
        }
        evicted_saved
    }

    fn push_undo_snapshot(&mut self) {
        let evicted_saved = Self::push_bounded_snapshot(
            &mut self.undo_stack,
            EditorSnapshot {
                source: self.source.clone(),
                cursor_line: self.cursor_line,
                cursor_col: self.cursor_col,
                content_generation: self.content_generation,
            },
            self.saved_generation,
        );
        let redo_had_saved = self.saved_generation.is_some_and(|saved| {
            self.redo_stack
                .iter()
                .any(|s| s.content_generation == saved)
        });
        self.redo_stack.clear();
        if evicted_saved || redo_had_saved {
            self.saved_generation = None;
        }
        self.content_generation = self.next_content_generation;
        self.next_content_generation = self.next_content_generation.saturating_add(1);
    }

    fn update_selection(&mut self, prev: (usize, usize), extend: bool) {
        if extend {
            let anchor = self.selection.map_or(prev, |(start, _)| start);
            let head = (self.cursor_line, self.cursor_col);
            self.selection = if anchor == head {
                None
            } else {
                Some((anchor, head))
            };
        } else {
            self.selection = None;
        }
    }

    /// 将光标移动至指定 `(line, col)`（自动钳制至合法范围），可选扩展选区。
    pub fn move_cursor_to(&mut self, line: usize, col: usize, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        let clamped_line = line.min(self.line_count().saturating_sub(1));
        let max_col = self.line_str(clamped_line).map_or(0, Self::line_char_len);
        self.cursor_line = clamped_line;
        self.cursor_col = col.min(max_col);
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.update_selection(prev, extend_selection);
    }

    /// 选中 `(line, col)` 所在的词元（标识符/空白/标点分段，供双击选词使用）。
    pub fn select_word_at(&mut self, line: usize, col: usize) {
        let clamped_line = line.min(self.line_count().saturating_sub(1));
        let chars: Vec<char> = self
            .line_str(clamped_line)
            .map_or_else(Vec::new, |s| s.chars().collect());
        if chars.is_empty() {
            self.cursor_line = clamped_line;
            self.cursor_col = 0;
            self.selection = None;
            return;
        }
        let classify = |c: char| -> u8 {
            if c.is_alphanumeric() || c == '_' {
                0
            } else if c.is_whitespace() {
                1
            } else {
                2
            }
        };
        let idx = col.min(chars.len().saturating_sub(1));
        let kind = classify(chars[idx]);
        let mut start = idx;
        while start > 0 && classify(chars[start - 1]) == kind {
            start -= 1;
        }
        let mut end = idx + 1;
        while end < chars.len() && classify(chars[end]) == kind {
            end += 1;
        }
        self.cursor_line = clamped_line;
        self.cursor_col = end;
        self.selection = if start < end {
            Some(((clamped_line, start), (clamped_line, end)))
        } else {
            None
        };
    }

    /// 选中整行文本（供三击选行使用）。
    pub fn select_line(&mut self, line: usize) {
        let count = self.line_count();
        let clamped_line = line.min(count.saturating_sub(1));
        let len = self.line_str(clamped_line).map_or(0, Self::line_char_len);
        if len > 0 {
            self.cursor_line = clamped_line;
            self.cursor_col = len;
            self.selection = Some(((clamped_line, 0), (clamped_line, len)));
        } else if clamped_line + 1 < count {
            self.cursor_line = clamped_line + 1;
            self.cursor_col = 0;
            self.selection = Some(((clamped_line, 0), (clamped_line + 1, 0)));
        } else {
            self.cursor_line = clamped_line;
            self.cursor_col = 0;
            self.selection = None;
        }
    }

    /// 全选整个源码缓冲区。
    pub fn select_all(&mut self) {
        let last_line = self.line_count().saturating_sub(1);
        let last_col = self.line_str(last_line).map_or(0, Self::line_char_len);
        self.cursor_line = last_line;
        self.cursor_col = last_col;
        self.selection = if last_line == 0 && last_col == 0 {
            None
        } else {
            Some(((0, 0), (last_line, last_col)))
        };
    }

    /// 光标向左移动一列（行首自动回退至上一行末尾）。
    pub fn move_left(&mut self, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        // 先取出回绕目标行的长度，结束对 `self.source` 的不可变借用，再修改光标。
        let wrap_target = if self.cursor_col == 0 && self.cursor_line > 0 {
            let target = (self.cursor_line - 1).min(self.line_count().saturating_sub(1));
            self.line_str(target)
                .map(|line| (target, Self::line_char_len(line)))
        } else {
            None
        };
        if let Some((target, len)) = wrap_target {
            self.cursor_line = target;
            self.cursor_col = len;
        } else if self.cursor_col > 0 {
            self.cursor_col -= 1;
        }
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.update_selection(prev, extend_selection);
    }

    /// 光标向右移动一列（行尾自动步入下一行行首）。
    pub fn move_right(&mut self, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        let line_count = self.line_count();
        let line_len = self
            .line_str(self.cursor_line)
            .map_or(0, Self::line_char_len);
        if self.cursor_col < line_len {
            self.cursor_col += 1;
        } else if self.cursor_line + 1 < line_count {
            self.cursor_line += 1;
            self.cursor_col = 0;
        }
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.update_selection(prev, extend_selection);
    }

    /// 光标向上移动一行（列号自动钳制至目标行长度）。
    pub fn move_up(&mut self, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        if self.cursor_line > 0 {
            let target = (self.cursor_line - 1).min(self.line_count().saturating_sub(1));
            let len = self.line_str(target).map_or(0, Self::line_char_len);
            self.cursor_line = target;
            self.cursor_col = self.cursor_col.min(len);
        }
        self.update_selection(prev, extend_selection);
    }

    /// 光标向下移动一行（列号自动钳制至目标行长度）。
    pub fn move_down(&mut self, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        let next_line = self.cursor_line.saturating_add(1);
        if let Some(len) = self.line_str(next_line).map(Self::line_char_len) {
            self.cursor_line = next_line;
            self.cursor_col = self.cursor_col.min(len);
        }
        self.update_selection(prev, extend_selection);
    }

    /// 移动至当前行首。
    pub fn move_line_start(&mut self, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        self.cursor_col = 0;
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.update_selection(prev, extend_selection);
    }

    /// 移动至当前行尾。
    pub fn move_line_end(&mut self, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        self.cursor_col = self
            .line_str(self.cursor_line)
            .map_or(0, Self::line_char_len);
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.update_selection(prev, extend_selection);
    }

    /// 向上翻页并同步滚动视口。
    pub fn page_up(&mut self, viewport_height: f32, extend_selection: bool) {
        let line_h = self.effective_line_height_for_rect(viewport_height);
        let pad_y = self.effective_padding_y();
        let view_h = (viewport_height - pad_y * 2.0).max(line_h);
        let page_lines = (view_h / line_h).floor().max(1.0) as usize;
        let target_line = self.cursor_line.saturating_sub(page_lines);
        self.move_cursor_to(target_line, self.cursor_col, extend_selection);
        let base_sy = if self.scroll_y.is_finite() {
            self.scroll_y
        } else {
            0.0
        };
        self.scroll_y = (base_sy - page_lines as f32 * line_h).max(0.0);
    }

    /// 向下翻页并同步滚动视口。
    pub fn page_down(&mut self, viewport_height: f32, extend_selection: bool) {
        let line_h = self.effective_line_height_for_rect(viewport_height);
        let pad_y = self.effective_padding_y();
        let view_h = (viewport_height - pad_y * 2.0).max(line_h);
        let page_lines = (view_h / line_h).floor().max(1.0) as usize;
        let max_line = self.line_count().saturating_sub(1);
        let target_line = self.cursor_line.saturating_add(page_lines).min(max_line);
        self.move_cursor_to(target_line, self.cursor_col, extend_selection);
        let max_scroll = (self.line_count() as f32 * line_h - view_h).max(0.0);
        let base_sy = if self.scroll_y.is_finite() {
            self.scroll_y
        } else {
            0.0
        };
        self.scroll_y = (base_sy + page_lines as f32 * line_h).clamp(0.0, max_scroll);
    }

    /// 按行数增量垂直滚动视口（正数向下滚，负数向上滚）。
    pub fn scroll_by_lines(&mut self, delta_lines: f32, viewport_height: f32) {
        if !delta_lines.is_finite() {
            return;
        }
        let line_h = self.effective_line_height_for_rect(viewport_height);
        let pad_y = self.effective_padding_y();
        let view_h = (viewport_height - pad_y * 2.0).max(line_h);
        let max_scroll = (self.line_count() as f32 * line_h - view_h).max(0.0);
        let base = if self.scroll_y.is_finite() {
            self.scroll_y
        } else {
            0.0
        };
        self.scroll_y = (base + delta_lines * line_h).clamp(0.0, max_scroll);
    }

    /// 按逻辑像素增量水平滚动视口。
    pub fn scroll_by_x(&mut self, delta_x: f32) {
        if !delta_x.is_finite() {
            return;
        }
        let base = if self.scroll_x.is_finite() {
            self.scroll_x
        } else {
            0.0
        };
        self.scroll_x = (base + delta_x).max(0.0);
    }

    /// 调整垂直与水平滚动偏移以确保当前光标处于视口可见范围内。
    pub fn ensure_cursor_visible(&mut self, viewport: Rect) {
        let digits = (self.line_count().max(1).ilog10() as usize + 1).max(3);
        let natural = gutter_width_for_digits_zoomed(
            digits,
            self.effective_font_size(),
            self.effective_zoom(),
        );
        let gutter_w = if viewport.width().is_finite() && viewport.width() > 0.0 {
            natural.min((viewport.width() * 0.35).max(0.0))
        } else {
            0.0
        };
        self.ensure_cursor_visible_with_gutter(viewport, gutter_w);
    }

    /// 按显式行号槽宽度调整垂直与水平滚动偏移，确保光标处于可见文本区内。
    pub(crate) fn ensure_cursor_visible_with_gutter(&mut self, viewport: Rect, gutter_w: f32) {
        let zoom = self.effective_zoom();
        let line_h = self.effective_line_height_for_rect(viewport.height());
        let pad_y = self.effective_padding_y();
        let text_gap_x = self.effective_text_gap_x();
        let view_h = (viewport.height() - pad_y * 2.0).max(line_h);
        let cursor_top = self.cursor_line as f32 * line_h;
        let cursor_bottom = cursor_top + line_h;
        if !self.scroll_y.is_finite() {
            self.scroll_y = 0.0;
        }
        if cursor_top < self.scroll_y {
            self.scroll_y = cursor_top;
        } else if cursor_bottom > self.scroll_y + view_h {
            self.scroll_y = (cursor_bottom - view_h).max(0.0);
        }
        let view_w = (viewport.width() - gutter_w - text_gap_x - 8.0 * zoom).max(16.0 * zoom);
        let col_w = monospace_col_advance(self.effective_font_size());
        let line = self.line_str(self.cursor_line).unwrap_or("");
        let visual_col = line_visual_cols_up_to(line, self.cursor_col);
        let cursor_x = visual_col as f32 * col_w;
        if !self.scroll_x.is_finite() {
            self.scroll_x = 0.0;
        }
        if cursor_x < self.scroll_x {
            self.scroll_x = cursor_x;
        } else if cursor_x + col_w > self.scroll_x + view_w {
            self.scroll_x = (cursor_x + col_w - view_w).max(0.0);
        }
    }

    /// 软换行模式下按视觉行命中测试屏幕坐标，返回 `(logical_line, char_col, trailing_affinity)`。
    #[must_use]
    pub fn hit_test_wrapped_with_gutter(
        &mut self,
        rect: Rect,
        pos: Vec2,
        gutter_w: f32,
        max_cols: usize,
    ) -> (usize, usize, bool) {
        self.ensure_wrap_layout(max_cols, self.wrap_strategy);
        let Some(layout) = self.wrap_layout.as_ref() else {
            let (l, c) = self.hit_test_line_col_with_gutter(rect, pos, gutter_w);
            return (l, c, false);
        };
        let total_v = layout.total_visual_lines().max(1);
        let line_h = self.effective_line_height_for_rect(rect.height());
        let pad_y = self.effective_padding_y();
        let text_gap_x = self.effective_text_gap_x();
        let sy = if self.scroll_y.is_finite() {
            self.scroll_y.max(0.0)
        } else {
            0.0
        };
        let rel_y = (pos.y - (rect.origin.y + pad_y) + sy).max(0.0);
        let raw_vrow = if rel_y.is_finite() {
            (rel_y / line_h).floor() as usize
        } else {
            0
        };
        let vrow = raw_vrow.min(total_v.saturating_sub(1));
        let Some((logical_line, sub_idx)) = layout.visual_to_logical(vrow) else {
            return (0, 0, false);
        };
        let subs = layout.sub_lines(logical_line);
        let Some(sub) = subs.get(sub_idx) else {
            return (logical_line, 0, false);
        };
        let is_last_sub = sub_idx + 1 >= subs.len();
        let line_text = self.line_str(logical_line).unwrap_or("");
        let sub_slice = line_text.get(sub.byte_start..sub.byte_end).unwrap_or("");
        let text_origin_x = rect.origin.x + gutter_w + text_gap_x;
        let rel_x = (pos.x - text_origin_x).max(0.0);
        let col_w = monospace_col_advance(self.effective_font_size());
        let tab_width = layout.tab_width();

        let mut visual_col = 0usize;
        let mut local_chars = 0usize;
        for grapheme in unicode_segmentation::UnicodeSegmentation::graphemes(sub_slice, true) {
            let g_cols = grapheme_display_cols(grapheme, visual_col, tab_width);
            let char_start_x = visual_col as f32 * col_w;
            let char_mid_x = char_start_x + (g_cols as f32 * col_w) * 0.5;
            if rel_x < char_mid_x {
                return (logical_line, sub.char_start + local_chars, false);
            }
            visual_col += g_cols;
            local_chars += grapheme.chars().count();
        }
        (logical_line, sub.char_end, !is_last_sub)
    }

    /// 软换行模式下按视觉行向上移动一行，并保持 `preferred_visual_col`。
    pub fn move_up_wrapped(&mut self, max_cols: usize, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        self.ensure_wrap_layout(max_cols, self.wrap_strategy);
        let cur_line_owned = self.line_str(self.cursor_line).unwrap_or("").to_owned();
        let Some(pos) = self.wrap_layout.as_ref().and_then(|layout| {
            layout.logical_col_to_visual_pos(
                self.cursor_line,
                &cur_line_owned,
                self.cursor_col,
                self.cursor_wrap_end,
            )
        }) else {
            self.move_up(extend_selection);
            return;
        };
        let target_vis_col = self.preferred_visual_col.unwrap_or(pos.visual_col);
        self.preferred_visual_col = Some(target_vis_col);
        if pos.visual_row > 0 {
            let target_vrow = pos.visual_row - 1;
            if let Some((target_line, target_sub)) = self
                .wrap_layout
                .as_ref()
                .and_then(|l| l.visual_to_logical(target_vrow))
            {
                let target_line_owned = self.line_str(target_line).unwrap_or("").to_owned();
                if let Some((new_col, trailing)) = self.wrap_layout.as_ref().and_then(|l| {
                    l.visual_col_to_logical_col(
                        target_line,
                        target_sub,
                        &target_line_owned,
                        target_vis_col,
                    )
                }) {
                    self.cursor_line = target_line;
                    self.cursor_col = new_col;
                    self.cursor_wrap_end = trailing;
                }
            }
        }
        self.update_selection(prev, extend_selection);
    }

    /// 软换行模式下按视觉行向下移动一行，并保持 `preferred_visual_col`。
    pub fn move_down_wrapped(&mut self, max_cols: usize, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        self.ensure_wrap_layout(max_cols, self.wrap_strategy);
        let cur_line_owned = self.line_str(self.cursor_line).unwrap_or("").to_owned();
        let Some((pos, total_v)) = self.wrap_layout.as_ref().and_then(|layout| {
            let p = layout.logical_col_to_visual_pos(
                self.cursor_line,
                &cur_line_owned,
                self.cursor_col,
                self.cursor_wrap_end,
            )?;
            Some((p, layout.total_visual_lines()))
        }) else {
            self.move_down(extend_selection);
            return;
        };
        let target_vis_col = self.preferred_visual_col.unwrap_or(pos.visual_col);
        self.preferred_visual_col = Some(target_vis_col);
        if pos.visual_row + 1 < total_v {
            let target_vrow = pos.visual_row + 1;
            if let Some((target_line, target_sub)) = self
                .wrap_layout
                .as_ref()
                .and_then(|l| l.visual_to_logical(target_vrow))
            {
                let target_line_owned = self.line_str(target_line).unwrap_or("").to_owned();
                if let Some((new_col, trailing)) = self.wrap_layout.as_ref().and_then(|l| {
                    l.visual_col_to_logical_col(
                        target_line,
                        target_sub,
                        &target_line_owned,
                        target_vis_col,
                    )
                }) {
                    self.cursor_line = target_line;
                    self.cursor_col = new_col;
                    self.cursor_wrap_end = trailing;
                }
            }
        }
        self.update_selection(prev, extend_selection);
    }

    /// 软换行模式两段式 `Home`：首次跳当前视觉子行首，已在子行首时跳逻辑行首。
    pub fn move_line_start_wrapped(&mut self, max_cols: usize, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        self.ensure_wrap_layout(max_cols, self.wrap_strategy);
        if let Some(sub) = self.wrap_layout.as_ref().and_then(|layout| {
            let (_, sub_idx) = layout.logical_col_to_sub_line(
                self.cursor_line,
                self.cursor_col,
                self.cursor_wrap_end,
            )?;
            layout.sub_lines(self.cursor_line).get(sub_idx).copied()
        }) {
            if self.cursor_col != sub.char_start || self.cursor_wrap_end {
                self.cursor_col = sub.char_start;
            } else {
                self.cursor_col = 0;
            }
        } else {
            self.cursor_col = 0;
        }
        self.cursor_wrap_end = false;
        self.preferred_visual_col = None;
        self.update_selection(prev, extend_selection);
    }

    /// 软换行模式两段式 `End`：首次跳当前视觉子行尾，已在子行尾时跳逻辑行尾。
    pub fn move_line_end_wrapped(&mut self, max_cols: usize, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        self.ensure_wrap_layout(max_cols, self.wrap_strategy);
        if let Some((sub, is_last_sub, logical_end)) =
            self.wrap_layout.as_ref().and_then(|layout| {
                let (_, sub_idx) = layout.logical_col_to_sub_line(
                    self.cursor_line,
                    self.cursor_col,
                    self.cursor_wrap_end,
                )?;
                let subs = layout.sub_lines(self.cursor_line);
                let sub = *subs.get(sub_idx)?;
                let is_last_sub = sub_idx + 1 >= subs.len();
                let logical_end = subs.last().map_or(0, |s| s.char_end);
                Some((sub, is_last_sub, logical_end))
            })
        {
            let already_at_sub_end =
                self.cursor_col == sub.char_end && (is_last_sub || self.cursor_wrap_end);
            if !already_at_sub_end {
                self.cursor_col = sub.char_end;
                self.cursor_wrap_end = !is_last_sub;
            } else {
                self.cursor_col = logical_end;
                self.cursor_wrap_end = false;
            }
        } else {
            self.cursor_col = self
                .line_str(self.cursor_line)
                .map_or(0, Self::line_char_len);
            self.cursor_wrap_end = false;
        }
        self.preferred_visual_col = None;
        self.update_selection(prev, extend_selection);
    }

    /// 软换行模式下按视觉行向上翻页并同步滚动视口（保持 `preferred_visual_col`）。
    pub fn page_up_wrapped(
        &mut self,
        viewport_height: f32,
        max_cols: usize,
        extend_selection: bool,
    ) {
        let prev = (self.cursor_line, self.cursor_col);
        self.ensure_wrap_layout(max_cols, self.wrap_strategy);
        let line_h = self.effective_line_height_for_rect(viewport_height);
        let pad_y = self.effective_padding_y();
        let view_h = (viewport_height - pad_y * 2.0).max(line_h);
        let page_lines = (view_h / line_h).floor().max(1.0) as usize;
        let cur_line_owned = self.line_str(self.cursor_line).unwrap_or("").to_owned();
        if let Some(pos) = self.wrap_layout.as_ref().and_then(|layout| {
            layout.logical_col_to_visual_pos(
                self.cursor_line,
                &cur_line_owned,
                self.cursor_col,
                self.cursor_wrap_end,
            )
        }) {
            let target_vis_col = self.preferred_visual_col.unwrap_or(pos.visual_col);
            self.preferred_visual_col = Some(target_vis_col);
            let target_vrow = pos.visual_row.saturating_sub(page_lines);
            if let Some((target_line, target_sub)) = self
                .wrap_layout
                .as_ref()
                .and_then(|l| l.visual_to_logical(target_vrow))
            {
                let target_line_owned = self.line_str(target_line).unwrap_or("").to_owned();
                if let Some((new_col, trailing)) = self.wrap_layout.as_ref().and_then(|l| {
                    l.visual_col_to_logical_col(
                        target_line,
                        target_sub,
                        &target_line_owned,
                        target_vis_col,
                    )
                }) {
                    self.cursor_line = target_line;
                    self.cursor_col = new_col;
                    self.cursor_wrap_end = trailing;
                }
            }
            self.update_selection(prev, extend_selection);
        }
        let base_sy = if self.scroll_y.is_finite() {
            self.scroll_y
        } else {
            0.0
        };
        self.scroll_y = (base_sy - page_lines as f32 * line_h).max(0.0);
        self.scroll_x = 0.0;
    }

    /// 软换行模式下按视觉行向下翻页并同步滚动视口（保持 `preferred_visual_col`）。
    pub fn page_down_wrapped(
        &mut self,
        viewport_height: f32,
        max_cols: usize,
        extend_selection: bool,
    ) {
        let prev = (self.cursor_line, self.cursor_col);
        self.ensure_wrap_layout(max_cols, self.wrap_strategy);
        let line_h = self.effective_line_height_for_rect(viewport_height);
        let pad_y = self.effective_padding_y();
        let view_h = (viewport_height - pad_y * 2.0).max(line_h);
        let page_lines = (view_h / line_h).floor().max(1.0) as usize;
        let total_v = self
            .wrap_layout
            .as_ref()
            .map_or(self.line_count(), SoftWrapLayout::total_visual_lines)
            .max(1);
        let cur_line_owned = self.line_str(self.cursor_line).unwrap_or("").to_owned();
        if let Some(pos) = self.wrap_layout.as_ref().and_then(|layout| {
            layout.logical_col_to_visual_pos(
                self.cursor_line,
                &cur_line_owned,
                self.cursor_col,
                self.cursor_wrap_end,
            )
        }) {
            let target_vis_col = self.preferred_visual_col.unwrap_or(pos.visual_col);
            self.preferred_visual_col = Some(target_vis_col);
            let target_vrow = pos
                .visual_row
                .saturating_add(page_lines)
                .min(total_v.saturating_sub(1));
            if let Some((target_line, target_sub)) = self
                .wrap_layout
                .as_ref()
                .and_then(|l| l.visual_to_logical(target_vrow))
            {
                let target_line_owned = self.line_str(target_line).unwrap_or("").to_owned();
                if let Some((new_col, trailing)) = self.wrap_layout.as_ref().and_then(|l| {
                    l.visual_col_to_logical_col(
                        target_line,
                        target_sub,
                        &target_line_owned,
                        target_vis_col,
                    )
                }) {
                    self.cursor_line = target_line;
                    self.cursor_col = new_col;
                    self.cursor_wrap_end = trailing;
                }
            }
            self.update_selection(prev, extend_selection);
        }
        let max_scroll = (total_v as f32 * line_h - view_h).max(0.0);
        let base_sy = if self.scroll_y.is_finite() {
            self.scroll_y
        } else {
            0.0
        };
        self.scroll_y = (base_sy + page_lines as f32 * line_h).clamp(0.0, max_scroll);
        self.scroll_x = 0.0;
    }

    /// 软换行模式下按视觉行增量垂直滚动视口并锁定水平滚动为 0。
    pub fn scroll_by_lines_wrapped(
        &mut self,
        delta_lines: f32,
        viewport_height: f32,
        max_cols: usize,
    ) {
        self.scroll_x = 0.0;
        if !delta_lines.is_finite() {
            return;
        }
        self.ensure_wrap_layout(max_cols, self.wrap_strategy);
        let total_v = self
            .wrap_layout
            .as_ref()
            .map_or(self.line_count(), SoftWrapLayout::total_visual_lines)
            .max(1);
        let line_h = self.effective_line_height_for_rect(viewport_height);
        let pad_y = self.effective_padding_y();
        let view_h = (viewport_height - pad_y * 2.0).max(line_h);
        let max_scroll = (total_v as f32 * line_h - view_h).max(0.0);
        let base = if self.scroll_y.is_finite() {
            self.scroll_y
        } else {
            0.0
        };
        self.scroll_y = (base + delta_lines * line_h).clamp(0.0, max_scroll);
    }

    /// 软换行模式下基于光标所在视觉行纵坐标调整垂直滚动偏移，并锁定 `scroll_x = 0.0`。
    pub fn ensure_cursor_visible_wrapped(&mut self, viewport: Rect, max_cols: usize) {
        self.scroll_x = 0.0;
        self.ensure_wrap_layout(max_cols, self.wrap_strategy);
        let line_h = self.effective_line_height_for_rect(viewport.height());
        let pad_y = self.effective_padding_y();
        let view_h = (viewport.height() - pad_y * 2.0).max(line_h);
        let cursor_vrow = self
            .wrap_layout
            .as_ref()
            .and_then(|layout| {
                if let Some(preedit) = self.ime_preedit.as_deref().filter(|p| !p.is_empty()) {
                    let line_text = self.line_str(self.cursor_line).unwrap_or("");
                    let vwrap = layout.wrap_virtual_line(
                        line_text,
                        self.cursor_col,
                        preedit,
                        self.ime_cursor,
                    );
                    Some(layout.visual_row_start(self.cursor_line) + vwrap.caret_sub_line)
                } else {
                    layout
                        .logical_col_to_sub_line(
                            self.cursor_line,
                            self.cursor_col,
                            self.cursor_wrap_end,
                        )
                        .map(|(vrow, _)| vrow)
                }
            })
            .unwrap_or(self.cursor_line);
        let cursor_top = cursor_vrow as f32 * line_h;
        let cursor_bottom = cursor_top + line_h;
        if !self.scroll_y.is_finite() {
            self.scroll_y = 0.0;
        }
        if cursor_top < self.scroll_y {
            self.scroll_y = cursor_top;
        } else if cursor_bottom > self.scroll_y + view_h {
            self.scroll_y = (cursor_bottom - view_h).max(0.0);
        }
    }

    /// 提取当前选区内的文本（支持单行与跨行选区，用于复制到剪贴板）。
    #[must_use]
    #[expect(
        clippy::string_slice,
        reason = "selection byte offsets are resolved from char-boundary cursor coordinates"
    )]
    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection?;
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let start_byte = self.line_col_to_byte(start.0, start.1);
        let end_byte = self.line_col_to_byte(end.0, end.1);
        if start_byte >= end_byte || end_byte > self.source.len() {
            return None;
        }
        Some(self.source[start_byte..end_byte].to_owned())
    }

    /// 剪切当前选区内的文本（只读模式或无选区时返回 `None`）。
    pub fn cut_selected_text(&mut self) -> Option<String> {
        if self.read_only {
            return None;
        }
        let text = self.selected_text()?;
        let _ = self.backspace();
        Some(text)
    }

    /// 在当前光标处插入文本（只读模式下拒绝修改并返回 `false`）。
    pub fn insert_text(&mut self, text: &str) -> bool {
        if self.read_only || text.is_empty() {
            return false;
        }
        self.push_undo_snapshot();
        let (edited_line, old_line_count) = if let Some((a, b)) = self.selection {
            let (start, end) = if a <= b { (a, b) } else { (b, a) };
            (start.0, end.0.saturating_sub(start.0) + 1)
        } else {
            (self.cursor_line, 1)
        };
        let insert_at = if let Some((a, b)) = self.selection.take() {
            let (start, end) = if a <= b { (a, b) } else { (b, a) };
            let sb = self.line_col_to_byte(start.0, start.1);
            let eb = self.line_col_to_byte(end.0, end.1);
            self.source.replace_range(sb..eb, "");
            self.cursor_line = start.0;
            self.cursor_col = start.1;
            sb
        } else {
            self.line_col_to_byte(self.cursor_line, self.cursor_col)
        };

        self.source.insert_str(insert_at, text);
        let added_lines: Vec<&str> = text.split('\n').collect();
        let new_line_count = added_lines.len();
        if new_line_count == 1 {
            self.cursor_col += added_lines[0].chars().count();
        } else {
            self.cursor_line += new_line_count - 1;
            self.cursor_col = added_lines.last().map_or(0, |l| l.chars().count());
        }
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.revision = self.revision.saturating_add(1);
        self.highlight_cache.invalidate_from_line(edited_line);
        if old_line_count == 1 && new_line_count == 1 {
            self.incremental_update_wrap_line(edited_line);
        } else {
            self.incremental_replace_wrap_lines(edited_line, old_line_count, new_line_count);
        }
        true
    }

    /// 删除选区或光标前一个字符（只读模式下拒绝修改并返回 `false`）。
    #[expect(
        clippy::string_slice,
        reason = "end_byte and prev_char_byte are verified UTF-8 char boundaries"
    )]
    pub fn backspace(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        if let Some((a, b)) = self.selection {
            let (start, end) = if a <= b { (a, b) } else { (b, a) };
            let old_count = end.0.saturating_sub(start.0) + 1;
            self.push_undo_snapshot();
            let sb = self.line_col_to_byte(start.0, start.1);
            let eb = self.line_col_to_byte(end.0, end.1);
            self.source.replace_range(sb..eb, "");
            self.cursor_line = start.0;
            self.cursor_col = start.1;
            self.selection = None;
            self.preferred_visual_col = None;
            self.cursor_wrap_end = false;
            self.revision = self.revision.saturating_add(1);
            self.highlight_cache.invalidate_from_line(start.0);
            if old_count == 1 {
                self.incremental_update_wrap_line(start.0);
            } else {
                self.incremental_replace_wrap_lines(start.0, old_count, 1);
            }
            return true;
        }
        let end_byte = self.line_col_to_byte(self.cursor_line, self.cursor_col);
        if end_byte == 0 {
            return false;
        }
        self.push_undo_snapshot();
        let prev_char_byte = self.source[..end_byte]
            .char_indices()
            .next_back()
            .map_or(0, |(b, _)| b);
        let removed_newline = &self.source[prev_char_byte..end_byte] == "\n";
        self.source.replace_range(prev_char_byte..end_byte, "");
        if removed_newline {
            self.cursor_line = self.cursor_line.saturating_sub(1);
            let line_prefix = self.source[..prev_char_byte]
                .rsplit('\n')
                .next()
                .unwrap_or("");
            self.cursor_col = line_prefix.chars().count();
        } else {
            self.cursor_col = self.cursor_col.saturating_sub(1);
        }
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.revision = self.revision.saturating_add(1);
        self.highlight_cache.invalidate_from_line(self.cursor_line);
        if removed_newline {
            self.incremental_replace_wrap_lines(self.cursor_line, 2, 1);
        } else {
            self.incremental_update_wrap_line(self.cursor_line);
        }
        true
    }

    /// 删除选区或光标后一个字符（只读模式下拒绝修改并返回 `false`）。
    #[expect(
        clippy::string_slice,
        reason = "start_byte is a verified UTF-8 char boundary"
    )]
    pub fn delete(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        if let Some((a, b)) = self.selection {
            let (start, end) = if a <= b { (a, b) } else { (b, a) };
            let old_count = end.0.saturating_sub(start.0) + 1;
            self.push_undo_snapshot();
            let sb = self.line_col_to_byte(start.0, start.1);
            let eb = self.line_col_to_byte(end.0, end.1);
            self.source.replace_range(sb..eb, "");
            self.cursor_line = start.0;
            self.cursor_col = start.1;
            self.selection = None;
            self.preferred_visual_col = None;
            self.cursor_wrap_end = false;
            self.revision = self.revision.saturating_add(1);
            self.highlight_cache.invalidate_from_line(start.0);
            if old_count == 1 {
                self.incremental_update_wrap_line(start.0);
            } else {
                self.incremental_replace_wrap_lines(start.0, old_count, 1);
            }
            return true;
        }
        let start_byte = self.line_col_to_byte(self.cursor_line, self.cursor_col);
        if start_byte >= self.source.len() {
            return false;
        }
        let Some(next_char) = self.source[start_byte..].chars().next() else {
            return false;
        };
        let end_byte = start_byte + next_char.len_utf8();
        self.push_undo_snapshot();
        self.source.replace_range(start_byte..end_byte, "");
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.revision = self.revision.saturating_add(1);
        self.highlight_cache.invalidate_from_line(self.cursor_line);
        if next_char == '\n' {
            self.incremental_replace_wrap_lines(self.cursor_line, 2, 1);
        } else {
            self.incremental_update_wrap_line(self.cursor_line);
        }
        true
    }

    /// 删除选区或光标后一个字符（只读模式下拒绝修改并返回 `false`）。
    pub fn delete_forward(&mut self) -> bool {
        self.delete()
    }

    /// 更新 IME 预编辑文本与光标区间（只读模式下拒绝并返回 `false`）。
    pub fn set_ime_preedit(
        &mut self,
        text: impl Into<String>,
        cursor: Option<(usize, usize)>,
    ) -> bool {
        if self.read_only {
            return false;
        }
        let text = text.into();
        if text.is_empty() {
            let changed = self.ime_preedit.is_some() || self.ime_cursor.is_some();
            self.ime_preedit = None;
            self.ime_cursor = None;
            return changed;
        }
        let changed =
            self.ime_preedit.as_deref() != Some(text.as_str()) || self.ime_cursor != cursor;
        self.ime_preedit = Some(text);
        self.ime_cursor = cursor;
        changed
    }

    /// 提交 IME 组合文本并清空预编辑状态（只读模式下拒绝并返回 `false`）。
    pub fn commit_ime(&mut self, text: &str) -> bool {
        if self.read_only {
            return false;
        }
        let had_preedit = self.ime_preedit.take().is_some() | self.ime_cursor.take().is_some();
        let inserted = if text.is_empty() {
            false
        } else {
            self.insert_text(text)
        };
        had_preedit || inserted
    }

    /// 取消当前 IME 预编辑组合。
    pub fn cancel_ime(&mut self) -> bool {
        self.ime_preedit.take().is_some() | self.ime_cursor.take().is_some()
    }

    /// 撤回上一步编辑操作（只读模式下不执行）。
    pub fn undo(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        let evicted_saved = Self::push_bounded_snapshot(
            &mut self.redo_stack,
            EditorSnapshot {
                source: self.source.clone(),
                cursor_line: self.cursor_line,
                cursor_col: self.cursor_col,
                content_generation: self.content_generation,
            },
            self.saved_generation,
        );
        if evicted_saved {
            self.saved_generation = None;
        }
        self.source = prev.source;
        self.cursor_line = prev.cursor_line;
        self.cursor_col = prev.cursor_col;
        self.content_generation = prev.content_generation;
        self.selection = None;
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.revision = self.revision.saturating_add(1);
        self.highlight_cache.invalidate_from_line(0);
        self.invalidate_wrap_layout();
        true
    }

    /// 重做最近一次被撤回的操作（只读模式下不执行）。
    pub fn redo(&mut self) -> bool {
        if self.read_only {
            return false;
        }
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let evicted_saved = Self::push_bounded_snapshot(
            &mut self.undo_stack,
            EditorSnapshot {
                source: self.source.clone(),
                cursor_line: self.cursor_line,
                cursor_col: self.cursor_col,
                content_generation: self.content_generation,
            },
            self.saved_generation,
        );
        if evicted_saved {
            self.saved_generation = None;
        }
        self.source = next.source;
        self.cursor_line = next.cursor_line;
        self.cursor_col = next.cursor_col;
        self.content_generation = next.content_generation;
        self.selection = None;
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.revision = self.revision.saturating_add(1);
        self.highlight_cache.invalidate_from_line(0);
        self.invalidate_wrap_layout();
        true
    }

    /// 在源码中执行行内查找（大小写不敏感），高亮并跳转至首个命中项，返回总命中数。
    #[expect(
        clippy::string_slice,
        reason = "search_from and match_byte come from str::find on lower_line"
    )]
    pub fn find(&mut self, query: &str) -> usize {
        self.search_query = query.to_owned();
        self.search_matches.clear();
        self.active_match = None;
        if query.is_empty() {
            return 0;
        }
        let needle = query.to_ascii_lowercase();
        let needle_chars = query.chars().count();
        for (line_idx, line) in self.source.split('\n').enumerate() {
            let lower_line = line.to_ascii_lowercase();
            let mut search_from = 0usize;
            while let Some(rel) = lower_line[search_from..].find(&needle) {
                let match_byte = search_from + rel;
                let start_col = lower_line[..match_byte].chars().count();
                let end_col = start_col + needle_chars;
                self.search_matches.push((line_idx, start_col, end_col));
                search_from = match_byte + needle.len().max(1);
            }
        }
        if !self.search_matches.is_empty() {
            self.focus_match(0);
        }
        self.search_matches.len()
    }

    /// 跳转到下一处查找命中项（循环）。
    pub fn find_next(&mut self) -> Option<(usize, usize, usize)> {
        if self.search_matches.is_empty() {
            return None;
        }
        let next = self
            .active_match
            .map_or(0, |idx| (idx + 1) % self.search_matches.len());
        self.focus_match(next);
        self.search_matches.get(next).copied()
    }

    /// 跳转到上一处查找命中项（循环）。
    pub fn find_prev(&mut self) -> Option<(usize, usize, usize)> {
        if self.search_matches.is_empty() {
            return None;
        }
        let len = self.search_matches.len();
        let prev = self
            .active_match
            .map_or(len - 1, |idx| if idx == 0 { len - 1 } else { idx - 1 });
        self.focus_match(prev);
        self.search_matches.get(prev).copied()
    }

    /// 清空查找高亮状态。
    pub fn clear_find(&mut self) {
        self.search_query.clear();
        self.search_matches.clear();
        self.active_match = None;
    }

    fn focus_match(&mut self, index: usize) {
        if let Some(&(line, start_col, end_col)) = self.search_matches.get(index) {
            self.active_match = Some(index);
            self.cursor_line = line;
            self.cursor_col = end_col;
            self.selection = Some(((line, start_col), (line, end_col)));
        }
    }

    /// 使用内部 [`SyntaxHighlightCache`] 增量高亮指定可见行并写入 `out`。
    pub fn highlight_visible_line(&mut self, line_idx: usize, out: &mut Vec<SyntaxSpan>) {
        let lines: Vec<String> = self
            .split_lines()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
        self.highlight_cache
            .highlight_visible_line(&lines, line_idx, out);
    }

    /// 使用统一多语言状态机按跨行状态高亮每一行。
    #[must_use]
    pub fn highlight_spans(&self) -> Vec<Vec<CodeSpan>> {
        let lang = self.highlight_cache.language();
        let mut line_state = LineHighlightState::default();
        let mut all = Vec::new();
        for line in self.source.lines() {
            let (spans, next_state) = highlight_line_for_language(lang, line, line_state);
            line_state = next_state;
            all.push(spans);
        }
        all
    }

    /// 若光标处为括号，则在 `(cursor_line, cursor_col)` 周围按 UTF-8 字符列查找匹配的 `()`、`[]` 或 `{}`。
    #[must_use]
    pub fn find_matching_bracket(&self) -> Option<(usize, usize)> {
        let lines = self.split_lines();
        let line = lines.get(self.cursor_line)?;
        let ch = line.chars().nth(self.cursor_col)?;
        let (open, close, forward) = match ch {
            '(' => ('(', ')', true),
            '[' => ('[', ']', true),
            '{' => ('{', '}', true),
            ')' => ('(', ')', false),
            ']' => ('[', ']', false),
            '}' => ('{', '}', false),
            _ => return None,
        };
        let mut depth = 0i32;
        if forward {
            for (li, l) in lines.iter().enumerate().skip(self.cursor_line) {
                let start_col = if li == self.cursor_line {
                    self.cursor_col
                } else {
                    0
                };
                for (ci, c) in l.chars().enumerate().skip(start_col) {
                    if c == open {
                        depth += 1;
                    } else if c == close {
                        depth -= 1;
                        if depth == 0 {
                            return Some((li, ci));
                        }
                    }
                }
            }
        } else {
            let max_li = self.cursor_line.min(lines.len().saturating_sub(1));
            for li in (0..=max_li).rev() {
                let Some(l) = lines.get(li).copied() else {
                    continue;
                };
                let chars: Vec<char> = l.chars().collect();
                let end_col = if li == self.cursor_line {
                    self.cursor_col.saturating_add(1).min(chars.len())
                } else {
                    chars.len()
                };
                for ci in (0..end_col).rev() {
                    let c = chars[ci];
                    if c == close {
                        depth += 1;
                    } else if c == open {
                        depth -= 1;
                        if depth == 0 {
                            return Some((li, ci));
                        }
                    }
                }
            }
        }
        None
    }

    /// 从当前交互状态构造渲染描述符。
    #[must_use]
    pub fn to_desc(&self, rect: Rect) -> CodeEditorDesc {
        let lines: Vec<String> = self
            .split_lines()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
        let single_line_sel = self.selection.and_then(|(a, b)| {
            let (s, e) = if a <= b { (a, b) } else { (b, a) };
            if s.0 == self.cursor_line && e.0 == self.cursor_line {
                Some((s.1, e.1))
            } else {
                None
            }
        });
        let mut desc = CodeEditorDesc::new(rect, lines.len(), self.cursor_line)
            .with_language(self.highlight_cache.language())
            .with_lines(lines)
            .with_cursor_col(self.cursor_col)
            .with_selection(single_line_sel)
            .with_selection_range(self.selection)
            .with_matching_bracket(self.find_matching_bracket())
            .with_read_only(self.read_only)
            .with_search_matches(self.search_matches.clone(), self.active_match)
            .with_ime_preedit(self.ime_preedit.clone(), self.ime_cursor)
            .with_scroll(Vec2::new(self.scroll_x, self.scroll_y))
            .with_font_size(self.font_size)
            .with_line_height(self.line_height)
            .with_zoom(self.zoom);
        desc.search_match_count = self.search_matches.len();
        desc
    }
}

/// [`CodeEditor`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CodeEditorDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 总行数。
    pub line_count: usize,
    /// 0-based 当前光标行。
    pub cursor_line: usize,
    /// 0-based 当前光标列。
    pub cursor_col: usize,
    /// 用于语法显示的可选行切片。
    pub lines: Vec<String>,
    /// 语法高亮语言（默认 [`SyntaxLanguage::Rust`]）。
    pub language: SyntaxLanguage,
    /// `cursor_line` 上可选的单行选区字符列范围 `(start_col, end_col)`。
    pub selection: Option<(usize, usize)>,
    /// 可选的单行或跨行完整选区 `((start_line, start_col), (end_line, end_col))`。
    pub selection_range: Option<((usize, usize), (usize, usize))>,
    /// 可选的待高亮匹配括号坐标 `(line, col)`。
    pub matching_bracket: Option<(usize, usize)>,
    /// 是否处于只读模式。
    pub read_only: bool,
    /// 等宽软换行模式（非 [`SoftWrapMode::Off`] 时锁定水平滚动并隐藏水平滚动条）。
    pub wrap_mode: SoftWrapMode,
    /// 文档代际键（同代际静帧零覆写 `state.source`；变更时原子重置缓冲、版本号、撤销栈与选区）。
    pub source_epoch: u64,
    /// 与 `source_epoch` 配套的共享初始源码切片（避免每帧 `Vec<String>` 克隆与重拼）。
    pub initial_source: Option<Arc<str>>,
    /// 当前查找命中总数。
    pub search_match_count: usize,
    /// 当前查找命中区间列表 `(line, start_col, end_col)`。
    pub search_matches: Vec<(usize, usize, usize)>,
    /// 当前激活查找命中索引。
    pub active_match: Option<usize>,
    /// 是否由宿主显式通过 [`Self::with_search_matches`] 注入了外部查找结果（区分未传参 vs 显式清空）。
    pub(crate) search_matches_explicit: bool,
    /// 当前 IME 预编辑组合文本。
    pub ime_preedit: Option<String>,
    /// 当前 IME 预编辑光标字节区间。
    pub ime_cursor: Option<(usize, usize)>,
    /// 正文字号（逻辑像素）。
    pub font_size: f32,
    /// 行高（逻辑像素）。
    pub line_height: f32,
    /// 局部缩放倍率（默认 `1.0`，钳制在 `0.5..=3.0`）。
    pub zoom: f32,
    /// 是否由调用方显式指定过行高（未显式设置时调整字号自动派生行高）。
    line_height_explicit: bool,
    /// 需要高亮条带标注的 0-based 行号列表（诊断/指令高亮）。
    pub highlight_lines: Vec<usize>,
    /// 可选的外部词法高亮提供器。
    pub highlighter: Option<CodeHighlightProvider>,
    /// 可选的外部按行预高亮片段（与 `lines` 逐行对齐；仅在 `read_only == true` 时生效）。
    pub prehighlighted_spans: Option<Vec<Vec<CodeHighlightSpan>>>,
    /// 水平/垂直滚动偏移量。
    pub scroll: Vec2,
    /// 起始显示行号（1-based，默认 `1`；未提供 `line_numbers` 时按 `start_line + line_idx` 递增）。
    pub start_line: usize,
    /// 可选的显式行号映射序列（`Some(n)` 渲染行号 `n`，`None` 留空供软换行续行）。
    pub line_numbers: Option<Vec<Option<usize>>>,
    /// 行号槽最小保留位数（默认 `3`）。
    pub min_gutter_digits: usize,
    /// 无障碍标签。
    pub label: String,
    /// 基础 z-index。
    pub z: u16,
}

impl CodeEditorDesc {
    /// 创建代码编辑器描述符。
    #[must_use]
    pub fn new(rect: Rect, line_count: usize, cursor_line: usize) -> Self {
        Self {
            rect,
            line_count: line_count.max(1),
            cursor_line,
            cursor_col: 0,
            lines: Vec::new(),
            language: SyntaxLanguage::Rust,
            selection: None,
            selection_range: None,
            matching_bracket: None,
            read_only: false,
            wrap_mode: SoftWrapMode::Off,
            source_epoch: 0,
            initial_source: None,
            search_match_count: 0,
            search_matches: Vec::new(),
            active_match: None,
            search_matches_explicit: false,
            ime_preedit: None,
            ime_cursor: None,
            font_size: CODE_EDITOR_DEFAULT_FONT_SIZE,
            line_height: CODE_LINE_HEIGHT,
            zoom: 1.0,
            line_height_explicit: false,
            highlight_lines: Vec::new(),
            highlighter: None,
            prehighlighted_spans: None,
            scroll: Vec2::ZERO,
            start_line: 1,
            line_numbers: None,
            min_gutter_digits: 3,
            label: "Code Editor".to_owned(),
            z: 600,
        }
    }

    /// 设置语法高亮语言。
    #[must_use]
    pub fn with_language(mut self, language: impl Into<SyntaxLanguage>) -> Self {
        self.language = language.into();
        self
    }

    /// 通过语言标签字符串（如 `"rust"`、`"hlsl"`、`"ts"`）设置语法高亮语言。
    #[must_use]
    pub fn with_language_tag(mut self, tag: &str) -> Self {
        self.language = SyntaxLanguage::from_tag(tag);
        self
    }

    /// 附加源码行到描述符。
    #[must_use]
    pub fn with_lines(mut self, lines: Vec<String>) -> Self {
        self.line_count = lines.len().max(1);
        self.lines = lines;
        self
    }

    /// 附加光标列位置。
    #[must_use]
    pub fn with_cursor_col(mut self, col: usize) -> Self {
        self.cursor_col = col;
        self
    }

    /// 附加单行活动选区范围。
    #[must_use]
    pub fn with_selection(mut self, selection: Option<(usize, usize)>) -> Self {
        self.selection = selection;
        self
    }

    /// 附加完整跨行选区范围。
    #[must_use]
    pub fn with_selection_range(
        mut self,
        selection_range: Option<((usize, usize), (usize, usize))>,
    ) -> Self {
        self.selection_range = selection_range;
        self
    }

    /// 附加匹配括号坐标。
    #[must_use]
    pub fn with_matching_bracket(mut self, bracket: Option<(usize, usize)>) -> Self {
        self.matching_bracket = bracket;
        self
    }

    /// 设置只读模式。
    #[must_use]
    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// 设置等宽软换行模式（关闭 / 按字素 / 按词）。
    #[must_use]
    pub fn with_wrap_mode(mut self, wrap_mode: SoftWrapMode) -> Self {
        self.wrap_mode = wrap_mode;
        self
    }

    /// 设置文档代际键（配合 [`Self::with_initial_source`] 实现同代际零覆写与跨文档原子重置）。
    #[must_use]
    pub fn with_source_epoch(mut self, source_epoch: u64) -> Self {
        self.source_epoch = source_epoch;
        self
    }

    /// 设置与 `source_epoch` 配套的共享初始源码。
    #[must_use]
    pub fn with_initial_source(mut self, source: impl Into<Arc<str>>) -> Self {
        let arc: Arc<str> = source.into();
        self.line_count = if arc.is_empty() {
            1
        } else {
            arc.as_bytes().iter().filter(|&&b| b == b'\n').count() + 1
        };
        self.initial_source = Some(arc);
        self
    }

    /// 附加行内查找命中列表及当前激活项索引。
    #[must_use]
    pub fn with_search_matches(
        mut self,
        matches: Vec<(usize, usize, usize)>,
        active_match: Option<usize>,
    ) -> Self {
        self.search_match_count = matches.len();
        self.search_matches = matches;
        self.active_match = active_match;
        self.search_matches_explicit = true;
        self
    }

    /// 设置当前激活的查找命中索引。
    #[must_use]
    pub fn with_active_match(mut self, active_match: Option<usize>) -> Self {
        self.active_match = active_match;
        self
    }

    /// 附加 IME 预编辑组合文本与光标区间。
    #[must_use]
    pub fn with_ime_preedit(
        mut self,
        preedit: Option<String>,
        cursor: Option<(usize, usize)>,
    ) -> Self {
        self.ime_preedit = preedit;
        self.ime_cursor = cursor;
        self
    }

    /// 设置正文字号；若尚未显式调用 [`Self::with_line_height`]，按默认行高比自动派生行高。
    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        if !self.line_height_explicit && font_size.is_finite() && font_size > 0.0 {
            self.line_height = font_size * (CODE_LINE_HEIGHT / CODE_EDITOR_DEFAULT_FONT_SIZE);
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

    /// 返回按局部缩放倍率联动后的有效正文字号（逻辑像素）。
    #[must_use]
    pub fn effective_font_size(&self) -> f32 {
        let base = if self.font_size.is_finite() && self.font_size > 0.0 {
            self.font_size
        } else {
            CODE_EDITOR_DEFAULT_FONT_SIZE
        };
        base * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的未钳制行高（逻辑像素）。
    #[must_use]
    pub fn effective_line_height_unclamped(&self) -> f32 {
        let base = if self.line_height.is_finite() && self.line_height > 0.0 {
            self.line_height
        } else {
            CODE_LINE_HEIGHT
        };
        base * self.effective_zoom()
    }

    /// 返回在给定矩形高度下钳制后的有效行高（逻辑像素）。
    #[must_use]
    pub fn effective_line_height_for_rect(&self, rect_height: f32) -> f32 {
        effective_line_height(self.effective_line_height_unclamped(), rect_height)
    }

    /// 返回按局部缩放倍率联动后的垂直内边距（逻辑像素）。
    #[must_use]
    pub fn effective_padding_y(&self) -> f32 {
        CODE_EDITOR_PADDING_Y * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的行号槽到代码首列间距（逻辑像素）。
    #[must_use]
    pub fn effective_text_gap_x(&self) -> f32 {
        CODE_EDITOR_TEXT_GAP_X * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的容器圆角半径（逻辑像素）。
    #[must_use]
    pub fn effective_border_radius(&self) -> f32 {
        EDITOR_RADIUS * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的有效行号字号（逻辑像素）。
    #[must_use]
    pub fn effective_line_number_font_size(&self) -> f32 {
        let z = self.effective_zoom();
        (self.effective_font_size() - 1.0 * z).max(5.0)
    }

    /// 返回按局部缩放倍率联动后的水平裁剪内缩距离（逻辑像素）。
    #[must_use]
    pub fn effective_clip_inset(&self) -> f32 {
        4.0 * self.effective_zoom()
    }

    /// 附加需要高亮条带标注的 0-based 行号列表（诊断/指令高亮）。
    #[must_use]
    pub fn with_highlight_lines(mut self, highlight_lines: Vec<usize>) -> Self {
        self.highlight_lines = highlight_lines;
        self
    }

    /// 附加外部词法高亮提供器。
    #[must_use]
    pub fn with_highlighter(mut self, highlighter: CodeHighlightProvider) -> Self {
        self.highlighter = Some(highlighter);
        self
    }

    /// 附加与 `lines` 逐行对齐的外部预高亮片段（仅在只读模式下启用免重拼与预高亮渲染路径）。
    #[must_use]
    pub fn with_prehighlighted_spans(mut self, spans: Vec<Vec<CodeHighlightSpan>>) -> Self {
        self.prehighlighted_spans = Some(spans);
        self
    }

    /// 返回当前描述符是否启用只读外部预高亮可见切片快速路径。
    #[must_use]
    pub(crate) fn uses_read_only_prehighlighted_slice(&self) -> bool {
        self.read_only && self.prehighlighted_spans.is_some() && !self.lines.is_empty()
    }

    /// 设置滚动偏移量。
    #[must_use]
    pub fn with_scroll(mut self, scroll: Vec2) -> Self {
        self.scroll = scroll;
        self
    }

    /// 设置起始显示行号（1-based，最小为 `1`）。
    #[must_use]
    pub fn with_start_line(mut self, start_line: usize) -> Self {
        self.start_line = start_line.max(1);
        self
    }

    /// 设置显式行号映射序列（`Some(n)` 渲染行号，`None` 留空供软换行续行）。
    #[must_use]
    pub fn with_line_numbers(mut self, line_numbers: Vec<Option<usize>>) -> Self {
        self.line_numbers = Some(line_numbers);
        self
    }

    /// 设置行号槽最小保留位数（最小为 `1`）。
    #[must_use]
    pub fn with_min_gutter_digits(mut self, min_gutter_digits: usize) -> Self {
        self.min_gutter_digits = min_gutter_digits.max(1);
        self
    }

    /// 返回指定 0-based 行应显示的行号（`None` 表示续行留空）。
    #[must_use]
    pub fn display_line_number(&self, line_idx: usize) -> Option<usize> {
        if let Some(numbers) = &self.line_numbers {
            numbers.get(line_idx).copied().flatten()
        } else {
            Some(self.start_line.max(1).saturating_add(line_idx))
        }
    }

    /// 计算行号槽所需的十进制位数（取 `min_gutter_digits` 与最大可见/声明行号位数的较大值）。
    #[must_use]
    pub fn gutter_digits(&self, total_lines: usize) -> usize {
        let max_num = if let Some(numbers) = &self.line_numbers {
            numbers.iter().flatten().copied().max().unwrap_or(1).max(1)
        } else {
            self.start_line
                .max(1)
                .saturating_add(total_lines.max(1).saturating_sub(1))
        };
        let num_digits = max_num.ilog10() as usize + 1;
        num_digits.max(self.min_gutter_digits.max(1))
    }

    /// 返回当前是否应显示水平滚动条（软换行开启时强制隐藏水平滚动条）。
    #[must_use]
    pub const fn shows_horizontal_scrollbar(&self) -> bool {
        !self.wrap_mode.is_enabled()
    }

    /// 计算当前视口在软换行模式下可用的最大等宽列数（直接委托无状态纯函数，严格预留 2 列防右溢边距，保底 1 列）。
    #[must_use]
    pub fn effective_wrap_max_cols(&self, rect_width: f32, total_lines: usize) -> usize {
        compute_code_editor_wrap_max_cols(
            rect_width,
            self.gutter_digits(total_lines),
            self.font_size,
            self.zoom,
        )
    }

    /// 按当前描述符的行号规则与局部缩放倍率计算钳制后的有效行号槽宽度。
    #[must_use]
    pub fn effective_gutter_width(&self, rect_width: f32, total_lines: usize) -> f32 {
        let natural = gutter_width_for_digits_zoomed(
            self.gutter_digits(total_lines),
            self.effective_font_size(),
            self.effective_zoom(),
        );
        if rect_width.is_finite() && rect_width > 0.0 {
            natural.min((rect_width * 0.35).max(0.0))
        } else {
            0.0
        }
    }
}

/// 单行代码经真实等宽塑形后提取的列 X 查找表（仅用于帧内渲染覆盖层对齐，不存入交互状态）。
#[derive(Clone, Debug)]
pub(crate) struct ShapedLineLayout {
    /// 原始行各字符列 `0..=char_len` 相对 `line_origin_x` 的实测逻辑 X 偏移。
    pub char_x: Vec<f32>,
    /// 该行实测等宽单列步进（逻辑像素）。
    pub col_advance: f32,
    /// 若该行含活动 IME 预编辑，记录 `(preedit_start_x, ime_caret_x, preedit_end_x)`。
    pub ime_x: Option<(f32, f32, f32)>,
}

impl ShapedLineLayout {
    /// 查询指定字符列相对 `line_origin_x` 的实测逻辑 X 偏移。
    #[must_use]
    pub fn x_for_col(&self, col: usize) -> f32 {
        if let Some(&x) = self.char_x.get(col) {
            return x;
        }
        let last_idx = self.char_x.len().saturating_sub(1);
        let base = self.char_x.last().copied().unwrap_or(0.0);
        base + col.saturating_sub(last_idx) as f32 * self.col_advance
    }
}

/// 发射固定形状的代码编辑器（背景 + 行号槽 + 当前行 + 选区 + 括号 + 光标 + 焦点环 = 7 个固定基础槽位）。
#[must_use]
pub fn emit_code_editor(
    node: u64,
    desc: &CodeEditorDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    render_code_editor_with_blink(node, desc, state, label_glyphs, true)
}

/// 发射代码编辑器图元并接入运行时光标闪烁相位。
pub fn render_code_editor_with_blink(
    node: u64,
    desc: &CodeEditorDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
    caret_blink_visible: bool,
) -> WidgetOutput {
    let mut output = render_code_editor_chrome(
        node,
        desc,
        state,
        caret_blink_visible,
        label_glyphs.len(),
        |idx| desc.lines.get(idx).map(String::as_str),
        |_| None,
        None,
    );
    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::CODE_TEXT,
            desc.z + 4,
            &mut output.primitives,
            &mut output.payloads,
        );
    }
    output
}

/// 发射代码编辑器图元并支持按 [`Token`] 分桶逐段着色发射字形。
#[must_use]
pub fn render_code_editor_with_colored_glyphs(
    node: u64,
    desc: &CodeEditorDesc,
    state: ControlState,
    colored_glyphs: &[(Token, Vec<GlyphQuad>)],
    caret_blink_visible: bool,
) -> WidgetOutput {
    render_code_editor_with_line_lookup(
        node,
        desc,
        state,
        colored_glyphs,
        caret_blink_visible,
        |idx| desc.lines.get(idx).map(String::as_str),
    )
}

/// 内部共享渲染入口：允许调用方按视口行回调提供源码切片，避免整文档克隆。
#[must_use]
pub(crate) fn render_code_editor_with_line_lookup<'a>(
    node: u64,
    desc: &CodeEditorDesc,
    state: ControlState,
    colored_glyphs: &[(Token, Vec<GlyphQuad>)],
    caret_blink_visible: bool,
    line_lookup: impl Fn(usize) -> Option<&'a str>,
) -> WidgetOutput {
    render_code_editor_with_shaped_lines(
        node,
        desc,
        state,
        colored_glyphs,
        caret_blink_visible,
        line_lookup,
        |_| None,
    )
}

/// 软换行模式下光标行存在活动 `ime_preedit` 时的局部虚拟折行覆盖参数。
pub(crate) struct SoftWrapImeOverride {
    /// 活动预编辑所在的 0-based 逻辑行。
    pub cursor_line: usize,
    /// 该逻辑行在主布局中的起始 0-based 视觉行号。
    pub cursor_line_vstart: usize,
    /// 虚拟局部重折行后的总视觉子行数（至少为 1）。
    pub virtual_sub_count: usize,
    /// 相比原逻辑行视觉子行数的净增量。
    pub row_delta: isize,
    /// 虚拟折行中组合光标所在的全局 0-based 视觉行号。
    pub caret_vrow: usize,
    /// 虚拟折行中组合光标在落点视觉子行内的局部字符列。
    pub caret_local_col: usize,
    /// 预编辑下划线分段列表：`(vrow, local_char_start, local_char_end)`。
    pub underline_segments: Vec<(usize, usize, usize)>,
}

impl SoftWrapImeOverride {
    /// 将主布局中的逻辑行视觉行号转换为计入局部虚拟行增量后的渲染视觉行号。
    #[inline]
    pub(crate) fn shift_vrow(&self, logical_line: usize, base_vrow: usize) -> usize {
        if logical_line > self.cursor_line {
            base_vrow.saturating_add_signed(self.row_delta)
        } else {
            base_vrow
        }
    }
}

/// 软换行渲染投影视图：将逻辑坐标覆盖层精确映射至可见视觉子行。
pub(crate) struct SoftWrapRenderView<'a> {
    pub layout: &'a SoftWrapLayout,
    pub first_vrow: usize,
    pub end_vrow: usize,
    pub cursor_wrap_end: bool,
    /// 可见视觉子行文本切片（按 `vrow - first_vrow` 索引）。
    pub visible_sublines: &'a [&'a str],
    /// 可见视觉子行实测塑形坐标表（按 `vrow - first_vrow` 索引）。
    pub shaped_sublines: &'a [Option<ShapedLineLayout>],
    /// 光标行活动 `ime_preedit` 的临时虚拟折行覆盖。
    pub ime_override: Option<&'a SoftWrapImeOverride>,
}

/// 内部共享渲染入口：在视口行切片之外接入每行真实等宽塑形坐标查找表，供覆盖层真值对齐。
#[must_use]
pub(crate) fn render_code_editor_with_shaped_lines<'a>(
    node: u64,
    desc: &CodeEditorDesc,
    state: ControlState,
    colored_glyphs: &[(Token, Vec<GlyphQuad>)],
    caret_blink_visible: bool,
    line_lookup: impl Fn(usize) -> Option<&'a str>,
    shaped_lookup: impl Fn(usize) -> Option<&'a ShapedLineLayout>,
) -> WidgetOutput {
    let total_glyphs: usize = colored_glyphs.iter().map(|(_, q)| q.len()).sum();
    let mut output = render_code_editor_chrome(
        node,
        desc,
        state,
        caret_blink_visible,
        total_glyphs,
        line_lookup,
        shaped_lookup,
        None,
    );
    for (token, quads) in colored_glyphs {
        if !quads.is_empty() {
            glyphs(
                quads,
                *token,
                desc.z + 4,
                &mut output.primitives,
                &mut output.payloads,
            );
        }
    }
    output
}

/// 内部共享渲染入口（软换行模式）：按视觉子行渲染背景、选区、括号、光标、查找命中与 IME 覆盖层。
#[must_use]
pub(crate) fn render_code_editor_with_soft_wrap<'a>(
    node: u64,
    desc: &CodeEditorDesc,
    state: ControlState,
    colored_glyphs: &[(Token, Vec<GlyphQuad>)],
    caret_blink_visible: bool,
    wrap_view: &SoftWrapRenderView<'a>,
) -> WidgetOutput {
    let total_glyphs: usize = colored_glyphs.iter().map(|(_, q)| q.len()).sum();
    let mut output = render_code_editor_chrome(
        node,
        desc,
        state,
        caret_blink_visible,
        total_glyphs,
        |_| None,
        |_| None,
        Some(wrap_view),
    );
    for (token, quads) in colored_glyphs {
        if !quads.is_empty() {
            glyphs(
                quads,
                *token,
                desc.z + 4,
                &mut output.primitives,
                &mut output.payloads,
            );
        }
    }
    output
}

fn col_to_visual(line_opt: Option<&str>, col: usize) -> usize {
    match line_opt {
        Some(line) => line_visual_cols_up_to(line, col),
        None => col,
    }
}

fn clip_horizontal_strip(x0: f32, x1: f32, clip_left: f32, clip_right: f32) -> Option<(f32, f32)> {
    if !x0.is_finite() || !x1.is_finite() {
        return None;
    }
    let lo = x0.min(x1).max(clip_left);
    let hi = x0.max(x1).min(clip_right);
    (hi > lo).then_some((lo, hi - lo))
}

#[expect(clippy::too_many_arguments)]
fn render_code_editor_chrome<'a>(
    node: u64,
    desc: &CodeEditorDesc,
    state: ControlState,
    caret_blink_visible: bool,
    glyph_capacity: usize,
    line_lookup: impl Fn(usize) -> Option<&'a str>,
    shaped_lookup: impl Fn(usize) -> Option<&'a ShapedLineLayout>,
    wrap_view: Option<&SoftWrapRenderView<'a>>,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(7 + glyph_capacity);
    let payloads = Vec::with_capacity(glyph_capacity);

    let line_count = desc.line_count.max(1);
    let line_h = desc.effective_line_height_for_rect(desc.rect.height());
    let gutter_w = desc.effective_gutter_width(desc.rect.width(), line_count);
    let col_w = monospace_col_advance(desc.effective_font_size());
    let pad_y = desc.effective_padding_y();
    let text_gap_x = desc.effective_text_gap_x();
    let clip_inset = desc.effective_clip_inset();
    let radius = desc.effective_border_radius();
    let scroll_y = if desc.scroll.y.is_finite() {
        desc.scroll.y.max(0.0)
    } else {
        0.0
    };
    let scroll_x = if desc.wrap_mode.is_enabled() || wrap_view.is_some() {
        0.0
    } else if desc.scroll.x.is_finite() {
        desc.scroll.x.max(0.0)
    } else {
        0.0
    };
    let (first_line, end_line) = if let Some(wv) = wrap_view {
        (wv.first_vrow, wv.end_vrow)
    } else {
        visible_line_range_with_padding(
            desc.rect.height(),
            scroll_y,
            desc.effective_line_height_unclamped(),
            pad_y,
            line_count,
        )
    };

    let text_origin_x = desc.rect.origin.x + gutter_w + text_gap_x;
    let text_clip_left = desc.rect.origin.x + gutter_w + clip_inset;
    let text_clip_right = (desc.rect.max().x - clip_inset).max(text_clip_left);
    let x_for_line_col = |line_idx: usize, line_opt: Option<&str>, col: usize| -> f32 {
        if let Some(layout) = shaped_lookup(line_idx) {
            text_origin_x + layout.x_for_col(col) - scroll_x
        } else {
            text_origin_x + col_to_visual(line_opt, col) as f32 * col_w - scroll_x
        }
    };
    let x_for_vrow_col = |wv: &SoftWrapRenderView<'a>, vrow: usize, local_col: usize| -> f32 {
        let off = vrow.checked_sub(wv.first_vrow);
        if let Some(layout) = off
            .and_then(|o| wv.shaped_sublines.get(o))
            .and_then(Option::as_ref)
        {
            text_origin_x + layout.x_for_col(local_col)
        } else if let Some(sub_str) = off.and_then(|o| wv.visible_sublines.get(o)).copied() {
            text_origin_x
                + subline_visual_cols_up_to(sub_str, local_col, wv.layout.tab_width()) as f32
                    * col_w
        } else {
            text_origin_x + local_col as f32 * col_w
        }
    };
    let vrow_col_advance = |wv: &SoftWrapRenderView<'a>, vrow: usize| -> f32 {
        vrow.checked_sub(wv.first_vrow)
            .and_then(|o| wv.shaped_sublines.get(o))
            .and_then(Option::as_ref)
            .map_or(col_w, |l| l.col_advance)
    };
    let line_y_for = |line_idx: usize| -> f32 {
        desc.rect.origin.y + pad_y + line_idx as f32 * line_h - scroll_y
    };
    let is_line_visible = |line_idx: usize| -> bool {
        if line_idx < first_line || line_idx >= end_line {
            return false;
        }
        let y = line_y_for(line_idx);
        y + line_h > desc.rect.origin.y && y < desc.rect.max().y
    };

    // 槽位 0：容器背景与描边（CODE_BG 底、按 zoom 缩放圆角、1px 描边）。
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
        EDITOR_BORDER,
        0.0,
        desc.z,
    ));

    // 槽位 1：行号槽底板。
    primitives.push(surface(
        Rect::new(
            desc.rect.origin.x + 2.0,
            desc.rect.origin.y + 2.0,
            gutter_w,
            (desc.rect.height() - 4.0).max(8.0),
        ),
        2.0,
        Token::SURFACE_RAISED,
        desc.z + 1,
    ));

    // 槽位 2：当前行高亮（光标行滚出视口时置透明，严格避免 `% 16` 回绕并维持固定形状）。
    let (cursor_vrow, cursor_sub_local_col) = if let Some(wv) = wrap_view {
        if let Some(ov) = wv.ime_override {
            (ov.caret_vrow, ov.caret_local_col)
        } else {
            let (vrow, sub_idx) = wv
                .layout
                .logical_col_to_sub_line(desc.cursor_line, desc.cursor_col, wv.cursor_wrap_end)
                .unwrap_or((0, 0));
            let sub = wv
                .layout
                .sub_lines(desc.cursor_line)
                .get(sub_idx)
                .copied()
                .unwrap_or(VisualSubLine::EMPTY);
            let local = desc
                .cursor_col
                .saturating_sub(sub.char_start)
                .min(sub.char_len());
            (vrow, local)
        }
    } else {
        (desc.cursor_line, desc.cursor_col)
    };
    let cursor_visible = is_line_visible(cursor_vrow);
    let cursor_line_y = line_y_for(cursor_vrow);
    let mut cur_line_prim = surface(
        Rect::new(
            text_clip_left,
            cursor_line_y,
            (text_clip_right - text_clip_left).max(0.0),
            line_h,
        ),
        2.0,
        Token::HOVER,
        desc.z + 1,
    );
    // 只读态隐藏当前行高亮底条，避免展示型代码块出现误导性编辑指示。
    let cur_line_alpha = if cursor_visible && !desc.read_only {
        1.0
    } else {
        0.0
    };
    cur_line_prim.z_and_opacity =
        unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(desc.z + 1, cur_line_alpha);
    primitives.push(cur_line_prim);

    // 收集可见选区条带（首条落入固定槽位 3，跨行其余条带在基础 7 槽位之后追加）。
    let normalized_selection: Option<((usize, usize), (usize, usize))> =
        if let Some((a, b)) = desc.selection_range {
            if a == b {
                None
            } else if a < b {
                Some((a, b))
            } else {
                Some((b, a))
            }
        } else {
            desc.selection.and_then(|(s, e)| {
                (s != e).then(|| ((desc.cursor_line, s.min(e)), (desc.cursor_line, s.max(e))))
            })
        };

    let mut sel_strips: Vec<Rect> = Vec::new();
    if let Some(((s_line, s_col), (e_line, e_col))) = normalized_selection {
        if let Some(wv) = wrap_view {
            for vrow in wv.first_vrow..wv.end_vrow {
                if !is_line_visible(vrow) {
                    continue;
                }
                let logical_pos = if let Some(ov) = wv.ime_override {
                    if vrow < ov.cursor_line_vstart {
                        wv.layout.visual_to_logical(vrow)
                    } else if vrow < ov.cursor_line_vstart + ov.virtual_sub_count {
                        None
                    } else {
                        wv.layout
                            .visual_to_logical(vrow.saturating_add_signed(-ov.row_delta))
                    }
                } else {
                    wv.layout.visual_to_logical(vrow)
                };
                let Some((li, sub_idx)) = logical_pos else {
                    continue;
                };
                if li < s_line || li > e_line {
                    continue;
                }
                let subs = wv.layout.sub_lines(li);
                let Some(sub) = subs.get(sub_idx) else {
                    continue;
                };
                let is_last_sub = sub_idx + 1 >= subs.len();
                let line_sel_start = if li == s_line { s_col } else { 0 };
                let logical_end = subs.last().map_or(0, |s| s.char_end);
                let line_sel_end = if li == e_line { e_col } else { logical_end + 1 };
                let sub_limit = if is_last_sub && li < e_line {
                    sub.char_end + 1
                } else {
                    sub.char_end
                };
                let seg_start = line_sel_start.max(sub.char_start);
                let seg_end = line_sel_end.min(sub_limit);
                if seg_start >= seg_end {
                    continue;
                }
                let local_s = seg_start.saturating_sub(sub.char_start);
                let x0 = x_for_vrow_col(wv, vrow, local_s);
                let x1 = if is_last_sub && li < e_line && seg_end > sub.char_end {
                    x_for_vrow_col(wv, vrow, sub.char_len()) + vrow_col_advance(wv, vrow)
                } else {
                    let local_e = seg_end.saturating_sub(sub.char_start);
                    x_for_vrow_col(wv, vrow, local_e)
                };
                if let Some((sx, sw)) =
                    clip_horizontal_strip(x0, x1, text_clip_left, text_clip_right)
                {
                    let y = line_y_for(vrow);
                    sel_strips.push(Rect::new(sx, y + 1.0, sw.max(2.0), (line_h - 2.0).max(4.0)));
                }
            }
        } else {
            let vis_start = s_line.max(first_line);
            let vis_end = e_line.min(end_line.saturating_sub(1));
            if vis_start <= vis_end && s_line <= e_line {
                for li in vis_start..=vis_end {
                    if !is_line_visible(li) {
                        continue;
                    }
                    let line_opt = line_lookup(li);
                    let start_c = if li == s_line { s_col } else { 0 };
                    let end_c = if li == e_line {
                        e_col
                    } else {
                        line_opt.map_or(start_c + 1, |l| l.chars().count() + 1)
                    };
                    let x0 = x_for_line_col(li, line_opt, start_c);
                    let x1 = if li < e_line && line_opt.is_none() {
                        text_clip_right
                    } else if li < e_line {
                        if let Some(layout) = shaped_lookup(li) {
                            let line_end_col = line_opt.map_or(end_c, |l| l.chars().count());
                            text_origin_x + layout.x_for_col(line_end_col) + layout.col_advance
                                - scroll_x
                        } else {
                            let end_vis = line_opt.map_or(end_c, |l| {
                                line_visual_cols_up_to(l, l.chars().count()) + 1
                            });
                            text_origin_x + end_vis as f32 * col_w - scroll_x
                        }
                    } else {
                        x_for_line_col(li, line_opt, end_c)
                    };
                    if let Some((sx, sw)) =
                        clip_horizontal_strip(x0, x1, text_clip_left, text_clip_right)
                    {
                        let y = line_y_for(li);
                        sel_strips.push(Rect::new(
                            sx,
                            y + 1.0,
                            sw.max(2.0),
                            (line_h - 2.0).max(4.0),
                        ));
                    }
                }
            }
        }
    }

    // 槽位 3：主选区条带（无可见选区时保持透明以维持 7 槽位固定形状）。
    let (primary_sel_rect, primary_sel_alpha) = if let Some(&first_rect) = sel_strips.first() {
        (first_rect, 1.0)
    } else {
        (
            Rect::new(
                text_origin_x,
                cursor_line_y + 1.0,
                0.0,
                (line_h - 2.0).max(4.0),
            ),
            0.0,
        )
    };
    let mut sel_prim = surface(primary_sel_rect, 2.0, Token::SELECTION, desc.z + 1);
    sel_prim.z_and_opacity =
        unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(desc.z + 1, primary_sel_alpha);
    primitives.push(sel_prim);

    // 槽位 4：匹配括号高亮（只读态隐藏；按真实行号与视口裁剪，绝不 `% 16` 回绕）。
    let (brk_rect, brk_alpha) = if !desc.read_only
        && let Some((bl, bc)) = desc.matching_bracket
    {
        let (target_vrow, bx, bx_end) = if let Some(wv) = wrap_view {
            if let Some((base_bvrow, bsub_idx)) = wv.layout.logical_col_to_sub_line(bl, bc, false) {
                let bvrow = wv
                    .ime_override
                    .map_or(base_bvrow, |ov| ov.shift_vrow(bl, base_bvrow));
                let sub = wv
                    .layout
                    .sub_lines(bl)
                    .get(bsub_idx)
                    .copied()
                    .unwrap_or(VisualSubLine::EMPTY);
                let local_bc = bc.saturating_sub(sub.char_start);
                let start_x = x_for_vrow_col(wv, bvrow, local_bc);
                let end_x = x_for_vrow_col(wv, bvrow, local_bc.saturating_add(1))
                    .max(start_x + vrow_col_advance(wv, bvrow).min(2.0));
                (bvrow, start_x, end_x)
            } else {
                (usize::MAX, 0.0, 0.0)
            }
        } else {
            let line_opt = line_lookup(bl);
            let start_x = x_for_line_col(bl, line_opt, bc);
            let end_x = if let Some(layout) = shaped_lookup(bl) {
                (text_origin_x + layout.x_for_col(bc.saturating_add(1)) - scroll_x)
                    .max(start_x + layout.col_advance.min(2.0))
            } else {
                start_x + col_w
            };
            (bl, start_x, end_x)
        };
        if is_line_visible(target_vrow) {
            if let Some((cx, cw)) =
                clip_horizontal_strip(bx, bx_end, text_clip_left, text_clip_right)
            {
                let by = line_y_for(target_vrow);
                (Rect::new(cx, by + 1.0, cw, (line_h - 2.0).max(4.0)), 1.0)
            } else {
                (
                    Rect::new(desc.rect.origin.x, desc.rect.origin.y, 0.0, 0.0),
                    0.0,
                )
            }
        } else {
            (
                Rect::new(desc.rect.origin.x, desc.rect.origin.y, 0.0, 0.0),
                0.0,
            )
        }
    } else {
        (
            Rect::new(desc.rect.origin.x, desc.rect.origin.y, 0.0, 0.0),
            0.0,
        )
    };
    let mut brk_prim = outlined(
        brk_rect,
        2.0,
        Token::NONE,
        Token::ACCENT,
        1.0,
        0.0,
        desc.z + 2,
    );
    brk_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z + 2, brk_alpha);
    primitives.push(brk_prim);

    // 槽位 5：插入符（考虑 CJK 宽字符、水平滚动及 IME 组合偏移）。
    let cursor_line_opt = line_lookup(desc.cursor_line);
    let base_cursor_vis = col_to_visual(cursor_line_opt, desc.cursor_col);
    let ime_offset_vis = desc.ime_preedit.as_deref().map_or(0, |preedit| {
        if let Some((byte_pos, _)) = desc.ime_cursor {
            let mut clamped = byte_pos.min(preedit.len());
            while clamped > 0 && !preedit.is_char_boundary(clamped) {
                clamped -= 1;
            }
            line_visual_cols_up_to(preedit.get(..clamped).unwrap_or(""), usize::MAX)
        } else {
            line_visual_cols_up_to(preedit, usize::MAX)
        }
    });
    let raw_caret_x = if let Some(wv) = wrap_view {
        let off = cursor_vrow.checked_sub(wv.first_vrow);
        if let Some(layout) = off
            .and_then(|o| wv.shaped_sublines.get(o))
            .and_then(Option::as_ref)
        {
            if let Some((_, ime_caret_x, _)) = layout.ime_x {
                text_origin_x + ime_caret_x
            } else {
                text_origin_x + layout.x_for_col(cursor_sub_local_col)
            }
        } else if wv.ime_override.is_some() {
            x_for_vrow_col(wv, cursor_vrow, cursor_sub_local_col)
        } else {
            x_for_vrow_col(wv, cursor_vrow, cursor_sub_local_col) + ime_offset_vis as f32 * col_w
        }
    } else if let Some(layout) = shaped_lookup(desc.cursor_line) {
        if let Some((_, ime_caret_x, _)) = layout.ime_x {
            text_origin_x + ime_caret_x - scroll_x
        } else {
            text_origin_x + layout.x_for_col(desc.cursor_col) - scroll_x
        }
    } else {
        text_origin_x + (base_cursor_vis + ime_offset_vis) as f32 * col_w - scroll_x
    };
    let caret_in_x =
        raw_caret_x.is_finite() && raw_caret_x >= text_clip_left && raw_caret_x <= text_clip_right;
    let caret_x = if raw_caret_x.is_finite() {
        raw_caret_x.clamp(text_clip_left, text_clip_right)
    } else {
        text_clip_left
    };
    let mut caret = surface(
        Rect::new(caret_x, cursor_line_y + 2.0, 2.0, (line_h - 4.0).max(4.0)),
        1.0,
        Token::CODE_TEXT,
        desc.z + 2,
    );
    let caret_alpha = if state.focused
        && !state.disabled
        && !desc.read_only
        && normalized_selection.is_none()
        && caret_blink_visible
        && cursor_visible
        && caret_in_x
    {
        1.0
    } else {
        0.0
    };
    caret.z_and_opacity =
        unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(desc.z + 2, caret_alpha);
    primitives.push(caret);

    // 槽位 6：焦点环。

    // 以下为可选扩展图元（无诊断高亮行、无跨行选区、无查找命中、无 IME 预编辑时不发射，保证 7 槽位契约）。

    // 诊断/指令高亮行条带。
    for &hl_line in &desc.highlight_lines {
        let (v_start, v_end) = if let Some(wv) = wrap_view {
            if let Some(ov) = wv.ime_override {
                if hl_line == ov.cursor_line {
                    (
                        ov.cursor_line_vstart,
                        ov.cursor_line_vstart + ov.virtual_sub_count,
                    )
                } else {
                    let start = ov.shift_vrow(hl_line, wv.layout.visual_row_start(hl_line));
                    (start, start + wv.layout.visual_row_count(hl_line))
                }
            } else {
                let start = wv.layout.visual_row_start(hl_line);
                (start, start + wv.layout.visual_row_count(hl_line))
            }
        } else {
            (hl_line, hl_line + 1)
        };
        for vrow in v_start..v_end {
            if !is_line_visible(vrow) {
                continue;
            }
            let hy = line_y_for(vrow);
            primitives.push(surface(
                Rect::new(
                    text_clip_left,
                    hy,
                    (text_clip_right - text_clip_left).max(0.0),
                    line_h,
                ),
                2.0,
                Token::WARNING_SOFT,
                desc.z + 1,
            ));
        }
    }

    // 跨行选区的额外条带（第 2 条起）。
    for &extra_rect in sel_strips.iter().skip(1) {
        primitives.push(surface(extra_rect, 2.0, Token::SELECTION, desc.z + 1));
    }

    // 行内查找命中高亮（软换行下按受影响视觉子行分段发射，含 `active_match` 区分）。
    for (idx, &(m_line, m_start, m_end)) in desc.search_matches.iter().enumerate() {
        if m_start >= m_end {
            continue;
        }
        let is_active = desc.active_match == Some(idx);
        let token = if is_active {
            Token::WARNING
        } else {
            Token::SELECTION
        };
        let alpha = if is_active { 0.45 } else { 0.35 };
        if let Some(wv) = wrap_view {
            let subs = wv.layout.sub_lines(m_line);
            let base_v_start = wv.layout.visual_row_start(m_line);
            let v_start = wv
                .ime_override
                .map_or(base_v_start, |ov| ov.shift_vrow(m_line, base_v_start));
            for (sub_idx, sub) in subs.iter().enumerate() {
                let vrow = v_start + sub_idx;
                if !is_line_visible(vrow) {
                    continue;
                }
                let seg_s = m_start.max(sub.char_start);
                let seg_e = m_end.min(sub.char_end);
                if seg_s >= seg_e {
                    continue;
                }
                let local_s = seg_s.saturating_sub(sub.char_start);
                let local_e = seg_e.saturating_sub(sub.char_start);
                let x0 = x_for_vrow_col(wv, vrow, local_s);
                let x1 = x_for_vrow_col(wv, vrow, local_e);
                if let Some((mx, mw)) =
                    clip_horizontal_strip(x0, x1, text_clip_left, text_clip_right)
                {
                    let my = line_y_for(vrow);
                    let mut match_prim = surface(
                        Rect::new(mx, my + 1.0, mw.max(2.0), (line_h - 2.0).max(4.0)),
                        2.0,
                        token,
                        desc.z + 1,
                    );
                    match_prim.z_and_opacity =
                        unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(desc.z + 1, alpha);
                    primitives.push(match_prim);
                }
            }
        } else {
            if !is_line_visible(m_line) {
                continue;
            }
            let line_opt = line_lookup(m_line);
            let x0 = x_for_line_col(m_line, line_opt, m_start);
            let x1 = x_for_line_col(m_line, line_opt, m_end);
            if let Some((mx, mw)) = clip_horizontal_strip(x0, x1, text_clip_left, text_clip_right) {
                let my = line_y_for(m_line);
                let mut match_prim = surface(
                    Rect::new(mx, my + 1.0, mw.max(2.0), (line_h - 2.0).max(4.0)),
                    2.0,
                    token,
                    desc.z + 1,
                );
                match_prim.z_and_opacity =
                    unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(desc.z + 1, alpha);
                primitives.push(match_prim);
            }
        }
    }

    // IME 预编辑下划线（`Token::PREEDIT_UNDERLINE`；软换行下按跨子行分段绘制）。
    if let Some(wv) = wrap_view
        && let Some(ov) = wv.ime_override
    {
        for &(seg_vrow, local_s, local_e) in &ov.underline_segments {
            if !is_line_visible(seg_vrow) || local_s >= local_e {
                continue;
            }
            let start_x = x_for_vrow_col(wv, seg_vrow, local_s);
            let end_x =
                x_for_vrow_col(wv, seg_vrow, local_e).max(start_x + vrow_col_advance(wv, seg_vrow));
            if let Some((ux, uw)) =
                clip_horizontal_strip(start_x, end_x, text_clip_left, text_clip_right)
            {
                let seg_y = line_y_for(seg_vrow);
                primitives.push(surface(
                    Rect::new(ux, seg_y + line_h - 2.0, uw, 2.0),
                    0.0,
                    Token::PREEDIT_UNDERLINE,
                    desc.z + 3,
                ));
            }
        }
    } else if cursor_visible
        && let Some(preedit) = desc.ime_preedit.as_deref()
        && !preedit.is_empty()
    {
        let (start_x, end_x) = if let Some(layout) = shaped_lookup(desc.cursor_line)
            && let Some((s_x, _, e_x)) = layout.ime_x
        {
            let sx = text_origin_x + s_x - scroll_x;
            let ex = (text_origin_x + e_x - scroll_x).max(sx + layout.col_advance);
            (sx, ex)
        } else {
            let sx = text_origin_x + base_cursor_vis as f32 * col_w - scroll_x;
            let pw = (line_visual_cols_up_to(preedit, usize::MAX) as f32 * col_w).max(col_w);
            (sx, sx + pw)
        };
        if let Some((ux, uw)) =
            clip_horizontal_strip(start_x, end_x, text_clip_left, text_clip_right)
        {
            primitives.push(surface(
                Rect::new(ux, cursor_line_y + line_h - 2.0, uw, 2.0),
                0.0,
                Token::PREEDIT_UNDERLINE,
                desc.z + 3,
            ));
        }
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Text)
    });
    let editor_label = if desc.label.trim().is_empty() {
        "Code editor".to_owned()
    } else {
        desc.label.clone()
    };
    let mut actions = A11yActions::NONE;
    if !state.disabled {
        actions.insert(A11yAction::Click);
        actions.insert(A11yAction::Focus);
        actions.insert(A11yAction::SetTextSelection);
        if !desc.read_only {
            actions.insert(A11yAction::SetValue);
            actions.insert(A11yAction::ReplaceSelectedText);
        }
    }
    let mut a11y = A11yNode::new(Role::MultilineTextInput, editor_label, desc.rect)
        .read_only(desc.read_only)
        .disabled(state.disabled)
        .with_focusable(!state.disabled)
        .with_actions(actions);

    // 仅截取视口内可见文本并约束至 2048 字节，避免大文件每帧整文档拼接。
    let mut bounded_value = String::new();
    for li in first_line..end_line {
        let line_opt = if let Some(wv) = wrap_view {
            li.checked_sub(wv.first_vrow)
                .and_then(|o| wv.visible_sublines.get(o).copied())
        } else {
            line_lookup(li)
        };
        let Some(line) = line_opt else {
            break;
        };
        if !bounded_value.is_empty() {
            if bounded_value.len() >= CODE_EDITOR_A11Y_MAX_BYTES {
                break;
            }
            bounded_value.push('\n');
        }
        let remaining = CODE_EDITOR_A11Y_MAX_BYTES.saturating_sub(bounded_value.len());
        if remaining == 0 {
            break;
        }
        if line.len() <= remaining {
            bounded_value.push_str(line);
        } else {
            let mut cut = remaining;
            while cut > 0 && !line.is_char_boundary(cut) {
                cut -= 1;
            }
            bounded_value.push_str(line.get(..cut).unwrap_or(""));
            break;
        }
    }
    if !bounded_value.is_empty() {
        a11y.value = bounded_value;
    }

    let text_input_mode = if !state.disabled && !desc.read_only {
        let clip_max_x = (text_clip_right - 2.0).max(text_clip_left);
        let clamped_caret_x = if caret_x.is_finite() {
            caret_x.clamp(text_clip_left, clip_max_x)
        } else {
            text_clip_left
        };
        let clip_min_y = desc.rect.origin.y;
        let clamped_caret_h = line_h.min(desc.rect.height().max(1.0)).max(1.0);
        let clip_max_y = (desc.rect.max().y - clamped_caret_h).max(clip_min_y);
        let clamped_cursor_y = if cursor_line_y.is_finite() {
            cursor_line_y.clamp(clip_min_y, clip_max_y)
        } else {
            clip_min_y
        };
        unbound_input::TextInputMode::active_with_cursor_area(
            true,
            [clamped_caret_x, clamped_cursor_y, 2.0, clamped_caret_h],
        )
    } else {
        unbound_input::TextInputMode::None
    };

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        text_input_mode,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_text_input(text_input_mode)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::TEXT_INPUT),
        );
    }
    out
}

/// 发射带多色语法字形与片段装饰的代码编辑器（严格维持所有 24 种 [`ControlState`] 组合下恒定图元数）。
#[must_use]
pub fn emit_code_editor_colored(
    node: u64,
    desc: &CodeEditorDesc,
    state: ControlState,
    colored_glyphs: &[ColoredGlyphQuad],
    decorations: &[SpanDecoration],
) -> WidgetOutput {
    let viewport = Rect::new(
        desc.rect.origin.x + EDITOR_BORDER,
        desc.rect.origin.y + EDITOR_BORDER,
        (desc.rect.size.x - EDITOR_BORDER * 2.0).max(0.0),
        (desc.rect.size.y - EDITOR_BORDER * 2.0).max(0.0),
    );
    let clip_node = GpuClipNode::from_aabb([
        viewport.origin.x,
        viewport.origin.y,
        viewport.max().x,
        viewport.max().y,
    ]);
    let mut output = render_code_editor_chrome(
        node,
        desc,
        state,
        true,
        decorations.len() + colored_glyphs.len(),
        |idx| desc.lines.get(idx).map(String::as_str),
        |_| None,
        None,
    );
    output.clips.push(clip_node);
    let clip_idx = (output.clips.len() - 1) as u32;

    for dec in decorations {
        let color = if state.disabled {
            SpanColor::Token(Token::SURFACE_SUNKEN)
        } else {
            dec.color
        };
        let mut prim = surface_colored(dec.rect, 0.0, color, desc.z + 3);
        prim.clip_idx = clip_idx;
        output.primitives.push(prim);
    }

    for cg in colored_glyphs {
        let color = if state.disabled {
            SpanColor::Token(Token::TEXT_DISABLED)
        } else {
            cg.color
        };
        let start = output.primitives.len();
        glyphs_colored(
            &[cg.quad],
            color,
            cg.opacity,
            desc.z + 4,
            &mut output.primitives,
            &mut output.payloads,
        );
        for prim in &mut output.primitives[start..] {
            prim.clip_idx = clip_idx;
        }
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ergonomics::{UiWidget, WidgetInputEvent};
    use crate::rich_text_line::{ColoredGlyphQuad, SpanDecoration};
    use unbound_headless::{FrameBuilder, Harness, NodeKind};
    use unbound_input::{KeyChord, KeyName};
    use unbound_text::syntax::SyntaxToken as EngineSyntaxToken;

    #[test]
    fn code_editor_cursor_selection_find_undo_redo_and_read_only() {
        let mut ed =
            CodeEditorState::new("fn main() {\n    let x = foo(1);\n    let y = foo(2);\n}");

        // 括号匹配。
        ed.cursor_line = 0;
        ed.cursor_col = 10; // '{'
        assert_eq!(ed.find_matching_bracket(), Some((3, 0)));

        // 光标移动与选区复制。
        ed.cursor_line = 0;
        ed.cursor_col = 0;
        ed.move_right(true);
        ed.move_right(true);
        assert_eq!(ed.selected_text().as_deref(), Some("fn"));

        // 行内查找与循环跳转。
        assert_eq!(ed.find("foo"), 2);
        assert_eq!(ed.active_match, Some(0));
        assert_eq!(ed.selected_text().as_deref(), Some("foo"));
        assert_eq!(ed.find_next(), Some((2, 12, 15)));
        assert_eq!(ed.find_prev(), Some((1, 12, 15)));

        // 编辑、撤回与重做。
        assert!(ed.insert_text("bar"));
        assert!(ed.source.contains("bar(1)"));
        assert!(ed.undo());
        assert!(ed.source.contains("foo(1)"));
        assert!(ed.redo());
        assert!(ed.source.contains("bar(1)"));

        // 只读模式下允许导航和查找，但拒绝编辑与撤回。
        ed.set_read_only(true);
        assert!(!ed.insert_text("nope"));
        assert!(!ed.backspace());
        assert!(!ed.delete());
        assert!(!ed.undo());
        assert_eq!(ed.find("bar"), 1);
    }

    #[test]
    fn code_editor_highlight_cache_invalidates_on_edits() {
        let mut ed = CodeEditorState::new("fn main() {\n    let x = 1;\n    return x;\n}");
        let mut spans = Vec::new();
        ed.highlight_visible_line(2, &mut spans);
        assert!(
            spans
                .iter()
                .any(|s| s.token == EngineSyntaxToken::ControlFlow)
        );

        // 在第 1 行开头插入未闭合块注释，第 2 行应立即重算为注释。
        ed.cursor_line = 1;
        ed.cursor_col = 0;
        assert!(ed.insert_text("/* "));
        ed.highlight_visible_line(2, &mut spans);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].token, EngineSyntaxToken::Comment);

        // 撤销后第 2 行恢复控制流关键字。
        assert!(ed.undo());
        ed.highlight_visible_line(2, &mut spans);
        assert!(
            spans
                .iter()
                .any(|s| s.token == EngineSyntaxToken::ControlFlow)
        );

        // set_text 切换源码后缓存同步失效。
        assert!(ed.set_text("/* block\nstill comment"));
        ed.highlight_visible_line(1, &mut spans);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].token, EngineSyntaxToken::Comment);
    }

    #[test]
    fn code_editor_headless_geometry() {
        let rect = Rect::new(20.0, 20.0, 480.0, 220.0);
        let ed = CodeEditorState::new("let alpha = 1;\nlet beta = 2;");
        let desc = ed.to_desc(rect);
        let out = emit_code_editor(1, &desc, ControlState::default(), &[]);
        assert_eq!(out.primitives.len(), 6);

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "CodeEditor",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }

    #[test]
    fn emit_code_editor_colored_preserves_stable_shape() {
        let desc =
            CodeEditorDesc::new(Rect::new(0.0, 0.0, 420.0, 180.0), 4, 1).with_language_tag("wgsl");
        assert_eq!(desc.language, SyntaxLanguage::Wgsl);

        let sample_glyphs = [ColoredGlyphQuad {
            quad: GlyphQuad {
                rect: Rect::new(48.0, 10.0, 8.0, 12.0),
                uv: [0.0, 0.0, 0.5, 0.5],
                layer: 0,
                phase: 0,
                color: false,
                msdf: false,
            },
            color: SpanColor::Token(Token::PRIMARY),
            opacity: 1.0,
        }];
        let sample_decs = [SpanDecoration {
            rect: Rect::new(48.0, 22.0, 16.0, 1.0),
            color: SpanColor::Token(Token::ACCENT),
        }];

        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let out = emit_code_editor_colored(
                            9,
                            &desc,
                            control,
                            &sample_glyphs,
                            &sample_decs,
                        );
                        assert_eq!(out.clips.len(), 1);
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn undo_stack_is_bounded_by_snapshot_count_and_bytes() {
        let mut state = CodeEditorState::new("seed");
        for i in 0..(CODE_EDITOR_MAX_UNDO_SNAPSHOTS + 40) {
            state.insert_text(&format!("x{i}"));
        }
        assert!(state.undo_stack.len() <= CODE_EDITOR_MAX_UNDO_SNAPSHOTS);
        let total_bytes: usize = state.undo_stack.iter().map(|s| s.source.len()).sum();
        assert!(total_bytes <= CODE_EDITOR_MAX_UNDO_TOTAL_BYTES);
    }

    #[test]
    fn cursor_navigation_clamps_out_of_bounds_line_without_panic() {
        let mut state = CodeEditorState::new("alpha\nbeta");
        state.cursor_line = 999;
        state.cursor_col = 0;
        state.move_left(false);
        assert!(state.cursor_line < 2);

        state.cursor_line = 999;
        state.cursor_col = 50;
        state.move_up(false);
        assert!(state.cursor_line < 2);

        state.cursor_line = 999;
        state.move_down(false);
    }

    #[test]
    fn emit_code_editor_handles_narrow_and_nan_scroll_without_panic() {
        let mut desc = CodeEditorDesc::new(Rect::new(0.0, 0.0, 8.0, 12.0), 1, 0);
        desc.scroll = Vec2::new(f32::NAN, 0.0);
        let out = emit_code_editor(77, &desc, ControlState::default(), &[]);
        assert!(!out.primitives.is_empty());
    }

    #[test]
    fn hit_test_line_col_handles_ascii_and_cjk_wide_chars() {
        let rect = Rect::new(10.0, 20.0, 480.0, 200.0);
        let state = CodeEditorState::new("hello world\n\u{4e2d}\u{6587}abc");
        let gutter_w = effective_gutter_width(rect.width(), state.line_count(), state.font_size);
        let text_x = rect.origin.x + gutter_w + CODE_EDITOR_TEXT_GAP_X;
        let col_w = monospace_col_advance(state.font_size);

        // 第 0 行 ASCII 字符命中。
        let (l0, c0) = state.hit_test_line_col(
            rect,
            Vec2::new(
                text_x + col_w * 3.1,
                rect.origin.y + CODE_EDITOR_PADDING_Y + 5.0,
            ),
        );
        assert_eq!((l0, c0), (0, 3));

        // 第 1 行 CJK 宽字符命中：每个中文占 2 列，第 2 个字符后位于 visual_col = 4。
        let y1 = rect.origin.y + CODE_EDITOR_PADDING_Y + state.line_height + 5.0;
        let (l1_a, c1_a) = state.hit_test_line_col(rect, Vec2::new(text_x + col_w * 0.4, y1));
        assert_eq!((l1_a, c1_a), (1, 0));
        let (l1_b, c1_b) = state.hit_test_line_col(rect, Vec2::new(text_x + col_w * 2.2, y1));
        assert_eq!((l1_b, c1_b), (1, 1));
        let (l1_c, c1_c) = state.hit_test_line_col(rect, Vec2::new(text_x + col_w * 4.2, y1));
        assert_eq!((l1_c, c1_c), (1, 2));
        let (l1_d, c1_d) = state.hit_test_line_col(rect, Vec2::new(text_x + col_w * 5.2, y1));
        assert_eq!((l1_d, c1_d), (1, 3));
    }

    #[test]
    fn hit_test_and_scroll_respect_custom_gutter_digits() {
        let rect = Rect::new(10.0, 20.0, 480.0, 200.0);
        let mut state = CodeEditorState::new("0123456789abcdef");
        let desc = CodeEditorDesc::new(rect, 1, 0)
            .with_start_line(10_000)
            .with_min_gutter_digits(6);
        let default_gutter =
            effective_gutter_width(rect.width(), state.line_count(), state.font_size);
        let custom_gutter = desc.effective_gutter_width(rect.width(), state.line_count());
        assert!(custom_gutter > default_gutter);

        let col_w = monospace_col_advance(state.font_size);
        let text_x = rect.origin.x + custom_gutter + CODE_EDITOR_TEXT_GAP_X;
        let click_pos = Vec2::new(
            text_x + col_w * 4.1,
            rect.origin.y + CODE_EDITOR_PADDING_Y + 5.0,
        );
        // 传入扩展后的行号槽宽度时，命中列应精确落在第 4 列，不发生左移偏差。
        assert_eq!(
            state.hit_test_line_col_with_gutter(rect, click_pos, custom_gutter),
            (0, 4)
        );
        // 默认 3 位槽宽的命中结果会因槽宽低估而偏右。
        assert!(state.hit_test_line_col(rect, click_pos).1 > 4);

        // 窄视口下，扩展槽宽压缩可见文本区，ensure_cursor_visible_with_gutter 应触发更大的水平滚动。
        let narrow = Rect::new(0.0, 0.0, 160.0, 120.0);
        let narrow_custom_gutter = desc.effective_gutter_width(narrow.width(), state.line_count());
        state.cursor_col = 14;
        state.scroll_x = 0.0;
        state.ensure_cursor_visible(narrow);
        let default_scroll = state.scroll_x;
        state.scroll_x = 0.0;
        state.ensure_cursor_visible_with_gutter(narrow, narrow_custom_gutter);
        assert!(state.scroll_x > default_scroll);
    }

    #[test]
    fn double_click_selects_word_and_triple_click_selects_line() {
        let mut state = CodeEditorState::new("let alpha_beta = 42;\nlet gamma = 7;");
        state.select_word_at(0, 6);
        assert_eq!(state.selected_text().as_deref(), Some("alpha_beta"));

        state.select_line(1);
        assert_eq!(state.selected_text().as_deref(), Some("let gamma = 7;"));

        state.select_all();
        assert_eq!(
            state.selected_text().as_deref(),
            Some("let alpha_beta = 42;\nlet gamma = 7;")
        );
    }

    #[test]
    fn find_matching_bracket_handles_utf8_char_columns() {
        let mut state = CodeEditorState::new("let msg = \"\u{4f60}\u{597d}\"; call(1 + 2)");
        // 计算 `'('` 的字符列索引。
        let open_col = state.source.chars().position(|c| c == '(').unwrap();
        let close_col = state.source.chars().position(|c| c == ')').unwrap();
        state.cursor_line = 0;
        state.cursor_col = open_col;
        assert_eq!(state.find_matching_bracket(), Some((0, close_col)));

        state.cursor_col = close_col;
        assert_eq!(state.find_matching_bracket(), Some((0, open_col)));
    }

    #[test]
    fn multiline_selection_and_lines_beyond_16_do_not_wrap_around() {
        let lines: Vec<String> = (0..30)
            .map(|i| format!("let line_{i} = (1 + {i});"))
            .collect();
        let mut state = CodeEditorState::new(lines.join("\n"));
        let rect = Rect::new(0.0, 0.0, 500.0, 220.0);

        // 定位到第 20 行（> 16），滚动到第 18 行开始可见。
        state.cursor_line = 20;
        state.cursor_col = 15;
        state.scroll_y = 18.0 * state.line_height;
        state.selection = Some(((19, 4), (21, 8)));

        let desc = state.to_desc(rect);
        let out = emit_code_editor(2, &desc, ControlState::default(), &[]);
        // 6 个基础槽位 + 跨行选区的额外 2 条条带（共 3 行选区）。
        assert_eq!(out.primitives.len(), 8);

        // 当前行高亮（槽位 2）必须落在第 20 行对应 y = 6 + (20 - 18) * 20 = 46，绝非 `% 16` 回绕。
        let expected_y = CODE_EDITOR_PADDING_Y + (20.0 - 18.0) * state.line_height;
        assert!((out.primitives[2].local_pos[1] - expected_y).abs() < 0.01);

        // 确认无障碍节点文本有界（<= 2048 字节）。
        let a11y_val = &out.a11y.as_ref().unwrap().value;
        assert!(a11y_val.len() <= CODE_EDITOR_A11Y_MAX_BYTES);
        assert!(a11y_val.contains("line_20"));
        assert!(!a11y_val.contains("line_0 ="));
    }

    #[test]
    fn ui_widget_reduce_covers_pointer_drag_wheel_paging_ime_and_read_only() {
        let rect = Rect::new(0.0, 0.0, 500.0, 120.0);
        let lines: Vec<String> = (0..25).map(|i| format!("item_{i} = value_{i}")).collect();
        let desc = CodeEditorDesc::new(rect, lines.len(), 0).with_lines(lines);
        let mut state = desc.initial_state();
        let gutter_w = effective_gutter_width(rect.width(), state.line_count(), state.font_size);
        let text_x = rect.origin.x + gutter_w + CODE_EDITOR_TEXT_GAP_X;
        let col_w = monospace_col_advance(state.font_size);

        // 单击定位 + 拖拽选区。
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: Vec2::new(text_x + col_w * 2.0, CODE_EDITOR_PADDING_Y + 4.0),
                    click_count: 1,
                    shift: false,
                },
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert!(state.drag_selecting);
        let line_h = state.line_height;
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerDrag {
                    pos: Vec2::new(text_x + col_w * 6.0, CODE_EDITOR_PADDING_Y + line_h + 4.0),
                },
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert!(state.selection.is_some());
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &WidgetInputEvent::PointerUp {
                    button: unbound_input::PointerButton::Left,
                    pos: Vec2::new(text_x + col_w * 6.0, CODE_EDITOR_PADDING_Y + line_h),
                },
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert!(!state.drag_selecting);

        // 滚轮向下滚动与翻页。
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &WidgetInputEvent::Wheel {
                    delta: Vec2::new(0.0, -2.0),
                },
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert!(state.scroll_y > 0.0);
        let before_page = state.cursor_line;
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &WidgetInputEvent::KeyDown(KeyChord {
                    key: KeyName::Named("PageDown"),
                    ctrl: false,
                    shift: false,
                    alt: false,
                    meta: false,
                }),
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert!(state.cursor_line > before_page);

        // IME 预编辑、取消与提交闭环。
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &WidgetInputEvent::ImePreedit {
                    text: "zhong".to_owned(),
                    cursor: Some(5),
                },
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert_eq!(state.ime_preedit.as_deref(), Some("zhong"));
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &WidgetInputEvent::ImeCancel,
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert!(state.ime_preedit.is_none());
        assert!(
            desc.reduce(
                &mut state,
                rect,
                &WidgetInputEvent::ImeCommit("ok".to_owned()),
                &crate::WidgetReduceCtx::default()
            )
            .is_consumed()
        );
        assert!(state.source.contains("ok"));

        // 只读模式下拦截写入、删除与 IME 提交，但允许导航与选区。
        let ro_desc = desc.clone().with_read_only(true);
        ro_desc.sync_state(&mut state);
        let snapshot = state.source.clone();
        assert!(
            !ro_desc
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::TextInput("blocked".to_owned()),
                    &crate::WidgetReduceCtx::default()
                )
                .is_consumed()
        );
        assert!(
            !ro_desc
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::ImeCommit("blocked".to_owned()),
                    &crate::WidgetReduceCtx::default()
                )
                .is_consumed()
        );
        assert!(
            !ro_desc
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::KeyDown(KeyChord {
                        key: KeyName::Named("Backspace"),
                        ctrl: false,
                        shift: false,
                        alt: false,
                        meta: false,
                    }),
                    &crate::WidgetReduceCtx::default()
                )
                .is_consumed()
        );
        assert_eq!(state.source, snapshot);
        assert!(
            ro_desc
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::KeyDown(KeyChord {
                        key: KeyName::Named("ArrowRight"),
                        ctrl: false,
                        shift: false,
                        alt: false,
                        meta: false,
                    }),
                    &crate::WidgetReduceCtx::default()
                )
                .is_consumed()
        );
    }

    #[test]
    fn custom_highlight_provider_and_colored_glyphs_emit_distinct_tokens() {
        struct CustomHighlighter;
        impl CodeHighlighter for CustomHighlighter {
            fn highlight_line(&self, _line_index: usize, line: &str) -> Vec<CodeHighlightSpan> {
                if line.starts_with("fn ") {
                    vec![CodeHighlightSpan {
                        start_col: 0,
                        end_col: 2,
                        token: Token::PRIMARY,
                    }]
                } else {
                    Vec::new()
                }
            }
        }

        let provider = CodeHighlightProvider::new(CustomHighlighter);
        let cloned = provider.clone();
        assert_eq!(provider, cloned);
        let spans = provider.highlight_line(0, "fn demo() {}");
        assert_eq!(
            spans,
            vec![CodeHighlightSpan {
                start_col: 0,
                end_col: 2,
                token: Token::PRIMARY,
            }]
        );

        let rect = Rect::new(0.0, 0.0, 400.0, 160.0);
        let desc = CodeEditorDesc::new(rect, 1, 0)
            .with_lines(vec!["fn demo() {}".to_owned()])
            .with_highlighter(provider);
        let dummy_quad = GlyphQuad {
            rect: Rect::new(50.0, 10.0, 8.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let out = render_code_editor_with_colored_glyphs(
            9,
            &desc,
            ControlState::default(),
            &[
                (Token::TEXT_SECONDARY, vec![dummy_quad]),
                (Token::PRIMARY, vec![dummy_quad]),
            ],
            true,
        );
        // 6 个基础槽位 + 2 个不同 Token 的字形图元。
        assert_eq!(out.primitives.len(), 8);
        assert_eq!(
            out.primitives[6].fill_token_or_uv,
            u32::from(Token::TEXT_SECONDARY.raw())
        );
        assert_eq!(
            out.primitives[7].fill_token_or_uv,
            u32::from(Token::PRIMARY.raw())
        );
    }

    #[test]
    fn code_editor_read_only_hides_caret_current_line_and_bracket_highlights() {
        let mut desc = CodeEditorDesc::new(Rect::new(0.0, 0.0, 480.0, 200.0), 2, 0)
            .with_lines(vec!["fn main() {".to_owned(), "}".to_owned()])
            .with_cursor_col(10)
            .with_matching_bracket(Some((1, 0)));
        let focused = ControlState {
            focused: true,
            ..ControlState::default()
        };

        // 可编辑态应正常点亮当前行高亮（槽位 2）、括号高亮（槽位 4）与插入符（槽位 5）。
        let editable_out = emit_code_editor(41, &desc, focused, &[]);
        assert!(editable_out.primitives[2].opacity() > 0.5);
        assert!(editable_out.primitives[4].opacity() > 0.5);
        assert!(editable_out.primitives[5].opacity() > 0.5);

        // 只读态必须维持 7 槽位稳定形状，但隐藏当前行高亮、括号高亮与插入符（不透明度为 0）。
        desc.read_only = true;
        let ro_out = emit_code_editor(41, &desc, focused, &[]);
        assert_eq!(ro_out.primitives.len(), editable_out.primitives.len());
        assert_eq!(ro_out.primitives[2].opacity(), 0.0);
        assert_eq!(ro_out.primitives[4].opacity(), 0.0);
        assert_eq!(ro_out.primitives[5].opacity(), 0.0);
    }

    #[test]
    fn source_epoch_static_frame_zero_overwrite_revision_monotonic_and_atomic_reset() {
        let rect = Rect::new(0.0, 0.0, 480.0, 200.0);
        let doc1: Arc<str> = Arc::from("first line\nsecond line");
        let desc_epoch1 = CodeEditorDesc::new(rect, 2, 0)
            .with_source_epoch(1)
            .with_initial_source(Arc::clone(&doc1));
        let mut state = desc_epoch1.initial_state();
        assert_eq!(state.source, "first line\nsecond line");
        assert_eq!(state.revision, 0);

        // 编辑、撤销、重做均使 revision 严格单调递增。
        assert!(state.insert_text("PREFIX "));
        assert_eq!(state.revision, 1);
        assert!(state.backspace());
        assert_eq!(state.revision, 2);
        assert!(state.undo());
        assert_eq!(state.revision, 3);
        assert!(state.redo());
        assert_eq!(state.revision, 4);

        // 同 source_epoch 静帧同步（即使切换 read_only）绝不覆写 state.source 或重置 revision。
        state.selection = Some(((0, 0), (0, 5)));
        state.set_ime_preedit("ni", Some((2, 2)));
        let edited_snapshot = state.source.clone();
        let desc_epoch1_ro = desc_epoch1.clone().with_read_only(true);
        desc_epoch1_ro.sync_state(&mut state);
        assert_eq!(state.source, edited_snapshot);
        assert_eq!(state.revision, 4);
        assert_eq!(state.selection, Some(((0, 0), (0, 5))));
        assert_eq!(state.ime_preedit.as_deref(), Some("ni"));

        // 切换 source_epoch 时原子重置缓冲、revision、撤销/重做栈、选区与 IME 状态。
        let doc2: Arc<str> = Arc::from("brand new document");
        let desc_epoch2 = CodeEditorDesc::new(rect, 1, 0)
            .with_source_epoch(2)
            .with_initial_source(doc2);
        desc_epoch2.sync_state(&mut state);
        assert_eq!(state.source, "brand new document");
        assert_eq!(state.revision, 0);
        assert!(state.selection.is_none());
        assert!(state.ime_preedit.is_none());
        assert!(state.ime_cursor.is_none());
        assert!(!state.undo());
        assert!(!state.redo());
    }

    #[test]
    fn stateless_width_and_max_cols_helpers_match_code_editor_desc() {
        let cases = [
            (180.0_f32, 1usize, 13.0_f32, 1.0_f32),
            (320.0, 250, 14.0, 1.25),
            (640.0, 12_345, 16.0, 2.0),
            (40.0, 5, 13.0, 1.0),
            (0.0, 10, 13.0, 1.0),
            (-50.0, 10, 13.0, 1.0),
            (f32::NAN, 10, 13.0, 1.0),
        ];
        for (rect_w, total_lines, font_size, zoom) in cases {
            let desc =
                CodeEditorDesc::new(Rect::new(0.0, 0.0, rect_w.max(0.0), 120.0), total_lines, 0)
                    .with_font_size(font_size)
                    .with_zoom(zoom);
            let digits = desc.gutter_digits(total_lines);
            let view_w = compute_code_editor_text_view_width(rect_w, digits, font_size, zoom);
            if rect_w.is_finite() && rect_w > 0.0 {
                let expected_view_w = (rect_w
                    - desc.effective_gutter_width(rect_w, total_lines)
                    - desc.effective_text_gap_x()
                    - desc.effective_clip_inset())
                .max(0.0);
                assert!((view_w - expected_view_w).abs() < 1e-4);
            } else {
                assert_eq!(view_w, 0.0);
            }
            assert_eq!(
                compute_code_editor_wrap_max_cols(rect_w, digits, font_size, zoom),
                desc.effective_wrap_max_cols(rect_w, total_lines)
            );
        }
    }

    #[test]
    fn soft_wrap_incremental_updates_keep_cache_synced_across_single_and_multiline_edits() {
        for strategy in [SoftWrapStrategy::Grapheme, SoftWrapStrategy::Word] {
            let mut state =
                CodeEditorState::new("abcdefghij 0123456789\nsecond_line here\nthird_line");
            state.set_wrap_strategy(strategy);
            let max_cols = 8usize;
            let _ = state.ensure_wrap_layout(max_cols, strategy);
            let baseline_builds = state.wrap_layout_build_count();
            assert_eq!(baseline_builds, 1);

            let assert_synced = |st: &CodeEditorState, label: &str| {
                let cached = st
                    .cached_wrap_layout()
                    .unwrap_or_else(|| panic!("{label}: wrap_layout cache must remain synced"));
                assert_eq!(
                    st.wrap_layout_revision, st.revision,
                    "{label}: wrap_layout_revision must match state.revision"
                );
                assert_eq!(
                    cached.strategy(),
                    strategy,
                    "{label}: wrap_layout strategy must remain synced"
                );
                assert_eq!(
                    st.wrap_layout_build_count(),
                    baseline_builds,
                    "{label}: must not trigger full rebuild"
                );
                let reference = SoftWrapLayout::new(&st.source, max_cols, strategy);
                assert_eq!(
                    cached, &reference,
                    "{label}: incremental wrap layout must match full rebuild"
                );
            };

            // 单行插入
            state.move_cursor_to(0, 5, false);
            assert!(state.insert_text("XYZ"));
            assert_synced(&state, "single-line insert");

            // 单行退格
            assert!(state.backspace());
            assert_synced(&state, "single-line backspace");

            // 单行前向删除 (delete / delete_forward)
            assert!(state.delete());
            assert_synced(&state, "single-line delete");
            assert!(state.delete_forward());
            assert_synced(&state, "single-line delete_forward");

            // 跨行插入（拆分为 3 行）
            assert!(state.insert_text("lineA\nlineB_long_text_012345\nlineC"));
            assert_synced(&state, "multiline insert");

            // 行首退格合并相邻两行
            state.move_cursor_to(1, 0, false);
            assert!(state.backspace());
            assert_synced(&state, "newline backspace merge");

            // 行尾前向删除合并相邻两行
            let line0_len = state.line_str(0).map_or(0, |l| l.chars().count());
            state.move_cursor_to(0, line0_len, false);
            assert!(state.delete());
            assert_synced(&state, "newline delete merge");

            // 跨行选区替换（插入多行）
            state.selection = Some(((0, 2), (2, 3)));
            assert!(state.insert_text("repl1\nrepl2"));
            assert_synced(&state, "multiline selection replace");

            // 跨行选区退格删除
            state.selection = Some(((0, 1), (1, 2)));
            assert!(state.backspace());
            assert_synced(&state, "multiline selection backspace");
        }
    }

    #[test]
    fn code_editor_exposes_multiline_text_input_and_editing_actions() {
        let mut desc = CodeEditorDesc::new(Rect::new(0.0, 0.0, 400.0, 200.0), 1, 0);
        desc.label = "Main editor".to_owned();
        let out = emit_code_editor(77, &desc, ControlState::default(), &[]);
        let a11y = out.a11y.expect("code editor a11y");
        assert_eq!(a11y.role, Role::MultilineTextInput);
        assert_eq!(a11y.label, "Main editor");
        assert!(a11y.focusable);
        assert!(a11y.actions.contains(A11yAction::SetValue));
        assert!(a11y.actions.contains(A11yAction::Focus));
        assert!(a11y.actions.contains(A11yAction::SetTextSelection));
        assert!(a11y.actions.contains(A11yAction::ReplaceSelectedText));
    }

    #[test]
    fn save_point_tracks_dirty_across_undo_redo_and_fork_invalidation() {
        let mut ed = CodeEditorState::new("hello");
        assert!(!ed.is_dirty());
        assert_eq!(ed.content_generation(), 0);
        assert_eq!(ed.save_point_generation(), Some(0));

        // 连续编辑两次 -> dirty 为 true。
        ed.move_line_end(false);
        assert!(ed.insert_text(" world"));
        assert!(ed.is_dirty());
        let gen_after_edit1 = ed.content_generation();
        assert!(ed.insert_text("!"));
        assert!(ed.is_dirty());
        assert_ne!(ed.content_generation(), gen_after_edit1);

        // 多次撤销回到初始保存点 -> 自动归零 dirty。
        assert!(ed.undo());
        assert!(ed.is_dirty());
        assert!(ed.undo());
        assert!(!ed.is_dirty());
        assert_eq!(ed.source, "hello");

        // 重做到中间态并显式标记保存点 -> dirty 归零。
        assert!(ed.redo());
        assert!(ed.is_dirty());
        ed.mark_saved();
        assert!(!ed.is_dirty());
        assert_eq!(ed.save_point_generation(), Some(gen_after_edit1));

        // 继续编辑后撤销回保存点 -> dirty 归零；再撤销越过保存点 -> dirty 重新为 true；重做回保存点 -> dirty 再次归零。
        assert!(ed.insert_text("?"));
        assert!(ed.is_dirty());
        assert!(ed.undo());
        assert!(!ed.is_dirty());
        assert!(ed.undo());
        assert!(ed.is_dirty());
        assert!(ed.redo());
        assert!(!ed.is_dirty());
        assert_eq!(ed.source, "hello world");

        // 撤销越过保存点（此时保存点位于 redo_stack）后产生新编辑分叉 -> 覆盖保存点并永久保持 dirty = true。
        assert!(ed.undo());
        assert!(ed.is_dirty());
        assert!(ed.insert_text(" rust"));
        assert!(ed.is_dirty());
        assert_eq!(ed.save_point_generation(), None);

        // 分叉后无论继续撤销回初始状态或重做，均保持 dirty = true，直到重新 mark_saved()。
        assert!(ed.undo());
        assert!(ed.is_dirty());
        assert!(!ed.undo());
        assert!(ed.is_dirty());
        assert!(ed.redo());
        assert!(ed.is_dirty());

        ed.mark_saved();
        assert!(!ed.is_dirty());
        assert_eq!(ed.save_point_generation(), Some(ed.content_generation()));

        // 文档代际切换时重置保存点为洁净态。
        ed.reset_for_source_epoch(
            2,
            "fresh".to_owned(),
            0,
            0,
            None,
            Vec::new(),
            None,
            Vec2::ZERO,
        );
        assert!(!ed.is_dirty());
        assert_eq!(ed.content_generation(), 0);
        assert_eq!(ed.save_point_generation(), Some(0));
    }

    #[test]
    fn save_point_invalidated_when_undo_stack_evicts_saved_snapshot() {
        let mut ed = CodeEditorState::new("seed");
        assert!(!ed.is_dirty());
        for i in 0..=CODE_EDITOR_MAX_UNDO_SNAPSHOTS {
            assert!(ed.insert_text(&format!("_{i}")));
        }
        assert!(ed.is_dirty());
        assert_eq!(ed.save_point_generation(), None);

        // 撤销完所有剩余快照，因初始保存点已被容量裁剪，仍保持 dirty = true。
        while ed.undo() {
            assert!(ed.is_dirty());
        }
        assert!(ed.is_dirty());
    }

    #[test]
    fn read_only_dynamic_toggle_preserves_scroll_cursor_selection_and_save_point() {
        let rect = Rect::new(0.0, 0.0, 480.0, 160.0);
        let lines: Vec<String> = (0..40)
            .map(|i| format!("let line_{i:02} = compute_value({i});"))
            .collect();
        let source_arc: Arc<str> = Arc::from(lines.join("\n"));

        // 1. source_epoch 路径：同一 WidgetKey 状态在 read_only true <-> false 动态切换，滚动/光标/选区/脏态完全连续。
        let desc_ro = CodeEditorDesc::new(rect, lines.len(), 0)
            .with_source_epoch(1)
            .with_initial_source(Arc::clone(&source_arc))
            .with_read_only(true);
        let mut state = desc_ro.initial_state();
        assert!(state.read_only);
        assert!(!state.is_dirty());

        state.scroll_y = 180.0;
        state.scroll_x = 42.0;
        state.cursor_line = 12;
        state.cursor_col = 8;
        state.selection = Some(((11, 4), (12, 8)));

        let desc_rw = desc_ro.clone().with_read_only(false);
        desc_rw.sync_state(&mut state);
        assert!(!state.read_only);
        assert_eq!(state.scroll_y, 180.0);
        assert_eq!(state.scroll_x, 42.0);
        assert_eq!((state.cursor_line, state.cursor_col), (12, 8));
        assert_eq!(state.selection, Some(((11, 4), (12, 8))));
        assert!(!state.is_dirty());

        // 切到可编辑态后立即输入替换选区，随后切回只读态：缓冲修改、滚动与新选区全部连续保留。
        assert!(
            desc_rw
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::TextInput("EDITED".to_owned()),
                    &crate::WidgetReduceCtx::default(),
                )
                .is_consumed()
        );
        assert!(state.is_dirty());
        let edited_source = state.source.clone();
        state.scroll_y = 210.0;
        state.scroll_x = 24.0;
        state.selection = Some(((11, 4), (11, 10)));
        let edited_cursor = (state.cursor_line, state.cursor_col);

        desc_ro.sync_state(&mut state);
        assert!(state.read_only);
        assert_eq!(state.source, edited_source);
        assert_eq!(state.scroll_y, 210.0);
        assert_eq!(state.scroll_x, 24.0);
        assert_eq!((state.cursor_line, state.cursor_col), edited_cursor);
        assert_eq!(state.selection, Some(((11, 4), (11, 10))));
        assert!(state.is_dirty());

        // 只读态拒绝写入，切回可编辑态后撤销可回到初始保存点归零 dirty。
        assert!(
            !desc_ro
                .reduce(
                    &mut state,
                    rect,
                    &WidgetInputEvent::TextInput("BLOCKED".to_owned()),
                    &crate::WidgetReduceCtx::default(),
                )
                .is_consumed()
        );
        desc_rw.sync_state(&mut state);
        assert!(!state.read_only);
        assert_eq!(state.scroll_y, 210.0);
        assert_eq!(state.scroll_x, 24.0);
        assert!(state.undo());
        assert!(!state.is_dirty());

        // 2. 非 epoch with_lines 路径：编辑后切回只读态同样不覆写源码、不跳变滚动/光标/选区。
        let legacy_rw = CodeEditorDesc::new(rect, lines.len(), 0)
            .with_lines(lines.clone())
            .with_read_only(false);
        let mut legacy_state = legacy_rw.initial_state();
        legacy_state.scroll_y = 96.0;
        legacy_state.scroll_x = 18.0;
        legacy_state.move_cursor_to(3, 4, false);
        assert!(legacy_state.insert_text("PATCH"));
        legacy_state.selection = Some(((3, 4), (3, 9)));
        let legacy_snapshot = legacy_state.source.clone();

        let legacy_ro = legacy_rw.clone().with_read_only(true);
        legacy_ro.sync_state(&mut legacy_state);
        assert!(legacy_state.read_only);
        assert_eq!(legacy_state.source, legacy_snapshot);
        assert_eq!(legacy_state.scroll_y, 96.0);
        assert_eq!(legacy_state.scroll_x, 18.0);
        assert_eq!((legacy_state.cursor_line, legacy_state.cursor_col), (3, 9));
        assert_eq!(legacy_state.selection, Some(((3, 4), (3, 9))));
        assert!(legacy_state.is_dirty());
    }
}
