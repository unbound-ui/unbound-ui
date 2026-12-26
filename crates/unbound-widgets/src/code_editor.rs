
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

const EDITOR_RADIUS: f32 = 4.0;
const EDITOR_BORDER: f32 = 1.0;
pub const CODE_EDITOR_DEFAULT_FONT_SIZE: f32 = 13.0;
pub(crate) const CODE_EDITOR_PADDING_Y: f32 = 6.0;
pub(crate) const CODE_EDITOR_TEXT_GAP_X: f32 = 10.0;
pub(crate) const CODE_EDITOR_TAB_WIDTH: usize = 4;
const CODE_EDITOR_A11Y_MAX_BYTES: usize = 2048;

pub const CODE_EDITOR_MAX_UNDO_SNAPSHOTS: usize = 128;
pub const CODE_EDITOR_MAX_UNDO_TOTAL_BYTES: usize = 16 * 1024 * 1024;

#[must_use]
pub fn monospace_col_advance(font_size: f32) -> f32 {
    let fs = if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        CODE_EDITOR_DEFAULT_FONT_SIZE
    };
    (fs * 0.6).max(4.0)
}

#[must_use]
pub fn gutter_width_for_digits_zoomed(digits: usize, font_size: f32, zoom: f32) -> f32 {
    let z = sanitize_widget_zoom(zoom);
    let col_w = monospace_col_advance(font_size);
    (digits.max(1) as f32 * col_w + 16.0 * z).max(32.0 * z)
}

#[must_use]
pub fn gutter_width_for_digits(digits: usize, font_size: f32) -> f32 {
    gutter_width_for_digits_zoomed(digits, font_size, 1.0)
}

#[must_use]
pub fn gutter_width_for_lines(line_count: usize, font_size: f32) -> f32 {
    let digits = (line_count.max(1).ilog10() as usize + 1).max(3);
    gutter_width_for_digits(digits, font_size)
}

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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CodeHighlightSpan {
    pub start_col: usize,
    pub end_col: usize,
    pub token: Token,
}

pub trait CodeHighlighter: Send + Sync + 'static {
    fn highlight_line(&self, line_index: usize, line: &str) -> Vec<CodeHighlightSpan>;
}

#[derive(Clone)]
pub struct CodeHighlightProvider {
    inner: Arc<dyn CodeHighlighter>,
}

impl CodeHighlightProvider {
    #[must_use]
    pub fn new<H: CodeHighlighter>(highlighter: H) -> Self {
        Self {
            inner: Arc::new(highlighter),
        }
    }

    #[must_use]
    pub fn from_arc(inner: Arc<dyn CodeHighlighter>) -> Self {
        Self { inner }
    }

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageHighlighter {
    language: CodeLanguage,
    line_in_block_comment: Vec<bool>,
}

impl LanguageHighlighter {
    #[must_use]
    pub fn new(language: CodeLanguage) -> Self {
        Self {
            language,
            line_in_block_comment: Vec::new(),
        }
    }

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
    content_generation: u64,
}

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

#[derive(Clone, Debug)]
pub struct CodeEditorState {
    pub source: String,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub selection: Option<((usize, usize), (usize, usize))>,
    pub read_only: bool,
    pub search_query: String,
    pub search_matches: Vec<(usize, usize, usize)>,
    pub active_match: Option<usize>,
    pub highlight_cache: SyntaxHighlightCache,
    pub ime_preedit: Option<String>,
    pub ime_cursor: Option<(usize, usize)>,
    pub scroll_y: f32,
    pub scroll_x: f32,
    pub drag_selecting: bool,
    pub line_height: f32,
    pub font_size: f32,
    pub zoom: f32,
    pub drag_anchor: Option<(usize, usize)>,
    pub revision: u64,
    pub preferred_visual_col: Option<usize>,
    pub(crate) synced_source_epoch: Option<u64>,
    pub(crate) cursor_wrap_end: bool,
    pub(crate) wrap_strategy: SoftWrapStrategy,
    pub(crate) wrap_layout: Option<SoftWrapLayout>,
    pub(crate) wrap_layout_revision: u64,
    pub(crate) wrap_layout_max_cols: usize,
    pub(crate) wrap_layout_strategy: SoftWrapStrategy,
    pub(crate) wrap_layout_build_count: u64,
    pub(crate) emit_wrap_cache: WrapRenderCache,
    content_generation: u64,
    next_content_generation: u64,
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
    #[must_use]
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            ..Self::default()
        }
    }

    pub fn set_language(&mut self, language: SyntaxLanguage) {
        self.highlight_cache.set_language(language);
    }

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

    pub(crate) fn invalidate_wrap_layout(&mut self) {
        self.wrap_layout = None;
        self.wrap_layout_max_cols = 0;
        self.wrap_layout_revision = 0;
        self.emit_wrap_cache.invalidate();
    }

    #[must_use]
    pub const fn wrap_strategy(&self) -> SoftWrapStrategy {
        self.wrap_strategy
    }

    pub fn set_wrap_strategy(&mut self, strategy: SoftWrapStrategy) {
        self.wrap_strategy = strategy;
    }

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

    #[must_use]
    pub fn cached_wrap_layout(&self) -> Option<&SoftWrapLayout> {
        if self.wrap_layout_revision == self.revision {
            self.wrap_layout.as_ref()
        } else {
            None
        }
    }

    #[must_use]
    pub fn wrap_layout_build_count(&self) -> u64 {
        self.wrap_layout_build_count
            .saturating_add(self.emit_wrap_cache.lock_inner().build_count)
    }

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

    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    pub fn mark_saved(&mut self) {
        self.saved_generation = Some(self.content_generation);
    }

    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        match self.saved_generation {
            Some(saved) => self.content_generation != saved,
            None => true,
        }
    }

    #[must_use]
    pub const fn content_generation(&self) -> u64 {
        self.content_generation
    }

    #[must_use]
    pub const fn save_point_generation(&self) -> Option<u64> {
        self.saved_generation
    }

    pub(crate) fn reset_save_point_clean(&mut self) {
        self.content_generation = 0;
        self.next_content_generation = 1;
        self.saved_generation = Some(0);
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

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

    #[must_use]
    pub fn line_str(&self, line: usize) -> Option<&str> {
        if self.source.is_empty() {
            (line == 0).then_some("")
        } else {
            self.source.split('\n').nth(line)
        }
    }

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

    pub fn move_left(&mut self, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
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

    pub fn move_down(&mut self, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        let next_line = self.cursor_line.saturating_add(1);
        if let Some(len) = self.line_str(next_line).map(Self::line_char_len) {
            self.cursor_line = next_line;
            self.cursor_col = self.cursor_col.min(len);
        }
        self.update_selection(prev, extend_selection);
    }

    pub fn move_line_start(&mut self, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        self.cursor_col = 0;
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.update_selection(prev, extend_selection);
    }

    pub fn move_line_end(&mut self, extend_selection: bool) {
        let prev = (self.cursor_line, self.cursor_col);
        self.cursor_col = self
            .line_str(self.cursor_line)
            .map_or(0, Self::line_char_len);
        self.preferred_visual_col = None;
        self.cursor_wrap_end = false;
        self.update_selection(prev, extend_selection);
    }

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

    pub fn cut_selected_text(&mut self) -> Option<String> {
        if self.read_only {
            return None;
        }
        let text = self.selected_text()?;
        let _ = self.backspace();
        Some(text)
    }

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

    pub fn delete_forward(&mut self) -> bool {
        self.delete()
    }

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

    pub fn cancel_ime(&mut self) -> bool {
        self.ime_preedit.take().is_some() | self.ime_cursor.take().is_some()
    }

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

    pub fn highlight_visible_line(&mut self, line_idx: usize, out: &mut Vec<SyntaxSpan>) {
        let lines: Vec<String> = self
            .split_lines()
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
        self.highlight_cache
            .highlight_visible_line(&lines, line_idx, out);
    }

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

#[derive(Clone, Debug, PartialEq)]
pub struct CodeEditorDesc {
    pub rect: Rect,
    pub line_count: usize,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub lines: Vec<String>,
    pub language: SyntaxLanguage,
    pub selection: Option<(usize, usize)>,
    pub selection_range: Option<((usize, usize), (usize, usize))>,
    pub matching_bracket: Option<(usize, usize)>,
    pub read_only: bool,
    pub wrap_mode: SoftWrapMode,
    pub source_epoch: u64,
    pub initial_source: Option<Arc<str>>,
    pub search_match_count: usize,
    pub search_matches: Vec<(usize, usize, usize)>,
    pub active_match: Option<usize>,
    pub(crate) search_matches_explicit: bool,
    pub ime_preedit: Option<String>,
    pub ime_cursor: Option<(usize, usize)>,
    pub font_size: f32,
    pub line_height: f32,
    pub zoom: f32,
    line_height_explicit: bool,
    pub highlight_lines: Vec<usize>,
    pub highlighter: Option<CodeHighlightProvider>,
    pub prehighlighted_spans: Option<Vec<Vec<CodeHighlightSpan>>>,
    pub scroll: Vec2,
    pub start_line: usize,
    pub line_numbers: Option<Vec<Option<usize>>>,
    pub min_gutter_digits: usize,
    pub label: String,
    pub z: u16,
}

impl CodeEditorDesc {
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

    #[must_use]
    pub fn with_language(mut self, language: impl Into<SyntaxLanguage>) -> Self {
        self.language = language.into();
        self
    }

    #[must_use]
    pub fn with_language_tag(mut self, tag: &str) -> Self {
        self.language = SyntaxLanguage::from_tag(tag);
        self
    }

    #[must_use]
    pub fn with_lines(mut self, lines: Vec<String>) -> Self {
        self.line_count = lines.len().max(1);
        self.lines = lines;
        self
    }

    #[must_use]
    pub fn with_cursor_col(mut self, col: usize) -> Self {
        self.cursor_col = col;
        self
    }

    #[must_use]
    pub fn with_selection(mut self, selection: Option<(usize, usize)>) -> Self {
        self.selection = selection;
        self
    }

    #[must_use]
    pub fn with_selection_range(
        mut self,
        selection_range: Option<((usize, usize), (usize, usize))>,
    ) -> Self {
        self.selection_range = selection_range;
        self
    }

    #[must_use]
    pub fn with_matching_bracket(mut self, bracket: Option<(usize, usize)>) -> Self {
        self.matching_bracket = bracket;
        self
    }

    #[must_use]
    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    #[must_use]
    pub fn with_wrap_mode(mut self, wrap_mode: SoftWrapMode) -> Self {
        self.wrap_mode = wrap_mode;
        self
    }

    #[must_use]
    pub fn with_source_epoch(mut self, source_epoch: u64) -> Self {
        self.source_epoch = source_epoch;
        self
    }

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

    #[must_use]
    pub fn with_active_match(mut self, active_match: Option<usize>) -> Self {
        self.active_match = active_match;
        self
    }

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

    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        if !self.line_height_explicit && font_size.is_finite() && font_size > 0.0 {
            self.line_height = font_size * (CODE_LINE_HEIGHT / CODE_EDITOR_DEFAULT_FONT_SIZE);
        }
        self
    }

    #[must_use]
    pub fn with_line_height(mut self, line_height: f32) -> Self {
        self.line_height = line_height;
        self.line_height_explicit = true;
        self
    }

    #[must_use]
    pub fn with_zoom(mut self, zoom: f32) -> Self {
        self.zoom = sanitize_widget_zoom(zoom);
        self
    }

    #[must_use]
    pub fn effective_zoom(&self) -> f32 {
        sanitize_widget_zoom(self.zoom)
    }

    #[must_use]
    pub fn effective_font_size(&self) -> f32 {
        let base = if self.font_size.is_finite() && self.font_size > 0.0 {
            self.font_size
        } else {
            CODE_EDITOR_DEFAULT_FONT_SIZE
        };
        base * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_line_height_unclamped(&self) -> f32 {
        let base = if self.line_height.is_finite() && self.line_height > 0.0 {
            self.line_height
        } else {
            CODE_LINE_HEIGHT
        };
        base * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_line_height_for_rect(&self, rect_height: f32) -> f32 {
        effective_line_height(self.effective_line_height_unclamped(), rect_height)
    }

    #[must_use]
    pub fn effective_padding_y(&self) -> f32 {
        CODE_EDITOR_PADDING_Y * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_text_gap_x(&self) -> f32 {
        CODE_EDITOR_TEXT_GAP_X * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_border_radius(&self) -> f32 {
        EDITOR_RADIUS * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_line_number_font_size(&self) -> f32 {
        let z = self.effective_zoom();
        (self.effective_font_size() - 1.0 * z).max(5.0)
    }

    #[must_use]
    pub fn effective_clip_inset(&self) -> f32 {
        4.0 * self.effective_zoom()
    }

    #[must_use]
    pub fn with_highlight_lines(mut self, highlight_lines: Vec<usize>) -> Self {
        self.highlight_lines = highlight_lines;
        self
    }

    #[must_use]
    pub fn with_highlighter(mut self, highlighter: CodeHighlightProvider) -> Self {
        self.highlighter = Some(highlighter);
        self
    }

    #[must_use]
    pub fn with_prehighlighted_spans(mut self, spans: Vec<Vec<CodeHighlightSpan>>) -> Self {
        self.prehighlighted_spans = Some(spans);
        self
    }

    #[must_use]
    pub(crate) fn uses_read_only_prehighlighted_slice(&self) -> bool {
        self.read_only && self.prehighlighted_spans.is_some() && !self.lines.is_empty()
    }

    #[must_use]
    pub fn with_scroll(mut self, scroll: Vec2) -> Self {
        self.scroll = scroll;
        self
    }

    #[must_use]
    pub fn with_start_line(mut self, start_line: usize) -> Self {
        self.start_line = start_line.max(1);
        self
    }

    #[must_use]
    pub fn with_line_numbers(mut self, line_numbers: Vec<Option<usize>>) -> Self {
        self.line_numbers = Some(line_numbers);
        self
    }

    #[must_use]
    pub fn with_min_gutter_digits(mut self, min_gutter_digits: usize) -> Self {
        self.min_gutter_digits = min_gutter_digits.max(1);
        self
    }

    #[must_use]
    pub fn display_line_number(&self, line_idx: usize) -> Option<usize> {
        if let Some(numbers) = &self.line_numbers {
            numbers.get(line_idx).copied().flatten()
        } else {
            Some(self.start_line.max(1).saturating_add(line_idx))
        }
    }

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

    #[must_use]
    pub const fn shows_horizontal_scrollbar(&self) -> bool {
        !self.wrap_mode.is_enabled()
    }

    #[must_use]
    pub fn effective_wrap_max_cols(&self, rect_width: f32, total_lines: usize) -> usize {
        compute_code_editor_wrap_max_cols(
            rect_width,
            self.gutter_digits(total_lines),
            self.font_size,
            self.zoom,
        )
    }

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

#[derive(Clone, Debug)]
pub(crate) struct ShapedLineLayout {
    pub char_x: Vec<f32>,
    pub col_advance: f32,
    pub ime_x: Option<(f32, f32, f32)>,
}

impl ShapedLineLayout {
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

#[must_use]
pub fn emit_code_editor(
    node: u64,
    desc: &CodeEditorDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    render_code_editor_with_blink(node, desc, state, label_glyphs, true)
}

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

pub(crate) struct SoftWrapImeOverride {
    pub cursor_line: usize,
    pub cursor_line_vstart: usize,
    pub virtual_sub_count: usize,
    pub row_delta: isize,
    pub caret_vrow: usize,
    pub caret_local_col: usize,
    pub underline_segments: Vec<(usize, usize, usize)>,
}

impl SoftWrapImeOverride {
    #[inline]
    pub(crate) fn shift_vrow(&self, logical_line: usize, base_vrow: usize) -> usize {
        if logical_line > self.cursor_line {
            base_vrow.saturating_add_signed(self.row_delta)
        } else {
            base_vrow
        }
    }
}

pub(crate) struct SoftWrapRenderView<'a> {
    pub layout: &'a SoftWrapLayout,
    pub first_vrow: usize,
    pub end_vrow: usize,
    pub cursor_wrap_end: bool,
    pub visible_sublines: &'a [&'a str],
    pub shaped_sublines: &'a [Option<ShapedLineLayout>],
    pub ime_override: Option<&'a SoftWrapImeOverride>,
}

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
    let cur_line_alpha = if cursor_visible && !desc.read_only {
        1.0
    } else {
        0.0
    };
    cur_line_prim.z_and_opacity =
        unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(desc.z + 1, cur_line_alpha);
    primitives.push(cur_line_prim);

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

    for &extra_rect in sel_strips.iter().skip(1) {
        primitives.push(surface(extra_rect, 2.0, Token::SELECTION, desc.z + 1));
    }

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

        ed.cursor_line = 0;
        ed.cursor_col = 10;
        assert_eq!(ed.find_matching_bracket(), Some((3, 0)));

        ed.cursor_line = 0;
        ed.cursor_col = 0;
        ed.move_right(true);
        ed.move_right(true);
        assert_eq!(ed.selected_text().as_deref(), Some("fn"));

        assert_eq!(ed.find("foo"), 2);
        assert_eq!(ed.active_match, Some(0));
        assert_eq!(ed.selected_text().as_deref(), Some("foo"));
        assert_eq!(ed.find_next(), Some((2, 12, 15)));
        assert_eq!(ed.find_prev(), Some((1, 12, 15)));

        assert!(ed.insert_text("bar"));
        assert!(ed.source.contains("bar(1)"));
        assert!(ed.undo());
        assert!(ed.source.contains("foo(1)"));
        assert!(ed.redo());
        assert!(ed.source.contains("bar(1)"));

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

        ed.cursor_line = 1;
        ed.cursor_col = 0;
        assert!(ed.insert_text("/* "));
        ed.highlight_visible_line(2, &mut spans);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].token, EngineSyntaxToken::Comment);

        assert!(ed.undo());
        ed.highlight_visible_line(2, &mut spans);
        assert!(
            spans
                .iter()
                .any(|s| s.token == EngineSyntaxToken::ControlFlow)
        );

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

        let (l0, c0) = state.hit_test_line_col(
            rect,
            Vec2::new(
                text_x + col_w * 3.1,
                rect.origin.y + CODE_EDITOR_PADDING_Y + 5.0,
            ),
        );
        assert_eq!((l0, c0), (0, 3));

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
        assert_eq!(
            state.hit_test_line_col_with_gutter(rect, click_pos, custom_gutter),
            (0, 4)
        );
        assert!(state.hit_test_line_col(rect, click_pos).1 > 4);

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

        state.cursor_line = 20;
        state.cursor_col = 15;
        state.scroll_y = 18.0 * state.line_height;
        state.selection = Some(((19, 4), (21, 8)));

        let desc = state.to_desc(rect);
        let out = emit_code_editor(2, &desc, ControlState::default(), &[]);
        assert_eq!(out.primitives.len(), 8);

        let expected_y = CODE_EDITOR_PADDING_Y + (20.0 - 18.0) * state.line_height;
        assert!((out.primitives[2].local_pos[1] - expected_y).abs() < 0.01);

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

        let editable_out = emit_code_editor(41, &desc, focused, &[]);
        assert!(editable_out.primitives[2].opacity() > 0.5);
        assert!(editable_out.primitives[4].opacity() > 0.5);
        assert!(editable_out.primitives[5].opacity() > 0.5);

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

        assert!(state.insert_text("PREFIX "));
        assert_eq!(state.revision, 1);
        assert!(state.backspace());
        assert_eq!(state.revision, 2);
        assert!(state.undo());
        assert_eq!(state.revision, 3);
        assert!(state.redo());
        assert_eq!(state.revision, 4);

        state.selection = Some(((0, 0), (0, 5)));
        state.set_ime_preedit("ni", Some((2, 2)));
        let edited_snapshot = state.source.clone();
        let desc_epoch1_ro = desc_epoch1.clone().with_read_only(true);
        desc_epoch1_ro.sync_state(&mut state);
        assert_eq!(state.source, edited_snapshot);
        assert_eq!(state.revision, 4);
        assert_eq!(state.selection, Some(((0, 0), (0, 5))));
        assert_eq!(state.ime_preedit.as_deref(), Some("ni"));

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

            state.move_cursor_to(0, 5, false);
            assert!(state.insert_text("XYZ"));
            assert_synced(&state, "single-line insert");

            assert!(state.backspace());
            assert_synced(&state, "single-line backspace");

            assert!(state.delete());
            assert_synced(&state, "single-line delete");
            assert!(state.delete_forward());
            assert_synced(&state, "single-line delete_forward");

            assert!(state.insert_text("lineA\nlineB_long_text_012345\nlineC"));
            assert_synced(&state, "multiline insert");

            state.move_cursor_to(1, 0, false);
            assert!(state.backspace());
            assert_synced(&state, "newline backspace merge");

            let line0_len = state.line_str(0).map_or(0, |l| l.chars().count());
            state.move_cursor_to(0, line0_len, false);
            assert!(state.delete());
            assert_synced(&state, "newline delete merge");

            state.selection = Some(((0, 2), (2, 3)));
            assert!(state.insert_text("repl1\nrepl2"));
            assert_synced(&state, "multiline selection replace");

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

        ed.move_line_end(false);
        assert!(ed.insert_text(" world"));
        assert!(ed.is_dirty());
        let gen_after_edit1 = ed.content_generation();
        assert!(ed.insert_text("!"));
        assert!(ed.is_dirty());
        assert_ne!(ed.content_generation(), gen_after_edit1);

        assert!(ed.undo());
        assert!(ed.is_dirty());
        assert!(ed.undo());
        assert!(!ed.is_dirty());
        assert_eq!(ed.source, "hello");

        assert!(ed.redo());
        assert!(ed.is_dirty());
        ed.mark_saved();
        assert!(!ed.is_dirty());
        assert_eq!(ed.save_point_generation(), Some(gen_after_edit1));

        assert!(ed.insert_text("?"));
        assert!(ed.is_dirty());
        assert!(ed.undo());
        assert!(!ed.is_dirty());
        assert!(ed.undo());
        assert!(ed.is_dirty());
        assert!(ed.redo());
        assert!(!ed.is_dirty());
        assert_eq!(ed.source, "hello world");

        assert!(ed.undo());
        assert!(ed.is_dirty());
        assert!(ed.insert_text(" rust"));
        assert!(ed.is_dirty());
        assert_eq!(ed.save_point_generation(), None);

        assert!(ed.undo());
        assert!(ed.is_dirty());
        assert!(!ed.undo());
        assert!(ed.is_dirty());
        assert!(ed.redo());
        assert!(ed.is_dirty());

        ed.mark_saved();
        assert!(!ed.is_dirty());
        assert_eq!(ed.save_point_generation(), Some(ed.content_generation()));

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
