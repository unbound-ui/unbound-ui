//! 语法高亮令牌类别及其到主题自适应 [`Token`] / [`TextSpan`] 的映射。

use std::ops::Range;

use unbound_theme::Token;

use crate::shaping::{SpanColor, TextSpan, TextStyle};

/// 语法高亮词法令牌类别（16 种语义槽位）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SyntaxToken {
    /// 普通标识符与默认代码文本。
    #[default]
    Plain,
    /// 语言声明与修饰关键字（如 `fn`、`struct`、`let`、`pub`）。
    Keyword,
    /// 控制流关键字（如 `if`、`else`、`match`、`for`、`while`、`return`）。
    ControlFlow,
    /// 内置或命名类型（如 `usize`、`String`、`vec4`、`Texture2D`）。
    Type,
    /// 函数、方法或过程调用名称。
    Function,
    /// 字符串或字符字面量。
    String,
    /// 整数、浮点、十六进制或二进制数值字面量。
    Number,
    /// 单行或块注释。
    Comment,
    /// 运算符（`+`、`->`、`==`、`&&` 等）。
    Operator,
    /// 分隔标点（`(`、`)`、`{`、`}`、`;`、`,` 等）。
    Punctuation,
    /// 属性、装饰器、预处理指令或注解（`#[...]`、`@vertex`、`#include`）。
    Attribute,
    /// 常量、布尔值与空值字面量（`true`、`false`、`null`、`None`）。
    Constant,
    /// 宏调用或构建指令（如 `println!`、`vec!`）。
    Macro,
    /// Diff 新增行（`+...`）。
    DiffAdd,
    /// Diff 删除行（`-...`）。
    DiffDel,
    /// Diff 区块头或元数据（`@@ ... @@`、`diff --git`）。
    DiffHunk,
}

impl SyntaxToken {
    /// 映射到主题自适应 [`Token`]；明暗切换时自动刷新 4 KiB GPU LUT，无需重新分词。
    #[must_use]
    pub const fn to_theme_token(&self) -> Token {
        match self {
            Self::Plain | Self::Punctuation => Token::CODE_TEXT,
            Self::Keyword => Token::PRIMARY,
            Self::ControlFlow | Self::Macro => Token::ANSI_MAGENTA,
            Self::Type => Token::ANSI_CYAN,
            Self::Function => Token::ANSI_BLUE,
            Self::String | Self::DiffAdd => Token::SUCCESS,
            Self::Number | Self::Constant => Token::ACCENT,
            Self::Comment | Self::Operator => Token::TEXT_SECONDARY,
            Self::Attribute => Token::WARNING,
            Self::DiffDel => Token::ERROR,
            Self::DiffHunk => Token::INFO,
        }
    }

    /// 该令牌是否默认以斜体样式渲染（当前注释为斜体）。
    #[must_use]
    pub const fn is_italic(&self) -> bool {
        matches!(self, Self::Comment)
    }
}

/// 单行语法高亮结果片段（对应源行中的 UTF-8 字节区间）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxSpan {
    /// 源行中的半开 UTF-8 字节范围。
    pub range: Range<usize>,
    /// 该字节范围对应的语法令牌类别。
    pub token: SyntaxToken,
}

/// 将单行 [`SyntaxSpan`] 列表转换为可供 `RichTextLineDesc` 直接渲染的 [`TextSpan`] 列表。
#[must_use]
pub fn spans_to_text_spans(spans: &[SyntaxSpan], base_style: &TextStyle) -> Vec<TextSpan> {
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        if span.range.is_empty() {
            continue;
        }
        let mut style = base_style.clone();
        if span.token.is_italic() {
            style.italic = true;
        }
        out.push(TextSpan::new(
            span.range.clone(),
            style,
            SpanColor::Token(span.token.to_theme_token()),
        ));
    }
    out
}
