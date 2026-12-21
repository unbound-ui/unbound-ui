//! Windows Community Toolkit 风格 Markdown 富文本渲染控件（`MarkdownTextBlock`）。
//!
//! 提供独立的块级/行内 Markdown 解析器（[`parse_markdown_document`]），支持标题（H1–H6）、
//! 段落、有序/无序列表、围栏代码块、引用块、Markdown 表格、水平分割线以及行内加粗、
//! 斜体、代码与链接；配合 [`MarkdownTextBlockState`] 支持纯文本选区复制提取
//! （[`MarkdownTextBlockState::selected_plain_text`]）与链接点击命中测试。

use std::ops::Range;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::syntax::{
    LineHighlightState, SyntaxLanguage, highlight_line_stateful, spans_to_text_spans,
};
use unbound_text::{GlyphQuad, SpanColor, TextStyle};
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::primitive::{glyphs as emit_glyphs, glyphs_colored, outlined, surface, surface_colored};
use crate::rich_text::{HEADING_SCALE, RICH_TEXT_SIZE};
use crate::rich_text_line::{ColoredGlyphQuad, RichTextLineDesc, SpanDecoration};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput, sanitize_widget_zoom};

/// 默认正文行高（逻辑像素）。
pub const MARKDOWN_LINE_HEIGHT: f32 = 22.0;
/// 默认块间距（逻辑像素）。
pub const MARKDOWN_BLOCK_GAP: f32 = 10.0;
/// 默认列表与引用块左缩进（逻辑像素）。
pub const MARKDOWN_INDENT: f32 = 20.0;
/// 估算单字符平均宽度（用于无文本塑形器时的链接热区与选区近似布局）。
const APPROX_CHAR_WIDTH: f32 = 7.5;
/// 块容器圆角半径（对齐 WinUI 3 `ControlCornerRadius = 4`）。
const BLOCK_RADIUS: f32 = 4.0;
/// 表格单行默认高度（逻辑像素）。
const TABLE_ROW_HEIGHT: f32 = 28.0;

/// 生成 Markdown 链接子热区的确定性节点 ID。
#[must_use]
pub const fn markdown_link_node(node: u64, link_id: u32) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x6D00_0000 | link_id as u64)
}

/// Markdown 表格列对齐方式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MarkdownAlignment {
    /// 左对齐（默认）。
    #[default]
    Left,
    /// 居中对齐。
    Center,
    /// 右对齐。
    Right,
}

/// Markdown 行内片段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownInline {
    /// 普通文本。
    Text(String),
    /// 加粗文本（`**text**` 或 `__text__`）。
    Bold(String),
    /// 斜体文本（`*text*` 或 `_text_`）。
    Italic(String),
    /// 行内代码（`` `code` ``）。
    Code(String),
    /// 超链接（`[label](url)`）。
    Link {
        /// 链接显示文本。
        label: String,
        /// 链接目标地址。
        url: String,
        /// 文档内唯一链接编号（从 1 开始递增）。
        link_id: u32,
    },
}

impl MarkdownInline {
    /// 返回该行内片段对应的可见纯文本。
    #[must_use]
    pub fn plain_text(&self) -> &str {
        match self {
            Self::Text(s) | Self::Bold(s) | Self::Italic(s) | Self::Code(s) => s.as_str(),
            Self::Link { label, .. } => label.as_str(),
        }
    }
}

/// 已解析的 Markdown 块级节点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkdownBlock {
    /// ATX 标题（`level` 范围 `1..=6`）。
    Heading {
        /// 标题级别（1 至 6）。
        level: u8,
        /// 行内片段列表。
        inlines: Vec<MarkdownInline>,
    },
    /// 普通段落。
    Paragraph {
        /// 行内片段列表。
        inlines: Vec<MarkdownInline>,
    },
    /// 有序或无序列表。
    List {
        /// `true` 表示有序列表，`false` 表示无序列表。
        ordered: bool,
        /// 有序列表起始编号（无序列表为 1）。
        start: u32,
        /// 每个列表项对应的行内片段序列。
        items: Vec<Vec<MarkdownInline>>,
    },
    /// 围栏代码块（`` ```lang ... ``` ``）。
    CodeBlock {
        /// 可选语言标识（如 `"rust"`）。
        language: Option<String>,
        /// 原始代码内容。
        code: String,
    },
    /// 引用块（`> ...`）。
    BlockQuote {
        /// 行内片段列表。
        inlines: Vec<MarkdownInline>,
    },
    /// Markdown 管道表格。
    Table {
        /// 表头各列行内片段。
        headers: Vec<Vec<MarkdownInline>>,
        /// 各列对齐方式。
        alignments: Vec<MarkdownAlignment>,
        /// 数据行集合（每行包含各列的行内片段）。
        rows: Vec<Vec<Vec<MarkdownInline>>>,
    },
    /// 水平分割线（`---` / `***` / `___`）。
    ThematicBreak,
}

/// 文档内已索引的超链接元数据。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownLink {
    /// 文档内唯一链接编号。
    pub id: u32,
    /// 链接可见标签。
    pub label: String,
    /// 链接目标 URL。
    pub url: String,
    /// 所在块索引。
    pub block_index: usize,
    /// 在整篇文档纯文本缓存中的字节范围。
    pub plain_range: Range<usize>,
}

/// 布局完成后的链接可点击热区。
#[derive(Clone, Debug, PartialEq)]
pub struct MarkdownLinkRect {
    /// 链接元数据。
    pub link: MarkdownLink,
    /// 链接命中矩形。
    pub rect: Rect,
}

/// `MarkdownTextBlock` 布局结果。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkdownLayout {
    /// 每个块对应的布局矩形（与 `blocks` 一一对应）。
    pub block_rects: Vec<Rect>,
    /// 所有可见链接的命中热区。
    pub link_rects: Vec<MarkdownLinkRect>,
    /// 文档总内容高度。
    pub content_height: f32,
}

impl MarkdownBlock {
    /// 提取当前块的纯文本（去除 Markdown 语法标记）。
    #[must_use]
    pub fn plain_text(&self) -> String {
        match self {
            Self::Heading { inlines, .. }
            | Self::Paragraph { inlines }
            | Self::BlockQuote { inlines } => collect_inlines_plain_text(inlines),
            Self::List {
                ordered,
                start,
                items,
            } => {
                let mut out = String::new();
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        out.push('\n');
                    }
                    if *ordered {
                        let num = start.saturating_add(idx as u32);
                        out.push_str(&format!("{num}. "));
                    } else {
                        out.push_str("- ");
                    }
                    out.push_str(&collect_inlines_plain_text(item));
                }
                out
            }
            Self::CodeBlock { code, .. } => code.clone(),
            Self::Table { headers, rows, .. } => {
                let mut out = String::new();
                for (col_idx, cell) in headers.iter().enumerate() {
                    if col_idx > 0 {
                        out.push('\t');
                    }
                    out.push_str(&collect_inlines_plain_text(cell));
                }
                for row in rows {
                    out.push('\n');
                    for (col_idx, cell) in row.iter().enumerate() {
                        if col_idx > 0 {
                            out.push('\t');
                        }
                        out.push_str(&collect_inlines_plain_text(cell));
                    }
                }
                out
            }
            Self::ThematicBreak => String::new(),
        }
    }

    /// 估算当前块的布局高度（逻辑像素，不考虑容器折行，按 `line_height` 相对默认行高推导缩放比例）。
    #[must_use]
    pub fn estimated_height(&self, line_height: f32) -> f32 {
        let safe_lh = if line_height.is_finite() && line_height > 0.0 {
            line_height
        } else {
            MARKDOWN_LINE_HEIGHT
        };
        let inferred_zoom = sanitize_widget_zoom(safe_lh / MARKDOWN_LINE_HEIGHT);
        self.estimated_height_for_width(safe_lh, inferred_zoom, f32::INFINITY)
    }

    /// 结合容器可用宽度、有效行高与局部缩放倍率估算当前块的布局高度（含折行估算，避免缩放后块重叠）。
    #[must_use]
    pub fn estimated_height_for_width(
        &self,
        line_height: f32,
        zoom: f32,
        available_width: f32,
    ) -> f32 {
        let z = sanitize_widget_zoom(zoom);
        let base_lh = if line_height.is_finite() && line_height > 0.0 {
            line_height
        } else {
            MARKDOWN_LINE_HEIGHT * z
        }
        .max(8.0 * z);
        let char_w = (APPROX_CHAR_WIDTH * z).max(2.0);
        match self {
            Self::Heading { level, inlines } => {
                let scale = HEADING_SCALE[((*level).clamp(1, 6) - 1) as usize];
                let heading_lh = (RICH_TEXT_SIZE * z * scale * 1.35).max(base_lh);
                let lines = wrapped_line_count(
                    inlines_char_count(inlines),
                    available_width,
                    char_w * scale,
                );
                (lines as f32) * heading_lh
            }
            Self::Paragraph { inlines } => {
                let lines = wrapped_line_count(inlines_char_count(inlines), available_width, char_w);
                (lines as f32) * base_lh
            }
            Self::BlockQuote { inlines } => {
                let lines = wrapped_line_count(inlines_char_count(inlines), available_width, char_w);
                (lines as f32) * base_lh + 12.0 * z
            }
            Self::List { items, .. } => {
                let total_lines: usize = if items.is_empty() {
                    1
                } else {
                    items
                        .iter()
                        .map(|item| {
                            wrapped_line_count(inlines_char_count(item), available_width, char_w)
                        })
                        .sum()
                };
                (total_lines.max(1) as f32) * base_lh
            }
            Self::CodeBlock { code, .. } => {
                let lines = code.lines().count().max(1) as f32;
                lines * base_lh + 16.0 * z
            }
            Self::Table { rows, .. } => ((rows.len() + 1) as f32) * (TABLE_ROW_HEIGHT * z),
            Self::ThematicBreak => 12.0 * z,
        }
    }
}

/// 解析 Markdown 源文本为结构化块列表。
///
/// 支持 ATX 标题（H1–H6）、段落、有序/无序列表、围栏代码块、引用块、
/// Markdown 表格、水平分割线以及行内加粗、斜体、代码与链接。
#[must_use]
pub fn parse_markdown_document(source: &str) -> Vec<MarkdownBlock> {
    let lines: Vec<&str> = source.lines().collect();
    let mut blocks = Vec::new();
    let mut next_link_id = 1u32;
    let mut idx = 0usize;

    while idx < lines.len() {
        let raw = lines[idx];
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            idx += 1;
            continue;
        }

        // 1. 围栏代码块。
        if let Some(fence_rest) = trimmed.strip_prefix("```") {
            let lang_str = fence_rest.trim();
            let language = (!lang_str.is_empty()).then(|| lang_str.to_owned());
            idx += 1;
            let mut code_lines = Vec::new();
            while idx < lines.len() {
                if lines[idx].trim().starts_with("```") {
                    idx += 1;
                    break;
                }
                code_lines.push(lines[idx]);
                idx += 1;
            }
            blocks.push(MarkdownBlock::CodeBlock {
                language,
                code: code_lines.join("\n"),
            });
            continue;
        }

        // 2. 水平分割线（须在列表判定之前，避免 `---` 或 `***` 被误判）。
        if is_thematic_break(trimmed) {
            blocks.push(MarkdownBlock::ThematicBreak);
            idx += 1;
            continue;
        }

        // 3. ATX 标题（H1–H6）。
        if let Some((level, heading_text)) = parse_heading_line(trimmed) {
            let inlines = parse_inline_markdown(heading_text, &mut next_link_id);
            blocks.push(MarkdownBlock::Heading { level, inlines });
            idx += 1;
            continue;
        }

        // 4. Markdown 表格（表头行 + 对齐分隔行 + 数据行）。
        if idx + 1 < lines.len() {
            if let Some(alignments) = parse_table_separator(lines[idx + 1]) {
                let header_cells = split_table_row(raw);
                if !header_cells.is_empty() && header_cells.len() == alignments.len() {
                    let headers = header_cells
                        .into_iter()
                        .map(|cell| parse_inline_markdown(cell, &mut next_link_id))
                        .collect();
                    idx += 2;
                    let mut rows = Vec::new();
                    while idx < lines.len() {
                        let row_trimmed = lines[idx].trim();
                        if row_trimmed.is_empty() || !row_trimmed.contains('|') {
                            break;
                        }
                        let raw_cells = split_table_row(lines[idx]);
                        if raw_cells.is_empty() {
                            break;
                        }
                        let mut parsed_row = Vec::with_capacity(alignments.len());
                        for col in 0..alignments.len() {
                            let cell_text = raw_cells.get(col).copied().unwrap_or("");
                            parsed_row.push(parse_inline_markdown(cell_text, &mut next_link_id));
                        }
                        rows.push(parsed_row);
                        idx += 1;
                    }
                    blocks.push(MarkdownBlock::Table {
                        headers,
                        alignments,
                        rows,
                    });
                    continue;
                }
            }
        }

        // 5. 引用块（合并连续 `>` 行）。
        if trimmed.starts_with('>') {
            let mut quote_lines = Vec::new();
            while idx < lines.len() {
                let q = lines[idx].trim();
                if let Some(rest) = q.strip_prefix('>') {
                    quote_lines.push(rest.strip_prefix(' ').unwrap_or(rest));
                    idx += 1;
                } else {
                    break;
                }
            }
            let joined = quote_lines.join("\n");
            let inlines = parse_inline_markdown(&joined, &mut next_link_id);
            blocks.push(MarkdownBlock::BlockQuote { inlines });
            continue;
        }

        // 6. 无序列表。
        if let Some(first_item) = strip_unordered_list_prefix(trimmed) {
            let mut items = vec![parse_inline_markdown(first_item, &mut next_link_id)];
            idx += 1;
            while idx < lines.len() {
                let next_trimmed = lines[idx].trim();
                if let Some(item_text) = strip_unordered_list_prefix(next_trimmed) {
                    items.push(parse_inline_markdown(item_text, &mut next_link_id));
                    idx += 1;
                } else {
                    break;
                }
            }
            blocks.push(MarkdownBlock::List {
                ordered: false,
                start: 1,
                items,
            });
            continue;
        }

        // 7. 有序列表。
        if let Some((start_num, first_item)) = strip_ordered_list_prefix(trimmed) {
            let mut items = vec![parse_inline_markdown(first_item, &mut next_link_id)];
            idx += 1;
            while idx < lines.len() {
                let next_trimmed = lines[idx].trim();
                if let Some((_, item_text)) = strip_ordered_list_prefix(next_trimmed) {
                    items.push(parse_inline_markdown(item_text, &mut next_link_id));
                    idx += 1;
                } else {
                    break;
                }
            }
            blocks.push(MarkdownBlock::List {
                ordered: true,
                start: start_num,
                items,
            });
            continue;
        }

        // 8. 普通段落（合并连续普通文本行直至空行或新块起始符）。
        let mut para_lines = vec![trimmed];
        idx += 1;
        while idx < lines.len() {
            let next_trimmed = lines[idx].trim();
            if next_trimmed.is_empty()
                || next_trimmed.starts_with("```")
                || is_thematic_break(next_trimmed)
                || parse_heading_line(next_trimmed).is_some()
                || next_trimmed.starts_with('>')
                || strip_unordered_list_prefix(next_trimmed).is_some()
                || strip_ordered_list_prefix(next_trimmed).is_some()
                || (idx + 1 < lines.len() && parse_table_separator(lines[idx + 1]).is_some())
            {
                break;
            }
            para_lines.push(next_trimmed);
            idx += 1;
        }
        let joined = para_lines.join(" ");
        let inlines = parse_inline_markdown(&joined, &mut next_link_id);
        blocks.push(MarkdownBlock::Paragraph { inlines });
    }

    blocks
}

/// 解析单段文本内的行内 Markdown 语法（加粗、斜体、行内代码、超链接）。
#[must_use]
#[expect(
    clippy::string_slice,
    reason = "inline markdown parser advances idx strictly by char::len_utf8 and ASCII marker offsets"
)]
pub fn parse_inline_markdown(text: &str, next_link_id: &mut u32) -> Vec<MarkdownInline> {
    let mut out = Vec::new();
    let mut plain_start = 0usize;
    let mut idx = 0usize;

    while idx < text.len() {
        let rest = &text[idx..];

        // 行内代码：`...`
        if let Some(after_tick) = rest.strip_prefix('`') {
            if let Some(close) = after_tick.find('`') {
                push_inline_text(&mut out, &text[plain_start..idx]);
                out.push(MarkdownInline::Code(after_tick[..close].to_owned()));
                idx += 1 + close + 1;
                plain_start = idx;
                continue;
            }
        }

        // 超链接：[label](url)
        if let Some(after_open) = rest.strip_prefix('[') {
            if let Some(close_bracket) = after_open.find(']') {
                let after_bracket = &after_open[close_bracket + 1..];
                if let Some(after_paren) = after_bracket.strip_prefix('(') {
                    if let Some(close_paren) = after_paren.find(')') {
                        push_inline_text(&mut out, &text[plain_start..idx]);
                        let id = *next_link_id;
                        *next_link_id = next_link_id.saturating_add(1);
                        out.push(MarkdownInline::Link {
                            label: after_open[..close_bracket].to_owned(),
                            url: after_paren[..close_paren].to_owned(),
                            link_id: id,
                        });
                        idx += 1 + close_bracket + 2 + close_paren + 1;
                        plain_start = idx;
                        continue;
                    }
                }
            }
        }

        // 加粗：**...** 或 __...__
        if let Some(after_bold) = rest.strip_prefix("**") {
            if let Some(close) = after_bold.find("**") {
                if close > 0 {
                    push_inline_text(&mut out, &text[plain_start..idx]);
                    out.push(MarkdownInline::Bold(after_bold[..close].to_owned()));
                    idx += 2 + close + 2;
                    plain_start = idx;
                    continue;
                }
            }
        }
        if let Some(after_bold) = rest.strip_prefix("__") {
            if let Some(close) = after_bold.find("__") {
                if close > 0 {
                    push_inline_text(&mut out, &text[plain_start..idx]);
                    out.push(MarkdownInline::Bold(after_bold[..close].to_owned()));
                    idx += 2 + close + 2;
                    plain_start = idx;
                    continue;
                }
            }
        }

        // 斜体：*...* 或 _..._
        if let Some(after_italic) = rest.strip_prefix('*') {
            if !after_italic.starts_with('*') {
                if let Some(close) = after_italic.find('*') {
                    if close > 0 {
                        push_inline_text(&mut out, &text[plain_start..idx]);
                        out.push(MarkdownInline::Italic(after_italic[..close].to_owned()));
                        idx += 1 + close + 1;
                        plain_start = idx;
                        continue;
                    }
                }
            }
        }
        if let Some(after_italic) = rest.strip_prefix('_') {
            if !after_italic.starts_with('_') {
                if let Some(close) = after_italic.find('_') {
                    if close > 0 {
                        push_inline_text(&mut out, &text[plain_start..idx]);
                        out.push(MarkdownInline::Italic(after_italic[..close].to_owned()));
                        idx += 1 + close + 1;
                        plain_start = idx;
                        continue;
                    }
                }
            }
        }

        idx += rest.chars().next().map_or(1, char::len_utf8);
    }

    push_inline_text(&mut out, &text[plain_start..]);
    out
}

fn push_inline_text(out: &mut Vec<MarkdownInline>, slice: &str) {
    if !slice.is_empty() {
        out.push(MarkdownInline::Text(slice.to_owned()));
    }
}

fn collect_inlines_plain_text(inlines: &[MarkdownInline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        out.push_str(inline.plain_text());
    }
    out
}

fn is_thematic_break(trimmed: &str) -> bool {
    let mut marker: Option<char> = None;
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if matches!(ch, '-' | '*' | '_') {
            match marker {
                None => {
                    marker = Some(ch);
                    count = 1;
                }
                Some(m) if m == ch => count += 1,
                Some(_) => return false,
            }
        } else {
            return false;
        }
    }
    count >= 3
}

fn parse_heading_line(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = trimmed.get(hashes..)?.strip_prefix(' ')?;
    let cleaned = rest.trim_end_matches('#').trim();
    Some((hashes as u8, cleaned))
}

fn strip_unordered_list_prefix(trimmed: &str) -> Option<&str> {
    trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
}

fn strip_ordered_list_prefix(trimmed: &str) -> Option<(u32, &str)> {
    let digits_len = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digits_len == 0 {
        return None;
    }
    let num: u32 = trimmed.get(..digits_len)?.parse().ok()?;
    let rest = trimmed.get(digits_len..)?.strip_prefix(". ")?;
    Some((num, rest))
}

fn split_table_row(line: &str) -> Vec<&str> {
    let mut s = line.trim();
    if let Some(stripped) = s.strip_prefix('|') {
        s = stripped;
    }
    if let Some(stripped) = s.strip_suffix('|') {
        s = stripped;
    }
    if s.is_empty() {
        return Vec::new();
    }
    s.split('|').map(str::trim).collect()
}

fn parse_table_separator(line: &str) -> Option<Vec<MarkdownAlignment>> {
    let trimmed = line.trim();
    if !trimmed.contains('|') && !trimmed.contains('-') {
        return None;
    }
    let cells = split_table_row(trimmed);
    if cells.is_empty() {
        return None;
    }
    let mut alignments = Vec::with_capacity(cells.len());
    for cell in cells {
        if cell.len() < 3 {
            return None;
        }
        let left_colon = cell.starts_with(':');
        let right_colon = cell.ends_with(':');
        let core = cell.trim_matches(':');
        if core.len() < 3 || !core.chars().all(|c| c == '-') {
            return None;
        }
        let align = match (left_colon, right_colon) {
            (true, true) => MarkdownAlignment::Center,
            (false, true) => MarkdownAlignment::Right,
            _ => MarkdownAlignment::Left,
        };
        alignments.push(align);
    }
    Some(alignments)
}

/// `MarkdownTextBlock` 交互状态机。
///
/// 维护已解析块列表、纯文本缓存、字符选区（支持复制提取）与链接索引/点击命中记录。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkdownTextBlockState {
    blocks: Vec<MarkdownBlock>,
    plain_text_cache: String,
    links: Vec<MarkdownLink>,
    selection_anchor: Option<usize>,
    selection_focus: Option<usize>,
    hovered_link_id: Option<u32>,
    last_clicked_link: Option<MarkdownLink>,
}

impl MarkdownTextBlockState {
    /// 从 Markdown 源字符串构造状态机。
    #[must_use]
    pub fn from_markdown(source: &str) -> Self {
        let mut state = Self::default();
        state.set_markdown(source);
        state
    }

    /// 重新解析 Markdown 源文本并重置选区与链接命中状态。
    pub fn set_markdown(&mut self, source: &str) {
        self.blocks = parse_markdown_document(source);
        self.rebuild_plain_text_and_links();
        self.selection_anchor = None;
        self.selection_focus = None;
        self.hovered_link_id = None;
        self.last_clicked_link = None;
    }

    /// 返回解析后的块列表。
    #[must_use]
    pub fn blocks(&self) -> &[MarkdownBlock] {
        &self.blocks
    }

    /// 返回展平后的文档纯文本。
    #[must_use]
    pub fn plain_text(&self) -> &str {
        &self.plain_text_cache
    }

    /// 返回文档内所有已解析的超链接列表。
    #[must_use]
    pub fn links(&self) -> &[MarkdownLink] {
        &self.links
    }

    /// 设置文本选区（自动对齐到合法 UTF-8 字符边界，支持反向拖拽选区）。
    pub fn set_selection(&mut self, anchor: usize, focus: usize) {
        let a = snap_to_char_boundary(&self.plain_text_cache, anchor);
        let f = snap_to_char_boundary(&self.plain_text_cache, focus);
        self.selection_anchor = Some(a);
        self.selection_focus = Some(f);
    }

    /// 全选文档纯文本。
    pub fn select_all(&mut self) {
        if !self.plain_text_cache.is_empty() {
            self.selection_anchor = Some(0);
            self.selection_focus = Some(self.plain_text_cache.len());
        }
    }

    /// 清除当前文本选区。
    pub fn clear_selection(&mut self) {
        self.selection_anchor = None;
        self.selection_focus = None;
    }

    /// 返回归一化后的非空选区字节范围。
    #[must_use]
    pub fn selection_range(&self) -> Option<Range<usize>> {
        let (a, f) = (self.selection_anchor?, self.selection_focus?);
        let start = a.min(f);
        let end = a.max(f);
        (end > start).then_some(start..end)
    }

    /// 提取当前选区对应的纯文本切片（供复制命令写入剪贴板）。
    #[must_use]
    pub fn selected_plain_text(&self) -> Option<&str> {
        let range = self.selection_range()?;
        self.plain_text_cache.get(range)
    }

    /// 按纯文本字节偏移查询命中的超链接。
    #[must_use]
    pub fn link_at_offset(&self, plain_offset: usize) -> Option<&MarkdownLink> {
        self.links
            .iter()
            .find(|link| link.plain_range.contains(&plain_offset))
    }

    /// 按屏幕坐标在布局结果中查询命中的超链接。
    #[must_use]
    pub fn hit_test_link<'a>(
        &self,
        point: Vec2,
        layout: &'a MarkdownLayout,
    ) -> Option<&'a MarkdownLink> {
        layout
            .link_rects
            .iter()
            .find(|entry| entry.rect.contains_point(point))
            .map(|entry| &entry.link)
    }

    /// 更新当前指针悬停链接并返回悬停链接 ID。
    pub fn update_hover(&mut self, point: Vec2, layout: &MarkdownLayout) -> Option<u32> {
        self.hovered_link_id = self.hit_test_link(point, layout).map(|link| link.id);
        self.hovered_link_id
    }

    /// 返回当前悬停的链接 ID。
    #[must_use]
    pub const fn hovered_link_id(&self) -> Option<u32> {
        self.hovered_link_id
    }

    /// 在指定坐标执行链接点击命中；若命中则记录并返回该链接元数据。
    pub fn click_link_at(&mut self, point: Vec2, layout: &MarkdownLayout) -> Option<MarkdownLink> {
        let hit = self.hit_test_link(point, layout).cloned();
        if let Some(ref link) = hit {
            self.last_clicked_link = Some(link.clone());
        }
        hit
    }

    /// 返回最近一次点击命中的链接。
    #[must_use]
    pub fn last_clicked_link(&self) -> Option<&MarkdownLink> {
        self.last_clicked_link.as_ref()
    }

    fn rebuild_plain_text_and_links(&mut self) {
        self.plain_text_cache.clear();
        self.links.clear();

        for (block_index, block) in self.blocks.iter().enumerate() {
            if !self.plain_text_cache.is_empty() && !matches!(block, MarkdownBlock::ThematicBreak) {
                self.plain_text_cache.push('\n');
            }
            match block {
                MarkdownBlock::Heading { inlines, .. }
                | MarkdownBlock::Paragraph { inlines }
                | MarkdownBlock::BlockQuote { inlines } => {
                    append_inlines_with_links(
                        inlines,
                        block_index,
                        &mut self.plain_text_cache,
                        &mut self.links,
                    );
                }
                MarkdownBlock::List {
                    ordered,
                    start,
                    items,
                } => {
                    for (idx, item) in items.iter().enumerate() {
                        if idx > 0 {
                            self.plain_text_cache.push('\n');
                        }
                        if *ordered {
                            let num = start.saturating_add(idx as u32);
                            self.plain_text_cache.push_str(&format!("{num}. "));
                        } else {
                            self.plain_text_cache.push_str("- ");
                        }
                        append_inlines_with_links(
                            item,
                            block_index,
                            &mut self.plain_text_cache,
                            &mut self.links,
                        );
                    }
                }
                MarkdownBlock::CodeBlock { code, .. } => {
                    self.plain_text_cache.push_str(code);
                }
                MarkdownBlock::Table { headers, rows, .. } => {
                    for (col_idx, cell) in headers.iter().enumerate() {
                        if col_idx > 0 {
                            self.plain_text_cache.push('\t');
                        }
                        append_inlines_with_links(
                            cell,
                            block_index,
                            &mut self.plain_text_cache,
                            &mut self.links,
                        );
                    }
                    for row in rows {
                        self.plain_text_cache.push('\n');
                        for (col_idx, cell) in row.iter().enumerate() {
                            if col_idx > 0 {
                                self.plain_text_cache.push('\t');
                            }
                            append_inlines_with_links(
                                cell,
                                block_index,
                                &mut self.plain_text_cache,
                                &mut self.links,
                            );
                        }
                    }
                }
                MarkdownBlock::ThematicBreak => {}
            }
        }
    }
}

fn append_inlines_with_links(
    inlines: &[MarkdownInline],
    block_index: usize,
    plain_buf: &mut String,
    links: &mut Vec<MarkdownLink>,
) {
    for inline in inlines {
        match inline {
            MarkdownInline::Link {
                label,
                url,
                link_id,
            } => {
                let start = plain_buf.len();
                plain_buf.push_str(label);
                let end = plain_buf.len();
                links.push(MarkdownLink {
                    id: *link_id,
                    label: label.clone(),
                    url: url.clone(),
                    block_index,
                    plain_range: start..end,
                });
            }
            other => plain_buf.push_str(other.plain_text()),
        }
    }
}

fn inlines_char_count(inlines: &[MarkdownInline]) -> usize {
    inlines
        .iter()
        .map(|inline| inline.plain_text().chars().count())
        .sum()
}

fn wrapped_line_count(char_count: usize, available_width: f32, approx_char_w: f32) -> usize {
    if !available_width.is_finite() || available_width <= 0.0 || char_count == 0 {
        return 1;
    }
    let cols = (available_width / approx_char_w.max(1.0)).floor().max(1.0) as usize;
    char_count.div_ceil(cols).max(1)
}

fn snap_to_char_boundary(s: &str, byte_idx: usize) -> usize {
    let mut idx = byte_idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// `MarkdownTextBlock` 的纯数据描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct MarkdownTextBlockDesc {
    /// 控件内容区域矩形。
    pub rect: Rect,
    /// 块间垂直间距。
    pub block_gap: f32,
    /// 正文行高。
    pub line_height: f32,
    /// 列表与引用块左缩进。
    pub indent: f32,
    /// 局部缩放倍率（默认 `1.0`，钳制在 `0.5..=3.0`）。
    pub zoom: f32,
    /// 无障碍名称。
    pub label: String,
    /// 绘制深度键。
    pub z: u16,
}

impl MarkdownTextBlockDesc {
    /// 创建默认 Markdown 文本块描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            block_gap: MARKDOWN_BLOCK_GAP,
            line_height: MARKDOWN_LINE_HEIGHT,
            indent: MARKDOWN_INDENT,
            zoom: 1.0,
            label: "Markdown Document".to_owned(),
            z: 500,
        }
    }

    /// 设置块间垂直间距。
    #[must_use]
    pub const fn with_block_gap(mut self, gap: f32) -> Self {
        self.block_gap = gap;
        self
    }

    /// 设置正文行高。
    #[must_use]
    pub const fn with_line_height(mut self, line_height: f32) -> Self {
        self.line_height = line_height;
        self
    }

    /// 设置列表与引用块左缩进。
    #[must_use]
    pub const fn with_indent(mut self, indent: f32) -> Self {
        self.indent = indent;
        self
    }

    /// 设置无障碍名称。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置绘制深度键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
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

    /// 返回缩放后的正文字号（逻辑像素）。
    #[must_use]
    pub fn effective_font_size(&self) -> f32 {
        RICH_TEXT_SIZE * self.effective_zoom()
    }

    /// 返回缩放后的标题字号（逻辑像素）。
    #[must_use]
    pub fn effective_heading_font_size(&self, level: u8) -> f32 {
        let scale = HEADING_SCALE[(level.clamp(1, 6) - 1) as usize];
        self.effective_font_size() * scale
    }

    /// 返回缩放后的围栏代码块字号（逻辑像素）。
    #[must_use]
    pub fn effective_code_font_size(&self) -> f32 {
        ((RICH_TEXT_SIZE - 1.5).max(11.0) * self.effective_zoom()).max(5.5)
    }

    /// 返回缩放后的正文行高（逻辑像素）。
    #[must_use]
    pub fn effective_line_height(&self) -> f32 {
        let base = if self.line_height.is_finite() && self.line_height > 0.0 {
            self.line_height
        } else {
            MARKDOWN_LINE_HEIGHT
        };
        base * self.effective_zoom()
    }

    /// 返回缩放后的块间垂直间距（逻辑像素）。
    #[must_use]
    pub fn effective_block_gap(&self) -> f32 {
        let base = if self.block_gap.is_finite() && self.block_gap >= 0.0 {
            self.block_gap
        } else {
            MARKDOWN_BLOCK_GAP
        };
        base * self.effective_zoom()
    }

    /// 返回缩放后的列表与引用块左缩进（逻辑像素）。
    #[must_use]
    pub fn effective_indent(&self) -> f32 {
        let base = if self.indent.is_finite() && self.indent >= 0.0 {
            self.indent
        } else {
            MARKDOWN_INDENT
        };
        base * self.effective_zoom()
    }

    /// 返回缩放后的表格行高（逻辑像素）。
    #[must_use]
    pub fn effective_table_row_height(&self) -> f32 {
        TABLE_ROW_HEIGHT * self.effective_zoom()
    }

    /// 返回缩放后的估算单字符平均宽度（逻辑像素）。
    #[must_use]
    pub fn effective_approx_char_width(&self) -> f32 {
        APPROX_CHAR_WIDTH * self.effective_zoom()
    }

    /// 返回缩放后的块级容器圆角半径（逻辑像素）。
    #[must_use]
    pub fn effective_block_radius(&self) -> f32 {
        BLOCK_RADIUS * self.effective_zoom()
    }

    /// 计算所有块与链接的确定性布局矩形。
    #[must_use]
    pub fn layout(&self, state: &MarkdownTextBlockState) -> MarkdownLayout {
        let mut block_rects = Vec::with_capacity(state.blocks().len());
        let mut link_rects = Vec::new();
        let mut y = self.rect.origin.y;
        let zoom = self.effective_zoom();
        let eff_lh = self.effective_line_height();
        let eff_gap = self.effective_block_gap();
        let eff_indent = self.effective_indent();

        for (block_index, block) in state.blocks().iter().enumerate() {
            let indent = match block {
                MarkdownBlock::List { .. } | MarkdownBlock::BlockQuote { .. } => eff_indent,
                _ => 0.0,
            };
            let block_width = (self.rect.size.x - indent).max(0.0);
            let wrap_width = if self.rect.size.x > 0.0 {
                block_width
            } else {
                f32::INFINITY
            };
            let height = block.estimated_height_for_width(eff_lh, zoom, wrap_width);
            let block_rect = Rect::new(self.rect.origin.x + indent, y, block_width, height);
            block_rects.push(block_rect);

            // 为该块内的每个链接估算行内命中矩形。
            self.collect_block_link_rects(block, block_index, block_rect, state, &mut link_rects);
            y += height + eff_gap;
        }

        let content_height = if block_rects.is_empty() {
            0.0
        } else {
            (y - eff_gap - self.rect.origin.y).max(0.0)
        };

        MarkdownLayout {
            block_rects,
            link_rects,
            content_height,
        }
    }

    fn collect_block_link_rects(
        &self,
        block: &MarkdownBlock,
        block_index: usize,
        block_rect: Rect,
        state: &MarkdownTextBlockState,
        out: &mut Vec<MarkdownLinkRect>,
    ) {
        let find_meta = |link_id: u32| -> Option<MarkdownLink> {
            state
                .links()
                .iter()
                .find(|l| l.id == link_id && l.block_index == block_index)
                .cloned()
        };
        let zoom = self.effective_zoom();
        let eff_lh = self.effective_line_height();
        let eff_char_w = self.effective_approx_char_width();
        let eff_table_row_h = self.effective_table_row_height();

        match block {
            MarkdownBlock::Heading { inlines, .. }
            | MarkdownBlock::Paragraph { inlines }
            | MarkdownBlock::BlockQuote { inlines } => {
                collect_inline_row_links(
                    inlines,
                    block_rect.origin.x,
                    block_rect.origin.y,
                    block_rect.size.x,
                    block_rect.size.y.min(eff_lh),
                    eff_char_w,
                    &find_meta,
                    out,
                );
            }
            MarkdownBlock::List { items, .. } => {
                let mut item_y = block_rect.origin.y;
                let wrap_w = if block_rect.size.x > 0.0 {
                    block_rect.size.x
                } else {
                    f32::INFINITY
                };
                for inlines in items {
                    let item_lines =
                        wrapped_line_count(inlines_char_count(inlines), wrap_w, eff_char_w);
                    collect_inline_row_links(
                        inlines,
                        block_rect.origin.x,
                        item_y,
                        block_rect.size.x,
                        eff_lh,
                        eff_char_w,
                        &find_meta,
                        out,
                    );
                    item_y += (item_lines as f32) * eff_lh;
                }
            }
            MarkdownBlock::Table { headers, rows, .. } => {
                let col_count = headers.len().max(1);
                let col_w = block_rect.size.x / (col_count as f32);
                let cell_pad = 6.0 * zoom;
                for (col_idx, cell) in headers.iter().enumerate() {
                    collect_inline_row_links(
                        cell,
                        block_rect.origin.x + (col_idx as f32) * col_w + cell_pad,
                        block_rect.origin.y,
                        (col_w - cell_pad * 2.0).max(0.0),
                        eff_table_row_h,
                        eff_char_w,
                        &find_meta,
                        out,
                    );
                }
                for (row_idx, row) in rows.iter().enumerate() {
                    let row_y = block_rect.origin.y + ((row_idx + 1) as f32) * eff_table_row_h;
                    for (col_idx, cell) in row.iter().enumerate() {
                        collect_inline_row_links(
                            cell,
                            block_rect.origin.x + (col_idx as f32) * col_w + cell_pad,
                            row_y,
                            (col_w - cell_pad * 2.0).max(0.0),
                            eff_table_row_h,
                            eff_char_w,
                            &find_meta,
                            out,
                        );
                    }
                }
            }
            MarkdownBlock::CodeBlock { .. } | MarkdownBlock::ThematicBreak => {}
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn collect_inline_row_links(
    inlines: &[MarkdownInline],
    start_x: f32,
    row_y: f32,
    max_width: f32,
    row_height: f32,
    approx_char_w: f32,
    find_meta: &dyn Fn(u32) -> Option<MarkdownLink>,
    out: &mut Vec<MarkdownLinkRect>,
) {
    let mut cursor_x = start_x;
    let right_edge = start_x + max_width.max(0.0);
    let min_row_h = row_height.max(6.0);
    for inline in inlines {
        let width = (inline.plain_text().chars().count() as f32) * approx_char_w;
        if let MarkdownInline::Link { link_id, .. } = inline {
            if let Some(meta) = find_meta(*link_id) {
                let clamped_w = width
                    .max(approx_char_w)
                    .min((right_edge - cursor_x).max(0.0));
                if clamped_w > 0.0 {
                    out.push(MarkdownLinkRect {
                        link: meta,
                        rect: Rect::new(cursor_x, row_y, clamped_w, min_row_h),
                    });
                }
            }
        }
        cursor_x = (cursor_x + width).min(right_edge);
    }
}

/// 使用统一多语言语法引擎对文档内所有围栏代码块（`MarkdownBlock::CodeBlock`）进行高亮与富文本塑形。
///
/// 逐块解析语言标签 [`SyntaxLanguage::from_tag`]，跨行推进 [`LineHighlightState`]，
/// 通过 [`spans_to_text_spans`] 与 [`TextCtx::shape_rich_line`] 生成彩色字形与装饰矩形。
#[must_use]
pub fn shape_markdown_code_blocks(
    desc: &MarkdownTextBlockDesc,
    state: &MarkdownTextBlockState,
    layout: &MarkdownLayout,
    text_ctx: &mut TextCtx<'_>,
) -> (Vec<ColoredGlyphQuad>, Vec<SpanDecoration>) {
    let mut colored_glyphs = Vec::new();
    let mut decorations = Vec::new();
    let zoom = desc.effective_zoom();
    let eff_lh = desc.effective_line_height();
    let code_pad_x = 8.0 * zoom;
    let code_pad_y = 6.0 * zoom;
    let base_style = TextStyle::monospace(desc.effective_code_font_size());

    for (block, block_rect) in state.blocks().iter().zip(&layout.block_rects) {
        if block_rect.origin.y >= desc.rect.max().y {
            break;
        }
        let MarkdownBlock::CodeBlock { language, code } = block else {
            continue;
        };
        let syntax_lang = SyntaxLanguage::from_tag(language.as_deref().unwrap_or(""));
        let mut line_state = LineHighlightState::default();
        let code_w = (block_rect.size.x - code_pad_x * 2.0).max(0.0);

        for (line_idx, code_line) in code.lines().enumerate() {
            let y = block_rect.origin.y + code_pad_y + (line_idx as f32) * eff_lh;
            if y >= desc.rect.max().y || y >= block_rect.max().y {
                break;
            }
            let (syntax_spans, next_state) =
                highlight_line_stateful(syntax_lang, code_line, line_state);
            line_state = next_state;
            let text_spans = spans_to_text_spans(&syntax_spans, &base_style);
            let line_rect = Rect::new(block_rect.origin.x + code_pad_x, y, code_w, eff_lh);
            let rich_desc = RichTextLineDesc::new(line_rect, code_line, text_spans)
                .with_base_style(base_style.clone())
                .with_default_color(Token::CODE_TEXT)
                .with_monospace(true)
                .with_align(AlignX::Left, AlignY::Middle);
            let (line_glyphs, line_decs) = text_ctx.shape_rich_line(&rich_desc);
            colored_glyphs.extend(line_glyphs);
            decorations.extend(line_decs);
        }
    }

    (colored_glyphs, decorations)
}

/// 发射 `MarkdownTextBlock` 块级装饰图元、选区高亮、文本字形与链接子热区（向后兼容接口）。
#[must_use]
pub fn emit_markdown_text_block(
    node: u64,
    desc: &MarkdownTextBlockDesc,
    state: &MarkdownTextBlockState,
    control: ControlState,
    text_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    emit_markdown_text_block_colored(node, desc, state, control, text_glyphs, &[], &[])
}

/// 借助 [`TextCtx`] 自动为围栏代码块执行多语言语法高亮与富文本塑形并完成发射。
#[must_use]
pub fn emit_markdown_text_block_with_text_ctx(
    node: u64,
    desc: &MarkdownTextBlockDesc,
    state: &MarkdownTextBlockState,
    control: ControlState,
    text_glyphs: &[GlyphQuad],
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let layout = desc.layout(state);
    let (colored_glyphs, decorations) = shape_markdown_code_blocks(desc, state, &layout, text_ctx);
    emit_markdown_text_block_colored(
        node,
        desc,
        state,
        control,
        text_glyphs,
        &colored_glyphs,
        &decorations,
    )
}

/// 发射带多色语法字形与片段装饰的 `MarkdownTextBlock`。
#[must_use]
pub fn emit_markdown_text_block_colored(
    node: u64,
    desc: &MarkdownTextBlockDesc,
    state: &MarkdownTextBlockState,
    control: ControlState,
    text_glyphs: &[GlyphQuad],
    colored_glyphs: &[ColoredGlyphQuad],
    decorations: &[SpanDecoration],
) -> WidgetOutput {
    let layout = desc.layout(state);
    let mut primitives = Vec::with_capacity(
        layout.block_rects.len() * 3
            + text_glyphs.len()
            + colored_glyphs.len()
            + decorations.len()
            + 4,
    );
    let mut payloads = Vec::with_capacity(text_glyphs.len() + colored_glyphs.len());

    let zoom = desc.effective_zoom();
    let radius = desc.effective_block_radius();
    let eff_lh = desc.effective_line_height();
    let eff_table_row_h = desc.effective_table_row_height();
    let eff_char_w = desc.effective_approx_char_width();

    // 1. 块级背景与结构装饰图元。
    for (block, rect) in state.blocks().iter().zip(&layout.block_rects) {
        if rect.origin.y >= desc.rect.max().y {
            break;
        }
        match block {
            MarkdownBlock::Heading { level, .. } => {
                if *level <= 2 {
                    primitives.push(surface(
                        Rect::new(rect.origin.x, rect.max().y - 1.0, rect.size.x, 1.0),
                        0.0,
                        Token::DIVIDER,
                        desc.z,
                    ));
                }
            }
            MarkdownBlock::CodeBlock { .. } => {
                primitives.push(outlined(
                    *rect,
                    radius,
                    Token::CODE_BG,
                    Token::CONTROL_STROKE,
                    1.0,
                    0.0,
                    desc.z,
                ));
            }
            MarkdownBlock::BlockQuote { .. } => {
                primitives.push(surface(*rect, radius, Token::SURFACE_SUNKEN, desc.z));
                primitives.push(surface(
                    Rect::new(
                        rect.origin.x - 6.0 * zoom,
                        rect.origin.y + 2.0 * zoom,
                        3.0 * zoom,
                        (rect.size.y - 4.0 * zoom).max(2.0),
                    ),
                    1.5 * zoom,
                    Token::PRIMARY,
                    desc.z + 1,
                ));
            }
            MarkdownBlock::List { items, .. } => {
                let bullet_size = 5.0 * zoom;
                let bullet_offset = 10.0 * zoom;
                let wrap_w = if rect.size.x > 0.0 {
                    rect.size.x
                } else {
                    f32::INFINITY
                };
                let mut item_y = rect.origin.y;
                for inlines in items {
                    let bullet_y = item_y + eff_lh * 0.5 - bullet_size * 0.5;
                    primitives.push(surface(
                        Rect::new(
                            rect.origin.x - bullet_offset,
                            bullet_y,
                            bullet_size,
                            bullet_size,
                        ),
                        bullet_size * 0.5,
                        Token::TEXT_SECONDARY,
                        desc.z + 1,
                    ));
                    let item_lines =
                        wrapped_line_count(inlines_char_count(inlines), wrap_w, eff_char_w);
                    item_y += (item_lines as f32) * eff_lh;
                }
            }
            MarkdownBlock::Table { headers, rows, .. } => {
                primitives.push(outlined(
                    *rect,
                    radius,
                    Token::SURFACE,
                    Token::CONTROL_STROKE,
                    1.0,
                    0.0,
                    desc.z,
                ));
                // 表头背景行。
                primitives.push(surface(
                    Rect::new(
                        rect.origin.x + 1.0,
                        rect.origin.y + 1.0,
                        (rect.size.x - 2.0).max(0.0),
                        (eff_table_row_h - 1.0).max(0.0),
                    ),
                    0.0,
                    Token::HEADER_BG,
                    desc.z + 1,
                ));
                // 水平行分隔线。
                for row_idx in 1..=rows.len() {
                    let sep_y = rect.origin.y + (row_idx as f32) * eff_table_row_h;
                    primitives.push(surface(
                        Rect::new(rect.origin.x, sep_y, rect.size.x, 1.0),
                        0.0,
                        Token::DIVIDER,
                        desc.z + 2,
                    ));
                }
                // 垂直列分隔线。
                let col_count = headers.len();
                if col_count > 1 {
                    let col_w = rect.size.x / (col_count as f32);
                    for col_idx in 1..col_count {
                        let sep_x = rect.origin.x + (col_idx as f32) * col_w;
                        primitives.push(surface(
                            Rect::new(sep_x, rect.origin.y, 1.0, rect.size.y),
                            0.0,
                            Token::DIVIDER,
                            desc.z + 2,
                        ));
                    }
                }
            }
            MarkdownBlock::ThematicBreak => {
                primitives.push(surface(
                    Rect::new(rect.origin.x, rect.center().y - 0.5, rect.size.x, 1.0),
                    0.0,
                    Token::DIVIDER,
                    desc.z,
                ));
            }
            MarkdownBlock::Paragraph { .. } => {}
        }
    }

    // 2. 文本选区高亮（当存在非空选区时）。
    if let Some(range) = state.selection_range() {
        let total = state.plain_text().len().max(1) as f32;
        let start_frac = (range.start as f32 / total).clamp(0.0, 1.0);
        let end_frac = (range.end as f32 / total).clamp(start_frac, 1.0);
        let sel_w = ((end_frac - start_frac) * desc.rect.size.x).max(4.0);
        let sel_rect = Rect::new(
            desc.rect.origin.x + start_frac * desc.rect.size.x,
            desc.rect.origin.y,
            sel_w.min(desc.rect.size.x),
            eff_lh.min(desc.rect.size.y),
        );
        primitives.push(surface(sel_rect, 2.0 * zoom, Token::SELECTION, desc.z + 2));
    }

    // 3. 链接下划线装饰。
    for entry in &layout.link_rects {
        let is_hovered = state.hovered_link_id() == Some(entry.link.id);
        primitives.push(surface(
            Rect::new(
                entry.rect.origin.x,
                entry.rect.max().y - 1.5,
                entry.rect.size.x,
                if is_hovered { 1.5 } else { 1.0 },
            ),
            0.0,
            if is_hovered {
                Token::PRIMARY_HOVER
            } else {
                Token::PRIMARY
            },
            desc.z + 3,
        ));
    }

    // 4. 围栏代码块片段装饰、多色语法字形、普通文本字形与焦点环。
    for dec in decorations {
        let color = if control.disabled {
            SpanColor::Token(Token::SURFACE_SUNKEN)
        } else {
            dec.color
        };
        primitives.push(surface_colored(dec.rect, 0.0, color, desc.z + 3));
    }
    if !text_glyphs.is_empty() {
        emit_glyphs(
            text_glyphs,
            if control.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            },
            desc.z + 4,
            &mut primitives,
            &mut payloads,
        );
    }
    for cg in colored_glyphs {
        let color = if control.disabled {
            SpanColor::Token(Token::TEXT_DISABLED)
        } else {
            cg.color
        };
        glyphs_colored(
            &[cg.quad],
            color,
            cg.opacity,
            desc.z + 4,
            &mut primitives,
            &mut payloads,
        );
    }
    let focus_visual = (control.focus_visible && !control.disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, radius));

    let a11y = A11yNode::new(Role::Document, desc.label.clone(), desc.rect)
        .with_description(format!(
            "{} blocks, {} links",
            state.blocks().len(),
            state.links().len()
        ))
        .read_only(true)
        .disabled(control.disabled);

    let mut output = WidgetOutput {
        focus_contract: None,
        primitives,
        payloads,
        clips: Vec::new(),
        transforms: Vec::new(),
        pass_layer: Default::default(),
        hit: (!control.disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rect)
                .with_cursor(CursorKind::Text)
        }),
        sub_hits: smallvec::SmallVec::new(),
        scroll_areas: smallvec::SmallVec::new(),
        a11y: Some(a11y),
        sub_a11y: smallvec::SmallVec::new(),
        focusable: !control.disabled,
        text_input_mode: unbound_input::TextInputMode::None,
        focus_emits: smallvec::SmallVec::new(),
        overlays: smallvec::SmallVec::new(),
        icons: Vec::new(),
        surfaces: smallvec::SmallVec::new(),
        inspector_params: Vec::new(),
        outset_outlines: Vec::new(),
        concentric_prim_fallbacks: smallvec::SmallVec::new(),
        concentric_outer: None,
        focus_visual,
    };

    // 5. 注册链接独立命中区域与无障碍节点。
    if !control.disabled {
        for entry in &layout.link_rects {
            let link_node = markdown_link_node(node, entry.link.id);
            output.with_sub_control(
                link_node,
                HitRegion::new(link_node, CONTROL_LAYER, u32::from(desc.z + 4), entry.rect)
                    .with_shape(Shape::Rect)
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Link, entry.link.label.clone(), entry.rect)
                    .with_description(entry.link.url.clone())
                    .clickable(),
                true,
            );
        }
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PointerPhase;

    fn idle() -> ControlState {
        ControlState {
            phase: PointerPhase::Idle,
            focused: false,
            focus_visible: false,
            disabled: false,
            selected: false,
        }
    }

    #[test]
    fn parses_headings_paragraphs_lists_code_quotes_tables_and_breaks() {
        let md = "\
# Main Title

## Sub Heading

A paragraph with **bold**, *italic*, `code`, and [Docs](https://example.com/docs).

- First bullet
- Second bullet

1. Step one
2. Step two

> Quoted [Ref](https://example.com/ref) note.

| Name | Value | Notes |
| :--- | :---: | ---: |
| Alpha | 42 | ok |
| Beta | 99 | done |

```rust
fn answer() -> u32 { 42 }
```

---
";
        let blocks = parse_markdown_document(md);
        assert_eq!(blocks.len(), 9);

        assert!(matches!(
            &blocks[0],
            MarkdownBlock::Heading { level: 1, .. }
        ));
        assert!(matches!(
            &blocks[1],
            MarkdownBlock::Heading { level: 2, .. }
        ));

        match &blocks[2] {
            MarkdownBlock::Paragraph { inlines } => {
                assert!(
                    inlines
                        .iter()
                        .any(|i| matches!(i, MarkdownInline::Bold(s) if s == "bold"))
                );
                assert!(
                    inlines
                        .iter()
                        .any(|i| matches!(i, MarkdownInline::Italic(s) if s == "italic"))
                );
                assert!(
                    inlines
                        .iter()
                        .any(|i| matches!(i, MarkdownInline::Code(s) if s == "code"))
                );
                assert!(inlines.iter().any(|i| matches!(
                    i,
                    MarkdownInline::Link { label, url, .. }
                        if label == "Docs" && url == "https://example.com/docs"
                )));
            }
            other => panic!("expected paragraph, got {other:?}"),
        }

        assert!(matches!(
            &blocks[3],
            MarkdownBlock::List {
                ordered: false,
                items,
                ..
            } if items.len() == 2
        ));
        assert!(matches!(
            &blocks[4],
            MarkdownBlock::List {
                ordered: true,
                start: 1,
                items,
            } if items.len() == 2
        ));
        assert!(matches!(&blocks[5], MarkdownBlock::BlockQuote { .. }));

        match &blocks[6] {
            MarkdownBlock::Table {
                headers,
                alignments,
                rows,
            } => {
                assert_eq!(headers.len(), 3);
                assert_eq!(
                    alignments,
                    &vec![
                        MarkdownAlignment::Left,
                        MarkdownAlignment::Center,
                        MarkdownAlignment::Right
                    ]
                );
                assert_eq!(rows.len(), 2);
            }
            other => panic!("expected table, got {other:?}"),
        }

        assert!(matches!(
            &blocks[7],
            MarkdownBlock::CodeBlock {
                language: Some(lang),
                code,
            } if lang == "rust" && code.contains("fn answer()")
        ));
        assert_eq!(blocks[8], MarkdownBlock::ThematicBreak);
    }

    #[test]
    fn selection_extracts_plain_text_and_link_hit_testing_works() {
        let md = "Read the [Guide](https://example.com/guide) carefully.\n\n- Item A\n- Item B";
        let mut state = MarkdownTextBlockState::from_markdown(md);

        assert_eq!(state.links().len(), 1);
        assert_eq!(state.links()[0].label, "Guide");
        assert_eq!(state.links()[0].url, "https://example.com/guide");

        // 正向与反向选区均能正确提取纯文本。
        let start = state
            .plain_text()
            .find("Guide")
            .expect("Guide in plain text");
        let end = start + "Guide".len();
        state.set_selection(end, start);
        assert_eq!(state.selected_plain_text(), Some("Guide"));
        assert_eq!(
            state.link_at_offset(start + 1).map(|l| l.url.as_str()),
            Some("https://example.com/guide")
        );

        // 布局后可通过坐标命中并记录链接点击。
        let desc = MarkdownTextBlockDesc::new(Rect::new(10.0, 20.0, 400.0, 300.0));
        let layout = desc.layout(&state);
        assert_eq!(layout.link_rects.len(), 1);
        let target = layout.link_rects[0].rect.center();
        let clicked = state
            .click_link_at(target, &layout)
            .expect("clicking link rect must hit link");
        assert_eq!(clicked.url, "https://example.com/guide");
        assert_eq!(state.last_clicked_link().map(|l| l.id), Some(clicked.id));

        // 发射器应包含文档主热区、链接子热区与选区图元。
        let out = emit_markdown_text_block(200, &desc, &state, idle(), &[]);
        assert!(out.hit.is_some());
        assert_eq!(out.sub_hits.len(), 1);
        assert_eq!(out.sub_a11y.len(), 1);
        assert!(!out.primitives.is_empty());
    }

    #[test]
    fn emit_markdown_text_block_colored_preserves_stable_shape() {
        let md = "```rust
/* multi
line */
let answer = 42;
```";
        let state = MarkdownTextBlockState::from_markdown(md);
        let desc = MarkdownTextBlockDesc::new(Rect::new(0.0, 0.0, 420.0, 200.0));
        let colored = [ColoredGlyphQuad {
            quad: GlyphQuad {
                rect: Rect::new(12.0, 12.0, 8.0, 12.0),
                uv: [0.0, 0.0, 0.5, 0.5],
                layer: 0,
                phase: 0,
                color: false,
                msdf: false,
            },
            color: SpanColor::Token(Token::PRIMARY),
            opacity: 1.0,
        }];
        let decs = [SpanDecoration {
            rect: Rect::new(12.0, 24.0, 20.0, 1.0),
            color: SpanColor::Token(Token::SUCCESS),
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
                        let out = emit_markdown_text_block_colored(
                            201,
                            &desc,
                            &state,
                            control,
                            &[],
                            &colored,
                            &decs,
                        );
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
}
