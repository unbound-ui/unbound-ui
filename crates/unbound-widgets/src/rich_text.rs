
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::{GlyphQuad, TextSpan, TextStyle};
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput, sanitize_widget_zoom};

pub const RICH_TEXT_SIZE: f32 = 14.0;
pub const HEADING_SCALE: [f32; 6] = [1.9, 1.6, 1.4, 1.25, 1.15, 1.05];

const RICH_LINE_HEIGHT: f32 = 20.0;
const BLOCK_RADIUS: f32 = 4.0;
const BLOCK_BORDER: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Heading(u8),
    Paragraph,
    Bullet,
    Quote,
    Code,
}

impl BlockKind {
    #[must_use]
    pub fn line_height(self) -> f32 {
        match self {
            Self::Heading(level) => {
                RICH_TEXT_SIZE * HEADING_SCALE[(level.clamp(1, 6) - 1) as usize] * 1.25
            }
            Self::Code | Self::Paragraph | Self::Bullet | Self::Quote => RICH_LINE_HEIGHT,
        }
    }

    #[must_use]
    pub fn line_height_for_zoom(self, zoom: f32) -> f32 {
        self.line_height() * sanitize_widget_zoom(zoom)
    }

    #[must_use]
    pub fn background(self) -> Option<Token> {
        match self {
            Self::Code => Some(Token::CODE_BG),
            Self::Quote => Some(Token::SURFACE_SUNKEN),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RichBlock {
    pub kind: BlockKind,
    pub text: String,
    pub spans: Vec<TextSpan>,
}

impl RichBlock {
    #[must_use]
    pub fn link_at(&self, offset: usize) -> Option<u32> {
        self.spans.iter().find_map(|span| {
            (span.link_id.is_some() && span.range.contains(&offset)).then_some(span.link_id?)
        })
    }

    #[must_use]
    pub fn base_style(&self) -> TextStyle {
        self.base_style_for_zoom(1.0)
    }

    #[must_use]
    pub fn base_style_for_zoom(&self, zoom: f32) -> TextStyle {
        let z = sanitize_widget_zoom(zoom);
        match self.kind {
            BlockKind::Heading(level) => {
                let mut style = TextStyle::sized(
                    RICH_TEXT_SIZE * z * HEADING_SCALE[(level.clamp(1, 6) - 1) as usize],
                );
                style.weight = 700;
                style
            }
            _ => TextStyle::sized(RICH_TEXT_SIZE * z),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichDocument {
    pub blocks: Vec<RichBlock>,
}

impl RichDocument {
    #[must_use]
    pub fn link_count(&self) -> usize {
        self.blocks
            .iter()
            .flat_map(|block| &block.spans)
            .filter(|span| span.link_id.is_some())
            .count()
    }
}

#[must_use]
pub fn parse_markdown(markdown: &str) -> RichDocument {
    let mut blocks = Vec::new();
    let mut code: Option<String> = None;
    let mut link_id = 0u32;
    for line in markdown.lines() {
        if let Some(body) = code.as_mut() {
            if line.trim_start().starts_with("```") {
                let mut text = std::mem::take(body);
                while text.ends_with('\n') {
                    text.pop();
                }
                let spans = parse_inline(&text, &TextStyle::sized(RICH_TEXT_SIZE), &mut link_id);
                blocks.push(RichBlock {
                    kind: BlockKind::Code,
                    text,
                    spans,
                });
                code = None;
            } else {
                body.push_str(line);
                body.push('\n');
            }
            continue;
        }
        if line.trim_start().starts_with("```") {
            code = Some(String::new());
            continue;
        }
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            continue;
        }
        let (kind, text) = classify(trimmed);
        let base = RichBlock {
            kind,
            text: text.to_owned(),
            spans: Vec::new(),
        }
        .base_style();
        let spans = parse_inline(text, &base, &mut link_id);
        blocks.push(RichBlock {
            kind,
            text: text.to_owned(),
            spans,
        });
    }
    if let Some(mut text) = code {
        while text.ends_with('\n') {
            text.pop();
        }
        let spans = parse_inline(&text, &TextStyle::sized(RICH_TEXT_SIZE), &mut link_id);
        blocks.push(RichBlock {
            kind: BlockKind::Code,
            text,
            spans,
        });
    }
    RichDocument { blocks }
}

fn classify(line: &str) -> (BlockKind, &str) {
    if let Some((hashes, rest)) = split_heading(line) {
        return (BlockKind::Heading(hashes), rest);
    }
    if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
        return (BlockKind::Bullet, rest);
    }
    if let Some(rest) = line.strip_prefix("> ") {
        return (BlockKind::Quote, rest);
    }
    (BlockKind::Paragraph, line)
}

fn split_heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = line.get(hashes..)?;
    let rest = rest.strip_prefix(' ')?;
    Some((u8::try_from(hashes).ok()?, rest))
}

#[expect(
    clippy::string_slice,
    reason = "rich text inline parser advances index strictly by char::len_utf8 and ASCII marker offsets"
)]
fn parse_inline(text: &str, base: &TextStyle, link_id: &mut u32) -> Vec<TextSpan> {
    let mut spans: Vec<TextSpan> = Vec::new();
    let mut plain_start = 0usize;
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if text[index..].starts_with("**") {
            if let Some(close) = text[index + 2..].find("**") {
                let end = index + 2 + close;
                push_plain(&mut spans, plain_start, index, base);
                let mut style = base.clone();
                style.weight = 700;
                spans.push(TextSpan::new(index + 2..end, style, Token::TEXT_PRIMARY));
                index = end + 2;
                plain_start = index;
                continue;
            }
        }
        if let Some(rest) = text[index..].strip_prefix('`') {
            if let Some(close) = rest.find('`') {
                let end = index + 1 + close;
                push_plain(&mut spans, plain_start, index, base);
                spans.push(
                    TextSpan::new(index + 1..end, base.clone(), Token::CODE_TEXT)
                        .with_background(Token::CODE_BG),
                );
                index = end + 1;
                plain_start = index;
                continue;
            }
        }
        if let Some(rest) = text[index..].strip_prefix('[') {
            if let Some(close) = rest.find(']') {
                let label_end = index + 1 + close;
                if text[label_end..].starts_with("](") {
                    if let Some(paren) = text[label_end + 2..].find(')') {
                        let end = label_end + 2 + paren;
                        push_plain(&mut spans, plain_start, index, base);
                        *link_id += 1;
                        spans.push(
                            TextSpan::new(index + 1..label_end, base.clone(), Token::PRIMARY)
                                .with_underline(true)
                                .with_link_id(*link_id),
                        );
                        index = end + 1;
                        plain_start = index;
                        continue;
                    }
                }
            }
        }
        index += text[index..].chars().next().map_or(1, char::len_utf8);
    }
    push_plain(&mut spans, plain_start, text.len(), base);
    spans
}

fn push_plain(spans: &mut Vec<TextSpan>, start: usize, end: usize, base: &TextStyle) {
    if end > start {
        spans.push(TextSpan::new(start..end, base.clone(), Token::TEXT_PRIMARY));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RichTextDesc {
    pub rect: Rect,
    pub label: String,
    pub gap: f32,
    pub indent: f32,
    pub zoom: f32,
    pub z: u16,
}

impl RichTextDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            gap: 8.0,
            indent: 18.0,
            zoom: 1.0,
            z: 500,
        }
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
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
        RICH_TEXT_SIZE * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_gap(&self) -> f32 {
        let base = if self.gap.is_finite() && self.gap >= 0.0 {
            self.gap
        } else {
            8.0
        };
        base * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_indent(&self) -> f32 {
        let base = if self.indent.is_finite() && self.indent >= 0.0 {
            self.indent
        } else {
            18.0
        };
        base * self.effective_zoom()
    }

    #[must_use]
    pub fn effective_block_radius(&self) -> f32 {
        BLOCK_RADIUS * self.effective_zoom()
    }

    #[must_use]
    pub fn line_height_for_block(&self, kind: BlockKind) -> f32 {
        kind.line_height_for_zoom(self.effective_zoom())
    }

    #[must_use]
    pub fn base_style_for_block(&self, block: &RichBlock) -> TextStyle {
        block.base_style_for_zoom(self.effective_zoom())
    }

    #[must_use]
    pub fn layout(&self, document: &RichDocument, heights: &[f32]) -> Vec<Rect> {
        let mut out = Vec::with_capacity(document.blocks.len());
        let mut y = self.rect.origin.y;
        let eff_indent = self.effective_indent();
        let eff_gap = self.effective_gap();
        for (block, height) in document.blocks.iter().zip(heights) {
            if y >= self.rect.max().y {
                break;
            }
            let indent = match block.kind {
                BlockKind::Bullet | BlockKind::Quote => eff_indent,
                _ => 0.0,
            };
            out.push(Rect::new(
                self.rect.origin.x + indent,
                y,
                (self.rect.size.x - indent).max(0.0),
                *height,
            ));
            y += height + eff_gap;
        }
        out
    }
}

#[must_use]
pub fn emit_rich_text(
    node: u64,
    desc: &RichTextDesc,
    document: &RichDocument,
    layout: &[Rect],
    rich_glyphs: &[GlyphQuad],
    control: ControlState,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(layout.len() * 2 + rich_glyphs.len());
    let mut payloads = Vec::with_capacity(rich_glyphs.len());
    let zoom = desc.effective_zoom();
    let radius = desc.effective_block_radius();
    let quote_offset = 4.0 * zoom;
    let quote_width = 3.0 * zoom;
    let quote_radius = 1.5 * zoom;
    for (block, rect) in document.blocks.iter().zip(layout) {
        if let Some(fill) = block.kind.background() {
            if block.kind == BlockKind::Code {
                primitives.push(outlined(
                    *rect,
                    radius,
                    fill,
                    Token::CONTROL_STROKE,
                    BLOCK_BORDER,
                    0.0,
                    desc.z,
                ));
            } else {
                primitives.push(surface(*rect, radius, fill, desc.z));
            }
        }
        if block.kind == BlockKind::Quote {
            primitives.push(surface(
                Rect::new(
                    rect.origin.x - quote_offset,
                    rect.origin.y,
                    quote_width,
                    rect.size.y,
                ),
                quote_radius,
                Token::PRIMARY,
                desc.z + 1,
            ));
        }
    }
    glyphs(
        rich_glyphs,
        Token::TEXT_PRIMARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );

    let mut a11y = A11yNode::new(Role::Document, desc.label.clone(), desc.rect).clickable();
    a11y.description = format!(
        "{} paragraphs, {} links",
        document.blocks.len(),
        document.link_count()
    );
    a11y.disabled = control.disabled;

    WidgetOutput {
        primitives,
        payloads,
        hit: Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
                .with_shape(Shape::Rect)
                .with_cursor(CursorKind::Text),
        ),
        a11y: Some(a11y),
        focusable: !control.disabled,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_capture_their_level() {
        let document = parse_markdown("# Title\n\n### Detail");
        assert_eq!(document.blocks.len(), 2);
        assert_eq!(document.blocks[0].kind, BlockKind::Heading(1));
        assert_eq!(document.blocks[0].text, "Title");
        assert_eq!(document.blocks[1].kind, BlockKind::Heading(3));
    }

    #[test]
    fn bullets_and_quotes_lose_their_markers() {
        let document = parse_markdown("- one\n> quoted");
        assert_eq!(document.blocks[0].kind, BlockKind::Bullet);
        assert_eq!(document.blocks[0].text, "one");
        assert_eq!(document.blocks[1].kind, BlockKind::Quote);
        assert_eq!(document.blocks[1].text, "quoted");
    }

    #[test]
    fn fenced_code_keeps_newlines_and_the_language() {
        let document = parse_markdown("```rust\nlet x = 1;\nlet y = 2;\n```");
        assert_eq!(document.blocks.len(), 1);
        assert_eq!(document.blocks[0].kind, BlockKind::Code);
        assert_eq!(document.blocks[0].text, "let x = 1;\nlet y = 2;");
    }

    #[test]
    fn inline_spans_cover_bold_code_and_links() {
        let document = parse_markdown("a **bold** `code` [link](https://x)");
        let block = &document.blocks[0];
        assert_eq!(block.text, "a **bold** `code` [link](https://x)");
        assert!(block.spans.iter().any(|span| span.style.weight == 700));
        assert!(block
            .spans
            .iter()
            .any(|span| span.background == Some(unbound_text::SpanColor::Token(Token::CODE_BG))));
        assert!(block.spans.iter().any(|span| span.underline));
        assert_eq!(document.link_count(), 1);
    }

    #[test]
    fn a_link_is_found_by_byte_offset() {
        let document = parse_markdown("see [docs](https://example.com) now");
        let block = &document.blocks[0];
        let link = block
            .spans
            .iter()
            .find(|span| span.link_id.is_some())
            .unwrap();
        assert_eq!(block.link_at(link.range.start), Some(1));
        assert_eq!(block.link_at(0), None);
    }

    #[test]
    fn spans_cover_the_text_but_not_the_markers() {
        let document = parse_markdown("plain **b** tail");
        let block = &document.blocks[0];
        let covered: usize = block.spans.iter().map(|span| span.range.len()).sum();
        assert_eq!(
            covered,
            block.text.len() - 4,
            "the four `*` markers are excluded"
        );
    }

    #[test]
    fn layout_indents_bullets_and_gaps_paragraphs() {
        let document = parse_markdown("# T\n- one\n- two");
        let desc = RichTextDesc::new(Rect::new(0.0, 0.0, 300.0, 400.0));
        let layout = desc.layout(&document, &[20.0, 20.0, 20.0]);
        assert_eq!(layout.len(), 3);
        assert_eq!(layout[0].origin.x, 0.0);
        assert_eq!(layout[1].origin.x, desc.indent);
        assert_eq!(layout[1].origin.y, 28.0);
    }

    #[test]
    fn the_emitter_reports_a_text_frame() {
        let document = parse_markdown("hello");
        let desc = RichTextDesc::new(Rect::new(0.0, 0.0, 300.0, 100.0)).with_label("Intro");
        let layout = desc.layout(&document, &[20.0]);
        let output = emit_rich_text(5, &desc, &document, &layout, &[], ControlState::default());
        let a11y = output.a11y.expect("text frame");
        assert_eq!(a11y.role, Role::Document);
        assert_eq!(a11y.label, "Intro");
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Text))
        );
    }
}
