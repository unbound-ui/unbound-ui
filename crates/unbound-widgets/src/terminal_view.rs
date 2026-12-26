
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use accesskit::Role;
use rustc_hash::FxHasher;
use unbound_a11y::A11yNode;
use unbound_abi::Edges;
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::ansi::{AnsiLine, AnsiSpan, AnsiStyle, parse_ansi_line, strip_ansi};
use unbound_text::search::{SearchMatcher, char_ranges_to_byte_ranges};
use unbound_text::{GlyphQuad, SpanColor};
use unbound_theme::Token;

use crate::button::BUTTON_LAYER;
use crate::primitive::{glyphs_colored, instance, outlined, surface, surface_colored};
use crate::rich_text_line::{ColoredGlyphQuad, SpanDecoration};
use crate::scroll::{ScrollPersistence, ScrollableArea};
use crate::virtual_views::FixedVirtualList;
use crate::code_editor::monospace_col_advance;
use crate::{ControlState, WidgetOutput, sanitize_widget_zoom};

pub const TERMINAL_LINE_HEIGHT: f32 = 20.0;

pub const TERMINAL_DEFAULT_FONT_SIZE: f32 = 12.5;

pub const TERMINAL_DEFAULT_OVERSCAN: usize = 4;

pub const TERMINAL_VERTICAL_PADDING: f32 = 8.0;

pub const TERMINAL_GUTTER_WIDTH: f32 = 44.0;

pub const DEFAULT_CONSOLE_MAX_LINES: usize = 50_000;

pub const DEFAULT_CONSOLE_MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LogStream {
    #[default]
    Stdout,
    Stderr,
    System,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    Trace,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConsoleFilter {
    pub show_stdout: bool,
    pub show_stderr: bool,
    pub show_system: bool,
    pub min_level: LogLevel,
}

impl Default for ConsoleFilter {
    fn default() -> Self {
        Self::show_all()
    }
}

impl ConsoleFilter {
    #[must_use]
    pub const fn show_all() -> Self {
        Self {
            show_stdout: true,
            show_stderr: true,
            show_system: true,
            min_level: LogLevel::Trace,
        }
    }

    #[must_use]
    pub fn matches(&self, stream: LogStream, level: LogLevel) -> bool {
        let stream_ok = match stream {
            LogStream::Stdout => self.show_stdout,
            LogStream::Stderr => self.show_stderr,
            LogStream::System => self.show_system,
        };
        stream_ok && level >= self.min_level
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleLine {
    pub seq: u64,
    pub timestamp_ms: Option<u64>,
    pub stream: LogStream,
    pub level: LogLevel,
    pub plain: String,
    pub spans: Vec<AnsiSpan>,
}

impl ConsoleLine {
    #[must_use]
    fn approx_bytes(&self) -> usize {
        self.plain.len() + self.spans.len() * core::mem::size_of::<AnsiSpan>()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct StreamAssemblyState {
    parser_style: AnsiStyle,
    active_row_seq: Option<u64>,
    cursor_col_bytes: usize,
    trailing_cr: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleBuffer {
    lines: VecDeque<ConsoleLine>,
    max_lines: usize,
    max_bytes: usize,
    total_bytes: usize,
    next_seq: u64,
    revision: u64,
    stdout_state: StreamAssemblyState,
    stderr_state: StreamAssemblyState,
    system_state: StreamAssemblyState,
}

impl Default for ConsoleBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsoleBuffer {
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(DEFAULT_CONSOLE_MAX_LINES, DEFAULT_CONSOLE_MAX_BYTES)
    }

    #[must_use]
    pub fn with_limits(max_lines: usize, max_bytes: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            max_lines: max_lines.max(1),
            max_bytes: max_bytes.max(64),
            total_bytes: 0,
            next_seq: 0,
            revision: 0,
            stdout_state: StreamAssemblyState::default(),
            stderr_state: StreamAssemblyState::default(),
            system_state: StreamAssemblyState::default(),
        }
    }

    pub fn push_chunk(&mut self, stream: LogStream, level: LogLevel, chunk: &str) {
        if chunk.is_empty() {
            return;
        }

        let bytes = chunk.as_bytes();
        let mut pos = 0usize;

        if self.stream_state_mut(stream).trailing_cr {
            self.stream_state_mut(stream).trailing_cr = false;
            if bytes[0] == b'\n' {
                self.commit_active_line(stream, level);
                pos = 1;
            } else {
                self.stream_state_mut(stream).cursor_col_bytes = 0;
            }
        }

        while pos < bytes.len() {
            let mut seg_end = pos;
            while seg_end < bytes.len() && bytes[seg_end] != b'\n' && bytes[seg_end] != b'\r' {
                seg_end += 1;
            }

            if seg_end > pos {
                let segment = chunk.get(pos..seg_end).unwrap_or("");
                self.write_segment_to_stream(stream, level, None, segment);
            }

            if seg_end >= bytes.len() {
                break;
            }

            match bytes[seg_end] {
                b'\n' => {
                    self.commit_active_line(stream, level);
                    pos = seg_end + 1;
                }
                b'\r' => {
                    if seg_end + 1 < bytes.len() && bytes[seg_end + 1] == b'\n' {
                        self.commit_active_line(stream, level);
                        pos = seg_end + 2;
                    } else if seg_end + 1 == bytes.len() {
                        let st = self.stream_state_mut(stream);
                        st.trailing_cr = true;
                        st.cursor_col_bytes = 0;
                        pos = seg_end + 1;
                    } else {
                        self.stream_state_mut(stream).cursor_col_bytes = 0;
                        pos = seg_end + 1;
                    }
                }
                _ => {
                    pos = seg_end + 1;
                }
            }
        }

        self.bump_revision();
    }

    pub fn push_line(&mut self, stream: LogStream, level: LogLevel, raw: &str) {
        self.push_structured(stream, level, None, raw);
    }

    pub fn push_structured(
        &mut self,
        stream: LogStream,
        level: LogLevel,
        timestamp_ms: Option<u64>,
        raw: &str,
    ) {
        let trimmed = raw
            .strip_suffix("\r\n")
            .or_else(|| raw.strip_suffix('\n'))
            .unwrap_or(raw);
        let parsed = {
            let st = self.stream_state_mut(stream);
            st.active_row_seq = None;
            st.cursor_col_bytes = 0;
            st.trailing_cr = false;
            parse_ansi_line(trimmed, &mut st.parser_style)
        };
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        let line = ConsoleLine {
            seq,
            timestamp_ms,
            stream,
            level,
            plain: parsed.plain,
            spans: parsed.spans,
        };
        self.total_bytes = self.total_bytes.saturating_add(line.approx_bytes());
        self.lines.push_back(line);
        self.evict_if_needed();
        self.bump_revision();
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.total_bytes = 0;
        self.stdout_state = StreamAssemblyState::default();
        self.stderr_state = StreamAssemblyState::default();
        self.system_state = StreamAssemblyState::default();
        self.bump_revision();
    }

    #[must_use]
    pub fn lines(&self) -> &VecDeque<ConsoleLine> {
        &self.lines
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    #[must_use]
    pub const fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    #[must_use]
    pub fn export_plain_text(&self, filter: ConsoleFilter, search: &str) -> String {
        let query = search.trim();
        let matcher = SearchMatcher::new();
        let mut out = String::new();
        for line in &self.lines {
            if !filter.matches(line.stream, line.level) {
                continue;
            }
            if !query.is_empty() && matcher.match_text(&line.plain, query).is_none() {
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&line.plain);
        }
        out
    }

    fn stream_state_mut(&mut self, stream: LogStream) -> &mut StreamAssemblyState {
        match stream {
            LogStream::Stdout => &mut self.stdout_state,
            LogStream::Stderr => &mut self.stderr_state,
            LogStream::System => &mut self.system_state,
        }
    }

    fn find_line_index_by_seq(&self, seq: u64) -> Option<usize> {
        let front = self.lines.front()?;
        let offset = seq.checked_sub(front.seq)? as usize;
        self.lines
            .get(offset)
            .filter(|line| line.seq == seq)
            .map(|_| offset)
    }

    fn write_segment_to_stream(
        &mut self,
        stream: LogStream,
        level: LogLevel,
        timestamp_ms: Option<u64>,
        segment: &str,
    ) {
        let (active_seq, cursor_col, parsed) = {
            let st = self.stream_state_mut(stream);
            let parsed = parse_ansi_line(segment, &mut st.parser_style);
            (st.active_row_seq, st.cursor_col_bytes, parsed)
        };

        if let Some(seq) = active_seq {
            if let Some(idx) = self.find_line_index_by_seq(seq) {
                if let Some(line) = self.lines.get_mut(idx) {
                    let old_bytes = line.approx_bytes();
                    let next_cursor = overwrite_ansi_line_in_place(line, cursor_col, &parsed);
                    if level > line.level {
                        line.level = level;
                    }
                    let new_bytes = line.approx_bytes();
                    self.total_bytes = self
                        .total_bytes
                        .saturating_sub(old_bytes)
                        .saturating_add(new_bytes);
                    self.stream_state_mut(stream).cursor_col_bytes = next_cursor;
                    self.evict_if_needed();
                    return;
                }
            }
        }

        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        let next_cursor = parsed.plain.len();
        let line = ConsoleLine {
            seq,
            timestamp_ms,
            stream,
            level,
            plain: parsed.plain,
            spans: parsed.spans,
        };
        self.total_bytes = self.total_bytes.saturating_add(line.approx_bytes());
        self.lines.push_back(line);
        let st = self.stream_state_mut(stream);
        st.active_row_seq = Some(seq);
        st.cursor_col_bytes = next_cursor;
        self.evict_if_needed();
    }

    fn commit_active_line(&mut self, stream: LogStream, level: LogLevel) {
        let had_active = self.stream_state_mut(stream).active_row_seq.is_some();
        if !had_active {
            let seq = self.next_seq;
            self.next_seq = self.next_seq.saturating_add(1);
            self.lines.push_back(ConsoleLine {
                seq,
                timestamp_ms: None,
                stream,
                level,
                plain: String::new(),
                spans: Vec::new(),
            });
            self.evict_if_needed();
        }
        let st = self.stream_state_mut(stream);
        st.active_row_seq = None;
        st.cursor_col_bytes = 0;
    }

    fn evict_if_needed(&mut self) {
        while self.lines.len() > self.max_lines
            || (self.lines.len() > 1 && self.total_bytes > self.max_bytes)
        {
            let Some(removed) = self.lines.pop_front() else {
                break;
            };
            self.total_bytes = self.total_bytes.saturating_sub(removed.approx_bytes());
            if self.stdout_state.active_row_seq == Some(removed.seq) {
                self.stdout_state.active_row_seq = None;
                self.stdout_state.cursor_col_bytes = 0;
            }
            if self.stderr_state.active_row_seq == Some(removed.seq) {
                self.stderr_state.active_row_seq = None;
                self.stderr_state.cursor_col_bytes = 0;
            }
            if self.system_state.active_row_seq == Some(removed.seq) {
                self.system_state.active_row_seq = None;
                self.system_state.cursor_col_bytes = 0;
            }
        }
    }

    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn overwrite_ansi_line_in_place(
    line: &mut ConsoleLine,
    offset: usize,
    incoming: &AnsiLine,
) -> usize {
    let start = floor_char_boundary(&line.plain, offset);
    if incoming.plain.is_empty() {
        return start;
    }

    let incoming_chars = incoming.plain.chars().count();
    let tail_slice = line.plain.get(start..).unwrap_or("");
    let end = match tail_slice.char_indices().nth(incoming_chars) {
        Some((rel_byte, _)) => start + rel_byte,
        None => line.plain.len(),
    };

    let mut new_plain = String::with_capacity(start + incoming.plain.len() + (line.plain.len() - end));
    new_plain.push_str(line.plain.get(..start).unwrap_or(""));
    new_plain.push_str(&incoming.plain);
    new_plain.push_str(line.plain.get(end..).unwrap_or(""));

    let new_mid_end = start + incoming.plain.len();
    let mut new_spans: Vec<AnsiSpan> = Vec::with_capacity(line.spans.len() + incoming.spans.len());

    for span in &line.spans {
        let s = span.range.start.min(start);
        let e = span.range.end.min(start);
        if e > s {
            push_coalesced_ansi_span(&mut new_spans, s..e, span.style);
        }
    }

    for span in &incoming.spans {
        let s = start + span.range.start;
        let e = start + span.range.end;
        if e > s {
            push_coalesced_ansi_span(&mut new_spans, s..e, span.style);
        }
    }

    for span in &line.spans {
        if span.range.end <= end {
            continue;
        }
        let s_old = span.range.start.max(end);
        let e_old = span.range.end;
        let s_new = new_mid_end + (s_old - end);
        let e_new = new_mid_end + (e_old - end);
        if e_new > s_new {
            push_coalesced_ansi_span(&mut new_spans, s_new..e_new, span.style);
        }
    }

    line.plain = new_plain;
    line.spans = new_spans;
    new_mid_end
}

fn push_coalesced_ansi_span(spans: &mut Vec<AnsiSpan>, range: Range<usize>, style: AnsiStyle) {
    if range.is_empty() || style.is_default() {
        return;
    }
    if let Some(last) = spans.last_mut() {
        if last.range.end == range.start && last.style == style {
            last.range.end = range.end;
            return;
        }
    }
    spans.push(AnsiSpan { range, style });
}

#[derive(Clone, Debug, PartialEq)]
pub struct TerminalViewDesc {
    pub rect: Rect,
    pub lines: Vec<String>,
    pub placeholder: Option<String>,
    pub follow_tail: bool,
    pub radius: f32,
    pub buffer: Option<Arc<ConsoleBuffer>>,
    pub show_line_numbers: bool,
    pub show_stream_gutter: bool,
    pub font_size: f32,
    pub line_height: f32,
    pub zoom: f32,
    line_height_explicit: bool,
    pub overscan: usize,
    pub filter: ConsoleFilter,
    pub search_query: String,
}

impl TerminalViewDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            lines: Vec::new(),
            placeholder: None,
            follow_tail: true,
            radius: 4.0,
            buffer: None,
            show_line_numbers: true,
            show_stream_gutter: true,
            font_size: TERMINAL_DEFAULT_FONT_SIZE,
            line_height: TERMINAL_LINE_HEIGHT,
            zoom: 1.0,
            line_height_explicit: false,
            overscan: TERMINAL_DEFAULT_OVERSCAN,
            filter: ConsoleFilter::default(),
            search_query: String::new(),
        }
    }

    #[must_use]
    pub fn follow_tail(follow: bool) -> Self {
        let mut desc = Self::new(Rect::ZERO);
        desc.follow_tail = follow;
        desc
    }

    #[must_use]
    pub fn with_lines(mut self, lines: Vec<String>) -> Self {
        self.lines = lines;
        self
    }

    #[must_use]
    pub fn with_buffer(mut self, buffer: Arc<ConsoleBuffer>) -> Self {
        self.buffer = Some(buffer);
        self
    }

    #[must_use]
    pub const fn with_follow_tail(mut self, follow: bool) -> Self {
        self.follow_tail = follow;
        self
    }

    #[must_use]
    pub const fn with_filter(mut self, filter: ConsoleFilter) -> Self {
        self.filter = filter;
        self
    }

    #[must_use]
    pub fn with_search_query(mut self, query: impl Into<String>) -> Self {
        self.search_query = query.into();
        self
    }

    #[must_use]
    pub const fn with_line_numbers(mut self, show: bool) -> Self {
        self.show_line_numbers = show;
        self
    }

    #[must_use]
    pub const fn with_stream_gutter(mut self, show: bool) -> Self {
        self.show_stream_gutter = show;
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        if !self.line_height_explicit && font_size.is_finite() && font_size > 0.0 {
            self.line_height =
                font_size * (TERMINAL_LINE_HEIGHT / TERMINAL_DEFAULT_FONT_SIZE);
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
            TERMINAL_DEFAULT_FONT_SIZE
        };
        base * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_line_number_font_size(&self) -> f32 {
        let z = self.effective_zoom();
        (self.effective_font_size() - 0.5 * z).max(5.0)
    }

    #[must_use]
    pub fn effective_vertical_padding(&self) -> f32 {
        TERMINAL_VERTICAL_PADDING * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_horizontal_padding(&self) -> f32 {
        8.0 * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_radius(&self) -> f32 {
        let base = if self.radius.is_finite() && self.radius >= 0.0 {
            self.radius
        } else {
            4.0
        };
        base * self.effective_zoom()
    }

    #[must_use]
    pub fn viewport_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + 1.0,
            self.rect.origin.y + 1.0,
            (self.rect.width() - 2.0).max(0.0),
            (self.rect.height() - 2.0).max(0.0),
        )
    }

    #[must_use]
    pub fn effective_line_height(&self, rect: Rect) -> f32 {
        let zoom = self.effective_zoom();
        let base = if self.line_height.is_finite() && self.line_height > 0.0 {
            self.line_height
        } else {
            TERMINAL_LINE_HEIGHT
        } * zoom;
        if rect.height().is_finite() && rect.height() > 0.0 {
            base.min((rect.height() - 8.0 * zoom).max(4.0)).max(4.0)
        } else {
            base.max(4.0)
        }
    }

    #[must_use]
    pub fn effective_gutter_width(&self, rect: Rect) -> f32 {
        if !self.show_line_numbers {
            return 0.0;
        }
        let zoom = self.effective_zoom();
        let total_lines = self.buffer.as_ref().map_or(self.lines.len(), |b| b.len());
        let digits = (total_lines.max(1).ilog10() as usize + 1).max(3);
        let col_w = monospace_col_advance(self.effective_line_number_font_size());
        let natural = (digits as f32 * col_w + 16.0 * zoom).max(TERMINAL_GUTTER_WIDTH * zoom);
        if rect.width().is_finite() && rect.width() > 0.0 {
            natural.min(rect.width() * 0.35)
        } else {
            natural
        }
    }
}

impl Default for TerminalViewDesc {
    fn default() -> Self {
        Self::new(Rect::ZERO)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSearchMatch {
    pub visible_row: usize,
    pub source_row: usize,
    pub byte_ranges: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TerminalViewState {
    pub scroll_y: f64,
    pub follow_tail_active: bool,
    pub cursor_line: usize,
    pub selection: Option<((usize, usize), (usize, usize))>,
    pub dragging_selection: bool,
    pub last_row_count: usize,
    pub visible_indices: Vec<usize>,
    pub search_matches: Vec<TerminalSearchMatch>,
    pub active_match: Option<usize>,
    pub cached_revision: u64,
    pub cached_filter: ConsoleFilter,
    pub cached_query: String,
    cached_valid: bool,
    cached_source_len: usize,
    last_synced_runtime_scroll_y: f64,
}

impl Default for TerminalViewState {
    fn default() -> Self {
        Self {
            scroll_y: 0.0,
            follow_tail_active: true,
            cursor_line: 0,
            selection: None,
            dragging_selection: false,
            last_row_count: 0,
            visible_indices: Vec::new(),
            search_matches: Vec::new(),
            active_match: None,
            cached_revision: 0,
            cached_filter: ConsoleFilter::default(),
            cached_query: String::new(),
            cached_valid: false,
            cached_source_len: 0,
            last_synced_runtime_scroll_y: 0.0,
        }
    }
}

impl TerminalViewState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn scroll_key(node: u64) -> u64 {
        node ^ 0x5456_5343
    }

    pub fn scroll_by(
        &mut self,
        delta_y: f32,
        total_lines: usize,
        line_height: f32,
        viewport_height: f32,
    ) {
        self.scroll_by_f64(
            f64::from(delta_y),
            total_lines,
            line_height,
            f64::from(viewport_height),
        );
    }

    pub fn scroll_by_desc(&mut self, desc: &TerminalViewDesc, delta_y: f32) {
        let row_count = self.visible_row_count(desc);
        let line_h = desc.effective_line_height(desc.rect);
        let pad_y = desc.effective_vertical_padding();
        let viewport_h = f64::from(desc.viewport_rect().height().max(0.0));
        self.scroll_by_f64_with_padding(f64::from(delta_y), row_count, line_h, pad_y, viewport_h);
    }

    pub fn scroll_by_f64(
        &mut self,
        delta_y: f64,
        total_lines: usize,
        line_height: f32,
        viewport_height: f64,
    ) {
        let safe_lh = if line_height.is_finite() && line_height > 0.0 {
            line_height
        } else {
            TERMINAL_LINE_HEIGHT
        };
        let pad_y = TERMINAL_VERTICAL_PADDING * (safe_lh / TERMINAL_LINE_HEIGHT);
        self.scroll_by_f64_with_padding(delta_y, total_lines, safe_lh, pad_y, viewport_height);
    }

    pub fn scroll_by_f64_with_padding(
        &mut self,
        delta_y: f64,
        total_lines: usize,
        line_height: f32,
        vertical_padding: f32,
        viewport_height: f64,
    ) {
        let safe_lh = if line_height.is_finite() && line_height > 0.0 {
            line_height
        } else {
            TERMINAL_LINE_HEIGHT
        };
        let safe_pad = if vertical_padding.is_finite() && vertical_padding >= 0.0 {
            vertical_padding
        } else {
            TERMINAL_VERTICAL_PADDING
        };
        let vlist =
            FixedVirtualList::new(total_lines, safe_lh).with_padding(Edges::xy(0.0, safe_pad));
        let max_scroll = (vlist.total_height_f64() - viewport_height.max(0.0)).max(0.0);
        self.scroll_y = (self.scroll_y + delta_y).clamp(0.0, max_scroll);
        self.follow_tail_active =
            max_scroll <= 0.0 || (max_scroll - self.scroll_y) <= f64::from(safe_lh) * 0.5;
    }

    pub fn refresh_cache(&mut self, desc: &TerminalViewDesc) {
        let (rev, src_len) = source_fingerprint(desc);
        if self.cached_valid
            && self.cached_revision == rev
            && self.cached_source_len == src_len
            && self.cached_filter == desc.filter
            && self.cached_query == desc.search_query
        {
            return;
        }

        self.visible_indices.clear();
        if let Some(buf) = &desc.buffer {
            self.visible_indices.reserve(buf.len());
            for (idx, line) in buf.lines().iter().enumerate() {
                if desc.filter.matches(line.stream, line.level) {
                    self.visible_indices.push(idx);
                }
            }
        } else {
            self.visible_indices.extend(0..desc.lines.len());
        }

        self.search_matches.clear();
        let query = desc.search_query.trim();
        if !query.is_empty() {
            let matcher = SearchMatcher::new();
            for (vis_row, &source_row) in self.visible_indices.iter().enumerate() {
                let plain_owned;
                let plain: &str = if let Some(buf) = &desc.buffer {
                    match buf.lines().get(source_row) {
                        Some(line) => &line.plain,
                        None => continue,
                    }
                } else {
                    match desc.lines.get(source_row) {
                        Some(raw) => {
                            plain_owned = strip_ansi(raw);
                            &plain_owned
                        }
                        None => continue,
                    }
                };
                if let Some(outcome) = matcher.match_text(plain, query) {
                    let byte_ranges = outcome
                        .field_matches
                        .first()
                        .map(|fm| char_ranges_to_byte_ranges(plain, &fm.char_ranges))
                        .unwrap_or_default();
                    if !byte_ranges.is_empty() {
                        self.search_matches.push(TerminalSearchMatch {
                            visible_row: vis_row,
                            source_row,
                            byte_ranges,
                        });
                    }
                }
            }
            if self.search_matches.is_empty() {
                self.active_match = None;
            } else {
                self.active_match = Some(
                    self.active_match
                        .map_or(0, |idx| idx.min(self.search_matches.len() - 1)),
                );
            }
        } else {
            self.active_match = None;
        }

        self.cached_revision = rev;
        self.cached_source_len = src_len;
        self.cached_filter = desc.filter;
        self.cached_query.clear();
        self.cached_query.push_str(&desc.search_query);
        self.cached_valid = true;
    }

    #[must_use]
    pub fn is_cache_fresh(&self, desc: &TerminalViewDesc) -> bool {
        let (rev, src_len) = source_fingerprint(desc);
        self.cached_valid
            && self.cached_revision == rev
            && self.cached_source_len == src_len
            && self.cached_filter == desc.filter
            && self.cached_query == desc.search_query
    }

    #[must_use]
    pub fn visible_row_count(&self, desc: &TerminalViewDesc) -> usize {
        if self.is_cache_fresh(desc) {
            self.visible_indices.len()
        } else if let Some(buf) = &desc.buffer {
            buf.lines()
                .iter()
                .filter(|line| desc.filter.matches(line.stream, line.level))
                .count()
        } else {
            desc.lines.len()
        }
    }

    pub fn next_match(&mut self) -> Option<usize> {
        if self.search_matches.is_empty() {
            self.active_match = None;
            return None;
        }
        let next = match self.active_match {
            Some(idx) => (idx + 1) % self.search_matches.len(),
            None => 0,
        };
        self.active_match = Some(next);
        let row = self.search_matches[next].visible_row;
        self.cursor_line = row;
        Some(row)
    }

    pub fn prev_match(&mut self) -> Option<usize> {
        if self.search_matches.is_empty() {
            self.active_match = None;
            return None;
        }
        let len = self.search_matches.len();
        let prev = match self.active_match {
            Some(idx) => (idx + len - 1) % len,
            None => len - 1,
        };
        self.active_match = Some(prev);
        let row = self.search_matches[prev].visible_row;
        self.cursor_line = row;
        Some(row)
    }

    #[must_use]
    pub fn selected_text(&self, desc: &TerminalViewDesc) -> Option<String> {
        let (a, b) = self.selection?;
        if a == b {
            return None;
        }
        let ((start_row, start_col), (end_row, end_col)) = if a <= b { (a, b) } else { (b, a) };
        let rows = collect_visible_source_indices(desc, self);
        if rows.is_empty() || start_row >= rows.len() {
            return None;
        }
        let last_row = end_row.min(rows.len() - 1);
        let mut out = String::new();
        for (vis_row, &source_row) in rows.iter().enumerate().take(last_row + 1).skip(start_row) {
            let plain = plain_text_for_source_row(desc, source_row);
            let chars_len = plain.chars().count();
            let c0 = if vis_row == start_row {
                start_col.min(chars_len)
            } else {
                0
            };
            let c1 = if vis_row == last_row {
                end_col.min(chars_len)
            } else {
                chars_len
            };
            if vis_row > start_row {
                out.push('\n');
            }
            if c1 > c0 {
                for ch in plain.chars().skip(c0).take(c1 - c0) {
                    out.push(ch);
                }
            }
        }
        if out.is_empty() { None } else { Some(out) }
    }

    #[must_use]
    pub fn all_visible_text(&self, desc: &TerminalViewDesc) -> String {
        let rows = collect_visible_source_indices(desc, self);
        let mut out = String::new();
        for (i, &source_row) in rows.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&plain_text_for_source_row(desc, source_row));
        }
        out
    }

    pub fn sync_scroll_from_runtime(
        &mut self,
        desc: &TerminalViewDesc,
        viewport_height: f64,
        runtime_scroll_y: f64,
    ) -> Option<f64> {
        self.refresh_cache(desc);
        let row_count = self.visible_indices.len();
        let line_h = desc.effective_line_height(desc.rect);
        let pad_y = desc.effective_vertical_padding();
        let vlist = FixedVirtualList::new(row_count, line_h).with_padding(Edges::xy(0.0, pad_y));
        let max_scroll = (vlist.total_height_f64() - viewport_height.max(0.0)).max(0.0);

        let grew = row_count > self.last_row_count;
        if self.follow_tail_active && desc.follow_tail && (grew || self.last_row_count == 0) {
            self.scroll_y = max_scroll;
            self.last_synced_runtime_scroll_y = max_scroll;
            self.last_row_count = row_count;
            return Some(max_scroll);
        }

        let runtime_clamped = if runtime_scroll_y.is_finite() {
            runtime_scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        if (runtime_clamped - self.last_synced_runtime_scroll_y).abs() > 0.5 {
            self.scroll_y = runtime_clamped;
            self.last_synced_runtime_scroll_y = runtime_clamped;
            self.follow_tail_active =
                max_scroll <= 0.0 || (max_scroll - runtime_clamped) <= f64::from(line_h) * 0.5;
            self.last_row_count = row_count;
            return None;
        }

        let state_clamped = self.scroll_y.clamp(0.0, max_scroll);
        if (state_clamped - self.last_synced_runtime_scroll_y).abs() > 0.5 {
            self.scroll_y = state_clamped;
            self.last_synced_runtime_scroll_y = state_clamped;
            self.last_row_count = row_count;
            return Some(state_clamped);
        }

        self.scroll_y = state_clamped;
        self.last_row_count = row_count;
        None
    }
}

fn source_fingerprint(desc: &TerminalViewDesc) -> (u64, usize) {
    if let Some(buf) = &desc.buffer {
        (buf.revision(), buf.len())
    } else {
        let mut hasher = FxHasher::default();
        desc.lines.len().hash(&mut hasher);
        if let Some(first) = desc.lines.first() {
            first.hash(&mut hasher);
        }
        if let Some(last) = desc.lines.last() {
            last.hash(&mut hasher);
        }
        (hasher.finish(), desc.lines.len())
    }
}

pub(crate) fn collect_visible_source_indices(
    desc: &TerminalViewDesc,
    state: &TerminalViewState,
) -> Vec<usize> {
    if state.is_cache_fresh(desc) {
        return state.visible_indices.clone();
    }
    if let Some(buf) = &desc.buffer {
        buf.lines()
            .iter()
            .enumerate()
            .filter_map(|(idx, line)| desc.filter.matches(line.stream, line.level).then_some(idx))
            .collect()
    } else {
        (0..desc.lines.len()).collect()
    }
}

pub(crate) fn plain_text_for_source_row(desc: &TerminalViewDesc, source_row: usize) -> String {
    if let Some(buf) = &desc.buffer {
        buf.lines()
            .get(source_row)
            .map(|line| line.plain.clone())
            .unwrap_or_default()
    } else {
        desc.lines
            .get(source_row)
            .map(|raw| strip_ansi(raw))
            .unwrap_or_default()
    }
}

#[must_use]
pub fn emit_terminal_view(
    node: u64,
    desc: &TerminalViewDesc,
    state: &TerminalViewState,
    control: ControlState,
) -> WidgetOutput {
    emit_terminal_view_with_colored_glyphs(node, desc, state, control, &[], &[])
}

#[must_use]
pub fn emit_terminal_view_with_glyphs(
    node: u64,
    desc: &TerminalViewDesc,
    state: &TerminalViewState,
    control: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let colored: Vec<ColoredGlyphQuad> = label_glyphs
        .iter()
        .copied()
        .map(|quad| ColoredGlyphQuad {
            quad,
            color: SpanColor::Token(Token::CODE_TEXT),
            opacity: 1.0,
        })
        .collect();
    emit_terminal_view_with_colored_glyphs(node, desc, state, control, &colored, &[])
}

#[must_use]
pub fn emit_terminal_view_with_colored_glyphs(
    node: u64,
    desc: &TerminalViewDesc,
    state: &TerminalViewState,
    control: ControlState,
    colored_glyphs: &[ColoredGlyphQuad],
    decorations: &[SpanDecoration],
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let rect = desc.rect;
    let z = 700u16;

    let zoom = desc.effective_zoom();
    let radius = desc.effective_radius();
    let pad_y = desc.effective_vertical_padding();

    out.primitives.push(surface(rect, radius, Token::CODE_BG, z));

    let viewport = desc.viewport_rect();
    let clip_idx = out.push_clip(GpuClipNode::from_aabb([
        viewport.origin.x,
        viewport.origin.y,
        viewport.max().x,
        viewport.max().y,
    ]));

    let line_h = desc.effective_line_height(rect);
    let row_count = state.visible_row_count(desc);
    let vlist = FixedVirtualList::new(row_count, line_h).with_padding(Edges::xy(0.0, pad_y));
    let total_height = vlist.total_height();
    let max_scroll = (vlist.total_height_f64() - f64::from(viewport.height())).max(0.0);
    let effective_scroll_y = state.scroll_y.clamp(0.0, max_scroll);
    let scroll_key = TerminalViewState::scroll_key(node);
    out.scroll_areas.push(
        ScrollableArea::vertical(
            scroll_key,
            viewport,
            total_height,
            ScrollPersistence::Ephemeral,
        )
        .with_z(z + 6),
    );

    let gutter_w = desc.effective_gutter_width(rect);
    let mut gutter_prim = instance(
        Rect::new(rect.origin.x, rect.origin.y, gutter_w, rect.height()),
        [radius, 0.0, 0.0, radius],
        Token::SURFACE_RAISED,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z + 1,
    );
    gutter_prim.clip_idx = clip_idx;
    if !desc.show_line_numbers {
        gutter_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, 0.0);
    }
    out.primitives.push(gutter_prim);

    let raw_cursor_y =
        rect.origin.y + (vlist.item_offset_f64(state.cursor_line) - effective_scroll_y) as f32;
    let cursor_inset = 4.0 * zoom;
    let max_y = (rect.max().y - line_h - cursor_inset).max(rect.origin.y + cursor_inset);
    let cursor_y = raw_cursor_y.clamp(rect.origin.y + cursor_inset, max_y);
    let cursor_rect = Rect::new(
        rect.origin.x + gutter_w,
        cursor_y,
        (rect.width() - gutter_w).max(0.0),
        line_h,
    );
    let mut cursor_prim = instance(
        cursor_rect,
        [0.0, radius, radius, 0.0],
        Token::HOVER,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z + 2,
    );
    cursor_prim.clip_idx = clip_idx;
    if control.disabled {
        cursor_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 2, 0.0);
    }
    out.primitives.push(cursor_prim);

    let (sel_rect, sel_opacity) = match state.selection {
        Some((a, b)) if a != b && !control.disabled && row_count > 0 => {
            let r_start = a.0.min(b.0).min(row_count - 1);
            let r_end = a.0.max(b.0).min(row_count - 1);
            let y0 = rect.origin.y + (vlist.item_offset_f64(r_start) - effective_scroll_y) as f32;
            let y1 = rect.origin.y
                + (vlist.item_offset_f64(r_end) - effective_scroll_y) as f32
                + line_h;
            let clamped_y0 = y0.max(viewport.origin.y);
            let clamped_y1 = y1.min(viewport.max().y);
            if clamped_y1 > clamped_y0 {
                (
                    Rect::new(
                        rect.origin.x + gutter_w + 4.0,
                        clamped_y0,
                        (rect.width() - gutter_w - 8.0).max(0.0),
                        clamped_y1 - clamped_y0,
                    ),
                    0.35_f32,
                )
            } else {
                (Rect::ZERO, 0.0_f32)
            }
        }
        _ => (Rect::ZERO, 0.0_f32),
    };
    let mut sel_prim = surface(sel_rect, 2.0, Token::SELECTION, z + 2);
    sel_prim.clip_idx = clip_idx;
    sel_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 2, sel_opacity);
    out.primitives.push(sel_prim);

    if desc.show_stream_gutter {
        if let Some(buf) = &desc.buffer {
            let visible_range = vlist.visible_range_f64(
                effective_scroll_y,
                f64::from(viewport.height()),
                desc.overscan,
            );
            if !visible_range.is_empty() {
                let source_indices = collect_visible_source_indices(desc, state);
                for vis_row in visible_range {
                    let Some(&source_row) = source_indices.get(vis_row) else {
                        continue;
                    };
                    let Some(line) = buf.lines().get(source_row) else {
                        continue;
                    };
                    let accent_token = if line.level == LogLevel::Error
                        || line.stream == LogStream::Stderr
                    {
                        Some(Token::ERROR)
                    } else if line.level == LogLevel::Warn {
                        Some(Token::WARNING)
                    } else {
                        None
                    };
                    if let Some(tok) = accent_token {
                        let effective_tok = if control.disabled {
                            Token::TEXT_DISABLED
                        } else {
                            tok
                        };
                        let row_y = rect.origin.y
                            + (vlist.item_offset_f64(vis_row) - effective_scroll_y) as f32;
                        let bar_rect = Rect::new(
                            rect.origin.x + gutter_w + 1.0,
                            row_y + 2.0,
                            3.0,
                            (line_h - 4.0).max(2.0),
                        );
                        let mut bar = surface(bar_rect, 1.5, effective_tok, z + 2);
                        bar.clip_idx = clip_idx;
                        out.primitives.push(bar);
                    }
                }
            }
        }
    }

    for dec in decorations {
        let fill = if control.disabled {
            SpanColor::Token(Token::SURFACE_SUNKEN)
        } else {
            dec.color
        };
        let mut prim = surface_colored(dec.rect, 2.0, fill, z + 2);
        prim.clip_idx = clip_idx;
        out.primitives.push(prim);
    }

    for cg in colored_glyphs {
        let color = if control.disabled {
            SpanColor::Token(Token::TEXT_DISABLED)
        } else {
            cg.color
        };
        let start = out.primitives.len();
        glyphs_colored(
            &[cg.quad],
            color,
            cg.opacity,
            z + 3,
            &mut out.primitives,
            &mut out.payloads,
        );
        for prim in &mut out.primitives[start..] {
            prim.clip_idx = clip_idx;
        }
    }

    out.primitives.push(outlined(
        rect,
        radius,
        Token::NONE,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        z + 4,
    ));

    if control.focus_visible && !control.disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(rect, radius));
    }

    out.hit = (!control.disabled).then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii: [radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Text)
    });

    out.a11y = Some(
        A11yNode::new(Role::Terminal, "Terminal", rect)
            .clickable()
            .disabled(control.disabled),
    );
    out.focusable = !control.disabled;
    if out.focusable {
        let scope_id = unbound_input::ScopeId::from_raw(node ^ 0x5445_524D_5343_4F50);
        out.with_focus_scope(
            unbound_input::FocusScope::new(scope_id)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::TEXT_INPUT),
            |o| {
                o.push_focus_node(
                    unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                        .with_shortcut_context(unbound_input::commands::builtin_contexts::SEARCH),
                );
            },
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use unbound_math::Rect;
    use unbound_text::SpanColor;
    use unbound_theme::Token;

    use super::{
        ConsoleBuffer, ConsoleFilter, LogLevel, LogStream, TerminalViewDesc, TerminalViewState,
        emit_terminal_view,
    };
    use crate::ControlState;
    use crate::scroll::ScrollPersistence;

    #[test]
    fn console_buffer_isolates_cr_overwrite_between_stdout_and_stderr() {
        let mut buf = ConsoleBuffer::new();
        buf.push_chunk(LogStream::Stdout, LogLevel::Info, "Downloading [##   ] 40%");
        buf.push_line(
            LogStream::Stderr,
            LogLevel::Warn,
            "\x1b[33mWARN: retrying mirror\x1b[0m",
        );
        buf.push_chunk(
            LogStream::Stdout,
            LogLevel::Info,
            "\rDownloading [#####] 100%\n",
        );

        assert_eq!(buf.len(), 2);
        assert_eq!(buf.lines()[0].stream, LogStream::Stdout);
        assert_eq!(buf.lines()[0].plain, "Downloading [#####] 100%");
        assert_eq!(buf.lines()[1].stream, LogStream::Stderr);
        assert_eq!(buf.lines()[1].plain, "WARN: retrying mirror");
        assert_eq!(buf.lines()[1].spans.len(), 1);
    }

    #[test]
    fn console_buffer_handles_crlf_and_ring_eviction() {
        let mut buf = ConsoleBuffer::with_limits(3, 1024);
        buf.push_chunk(LogStream::Stdout, LogLevel::Info, "row-0\r\nrow-1\r\n");
        buf.push_chunk(LogStream::Stdout, LogLevel::Info, "row-2\r");
        buf.push_chunk(LogStream::Stdout, LogLevel::Info, "\nrow-3\n");

        assert_eq!(buf.len(), 3);
        assert_eq!(buf.lines()[0].plain, "row-1");
        assert_eq!(buf.lines()[1].plain, "row-2");
        assert_eq!(buf.lines()[2].plain, "row-3");
        assert_eq!(buf.lines()[0].seq, 1);
        assert_eq!(buf.lines()[2].seq, 3);
    }

    #[test]
    fn console_buffer_persists_sgr_across_lines_and_exports_filtered() {
        let mut buf = ConsoleBuffer::new();
        buf.push_line(LogStream::Stdout, LogLevel::Info, "\x1b[32mgreen line 1");
        buf.push_line(LogStream::Stdout, LogLevel::Debug, "green line 2\x1b[0m");
        buf.push_line(LogStream::Stderr, LogLevel::Error, "fatal error");

        assert_eq!(buf.lines()[1].spans.len(), 1);
        assert_eq!(
            buf.lines()[1].spans[0].style.fg,
            Some(SpanColor::Token(Token::ANSI_GREEN))
        );

        let filter = ConsoleFilter {
            show_stdout: true,
            show_stderr: true,
            show_system: false,
            min_level: LogLevel::Info,
        };
        assert_eq!(
            buf.export_plain_text(filter, ""),
            "green line 1\nfatal error"
        );
        assert_eq!(buf.export_plain_text(filter, "fatal"), "fatal error");
    }

    #[test]
    fn terminal_state_search_navigation_and_selection_work() {
        let mut buf = ConsoleBuffer::new();
        buf.push_line(LogStream::Stdout, LogLevel::Info, "alpha one");
        buf.push_line(LogStream::Stdout, LogLevel::Info, "beta target");
        buf.push_line(LogStream::Stderr, LogLevel::Error, "gamma target");

        let desc = TerminalViewDesc::new(Rect::new(0.0, 0.0, 400.0, 200.0))
            .with_buffer(Arc::new(buf))
            .with_search_query("target");
        let mut state = TerminalViewState::new();
        state.refresh_cache(&desc);

        assert_eq!(state.visible_indices, vec![0, 1, 2]);
        assert_eq!(state.search_matches.len(), 2);
        assert_eq!(state.active_match, Some(0));
        assert_eq!(state.next_match(), Some(2));
        assert_eq!(state.prev_match(), Some(1));

        state.selection = Some(((0, 6), (1, 4)));
        assert_eq!(state.selected_text(&desc).as_deref(), Some("one\nbeta"));
        assert_eq!(
            state.all_visible_text(&desc),
            "alpha one\nbeta target\ngamma target"
        );
    }

    #[test]
    fn emit_terminal_view_registers_clip_and_ephemeral_scroll_area() {
        let mut buf = ConsoleBuffer::new();
        for i in 0..100 {
            buf.push_line(LogStream::Stdout, LogLevel::Info, &format!("line {i}"));
        }
        let desc = TerminalViewDesc::new(Rect::new(10.0, 20.0, 500.0, 200.0))
            .with_buffer(Arc::new(buf));
        let mut state = TerminalViewState::new();
        state.refresh_cache(&desc);

        let out = emit_terminal_view(42, &desc, &state, ControlState::default());
        assert_eq!(out.clips.len(), 1);
        assert_eq!(out.scroll_areas.len(), 1);
        assert_eq!(out.scroll_areas[0].id, TerminalViewState::scroll_key(42));
        assert_eq!(out.scroll_areas[0].persistence, ScrollPersistence::Ephemeral);
    }
}
