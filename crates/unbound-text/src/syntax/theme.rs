use std::ops::Range;

use unbound_theme::Token;

use crate::shaping::{SpanColor, TextSpan, TextStyle};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SyntaxToken {
    #[default]
    Plain,
    Keyword,
    ControlFlow,
    Type,
    Function,
    String,
    Number,
    Comment,
    Operator,
    Punctuation,
    Attribute,
    Constant,
    Macro,
    DiffAdd,
    DiffDel,
    DiffHunk,
}

impl SyntaxToken {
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

    #[must_use]
    pub const fn is_italic(&self) -> bool {
        matches!(self, Self::Comment)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxSpan {
    pub range: Range<usize>,
    pub token: SyntaxToken,
}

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
