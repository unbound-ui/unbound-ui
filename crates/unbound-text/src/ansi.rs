//! 零外部依赖 ANSI SGR（Select Graphic Rendition）解析器与控制序列剥离器。
//!
//! 面向虚拟化控制台（`TerminalView` / `ConsoleBuffer`）设计：
//! - 16 色标准与高亮色映射到 [`Token::ANSI_BLACK`]..=[`Token::ANSI_BRIGHT_WHITE`]，明暗主题切换零重解析；
//! - xterm-256 色与 24-bit TrueColor 直接解码为 [`SpanColor::Rgba`]，走 GPU 单批次 `DIRECT_RGBA_FILL`；
//! - 对不含 `ESC (0x1B)` 字节的普通文本行提供快路径，避免逐字节状态机扫描；
//! - 安全剥离非 SGR 的 CSI 以及带长度上限保护的 OSC / DCS / APC / PM / SOS 控制序列。

use std::ops::Range;

use unbound_theme::Token;

use crate::shaping::{SpanColor, TextSpan, TextStyle};

/// 有界控制序列（OSC / DCS / APC / PM / SOS）的最大扫描字节数，防止未闭合畸形序列阻塞解析。
const MAX_BOUNDED_SEQ_BYTES: usize = 4096;

/// 单个 SGR CSI 序列在栈上解析的最大参数个数。
const MAX_SGR_PARAMS: usize = 24;

/// 粗体属性位（SGR `1m`）。
pub const ANSI_FLAG_BOLD: u8 = 1 << 0;
/// 弱化/暗淡属性位（SGR `2m`）。
pub const ANSI_FLAG_DIM: u8 = 1 << 1;
/// 斜体属性位（SGR `3m`）。
pub const ANSI_FLAG_ITALIC: u8 = 1 << 2;
/// 下划线属性位（SGR `4m`）。
pub const ANSI_FLAG_UNDERLINE: u8 = 1 << 3;
/// 反色属性位（SGR `7m`）。
pub const ANSI_FLAG_INVERSE: u8 = 1 << 4;
/// 删除线属性位（SGR `9m`）。
pub const ANSI_FLAG_STRIKETHROUGH: u8 = 1 << 5;

/// 当前生效的 ANSI SGR 文本样式状态，可跨行持久传递。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct AnsiStyle {
    /// 可选前景色；`None` 表示沿用默认前景。
    pub fg: Option<SpanColor>,
    /// 可选背景色；`None` 表示无背景填充。
    pub bg: Option<SpanColor>,
    /// 样式属性位掩码（`ANSI_FLAG_*`）。
    pub flags: u8,
}

impl AnsiStyle {
    /// 当前是否处于完全默认的未修饰状态。
    #[must_use]
    pub const fn is_default(self) -> bool {
        self.fg.is_none() && self.bg.is_none() && self.flags == 0
    }

    /// 重置全部颜色与属性位。
    pub fn reset(&mut self) {
        self.fg = None;
        self.bg = None;
        self.flags = 0;
    }

    /// 是否启用粗体（SGR `1m`）。
    #[must_use]
    pub const fn is_bold(self) -> bool {
        (self.flags & ANSI_FLAG_BOLD) != 0
    }

    /// 是否启用弱化/暗淡（SGR `2m`）。
    #[must_use]
    pub const fn is_dim(self) -> bool {
        (self.flags & ANSI_FLAG_DIM) != 0
    }

    /// 是否启用斜体（SGR `3m`）。
    #[must_use]
    pub const fn is_italic(self) -> bool {
        (self.flags & ANSI_FLAG_ITALIC) != 0
    }

    /// 是否启用下划线（SGR `4m`）。
    #[must_use]
    pub const fn is_underline(self) -> bool {
        (self.flags & ANSI_FLAG_UNDERLINE) != 0
    }

    /// 是否启用反色（SGR `7m`）。
    #[must_use]
    pub const fn is_inverse(self) -> bool {
        (self.flags & ANSI_FLAG_INVERSE) != 0
    }

    /// 是否启用删除线（SGR `9m`）。
    #[must_use]
    pub const fn is_strikethrough(self) -> bool {
        (self.flags & ANSI_FLAG_STRIKETHROUGH) != 0
    }
}

/// 剥离控制序列后的单个 ANSI 样式片段。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnsiSpan {
    /// 对应 [`AnsiLine::plain`] 中的 UTF-8 字节范围。
    pub range: Range<usize>,
    /// 该字节范围内的 ANSI 样式。
    pub style: AnsiStyle,
}

/// 单行 ANSI 解析结果：纯文本与按字节范围切分的样式片段列表。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnsiLine {
    /// 剥离所有控制序列后的纯 UTF-8 文本。
    pub plain: String,
    /// 非默认样式的片段列表（按字节序递增、互不重叠）。
    pub spans: Vec<AnsiSpan>,
}

/// 将 xterm-256 调色板索引解码为 [`SpanColor`]。
///
/// - `0..=15` 映射至主题自适应 [`Token::ansi16`]；
/// - `16..=231` 解码为 6×6×6 RGB 立方体；
/// - `232..=255` 解码为 24 级灰阶。
#[must_use]
#[inline]
pub const fn ansi_256_to_span_color(idx: u8) -> SpanColor {
    match idx {
        0..=15 => SpanColor::Token(Token::ansi16(idx)),
        16..=231 => {
            const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];
            let n = idx - 16;
            let r = CUBE[(n / 36) as usize];
            let g = CUBE[((n / 6) % 6) as usize];
            let b = CUBE[(n % 6) as usize];
            SpanColor::Rgba([r, g, b, 255])
        }
        232..=255 => {
            let v = 8 + 10 * (idx - 232);
            SpanColor::Rgba([v, v, v, 255])
        }
    }
}

/// 以有状态方式解析单行 ANSI 文本，并将行尾样式写回 `state` 供下一行延续。
///
/// 当输入不含 `0x1B` 字节时直接走快路径，不进入转义序列状态机。
#[must_use]
pub fn parse_ansi_line(raw: &str, state: &mut AnsiStyle) -> AnsiLine {
    let bytes = raw.as_bytes();
    if !bytes.contains(&0x1B) {
        let plain = raw.to_owned();
        let spans = if state.is_default() || plain.is_empty() {
            Vec::new()
        } else {
            vec![AnsiSpan {
                range: 0..plain.len(),
                style: *state,
            }]
        };
        return AnsiLine { plain, spans };
    }

    let mut plain = String::with_capacity(raw.len());
    let mut spans: Vec<AnsiSpan> = Vec::new();
    let mut i = 0usize;
    let mut seg_start = 0usize;

    while i < bytes.len() {
        if bytes[i] != 0x1B {
            i += 1;
            continue;
        }

        if i > seg_start {
            if let Some(seg) = raw.get(seg_start..i) {
                push_plain_segment(&mut plain, &mut spans, seg, *state);
            }
        }

        i = consume_escape_sequence(bytes, i, Some(state));
        seg_start = i;
    }

    if seg_start < bytes.len() {
        if let Some(seg) = raw.get(seg_start..) {
            push_plain_segment(&mut plain, &mut spans, seg, *state);
        }
    }

    AnsiLine { plain, spans }
}

/// 以独立无状态方式解析单行 ANSI 文本（初始样式为默认值）。
#[must_use]
pub fn parse_ansi_single_line(raw: &str) -> AnsiLine {
    let mut state = AnsiStyle::default();
    parse_ansi_line(raw, &mut state)
}

/// 剥离字符串中的全部 ANSI CSI / OSC / DCS / APC / PM / SOS 与双字节 ESC 控制序列。
#[must_use]
pub fn strip_ansi(raw: &str) -> String {
    let bytes = raw.as_bytes();
    if !bytes.contains(&0x1B) {
        return raw.to_owned();
    }

    let mut plain = String::with_capacity(raw.len());
    let mut i = 0usize;
    let mut seg_start = 0usize;

    while i < bytes.len() {
        if bytes[i] != 0x1B {
            i += 1;
            continue;
        }

        if i > seg_start {
            if let Some(seg) = raw.get(seg_start..i) {
                plain.push_str(seg);
            }
        }

        i = consume_escape_sequence(bytes, i, None);
        seg_start = i;
    }

    if seg_start < bytes.len() {
        if let Some(seg) = raw.get(seg_start..) {
            plain.push_str(seg);
        }
    }

    plain
}

/// 将 [`AnsiSpan`] 列表转换为连续覆盖 `0..plain_len` 的 [`TextSpan`] 列表，
/// 供 `RichTextLineDesc` 与 `TextCtx::shape_rich_line` 直接塑形与渲染。
#[must_use]
pub fn ansi_spans_to_text_spans(
    plain_len: usize,
    spans: &[AnsiSpan],
    base_style: &TextStyle,
    default_fg: SpanColor,
) -> Vec<TextSpan> {
    if plain_len == 0 {
        return Vec::new();
    }
    if spans.is_empty() {
        return vec![TextSpan::new(0..plain_len, base_style.clone(), default_fg)];
    }

    let mut out = Vec::with_capacity(spans.len() * 2 + 1);
    let mut cursor = 0usize;

    for span in spans {
        let start = span.range.start.min(plain_len);
        let end = span.range.end.min(plain_len);
        if end <= start {
            continue;
        }
        if start > cursor {
            out.push(TextSpan::new(cursor..start, base_style.clone(), default_fg));
        }

        let s = span.style;
        let mut style = base_style.clone();
        if s.is_bold() {
            style.weight = 700;
        }
        if s.is_italic() {
            style.italic = true;
        }

        let (fg, bg) = if s.is_inverse() {
            let resolved_fg = s.fg.unwrap_or(default_fg);
            let resolved_bg = s.bg.unwrap_or(SpanColor::Token(Token::CODE_BG));
            (resolved_bg, Some(resolved_fg))
        } else {
            (s.fg.unwrap_or(default_fg), s.bg)
        };

        let mut ts = TextSpan::new(start..end, style, fg)
            .with_underline(s.is_underline())
            .with_strikethrough(s.is_strikethrough())
            .with_dim(s.is_dim());
        if let Some(bg_color) = bg {
            ts = ts.with_background(bg_color);
        }
        out.push(ts);
        cursor = end;
    }

    if cursor < plain_len {
        out.push(TextSpan::new(
            cursor..plain_len,
            base_style.clone(),
            default_fg,
        ));
    }

    out
}

/// 将一段纯文本追加至输出缓冲，并在样式非默认时合并或新增 [`AnsiSpan`]。
fn push_plain_segment(
    plain: &mut String,
    spans: &mut Vec<AnsiSpan>,
    segment: &str,
    style: AnsiStyle,
) {
    if segment.is_empty() {
        return;
    }
    let start = plain.len();
    plain.push_str(segment);
    let end = plain.len();

    if style.is_default() {
        return;
    }

    if let Some(last) = spans.last_mut() {
        if last.range.end == start && last.style == style {
            last.range.end = end;
            return;
        }
    }
    spans.push(AnsiSpan {
        range: start..end,
        style,
    });
}

/// 将字节索引向前对齐到合法的 UTF-8 字符边界（跳过续字节 `10xxxxxx`），
/// 防止畸形或超长转义序列截断在多字节字符中间触发切片 panic。
fn align_to_utf8_char_boundary(bytes: &[u8], mut idx: usize) -> usize {
    idx = idx.min(bytes.len());
    while idx < bytes.len() && (bytes[idx] & 0xC0) == 0x80 {
        idx += 1;
    }
    idx
}

/// 从 `esc_idx`（指向 `0x1B`）消费一条转义序列并返回下一个待处理字节索引。
///
/// 当 `state` 为 `Some` 且遇到合法 SGR（`CSI ... m`）时同步更新样式状态。
fn consume_escape_sequence(bytes: &[u8], esc_idx: usize, state: Option<&mut AnsiStyle>) -> usize {
    let next = esc_idx + 1;
    if next >= bytes.len() {
        return bytes.len();
    }

    let raw_next = match bytes[next] {
        // CSI: ESC [ param_bytes(0x30..=0x3F)* intermediate(0x20..=0x2F)* final(0x40..=0x7E)
        b'[' => {
            let param_start = next + 1;
            let mut j = param_start;
            while j < bytes.len() && (0x30..=0x3F).contains(&bytes[j]) {
                j += 1;
            }
            let param_end = j;
            while j < bytes.len() && (0x20..=0x2F).contains(&bytes[j]) {
                j += 1;
            }
            if j < bytes.len() && (0x40..=0x7E).contains(&bytes[j]) {
                let final_byte = bytes[j];
                if final_byte == b'm' && param_end == j {
                    if let Some(style) = state {
                        apply_sgr_params(&bytes[param_start..param_end], style);
                    }
                }
                j + 1
            } else {
                // 未闭合的 CSI 序列，跳过 ESC [ 及其后已扫描的参数字节。
                j
            }
        }
        // OSC: ESC ] ... (BEL | ST)，带 4 KiB 长度护栏。
        b']' => consume_bounded_string_seq(bytes, next + 1, true),
        // DCS (P), SOS (X), PM (^), APC (_): ESC <ch> ... ST，带 4 KiB 长度护栏。
        b'P' | b'X' | b'^' | b'_' => consume_bounded_string_seq(bytes, next + 1, false),
        // 双字节 ESC 序列（含三字节字符集指定如 ESC ( B）。
        b'(' | b')' | b'*' | b'+' => (next + 2).min(bytes.len()),
        _ => (next + 1).min(bytes.len()),
    };
    align_to_utf8_char_boundary(bytes, raw_next)
}

/// 扫描带长度上限的字符串型控制序列（OSC / DCS / APC / PM / SOS），直至 BEL 或 ST（`ESC \`）。
fn consume_bounded_string_seq(bytes: &[u8], start: usize, allow_bel: bool) -> usize {
    let limit = start.saturating_add(MAX_BOUNDED_SEQ_BYTES).min(bytes.len());
    let mut j = start;
    while j < limit {
        let b = bytes[j];
        if allow_bel && b == 0x07 {
            return j + 1;
        }
        if b == 0x1B && j + 1 < bytes.len() && bytes[j + 1] == b'\\' {
            return j + 2;
        }
        j += 1;
    }
    limit
}

/// SGR 参数项：记录数值及其后紧跟的分隔符是否为冒号（用于区分 ISO-8613-6 `38:2::r:g:b` 子参数）。
#[derive(Copy, Clone, Default)]
struct SgrParam {
    value: u16,
    /// `true` 表示该项与下一项由 `:` 分隔（同一复合参数的子项）。
    colon_next: bool,
    /// `true` 表示该位置为空参数（如 `38:2::255:0:0` 中的色彩空间占位）。
    empty: bool,
}

/// 解析 SGR 参数字节切片并就地更新 `AnsiStyle`（纯栈缓冲，零堆分配）。
fn apply_sgr_params(param_bytes: &[u8], style: &mut AnsiStyle) {
    if param_bytes.is_empty() {
        style.reset();
        return;
    }

    let mut params = [SgrParam::default(); MAX_SGR_PARAMS];
    let mut count = 0usize;
    let mut cur_val = 0u16;
    let mut has_digit = false;

    for &b in param_bytes {
        match b {
            b'0'..=b'9' => {
                cur_val = cur_val
                    .saturating_mul(10)
                    .saturating_add(u16::from(b - b'0'));
                has_digit = true;
            }
            b';' | b':' => {
                if count < MAX_SGR_PARAMS {
                    params[count] = SgrParam {
                        value: if has_digit { cur_val } else { 0 },
                        colon_next: b == b':',
                        empty: !has_digit,
                    };
                    count += 1;
                }
                cur_val = 0;
                has_digit = false;
            }
            _ => {
                // 非法 SGR 参数字节（如私有模式 `?` / `>`），安全忽略整条序列。
                return;
            }
        }
    }
    if count < MAX_SGR_PARAMS {
        params[count] = SgrParam {
            value: if has_digit { cur_val } else { 0 },
            colon_next: false,
            empty: !has_digit,
        };
        count += 1;
    }

    let mut idx = 0usize;
    while idx < count {
        let code = params[idx].value;
        match code {
            0 => style.reset(),
            1 => style.flags |= ANSI_FLAG_BOLD,
            2 => style.flags |= ANSI_FLAG_DIM,
            3 => style.flags |= ANSI_FLAG_ITALIC,
            4 => style.flags |= ANSI_FLAG_UNDERLINE,
            7 => style.flags |= ANSI_FLAG_INVERSE,
            9 => style.flags |= ANSI_FLAG_STRIKETHROUGH,
            22 => style.flags &= !(ANSI_FLAG_BOLD | ANSI_FLAG_DIM),
            23 => style.flags &= !ANSI_FLAG_ITALIC,
            24 => style.flags &= !ANSI_FLAG_UNDERLINE,
            27 => style.flags &= !ANSI_FLAG_INVERSE,
            29 => style.flags &= !ANSI_FLAG_STRIKETHROUGH,
            30..=37 => {
                style.fg = Some(SpanColor::Token(Token::ansi16((code - 30) as u8)));
            }
            38 => {
                let (color, consumed) = parse_extended_color(&params[idx..count]);
                if let Some(c) = color {
                    style.fg = Some(c);
                }
                idx += consumed;
                continue;
            }
            39 => style.fg = None,
            40..=47 => {
                style.bg = Some(SpanColor::Token(Token::ansi16((code - 40) as u8)));
            }
            48 => {
                let (color, consumed) = parse_extended_color(&params[idx..count]);
                if let Some(c) = color {
                    style.bg = Some(c);
                }
                idx += consumed;
                continue;
            }
            49 => style.bg = None,
            90..=97 => {
                style.fg = Some(SpanColor::Token(Token::ansi16((code - 90 + 8) as u8)));
            }
            100..=107 => {
                style.bg = Some(SpanColor::Token(Token::ansi16((code - 100 + 8) as u8)));
            }
            _ => {}
        }
        idx += 1;
    }
}

/// 解析 `38` / `48` 扩展颜色序列（支持 `38;5;n`、`38;2;r;g;b` 及冒号形式 `38:5:n`、`38:2::r:g:b`、`38:2:r:g:b`）。
///
/// 返回 `(解析结果, 消费的参数项数)`，消费数至少为 1 以保证调用方循环严格前进。
fn parse_extended_color(slice: &[SgrParam]) -> (Option<SpanColor>, usize) {
    if slice.len() < 2 {
        return (None, 1);
    }
    let mode = slice[1].value;
    match mode {
        5 => {
            if slice.len() >= 3 {
                let color_idx = slice[2].value.min(255) as u8;
                (Some(ansi_256_to_span_color(color_idx)), 3)
            } else {
                (None, slice.len())
            }
        }
        2 => {
            // ISO-8613-6 冒号变体常带色彩空间 ID 槽位：`38:2:<cs>:r:g:b`（如 `38:2::255:128:0`）。
            let is_colon_cs = slice[0].colon_next
                && slice[1].colon_next
                && slice.len() >= 6
                && (slice[2].empty || slice[2].colon_next);
            if is_colon_cs {
                let r = slice[3].value.min(255) as u8;
                let g = slice[4].value.min(255) as u8;
                let b = slice[5].value.min(255) as u8;
                (Some(SpanColor::Rgba([r, g, b, 255])), 6)
            } else if slice.len() >= 5 {
                let r = slice[2].value.min(255) as u8;
                let g = slice[3].value.min(255) as u8;
                let b = slice[4].value.min(255) as u8;
                (Some(SpanColor::Rgba([r, g, b, 255])), 5)
            } else {
                (None, slice.len())
            }
        }
        _ => (None, 2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_line_fast_path_produces_empty_spans() {
        let line = parse_ansi_single_line("hello plain terminal");
        assert_eq!(line.plain, "hello plain terminal");
        assert!(line.spans.is_empty());
        assert_eq!(strip_ansi("hello plain terminal"), "hello plain terminal");
    }

    #[test]
    fn sgr_16_256_truecolor_and_attributes_parse_accurately() {
        let raw = "\x1b[1;31mERR\x1b[0m \x1b[38;5;196mhot\x1b[0m \x1b[38;2;10;20;30;48;2;40;50;60;2;3;4;9mrgb\x1b[22;23;24;29;39;49m end";
        let line = parse_ansi_single_line(raw);
        assert_eq!(line.plain, "ERR hot rgb end");
        assert_eq!(line.spans.len(), 3);

        assert_eq!(line.plain.get(line.spans[0].range.clone()), Some("ERR"));
        assert_eq!(
            line.spans[0].style.fg,
            Some(SpanColor::Token(Token::ANSI_RED))
        );
        assert!(line.spans[0].style.is_bold());

        assert_eq!(line.plain.get(line.spans[1].range.clone()), Some("hot"));
        assert_eq!(line.spans[1].style.fg, Some(ansi_256_to_span_color(196)));

        assert_eq!(line.plain.get(line.spans[2].range.clone()), Some("rgb"));
        assert_eq!(
            line.spans[2].style.fg,
            Some(SpanColor::Rgba([10, 20, 30, 255]))
        );
        assert_eq!(
            line.spans[2].style.bg,
            Some(SpanColor::Rgba([40, 50, 60, 255]))
        );
        assert!(line.spans[2].style.is_dim());
        assert!(line.spans[2].style.is_italic());
        assert!(line.spans[2].style.is_underline());
        assert!(line.spans[2].style.is_strikethrough());
    }

    #[test]
    fn iso_colon_truecolor_and_osc_csi_stripping() {
        let raw =
            "\x1b]8;;https://example.com\x07\x1b[38:2::255:128:64mLINK\x1b[2K\x1b[0m\x1b]8;;\x1b\\";
        let line = parse_ansi_single_line(raw);
        assert_eq!(line.plain, "LINK");
        assert_eq!(line.spans.len(), 1);
        assert_eq!(
            line.spans[0].style.fg,
            Some(SpanColor::Rgba([255, 128, 64, 255]))
        );
        assert_eq!(strip_ansi(raw), "LINK");
    }

    #[test]
    fn stateful_parsing_carries_style_across_lines() {
        let mut state = AnsiStyle::default();
        let l1 = parse_ansi_line("\x1b[92mstart", &mut state);
        let l2 = parse_ansi_line("continued", &mut state);
        let l3 = parse_ansi_line("done\x1b[0m plain", &mut state);

        assert_eq!(l1.plain, "start");
        assert_eq!(l2.plain, "continued");
        assert_eq!(l2.spans.len(), 1);
        assert_eq!(
            l2.spans[0].style.fg,
            Some(SpanColor::Token(Token::ANSI_BRIGHT_GREEN))
        );
        assert_eq!(l3.plain, "done plain");
        assert_eq!(l3.spans.len(), 1);
        assert_eq!(l3.plain.get(l3.spans[0].range.clone()), Some("done"));
        assert!(state.is_default());
    }

    #[test]
    fn inverse_and_text_span_conversion_cover_full_line() {
        let line = parse_ansi_single_line("a \x1b[7;33mWARN\x1b[0m z");
        let base = TextStyle::monospace(12.5);
        let text_spans = ansi_spans_to_text_spans(
            line.plain.len(),
            &line.spans,
            &base,
            SpanColor::Token(Token::CODE_TEXT),
        );
        assert_eq!(text_spans.len(), 3);
        assert_eq!(text_spans[0].range, 0..2);
        assert_eq!(text_spans[0].color, SpanColor::Token(Token::CODE_TEXT));
        assert_eq!(text_spans[1].range, 2..6);
        assert_eq!(text_spans[1].color, SpanColor::Token(Token::CODE_BG));
        assert_eq!(
            text_spans[1].background,
            Some(SpanColor::Token(Token::ANSI_YELLOW))
        );
        assert_eq!(text_spans[2].range, 6..8);
    }

    #[test]
    fn ansi_256_palette_matches_xterm_formula() {
        assert_eq!(
            ansi_256_to_span_color(0),
            SpanColor::Token(Token::ANSI_BLACK)
        );
        assert_eq!(
            ansi_256_to_span_color(15),
            SpanColor::Token(Token::ANSI_BRIGHT_WHITE)
        );
        assert_eq!(ansi_256_to_span_color(16), SpanColor::Rgba([0, 0, 0, 255]));
        assert_eq!(
            ansi_256_to_span_color(231),
            SpanColor::Rgba([255, 255, 255, 255])
        );
        assert_eq!(ansi_256_to_span_color(232), SpanColor::Rgba([8, 8, 8, 255]));
        assert_eq!(
            ansi_256_to_span_color(255),
            SpanColor::Rgba([238, 238, 238, 255])
        );
    }

    #[test]
    fn malformed_escapes_before_multibyte_utf8_preserve_trailing_text() {
        // ESC 后紧跟多字节 UTF-8 或三字节字符集前缀截断在多字节字符中时，
        // 解析器必须对齐到合法 UTF-8 边界，不得发生切片 panic。
        let cases = ["a\x1b🚀tail", "a\x1b(éok", "a\x1b[31🚀ok"];
        for input in cases {
            let parsed = parse_ansi_single_line(input);
            assert!(parsed.plain.starts_with('a'));
            assert!(parsed.plain.ends_with("tail") || parsed.plain.ends_with("ok"));
            let stripped = strip_ansi(input);
            assert_eq!(stripped, parsed.plain);
        }

        // 未闭合超长 OSC 命中 4 KiB 护栏且刚好落在多字节字符中间。
        let mut long_osc = String::from("pre\x1b]");
        long_osc.push_str(&"a".repeat(MAX_BOUNDED_SEQ_BYTES - 1));
        long_osc.push_str("🚀post");
        let parsed = parse_ansi_single_line(&long_osc);
        assert!(parsed.plain.starts_with("pre"));
        assert!(parsed.plain.ends_with("post"));
    }
}
