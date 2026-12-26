
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::{GlyphQuad, SpanColor, TextSpan, TextStyle};
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY};
use crate::primitive::{glyphs_colored, surface_colored};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

pub const RICH_TEXT_LINE_DEFAULT_SIZE: f32 = 14.0;

pub const DIM_GLYPH_OPACITY: f32 = 0.58;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColoredGlyphQuad {
    pub quad: GlyphQuad,
    pub color: SpanColor,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpanDecoration {
    pub rect: Rect,
    pub color: SpanColor,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RichTextLineDesc {
    pub rect: Rect,
    pub text: String,
    pub spans: Vec<TextSpan>,
    pub base_style: TextStyle,
    pub default_color: SpanColor,
    pub monospace: bool,
    pub align_x: AlignX,
    pub align_y: AlignY,
    pub label: Option<String>,
    pub z: u16,
    pub word_wrap: bool,
    pub max_width: Option<f32>,
    pub selectable: bool,
}

impl RichTextLineDesc {
    #[must_use]
    pub fn new(rect: Rect, text: impl Into<String>, spans: Vec<TextSpan>) -> Self {
        Self {
            rect,
            text: text.into(),
            spans,
            base_style: TextStyle::sized(RICH_TEXT_LINE_DEFAULT_SIZE),
            default_color: SpanColor::Token(Token::TEXT_PRIMARY),
            monospace: false,
            align_x: AlignX::Left,
            align_y: AlignY::Middle,
            label: None,
            z: 500,
            word_wrap: false,
            max_width: None,
            selectable: false,
        }
    }

    #[must_use]
    pub fn wrapped(text: impl Into<String>, spans: Vec<TextSpan>) -> Self {
        Self::new(Rect::ZERO, text, spans).with_word_wrap(true)
    }

    #[must_use]
    pub fn with_base_style(mut self, style: TextStyle) -> Self {
        self.base_style = style;
        self
    }

    #[must_use]
    pub fn with_default_color(mut self, color: impl Into<SpanColor>) -> Self {
        self.default_color = color.into();
        self
    }

    #[must_use]
    pub const fn with_monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    #[must_use]
    pub const fn with_align(mut self, align_x: AlignX, align_y: AlignY) -> Self {
        self.align_x = align_x;
        self.align_y = align_y;
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_word_wrap(mut self, word_wrap: bool) -> Self {
        self.word_wrap = word_wrap;
        if word_wrap && matches!(self.align_y, AlignY::Middle) {
            self.align_y = AlignY::Top;
        }
        self
    }

    #[must_use]
    pub const fn with_max_width(mut self, max_width: Option<f32>) -> Self {
        self.max_width = max_width;
        self
    }

    #[must_use]
    pub const fn with_selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    #[must_use]
    pub fn effective_max_width(&self) -> Option<f32> {
        if !self.word_wrap {
            return None;
        }
        self.max_width
            .filter(|w| w.is_finite() && *w > 0.0)
            .or_else(|| {
                (self.rect.width().is_finite() && self.rect.width() > 0.0)
                    .then_some(self.rect.width())
            })
    }

    #[must_use]
    pub fn effective_base_style(&self) -> TextStyle {
        let mut style = self.base_style.clone();
        if self.monospace && style.family.is_none() {
            style.family = Some("monospace".to_owned());
        }
        style
    }

    #[must_use]
    pub fn effective_spans(&self) -> Vec<TextSpan> {
        if !self.monospace {
            return self.spans.clone();
        }
        self.spans
            .iter()
            .cloned()
            .map(|mut span| {
                if span.style.family.is_none() {
                    span.style.family = Some("monospace".to_owned());
                }
                span
            })
            .collect()
    }

    #[must_use]
    pub fn color_at(&self, byte_offset: usize) -> SpanColor {
        self.color_and_opacity_at(byte_offset).0
    }

    #[must_use]
    pub fn color_and_opacity_at(&self, byte_offset: usize) -> (SpanColor, f32) {
        for span in &self.spans {
            if span.range.contains(&byte_offset) {
                let opacity = if span.dim { DIM_GLYPH_OPACITY } else { 1.0 };
                return (span.color, opacity);
            }
        }
        (self.default_color, 1.0)
    }

    #[must_use]
    pub fn resolve_colored_quads(
        &self,
        clustered_quads: &[(u32, GlyphQuad)],
    ) -> Vec<ColoredGlyphQuad> {
        clustered_quads
            .iter()
            .map(|&(cluster, quad)| {
                let (color, opacity) = self.color_and_opacity_at(cluster as usize);
                ColoredGlyphQuad {
                    quad,
                    color,
                    opacity,
                }
            })
            .collect()
    }
}

#[must_use]
pub fn emit_rich_text_line(
    node: u64,
    desc: &RichTextLineDesc,
    colored_quads: &[ColoredGlyphQuad],
    decorations: &[SpanDecoration],
    control: ControlState,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(decorations.len() + colored_quads.len());
    let mut payloads = Vec::with_capacity(colored_quads.len());

    for deco in decorations {
        let fill = if control.disabled {
            SpanColor::Token(Token::SURFACE_SUNKEN)
        } else {
            deco.color
        };
        primitives.push(surface_colored(deco.rect, 2.0, fill, desc.z));
    }

    let glyph_z = desc.z.saturating_add(1);
    for colored in colored_quads {
        let (color, opacity) = if control.disabled {
            (SpanColor::Token(Token::TEXT_DISABLED), 1.0)
        } else {
            (colored.color, colored.opacity)
        };
        glyphs_colored(
            core::slice::from_ref(&colored.quad),
            color,
            opacity,
            glyph_z,
            &mut primitives,
            &mut payloads,
        );
    }

    let a11y_label = desc.label.clone().unwrap_or_else(|| desc.text.clone());
    let mut a11y = A11yNode::static_text(a11y_label, desc.rect);
    a11y.disabled = control.disabled;

    let hit = desc.selectable.then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_shape(Shape::Rect)
            .with_cursor(CursorKind::Text)
    });

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PointerPhase;

    fn sample_quad(x: f32) -> GlyphQuad {
        GlyphQuad {
            rect: Rect::new(x, 2.0, 8.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }
    }

    fn sample_spans() -> Vec<TextSpan> {
        let base = TextStyle::monospace(13.0);
        vec![
            TextSpan::new(0..3, base.clone(), Token::PRIMARY),
            TextSpan::new(4..8, base.clone(), Token::SUCCESS).with_background(Token::CODE_BG),
            TextSpan::new(11..13, base, Token::WARNING).with_underline(true),
        ]
    }

    #[test]
    fn color_at_resolves_span_tokens_and_default_gaps() {
        let desc = RichTextLineDesc::new(
            Rect::new(0.0, 0.0, 240.0, 20.0),
            "let name = 42;",
            sample_spans(),
        )
        .with_monospace(true);

        assert_eq!(desc.color_at(0), SpanColor::Token(Token::PRIMARY));
        assert_eq!(desc.color_at(2), SpanColor::Token(Token::PRIMARY));
        assert_eq!(desc.color_at(3), SpanColor::Token(Token::TEXT_PRIMARY));
        assert_eq!(desc.color_at(5), SpanColor::Token(Token::SUCCESS));
        assert_eq!(desc.color_at(11), SpanColor::Token(Token::WARNING));
        assert_eq!(desc.color_at(13), SpanColor::Token(Token::TEXT_PRIMARY));
        assert_eq!(
            desc.effective_base_style().family.as_deref(),
            Some("monospace")
        );
    }

    #[test]
    fn emit_rich_text_line_preserves_per_span_colors_without_monochrome_fallback() {
        let desc = RichTextLineDesc::new(
            Rect::new(0.0, 0.0, 240.0, 20.0),
            "let name = 42;",
            sample_spans(),
        )
        .with_monospace(true);

        let clustered = vec![
            (0u32, sample_quad(0.0)),
            (4u32, sample_quad(32.0)),
            (11u32, sample_quad(88.0)),
        ];
        let colored = desc.resolve_colored_quads(&clustered);
        let decos = vec![SpanDecoration {
            rect: Rect::new(32.0, 0.0, 32.0, 18.0),
            color: SpanColor::Token(Token::CODE_BG),
        }];

        let out = emit_rich_text_line(7, &desc, &colored, &decos, ControlState::default());
        assert_eq!(out.primitives.len(), 4);
        assert_eq!(out.payloads.len(), 3);
        assert_eq!(
            out.primitives[0].fill_token_or_uv,
            u32::from(Token::CODE_BG.raw())
        );
        assert_eq!(
            out.primitives[1].fill_token_or_uv,
            u32::from(Token::PRIMARY.raw())
        );
        assert_eq!(
            out.primitives[2].fill_token_or_uv,
            u32::from(Token::SUCCESS.raw())
        );
        assert_eq!(
            out.primitives[3].fill_token_or_uv,
            u32::from(Token::WARNING.raw())
        );

        let hovered = ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        };
        let disabled = ControlState {
            disabled: true,
            ..ControlState::default()
        };
        let out_hovered = emit_rich_text_line(7, &desc, &colored, &decos, hovered);
        let out_disabled = emit_rich_text_line(7, &desc, &colored, &decos, disabled);
        assert_eq!(out_hovered.primitives.len(), out.primitives.len());
        assert_eq!(out_disabled.primitives.len(), out.primitives.len());
        assert_eq!(
            out_disabled.primitives[1].fill_token_or_uv,
            u32::from(Token::TEXT_DISABLED.raw())
        );
    }

    #[test]
    fn emit_rich_text_line_supports_direct_rgba_and_dim_opacity() {
        let base = TextStyle::monospace(13.0);
        let rgba_fg = [255, 128, 32, 255];
        let rgba_bg = [24, 48, 96, 255];
        let desc = RichTextLineDesc::new(
            Rect::new(0.0, 0.0, 200.0, 20.0),
            "ok!",
            vec![
                TextSpan::new(0..2, base.clone(), rgba_fg)
                    .with_background(rgba_bg)
                    .with_dim(true),
            ],
        );
        let clustered = vec![(0u32, sample_quad(0.0))];
        let colored = desc.resolve_colored_quads(&clustered);
        assert_eq!(colored[0].color, SpanColor::Rgba(rgba_fg));
        assert!((colored[0].opacity - DIM_GLYPH_OPACITY).abs() < 1e-6);

        let decos = vec![SpanDecoration {
            rect: Rect::new(0.0, 0.0, 16.0, 18.0),
            color: SpanColor::Rgba(rgba_bg),
        }];
        let out = emit_rich_text_line(9, &desc, &colored, &decos, ControlState::default());
        let direct_flag = u32::from(unbound_gpu::data::PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
        assert_eq!(
            out.primitives[0].fill_token_or_uv,
            unbound_gpu::data::pack_rgba8(rgba_bg)
        );
        assert_ne!(out.primitives[0].prim_type_and_flags & direct_flag, 0);
        assert_eq!(
            out.primitives[1].fill_token_or_uv,
            unbound_gpu::data::pack_rgba8(rgba_fg)
        );
        assert_ne!(out.primitives[1].prim_type_and_flags & direct_flag, 0);
    }

    #[test]
    fn emit_rich_text_line_default_is_non_interactive_without_hit_region() {
        let desc = RichTextLineDesc::new(
            Rect::new(0.0, 0.0, 180.0, 20.0),
            "85% used",
            sample_spans(),
        );
        assert!(!desc.selectable);
        let out = emit_rich_text_line(42, &desc, &[], &[], ControlState::default());
        assert!(
            out.hit.is_none(),
            "default RichTextLineDesc must not emit a blocking HitRegion or I-beam cursor"
        );
    }

    #[test]
    fn emit_rich_text_line_with_selectable_emits_text_cursor_hit_region() {
        let rect = Rect::new(4.0, 8.0, 240.0, 20.0);
        let desc = RichTextLineDesc::new(rect, "let name = 42;", sample_spans())
            .with_selectable(true);
        assert!(desc.selectable);
        let out = emit_rich_text_line(43, &desc, &[], &[], ControlState::default());
        let hit = out
            .hit
            .expect("selectable RichTextLineDesc must emit a HitRegion");
        assert_eq!(hit.node, 43);
        assert_eq!(hit.layer, CONTROL_LAYER);
        assert_eq!(hit.bounds, rect);
        assert_eq!(hit.cursor, Some(CursorKind::Text));

        let toggled_off = desc.with_selectable(false);
        let out_off = emit_rich_text_line(43, &toggled_off, &[], &[], ControlState::default());
        assert!(out_off.hit.is_none());
    }
}
