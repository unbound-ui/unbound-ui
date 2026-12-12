//! 无 GUI 依赖的确定性等宽软换行布局引擎（`SoftWrapLayout`）。
//!
//! 职责：
//! - 基于字素簇/字符级等宽列宽将逻辑行切分为视觉子行（[`VisualSubLine`]），覆盖 ASCII、
//!   CJK 宽字符（列宽 2）、Emoji ZWJ/肤色修饰/旗帜序列、Tab 对齐、CRLF、空行（保底 1 视觉行）
//!   以及非法 UTF-8 字节流的零 panic 确定性折行；
//! - 计算安全最大列宽时预留 2 列防右溢边距：
//!   `max_cols = ((view_w / col_w).floor() as usize).saturating_sub(2).max(1)`；
//! - 按逻辑行缓存折行结果并维护前缀和索引，支持 $O(\log N)$ 逻辑行↔视觉行双向查询与单行/区间增量重算；
//! - 提供不污染主缓存的虚拟行局部重折行（[`SoftWrapLayout::wrap_virtual_line`]），用于光标行活动
//!   `ime_preedit` 跨子行渲染与精确光标投影。

use unicode_segmentation::UnicodeSegmentation;

use crate::code_editor::{CODE_EDITOR_TAB_WIDTH, char_display_cols};

/// 防右溢安全预留列数（防止回退字体或宽字符真实塑形宽度超出右侧裁剪区）。
pub const SOFT_WRAP_SAFETY_MARGIN_COLS: usize = 2;

/// 单个逻辑行折行后的一个视觉子行切片。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VisualSubLine {
    /// 子行在所属逻辑行内的起始字节偏移（含）。
    pub byte_start: usize,
    /// 子行在所属逻辑行内的结束字节偏移（不含）。
    pub byte_end: usize,
    /// 子行在所属逻辑行内的起始字符列（含，按 `char` 计数）。
    pub char_start: usize,
    /// 子行在所属逻辑行内的结束字符列（不含，按 `char` 计数）。
    pub char_end: usize,
    /// 该视觉子行占用的等宽视觉列宽。
    pub visual_cols: usize,
}

impl VisualSubLine {
    /// 空视觉子行常量（空逻辑行保底 1 条）。
    pub const EMPTY: Self = Self {
        byte_start: 0,
        byte_end: 0,
        char_start: 0,
        char_end: 0,
        visual_cols: 0,
    };

    /// 返回该子行包含的字符数量。
    #[must_use]
    pub const fn char_len(&self) -> usize {
        self.char_end.saturating_sub(self.char_start)
    }

    /// 返回该子行是否为空。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.byte_start == self.byte_end
    }
}

/// 逻辑坐标映射到视觉坐标后的完整定位结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VisualCursorPos {
    /// 全局 0-based 视觉行索引。
    pub visual_row: usize,
    /// 所属 0-based 逻辑行索引。
    pub logical_line: usize,
    /// 在所属逻辑行内的 0-based 视觉子行索引。
    pub sub_line_idx: usize,
    /// 相对当前视觉子行起始列的等宽视觉列偏移。
    pub visual_col: usize,
}

/// 光标行插入活动 `ime_preedit` 后的临时虚拟行局部重折行结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualImeWrap {
    /// 在逻辑行 `cursor_col` 处内联插入 `preedit` 后拼合的虚拟行文本。
    pub combined: String,
    /// 虚拟行按当前 `max_cols` 与 `tab_width` 切分的视觉子行列表（至少 1 条）。
    pub sub_lines: Vec<VisualSubLine>,
    /// `preedit` 在 `combined` 内的字节区间 `(start_byte, end_byte)`。
    pub preedit_byte_range: (usize, usize),
    /// `preedit` 在 `combined` 内的字符列区间 `(start_char, end_char)`。
    pub preedit_char_range: (usize, usize),
    /// 组合光标在 `combined` 内的字节偏移。
    pub caret_byte: usize,
    /// 组合光标在 `combined` 内的字符列索引。
    pub caret_char: usize,
    /// 组合光标在 `sub_lines` 中落点的 0-based 子行索引。
    pub caret_sub_line: usize,
    /// 组合光标相对落点子行起始列的等宽视觉列偏移。
    pub caret_visual_col: usize,
}

/// 根据文本视口可用宽度与等宽单列步进计算软换行最大列数（预留 2 列防右溢边距，保底 1 列）。
#[must_use]
pub fn compute_soft_wrap_max_cols(view_w: f32, col_w: f32) -> usize {
    if !view_w.is_finite() || !col_w.is_finite() || view_w <= 0.0 || col_w <= 0.0 {
        return 1;
    }
    ((view_w / col_w).floor() as usize)
        .saturating_sub(SOFT_WRAP_SAFETY_MARGIN_COLS)
        .max(1)
}

/// 判断字符是否属于需按双倍等宽列渲染的 Emoji / 旗帜 / 肤色修饰 / 符号呈现字符。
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

/// 计算单个扩展字素簇在当前视觉列 `current_visual_col` 处的等宽显示列宽。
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

/// 计算单行子切片从起点至局部字符偏移 `local_char_col`（不含）的视觉列宽（按字素簇对齐 Tab 与宽字符）。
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

/// 将单行 UTF-8 文本按确定性等宽字素簇规则切分为视觉子行列表（空行保底返回 1 条空子行）。
#[must_use]
pub fn wrap_line_str(line: &str, max_cols: usize, tab_width: usize) -> Vec<VisualSubLine> {
    let limit = max_cols.max(1);
    let tw = tab_width.max(1);
    if line.is_empty() {
        return vec![VisualSubLine::EMPTY];
    }

    let mut result = Vec::new();
    let mut sub_byte_start = 0usize;
    let mut sub_char_start = 0usize;
    let mut sub_visual_cols = 0usize;
    let mut cur_char_idx = 0usize;

    for (byte_idx, grapheme) in UnicodeSegmentation::grapheme_indices(line, true) {
        let g_chars = grapheme.chars().count();
        let mut g_cols = grapheme_display_cols(grapheme, sub_visual_cols, tw);

        if sub_visual_cols > 0 && sub_visual_cols + g_cols > limit {
            result.push(VisualSubLine {
                byte_start: sub_byte_start,
                byte_end: byte_idx,
                char_start: sub_char_start,
                char_end: cur_char_idx,
                visual_cols: sub_visual_cols,
            });
            sub_byte_start = byte_idx;
            sub_char_start = cur_char_idx;
            sub_visual_cols = 0;
            g_cols = grapheme_display_cols(grapheme, 0, tw);
        }

        sub_visual_cols += g_cols;
        cur_char_idx += g_chars;
    }

    result.push(VisualSubLine {
        byte_start: sub_byte_start,
        byte_end: line.len(),
        char_start: sub_char_start,
        char_end: cur_char_idx,
        visual_cols: sub_visual_cols,
    });
    result
}

/// 将单行原始字节切片（允许包含非法 UTF-8 与 CRLF）确定性切分为视觉子行列表且保证零 panic。
///
/// 非法 UTF-8 字节序列按单列替换符（宽 1 列、计 1 个逻辑字符位置）推进。
#[must_use]
pub fn wrap_line_bytes(bytes: &[u8], max_cols: usize, tab_width: usize) -> Vec<VisualSubLine> {
    let limit = max_cols.max(1);
    let tw = tab_width.max(1);
    if bytes.is_empty() {
        return vec![VisualSubLine::EMPTY];
    }

    let mut result = Vec::new();
    let mut sub_byte_start = 0usize;
    let mut sub_char_start = 0usize;
    let mut sub_visual_cols = 0usize;
    let mut cur_byte_idx = 0usize;
    let mut cur_char_idx = 0usize;

    while cur_byte_idx < bytes.len() {
        match core::str::from_utf8(&bytes[cur_byte_idx..]) {
            Ok(valid) => {
                for (rel_byte, grapheme) in UnicodeSegmentation::grapheme_indices(valid, true) {
                    let abs_byte = cur_byte_idx + rel_byte;
                    let g_chars = grapheme.chars().count();
                    let mut g_cols = grapheme_display_cols(grapheme, sub_visual_cols, tw);
                    if sub_visual_cols > 0 && sub_visual_cols + g_cols > limit {
                        result.push(VisualSubLine {
                            byte_start: sub_byte_start,
                            byte_end: abs_byte,
                            char_start: sub_char_start,
                            char_end: cur_char_idx,
                            visual_cols: sub_visual_cols,
                        });
                        sub_byte_start = abs_byte;
                        sub_char_start = cur_char_idx;
                        sub_visual_cols = 0;
                        g_cols = grapheme_display_cols(grapheme, 0, tw);
                    }
                    sub_visual_cols += g_cols;
                    cur_char_idx += g_chars;
                }
                cur_byte_idx = bytes.len();
            }
            Err(err) => {
                let valid_len = err.valid_up_to();
                if valid_len > 0 {
                    // `valid_up_to()` 保证前缀严格为合法 UTF-8。
                    if let Ok(valid) =
                        core::str::from_utf8(&bytes[cur_byte_idx..cur_byte_idx + valid_len])
                    {
                        for (rel_byte, grapheme) in
                            UnicodeSegmentation::grapheme_indices(valid, true)
                        {
                            let abs_byte = cur_byte_idx + rel_byte;
                            let g_chars = grapheme.chars().count();
                            let mut g_cols = grapheme_display_cols(grapheme, sub_visual_cols, tw);
                            if sub_visual_cols > 0 && sub_visual_cols + g_cols > limit {
                                result.push(VisualSubLine {
                                    byte_start: sub_byte_start,
                                    byte_end: abs_byte,
                                    char_start: sub_char_start,
                                    char_end: cur_char_idx,
                                    visual_cols: sub_visual_cols,
                                });
                                sub_byte_start = abs_byte;
                                sub_char_start = cur_char_idx;
                                sub_visual_cols = 0;
                                g_cols = grapheme_display_cols(grapheme, 0, tw);
                            }
                            sub_visual_cols += g_cols;
                            cur_char_idx += g_chars;
                        }
                    }
                    cur_byte_idx += valid_len;
                }

                let invalid_len = err
                    .error_len()
                    .unwrap_or_else(|| bytes.len().saturating_sub(cur_byte_idx))
                    .max(1);
                let g_cols = 1usize;
                if sub_visual_cols > 0 && sub_visual_cols + g_cols > limit {
                    result.push(VisualSubLine {
                        byte_start: sub_byte_start,
                        byte_end: cur_byte_idx,
                        char_start: sub_char_start,
                        char_end: cur_char_idx,
                        visual_cols: sub_visual_cols,
                    });
                    sub_byte_start = cur_byte_idx;
                    sub_char_start = cur_char_idx;
                    sub_visual_cols = 0;
                }
                sub_visual_cols += g_cols;
                cur_char_idx += 1;
                cur_byte_idx = (cur_byte_idx + invalid_len).min(bytes.len());
            }
        }
    }

    result.push(VisualSubLine {
        byte_start: sub_byte_start,
        byte_end: bytes.len(),
        char_start: sub_char_start,
        char_end: cur_char_idx,
        visual_cols: sub_visual_cols,
    });
    result
}

/// 逻辑行缓存与前缀和双向索引布局引擎。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoftWrapLayout {
    max_cols: usize,
    tab_width: usize,
    lines: Vec<Vec<VisualSubLine>>,
    /// 长度恒为 `lines.len() + 1`；`prefix_visual_rows[i]` 为第 `i` 个逻辑行之前的视觉行总数。
    prefix_visual_rows: Vec<usize>,
}

impl SoftWrapLayout {
    /// 从完整 UTF-8 源码构建软换行布局（使用默认 Tab 宽度 4）。
    #[must_use]
    pub fn new(source: &str, max_cols: usize) -> Self {
        Self::with_tab_width(source, max_cols, CODE_EDITOR_TAB_WIDTH)
    }

    /// 从完整 UTF-8 源码与指定 Tab 宽度构建软换行布局。
    #[must_use]
    pub fn with_tab_width(source: &str, max_cols: usize, tab_width: usize) -> Self {
        let mut layout = Self {
            max_cols: max_cols.max(1),
            tab_width: tab_width.max(1),
            lines: Vec::new(),
            prefix_visual_rows: Vec::new(),
        };
        layout.rebuild(source, max_cols);
        layout
    }

    /// 从原始字节缓冲区构建软换行布局（支持 CRLF 与非法 UTF-8 零 panic）。
    #[must_use]
    pub fn from_bytes(bytes: &[u8], max_cols: usize) -> Self {
        let limit = max_cols.max(1);
        let tw = CODE_EDITOR_TAB_WIDTH;
        let mut lines = Vec::new();
        if bytes.is_empty() {
            lines.push(vec![VisualSubLine::EMPTY]);
        } else {
            for raw_line in bytes.split(|&b| b == b'\n') {
                lines.push(wrap_line_bytes(raw_line, limit, tw));
            }
        }
        let mut layout = Self {
            max_cols: limit,
            tab_width: tw,
            lines,
            prefix_visual_rows: Vec::new(),
        };
        layout.rebuild_prefix_sums();
        layout
    }

    /// 返回当前生效的最大折行列数。
    #[must_use]
    pub const fn max_cols(&self) -> usize {
        self.max_cols
    }

    /// 返回当前生效的制表符对齐列宽。
    #[must_use]
    pub const fn tab_width(&self) -> usize {
        self.tab_width
    }

    /// 返回逻辑行总数（至少为 1）。
    #[must_use]
    pub fn logical_line_count(&self) -> usize {
        self.lines.len()
    }

    /// 返回全部逻辑行展开后的视觉行总数（至少为 1）。
    #[must_use]
    pub fn total_visual_lines(&self) -> usize {
        self.prefix_visual_rows.last().copied().unwrap_or(0)
    }

    /// 全量重建布局（仅应在视口宽度、字号、缩放或文档代际实际变化时调用）。
    pub fn rebuild(&mut self, source: &str, max_cols: usize) {
        self.max_cols = max_cols.max(1);
        self.lines.clear();
        if source.is_empty() {
            self.lines.push(vec![VisualSubLine::EMPTY]);
        } else {
            for line in source.split('\n') {
                self.lines
                    .push(wrap_line_str(line, self.max_cols, self.tab_width));
            }
        }
        self.rebuild_prefix_sums();
    }

    /// 单行增量重算：仅重新折行 `logical_line`，其余逻辑行缓存保持不变。
    pub fn update_line(&mut self, logical_line: usize, line_text: &str) {
        if logical_line >= self.lines.len() {
            return;
        }
        let new_subs = wrap_line_str(line_text, self.max_cols, self.tab_width);
        let old_count = self.lines[logical_line].len();
        let new_count = new_subs.len();
        self.lines[logical_line] = new_subs;
        if old_count != new_count {
            self.update_prefix_sums_from(logical_line);
        }
    }

    /// 区间增量重算：将 `[start_line, start_line + old_count)` 替换为 `new_lines`，仅重算受影响行。
    pub fn replace_lines(&mut self, start_line: usize, old_count: usize, new_lines: &[&str]) {
        let clamped_start = start_line.min(self.lines.len());
        let clamped_end = clamped_start
            .saturating_add(old_count)
            .min(self.lines.len());
        let wrapped: Vec<Vec<VisualSubLine>> = new_lines
            .iter()
            .map(|l| wrap_line_str(l, self.max_cols, self.tab_width))
            .collect();
        self.lines.splice(clamped_start..clamped_end, wrapped);
        if self.lines.is_empty() {
            self.lines.push(vec![VisualSubLine::EMPTY]);
        }
        self.update_prefix_sums_from(clamped_start);
    }

    /// 获取指定逻辑行的视觉子行切片。
    #[must_use]
    pub fn sub_lines(&self, logical_line: usize) -> &[VisualSubLine] {
        self.lines.get(logical_line).map_or(&[], Vec::as_slice)
    }

    /// 返回指定逻辑行首条视觉子行的全局 0-based 视觉行号（$O(1)$）。
    #[must_use]
    pub fn visual_row_start(&self, logical_line: usize) -> usize {
        self.prefix_visual_rows
            .get(logical_line)
            .copied()
            .unwrap_or_else(|| self.total_visual_lines())
    }

    /// 返回指定逻辑行占用的视觉子行数（$O(1)$）。
    #[must_use]
    pub fn visual_row_count(&self, logical_line: usize) -> usize {
        self.lines.get(logical_line).map_or(0, Vec::len)
    }

    /// $O(\log N)$ 将全局视觉行号反查为 `(logical_line, sub_line_idx)`。
    #[must_use]
    pub fn visual_to_logical(&self, visual_row: usize) -> Option<(usize, usize)> {
        let total = self.total_visual_lines();
        if total == 0 || visual_row >= total {
            return None;
        }
        // 找到最大的 `i` 使得 `prefix_visual_rows[i] <= visual_row`。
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

    /// 将 `(logical_line, char_col)` 映射到 `(visual_row, sub_line_idx)`（$O(\log K)$，$K$ 为该行子行数）。
    ///
    /// 当 `char_col` 恰好落在相邻子行边界且 `trailing_affinity == true` 时，归属前一条子行末尾；
    /// 否则归属后一条子行行首。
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

    /// 将 `(logical_line, char_col)` 映射到完整视觉定位 [`VisualCursorPos`]。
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

    /// 将指定视觉子行内的目标视觉列 `target_visual_col` 投影回逻辑字符列与尾边界亲和标记 `(char_col, trailing_affinity)`。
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
                // 若目标列已越过该字素簇中点则落到字素簇之后，否则落到之前。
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

        // 目标列落在该子行末尾或更右侧：非末子行设置 `trailing_affinity = true` 以保持停留在当前子行尾。
        Some((sub.char_end, !is_last_sub))
    }

    /// 对光标行临时插入 `ime_preedit` 后的虚拟行执行局部重折行（不修改主布局缓存）。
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
        let split_char = line_text[..split_byte].chars().count();
        let preedit_chars = preedit.chars().count();

        let mut combined = String::with_capacity(line_text.len() + preedit.len());
        combined.push_str(&line_text[..split_byte]);
        combined.push_str(preedit);
        combined.push_str(&line_text[split_byte..]);

        let caret_in_preedit_byte = if let Some((byte_pos, _)) = ime_cursor {
            let mut clamped = byte_pos.min(preedit.len());
            while clamped > 0 && !preedit.is_char_boundary(clamped) {
                clamped -= 1;
            }
            clamped
        } else {
            preedit.len()
        };
        let caret_in_preedit_char = preedit[..caret_in_preedit_byte].chars().count();
        let caret_byte = split_byte + caret_in_preedit_byte;
        let caret_char = split_char + caret_in_preedit_char;

        let sub_lines = wrap_line_str(&combined, self.max_cols, self.tab_width);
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

/// 在单行视觉子行切片中二分定位 `char_col` 所属的子行索引。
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
        // 找到第一个满足 `sub.char_end >= char_col` 的子行。
        let idx = subs.partition_point(|s| s.char_end < char_col);
        idx.min(subs.len() - 1)
    } else {
        // 找到最后一个满足 `sub.char_start <= char_col` 的子行。
        let next = subs.partition_point(|s| s.char_start <= char_col);
        next.saturating_sub(1).min(subs.len() - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_max_cols_reserves_two_column_safety_margin() {
        // 100 / 10 = 10 列，扣除 2 列安全边距后为 8 列。
        assert_eq!(compute_soft_wrap_max_cols(100.0, 10.0), 8);
        // 窄视口下保底 1 列，绝不归零或下溢。
        assert_eq!(compute_soft_wrap_max_cols(15.0, 10.0), 1);
        assert_eq!(compute_soft_wrap_max_cols(0.0, 10.0), 1);
        assert_eq!(compute_soft_wrap_max_cols(f32::NAN, 10.0), 1);
        assert_eq!(compute_soft_wrap_max_cols(100.0, 0.0), 1);
    }

    #[test]
    fn wrap_line_handles_cjk_emoji_zwj_skin_tone_flags_tab_crlf_empty_and_invalid_utf8() {
        // 空行保底 1 条视觉子行。
        let empty = wrap_line_str("", 10, 4);
        assert_eq!(empty, vec![VisualSubLine::EMPTY]);

        // CJK 宽字符（每字占 2 列）：5 个汉字在 max_cols=4 下拆为 2+2+1。
        let cjk = "\u{4e2d}\u{6587}\u{6d4b}\u{8bd5}\u{884c}";
        let cjk_subs = wrap_line_str(cjk, 4, 4);
        assert_eq!(cjk_subs.len(), 3);
        assert_eq!(
            &cjk[cjk_subs[0].byte_start..cjk_subs[0].byte_end],
            "\u{4e2d}\u{6587}"
        );
        assert_eq!(cjk_subs[0].visual_cols, 4);
        assert_eq!(
            &cjk[cjk_subs[1].byte_start..cjk_subs[1].byte_end],
            "\u{6d4b}\u{8bd5}"
        );
        assert_eq!(cjk_subs[1].visual_cols, 4);
        assert_eq!(
            &cjk[cjk_subs[2].byte_start..cjk_subs[2].byte_end],
            "\u{884c}"
        );
        assert_eq!(cjk_subs[2].visual_cols, 2);

        // Emoji ZWJ 家庭、肤色修饰与国旗序列：每个扩展字素簇占 2 列且不被拦腰截断。
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
        let wave_skin = "\u{1F44B}\u{1F3FD}";
        let flag_jp = "\u{1F1EF}\u{1F1F5}";
        let emoji_line = format!("{family}{wave_skin}{flag_jp}");
        let emoji_subs = wrap_line_str(&emoji_line, 4, 4);
        assert_eq!(emoji_subs.len(), 2);
        assert_eq!(
            &emoji_line[emoji_subs[0].byte_start..emoji_subs[0].byte_end],
            format!("{family}{wave_skin}")
        );
        assert_eq!(emoji_subs[0].visual_cols, 4);
        assert_eq!(
            &emoji_line[emoji_subs[1].byte_start..emoji_subs[1].byte_end],
            flag_jp
        );
        assert_eq!(emoji_subs[1].visual_cols, 2);

        // Tab 对齐：`"a\tb"` 在 tab_width=4 下 `a`(1) + `\t`(3) = 4 列，max_cols=4 时 `b` 折到下一子行。
        let tab_subs = wrap_line_str("a\tb", 4, 4);
        assert_eq!(tab_subs.len(), 2);
        assert_eq!(tab_subs[0].visual_cols, 4);
        assert_eq!(tab_subs[1].visual_cols, 1);

        // CRLF 末尾 `\r` 不占列宽，不触发多余折行。
        let crlf_subs = wrap_line_str("abcd\r", 4, 4);
        assert_eq!(crlf_subs.len(), 1);
        assert_eq!(crlf_subs[0].visual_cols, 4);

        // 非法 UTF-8 字节流零 panic 且产出确定性折行。
        let invalid: &[u8] = b"ab\xFF\xFE\x80cd\r\n\xF0\x9F";
        let invalid_layout = SoftWrapLayout::from_bytes(invalid, 4);
        assert_eq!(invalid_layout.logical_line_count(), 2);
        assert!(invalid_layout.total_visual_lines() >= 3);
        // 任意非法字节切片直接调用 wrap_line_bytes 亦不 panic。
        let bad_subs = wrap_line_bytes(b"\xFF\xFE\xC0\xAF\xED\xA0\x80xyz", 3, 4);
        assert!(bad_subs.len() >= 2);
    }

    #[test]
    fn bidirectional_mapping_and_incremental_single_line_update() {
        let mut lines: Vec<String> = (0..100)
            .map(|i| format!("line_{i:03}_abcdefghij"))
            .collect();
        let source = lines.join("\n");
        let mut layout = SoftWrapLayout::new(&source, 8);

        // 校验前缀和与全量映射一致。
        let total = layout.total_visual_lines();
        assert!(total > 100);
        for v in 0..total {
            let (l, s) = layout.visual_to_logical(v).unwrap();
            assert_eq!(layout.visual_row_start(l) + s, v);
            assert!(s < layout.visual_row_count(l));
        }
        assert_eq!(layout.visual_to_logical(total), None);

        // 仅编辑第 42 行为更长内容，校验局部增量更新与全量重建完全等价。
        lines[42] = "x".repeat(40);
        layout.update_line(42, &lines[42]);
        let full = SoftWrapLayout::new(&lines.join("\n"), 8);
        assert_eq!(layout, full);
    }

    #[test]
    fn virtual_ime_wrap_does_not_mutate_cached_layout() {
        let line = "abcdef";
        let layout = SoftWrapLayout::new(line, 6);
        assert_eq!(layout.total_visual_lines(), 1);

        let vwrap =
            layout.wrap_virtual_line(line, 6, "\u{4e2d}\u{6587}\u{8f93}\u{5165}", Some((6, 6)));
        assert_eq!(vwrap.combined, "abcdef\u{4e2d}\u{6587}\u{8f93}\u{5165}");
        assert_eq!(vwrap.sub_lines.len(), 3);
        assert_eq!(vwrap.caret_sub_line, 1);
        assert_eq!(vwrap.caret_visual_col, 4);
        // 主布局缓存未被修改。
        assert_eq!(layout.total_visual_lines(), 1);
    }

    #[test]
    fn large_30k_lines_and_2mib_single_line_local_rewrap_zero_panic() {
        // 场景 1：30,000 行大文档初始化 + 单行增量击键重折行。
        let mut lines: Vec<String> = (0..30_000)
            .map(|i| format!("let entry_{i} = \"payload_{i}_value\";"))
            .collect();
        let big_doc = lines.join("\n");
        let mut layout_30k = SoftWrapLayout::new(&big_doc, 24);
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

        // 场景 2：2 MiB 单长行（压缩 JSON 类）全量构建与击键局部重折行零 panic。
        let unit = r#"{"k":"value_0123456789","n":42},"#;
        let repeats = (2 * 1024 * 1024) / unit.len();
        let mut huge_line = String::with_capacity(repeats * unit.len() + 16);
        huge_line.push('[');
        for _ in 0..repeats {
            huge_line.push_str(unit);
        }
        huge_line.push(']');
        assert!(huge_line.len() >= 2 * 1024 * 1024 - 64);

        let mut layout_2m = SoftWrapLayout::new(&huge_line, 80);
        assert_eq!(layout_2m.logical_line_count(), 1);
        let expected_rows = huge_line.len().div_ceil(80);
        assert_eq!(layout_2m.total_visual_lines(), expected_rows);

        // 模拟单次击键插入并局部重折行。
        huge_line.push('!');
        layout_2m.update_line(0, &huge_line);
        let last_v = layout_2m.total_visual_lines() - 1;
        assert_eq!(layout_2m.visual_to_logical(last_v), Some((0, last_v)));
    }
}
