use super::language::SyntaxLanguage;
use super::tables::{LanguageSpec, LexerFamily, spec_for, table_contains};
use super::theme::{SyntaxSpan, SyntaxToken};

pub const MODE_NORMAL: u8 = 0;
pub const MODE_BLOCK_COMMENT: u8 = 1;
pub const MODE_MULTILINE_STRING: u8 = 2;
pub const MODE_RAW_STRING: u8 = 3;
pub const MODE_MARKUP_COMMENT: u8 = 4;
pub const MODE_MARKUP_TAG: u8 = 5;
pub const MODE_FENCE_BODY: u8 = 6;

const FLAG_TRIPLE_QUOTE: u8 = 1 << 0;
const FLAG_ESCAPE_AWARE: u8 = 1 << 2;
const FLAG_PS_COMMENT: u8 = 1 << 3;
const FLAG_HS_COMMENT: u8 = 1 << 4;
const FLAG_LUA_COMMENT: u8 = 1 << 5;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct LineHighlightState {
    pub mode: u8,
    pub depth_or_count: u8,
    pub delim: u8,
    pub flags: u8,
}

const _: () = assert!(core::mem::size_of::<LineHighlightState>() == 4);

#[must_use]
pub fn highlight_line_stateful(
    lang: SyntaxLanguage,
    line: &str,
    state: LineHighlightState,
) -> (Vec<SyntaxSpan>, LineHighlightState) {
    let mut out = Vec::new();
    let next = highlight_line_into(lang, line, state, &mut out);
    (out, next)
}

pub fn highlight_line_into(
    lang: SyntaxLanguage,
    line: &str,
    state: LineHighlightState,
    out: &mut Vec<SyntaxSpan>,
) -> LineHighlightState {
    out.clear();
    lex_line_internal(lang, line, state, Some(out))
}

#[must_use]
pub fn advance_line_state(
    lang: SyntaxLanguage,
    state: LineHighlightState,
    line: &str,
) -> LineHighlightState {
    lex_line_internal(lang, line, state, None)
}

#[inline]
fn emit(out: &mut Option<&mut Vec<SyntaxSpan>>, start: usize, end: usize, token: SyntaxToken) {
    if end <= start {
        return;
    }
    if let Some(vec) = out.as_mut() {
        if let Some(last) = vec.last_mut() {
            if last.range.end == start && last.token == token {
                last.range.end = end;
                return;
            }
        }
        vec.push(SyntaxSpan {
            range: start..end,
            token,
        });
    }
}

#[inline]
fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

#[inline]
fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[inline]
fn next_utf8_index(bytes: &[u8], idx: usize) -> usize {
    let mut i = idx + 1;
    while i < bytes.len() && (bytes[i] & 0xC0) == 0x80 {
        i += 1;
    }
    i
}

fn lex_line_internal(
    lang: SyntaxLanguage,
    line: &str,
    state: LineHighlightState,
    mut out: Option<&mut Vec<SyntaxSpan>>,
) -> LineHighlightState {
    if line.is_empty() {
        return state;
    }
    let spec = spec_for(lang);
    match spec.family {
        LexerFamily::PlainText => {
            emit(&mut out, 0, line.len(), SyntaxToken::Plain);
            LineHighlightState::default()
        }
        LexerFamily::CFamily | LexerFamily::HashScript | LexerFamily::DashSemi => {
            lex_code_family(lang, spec, line, state, &mut out)
        }
        LexerFamily::Markup => lex_markup_line(line, state, &mut out),
        LexerFamily::Css => lex_css_line(line, state, &mut out),
        LexerFamily::LaTeX => lex_latex_line(line, &mut out),
        LexerFamily::Markdown => lex_markdown_line(line, state, &mut out),
        LexerFamily::Json => lex_json_line(line, state, &mut out),
        LexerFamily::Ini => lex_ini_line(line, &mut out),
        LexerFamily::Diff => lex_diff_line(line, &mut out),
        LexerFamily::Log => lex_log_line(line, &mut out),
        LexerFamily::Csv => lex_csv_line(line, &mut out),
        LexerFamily::Hex => lex_hex_line(line, &mut out),
    }
}

fn lex_code_family(
    lang: SyntaxLanguage,
    spec: &LanguageSpec,
    line: &str,
    mut state: LineHighlightState,
    out: &mut Option<&mut Vec<SyntaxSpan>>,
) -> LineHighlightState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    if state.mode != MODE_NORMAL {
        i = resume_code_state(spec, bytes, 0, &mut state, out);
    }

    if i == 0 && state.mode == MODE_NORMAL {
        let mut ws = 0usize;
        while ws < len && (bytes[ws] == b' ' || bytes[ws] == b'\t') {
            ws += 1;
        }
        if spec.hash_preprocessor && ws < len && bytes[ws] == b'#' {
            if ws > 0 {
                emit(out, 0, ws, SyntaxToken::Plain);
            }
            emit(out, ws, len, SyntaxToken::Attribute);
            return state;
        }
        if spec.batch_comments && ws < len {
            let rest = line.get(ws..).unwrap_or("");
            if rest.starts_with("::")
                || (crate::starts_with_ignore_ascii_case(rest, "rem")
                    && (rest.len() == 3 || bytes[ws + 3].is_ascii_whitespace()))
            {
                if ws > 0 {
                    emit(out, 0, ws, SyntaxToken::Plain);
                }
                emit(out, ws, len, SyntaxToken::Comment);
                return state;
            }
        }
        if lang == SyntaxLanguage::Rust && ws + 1 < len && bytes[ws] == b'#' {
            let is_attr = bytes[ws + 1] == b'['
                || (ws + 2 < len && bytes[ws + 1] == b'!' && bytes[ws + 2] == b'[');
            if is_attr {
                if ws > 0 {
                    emit(out, 0, ws, SyntaxToken::Plain);
                }
                emit(out, ws, len, SyntaxToken::Attribute);
                return state;
            }
        }
    }

    while i < len {
        let b = bytes[i];

        if b == b' ' || b == b'\t' || b == b'\r' {
            let start = i;
            i += 1;
            while i < len && (bytes[i] == b' ' || bytes[i] == b'\t' || bytes[i] == b'\r') {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Plain);
            continue;
        }

        if spec.slash_comments && b == b'/' && i + 1 < len {
            if bytes[i + 1] == b'/' {
                emit(out, i, len, SyntaxToken::Comment);
                return state;
            }
            if bytes[i + 1] == b'*' {
                state = LineHighlightState {
                    mode: MODE_BLOCK_COMMENT,
                    depth_or_count: 1,
                    delim: b'*',
                    flags: 0,
                };
                let start = i;
                i = scan_slash_block_comment(spec.nested_block_comments, bytes, i + 2, &mut state);
                emit(out, start, i, SyntaxToken::Comment);
                continue;
            }
        }

        if spec.powershell_block_comments && b == b'<' && i + 1 < len && bytes[i + 1] == b'#' {
            state = LineHighlightState {
                mode: MODE_BLOCK_COMMENT,
                depth_or_count: 1,
                delim: b'#',
                flags: FLAG_PS_COMMENT,
            };
            let start = i;
            i = scan_ps_block_comment(bytes, i + 2, &mut state);
            emit(out, start, i, SyntaxToken::Comment);
            continue;
        }

        if spec.haskell_block_comments && b == b'{' && i + 1 < len && bytes[i + 1] == b'-' {
            state = LineHighlightState {
                mode: MODE_BLOCK_COMMENT,
                depth_or_count: 1,
                delim: b'-',
                flags: FLAG_HS_COMMENT,
            };
            let start = i;
            i = scan_hs_block_comment(bytes, i + 2, &mut state);
            emit(out, start, i, SyntaxToken::Comment);
            continue;
        }

        if spec.dash_comments && b == b'-' && i + 1 < len && bytes[i + 1] == b'-' {
            if spec.lua_long_brackets {
                if let Some((eq_count, body_start)) = match_lua_long_open(bytes, i + 2) {
                    state = LineHighlightState {
                        mode: MODE_BLOCK_COMMENT,
                        depth_or_count: eq_count,
                        delim: b']',
                        flags: FLAG_LUA_COMMENT,
                    };
                    let start = i;
                    i = scan_lua_long_close(bytes, body_start, &mut state);
                    emit(out, start, i, SyntaxToken::Comment);
                    continue;
                }
            }
            emit(out, i, len, SyntaxToken::Comment);
            return state;
        }

        if spec.hash_comments && b == b'#' {
            emit(out, i, len, SyntaxToken::Comment);
            return state;
        }

        if spec.semi_comments && b == b';' {
            emit(out, i, len, SyntaxToken::Comment);
            return state;
        }

        if spec.rust_raw_strings && (b == b'r' || b == b'b') {
            if let Some((hashes, body_start)) = match_rust_raw_open(bytes, i) {
                state = LineHighlightState {
                    mode: MODE_RAW_STRING,
                    depth_or_count: hashes,
                    delim: b'"',
                    flags: 0,
                };
                let start = i;
                i = scan_rust_raw_close(bytes, body_start, &mut state);
                emit(out, start, i, SyntaxToken::String);
                continue;
            }
        }

        if spec.lua_long_brackets && b == b'[' {
            if let Some((eq_count, body_start)) = match_lua_long_open(bytes, i) {
                state = LineHighlightState {
                    mode: MODE_RAW_STRING,
                    depth_or_count: eq_count,
                    delim: b']',
                    flags: FLAG_LUA_COMMENT,
                };
                let start = i;
                i = scan_lua_long_close(bytes, body_start, &mut state);
                emit(out, start, i, SyntaxToken::String);
                continue;
            }
        }

        if spec.triple_quotes
            && (b == b'"' || b == b'\'')
            && i + 2 < len
            && bytes[i + 1] == b
            && bytes[i + 2] == b
        {
            state = LineHighlightState {
                mode: MODE_MULTILINE_STRING,
                depth_or_count: 0,
                delim: b,
                flags: FLAG_TRIPLE_QUOTE | FLAG_ESCAPE_AWARE,
            };
            let start = i;
            i = scan_triple_quote_close(bytes, i + 3, &mut state);
            emit(out, start, i, SyntaxToken::String);
            continue;
        }

        if spec.backtick_strings && b == b'`' {
            let escape_aware = lang != SyntaxLanguage::Go;
            state = LineHighlightState {
                mode: MODE_MULTILINE_STRING,
                depth_or_count: 0,
                delim: b'`',
                flags: if escape_aware { FLAG_ESCAPE_AWARE } else { 0 },
            };
            let start = i;
            i = scan_delim_string_multiline(bytes, i + 1, &mut state);
            emit(out, start, i, SyntaxToken::String);
            continue;
        }

        if b == b'"' {
            let start = i;
            i = scan_single_line_string(bytes, i + 1, b'"', true);
            emit(out, start, i, SyntaxToken::String);
            continue;
        }

        if b == b'\'' {
            if lang == SyntaxLanguage::Rust {
                if let Some(end) = match_rust_char_literal(bytes, i) {
                    emit(out, i, end, SyntaxToken::String);
                    i = end;
                    continue;
                }
                if i + 1 < len && is_ident_start(bytes[i + 1]) {
                    let start = i;
                    i += 2;
                    while i < len && is_ident_continue(bytes[i]) {
                        i += 1;
                    }
                    emit(out, start, i, SyntaxToken::Attribute);
                    continue;
                }
                emit(out, i, i + 1, SyntaxToken::Punctuation);
                i += 1;
                continue;
            }
            let start = i;
            i = scan_single_line_string(bytes, i + 1, b'\'', true);
            emit(out, start, i, SyntaxToken::String);
            continue;
        }

        if spec.at_attributes && b == b'@' && i + 1 < len && is_ident_start(bytes[i + 1]) {
            let start = i;
            i += 2;
            while i < len && (is_ident_continue(bytes[i]) || bytes[i] == b'.') {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Attribute);
            continue;
        }

        if spec.dollar_vars && b == b'$' && i + 1 < len {
            let start = i;
            if bytes[i + 1] == b'{' || bytes[i + 1] == b'(' {
                let close = if bytes[i + 1] == b'{' { b'}' } else { b')' };
                i += 2;
                while i < len && bytes[i] != close {
                    i = next_utf8_index(bytes, i);
                }
                if i < len {
                    i += 1;
                }
                emit(out, start, i, SyntaxToken::Attribute);
                continue;
            }
            if is_ident_start(bytes[i + 1]) || bytes[i + 1].is_ascii_digit() {
                i += 2;
                while i < len && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                emit(out, start, i, SyntaxToken::Attribute);
                continue;
            }
        }

        if spec.spirv_ssa && b == b'%' && i + 1 < len && is_ident_continue(bytes[i + 1]) {
            let start = i;
            i += 2;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Attribute);
            continue;
        }

        if b.is_ascii_digit() {
            let start = i;
            i = scan_number(bytes, i);
            emit(out, start, i, SyntaxToken::Number);
            continue;
        }

        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let word = line.get(start..i).unwrap_or("");
            let token = classify_identifier(lang, spec, bytes, i, word);
            if token == SyntaxToken::Macro && i < len && bytes[i] == b'!' {
                i += 1;
            }
            emit(out, start, i, token);
            continue;
        }

        if matches!(
            b,
            b'(' | b')' | b'{' | b'}' | b'[' | b']' | b';' | b',' | b'.' | b':'
        ) {
            emit(out, i, i + 1, SyntaxToken::Punctuation);
            i += 1;
            continue;
        }

        if b.is_ascii_punctuation() {
            let start = i;
            i += 1;
            while i < len
                && bytes[i].is_ascii_punctuation()
                && !matches!(
                    bytes[i],
                    b'(' | b')'
                        | b'{'
                        | b'}'
                        | b'['
                        | b']'
                        | b';'
                        | b','
                        | b'.'
                        | b'"'
                        | b'\''
                        | b'`'
                        | b'/'
                        | b'#'
                        | b'@'
                        | b'$'
                )
            {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Operator);
            continue;
        }

        let start = i;
        i = next_utf8_index(bytes, i);
        emit(out, start, i, SyntaxToken::Plain);
    }

    state
}

fn resume_code_state(
    spec: &LanguageSpec,
    bytes: &[u8],
    start: usize,
    state: &mut LineHighlightState,
    out: &mut Option<&mut Vec<SyntaxSpan>>,
) -> usize {
    match state.mode {
        MODE_BLOCK_COMMENT => {
            let end = if (state.flags & FLAG_PS_COMMENT) != 0 {
                scan_ps_block_comment(bytes, start, state)
            } else if (state.flags & FLAG_HS_COMMENT) != 0 {
                scan_hs_block_comment(bytes, start, state)
            } else if (state.flags & FLAG_LUA_COMMENT) != 0 {
                scan_lua_long_close(bytes, start, state)
            } else {
                scan_slash_block_comment(spec.nested_block_comments, bytes, start, state)
            };
            emit(out, start, end, SyntaxToken::Comment);
            end
        }
        MODE_MULTILINE_STRING => {
            let end = if (state.flags & FLAG_TRIPLE_QUOTE) != 0 {
                scan_triple_quote_close(bytes, start, state)
            } else {
                scan_delim_string_multiline(bytes, start, state)
            };
            emit(out, start, end, SyntaxToken::String);
            end
        }
        MODE_RAW_STRING => {
            let end = if (state.flags & FLAG_LUA_COMMENT) != 0 {
                scan_lua_long_close(bytes, start, state)
            } else {
                scan_rust_raw_close(bytes, start, state)
            };
            emit(out, start, end, SyntaxToken::String);
            end
        }
        _ => start,
    }
}

fn classify_identifier(
    lang: SyntaxLanguage,
    spec: &LanguageSpec,
    bytes: &[u8],
    after: usize,
    word: &str,
) -> SyntaxToken {
    if table_contains(spec.control_flow, word, spec.case_insensitive) {
        return SyntaxToken::ControlFlow;
    }
    if table_contains(spec.keywords, word, spec.case_insensitive) {
        return SyntaxToken::Keyword;
    }
    if table_contains(spec.types, word, spec.case_insensitive) {
        return SyntaxToken::Type;
    }
    if table_contains(spec.constants, word, spec.case_insensitive) {
        return SyntaxToken::Constant;
    }

    if lang == SyntaxLanguage::Rust && after < bytes.len() && bytes[after] == b'!' {
        return SyntaxToken::Macro;
    }

    if matches!(lang, SyntaxLanguage::Yaml | SyntaxLanguage::Toml) {
        let mut k = after;
        while k < bytes.len() && bytes[k] == b' ' {
            k += 1;
        }
        if k < bytes.len()
            && ((lang == SyntaxLanguage::Yaml && bytes[k] == b':')
                || (lang == SyntaxLanguage::Toml && bytes[k] == b'='))
        {
            return SyntaxToken::Attribute;
        }
    }

    let mut k = after;
    while k < bytes.len() && bytes[k] == b' ' {
        k += 1;
    }
    if k < bytes.len() && bytes[k] == b'(' {
        return SyntaxToken::Function;
    }

    if word.len() >= 2 {
        let wb = word.as_bytes();
        if wb[0].is_ascii_uppercase() && wb[1..].iter().any(u8::is_ascii_lowercase) {
            return SyntaxToken::Type;
        }
        if wb
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
            && wb.iter().any(u8::is_ascii_uppercase)
        {
            return SyntaxToken::Constant;
        }
    }

    SyntaxToken::Plain
}

fn scan_slash_block_comment(
    nested: bool,
    bytes: &[u8],
    mut i: usize,
    state: &mut LineHighlightState,
) -> usize {
    let len = bytes.len();
    while i < len {
        if nested && bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            state.depth_or_count = state.depth_or_count.saturating_add(1);
            i += 2;
            continue;
        }
        if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            if nested && state.depth_or_count > 1 {
                state.depth_or_count -= 1;
                continue;
            }
            *state = LineHighlightState::default();
            return i;
        }
        i += 1;
    }
    len
}

fn scan_ps_block_comment(bytes: &[u8], mut i: usize, state: &mut LineHighlightState) -> usize {
    let len = bytes.len();
    while i < len {
        if bytes[i] == b'#' && i + 1 < len && bytes[i + 1] == b'>' {
            *state = LineHighlightState::default();
            return i + 2;
        }
        i += 1;
    }
    len
}

fn scan_hs_block_comment(bytes: &[u8], mut i: usize, state: &mut LineHighlightState) -> usize {
    let len = bytes.len();
    while i < len {
        if bytes[i] == b'{' && i + 1 < len && bytes[i + 1] == b'-' {
            state.depth_or_count = state.depth_or_count.saturating_add(1);
            i += 2;
            continue;
        }
        if bytes[i] == b'-' && i + 1 < len && bytes[i + 1] == b'}' {
            i += 2;
            if state.depth_or_count > 1 {
                state.depth_or_count -= 1;
                continue;
            }
            *state = LineHighlightState::default();
            return i;
        }
        i += 1;
    }
    len
}

fn match_lua_long_open(bytes: &[u8], start: usize) -> Option<(u8, usize)> {
    if start >= bytes.len() || bytes[start] != b'[' {
        return None;
    }
    let mut i = start + 1;
    let mut eq = 0u8;
    while i < bytes.len() && bytes[i] == b'=' && eq < 255 {
        eq += 1;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'[' {
        Some((eq, i + 1))
    } else {
        None
    }
}

fn scan_lua_long_close(bytes: &[u8], mut i: usize, state: &mut LineHighlightState) -> usize {
    let target_eq = usize::from(state.depth_or_count);
    let len = bytes.len();
    while i < len {
        if bytes[i] == b']' {
            let mut j = i + 1;
            let mut eq = 0usize;
            while j < len && bytes[j] == b'=' && eq < target_eq {
                eq += 1;
                j += 1;
            }
            if eq == target_eq && j < len && bytes[j] == b']' {
                *state = LineHighlightState::default();
                return j + 1;
            }
        }
        i += 1;
    }
    len
}

fn match_rust_raw_open(bytes: &[u8], start: usize) -> Option<(u8, usize)> {
    let mut i = start;
    if bytes[i] == b'b' {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b'r' {
        return None;
    }
    i += 1;
    let mut hashes = 0u8;
    while i < bytes.len() && bytes[i] == b'#' && hashes < 255 {
        hashes += 1;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'"' {
        Some((hashes, i + 1))
    } else {
        None
    }
}

fn scan_rust_raw_close(bytes: &[u8], mut i: usize, state: &mut LineHighlightState) -> usize {
    let target_hashes = usize::from(state.depth_or_count);
    let len = bytes.len();
    while i < len {
        if bytes[i] == b'"' {
            let mut j = i + 1;
            let mut hashes = 0usize;
            while j < len && bytes[j] == b'#' && hashes < target_hashes {
                hashes += 1;
                j += 1;
            }
            if hashes == target_hashes {
                *state = LineHighlightState::default();
                return j;
            }
        }
        i += 1;
    }
    len
}

fn scan_triple_quote_close(bytes: &[u8], mut i: usize, state: &mut LineHighlightState) -> usize {
    let q = state.delim;
    let escape_aware = (state.flags & FLAG_ESCAPE_AWARE) != 0;
    let len = bytes.len();
    while i < len {
        if escape_aware && bytes[i] == b'\\' {
            i = (i + 2).min(len);
            continue;
        }
        if bytes[i] == q && i + 2 < len && bytes[i + 1] == q && bytes[i + 2] == q {
            *state = LineHighlightState::default();
            return i + 3;
        }
        i += 1;
    }
    len
}

fn scan_delim_string_multiline(
    bytes: &[u8],
    mut i: usize,
    state: &mut LineHighlightState,
) -> usize {
    let q = state.delim;
    let escape_aware = (state.flags & FLAG_ESCAPE_AWARE) != 0;
    let len = bytes.len();
    while i < len {
        if escape_aware && bytes[i] == b'\\' {
            i = (i + 2).min(len);
            continue;
        }
        if bytes[i] == q {
            *state = LineHighlightState::default();
            return i + 1;
        }
        i += 1;
    }
    len
}

fn scan_single_line_string(bytes: &[u8], mut i: usize, quote: u8, escape_aware: bool) -> usize {
    let len = bytes.len();
    while i < len {
        if escape_aware && bytes[i] == b'\\' {
            i = (i + 2).min(len);
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    len
}

fn match_rust_char_literal(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    let i = start + 1;
    if i >= len {
        return None;
    }
    if bytes[i] == b'\\' {
        let mut j = i + 2;
        while j < len && j < start + 14 {
            if bytes[j] == b'\'' {
                return Some(j + 1);
            }
            j += 1;
        }
        return None;
    }
    let next = next_utf8_index(bytes, i);
    if next < len && bytes[next] == b'\'' {
        Some(next + 1)
    } else {
        None
    }
}

fn scan_number(bytes: &[u8], start: usize) -> usize {
    let len = bytes.len();
    let mut i = start;
    if bytes[i] == b'0' && i + 1 < len {
        match bytes[i + 1] {
            b'x' | b'X' => {
                i += 2;
                while i < len && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                    i += 1;
                }
                while i < len && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                return i;
            }
            b'b' | b'B' | b'o' | b'O' => {
                i += 2;
                while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                    i += 1;
                }
                while i < len && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                return i;
            }
            _ => {}
        }
    }
    while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
        i += 1;
    }
    if i + 1 < len && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
        i += 1;
        while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
            i += 1;
        }
    }
    if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < len && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        if j < len && bytes[j].is_ascii_digit() {
            i = j + 1;
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                i += 1;
            }
        }
    }
    while i < len && is_ident_continue(bytes[i]) {
        i += 1;
    }
    i
}

fn lex_markup_line(
    line: &str,
    mut state: LineHighlightState,
    out: &mut Option<&mut Vec<SyntaxSpan>>,
) -> LineHighlightState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        if state.mode == MODE_MARKUP_COMMENT {
            let start = i;
            while i < len {
                if i + 2 < len && bytes[i] == b'-' && bytes[i + 1] == b'-' && bytes[i + 2] == b'>' {
                    i += 3;
                    state = LineHighlightState::default();
                    break;
                }
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Comment);
            continue;
        }

        if state.mode == MODE_MARKUP_TAG {
            let b = bytes[i];
            if b == b'>' {
                emit(out, i, i + 1, SyntaxToken::Punctuation);
                i += 1;
                state = LineHighlightState::default();
                continue;
            }
            if b == b'"' || b == b'\'' {
                let start = i;
                i = scan_single_line_string(bytes, i + 1, b, false);
                emit(out, start, i, SyntaxToken::String);
                continue;
            }
            if b == b'=' || b == b'/' {
                emit(out, i, i + 1, SyntaxToken::Operator);
                i += 1;
                continue;
            }
            if is_ident_start(b) {
                let start = i;
                i += 1;
                while i < len
                    && (is_ident_continue(bytes[i]) || bytes[i] == b'-' || bytes[i] == b':')
                {
                    i += 1;
                }
                emit(out, start, i, SyntaxToken::Attribute);
                continue;
            }
            let start = i;
            i = next_utf8_index(bytes, i);
            emit(out, start, i, SyntaxToken::Plain);
            continue;
        }

        if bytes[i] == b'<' {
            if i + 3 < len && &bytes[i..i + 4] == b"<!--" {
                state = LineHighlightState {
                    mode: MODE_MARKUP_COMMENT,
                    ..LineHighlightState::default()
                };
                emit(out, i, i + 4, SyntaxToken::Comment);
                i += 4;
                continue;
            }
            let start = i;
            i += 1;
            if i < len && (bytes[i] == b'/' || bytes[i] == b'!' || bytes[i] == b'?') {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Punctuation);
            let name_start = i;
            while i < len && (is_ident_continue(bytes[i]) || bytes[i] == b'-' || bytes[i] == b':') {
                i += 1;
            }
            if i > name_start {
                emit(out, name_start, i, SyntaxToken::Keyword);
            }
            state = LineHighlightState {
                mode: MODE_MARKUP_TAG,
                ..LineHighlightState::default()
            };
            continue;
        }

        let start = i;
        while i < len && bytes[i] != b'<' {
            i = next_utf8_index(bytes, i);
        }
        emit(out, start, i, SyntaxToken::Plain);
    }

    state
}

fn lex_css_line(
    line: &str,
    mut state: LineHighlightState,
    out: &mut Option<&mut Vec<SyntaxSpan>>,
) -> LineHighlightState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    if state.mode == MODE_BLOCK_COMMENT {
        let end = scan_slash_block_comment(false, bytes, 0, &mut state);
        emit(out, 0, end, SyntaxToken::Comment);
        i = end;
    }

    while i < len {
        let b = bytes[i];
        if b == b'/' && i + 1 < len {
            if bytes[i + 1] == b'*' {
                state = LineHighlightState {
                    mode: MODE_BLOCK_COMMENT,
                    depth_or_count: 1,
                    delim: b'*',
                    flags: 0,
                };
                let start = i;
                i = scan_slash_block_comment(false, bytes, i + 2, &mut state);
                emit(out, start, i, SyntaxToken::Comment);
                continue;
            }
            if bytes[i + 1] == b'/' {
                emit(out, i, len, SyntaxToken::Comment);
                return state;
            }
        }
        if b == b'"' || b == b'\'' {
            let start = i;
            i = scan_single_line_string(bytes, i + 1, b, true);
            emit(out, start, i, SyntaxToken::String);
            continue;
        }
        if b == b'@' && i + 1 < len && is_ident_start(bytes[i + 1]) {
            let start = i;
            i += 2;
            while i < len && (is_ident_continue(bytes[i]) || bytes[i] == b'-') {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Keyword);
            continue;
        }
        if b == b'#' && i + 1 < len && bytes[i + 1].is_ascii_hexdigit() {
            let start = i;
            i += 1;
            while i < len && bytes[i].is_ascii_hexdigit() {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Constant);
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            i = scan_number(bytes, i);
            if i < len && bytes[i] == b'%' {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Number);
            continue;
        }
        if is_ident_start(b)
            || (b == b'-' && i + 1 < len && (is_ident_start(bytes[i + 1]) || bytes[i + 1] == b'-'))
        {
            let start = i;
            i += 1;
            while i < len && (is_ident_continue(bytes[i]) || bytes[i] == b'-') {
                i += 1;
            }
            let mut k = i;
            while k < len && bytes[k] == b' ' {
                k += 1;
            }
            let tok = if k < len && bytes[k] == b':' {
                SyntaxToken::Attribute
            } else if k < len && bytes[k] == b'(' {
                SyntaxToken::Function
            } else {
                SyntaxToken::Plain
            };
            emit(out, start, i, tok);
            continue;
        }
        let start = i;
        i = next_utf8_index(bytes, i);
        let tok = if matches!(b, b'{' | b'}' | b':' | b';' | b',' | b'(' | b')') {
            SyntaxToken::Punctuation
        } else {
            SyntaxToken::Plain
        };
        emit(out, start, i, tok);
    }

    state
}

fn lex_latex_line(line: &str, out: &mut Option<&mut Vec<SyntaxSpan>>) -> LineHighlightState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'%' {
            emit(out, i, len, SyntaxToken::Comment);
            return LineHighlightState::default();
        }
        if b == b'\\' {
            let start = i;
            i += 1;
            if i < len && bytes[i].is_ascii_alphabetic() {
                while i < len && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
            } else if i < len {
                i = next_utf8_index(bytes, i);
            }
            emit(out, start, i, SyntaxToken::Keyword);
            continue;
        }
        if b == b'$' {
            let start = i;
            i += 1;
            while i < len && bytes[i] != b'$' {
                i = next_utf8_index(bytes, i);
            }
            if i < len {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::String);
            continue;
        }
        if matches!(b, b'{' | b'}' | b'[' | b']') {
            emit(out, i, i + 1, SyntaxToken::Punctuation);
            i += 1;
            continue;
        }
        let start = i;
        i = next_utf8_index(bytes, i);
        emit(out, start, i, SyntaxToken::Plain);
    }
    LineHighlightState::default()
}

fn lex_markdown_line(
    line: &str,
    mut state: LineHighlightState,
    out: &mut Option<&mut Vec<SyntaxSpan>>,
) -> LineHighlightState {
    let trimmed = line.trim_start();
    if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
        let fence_char = trimmed.as_bytes()[0];
        if state.mode == MODE_FENCE_BODY && state.delim == fence_char {
            state = LineHighlightState::default();
        } else if state.mode == MODE_NORMAL {
            state = LineHighlightState {
                mode: MODE_FENCE_BODY,
                depth_or_count: 3,
                delim: fence_char,
                flags: 0,
            };
        }
        emit(out, 0, line.len(), SyntaxToken::Attribute);
        return state;
    }

    if state.mode == MODE_FENCE_BODY {
        emit(out, 0, line.len(), SyntaxToken::String);
        return state;
    }

    if trimmed.starts_with('#') {
        emit(out, 0, line.len(), SyntaxToken::Keyword);
        return state;
    }
    if trimmed.starts_with('>') {
        emit(out, 0, line.len(), SyntaxToken::Comment);
        return state;
    }

    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        if bytes[i] == b'`' {
            let start = i;
            i += 1;
            while i < len && bytes[i] != b'`' {
                i = next_utf8_index(bytes, i);
            }
            if i < len {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::String);
            continue;
        }
        let start = i;
        i = next_utf8_index(bytes, i);
        emit(out, start, i, SyntaxToken::Plain);
    }
    state
}

fn lex_json_line(
    line: &str,
    mut state: LineHighlightState,
    out: &mut Option<&mut Vec<SyntaxSpan>>,
) -> LineHighlightState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    if state.mode == MODE_BLOCK_COMMENT {
        let end = scan_slash_block_comment(false, bytes, 0, &mut state);
        emit(out, 0, end, SyntaxToken::Comment);
        i = end;
    }

    while i < len {
        let b = bytes[i];
        if b == b'/' && i + 1 < len {
            if bytes[i + 1] == b'/' {
                emit(out, i, len, SyntaxToken::Comment);
                return state;
            }
            if bytes[i + 1] == b'*' {
                state = LineHighlightState {
                    mode: MODE_BLOCK_COMMENT,
                    depth_or_count: 1,
                    delim: b'*',
                    flags: 0,
                };
                let start = i;
                i = scan_slash_block_comment(false, bytes, i + 2, &mut state);
                emit(out, start, i, SyntaxToken::Comment);
                continue;
            }
        }
        if b == b'"' {
            let start = i;
            i = scan_single_line_string(bytes, i + 1, b'"', true);
            let mut k = i;
            while k < len && (bytes[k] == b' ' || bytes[k] == b'\t') {
                k += 1;
            }
            let tok = if k < len && bytes[k] == b':' {
                SyntaxToken::Attribute
            } else {
                SyntaxToken::String
            };
            emit(out, start, i, tok);
            continue;
        }
        if b.is_ascii_digit() || (b == b'-' && i + 1 < len && bytes[i + 1].is_ascii_digit()) {
            let start = i;
            if b == b'-' {
                i += 1;
            }
            i = scan_number(bytes, i);
            emit(out, start, i, SyntaxToken::Number);
            continue;
        }
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let word = line.get(start..i).unwrap_or("");
            let tok = if matches!(word, "true" | "false" | "null") {
                SyntaxToken::Constant
            } else {
                SyntaxToken::Plain
            };
            emit(out, start, i, tok);
            continue;
        }
        if matches!(b, b'{' | b'}' | b'[' | b']' | b':' | b',') {
            emit(out, i, i + 1, SyntaxToken::Punctuation);
            i += 1;
            continue;
        }
        let start = i;
        i = next_utf8_index(bytes, i);
        emit(out, start, i, SyntaxToken::Plain);
    }
    state
}

fn lex_ini_line(line: &str, out: &mut Option<&mut Vec<SyntaxSpan>>) -> LineHighlightState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut ws = 0usize;
    while ws < len && (bytes[ws] == b' ' || bytes[ws] == b'\t') {
        ws += 1;
    }
    if ws > 0 {
        emit(out, 0, ws, SyntaxToken::Plain);
    }
    if ws >= len {
        return LineHighlightState::default();
    }
    if bytes[ws] == b';' || bytes[ws] == b'#' {
        emit(out, ws, len, SyntaxToken::Comment);
        return LineHighlightState::default();
    }
    if bytes[ws] == b'[' {
        emit(out, ws, len, SyntaxToken::Keyword);
        return LineHighlightState::default();
    }
    if let Some(eq) = bytes[ws..].iter().position(|&c| c == b'=') {
        let eq_idx = ws + eq;
        emit(out, ws, eq_idx, SyntaxToken::Attribute);
        emit(out, eq_idx, eq_idx + 1, SyntaxToken::Operator);
        emit(out, eq_idx + 1, len, SyntaxToken::String);
    } else {
        emit(out, ws, len, SyntaxToken::Plain);
    }
    LineHighlightState::default()
}

fn lex_diff_line(line: &str, out: &mut Option<&mut Vec<SyntaxSpan>>) -> LineHighlightState {
    let tok = if line.starts_with("@@")
        || line.starts_with("diff ")
        || line.starts_with("index ")
        || line.starts_with("--- ")
        || line.starts_with("+++ ")
    {
        SyntaxToken::DiffHunk
    } else if line.starts_with('+') {
        SyntaxToken::DiffAdd
    } else if line.starts_with('-') {
        SyntaxToken::DiffDel
    } else {
        SyntaxToken::Plain
    };
    emit(out, 0, line.len(), tok);
    LineHighlightState::default()
}

fn lex_log_line(line: &str, out: &mut Option<&mut Vec<SyntaxSpan>>) -> LineHighlightState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let word = line.get(start..i).unwrap_or("");
            let tok = if word.eq_ignore_ascii_case("error")
                || word.eq_ignore_ascii_case("fatal")
                || word.eq_ignore_ascii_case("panic")
            {
                SyntaxToken::DiffDel
            } else if word.eq_ignore_ascii_case("warn") || word.eq_ignore_ascii_case("warning") {
                SyntaxToken::Attribute
            } else if word.eq_ignore_ascii_case("info") {
                SyntaxToken::DiffHunk
            } else if word.eq_ignore_ascii_case("debug") || word.eq_ignore_ascii_case("trace") {
                SyntaxToken::Comment
            } else {
                SyntaxToken::Plain
            };
            emit(out, start, i, tok);
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < len
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'-' | b':' | b'.' | b'T' | b'Z'))
            {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Number);
            continue;
        }
        let start = i;
        i = next_utf8_index(bytes, i);
        emit(out, start, i, SyntaxToken::Plain);
    }
    LineHighlightState::default()
}

fn lex_csv_line(line: &str, out: &mut Option<&mut Vec<SyntaxSpan>>) -> LineHighlightState {
    const COL_TOKENS: [SyntaxToken; 4] = [
        SyntaxToken::Plain,
        SyntaxToken::Type,
        SyntaxToken::String,
        SyntaxToken::Number,
    ];
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut col = 0usize;
    let mut in_quotes = false;
    let mut field_start = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'"' {
            in_quotes = !in_quotes;
            i += 1;
            continue;
        }
        if !in_quotes && (b == b',' || b == b'\t') {
            emit(out, field_start, i, COL_TOKENS[col % COL_TOKENS.len()]);
            emit(out, i, i + 1, SyntaxToken::Punctuation);
            col += 1;
            i += 1;
            field_start = i;
            continue;
        }
        i = next_utf8_index(bytes, i);
    }
    emit(out, field_start, len, COL_TOKENS[col % COL_TOKENS.len()]);
    LineHighlightState::default()
}

fn lex_hex_line(line: &str, out: &mut Option<&mut Vec<SyntaxSpan>>) -> LineHighlightState {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    if let Some(colon) = bytes.iter().position(|&b| b == b':') {
        if colon > 0 && bytes[..colon].iter().all(u8::is_ascii_hexdigit) {
            emit(out, 0, colon, SyntaxToken::Attribute);
            emit(out, colon, colon + 1, SyntaxToken::Punctuation);
            i = colon + 1;
        }
    }
    while i < len {
        if bytes[i] == b'|' {
            emit(out, i, len, SyntaxToken::String);
            return LineHighlightState::default();
        }
        if bytes[i].is_ascii_hexdigit() {
            let start = i;
            i += 1;
            while i < len && bytes[i].is_ascii_hexdigit() {
                i += 1;
            }
            emit(out, start, i, SyntaxToken::Number);
            continue;
        }
        let start = i;
        i = next_utf8_index(bytes, i);
        emit(out, start, i, SyntaxToken::Plain);
    }
    LineHighlightState::default()
}
