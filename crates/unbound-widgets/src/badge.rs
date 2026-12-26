
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

pub const BADGE_FONT_SIZE: f32 = 11.0;

pub const BADGE_PADDING: (f32, f32, f32, f32) = (4.0, 0.0, 4.0, 2.0);

pub const BADGE_MAX_HEIGHT: f32 = 16.0;

pub const BADGE_SUBTLE_RECT_RADIUS: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeVariant {
    #[default]
    Neutral,
    Primary,
    Success,
    Warning,
    Error,
}

impl BadgeVariant {
    #[must_use]
    pub fn fill(self) -> Token {
        match self {
            Self::Neutral => Token::SURFACE_SUNKEN,
            Self::Primary => Token::ACCENT,
            Self::Success => Token::SUCCESS_SOFT,
            Self::Warning => Token::WARNING_SOFT,
            Self::Error => Token::ERROR_SOFT,
        }
    }

    #[must_use]
    pub fn text(self) -> Token {
        match self {
            Self::Neutral => Token::TEXT_SECONDARY,
            Self::Primary => Token::ON_ACCENT,
            Self::Success => Token::SUCCESS,
            Self::Warning => Token::WARNING,
            Self::Error => Token::ERROR,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BadgeDesc {
    pub rect: Rect,
    pub text: String,
    pub variant: BadgeVariant,
    pub dot: bool,
    pub radius: f32,
    pub border: Token,
    pub z: u16,
}

impl BadgeDesc {
    #[must_use]
    pub fn new(rect: Rect, text: impl Into<String>) -> Self {
        Self {
            rect,
            text: text.into(),
            variant: BadgeVariant::Neutral,
            dot: false,
            radius: rect.size.y * 0.5,
            border: Token::NONE,
            z: 560,
        }
    }

    #[must_use]
    pub fn tag(text: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, text).subtle_rect()
    }

    #[must_use]
    pub fn subtle_rect(mut self) -> Self {
        self.variant = BadgeVariant::Neutral;
        self.radius = BADGE_SUBTLE_RECT_RADIUS;
        self.border = Token::CONTROL_STROKE_SUBTLE;
        self
    }

    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.0);
        self
    }

    #[must_use]
    pub fn with_border(mut self, border: Token) -> Self {
        self.border = border;
        self
    }

    #[must_use]
    pub fn variant(mut self, variant: BadgeVariant) -> Self {
        self.variant = variant;
        self
    }

    #[must_use]
    pub fn with_dot(mut self) -> Self {
        self.dot = true;
        self
    }

    #[must_use]
    pub fn status_dot(rect: Rect, variant: BadgeVariant) -> Self {
        Self {
            rect,
            text: String::new(),
            variant,
            dot: true,
            radius: rect.size.x.min(rect.size.y) * 0.5,
            border: Token::NONE,
            z: 560,
        }
    }

    #[must_use]
    pub fn dot_rect(&self) -> Option<Rect> {
        if !self.dot {
            return None;
        }
        let size = (self.rect.size.y * 0.4).min(BADGE_MAX_HEIGHT * 0.5);
        Some(Rect::new(
            self.rect.origin.x + 6.0,
            self.rect.origin.y + (self.rect.size.y - size) * 0.5,
            size,
            size,
        ))
    }
}

#[must_use]
pub fn emit_badge(desc: &BadgeDesc, badge_glyphs: &[GlyphQuad]) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(2 + badge_glyphs.len());
    let mut payloads = Vec::with_capacity(badge_glyphs.len());
    let mut bg = if desc.border == Token::NONE {
        surface(desc.rect, desc.radius, desc.variant.fill(), desc.z)
    } else {
        outlined(
            desc.rect,
            desc.radius,
            desc.variant.fill(),
            desc.border,
            1.0,
            0.0,
            desc.z,
        )
    };
    if desc.rect.size.y > 0.0 && desc.radius >= desc.rect.size.y * 0.49 {
        bg = bg.with_corner_exempt();
    }
    primitives.push(bg);
    if let Some(dot) = desc.dot_rect() {
        primitives.push(
            surface(dot, dot.size.x * 0.5, desc.variant.text(), desc.z + 1).with_corner_exempt(),
        );
    }
    glyphs(
        badge_glyphs,
        desc.variant.text(),
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(A11yNode::new(Role::Label, desc.text.clone(), desc.rect)),
        focusable: false,
        ..Default::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChipDesc {
    pub rect: Rect,
    pub text: String,
    pub selected: bool,
    pub closable: bool,
    pub disabled: bool,
    pub z: u16,
}

impl ChipDesc {
    #[must_use]
    pub fn new(rect: Rect, text: impl Into<String>) -> Self {
        Self {
            rect,
            text: text.into(),
            selected: false,
            closable: false,
            disabled: false,
            z: 558,
        }
    }

    #[must_use]
    pub fn selected(mut self) -> Self {
        self.selected = true;
        self
    }

    #[must_use]
    pub fn closable(mut self) -> Self {
        self.closable = true;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn close_rect(&self) -> Option<Rect> {
        if !self.closable {
            return None;
        }
        let size = (self.rect.size.y * 0.36).min(12.0);
        Some(Rect::new(
            self.rect.max().x - size - 6.0,
            self.rect.origin.y + (self.rect.size.y - size) * 0.5,
            size,
            size,
        ))
    }

    #[must_use]
    pub fn body_rect(&self) -> Rect {
        match self.close_rect() {
            Some(close) => Rect::new(
                self.rect.origin.x,
                self.rect.origin.y,
                (close.origin.x - self.rect.origin.x - 2.0).max(0.0),
                self.rect.size.y,
            ),
            None => self.rect,
        }
    }
}

#[must_use]
pub fn emit_chip(
    node: u64,
    desc: &ChipDesc,
    control: ControlState,
    chip_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let radius = desc.rect.size.y * 0.5;
    let disabled = control.disabled || desc.disabled;
    let fill = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if desc.selected {
        Token::PRIMARY_SOFT
    } else if control.phase == crate::PointerPhase::Hovered {
        Token::CONTROL_HOVER
    } else {
        Token::SURFACE_SUNKEN
    };
    let border = if desc.selected {
        Token::PRIMARY
    } else if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::OUTLINE
    };
    let text = if disabled {
        Token::ON_DISABLED
    } else if desc.selected {
        Token::PRIMARY
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(3 + chip_glyphs.len());
    let mut payloads = Vec::with_capacity(chip_glyphs.len());
    primitives
        .push(outlined(desc.rect, radius, fill, border, 1.0, 0.0, desc.z).with_corner_exempt());
    if let Some(close) = desc.close_rect() {
        let inset = 3.2;
        let x0 = close.origin.x + inset;
        let y0 = close.origin.y + inset;
        let x1 = (close.max().x - inset).max(x0 + 1.0);
        let y1 = (close.max().y - inset).max(y0 + 1.0);
        crate::primitive::curve_stroke(
            [x0, y0],
            [x1, y1],
            1.4,
            text,
            desc.z + 1,
            &mut primitives,
            &mut payloads,
        );
        crate::primitive::curve_stroke(
            [x1, y0],
            [x0, y1],
            1.4,
            text,
            desc.z + 1,
            &mut primitives,
            &mut payloads,
        );
    }
    glyphs(
        chip_glyphs,
        text,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual =
        (control.focus_visible).then(|| crate::FocusVisualSpec::standard(desc.rect, radius));

    let mut a11y = A11yNode::new(Role::Button, desc.text.clone(), desc.rect).clickable();
    a11y.selected = desc.selected;
    a11y.disabled = disabled;
    a11y.description = if desc.closable {
        "Press Delete to remove".to_owned()
    } else {
        String::new()
    };

    WidgetOutput {
        primitives,
        payloads,
        hit: Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.body_rect())
                .with_shape(Shape::Rounded {
                    radii: [radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(if disabled {
                    CursorKind::NotAllowed
                } else {
                    CursorKind::Pointer
                }),
        ),
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn badge() -> BadgeDesc {
        BadgeDesc::new(Rect::new(0.0, 0.0, 60.0, 20.0), "New")
    }

    #[test]
    fn variants_have_distinct_fills_and_text() {
        let variants = [
            BadgeVariant::Neutral,
            BadgeVariant::Primary,
            BadgeVariant::Success,
            BadgeVariant::Warning,
            BadgeVariant::Error,
        ];
        let fills: Vec<Token> = variants.iter().map(|variant| variant.fill()).collect();
        let texts: Vec<Token> = variants.iter().map(|variant| variant.text()).collect();
        for (index, fill) in fills.iter().enumerate() {
            assert!(!fills[..index].contains(fill));
        }
        for (index, text) in texts.iter().enumerate() {
            assert!(!texts[..index].contains(text));
        }
    }

    #[test]
    fn a_pill_is_fully_rounded() {
        let badge = badge();
        assert_eq!(badge.radius, 10.0);
        assert!(badge.dot_rect().is_none());
    }

    #[test]
    fn a_dot_badge_places_the_dot_inside() {
        let badge = badge().with_dot();
        let dot = badge.dot_rect().expect("dot");
        assert!(badge.rect.contains_rect(&dot));
        assert_eq!(dot.size.x, dot.size.y);
    }

    #[test]
    fn the_badge_emitter_is_a_label() {
        let output = emit_badge(&badge(), &[]);
        assert_eq!(output.a11y.expect("label").role, Role::Label);
        assert_eq!(output.primitives.len(), 1);
        assert!(output.hit.is_none());
    }

    #[test]
    fn tag_and_subtle_rect_use_4px_radius_neutral_fill_and_subtle_border() {
        let tag = BadgeDesc::tag("Beta");
        assert_eq!(tag.variant, BadgeVariant::Neutral);
        assert_eq!(tag.radius, BADGE_SUBTLE_RECT_RADIUS);
        assert_eq!(tag.border, Token::CONTROL_STROKE_SUBTLE);

        let rect_badge = BadgeDesc::new(Rect::new(0.0, 0.0, 48.0, 16.0), "Tag").subtle_rect();
        assert_eq!(rect_badge.variant, BadgeVariant::Neutral);
        assert_eq!(rect_badge.radius, 4.0);
        assert_eq!(rect_badge.border, Token::CONTROL_STROKE_SUBTLE);

        let output = emit_badge(&rect_badge, &[]);
        assert_eq!(output.primitives.len(), 1);
        let bg = output.primitives[0];
        assert_eq!(bg.fill_token_or_uv, u32::from(Token::SURFACE_SUNKEN.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(Token::CONTROL_STROKE_SUBTLE.raw())
        );
        assert_eq!(bg.border_width, unbound_math::f16::f32_to_f16(1.0));
        assert!(!bg.is_corner_exempt());
    }

    #[test]
    fn declarative_badge_intrinsic_size_aligns_with_winui_16px_compact_spec() {
        use crate::UiWidget;

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = crate::TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let compact = BadgeDesc::label("3");
        let compact_size = compact.intrinsic_size(&mut text_ctx);
        assert_eq!(compact_size.y, BADGE_MAX_HEIGHT);
        assert!(compact_size.x >= BADGE_MAX_HEIGHT);

        let tag = BadgeDesc::tag("Beta");
        let tag_size = tag.intrinsic_size(&mut text_ctx);
        assert_eq!(tag_size.y, BADGE_MAX_HEIGHT);
        let laid_out = tag.emit_laid_out(
            7,
            Rect::new(0.0, 0.0, tag_size.x, tag_size.y),
            ControlState::default(),
            &(),
            &mut text_ctx,
        );
        assert!(!laid_out.primitives.is_empty());
        assert_eq!(
            laid_out.primitives[0].border_token_or_tex,
            u32::from(Token::CONTROL_STROKE_SUBTLE.raw())
        );
        assert!(!laid_out.primitives[0].is_corner_exempt());
    }

    #[test]
    fn a_chip_without_a_close_uses_the_whole_rect() {
        let chip = ChipDesc::new(Rect::new(0.0, 0.0, 80.0, 24.0), "PNG");
        assert!(chip.close_rect().is_none());
        assert_eq!(chip.body_rect(), chip.rect);
    }

    #[test]
    fn a_closable_chip_reserves_room_for_the_close() {
        let chip = ChipDesc::new(Rect::new(0.0, 0.0, 80.0, 24.0), "PNG").closable();
        let close = chip.close_rect().expect("close");
        assert!(chip.rect.contains_rect(&close));
        assert!(chip.body_rect().max().x <= close.origin.x);
    }

    #[test]
    fn a_selected_chip_exposes_selected_and_primary_colours() {
        let chip = ChipDesc::new(Rect::new(0.0, 0.0, 80.0, 24.0), "PNG").selected();
        let output = emit_chip(3, &chip, ControlState::default(), &[]);
        let a11y = output.a11y.expect("button");
        assert_eq!(a11y.role, Role::Button);
        assert!(a11y.selected);
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Pointer))
        );
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            u32::from(Token::PRIMARY_SOFT.raw())
        );
    }

    #[test]
    fn a_disabled_chip_refuses_the_pointer() {
        let chip = ChipDesc::new(Rect::new(0.0, 0.0, 80.0, 24.0), "PNG").disabled(true);
        let output = emit_chip(3, &chip, ControlState::default(), &[]);
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::NotAllowed))
        );
        assert!(!output.focusable);
    }

    #[test]
    fn stable_shape_across_states() {
        let chip = ChipDesc::new(Rect::new(0.0, 0.0, 80.0, 24.0), "PNG").closable();
        let mut counts = Vec::new();
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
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
                        let output = emit_chip(3, &chip, control, &[]);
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
