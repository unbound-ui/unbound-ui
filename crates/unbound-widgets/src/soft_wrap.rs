use unicode_segmentation::UnicodeSegmentation;

use crate::code_editor::{CODE_EDITOR_TAB_WIDTH, char_display_cols};

pub const SOFT_WRAP_SAFETY_MARGIN_COLS: usize = 2;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SoftWrapStrategy {
    #[default]
    Grapheme,
    Word,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SoftWrapMode {
    #[default]
    Off,
    Grapheme,
    Word,
}

impl SoftWrapMode {
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        !matches!(self, Self::Off)
    }

    #[must_use]
    pub const fn strategy(self) -> Option<SoftWrapStrategy> {
        match self {
            Self::Off => None,
            Self::Grapheme => Some(SoftWrapStrategy::Grapheme),
            Self::Word => Some(SoftWrapStrategy::Word),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VisualSubLine {
    pub byte_start: usize,
    pub byte_end: usize,
    pub char_start: usize,
    pub char_end: usize,
    pub visual_cols: usize,
}

impl VisualSubLine {
    pub const EMPTY: Self = Self {
        byte_start: 0,
        byte_end: 0,
        char_start: 0,
        char_end: 0,
        visual_cols: 0,
    };

    #[must_use]
    pub const fn char_len(&self) -> usize {
        self.char_end.saturating_sub(self.char_start)
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.byte_start == self.byte_end
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VisualCursorPos {
    pub visual_row: usize,
    pub logical_line: usize,
    pub sub_line_idx: usize,
    pub visual_col: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualImeWrap {
    pub combined: String,
    pub sub_lines: Vec<VisualSubLine>,
    pub preedit_byte_range: (usize, usize),
    pub preedit_char_range: (usize, usize),
    pub caret_byte: usize,
    pub caret_char: usize,
    pub caret_sub_line: usize,
    pub caret_visual_col: usize,
}

#[must_use]
pub fn compute_soft_wrap_max_cols(view_w: f32, col_w: f32) -> usize {
    if !view_w.is_finite() || !col_w.is_finite() || view_w <= 0.0 || col_w <= 0.0 {
        return 1;
    }
    ((view_w / col_w).floor() as usize)
        .saturating_sub(SOFT_WRAP_SAFETY_MARGIN_COLS)
        .max(1)
}

#[inline]
fn is_emoji_or_wide_cluster_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x200D
            | 0x20E3
            | 0x231A..=0x231B
            | 0x23E9..=0x23F3
            | 0x23F8..=0x23FA
            | 0x2600..=0x27BF
            | 0xFE0F
            | 0x1F000..=0x1FAFF
    )
}

#[inline]
fn is_wrap_whitespace(grapheme: &str) -> bool {
    !grapheme.is_empty()
        && grapheme != "\r"
        && grapheme != "\n"
        && grapheme != "\r\n"
        && grapheme.chars().all(char::is_whitespace)
}

#[inline]
fn is_leading_opening_punct(grapheme: &str) -> bool {
    matches!(
        grapheme,
        "\u{FF08}" | "\u{300C}" | "\u{300E}" | "\u{300A}" | "\u{3010}" | "\u{201C}" | "\u{2018}"
    )
}

#[inline]
fn is_ascii_break_punct(grapheme: &str) -> bool {
    matches!(
        grapheme,
        "/" | "\\" | "-" | "," | ";" | ":" | ")" | "]" | "}"
    )
}

#[must_use]
pub fn grapheme_display_cols(grapheme: &str, current_visual_col: usize, tab_width: usize) -> usize {
    if grapheme == "\t" {
        let tw = tab_width.max(1);
        return tw - (current_visual_col % tw);
    }
    if grapheme == "\r" || grapheme == "\n" || grapheme == "\r\n" {
        return 0;
    }
    let mut base_width = 0usize;
    for ch in grapheme.chars() {
        if is_emoji_or_wide_cluster_char(ch) {
            return 2;
        }
        if base_width == 0 {
            let w = char_display_cols(ch);
            if w > 0 {
                base_width = w;
            }
        }
    }
    base_width
}

#[must_use]
pub fn subline_visual_cols_up_to(subline: &str, local_char_col: usize, tab_width: usize) -> usize {
    let tw = tab_width.max(1);
    let mut visual_col = 0usize;
    let mut consumed_chars = 0usize;
    for grapheme in UnicodeSegmentation::graphemes(subline, true) {
        if consumed_chars >= local_char_col {
            break;
        }
        let g_chars = grapheme.chars().count();
        visual_col += grapheme_display_cols(grapheme, visual_col, tw);
        consumed_chars += g_chars;
    }
    visual_col
}

#[derive(Copy, Clone, Debug)]
struct WrapAtom {
    byte_start: usize,
    byte_end: usize,
    char_len: usize,
    is_tab: bool,
    fixed_cols: usize,
    is_break_after: bool,
}

impl WrapAtom {
    #[inline]
    fn from_grapheme(byte_start: usize, grapheme: &str, tw: usize) -> Self {
        let is_tab = grapheme == "\t";
        let fixed_cols = if is_tab {
            0
        } else {
            grapheme_display_cols(grapheme, 0, tw)
        };
        let is_break_after = is_wrap_whitespace(grapheme)
            || (!is_tab && fixed_cols >= 2 && !is_leading_opening_punct(grapheme))
            || is_ascii_break_punct(grapheme);
        Self {
            byte_start,
            byte_end: byte_start + grapheme.len(),
            char_len: grapheme.chars().count(),
            is_tab,
            fixed_cols,
            is_break_after,
        }
    }

    #[inline]
    const fn invalid_utf8(byte_start: usize, byte_end: usize) -> Self {
        Self {
            byte_start,
            byte_end,
            char_len: 1,
            is_tab: false,
            fixed_cols: 1,
            is_break_after: false,
        }
    }

    #[inline]
    const fn cols_at(self, current_visual_col: usize, tw: usize) -> usize {
        if self.is_tab {
            tw - (current_visual_col % tw)
        } else {
            self.fixed_cols
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct BreakPoint {
    byte_end: usize,
    char_end: usize,
    visual_cols: usize,
}

struct LineWrapBuilder {
    limit: usize,
    tw: usize,
    strategy: SoftWrapStrategy,
    sub_byte_start: usize,
    sub_char_start: usize,
    sub_visual_cols: usize,
    cur_char_idx: usize,
    last_break: Option<BreakPoint>,
    pending: Vec<WrapAtom>,
    result: Vec<VisualSubLine>,
}

impl LineWrapBuilder {
    fn new(limit: usize, tw: usize, strategy: SoftWrapStrategy) -> Self {
        Self {
            limit,
            tw,
            strategy,
            sub_byte_start: 0,
            sub_char_start: 0,
            sub_visual_cols: 0,
            cur_char_idx: 0,
            last_break: None,
            pending: Vec::new(),
            result: Vec::new(),
        }
    }

    fn push_atom(&mut self, atom: WrapAtom) {
        match self.strategy {
            SoftWrapStrategy::Grapheme => self.push_atom_grapheme(atom),
            SoftWrapStrategy::Word => self.push_atom_word(atom),
        }
    }

    fn push_atom_grapheme(&mut self, atom: WrapAtom) {
        let mut g_cols = atom.cols_at(self.sub_visual_cols, self.tw);
        if g_cols > 0 && self.sub_visual_cols > 0 && self.sub_visual_cols + g_cols > self.limit {
            self.result.push(VisualSubLine {
                byte_start: self.sub_byte_start,
                byte_end: atom.byte_start,
                char_start: self.sub_char_start,
                char_end: self.cur_char_idx,
                visual_cols: self.sub_visual_cols,
            });
            self.sub_byte_start = atom.byte_start;
            self.sub_char_start = self.cur_char_idx;
            self.sub_visual_cols = 0;
            g_cols = atom.cols_at(0, self.tw);
        }
        self.sub_visual_cols += g_cols;
        self.cur_char_idx += atom.char_len;
    }

    fn push_atom_word(&mut self, atom: WrapAtom) {
        let mut g_cols = atom.cols_at(self.sub_visual_cols, self.tw);
        if g_cols > 0 && self.sub_visual_cols > 0 && self.sub_visual_cols + g_cols > self.limit {
            if let Some(brk) = self.last_break.take() {
                self.result.push(VisualSubLine {
                    byte_start: self.sub_byte_start,
                    byte_end: brk.byte_end,
                    char_start: self.sub_char_start,
                    char_end: brk.char_end,
                    visual_cols: brk.visual_cols,
                });
                self.sub_byte_start = brk.byte_end;
                self.sub_char_start = brk.char_end;
                let mut replayed_cols = 0usize;
                for &pending_atom in &self.pending {
                    replayed_cols += pending_atom.cols_at(replayed_cols, self.tw);
                }
                self.sub_visual_cols = replayed_cols;
                g_cols = atom.cols_at(self.sub_visual_cols, self.tw);

                if g_cols > 0
                    && self.sub_visual_cols > 0
                    && self.sub_visual_cols + g_cols > self.limit
                {
                    self.result.push(VisualSubLine {
                        byte_start: self.sub_byte_start,
                        byte_end: atom.byte_start,
                        char_start: self.sub_char_start,
                        char_end: self.cur_char_idx,
                        visual_cols: self.sub_visual_cols,
                    });
                    self.sub_byte_start = atom.byte_start;
                    self.sub_char_start = self.cur_char_idx;
                    self.sub_visual_cols = 0;
                    self.pending.clear();
                    g_cols = atom.cols_at(0, self.tw);
                }
            } else {
                self.result.push(VisualSubLine {
                    byte_start: self.sub_byte_start,
                    byte_end: atom.byte_start,
                    char_start: self.sub_char_start,
                    char_end: self.cur_char_idx,
                    visual_cols: self.sub_visual_cols,
                });
                self.sub_byte_start = atom.byte_start;
                self.sub_char_start = self.cur_char_idx;
                self.sub_visual_cols = 0;
                self.pending.clear();
                g_cols = atom.cols_at(0, self.tw);
            }
        }

        self.sub_visual_cols += g_cols;
        self.cur_char_idx += atom.char_len;
        if atom.is_break_after {
            self.last_break = Some(BreakPoint {
                byte_end: atom.byte_end,
                char_end: self.cur_char_idx,
                visual_cols: self.sub_visual_cols,
            });
            self.pending.clear();
        } else {
            self.pending.push(atom);
        }
    }

    fn push_valid_str(&mut self, valid: &str, base_byte_idx: usize) {
        let tw = self.tw;
        for (rel_byte, grapheme) in UnicodeSegmentation::grapheme_indices(valid, true) {
            self.push_atom(WrapAtom::from_grapheme(
                base_byte_idx + rel_byte,
                grapheme,
                tw,
            ));
        }
    }

    fn finish(mut self, total_bytes: usize) -> Vec<VisualSubLine> {
        self.result.push(VisualSubLine {
            byte_start: self.sub_byte_start,
            byte_end: total_bytes,
            char_start: self.sub_char_start,
            char_end: self.cur_char_idx,
            visual_cols: self.sub_visual_cols,
        });
        self.result
    }
}

#[must_use]
pub fn wrap_line_str(
    line: &str,
    max_cols: usize,
    tab_width: usize,
    strategy: SoftWrapStrategy,
) -> Vec<VisualSubLine> {
    let limit = max_cols.max(1);
    let tw = tab_width.max(1);
    if line.is_empty() {
        return vec![VisualSubLine::EMPTY];
    }
    let mut builder = LineWrapBuilder::new(limit, tw, strategy);
    builder.push_valid_str(line, 0);
    builder.finish(line.len())
}

#[must_use]
pub fn wrap_line_bytes(
    bytes: &[u8],
    max_cols: usize,
    tab_width: usize,
    strategy: SoftWrapStrategy,
) -> Vec<VisualSubLine> {
    let limit = max_cols.max(1);
    let tw = tab_width.max(1);
    if bytes.is_empty() {
        return vec![VisualSubLine::EMPTY];
    }

    let mut builder = LineWrapBuilder::new(limit, tw, strategy);
    let mut cur_byte_idx = 0usize;

    while cur_byte_idx < bytes.len() {
        match core::str::from_utf8(&bytes[cur_byte_idx..]) {
            Ok(valid) => {
                builder.push_valid_str(valid, cur_byte_idx);
                cur_byte_idx = bytes.len();
            }
            Err(err) => {
                let valid_len = err.valid_up_to();
                if valid_len > 0 {
                    if let Ok(valid) =
                        core::str::from_utf8(&bytes[cur_byte_idx..cur_byte_idx + valid_len])
                    {
                        builder.push_valid_str(valid, cur_byte_idx);
                    }
                    cur_byte_idx += valid_len;
                }

                let invalid_len = err
                    .error_len()
                    .unwrap_or_else(|| bytes.len().saturating_sub(cur_byte_idx))
                    .max(1);
                let next_byte_idx = (cur_byte_idx + invalid_len).min(bytes.len());
                builder.push_atom(WrapAtom::invalid_utf8(cur_byte_idx, next_byte_idx));
                cur_byte_idx = next_byte_idx;
            }
        }
    }

    builder.finish(bytes.len())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoftWrapLayout {
    max_cols: usize,
    tab_width: usize,
    strategy: SoftWrapStrategy,
    lines: Vec<Vec<VisualSubLine>>,
    prefix_visual_rows: Vec<usize>,
}

impl SoftWrapLayout {
    #[must_use]
    pub fn new(source: &str, max_cols: usize, strategy: SoftWrapStrategy) -> Self {
        Self::with_tab_width(source, max_cols, CODE_EDITOR_TAB_WIDTH, strategy)
    }

    #[must_use]
    pub fn with_tab_width(
        source: &str,
        max_cols: usize,
        tab_width: usize,
        strategy: SoftWrapStrategy,
    ) -> Self {
        let mut layout = Self {
            max_cols: max_cols.max(1),
            tab_width: tab_width.max(1),
            strategy,
            lines: Vec::new(),
            prefix_visual_rows: Vec::new(),
        };
        layout.rebuild(source, max_cols, strategy);
        layout
    }

    #[must_use]
    pub fn from_bytes(bytes: &[u8], max_cols: usize, strategy: SoftWrapStrategy) -> Self {
        let limit = max_cols.max(1);
        let tw = CODE_EDITOR_TAB_WIDTH;
        let mut lines = Vec::new();
        if bytes.is_empty() {
            lines.push(vec![VisualSubLine::EMPTY]);
        } else {
            for raw_line in bytes.split(|&b| b == b'\n') {
                lines.push(wrap_line_bytes(raw_line, limit, tw, strategy));
            }
        }
        let mut layout = Self {
            max_cols: limit,
            tab_width: tw,
            strategy,
            lines,
            prefix_visual_rows: Vec::new(),
        };
        layout.rebuild_prefix_sums();
        layout
    }

    #[must_use]
    pub const fn max_cols(&self) -> usize {
        self.max_cols
    }

    #[must_use]
    pub const fn tab_width(&self) -> usize {
        self.tab_width
    }

    #[must_use]
    pub const fn strategy(&self) -> SoftWrapStrategy {
        self.strategy
    }

    #[must_use]
    pub fn logical_line_count(&self) -> usize {
        self.lines.len()
    }

    #[must_use]
    pub fn total_visual_lines(&self) -> usize {
        self.prefix_visual_rows.last().copied().unwrap_or(0)
    }

    pub fn rebuild(&mut self, source: &str, max_cols: usize, strategy: SoftWrapStrategy) {
        self.max_cols = max_cols.max(1);
        self.strategy = strategy;
        self.lines.clear();
        if source.is_empty() {
            self.lines.push(vec![VisualSubLine::EMPTY]);
        } else {
            for line in source.split('\n') {
                self.lines.push(wrap_line_str(
                    line,
                    self.max_cols,
                    self.tab_width,
                    self.strategy,
                ));
            }
        }
        self.rebuild_prefix_sums();
    }

    pub fn update_line(&mut self, logical_line: usize, line_text: &str) {
        if logical_line >= self.lines.len() {
            return;
        }
        let new_subs = wrap_line_str(line_text, self.max_cols, self.tab_width, self.strategy);
        let old_count = self.lines[logical_line].len();
        let new_count = new_subs.len();
        self.lines[logical_line] = new_subs;
        if old_count != new_count {
            self.update_prefix_sums_from(logical_line);
        }
    }

    pub fn replace_lines(&mut self, start_line: usize, old_count: usize, new_lines: &[&str]) {
        let clamped_start = start_line.min(self.lines.len());
        let clamped_end = clamped_start
            .saturating_add(old_count)
            .min(self.lines.len());
        let wrapped: Vec<Vec<VisualSubLine>> = new_lines
            .iter()
            .map(|l| wrap_line_str(l, self.max_cols, self.tab_width, self.strategy))
            .collect();
        self.lines.splice(clamped_start..clamped_end, wrapped);
        if self.lines.is_empty() {
            self.lines.push(vec![VisualSubLine::EMPTY]);
        }
        self.update_prefix_sums_from(clamped_start);
    }

    #[must_use]
    pub fn sub_lines(&self, logical_line: usize) -> &[VisualSubLine] {
        self.lines.get(logical_line).map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn visual_row_start(&self, logical_line: usize) -> usize {
        self.prefix_visual_rows
            .get(logical_line)
            .copied()
            .unwrap_or_else(|| self.total_visual_lines())
    }

    #[must_use]
    pub fn visual_row_count(&self, logical_line: usize) -> usize {
        self.lines.get(logical_line).map_or(0, Vec::len)
    }

    #[must_use]
    pub fn visual_to_logical(&self, visual_row: usize) -> Option<(usize, usize)> {
        let total = self.total_visual_lines();
        if total == 0 || visual_row >= total {
            return None;
        }
        let next = self
            .prefix_visual_rows
            .partition_point(|&p| p <= visual_row);
        let logical_line = next.saturating_sub(1);
        if logical_line >= self.lines.len() {
            return None;
        }
        let sub_line_idx = visual_row - self.prefix_visual_rows[logical_line];
        Some((logical_line, sub_line_idx))
    }

    #[must_use]
    pub fn logical_col_to_sub_line(
        &self,
        logical_line: usize,
        char_col: usize,
        trailing_affinity: bool,
    ) -> Option<(usize, usize)> {
        let subs = self.lines.get(logical_line)?;
        if subs.is_empty() {
            return None;
        }
        let sub_idx = find_sub_line_for_char_col(subs, char_col, trailing_affinity);
        let visual_row = self.visual_row_start(logical_line) + sub_idx;
        Some((visual_row, sub_idx))
    }

    #[must_use]
    pub fn logical_col_to_visual_pos(
        &self,
        logical_line: usize,
        line_text: &str,
        char_col: usize,
        trailing_affinity: bool,
    ) -> Option<VisualCursorPos> {
        let (visual_row, sub_line_idx) =
            self.logical_col_to_sub_line(logical_line, char_col, trailing_affinity)?;
        let sub = self.lines.get(logical_line)?.get(sub_line_idx)?;
        let sub_slice = line_text.get(sub.byte_start..sub.byte_end).unwrap_or("");
        let local_char = char_col.saturating_sub(sub.char_start).min(sub.char_len());
        let visual_col = subline_visual_cols_up_to(sub_slice, local_char, self.tab_width);
        Some(VisualCursorPos {
            visual_row,
            logical_line,
            sub_line_idx,
            visual_col,
        })
    }

    #[must_use]
    pub fn visual_col_to_logical_col(
        &self,
        logical_line: usize,
        sub_line_idx: usize,
        line_text: &str,
        target_visual_col: usize,
    ) -> Option<(usize, bool)> {
        let subs = self.lines.get(logical_line)?;
        let sub = subs.get(sub_line_idx)?;
        let sub_slice = line_text.get(sub.byte_start..sub.byte_end).unwrap_or("");
        let is_last_sub = sub_line_idx + 1 >= subs.len();

        let mut cur_vis = 0usize;
        let mut local_chars = 0usize;
        for grapheme in UnicodeSegmentation::graphemes(sub_slice, true) {
            let g_cols = grapheme_display_cols(grapheme, cur_vis, self.tab_width);
            if target_visual_col < cur_vis + g_cols {
                let half = g_cols / 2;
                if g_cols > 0 && target_visual_col >= cur_vis + half && half > 0 {
                    local_chars += grapheme.chars().count();
                }
                let char_col = sub.char_start + local_chars;
                let trailing = !is_last_sub && char_col == sub.char_end;
                return Some((char_col, trailing));
            }
            cur_vis += g_cols;
            local_chars += grapheme.chars().count();
        }

        Some((sub.char_end, !is_last_sub))
    }

    #[must_use]
    pub fn wrap_virtual_line(
        &self,
        line_text: &str,
        cursor_col: usize,
        preedit: &str,
        ime_cursor: Option<(usize, usize)>,
    ) -> VirtualImeWrap {
        let split_byte = line_text
            .char_indices()
            .nth(cursor_col)
            .map_or(line_text.len(), |(b, _)| b);
        let split_char = line_text.get(..split_byte).unwrap_or("").chars().count();
        let preedit_chars = preedit.chars().count();

        let mut combined = String::with_capacity(line_text.len() + preedit.len());
        combined.push_str(line_text.get(..split_byte).unwrap_or(""));
        combined.push_str(preedit);
        combined.push_str(line_text.get(split_byte..).unwrap_or(""));

        let caret_in_preedit_byte = if let Some((byte_pos, _)) = ime_cursor {
            let mut clamped = byte_pos.min(preedit.len());
            while clamped > 0 && !preedit.is_char_boundary(clamped) {
                clamped -= 1;
            }
            clamped
        } else {
            preedit.len()
        };
        let caret_in_preedit_char = preedit
            .get(..caret_in_preedit_byte)
            .unwrap_or("")
            .chars()
            .count();
        let caret_byte = split_byte + caret_in_preedit_byte;
        let caret_char = split_char + caret_in_preedit_char;

        let sub_lines = wrap_line_str(&combined, self.max_cols, self.tab_width, self.strategy);
        let caret_sub_line = find_sub_line_for_char_col(&sub_lines, caret_char, false);
        let sub = sub_lines
            .get(caret_sub_line)
            .copied()
            .unwrap_or(VisualSubLine::EMPTY);
        let sub_slice = combined.get(sub.byte_start..sub.byte_end).unwrap_or("");
        let local_char = caret_char
            .saturating_sub(sub.char_start)
            .min(sub.char_len());
        let caret_visual_col = subline_visual_cols_up_to(sub_slice, local_char, self.tab_width);

        VirtualImeWrap {
            combined,
            sub_lines,
            preedit_byte_range: (split_byte, split_byte + preedit.len()),
            preedit_char_range: (split_char, split_char + preedit_chars),
            caret_byte,
            caret_char,
            caret_sub_line,
            caret_visual_col,
        }
    }

    fn rebuild_prefix_sums(&mut self) {
        self.prefix_visual_rows.clear();
        self.prefix_visual_rows.reserve(self.lines.len() + 1);
        let mut acc = 0usize;
        self.prefix_visual_rows.push(0);
        for subs in &self.lines {
            acc += subs.len();
            self.prefix_visual_rows.push(acc);
        }
    }

    fn update_prefix_sums_from(&mut self, start_line: usize) {
        let expected = self.lines.len() + 1;
        if self.prefix_visual_rows.len() != expected {
            self.prefix_visual_rows.resize(expected, 0);
        }
        let start = start_line.min(self.lines.len());
        let mut acc = if start == 0 {
            self.prefix_visual_rows[0] = 0;
            0
        } else {
            self.prefix_visual_rows[start]
        };
        for idx in start..self.lines.len() {
            acc += self.lines[idx].len();
            self.prefix_visual_rows[idx + 1] = acc;
        }
    }
}

#[must_use]
pub(crate) fn find_sub_line_for_char_col(
    subs: &[VisualSubLine],
    char_col: usize,
    trailing_affinity: bool,
) -> usize {
    if subs.len() <= 1 {
        return 0;
    }
    if trailing_affinity {
        let idx = subs.partition_point(|s| s.char_end < char_col);
        idx.min(subs.len() - 1)
    } else {
        let next = subs.partition_point(|s| s.char_start <= char_col);
        next.saturating_sub(1).min(subs.len() - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slice_sublines<'a>(line: &'a str, subs: &[VisualSubLine]) -> Vec<&'a str> {
        subs.iter()
            .map(|s| {
                line.get(s.byte_start..s.byte_end)
                    .expect("valid subline range")
            })
            .collect()
    }

    #[test]
    fn soft_wrap_mode_defaults_off_and_maps_strategy() {
        assert_eq!(SoftWrapMode::default(), SoftWrapMode::Off);
        assert!(!SoftWrapMode::Off.is_enabled());
        assert_eq!(SoftWrapMode::Off.strategy(), None);

        assert!(SoftWrapMode::Grapheme.is_enabled());
        assert_eq!(
            SoftWrapMode::Grapheme.strategy(),
            Some(SoftWrapStrategy::Grapheme)
        );

        assert!(SoftWrapMode::Word.is_enabled());
        assert_eq!(SoftWrapMode::Word.strategy(), Some(SoftWrapStrategy::Word));
    }

    #[test]
    fn compute_max_cols_reserves_two_column_safety_margin() {
        assert_eq!(compute_soft_wrap_max_cols(100.0, 10.0), 8);
        assert_eq!(compute_soft_wrap_max_cols(15.0, 10.0), 1);
        assert_eq!(compute_soft_wrap_max_cols(0.0, 10.0), 1);
        assert_eq!(compute_soft_wrap_max_cols(f32::NAN, 10.0), 1);
        assert_eq!(compute_soft_wrap_max_cols(100.0, 0.0), 1);
    }

    #[test]
    fn wrap_line_handles_cjk_emoji_zwj_skin_tone_flags_tab_crlf_empty_and_invalid_utf8() {
        let empty = wrap_line_str("", 10, 4, SoftWrapStrategy::Grapheme);
        assert_eq!(empty, vec![VisualSubLine::EMPTY]);

        let cjk = "\u{4e2d}\u{6587}\u{6d4b}\u{8bd5}\u{884c}";
        let cjk_subs = wrap_line_str(cjk, 4, 4, SoftWrapStrategy::Grapheme);
        assert_eq!(cjk_subs.len(), 3);
        assert_eq!(
            cjk.get(cjk_subs[0].byte_start..cjk_subs[0].byte_end),
            Some("\u{4e2d}\u{6587}")
        );
        assert_eq!(cjk_subs[0].visual_cols, 4);
        assert_eq!(
            cjk.get(cjk_subs[1].byte_start..cjk_subs[1].byte_end),
            Some("\u{6d4b}\u{8bd5}")
        );
        assert_eq!(cjk_subs[1].visual_cols, 4);
        assert_eq!(
            cjk.get(cjk_subs[2].byte_start..cjk_subs[2].byte_end),
            Some("\u{884c}")
        );
        assert_eq!(cjk_subs[2].visual_cols, 2);

        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
        let wave_skin = "\u{1F44B}\u{1F3FD}";
        let flag_jp = "\u{1F1EF}\u{1F1F5}";
        let emoji_line = format!("{family}{wave_skin}{flag_jp}");
        let emoji_subs = wrap_line_str(&emoji_line, 4, 4, SoftWrapStrategy::Grapheme);
        assert_eq!(emoji_subs.len(), 2);
        assert_eq!(
            emoji_line.get(emoji_subs[0].byte_start..emoji_subs[0].byte_end),
            Some(format!("{family}{wave_skin}").as_str())
        );
        assert_eq!(emoji_subs[0].visual_cols, 4);
        assert_eq!(
            emoji_line.get(emoji_subs[1].byte_start..emoji_subs[1].byte_end),
            Some(flag_jp)
        );
        assert_eq!(emoji_subs[1].visual_cols, 2);

        let tab_subs = wrap_line_str("a\tb", 4, 4, SoftWrapStrategy::Grapheme);
        assert_eq!(tab_subs.len(), 2);
        assert_eq!(tab_subs[0].visual_cols, 4);
        assert_eq!(tab_subs[1].visual_cols, 1);

        let crlf_subs = wrap_line_str("abcd\r", 4, 4, SoftWrapStrategy::Grapheme);
        assert_eq!(crlf_subs.len(), 1);
        assert_eq!(crlf_subs[0].visual_cols, 4);

        let invalid: &[u8] = b"ab\xFF\xFE\x80cd\r\n\xF0\x9F";
        let invalid_layout = SoftWrapLayout::from_bytes(invalid, 4, SoftWrapStrategy::Grapheme);
        assert_eq!(invalid_layout.logical_line_count(), 2);
        assert!(invalid_layout.total_visual_lines() >= 3);
        let bad_subs = wrap_line_bytes(
            b"\xFF\xFE\xC0\xAF\xED\xA0\x80xyz",
            3,
            4,
            SoftWrapStrategy::Grapheme,
        );
        assert!(bad_subs.len() >= 2);
    }

    #[test]
    fn word_wrap_breaks_on_whitespace_cjk_and_ascii_delimiters_and_excludes_opening_punct() {
        let en = "hello world again";
        let en_subs = wrap_line_str(en, 10, 4, SoftWrapStrategy::Word);
        assert_eq!(
            slice_sublines(en, &en_subs),
            vec!["hello ", "world ", "again"]
        );
        assert!(en_subs.iter().all(|s| s.visual_cols <= 10));

        let opening_puncts = [
            "\u{FF08}", "\u{300C}", "\u{300E}", "\u{300A}", "\u{3010}", "\u{201C}", "\u{2018}",
        ];
        for open in opening_puncts {
            let filler = if grapheme_display_cols(open, 0, 4) == 2 {
                ""
            } else {
                "x"
            };
            let line = format!("a\u{6d4b}{filler}{open}\u{4e2d}");
            let subs = wrap_line_str(&line, 5, 4, SoftWrapStrategy::Word);
            assert_eq!(
                subs.len(),
                2,
                "opening punct {open:?} should wrap onto next subline with following char"
            );
            let first = line
                .get(subs[0].byte_start..subs[0].byte_end)
                .expect("valid first subline");
            let second = line
                .get(subs[1].byte_start..subs[1].byte_end)
                .expect("valid second subline");
            assert!(
                !first.ends_with(open),
                "opening punct {open:?} must not be stranded at end of subline: {first:?}"
            );
            assert!(
                second.contains(open) && second.contains('\u{4e2d}'),
                "opening punct {open:?} must stay attached to following char: {second:?}"
            );
        }

        let path = "src/widgets/soft_wrap.rs";
        let path_subs = wrap_line_str(path, 12, 4, SoftWrapStrategy::Word);
        assert_eq!(
            slice_sublines(path, &path_subs),
            vec!["src/widgets/", "soft_wrap.rs"]
        );

        let win_path = r"crates\widgets\mod.rs";
        let win_subs = wrap_line_str(win_path, 10, 4, SoftWrapStrategy::Word);
        assert_eq!(
            slice_sublines(win_path, &win_subs),
            vec![r"crates\", r"widgets\", "mod.rs"]
        );

        let hyphen = "alpha-beta-gamma";
        let hyphen_subs = wrap_line_str(hyphen, 10, 4, SoftWrapStrategy::Word);
        assert_eq!(
            slice_sublines(hyphen, &hyphen_subs),
            vec!["alpha-", "beta-gamma"]
        );

        let code = "fn(a,b);c:d]e}f";
        let code_subs = wrap_line_str(code, 6, 4, SoftWrapStrategy::Word);
        assert_eq!(
            slice_sublines(code, &code_subs),
            vec!["fn(a,", "b);c:", "d]e}f"]
        );
        assert!(code_subs.iter().all(|s| s.visual_cols <= 6));
    }

    #[test]
    fn word_wrap_guards_trailing_whitespace_overlong_words_tab_recalc_and_invalid_utf8() {
        let spaces = "ab   cd";
        let space_subs = wrap_line_str(spaces, 4, 4, SoftWrapStrategy::Word);
        assert_eq!(slice_sublines(spaces, &space_subs), vec!["ab  ", " cd"]);
        assert!(space_subs.iter().all(|s| s.visual_cols <= 4));

        let overlong = "hi supercalifragilistic";
        let overlong_subs = wrap_line_str(overlong, 8, 4, SoftWrapStrategy::Word);
        assert_eq!(
            slice_sublines(overlong, &overlong_subs),
            vec!["hi ", "supercal", "ifragili", "stic"]
        );
        assert!(overlong_subs.iter().all(|s| s.visual_cols <= 8));

        let tab_line = "ab,cd\tef";
        let tab_subs = wrap_line_str(tab_line, 7, 4, SoftWrapStrategy::Word);
        assert_eq!(slice_sublines(tab_line, &tab_subs), vec!["ab,", "cd\tef"]);
        assert_eq!(tab_subs[0].visual_cols, 3);
        assert_eq!(tab_subs[1].visual_cols, 6);

        let raw = b"hi \xFF\xFEabcd";
        let raw_subs = wrap_line_bytes(raw, 6, 4, SoftWrapStrategy::Word);
        assert_eq!(raw_subs.len(), 2);
        assert_eq!(&raw[raw_subs[0].byte_start..raw_subs[0].byte_end], b"hi ");
        assert_eq!(raw_subs[0].visual_cols, 3);
        assert_eq!(
            &raw[raw_subs[1].byte_start..raw_subs[1].byte_end],
            b"\xFF\xFEabcd"
        );
        assert_eq!(raw_subs[1].visual_cols, 6);
        assert_eq!(raw_subs[1].char_len(), 6);

        let raw_layout =
            SoftWrapLayout::from_bytes(b"foo \xFFbar\n\xF0\x9F baz", 5, SoftWrapStrategy::Word);
        assert_eq!(raw_layout.strategy(), SoftWrapStrategy::Word);
        assert_eq!(raw_layout.logical_line_count(), 2);
    }

    #[test]
    fn bidirectional_mapping_and_incremental_single_and_multiline_updates() {
        for strategy in [SoftWrapStrategy::Grapheme, SoftWrapStrategy::Word] {
            let mut lines: Vec<String> = (0..100)
                .map(|i| format!("line {i:03} alpha/beta-gamma"))
                .collect();
            let source = lines.join("\n");
            let mut layout = SoftWrapLayout::new(&source, 10, strategy);
            assert_eq!(layout.strategy(), strategy);

            let total = layout.total_visual_lines();
            assert!(total > 100);
            for v in 0..total {
                let (l, s) = layout.visual_to_logical(v).unwrap();
                assert_eq!(layout.visual_row_start(l) + s, v);
                assert!(s < layout.visual_row_count(l));
            }
            assert_eq!(layout.visual_to_logical(total), None);

            lines[42] = "hello superlongword_1234567890 tail".to_owned();
            layout.update_line(42, &lines[42]);
            let full_after_update = SoftWrapLayout::new(&lines.join("\n"), 10, strategy);
            assert_eq!(layout, full_after_update);

            let repl = [
                "first/path/segment/file.rs",
                "second line with words",
                "third",
            ];
            lines.splice(10..12, repl.iter().map(|s| (*s).to_owned()));
            layout.replace_lines(10, 2, &repl);
            let full_after_replace = SoftWrapLayout::new(&lines.join("\n"), 10, strategy);
            assert_eq!(layout, full_after_replace);
        }
    }

    #[test]
    fn virtual_ime_wrap_preserves_strategy_and_rewraps_english_word_without_mutating_cache() {
        let line = "abcdef";
        let layout = SoftWrapLayout::new(line, 6, SoftWrapStrategy::Grapheme);
        assert_eq!(layout.total_visual_lines(), 1);

        let vwrap =
            layout.wrap_virtual_line(line, 6, "\u{4e2d}\u{6587}\u{8f93}\u{5165}", Some((6, 6)));
        assert_eq!(vwrap.combined, "abcdef\u{4e2d}\u{6587}\u{8f93}\u{5165}");
        assert_eq!(vwrap.sub_lines.len(), 3);
        assert_eq!(vwrap.caret_sub_line, 1);
        assert_eq!(vwrap.caret_visual_col, 4);
        assert_eq!(layout.total_visual_lines(), 1);

        let en_line = "say hello";
        let word_layout = SoftWrapLayout::new(en_line, 10, SoftWrapStrategy::Word);
        assert_eq!(word_layout.total_visual_lines(), 1);

        let en_vwrap = word_layout.wrap_virtual_line(en_line, 6, "world", Some((5, 5)));
        assert_eq!(en_vwrap.combined, "say heworldllo");
        assert_eq!(
            slice_sublines(&en_vwrap.combined, &en_vwrap.sub_lines),
            vec!["say ", "heworldllo"]
        );
        assert_eq!(en_vwrap.caret_sub_line, 1);
        assert_eq!(en_vwrap.caret_visual_col, 7);
        assert_eq!(word_layout.total_visual_lines(), 1);
    }

    #[test]
    fn large_30k_lines_and_2mib_single_line_local_rewrap_zero_panic() {
        let mut lines: Vec<String> = (0..30_000)
            .map(|i| format!("let entry_{i} = \"payload_{i}_value\";"))
            .collect();
        let big_doc = lines.join("\n");
        let mut layout_30k = SoftWrapLayout::new(&big_doc, 24, SoftWrapStrategy::Grapheme);
        assert_eq!(layout_30k.logical_line_count(), 30_000);
        assert!(layout_30k.total_visual_lines() >= 60_000);

        let target_line = 15_432;
        lines[target_line].push_str("_edited_with_extra_segment_1234567890");
        layout_30k.update_line(target_line, &lines[target_line]);
        let v_start = layout_30k.visual_row_start(target_line);
        assert_eq!(
            layout_30k.visual_to_logical(v_start),
            Some((target_line, 0))
        );

        let unit = r#"{"k":"value_0123456789","n":42},"#;
        let repeats = (2 * 1024 * 1024) / unit.len();
        let mut huge_line = String::with_capacity(repeats * unit.len() + 16);
        huge_line.push('[');
        for _ in 0..repeats {
            huge_line.push_str(unit);
        }
        huge_line.push(']');
        assert!(huge_line.len() >= 2 * 1024 * 1024 - 64);

        let mut layout_2m = SoftWrapLayout::new(&huge_line, 80, SoftWrapStrategy::Grapheme);
        assert_eq!(layout_2m.logical_line_count(), 1);
        let expected_rows = huge_line.len().div_ceil(80);
        assert_eq!(layout_2m.total_visual_lines(), expected_rows);

        huge_line.push('!');
        layout_2m.update_line(0, &huge_line);
        let last_v = layout_2m.total_visual_lines() - 1;
        assert_eq!(layout_2m.visual_to_logical(last_v), Some((0, last_v)));
    }
}
