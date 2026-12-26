
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags, PrimType, SubElement};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::{snap_screen, Token};

use crate::primitive::{glyphs, instance};
use crate::WidgetOutput;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DividerOrientation {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DividerDesc {
    pub rect: Rect,
    pub orientation: DividerOrientation,
    pub label: Option<String>,
    pub inset: f32,
    pub label_gap: f32,
    pub thickness: f32,
    pub rule_token: Option<Token>,
    pub no_aa: bool,
    pub z: u16,
}

impl DividerDesc {
    #[must_use]
    pub fn horizontal(rect: Rect) -> Self {
        Self {
            rect,
            orientation: DividerOrientation::Horizontal,
            label: None,
            inset: 0.0,
            label_gap: 12.0,
            thickness: 1.0,
            rule_token: None,
            no_aa: false,
            z: 300,
        }
    }

    #[must_use]
    pub fn settings_card_rule() -> Self {
        Self::horizontal(Rect::ZERO)
            .with_rule_token(Token::SETTINGS_CARD_DIVIDER)
            .with_no_aa(true)
    }

    #[must_use]
    pub const fn with_rule_token(mut self, token: Token) -> Self {
        self.rule_token = Some(token);
        self
    }

    #[must_use]
    pub const fn with_no_aa(mut self, no_aa: bool) -> Self {
        self.no_aa = no_aa;
        self
    }

    #[must_use]
    pub fn vertical(rect: Rect) -> Self {
        Self {
            orientation: DividerOrientation::Vertical,
            ..Self::horizontal(rect)
        }
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn with_inset(mut self, inset: f32) -> Self {
        self.inset = inset.max(0.0);
        self
    }

    #[must_use]
    pub fn rule_rect(&self) -> Rect {
        let thickness = self.thickness.max(1.0);
        match self.orientation {
            DividerOrientation::Horizontal => {
                let y = snap_screen(self.rect.origin.y + (self.rect.size.y - thickness) * 0.5);
                Rect::new(
                    snap_screen(self.rect.origin.x + self.inset),
                    y,
                    (self.rect.size.x - self.inset * 2.0).max(0.0),
                    snap_screen(thickness),
                )
            }
            DividerOrientation::Vertical => {
                let x = snap_screen(self.rect.origin.x + (self.rect.size.x - thickness) * 0.5);
                Rect::new(
                    x,
                    snap_screen(self.rect.origin.y + self.inset),
                    snap_screen(thickness),
                    (self.rect.size.y - self.inset * 2.0).max(0.0),
                )
            }
        }
    }

    #[must_use]
    pub fn labelled_segments(&self, label_width: f32) -> Option<(Rect, Rect, Rect)> {
        let rule = self.rule_rect();
        if label_width <= 0.0 {
            return None;
        }
        let horizontal = self.orientation == DividerOrientation::Horizontal;
        let span = if horizontal { rule.size.x } else { rule.size.y };
        if label_width + self.label_gap * 2.0 >= span {
            return None;
        }
        let start = if horizontal {
            rule.origin.x
        } else {
            rule.origin.y
        };
        let leading = (span - label_width) * 0.5 - self.label_gap;
        let trailing = span - leading - label_width - self.label_gap * 2.0;
        if horizontal {
            let band = Rect::new(
                rule.origin.x,
                rule.origin.y - self.rect.size.y * 0.25,
                label_width.max(1.0),
                (self.rect.size.y * 0.5).max(rule.size.y),
            );
            let first = Rect::new(start, rule.origin.y, leading.max(0.0), rule.size.y);
            let second = Rect::new(
                start + leading + self.label_gap * 2.0 + label_width,
                rule.origin.y,
                trailing.max(0.0),
                rule.size.y,
            );
            Some((first, second, band))
        } else {
            let band = Rect::new(
                rule.origin.x - self.rect.size.x * 0.25,
                rule.origin.y,
                (self.rect.size.x * 0.5).max(rule.size.x),
                label_width.max(1.0),
            );
            let first = Rect::new(rule.origin.x, rule.origin.y, rule.size.x, leading.max(0.0));
            let second = Rect::new(
                rule.origin.x,
                rule.origin.y + leading + self.label_gap * 2.0 + label_width,
                rule.size.x,
                trailing.max(0.0),
            );
            Some((first, second, band))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DividerTokens {
    pub rule: Token,
    pub label: Token,
}

impl DividerTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            rule: Token::DIVIDER,
            label: Token::TEXT_SECONDARY,
        }
    }
}

#[must_use]
pub fn emit_divider(
    desc: &DividerDesc,
    label: &[GlyphQuad],
    label_width: f32,
    tokens: DividerTokens,
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3 + label.len());
    let mut payloads = Vec::with_capacity(label.len());

    let rule_color = desc.rule_token.unwrap_or(tokens.rule);
    match desc.labelled_segments(label_width) {
        Some((first, second, _band)) => {
            primitives.push(line(first, rule_color, desc.z, desc.no_aa));
            primitives.push(line(second, rule_color, desc.z, desc.no_aa));
            glyphs(label, tokens.label, desc.z, &mut primitives, &mut payloads);
        }
        None => primitives.push(line(desc.rule_rect(), rule_color, desc.z, desc.no_aa)),
    }

    let a11y = desc
        .label
        .as_ref()
        .map(|text| A11yNode::new(Role::GenericContainer, text.clone(), desc.rect));

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y,
        focusable: false,
        ..Default::default()
    }
}

fn line(rect: Rect, color: Token, z: u16, no_aa: bool) -> GpuPrimitiveInstance {
    let mut prim = instance(
        rect,
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        z,
    );
    if no_aa {
        prim.prim_type_and_flags |= u32::from(PrimFlags::NO_AA.bits()) << 16;
    }
    prim
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_horizontal_rule_sits_on_the_pixel_grid() {
        let desc = DividerDesc::horizontal(Rect::new(10.4, 20.6, 200.0, 8.0));
        let rule = desc.rule_rect();
        assert_eq!(rule.origin.y, rule.origin.y.round());
        assert_eq!(rule.size.y, 1.0);
        assert_eq!(rule.origin.x, 10.0);
        assert_eq!(rule.size.x, 200.0);
    }

    #[test]
    fn the_inset_shortens_both_ends() {
        let desc = DividerDesc::horizontal(Rect::new(0.0, 0.0, 100.0, 8.0)).with_inset(12.0);
        let rule = desc.rule_rect();
        assert_eq!(rule.origin.x, 12.0);
        assert_eq!(rule.size.x, 76.0);
    }

    #[test]
    fn a_vertical_rule_is_one_pixel_wide() {
        let desc = DividerDesc::vertical(Rect::new(0.0, 0.0, 8.0, 100.0));
        let rule = desc.rule_rect();
        assert_eq!(rule.size.x, 1.0);
        assert_eq!(rule.size.y, 100.0);
    }

    #[test]
    fn a_label_splits_the_rule_into_two_segments() {
        let desc = DividerDesc::horizontal(Rect::new(0.0, 0.0, 300.0, 20.0)).with_label("OR");
        let (first, second, band) = desc.labelled_segments(24.0).expect("room for the label");
        assert!(first.size.x > 0.0);
        assert!(second.size.x > 0.0);
        assert_eq!(band.size.x, 24.0);
        assert_eq!(band.size.y, 10.0);
        assert!(first.max().x < second.origin.x);
    }

    #[test]
    fn a_label_that_does_not_fit_leaves_the_rule_whole() {
        let desc = DividerDesc::horizontal(Rect::new(0.0, 0.0, 20.0, 20.0)).with_label("OR");
        assert!(desc.labelled_segments(200.0).is_none());
    }

    #[test]
    fn the_divider_is_decorative_and_takes_no_input() {
        let desc = DividerDesc::horizontal(Rect::new(0.0, 0.0, 300.0, 8.0));
        let output = emit_divider(&desc, &[], 0.0, DividerTokens::standard());
        assert!(output.hit.is_none());
        assert!(output.a11y.is_none());
        assert!(!output.focusable);
        assert_eq!(output.primitives.len(), 1);
    }

    #[test]
    fn a_labelled_divider_exposes_its_text() {
        let desc = DividerDesc::horizontal(Rect::new(0.0, 0.0, 300.0, 20.0)).with_label("OR");
        let output = emit_divider(&desc, &[], 24.0, DividerTokens::standard());
        let a11y = output.a11y.expect("a label is reachable");
        assert_eq!(a11y.label, "OR");
        assert_eq!(output.primitives.len(), 2);
    }

    #[test]
    fn the_rule_uses_the_divider_token() {
        let desc = DividerDesc::horizontal(Rect::new(0.0, 0.0, 300.0, 8.0));
        let tokens = DividerTokens::standard();
        let output = emit_divider(&desc, &[], 0.0, tokens);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            tokens.rule.raw() as u32
        );
        assert_eq!(output.primitives[0].prim_type(), PrimType::Line);
        assert_eq!(
            ((output.primitives[0].prim_type_and_flags >> 16) as u16) & PrimFlags::NO_AA.bits(),
            0,
            "generic DividerDesc::rule must keep default AA behavior"
        );
    }

    #[test]
    fn settings_card_rule_uses_settings_card_divider_token_with_no_aa() {
        let mut desc = DividerDesc::settings_card_rule();
        desc.rect = Rect::new(0.0, 0.0, 300.0, 1.0);
        let output = emit_divider(&desc, &[], 0.0, DividerTokens::standard());
        assert_eq!(output.primitives.len(), 1);
        let prim = output.primitives[0];
        assert_eq!(prim.prim_type(), PrimType::Line);
        assert_eq!(
            prim.fill_token_or_uv,
            u32::from(Token::SETTINGS_CARD_DIVIDER.raw())
        );
        assert_ne!(
            ((prim.prim_type_and_flags >> 16) as u16) & PrimFlags::NO_AA.bits(),
            0,
            "settings card divider must carry PrimFlags::NO_AA"
        );
    }
}
