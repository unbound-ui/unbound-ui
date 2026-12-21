//! 语法高亮代码块（CodeBlock）。
//!
//! 该组件是只读查看器而非编辑器：持有几何布局、统一多语言增量词法高亮缓存
//! （复用 [`unbound_text::syntax`] 引擎）、高亮行背景条、可选语言徽章、
//! 虚拟化可见行窗口（[`FixedVirtualList`]）与复制控件。
//!
//! 复制操作是一个*请求*：[`CodeBlockState::mark_copied`] 记录上次确认复制的时间，
//! 实际写入剪贴板由应用程序执行。

use std::ops::Range;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::syntax::{
    LineHighlightState, SyntaxHighlightCache, SyntaxLanguage, SyntaxSpan,
    SyntaxToken as EngineSyntaxToken, highlight_line_stateful, spans_to_text_spans,
};
use unbound_text::{GlyphQuad, SpanColor, TextSpan, TextStyle};
use unbound_theme::Token;

use crate::primitive::{glyphs, glyphs_colored, instance, outlined, surface, surface_colored};
use crate::rich_text_line::{ColoredGlyphQuad, SpanDecoration};
use crate::scroll::{ScrollPersistence, ScrollableArea};
use crate::switch::CONTROL_LAYER;
use crate::virtual_views::FixedVirtualList;
use crate::{ControlState, WidgetOutput, sanitize_widget_zoom};
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget};

/// 代码块默认等宽字号（逻辑像素）。
pub const CODE_DEFAULT_FONT_SIZE: f32 = 12.0;
/// 代码块的行高节奏。
pub const CODE_LINE_HEIGHT: f32 = 20.0;
/// 行号槽宽度。
pub const CODE_GUTTER: f32 = 44.0;
/// 复制确认提示的持续时长。
pub const COPY_CONFIRM_SECONDS: f32 = 1.4;

/// 代码容器圆角，对齐 WinUI `ControlCornerRadius`（4）。
const CODE_RADIUS: f32 = 4.0;
/// 代码容器描边宽度，对齐 WinUI `TextControlBorderThemeThickness`（1）。
const CODE_BORDER: f32 = 1.0;
/// 虚拟化可见行窗口的上下过扫描行数。
const CODE_OVERSCAN: usize = 2;
/// 滚动区域键混洗常量（`CBSC`）。
const CODE_BLOCK_SCROLL_SALT: u64 = 0x4342_5343;

/// 粗粒度语法分类（向后兼容旧版 [`CodeSpan`] 视图）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SyntaxToken {
    /// 标识符、标点符号与空白字符。
    #[default]
    Plain,
    /// 语言关键字。
    Keyword,
    /// 类型名称（首字母大写的标识符或内置类型）。
    Type,
    /// 引号包裹的字符串。
    String,
    /// 单行或块注释。
    Comment,
    /// 数字字面量。
    Number,
    /// 后跟 `(` 的标识符（调用点）。
    Function,
}

impl SyntaxToken {
    /// 该语法类别绘制使用的颜色令牌。
    #[must_use]
    pub fn token(self) -> Token {
        match self {
            Self::Plain => Token::CODE_TEXT,
            Self::Keyword => Token::PRIMARY,
            Self::Type => Token::WARNING,
            Self::String => Token::SUCCESS,
            Self::Comment => Token::TEXT_SECONDARY,
            Self::Number => Token::ACCENT,
            Self::Function => Token::ERROR,
        }
    }
}

/// 将统一多语言语法引擎的 16 槽位令牌映射到向后兼容的 7 槽位 [`SyntaxToken`]。
#[inline]
const fn map_engine_token(token: EngineSyntaxToken) -> SyntaxToken {
    match token {
        EngineSyntaxToken::Plain
        | EngineSyntaxToken::Operator
        | EngineSyntaxToken::Punctuation => SyntaxToken::Plain,
        EngineSyntaxToken::Keyword
        | EngineSyntaxToken::ControlFlow
        | EngineSyntaxToken::Macro => SyntaxToken::Keyword,
        EngineSyntaxToken::Type | EngineSyntaxToken::Attribute => SyntaxToken::Type,
        EngineSyntaxToken::String | EngineSyntaxToken::DiffAdd => SyntaxToken::String,
        EngineSyntaxToken::Comment => SyntaxToken::Comment,
        EngineSyntaxToken::Number | EngineSyntaxToken::Constant => SyntaxToken::Number,
        EngineSyntaxToken::Function
        | EngineSyntaxToken::DiffDel
        | EngineSyntaxToken::DiffHunk => SyntaxToken::Function,
    }
}

/// 单行内的字节范围及其语法类别。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeSpan {
    /// 行内字节范围。
    pub range: Range<usize>,
    /// 语法类别。
    pub token: SyntaxToken,
}

/// 着色器与调试器代码高亮语言枚举（服务于下游渲染工具的 Shader 检视器与报文面板）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CodeLanguage {
    #[default]
    Rust,
    Hlsl,
    Glsl,
    Msl,
    SpirvAsm,
    Json,
    Hex,
}

impl From<CodeLanguage> for SyntaxLanguage {
    fn from(language: CodeLanguage) -> Self {
        language.to_syntax_language()
    }
}

impl CodeLanguage {
    /// 转换为统一语法引擎 [`SyntaxLanguage`]。
    #[must_use]
    pub const fn to_syntax_language(self) -> SyntaxLanguage {
        match self {
            Self::Rust => SyntaxLanguage::Rust,
            Self::Hlsl => SyntaxLanguage::Hlsl,
            Self::Glsl => SyntaxLanguage::Glsl,
            Self::Msl => SyntaxLanguage::Msl,
            Self::SpirvAsm => SyntaxLanguage::SpirvAsm,
            Self::Json => SyntaxLanguage::Json,
            Self::Hex => SyntaxLanguage::Hex,
        }
    }

    /// 该语言的核心关键字表。
    #[must_use]
    pub const fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::Rust => &[
                "fn", "let", "mut", "if", "else", "match", "for", "while", "loop", "return",
                "struct", "enum", "impl", "trait", "pub", "use", "mod", "const", "static", "async",
                "await", "self", "Self", "where",
            ],
            Self::Hlsl => &[
                "cbuffer",
                "StructuredBuffer",
                "RWStructuredBuffer",
                "Texture2D",
                "RWTexture2D",
                "SamplerState",
                "register",
                "packoffset",
                "float4",
                "float3",
                "float2",
                "float4x4",
                "uint",
                "int",
                "half",
                "return",
                "if",
                "else",
                "for",
                "while",
                "numthreads",
            ],
            Self::Glsl => &[
                "layout",
                "uniform",
                "buffer",
                "in",
                "out",
                "inout",
                "flat",
                "vec2",
                "vec3",
                "vec4",
                "mat4",
                "sampler2D",
                "image2D",
                "void",
                "return",
                "if",
                "else",
                "for",
            ],
            Self::Msl => &[
                "kernel",
                "vertex",
                "fragment",
                "device",
                "constant",
                "threadgroup",
                "thread",
                "float2",
                "float3",
                "float4",
                "float4x4",
                "texture2d",
                "sampler",
                "return",
            ],
            Self::SpirvAsm => &[
                "OpCapability",
                "OpExtension",
                "OpMemoryModel",
                "OpEntryPoint",
                "OpExecutionMode",
                "OpDecorate",
                "OpTypeVoid",
                "OpTypeFloat",
                "OpTypeVector",
                "OpTypePointer",
                "OpFunction",
                "OpLabel",
                "OpLoad",
                "OpStore",
                "OpReturn",
                "OpFunctionEnd",
            ],
            Self::Json => &["true", "false", "null"],
            Self::Hex => &[],
        }
    }
}

/// 按指定语言与跨行入口状态对单行源码进行词法分类，返回 [`CodeSpan`] 列表与下一行入口状态。
#[must_use]
pub fn highlight_line_for_language(
    lang: SyntaxLanguage,
    line: &str,
    state: LineHighlightState,
) -> (Vec<CodeSpan>, LineHighlightState) {
    let (spans, next_state) = highlight_line_stateful(lang, line, state);
    let mapped = spans
        .into_iter()
        .map(|span| CodeSpan {
            range: span.range,
            token: map_engine_token(span.token),
        })
        .collect();
    (mapped, next_state)
}

/// 按指定语言与跨行入口状态将单行源码高亮并转换为 [`TextSpan`] 列表与下一行入口状态。
#[must_use]
pub fn highlight_line_to_text_spans(
    lang: SyntaxLanguage,
    line: &str,
    state: LineHighlightState,
    base_style: &TextStyle,
) -> (Vec<TextSpan>, LineHighlightState) {
    let (spans, next_state) = highlight_line_stateful(lang, line, state);
    let text_spans = spans_to_text_spans(&spans, base_style);
    (text_spans, next_state)
}

/// 对单行 Rust 代码进行词法分类（向后兼容薄包装，委托至 [`highlight_line_stateful`]）。
#[must_use]
pub fn highlight_line(line: &str) -> Vec<CodeSpan> {
    highlight_line_for_language(SyntaxLanguage::Rust, line, LineHighlightState::default()).0
}

/// 推进单行的 `/* ... */` 跨行注释状态。
#[must_use]
#[expect(
    clippy::string_slice,
    reason = "scanner advances index strictly by char::len_utf8 or verified ASCII comment delimiters"
)]
pub fn advance_block_comment_state(line: &str, mut in_comment: bool) -> bool {
    let mut index = 0usize;
    let bytes = line.as_bytes();
    while index < bytes.len() {
        let rest = &line[index..];
        if in_comment {
            if rest.starts_with("*/") {
                in_comment = false;
                index += 2;
            } else {
                let ch = rest.chars().next().unwrap_or(' ');
                index += ch.len_utf8();
            }
        } else if rest.starts_with("//") {
            break;
        } else if rest.starts_with("/*") {
            in_comment = true;
            index += 2;
        } else if rest.starts_with('"') {
            index += 1;
            let mut escaped = false;
            while index < bytes.len() {
                let c = line[index..].chars().next().unwrap_or(' ');
                index += c.len_utf8();
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    break;
                }
            }
        } else {
            let ch = rest.chars().next().unwrap_or(' ');
            index += ch.len_utf8();
        }
    }
    in_comment
}

/// 预扫描多行源码，返回每一行进入时是否处于 `/* ... */` 跨行注释状态。
#[must_use]
pub fn prescan_block_comments<S: AsRef<str>>(lines: &[S]) -> Vec<bool> {
    let mut states = Vec::with_capacity(lines.len());
    let mut in_comment = false;
    for line in lines {
        states.push(in_comment);
        in_comment = advance_block_comment_state(line.as_ref(), in_comment);
    }
    states
}

/// 按指定语言对单行代码进行词法分类（假定行首不处于跨行注释中）。
#[must_use]
pub fn highlight_line_with_language(line: &str, language: CodeLanguage) -> Vec<CodeSpan> {
    highlight_line_with_state(line, language, false)
}

/// 按指定语言与行首 `/* ... */` 跨行注释状态对单行代码进行词法分类。
#[must_use]
pub fn highlight_line_with_state(
    line: &str,
    language: CodeLanguage,
    in_block_comment: bool,
) -> Vec<CodeSpan> {
    match language {
        CodeLanguage::Rust => highlight_c_like_line(line, CodeLanguage::Rust, in_block_comment),
        CodeLanguage::Hlsl | CodeLanguage::Glsl | CodeLanguage::Msl => {
            highlight_c_like_line(line, language, in_block_comment)
        }
        CodeLanguage::SpirvAsm => highlight_spirv_asm_line(line),
        CodeLanguage::Json => highlight_json_line(line),
        CodeLanguage::Hex => highlight_hex_line(line),
    }
}

#[expect(
    clippy::string_slice,
    reason = "quote scanner advances idx strictly by char::len_utf8"
)]
fn find_quoted_end(line: &str, start_quote_idx: usize, quote: char) -> usize {
    let mut idx = start_quote_idx + quote.len_utf8();
    let mut escaped = false;
    while idx < line.len() {
        let ch = line[idx..].chars().next().unwrap_or(' ');
        idx += ch.len_utf8();
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == quote {
            return idx;
        }
    }
    line.len()
}

#[expect(
    clippy::string_slice,
    reason = "caller only invokes after verifying two-byte ASCII radix prefix (0x/0b/0o)"
)]
fn scan_number_end(rest: &str) -> usize {
    if rest.starts_with("0x")
        || rest.starts_with("0X")
        || rest.starts_with("0b")
        || rest.starts_with("0B")
        || rest.starts_with("0o")
        || rest.starts_with("0O")
    {
        let mut end = 2usize;
        for ch in rest[2..].chars() {
            if ch.is_ascii_hexdigit() || ch == '_' {
                end += ch.len_utf8();
            } else {
                break;
            }
        }
        return end;
    }
    let mut end = 0usize;
    let mut prev_exp = false;
    for ch in rest.chars() {
        if ch.is_ascii_digit() || ch == '.' || ch == '_' {
            end += ch.len_utf8();
            prev_exp = false;
        } else if ch == 'e' || ch == 'E' {
            end += ch.len_utf8();
            prev_exp = true;
        } else if prev_exp && (ch == '+' || ch == '-') {
            end += ch.len_utf8();
            prev_exp = false;
        } else if matches!(ch, 'f' | 'h' | 'u' | 'i') {
            // 仅消费常见字面量后缀起点，避免吞掉紧邻的标识符。
            end += ch.len_utf8();
            prev_exp = false;
        } else {
            break;
        }
    }
    end
}

fn classify_c_like_word(language: CodeLanguage, word: &str, followed_by_paren: bool) -> SyntaxToken {
    if language.keywords().contains(&word) {
        return SyntaxToken::Keyword;
    }
    match language {
        CodeLanguage::Rust => {
            if matches!(
                word,
                "type" | "crate" | "super" | "in" | "as" | "ref" | "true" | "false" | "unsafe"
                    | "dyn" | "move"
            ) {
                SyntaxToken::Keyword
            } else if matches!(
                word,
                "u8" | "u16"
                    | "u32"
                    | "u64"
                    | "u128"
                    | "usize"
                    | "i8"
                    | "i16"
                    | "i32"
                    | "i64"
                    | "i128"
                    | "isize"
                    | "f32"
                    | "f64"
                    | "bool"
                    | "char"
                    | "str"
            ) || word.chars().next().is_some_and(char::is_uppercase)
            {
                SyntaxToken::Type
            } else if followed_by_paren {
                SyntaxToken::Function
            } else {
                SyntaxToken::Plain
            }
        }
        CodeLanguage::Hlsl => {
            if matches!(
                word,
                "struct"
                    | "tbuffer"
                    | "do"
                    | "switch"
                    | "case"
                    | "default"
                    | "break"
                    | "continue"
                    | "discard"
                    | "const"
                    | "static"
                    | "uniform"
                    | "in"
                    | "out"
                    | "inout"
                    | "groupshared"
                    | "technique"
                    | "pass"
                    | "true"
                    | "false"
            ) {
                SyntaxToken::Keyword
            } else if word.starts_with("SV_")
                || matches!(
                    word,
                    "float"
                        | "float2"
                        | "float3"
                        | "float4"
                        | "float2x2"
                        | "float3x3"
                        | "float3x4"
                        | "float4x4"
                        | "half"
                        | "half2"
                        | "half3"
                        | "half4"
                        | "int"
                        | "int2"
                        | "int3"
                        | "int4"
                        | "uint"
                        | "uint2"
                        | "uint3"
                        | "uint4"
                        | "bool"
                        | "void"
                        | "matrix"
                        | "vector"
                        | "Texture2D"
                        | "Texture3D"
                        | "TextureCube"
                        | "Texture2DArray"
                        | "RWTexture2D"
                        | "RWTexture3D"
                        | "StructuredBuffer"
                        | "RWStructuredBuffer"
                        | "ByteAddressBuffer"
                        | "RWByteAddressBuffer"
                        | "Buffer"
                        | "RWBuffer"
                        | "SamplerState"
                        | "SamplerComparisonState"
                )
                || word.chars().next().is_some_and(char::is_uppercase)
            {
                SyntaxToken::Type
            } else if followed_by_paren {
                SyntaxToken::Function
            } else {
                SyntaxToken::Plain
            }
        }
        CodeLanguage::Glsl => {
            if matches!(
                word,
                "smooth"
                    | "noperspective"
                    | "const"
                    | "struct"
                    | "while"
                    | "do"
                    | "switch"
                    | "case"
                    | "default"
                    | "break"
                    | "continue"
                    | "discard"
                    | "shared"
                    | "coherent"
                    | "volatile"
                    | "restrict"
                    | "readonly"
                    | "writeonly"
                    | "location"
                    | "binding"
                    | "set"
                    | "push_constant"
                    | "std140"
                    | "std430"
                    | "local_size_x"
                    | "local_size_y"
                    | "local_size_z"
                    | "true"
                    | "false"
            ) {
                SyntaxToken::Keyword
            } else if word.starts_with("gl_")
                || word.starts_with("vec")
                || word.starts_with("ivec")
                || word.starts_with("uvec")
                || word.starts_with("bvec")
                || word.starts_with("mat")
                || matches!(
                    word,
                    "void"
                        | "bool"
                        | "int"
                        | "uint"
                        | "float"
                        | "double"
                        | "sampler2D"
                        | "sampler3D"
                        | "samplerCube"
                        | "image2D"
                        | "image3D"
                        | "uimage2D"
                        | "iimage2D"
                )
                || word.chars().next().is_some_and(char::is_uppercase)
            {
                SyntaxToken::Type
            } else if followed_by_paren {
                SyntaxToken::Function
            } else {
                SyntaxToken::Plain
            }
        }
        CodeLanguage::Msl => {
            if matches!(
                word,
                "const"
                    | "struct"
                    | "class"
                    | "namespace"
                    | "using"
                    | "if"
                    | "else"
                    | "for"
                    | "while"
                    | "do"
                    | "switch"
                    | "case"
                    | "default"
                    | "break"
                    | "continue"
                    | "discard_fragment"
                    | "stage_in"
                    | "attribute"
                    | "buffer"
                    | "texture"
                    | "true"
                    | "false"
            ) {
                SyntaxToken::Keyword
            } else if matches!(
                word,
                "void"
                    | "bool"
                    | "int"
                    | "uint"
                    | "short"
                    | "ushort"
                    | "half"
                    | "half2"
                    | "half3"
                    | "half4"
                    | "float"
                    | "float2"
                    | "float3"
                    | "float4"
                    | "float2x2"
                    | "float3x3"
                    | "float4x4"
                    | "int2"
                    | "int3"
                    | "int4"
                    | "uint2"
                    | "uint3"
                    | "uint4"
                    | "texture2d"
                    | "texture3d"
                    | "texturecube"
                    | "depth2d"
                    | "sampler"
            ) || word.chars().next().is_some_and(char::is_uppercase)
            {
                SyntaxToken::Type
            } else if followed_by_paren {
                SyntaxToken::Function
            } else {
                SyntaxToken::Plain
            }
        }
        CodeLanguage::SpirvAsm | CodeLanguage::Json | CodeLanguage::Hex => SyntaxToken::Plain,
    }
}

#[expect(
    clippy::string_slice,
    reason = "C-like highlighter advances index strictly by char::len_utf8 or verified ASCII tokens"
)]
fn highlight_c_like_line(
    line: &str,
    language: CodeLanguage,
    in_block_comment: bool,
) -> Vec<CodeSpan> {
    let mut spans = Vec::new();
    let mut index = 0usize;
    let bytes = line.as_bytes();

    if in_block_comment {
        if let Some(close) = line.find("*/") {
            let end = close + 2;
            spans.push(CodeSpan {
                range: 0..end,
                token: SyntaxToken::Comment,
            });
            index = end;
        } else {
            if !line.is_empty() {
                spans.push(CodeSpan {
                    range: 0..line.len(),
                    token: SyntaxToken::Comment,
                });
            }
            return spans;
        }
    }

    let mut expect_include_path = false;
    while index < bytes.len() {
        let rest = &line[index..];
        if rest.starts_with("//") {
            spans.push(CodeSpan {
                range: index..line.len(),
                token: SyntaxToken::Comment,
            });
            break;
        }
        if let Some(after) = rest.strip_prefix("/*") {
            let end = after
                .find("*/")
                .map_or(line.len(), |close| index + 2 + close + 2);
            spans.push(CodeSpan {
                range: index..end,
                token: SyntaxToken::Comment,
            });
            index = end;
            continue;
        }
        if language != CodeLanguage::Rust && rest.starts_with('#') {
            let directive_end = rest[1..]
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .map_or(line.len(), |close| index + 1 + close);
            let directive = &line[index..directive_end];
            spans.push(CodeSpan {
                range: index..directive_end,
                token: SyntaxToken::Keyword,
            });
            expect_include_path = directive == "#include";
            index = directive_end;
            continue;
        }
        if expect_include_path && rest.starts_with('<') {
            let end = rest[1..]
                .find('>')
                .map_or(line.len(), |close| index + 1 + close + 1);
            spans.push(CodeSpan {
                range: index..end,
                token: SyntaxToken::String,
            });
            expect_include_path = false;
            index = end;
            continue;
        }
        if rest.starts_with('"') {
            let end = find_quoted_end(line, index, '"');
            spans.push(CodeSpan {
                range: index..end,
                token: SyntaxToken::String,
            });
            expect_include_path = false;
            index = end;
            continue;
        }
        if rest.starts_with('\'') && language == CodeLanguage::Rust {
            // 区分字符字面量 `'a'` / `'\n'` 与生命周期 `'a`。
            let mut chars = rest[1..].chars();
            let is_char_lit = match chars.next() {
                Some('\\') => chars.next().is_some() && chars.next() == Some('\''),
                Some(c) if c != '\'' => chars.next() == Some('\''),
                _ => false,
            };
            if is_char_lit {
                let end = find_quoted_end(line, index, '\'');
                spans.push(CodeSpan {
                    range: index..end,
                    token: SyntaxToken::String,
                });
                index = end;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap_or(' ');
        if ch.is_ascii_digit() {
            let end = index + scan_number_end(rest);
            spans.push(CodeSpan {
                range: index..end,
                token: SyntaxToken::Number,
            });
            index = end;
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let end = rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .map_or(line.len(), |close| index + close);
            let word = &line[index..end];
            let after = line[end..].trim_start();
            let followed_by_paren = after.starts_with('(') || (language == CodeLanguage::Rust && after.starts_with('!'));
            let token = classify_c_like_word(language, word, followed_by_paren);
            spans.push(CodeSpan {
                range: index..end,
                token,
            });
            index = end;
            continue;
        }
        spans.push(CodeSpan {
            range: index..index + ch.len_utf8(),
            token: SyntaxToken::Plain,
        });
        index += ch.len_utf8();
    }
    spans
}

fn is_spirv_type_or_storage_word(word: &str) -> bool {
    matches!(
        word,
        "Input"
            | "Output"
            | "Uniform"
            | "UniformConstant"
            | "StorageBuffer"
            | "Function"
            | "Private"
            | "Workgroup"
            | "CrossWorkgroup"
            | "PushConstant"
            | "Image"
            | "SampledImage"
            | "PhysicalStorageBuffer"
            | "Vertex"
            | "TessellationControl"
            | "TessellationEvaluation"
            | "Geometry"
            | "Fragment"
            | "GLCompute"
            | "Kernel"
            | "OriginUpperLeft"
            | "OriginLowerLeft"
            | "Location"
            | "Binding"
            | "DescriptorSet"
            | "BuiltIn"
            | "Position"
            | "FragCoord"
            | "GlobalInvocationId"
            | "LocalInvocationId"
            | "WorkgroupId"
            | "Block"
            | "BufferBlock"
            | "ColMajor"
            | "RowMajor"
            | "MatrixStride"
            | "ArrayStride"
            | "Offset"
            | "Logical"
            | "Simple"
            | "GLSL450"
            | "Shader"
            | "Void"
            | "Bool"
            | "Int"
            | "Float"
            | "Vector"
            | "Matrix"
            | "Array"
            | "RuntimeArray"
            | "Struct"
            | "Pointer"
            | "None"
    )
}

#[expect(
    clippy::string_slice,
    reason = "SPIR-V highlighter advances index strictly by char::len_utf8 or verified ASCII tokens"
)]
fn highlight_spirv_asm_line(line: &str) -> Vec<CodeSpan> {
    let mut spans = Vec::new();
    let mut index = 0usize;
    let bytes = line.as_bytes();
    while index < bytes.len() {
        let rest = &line[index..];
        if rest.starts_with(';') {
            spans.push(CodeSpan {
                range: index..line.len(),
                token: SyntaxToken::Comment,
            });
            break;
        }
        if rest.starts_with('"') {
            let end = find_quoted_end(line, index, '"');
            spans.push(CodeSpan {
                range: index..end,
                token: SyntaxToken::String,
            });
            index = end;
            continue;
        }
        if let Some(after) = rest.strip_prefix('%') {
            let end = after
                .find(|c: char| !c.is_alphanumeric() && c != '_' && c != '.')
                .map_or(line.len(), |close| index + 1 + close);
            spans.push(CodeSpan {
                range: index..end,
                token: SyntaxToken::Function,
            });
            index = end;
            continue;
        }
        let ch = rest.chars().next().unwrap_or(' ');
        if ch.is_ascii_digit()
            || (ch == '-' && rest[1..].chars().next().is_some_and(|c| c.is_ascii_digit()))
        {
            let num_rest = if ch == '-' { &rest[1..] } else { rest };
            let num_end = scan_number_end(num_rest);
            let end = index + usize::from(ch == '-') + num_end;
            spans.push(CodeSpan {
                range: index..end,
                token: SyntaxToken::Number,
            });
            index = end;
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let end = rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .map_or(line.len(), |close| index + close);
            let word = &line[index..end];
            let token = if word.starts_with("Op") || CodeLanguage::SpirvAsm.keywords().contains(&word)
            {
                SyntaxToken::Keyword
            } else if is_spirv_type_or_storage_word(word) {
                SyntaxToken::Type
            } else {
                SyntaxToken::Plain
            };
            spans.push(CodeSpan {
                range: index..end,
                token,
            });
            index = end;
            continue;
        }
        spans.push(CodeSpan {
            range: index..index + ch.len_utf8(),
            token: SyntaxToken::Plain,
        });
        index += ch.len_utf8();
    }
    spans
}

#[expect(
    clippy::string_slice,
    reason = "JSON highlighter advances index strictly by char::len_utf8 or verified ASCII tokens"
)]
fn highlight_json_line(line: &str) -> Vec<CodeSpan> {
    let mut spans = Vec::new();
    let mut index = 0usize;
    let bytes = line.as_bytes();
    while index < bytes.len() {
        let rest = &line[index..];
        if rest.starts_with('"') {
            let end = find_quoted_end(line, index, '"');
            let is_key = line[end..].trim_start().starts_with(':');
            spans.push(CodeSpan {
                range: index..end,
                token: if is_key {
                    SyntaxToken::Keyword
                } else {
                    SyntaxToken::String
                },
            });
            index = end;
            continue;
        }
        let ch = rest.chars().next().unwrap_or(' ');
        if ch.is_ascii_digit()
            || (ch == '-' && rest[1..].chars().next().is_some_and(|c| c.is_ascii_digit()))
        {
            let num_rest = if ch == '-' { &rest[1..] } else { rest };
            let end = index + usize::from(ch == '-') + scan_number_end(num_rest);
            spans.push(CodeSpan {
                range: index..end,
                token: SyntaxToken::Number,
            });
            index = end;
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let end = rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .map_or(line.len(), |close| index + close);
            let word = &line[index..end];
            let token = if matches!(word, "true" | "false" | "null") {
                SyntaxToken::Type
            } else {
                SyntaxToken::Plain
            };
            spans.push(CodeSpan {
                range: index..end,
                token,
            });
            index = end;
            continue;
        }
        spans.push(CodeSpan {
            range: index..index + ch.len_utf8(),
            token: SyntaxToken::Plain,
        });
        index += ch.len_utf8();
    }
    spans
}

#[expect(
    clippy::string_slice,
    reason = "hex highlighter advances index strictly by char::len_utf8 or verified ASCII tokens"
)]
fn highlight_hex_line(line: &str) -> Vec<CodeSpan> {
    let mut spans = Vec::new();
    let mut index = 0usize;
    let bytes = line.as_bytes();
    while index < bytes.len() {
        let rest = &line[index..];
        if rest.starts_with("0x") || rest.starts_with("0X") {
            let end = index + scan_number_end(rest);
            spans.push(CodeSpan {
                range: index..end,
                token: SyntaxToken::Number,
            });
            index = end;
            continue;
        }
        let ch = rest.chars().next().unwrap_or(' ');
        spans.push(CodeSpan {
            range: index..index + ch.len_utf8(),
            token: SyntaxToken::Plain,
        });
        index += ch.len_utf8();
    }
    spans
}

/// 代码块的纯描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct CodeBlockDesc {
    /// 整体代码块矩形。
    pub rect: Rect,
    /// 源码文本。
    pub text: String,
    /// 头部显示的语言标签。
    pub language: String,
    /// 起始可见行号。
    pub start_line: usize,
    /// 需要高亮条带标注的 1-based 行号列表。
    pub highlight_lines: Vec<usize>,
    /// 行号槽是否显示行号。
    pub show_numbers: bool,
    /// 是否显示复制控件。
    pub copyable: bool,
    /// 是否在右上角显示语言徽章。
    pub show_language_badge: bool,
    /// 等宽正文字号（默认 [`CODE_DEFAULT_FONT_SIZE`] = `12.0`）。
    pub font_size: f32,
    /// 行高（默认 [`CODE_LINE_HEIGHT`] = `20.0`）。
    pub line_height: f32,
    /// 局部缩放倍率（默认 `1.0`，钳制在 `0.5..=3.0`）。
    pub zoom: f32,
    /// 是否由调用方显式指定过行高（未显式设置时调整字号自动派生行高）。
    line_height_explicit: bool,
    /// 绘制顺序键。
    pub z: u16,
}

impl CodeBlockDesc {
    /// 创建带语言标签的代码块。
    #[must_use]
    pub fn new(rect: Rect, text: impl Into<String>, language: impl Into<String>) -> Self {
        Self {
            rect,
            text: text.into(),
            language: language.into(),
            start_line: 1,
            highlight_lines: Vec::new(),
            show_numbers: true,
            copyable: true,
            show_language_badge: false,
            font_size: CODE_DEFAULT_FONT_SIZE,
            line_height: CODE_LINE_HEIGHT,
            zoom: 1.0,
            line_height_explicit: false,
            z: 520,
        }
    }

    /// 设置是否显示语言徽章。
    #[must_use]
    pub const fn with_language_badge(mut self, show: bool) -> Self {
        self.show_language_badge = show;
        self
    }

    /// 设置正文字号；若尚未显式调用 [`Self::with_line_height`]，按默认行高比自动派生行高。
    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        if !self.line_height_explicit && font_size.is_finite() && font_size > 0.0 {
            self.line_height = font_size * (CODE_LINE_HEIGHT / CODE_DEFAULT_FONT_SIZE);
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
            CODE_DEFAULT_FONT_SIZE
        };
        base * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的有效行高（逻辑像素）。
    #[must_use]
    pub fn effective_line_height(&self) -> f32 {
        let base = if self.line_height.is_finite() && self.line_height > 0.0 {
            self.line_height
        } else {
            CODE_LINE_HEIGHT
        };
        base * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的有效行号字号（逻辑像素）。
    #[must_use]
    pub fn effective_line_number_font_size(&self) -> f32 {
        let z = self.effective_zoom();
        (self.effective_font_size() - 0.5 * z).max(5.0)
    }

    /// 返回按局部缩放倍率联动后的有效语言徽章字号（逻辑像素）。
    #[must_use]
    pub fn effective_badge_font_size(&self) -> f32 {
        (11.0 * self.effective_zoom()).max(5.0)
    }

    /// 返回按局部缩放倍率联动后的容器圆角半径（逻辑像素）。
    #[must_use]
    pub fn effective_radius(&self) -> f32 {
        CODE_RADIUS * self.effective_zoom()
    }

    /// 返回按局部缩放倍率联动后的源码水平内边距（逻辑像素）。
    #[must_use]
    pub fn effective_padding_x(&self) -> f32 {
        12.0 * self.effective_zoom()
    }

    /// 解析语言标签对应的统一语法引擎语言。
    #[must_use]
    pub fn syntax_language(&self) -> SyntaxLanguage {
        SyntaxLanguage::from_tag(&self.language)
    }

    /// 代码总行数。
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.text.lines().count()
    }

    /// 构造固定行高虚拟列表模型，用于 O(1) 可见行裁剪与总高度计算。
    #[must_use]
    pub fn virtual_list(&self) -> FixedVirtualList {
        FixedVirtualList::new(self.line_count(), self.effective_line_height())
    }

    /// 根据当前垂直滚动偏移计算需要塑形与高亮的可见行索引区间。
    #[must_use]
    pub fn visible_line_range(&self, scroll_y: f32) -> Range<usize> {
        let vlist = self.virtual_list();
        let viewport_h = f64::from((self.rect.size.y - CODE_BORDER * 2.0).max(0.0));
        let clamped_scroll = if scroll_y.is_finite() {
            f64::from(scroll_y.max(0.0))
        } else {
            0.0
        };
        vlist.visible_range_f64(clamped_scroll, viewport_h, CODE_OVERSCAN)
    }

    /// 行号槽宽度（隐藏行号时为 `0`，随局部缩放与字号等比联动）。
    #[must_use]
    pub fn gutter_width(&self) -> f32 {
        if !self.show_numbers {
            return 0.0;
        }
        let zoom = self.effective_zoom();
        let font_scale = self.effective_font_size() / CODE_DEFAULT_FONT_SIZE;
        CODE_GUTTER * font_scale.max(zoom)
    }

    /// 排除行号槽后的源码区域。
    #[must_use]
    pub fn code_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x + self.gutter_width(),
            self.rect.origin.y,
            (self.rect.size.x - self.gutter_width()).max(0.0),
            self.rect.size.y,
        )
    }

    /// 单个可见行的矩形区域。
    #[must_use]
    pub fn line_rect(&self, index: usize) -> Rect {
        let line_h = self.effective_line_height();
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + index as f32 * line_h,
            self.rect.size.x,
            line_h,
        )
    }

    /// 行号槽的矩形区域（与 `emit_code_block` 绘制的槽面板严格对齐）。
    #[must_use]
    pub fn gutter_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            self.gutter_width(),
            self.rect.size.y,
        )
    }

    /// 第 `index` 行源码文本的排版起点（跳过行号槽并留缩放后的内边距，行内垂直居中）。
    #[must_use]
    pub fn text_origin(&self, index: usize) -> Vec2 {
        let line = self.line_rect(index);
        let line_h = self.effective_line_height();
        let font_h = self.effective_font_size();
        Vec2::new(
            self.code_rect().origin.x + self.effective_padding_x(),
            line.origin.y + ((line_h - font_h) * 0.5).max(0.0),
        )
    }

    /// 位于右上角的复制按钮。
    #[must_use]
    pub fn copy_rect(&self) -> Option<Rect> {
        let z = self.effective_zoom();
        self.copyable.then_some(Rect::new(
            self.rect.max().x - 32.0 * z,
            self.rect.origin.y + 6.0 * z,
            26.0 * z,
            22.0 * z,
        ))
    }

    /// 可选右上角语言徽章矩形（启用复制按钮时排布在其左侧）。
    #[must_use]
    pub fn language_badge_rect(&self) -> Option<Rect> {
        if !self.show_language_badge {
            return None;
        }
        let z = self.effective_zoom();
        let badge_w =
            (56.0 * z).min((self.rect.size.x - self.gutter_width() - 48.0 * z).max(0.0));
        if badge_w <= 0.0 {
            return None;
        }
        let right_offset = if self.copyable { 38.0 * z } else { 6.0 * z };
        Some(Rect::new(
            self.rect.max().x - right_offset - badge_w,
            self.rect.origin.y + 6.0 * z,
            badge_w,
            22.0 * z,
        ))
    }

    /// 判断指定 1-based 行号是否处于高亮条带中。
    #[must_use]
    pub fn is_highlighted(&self, line: usize) -> bool {
        self.highlight_lines.contains(&line)
    }
}

/// 代码块的可变状态（包含复制确认时间戳、垂直滚动偏移与增量语法高亮缓存）。
#[derive(Clone, Debug, Default)]
pub struct CodeBlockState {
    copied_at: Option<f32>,
    /// 垂直滚动偏移（逻辑像素）。
    pub scroll_y: f32,
    /// 惰性增量语法高亮状态缓存。
    pub highlight_cache: SyntaxHighlightCache,
}

impl CodeBlockState {
    /// 未处于复制确认状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 记录复制按钮在 `now` 秒时被按下。
    pub fn mark_copied(&mut self, now: f32) {
        self.copied_at = Some(now);
    }

    /// 判断复制确认提示是否仍可见。
    #[must_use]
    pub fn copied(&self, now: f32) -> bool {
        self.copied_at
            .is_some_and(|at| now - at < COPY_CONFIRM_SECONDS)
    }

    /// 设置垂直滚动偏移（非有限值或负值钳制为 `0.0`）。
    pub fn set_scroll_y(&mut self, scroll_y: f32) {
        self.scroll_y = if scroll_y.is_finite() {
            scroll_y.max(0.0)
        } else {
            0.0
        };
    }

    /// 同步语法高亮缓存的目标语言（语言变更时自动失效全表）。
    pub fn set_language(&mut self, language: SyntaxLanguage) {
        self.highlight_cache.set_language(language);
    }

    /// 失效全部语法高亮缓存（源码替换时调用）。
    pub fn invalidate_highlight_cache(&mut self) {
        self.highlight_cache.invalidate_all();
    }

    /// 借助内部增量缓存高亮指定可见行并写入 `out`。
    pub fn highlight_visible_line<S: AsRef<str>>(
        &mut self,
        lines: &[S],
        line_idx: usize,
        out: &mut Vec<SyntaxSpan>,
    ) {
        self.highlight_cache
            .highlight_visible_line(lines, line_idx, out);
    }
}

/// 发射行号槽、高亮行条带、单色字形与复制按钮（向后兼容接口）。
#[must_use]
pub fn emit_code_block(
    node: u64,
    desc: &CodeBlockDesc,
    state: &CodeBlockState,
    code_glyphs: &[GlyphQuad],
    control: ControlState,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(6 + desc.highlight_lines.len() + code_glyphs.len());
    let mut payloads = Vec::with_capacity(code_glyphs.len());

    let radius = desc.effective_radius();
    let gutter_w = desc.gutter_width();

    // 代码容器：WinUI 控件级 4px 基准圆角 + 1px `ControlStrokeColorDefault` 描边，
    // 与 TextBox / TextArea 同档（`ControlCornerRadius` + `TextControlBorderThemeThickness`）。
    primitives.push(outlined(
        desc.rect,
        radius,
        Token::CODE_BG,
        Token::CONTROL_STROKE,
        CODE_BORDER,
        0.0,
        desc.z,
    ));
    if desc.show_numbers {
        // 行号槽只贴容器左侧，左侧两角跟随容器圆角，右侧保持直角以便与源码区拼合。
        // 底色用 SURFACE_RAISED：暗色主题下 CODE_BG 与 SURFACE_SUNKEN 同色，槽会消失。
        primitives.push(instance(
            Rect::new(
                desc.rect.origin.x,
                desc.rect.origin.y,
                gutter_w,
                desc.rect.size.y,
            ),
            [radius, 0.0, 0.0, radius],
            Token::SURFACE_RAISED,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            desc.z + 1,
        ));
        primitives.push(line(
            Rect::new(
                desc.rect.origin.x + gutter_w - 1.0,
                desc.rect.origin.y,
                1.0,
                desc.rect.size.y,
            ),
            Token::DIVIDER,
            desc.z + 2,
        ));
    }
    for index in 0..desc.text.lines().count() {
        if !desc.is_highlighted(desc.start_line + index) {
            continue;
        }
        primitives.push(surface(
            desc.line_rect(index),
            radius,
            Token::SELECTION,
            desc.z + 1,
        ));
    }
    glyphs(
        code_glyphs,
        Token::CODE_TEXT,
        desc.z + 3,
        &mut primitives,
        &mut payloads,
    );

    if let Some(button) = desc.copy_rect() {
        let fill = if state.copied_at.is_some() {
            Token::SUCCESS_SOFT
        } else {
            Token::SURFACE_RAISED
        };
        // 复制按钮按 WinUI 次级按钮绘制：4px 基准圆角 + 1px 描边。
        primitives.push(outlined(
            button,
            radius,
            fill,
            Token::CONTROL_STROKE,
            CODE_BORDER,
            0.0,
            desc.z + 4,
        ));
        // 悬停底色始终保留在图元池中；仅改变其不透明度，因此悬停绝不会重排图元序列。
        // 悬停色用 `SubtleFillColorSecondary`（HOVER 令牌），与 ListViewItem 悬停态同档。
        let mut hover = surface(button, radius, Token::HOVER, desc.z + 5);
        hover.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
            hover.depth_u16(),
            if control.phase == crate::PointerPhase::Hovered {
                1.0
            } else {
                0.0
            },
        );
        primitives.push(hover);
    }
    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, radius));

    let mut a11y = A11yNode::new(
        Role::Code,
        format!("{} code block", desc.language),
        desc.rect,
    )
    .clickable();
    a11y.value = desc.text.clone();
    a11y.description = format!("{} lines", desc.line_count());
    a11y.disabled = control.disabled;

    WidgetOutput {
        primitives,
        payloads,
        hit: Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Text),
        ),
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    }
}

/// 发射带多色语法字形与片段装饰（下划线/背景/删除线）的只读代码块。
///
/// 严格维持所有 24 种 [`ControlState`] 组合下恒定图元数（`Stable Shape` 不变量），
/// 并在内部注册视口裁剪节点（[`GpuClipNode`]）与按需临时垂直滚动区（[`ScrollPersistence::Ephemeral`]）。
#[must_use]
pub fn emit_code_block_colored(
    node: u64,
    desc: &CodeBlockDesc,
    state: &CodeBlockState,
    colored_glyphs: &[ColoredGlyphQuad],
    decorations: &[SpanDecoration],
    control: ControlState,
) -> WidgetOutput {
    let visible = desc.visible_line_range(state.scroll_y);
    let scroll_y = if state.scroll_y.is_finite() {
        state.scroll_y.max(0.0)
    } else {
        0.0
    };
    let viewport = Rect::new(
        desc.rect.origin.x + CODE_BORDER,
        desc.rect.origin.y + CODE_BORDER,
        (desc.rect.size.x - CODE_BORDER * 2.0).max(0.0),
        (desc.rect.size.y - CODE_BORDER * 2.0).max(0.0),
    );
    let clip_node = GpuClipNode::from_aabb([
        viewport.origin.x,
        viewport.origin.y,
        viewport.max().x,
        viewport.max().y,
    ]);
    let clip_idx = 0u32;

    let mut primitives = Vec::with_capacity(
        8 + desc.highlight_lines.len() + decorations.len() + colored_glyphs.len(),
    );
    let mut payloads = Vec::with_capacity(colored_glyphs.len());

    let radius = desc.effective_radius();
    let gutter_w = desc.gutter_width();

    // 1. 代码容器外框。
    primitives.push(outlined(
        desc.rect,
        radius,
        Token::CODE_BG,
        Token::CONTROL_STROKE,
        CODE_BORDER,
        0.0,
        desc.z,
    ));

    // 2. 行号槽及分隔线（受视口裁剪约束）。
    if desc.show_numbers {
        let mut gutter_bg = instance(
            Rect::new(
                desc.rect.origin.x,
                desc.rect.origin.y,
                gutter_w,
                desc.rect.size.y,
            ),
            [radius, 0.0, 0.0, radius],
            Token::SURFACE_RAISED,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            desc.z + 1,
        );
        gutter_bg.clip_idx = clip_idx;
        primitives.push(gutter_bg);

        let mut divider = line(
            Rect::new(
                desc.rect.origin.x + gutter_w - 1.0,
                desc.rect.origin.y,
                1.0,
                desc.rect.size.y,
            ),
            Token::DIVIDER,
            desc.z + 2,
        );
        divider.clip_idx = clip_idx;
        primitives.push(divider);
    }

    // 3. 可见范围内的高亮行背景条带。
    for index in visible {
        if !desc.is_highlighted(desc.start_line + index) {
            continue;
        }
        let mut hl_rect = desc.line_rect(index);
        hl_rect.origin.y -= scroll_y;
        let mut hl = surface(hl_rect, radius, Token::SELECTION, desc.z + 1);
        hl.clip_idx = clip_idx;
        primitives.push(hl);
    }

    // 4. 片段装饰（行内背景、下划线、删除线）。
    for dec in decorations {
        let color = if control.disabled {
            SpanColor::Token(Token::SURFACE_SUNKEN)
        } else {
            dec.color
        };
        let mut prim = surface_colored(dec.rect, 0.0, color, desc.z + 2);
        prim.clip_idx = clip_idx;
        primitives.push(prim);
    }

    // 5. 多色语法字形（禁用态仅切换颜色，绝不改变图元数量）。
    for cg in colored_glyphs {
        let color = if control.disabled {
            SpanColor::Token(Token::TEXT_DISABLED)
        } else {
            cg.color
        };
        let start = primitives.len();
        glyphs_colored(
            &[cg.quad],
            color,
            cg.opacity,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
        for prim in &mut primitives[start..] {
            prim.clip_idx = clip_idx;
        }
    }

    // 6. 可选右上角语言徽章底板。
    if let Some(badge) = desc.language_badge_rect() {
        primitives.push(outlined(
            badge,
            radius,
            Token::SURFACE_RAISED,
            Token::CONTROL_STROKE,
            CODE_BORDER,
            0.0,
            desc.z + 4,
        ));
    }

    // 7. 复制按钮与固定占位悬停层。
    if let Some(button) = desc.copy_rect() {
        let fill = if state.copied_at.is_some() {
            Token::SUCCESS_SOFT
        } else {
            Token::SURFACE_RAISED
        };
        primitives.push(outlined(
            button,
            radius,
            fill,
            Token::CONTROL_STROKE,
            CODE_BORDER,
            0.0,
            desc.z + 4,
        ));
        let mut hover = surface(button, radius, Token::HOVER, desc.z + 5);
        hover.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
            hover.depth_u16(),
            if control.phase == crate::PointerPhase::Hovered {
                1.0
            } else {
                0.0
            },
        );
        primitives.push(hover);
    }

    // 8. 焦点环（始终存在，通过不透明度切换可见性）。
    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, radius));

    // 9. 超出视口时注册临时垂直滚动区域（ADR-0062：`ScrollPersistence::Ephemeral`）。
    let vlist = desc.virtual_list();
    let mut scroll_areas = smallvec::SmallVec::new();
    if vlist.total_height() > viewport.height() + 0.5 {
        scroll_areas.push(ScrollableArea::vertical(
            node ^ CODE_BLOCK_SCROLL_SALT,
            viewport,
            vlist.total_height(),
            ScrollPersistence::Ephemeral,
        ));
    }

    let mut a11y = A11yNode::new(
        Role::Code,
        format!("{} code block", desc.language),
        desc.rect,
    )
    .clickable();
    a11y.value = desc.text.clone();
    a11y.description = format!("{} lines", desc.line_count());
    a11y.disabled = control.disabled;

    WidgetOutput {
        primitives,
        payloads,
        clips: vec![clip_node],
        scroll_areas,
        hit: Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Text),
        ),
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    }
}

/// 实心线段图元。
fn line(rect: Rect, color: Token, z: u16) -> GpuPrimitiveInstance {
    instance(
        rect,
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        z,
    )
}

impl CodeBlockDesc {
    /// 创建无 Rect 的只读语法代码块描述符。
    #[must_use]
    pub fn code(text: impl Into<String>, language: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, text, language)
    }

    /// 设置高亮行号列表（1-based）。
    #[must_use]
    pub fn with_highlight_lines(mut self, lines: Vec<usize>) -> Self {
        self.highlight_lines = lines;
        self
    }

    /// 设置是否显示行号栏。
    #[must_use]
    pub fn with_line_numbers(mut self, show_numbers: bool) -> Self {
        self.show_numbers = show_numbers;
        self
    }
}

impl UiWidget for CodeBlockDesc {
    type State = crate::code_block::CodeBlockState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::None };

    fn sync_state(&self, state: &mut Self::State) {
        state.highlight_cache.set_language(self.syntax_language());
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let z = self.effective_zoom();
        let lines = self.line_count().clamp(2, 32) as f32;
        Vec2::new(
            self.rect.width().max(320.0),
            (lines * self.effective_line_height() + 12.0 * z)
                .max(self.rect.height())
                .max(48.0 * z),
        )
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
        let z = desc.effective_zoom();
        let lang = desc.syntax_language();
        let lines: Vec<&str> = desc.text.lines().collect();
        let scroll_y = if state.scroll_y.is_finite() {
            state.scroll_y.max(0.0)
        } else {
            0.0
        };
        let visible = desc.visible_line_range(scroll_y);
        let mut cache = state.highlight_cache.clone();
        cache.set_language(lang);
        let base_style = unbound_text::TextStyle::monospace(desc.effective_font_size());
        let line_num_font_size = desc.effective_line_number_font_size();
        let gutter_w = desc.gutter_width();
        let mut colored_glyphs: Vec<crate::rich_text_line::ColoredGlyphQuad> = Vec::new();
        let mut decorations: Vec<crate::rich_text_line::SpanDecoration> = Vec::new();
        let mut syntax_spans: Vec<unbound_text::syntax::SyntaxSpan> = Vec::new();

        for idx in visible {
            let Some(&line) = lines.get(idx) else {
                continue;
            };
            let mut line_r = desc.line_rect(idx);
            line_r.origin.y -= scroll_y;
            if desc.show_numbers {
                let num_r = Rect::new(
                    rect.origin.x + 4.0 * z,
                    line_r.origin.y,
                    (gutter_w - 10.0 * z).max(8.0 * z),
                    line_r.height(),
                );
                for quad in text_ctx.shape_line_monospace(
                    &format!("{}", desc.start_line + idx),
                    num_r,
                    line_num_font_size,
                    400,
                    AlignX::Right,
                    AlignY::Middle,
                ) {
                    colored_glyphs.push(crate::rich_text_line::ColoredGlyphQuad {
                        quad,
                        color: unbound_text::SpanColor::Token(unbound_theme::Token::TEXT_SECONDARY),
                        opacity: 1.0,
                    });
                }
            }
            let code_r = Rect::new(
                rect.origin.x + gutter_w + 10.0 * z,
                line_r.origin.y,
                (rect.width() - gutter_w - 18.0 * z).max(16.0 * z),
                line_r.height(),
            );
            cache.highlight_visible_line(&lines, idx, &mut syntax_spans);
            let text_spans = unbound_text::syntax::spans_to_text_spans(&syntax_spans, &base_style);
            let rich_desc = crate::rich_text_line::RichTextLineDesc::new(code_r, line, text_spans)
                .with_base_style(base_style.clone())
                .with_default_color(unbound_theme::Token::CODE_TEXT)
                .with_monospace(true)
                .with_align(AlignX::Left, AlignY::Middle);
            let (line_glyphs, line_decs) = text_ctx.shape_rich_line(&rich_desc);
            colored_glyphs.extend(line_glyphs);
            decorations.extend(line_decs);
        }

        if let Some(badge_r) = desc.language_badge_rect() {
            for quad in text_ctx.shape_line(
                lang.display_name(),
                badge_r,
                desc.effective_badge_font_size(),
                500,
                AlignX::Center,
                AlignY::Middle,
            ) {
                colored_glyphs.push(crate::rich_text_line::ColoredGlyphQuad {
                    quad,
                    color: unbound_text::SpanColor::Token(unbound_theme::Token::TEXT_SECONDARY),
                    opacity: 1.0,
                });
            }
        }

        crate::code_block::emit_code_block_colored(
            node,
            &desc,
            state,
            &colored_glyphs,
            &decorations,
            control,
        )
    }
}

#[cfg(test)]
mod tests {
    use accesskit::Role;
    use unbound_input::CursorKind;
    use unbound_math::Rect;
    use unbound_text::syntax::{LineHighlightState, SyntaxLanguage};
    use unbound_text::{GlyphQuad, SpanColor};
    use unbound_theme::Token;

    use crate::code_block::{
        CODE_GUTTER, CODE_LINE_HEIGHT, CodeBlockDesc, CodeBlockState, SyntaxToken, emit_code_block,
        emit_code_block_colored, highlight_line, highlight_line_for_language,
    };
    use crate::rich_text_line::{ColoredGlyphQuad, SpanDecoration};
    use crate::scroll::ScrollPersistence;
    use crate::{ControlState, PointerPhase};

    fn desc() -> CodeBlockDesc {
        CodeBlockDesc::new(
            Rect::new(0.0, 0.0, 400.0, 120.0),
            "fn main() {\n    let x = 42;\n}",
            "rust",
        )
    }

    #[test]
    fn keywords_numbers_and_calls_are_classified() {
        let spans = highlight_line("let answer = compute(42);");
        let classes: Vec<SyntaxToken> = spans.iter().map(|span| span.token).collect();
        assert!(classes.contains(&SyntaxToken::Keyword));
        assert!(classes.contains(&SyntaxToken::Function));
        assert!(classes.contains(&SyntaxToken::Number));
    }

    #[test]
    fn comments_swallow_the_rest_of_the_line() {
        let spans = highlight_line("let x = 1; // note");
        let last = spans.last().expect("comment");
        assert_eq!(last.token, SyntaxToken::Comment);
        assert_eq!("let x = 1; // note".get(last.range.clone()), Some("// note"));
    }

    #[test]
    fn strings_keep_their_quotes() {
        let spans = highlight_line("let s = \"hi\";");
        let string = spans
            .iter()
            .find(|span| span.token == SyntaxToken::String)
            .expect("string");
        assert_eq!("let s = \"hi\";".get(string.range.clone()), Some("\"hi\""));
    }

    #[test]
    fn highlight_line_for_language_supports_hlsl_and_multiline_comments() {
        let (spans_0, st_1) = highlight_line_for_language(
            SyntaxLanguage::Hlsl,
            "cbuffer FrameData /* open",
            LineHighlightState::default(),
        );
        assert!(spans_0.iter().any(|s| s.token == SyntaxToken::Keyword));
        assert!(spans_0.iter().any(|s| s.token == SyntaxToken::Comment));

        let (spans_1, st_2) =
            highlight_line_for_language(SyntaxLanguage::Hlsl, "still comment */ float4 v;", st_1);
        assert_eq!(spans_1[0].token, SyntaxToken::Comment);
        assert!(spans_1.iter().any(|s| s.token == SyntaxToken::Type));
        assert_eq!(st_2, LineHighlightState::default());
    }

    #[test]
    fn the_gutter_can_be_hidden() {
        let mut desc = desc();
        assert_eq!(desc.gutter_width(), CODE_GUTTER);
        desc.show_numbers = false;
        assert_eq!(desc.gutter_width(), 0.0);
        assert_eq!(desc.code_rect().size.x, desc.rect.size.x);
    }

    #[test]
    fn line_rects_use_the_fixed_rhythm() {
        let desc = desc();
        assert_eq!(desc.line_count(), 3);
        assert_eq!(desc.line_rect(2).origin.y, CODE_LINE_HEIGHT * 2.0);
    }

    #[test]
    fn a_highlighted_line_is_matched_by_number() {
        let mut desc = desc();
        desc.start_line = 10;
        desc.highlight_lines = vec![11];
        assert!(desc.is_highlighted(11));
        assert!(!desc.is_highlighted(10));
    }

    #[test]
    fn the_copy_confirmation_expires() {
        let mut state = CodeBlockState::new();
        assert!(!state.copied(0.0));
        state.mark_copied(10.0);
        assert!(state.copied(10.5));
        assert!(!state.copied(12.0));
    }

    #[test]
    fn the_emitter_reports_a_code_region_with_the_source() {
        let desc = desc();
        let output = emit_code_block(
            2,
            &desc,
            &CodeBlockState::new(),
            &[],
            ControlState::default(),
        );
        let a11y = output.a11y.expect("code");
        assert_eq!(a11y.role, Role::Code);
        assert_eq!(a11y.value, desc.text);
        assert_eq!(a11y.description, "3 lines");
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Text))
        );
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc();
        let state = CodeBlockState::new();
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
                        let output = emit_code_block(2, &desc, &state, &[], control);
                        counts.push(output.primitives.len());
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
    fn emit_code_block_colored_preserves_stable_shape_and_registers_ephemeral_scroll() {
        let long_code = (0..40)
            .map(|i| format!("let v_{i} = {i};"))
            .collect::<Vec<_>>()
            .join("\n");
        let desc = CodeBlockDesc::new(Rect::new(0.0, 0.0, 420.0, 140.0), long_code, "rust")
            .with_language_badge(true);
        let state = CodeBlockState::new();
        let sample_glyphs = [ColoredGlyphQuad {
            quad: GlyphQuad {
                rect: Rect::new(56.0, 4.0, 8.0, 12.0),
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
            rect: Rect::new(56.0, 16.0, 24.0, 1.0),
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
                        let output = emit_code_block_colored(
                            7,
                            &desc,
                            &state,
                            &sample_glyphs,
                            &sample_decs,
                            control,
                        );
                        assert_eq!(output.clips.len(), 1);
                        assert_eq!(output.scroll_areas.len(), 1);
                        assert_eq!(
                            output.scroll_areas[0].persistence,
                            ScrollPersistence::Ephemeral
                        );
                        counts.push(output.primitives.len());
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
