//! TerminalView：高性能虚拟化 ANSI 日志与终端视图。
//!
//! 提供：
//! - 有界环形缓冲区 [`ConsoleBuffer`]（行数与字节双上限、`stdout`/`stderr`/`system` 独立流装配、
//!   `\r\n` 归一化、裸 `\r` 同流原地覆写与跨行 ANSI SGR 样式延续）；
//! - 基于 [`FixedVirtualList`] 的 O(1) 可见行窗口计算、`GpuClipNode` 视口裁剪与
//!   `ScrollPersistence::Ephemeral` 垂直可滚动区域注册（ADR-0062）；
//! - 检索索引缓存（[`SearchMatcher`]）、多行/字符级文本选区提取、以及严格满足
//!   `stable_shape` 跨状态恒定图元数契约的彩色字形发射器 [`emit_terminal_view_with_colored_glyphs`]。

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

/// 终端行高：与只读代码块 `CODE_LINE_HEIGHT` 同档（20px，匹配 14px 正文）。
pub const TERMINAL_LINE_HEIGHT: f32 = 20.0;

/// 终端默认等宽字号（逻辑像素）。
pub const TERMINAL_DEFAULT_FONT_SIZE: f32 = 12.5;

/// 终端默认上下预渲染越界行数（overscan）。
pub const TERMINAL_DEFAULT_OVERSCAN: usize = 4;

/// 终端内容区上下内边距（逻辑像素）。
pub const TERMINAL_VERTICAL_PADDING: f32 = 8.0;

/// 终端行号边栏默认宽度（逻辑像素）。
pub const TERMINAL_GUTTER_WIDTH: f32 = 44.0;

/// [`ConsoleBuffer`] 默认最大保留行数。
pub const DEFAULT_CONSOLE_MAX_LINES: usize = 50_000;

/// [`ConsoleBuffer`] 默认最大保留字节数（32 MiB）。
pub const DEFAULT_CONSOLE_MAX_BYTES: usize = 32 * 1024 * 1024;

/// 日志输出流来源分类。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LogStream {
    /// 标准输出流（`stdout`）。
    #[default]
    Stdout,
    /// 标准错误流（`stderr`）。
    Stderr,
    /// 宿主/系统诊断消息流（`system`）。
    System,
}

/// 日志严重级别（按严重程度严格递增，支持 `>=` 过滤比较）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    /// 追踪级细粒度输出。
    Trace,
    /// 调试级输出。
    Debug,
    /// 常规信息级输出。
    #[default]
    Info,
    /// 警告级输出。
    Warn,
    /// 错误级输出。
    Error,
}

/// 终端日志过滤条件（流开关与最低严重级别）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConsoleFilter {
    /// 是否显示 `Stdout` 流。
    pub show_stdout: bool,
    /// 是否显示 `Stderr` 流。
    pub show_stderr: bool,
    /// 是否显示 `System` 流。
    pub show_system: bool,
    /// 允许显示的最低日志级别。
    pub min_level: LogLevel,
}

impl Default for ConsoleFilter {
    fn default() -> Self {
        Self::show_all()
    }
}

impl ConsoleFilter {
    /// 构造展示全部流与全部级别的默认过滤器。
    #[must_use]
    pub const fn show_all() -> Self {
        Self {
            show_stdout: true,
            show_stderr: true,
            show_system: true,
            min_level: LogLevel::Trace,
        }
    }

    /// 判断给定 `(stream, level)` 是否通过当前过滤条件。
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

/// 终端缓冲区中已解析的单个逻辑日志行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleLine {
    /// 单调递增行序列号（跨淘汰唯一）。
    pub seq: u64,
    /// 可选毫秒时间戳（UTC Unix 毫秒或会话相对毫秒）。
    pub timestamp_ms: Option<u64>,
    /// 所属输出流。
    pub stream: LogStream,
    /// 日志严重级别。
    pub level: LogLevel,
    /// 剥离 ANSI 控制序列后的纯 UTF-8 文本。
    pub plain: String,
    /// 对应 `plain` 字节范围的非默认 ANSI 样式片段列表。
    pub spans: Vec<AnsiSpan>,
}

impl ConsoleLine {
    /// 估算本行占用的堆内存字节数（用于 `ConsoleBuffer` 的 `max_bytes` 预算控制）。
    #[must_use]
    fn approx_bytes(&self) -> usize {
        self.plain.len() + self.spans.len() * core::mem::size_of::<AnsiSpan>()
    }
}

/// 单条输出流（`stdout` / `stderr` / `system`）独立维护的行装配状态。
///
/// 彼此隔离以确保 `stdout` 进度条的裸 `\r` 原地覆写绝不会破坏 `stderr` 警告行。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct StreamAssemblyState {
    /// 跨行延续的 ANSI SGR 样式状态。
    parser_style: AnsiStyle,
    /// 当前尚未被 `\n` 提交的活动行序列号。
    active_row_seq: Option<u64>,
    /// 活动行内下一次写入的字节偏移（用于裸 `\r` 原地覆写）。
    cursor_col_bytes: usize,
    /// 上一次 `push_chunk` 是否以 `\r` 结尾（用于跨 chunk 正确合并 `\r\n`）。
    trailing_cr: bool,
}

/// 有界环形终端日志缓冲区。
///
/// 支持 `max_lines`（默认 `50_000`）与 `max_bytes`（默认 `32 MiB`）双上限淘汰、
/// 单调递增 `seq` 与脏检查 `revision`、分流独立的 `\r` 原地覆写及跨行 ANSI SGR 延续。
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
    /// 使用默认上限（`50_000` 行 / `32 MiB`）创建空缓冲区。
    #[must_use]
    pub fn new() -> Self {
        Self::with_limits(DEFAULT_CONSOLE_MAX_LINES, DEFAULT_CONSOLE_MAX_BYTES)
    }

    /// 使用自定义行数与字节数上限创建空缓冲区。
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

    /// 向指定流追加原始字节块，自动处理 `\r\n`、裸 `\r` 原地覆写与跨行 SGR 样式延续。
    pub fn push_chunk(&mut self, stream: LogStream, level: LogLevel, chunk: &str) {
        if chunk.is_empty() {
            return;
        }

        let bytes = chunk.as_bytes();
        let mut pos = 0usize;

        // 若上一块以 `\r` 结尾：紧随 `\n` 视为普通 `\r\n` 换行提交，否则视为裸 `\r` 回到行首。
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

    /// 向指定流追加完整单行日志（无时间戳）。
    pub fn push_line(&mut self, stream: LogStream, level: LogLevel, raw: &str) {
        self.push_structured(stream, level, None, raw);
    }

    /// 向指定流追加带可选时间戳的完整单行结构化日志。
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

    /// 清空所有日志行与各流装配状态，并递增修订版本号。
    pub fn clear(&mut self) {
        self.lines.clear();
        self.total_bytes = 0;
        self.stdout_state = StreamAssemblyState::default();
        self.stderr_state = StreamAssemblyState::default();
        self.system_state = StreamAssemblyState::default();
        self.bump_revision();
    }

    /// 只读访问底层双端队列中的全部日志行。
    #[must_use]
    pub fn lines(&self) -> &VecDeque<ConsoleLine> {
        &self.lines
    }

    /// 当前缓冲日志行数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// 缓冲区是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// 缓冲区内容修订版本号（每次变更单调递增，供 O(1) 缓存脏检查）。
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// 当前缓冲区估算占用字节总数。
    #[must_use]
    pub const fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// 按过滤器与可选检索关键字导出纯文本日志（以 `\n` 拼接）。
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

    /// 访问指定输出流对应的装配状态。
    fn stream_state_mut(&mut self, stream: LogStream) -> &mut StreamAssemblyState {
        match stream {
            LogStream::Stdout => &mut self.stdout_state,
            LogStream::Stderr => &mut self.stderr_state,
            LogStream::System => &mut self.system_state,
        }
    }

    /// 按单调 `seq` 在 O(1) 内定位行索引。
    fn find_line_index_by_seq(&self, seq: u64) -> Option<usize> {
        let front = self.lines.front()?;
        let offset = seq.checked_sub(front.seq)? as usize;
        self.lines
            .get(offset)
            .filter(|line| line.seq == seq)
            .map(|_| offset)
    }

    /// 将单段不含换行符的文本写入目标流的活动行（原地覆写或新建活动行）。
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

    /// 提交当前流的活动行；若此前无活动行（如连续空行 `\n\n`），则补入一条空行。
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

    /// 维持行数与字节数双上限，必要时从队头淘汰最旧行并清理失效的活动行引用。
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

    /// 递增修订版本号。
    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

/// 将字节偏移向下对齐到合法的 UTF-8 字符边界。
fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// 在 `line` 的 `offset` 字节处按字符宽度原地覆写 `incoming`（保证 UTF-8 安全与样式片段对齐）。
///
/// 返回覆写完成后的新字节光标位置。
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

    // 1. 保留 `0..start` 前缀内的原有样式片段。
    for span in &line.spans {
        let s = span.range.start.min(start);
        let e = span.range.end.min(start);
        if e > s {
            push_coalesced_ansi_span(&mut new_spans, s..e, span.style);
        }
    }

    // 2. 插入新写入的样式片段（平移至 `start`）。
    for span in &incoming.spans {
        let s = start + span.range.start;
        let e = start + span.range.end;
        if e > s {
            push_coalesced_ansi_span(&mut new_spans, s..e, span.style);
        }
    }

    // 3. 保留 `end..` 后缀内的原有样式片段并按新中段长度平移。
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

/// 追加一条 [`AnsiSpan`] 并在与前一条紧邻且样式相同时自动合并。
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

/// 终端日志视图描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct TerminalViewDesc {
    pub rect: Rect,
    pub lines: Vec<String>,
    /// 空日志列表时可选显示的柔和占位提示文本（`None` 表示留空）。
    pub placeholder: Option<String>,
    pub follow_tail: bool,
    pub radius: f32,
    /// 可选共享环形日志缓冲区；设置后优先于 `lines`，避免每帧克隆日志数组。
    pub buffer: Option<Arc<ConsoleBuffer>>,
    /// 是否显示左侧行号边栏（默认 `true`）。
    pub show_line_numbers: bool,
    /// 是否为错误/警告/标准错误行绘制左侧流级别色条（默认 `true`）。
    pub show_stream_gutter: bool,
    /// 等宽正文字号（默认 `12.5`）。
    pub font_size: f32,
    /// 固定行高（默认 [`TERMINAL_LINE_HEIGHT`] = `20.0`）。
    pub line_height: f32,
    /// 局部缩放倍率（默认 `1.0`，钳制在 `0.5..=3.0`）。
    pub zoom: f32,
    /// 是否由调用方显式指定过行高（未显式设置时调整字号自动派生行高）。
    line_height_explicit: bool,
    /// 虚拟列表上下预渲染越界行数（默认 `4`）。
    pub overscan: usize,
    /// 流与日志级别过滤条件。
    pub filter: ConsoleFilter,
    /// 检索高亮关键字（空字符串表示关闭检索高亮）。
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
            // 圆角对齐 WinUI `ControlCornerRadius`（4），与代码块容器一致。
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

    /// 绑定共享 [`ConsoleBuffer`]（零每帧拷贝，支持完整 ANSI、流过滤与增量修订号）。
    #[must_use]
    pub fn with_buffer(mut self, buffer: Arc<ConsoleBuffer>) -> Self {
        self.buffer = Some(buffer);
        self
    }

    /// 开关自动跟随尾部新日志行为。
    #[must_use]
    pub const fn with_follow_tail(mut self, follow: bool) -> Self {
        self.follow_tail = follow;
        self
    }

    /// 设置流与严重级别过滤器。
    #[must_use]
    pub const fn with_filter(mut self, filter: ConsoleFilter) -> Self {
        self.filter = filter;
        self
    }

    /// 设置检索高亮查询关键字。
    #[must_use]
    pub fn with_search_query(mut self, query: impl Into<String>) -> Self {
        self.search_query = query.into();
        self
    }

    /// 开关左侧行号边栏显示。
    #[must_use]
    pub const fn with_line_numbers(mut self, show: bool) -> Self {
        self.show_line_numbers = show;
        self
    }

    /// 开关左侧流/级别色条指示器。
    #[must_use]
    pub const fn with_stream_gutter(mut self, show: bool) -> Self {
        self.show_stream_gutter = show;
        self
    }

    /// 设置空列表时的占位提示文本。
    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// 设置正文字号；若尚未显式调用 [`Self::with_line_height`]，按默认行高比自动派生行高。
    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        if !self.line_height_explicit && font_size.is_finite() && font_size > 0.0 {
            self.line_height =
                font_size * (TERMINAL_LINE_HEIGHT / TERMINAL_DEFAULT_FONT_SIZE);
        }
        self
    }

    /// 设置固定行高（显式覆盖自动派生行高）。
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
            TERMINAL_DEFAULT_FONT_SIZE
        };
        base * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的有效行号字号（逻辑像素）。
    #[must_use]
    pub fn effective_line_number_font_size(&self) -> f32 {
        let z = self.effective_zoom();
        (self.effective_font_size() - 0.5 * z).max(5.0)
    }

    /// 返回按局部缩放倍率联动后的垂直内边距（逻辑像素）。
    #[must_use]
    pub fn effective_vertical_padding(&self) -> f32 {
        TERMINAL_VERTICAL_PADDING * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的水平内边距（逻辑像素）。
    #[must_use]
    pub fn effective_horizontal_padding(&self) -> f32 {
        8.0 * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的容器圆角半径（逻辑像素）。
    #[must_use]
    pub fn effective_radius(&self) -> f32 {
        let base = if self.radius.is_finite() && self.radius >= 0.0 {
            self.radius
        } else {
            4.0
        };
        base * self.effective_zoom()
    }

    /// 计算内缩 1px 边框后的视口裁剪矩形。
    #[must_use]
    pub fn viewport_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + 1.0,
            self.rect.origin.y + 1.0,
            (self.rect.width() - 2.0).max(0.0),
            (self.rect.height() - 2.0).max(0.0),
        )
    }

    /// 计算在给定容器矩形下的有效单行高度（含局部缩放）。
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

    /// 计算左侧行号边栏实际宽度（按局部缩放与行数位数动态计算，隐藏时返回 `0.0`）。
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

/// 终端检索单行命中记录。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSearchMatch {
    /// 命中行在过滤后可见列表中的行号。
    pub visible_row: usize,
    /// 命中行在原始缓冲区或 `lines` 中的索引。
    pub source_row: usize,
    /// 命中子串在 `plain` 中的 UTF-8 字节区间列表。
    pub byte_ranges: Vec<Range<usize>>,
}

/// 终端视图持久化交互与缓存状态。
#[derive(Clone, Debug, PartialEq)]
pub struct TerminalViewState {
    /// 高精度垂直滚动偏移（逻辑像素，`f64` 避免 10 万行以上精度漂移）。
    pub scroll_y: f64,
    /// 当前是否处于自动跟随底部状态（用户向上滚动后自动暂停，回到底部或按 `End` 恢复）。
    pub follow_tail_active: bool,
    /// 当前聚焦/活动光标行（基于过滤后可见行索引）。
    pub cursor_line: usize,
    /// 可选文本选区 `((anchor_row, anchor_char_col), (head_row, head_char_col))`。
    pub selection: Option<((usize, usize), (usize, usize))>,
    /// 当前是否处于指针拖拽选区过程中。
    pub dragging_selection: bool,
    /// 上一帧可见行数（用于检测新日志到来并在 `follow_tail_active` 下自动贴底）。
    pub last_row_count: usize,
    /// 经 `ConsoleFilter` 过滤后的可见源行索引映射（可见行号 -> 源行号）。
    pub visible_indices: Vec<usize>,
    /// 当前检索查询命中的所有行与字节高亮区间。
    pub search_matches: Vec<TerminalSearchMatch>,
    /// 当前激活检索命中项下标（指向 `search_matches`）。
    pub active_match: Option<usize>,
    /// 缓存对应的数据源版本号。
    pub cached_revision: u64,
    /// 缓存对应的过滤条件。
    pub cached_filter: ConsoleFilter,
    /// 缓存对应的检索关键字。
    pub cached_query: String,
    /// 缓存是否已完成初始化。
    cached_valid: bool,
    /// 缓存对应的源总行数。
    cached_source_len: usize,
    /// 上次与运行时 `ScrollState` 同步的垂直偏移（用于区分滚动条输入与键盘/程序化滚动）。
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

    /// 派生该终端节点对应的稳定垂直滚动区域键（用于 `ScrollableArea` 与 `ScrollState`）。
    #[must_use]
    pub const fn scroll_key(node: u64) -> u64 {
        node ^ 0x5456_5343
    }

    /// 按实际生效行高更新垂直滚动偏移并自动钳制在合法内容范围内。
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

    /// 基于描述符当前的有效行高、垂直内边距与视口高度更新垂直滚动偏移。
    pub fn scroll_by_desc(&mut self, desc: &TerminalViewDesc, delta_y: f32) {
        let row_count = self.visible_row_count(desc);
        let line_h = desc.effective_line_height(desc.rect);
        let pad_y = desc.effective_vertical_padding();
        let viewport_h = f64::from(desc.viewport_rect().height().max(0.0));
        self.scroll_by_f64_with_padding(f64::from(delta_y), row_count, line_h, pad_y, viewport_h);
    }

    /// 高精度 `f64` 垂直滚动增量更新，并自动维护 `follow_tail_active`。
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

    /// 带显式垂直内边距的高精度 `f64` 垂直滚动增量更新，并自动维护 `follow_tail_active`。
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

    /// 按数据源版本号、过滤器与查询关键字按需刷新过滤索引与检索命中缓存（无变化时 O(1) 返回）。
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

    /// 缓存有效且与描述符匹配时返回 `true`。
    #[must_use]
    pub fn is_cache_fresh(&self, desc: &TerminalViewDesc) -> bool {
        let (rev, src_len) = source_fingerprint(desc);
        self.cached_valid
            && self.cached_revision == rev
            && self.cached_source_len == src_len
            && self.cached_filter == desc.filter
            && self.cached_query == desc.search_query
    }

    /// 计算当前可见行数（优先使用有效缓存，否则直接统计）。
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

    /// 定位到下一条检索命中并同步 `cursor_line`，返回命中的可见行索引。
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

    /// 定位到上一条检索命中并同步 `cursor_line`，返回命中的可见行索引。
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

    /// 按当前选区提取选中的纯文本（无 ANSI 转义码）；无选区或选区为空时返回 `None`。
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

    /// 提取当前过滤条件下所有可见行的纯文本（以 `\n` 拼接）。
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

    /// 在 `unbound-app` 发射前执行运行时 [`crate::scroll::ScrollState`] 与 [`TerminalViewState`] 的双向同步。
    ///
    /// - 当 `follow_tail_active` 为 `true` 且新行到来时，返回 `Some(max_scroll)` 以把运行时滚动条钉在底部；
    /// - 当运行时滚动条偏移变化时，同步写回 `self.scroll_y` 并自动更新 `follow_tail_active`；
    /// - 当键盘导航或程序化调用修改了 `self.scroll_y` 时，返回 `Some(clamped)` 以同步写回运行时 `ScrollState`。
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

        // 1. 处于自动跟随尾部且新日志到达（或首次挂载带 follow_tail）时，自动钉底。
        let grew = row_count > self.last_row_count;
        if self.follow_tail_active && desc.follow_tail && (grew || self.last_row_count == 0) {
            self.scroll_y = max_scroll;
            self.last_synced_runtime_scroll_y = max_scroll;
            self.last_row_count = row_count;
            return Some(max_scroll);
        }

        // 2. 运行时滚动条（滚轮 / 拖滑块 / 中键自动滚动）发生位移 -> 同步到终端状态。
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

        // 3. 键盘导航（PageUp / PageDown / Home / End / F3）或程序化滚动修改了 `self.scroll_y` -> 回写运行时。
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

/// 计算数据源的版本指纹 `(revision, source_len)`。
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

/// 收集当前可见行对应的源索引列表（优先复用新鲜缓存）。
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

/// 获取指定源行剥离 ANSI 后的纯文本。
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

/// 输出终端视图的图元与命中区域（无预塑形字形版本）。
#[must_use]
pub fn emit_terminal_view(
    node: u64,
    desc: &TerminalViewDesc,
    state: &TerminalViewState,
    control: ControlState,
) -> WidgetOutput {
    emit_terminal_view_with_colored_glyphs(node, desc, state, control, &[], &[])
}

/// 输出带单色文本字形的终端视图图元与命中区域（兼容旧版调用方）。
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

/// 输出支持完整 ANSI 彩色字形、行内装饰、裁剪与虚拟化滚动的终端视图图元与命中区域。
///
/// 严格满足 `stable_shape` 跨状态恒定图元数契约：背景、行号边栏、光标行高亮、选区槽位、
/// 外边框与焦点环始终无条件发射（非激活槽位将不透明度设为 `0.0`）。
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

    // 1. 终端背景：与只读代码块共用 CODE_BG / CODE_TEXT 令牌。
    out.primitives.push(surface(rect, radius, Token::CODE_BG, z));

    // 2. 视口裁剪节点（确保行号、高亮、装饰与长文本字形绝不溢出外框）。
    let viewport = desc.viewport_rect();
    let clip_idx = out.push_clip(GpuClipNode::from_aabb([
        viewport.origin.x,
        viewport.origin.y,
        viewport.max().x,
        viewport.max().y,
    ]));

    // 3. 虚拟列表几何与 ADR-0062 Ephemeral 垂直可滚动区域注册。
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

    // 4. 左侧行号边栏（始终发射以满足 stable_shape；关闭行号时置 0 透明度）。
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

    // 5. 当前光标行高亮（始终发射以满足 stable_shape）。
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

    // 6. 选区高亮槽位（始终发射以满足 stable_shape；无选区或禁用时置 0 透明度）。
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

    // 7. 可见行的流/级别左侧色条（O(visible)，仅依赖缓冲区内容而不依赖 ControlState）。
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

    // 8. 片段级行内装饰（ANSI 背景、下划线、删除线、检索命中高亮），全部裁剪在视口内。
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

    // 9. 彩色 ANSI 字形四边形（单 GPU 批次，支持主题令牌与 256/TrueColor DIRECT_RGBA_FILL）。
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

    // 10. 外边框：1px `ControlStrokeColorDefault`（始终发射）。
    out.primitives.push(outlined(
        rect,
        radius,
        Token::NONE,
        Token::CONTROL_STROKE,
        1.0,
        0.0,
        z + 4,
    ));

    // 11. 声明式键盘焦点视觉（由统一 Focus Adorner Pass 在顶层绘制双层焦点框）。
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
