
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_abi::desc::NodeFlags;
use unbound_gpu::data::{GpuPayload, PrimType, SubElement};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::WidgetOutput;
use crate::primitive::{instance, outlined, surface};
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride};

pub const CARD_ELEVATIONS: [f32; 5] = [0.0, 2.0, 6.0, 12.0, 20.0];

pub const CARD_RADIUS: f32 = 8.0;

pub const CARD_BORDER_WIDTH: f32 = 1.0;

pub const CARD_TITLE_FONT_SIZE: f32 = unbound_theme::typography::font_size::BODY;

pub const WRAP_FLAG: NodeFlags = NodeFlags::WRAP;

#[derive(Clone, Debug, PartialEq)]
pub struct CardDesc {
    pub rect: Rect,
    pub radius: f32,
    pub elevation: u8,
    pub header_height: Option<f32>,
    pub footer_height: Option<f32>,
    pub z: u16,
    pub surface_override: Option<SurfaceOverride>,
    pub style_patch: crate::style_patch::StylePatch,
}

impl Default for CardDesc {
    fn default() -> Self {
        Self::new(Rect::ZERO)
    }
}

impl CardDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            radius: CARD_RADIUS,
            elevation: 0,
            header_height: None,
            footer_height: None,
            z: 100,
            surface_override: None,
            style_patch: crate::style_patch::StylePatch::EMPTY,
        }
    }

    #[must_use]
    pub const fn with_style_patch(mut self, patch: crate::style_patch::StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn elevated(mut self, elevation: u8) -> Self {
        self.elevation = elevation.min(CARD_ELEVATIONS.len() as u8 - 1);
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub fn with_header(mut self, height: f32) -> Self {
        self.header_height = Some(height.max(0.0));
        self
    }

    #[must_use]
    pub fn with_footer(mut self, height: f32) -> Self {
        self.footer_height = Some(height.max(0.0));
        self
    }

    #[must_use]
    pub fn shadow(&self) -> f32 {
        CARD_ELEVATIONS[self.elevation.min(4) as usize]
    }

    #[must_use]
    pub fn header_rect(&self) -> Option<Rect> {
        self.header_height.map(|height| {
            Rect::new(
                self.rect.origin.x,
                self.rect.origin.y,
                self.rect.size.x,
                height.min(self.rect.size.y),
            )
        })
    }

    #[must_use]
    pub fn footer_rect(&self) -> Option<Rect> {
        self.footer_height.map(|height| {
            let height = height.min(self.rect.size.y);
            Rect::new(
                self.rect.origin.x,
                self.rect.max().y - height,
                self.rect.size.x,
                height,
            )
        })
    }

    #[must_use]
    pub fn body_rect(&self) -> Rect {
        let top = self.header_height.unwrap_or(0.0).min(self.rect.size.y);
        let bottom = self.footer_height.unwrap_or(0.0);
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y + top,
            self.rect.size.x,
            (self.rect.size.y - top - bottom).max(0.0),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardTokens {
    pub surface: Token,
    pub border: Token,
    pub header: Token,
    pub footer: Token,
    pub divider: Token,
}

impl CardTokens {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            surface: Token::CARD_BG,
            border: Token::CARD_BORDER,
            header: Token::SURFACE_RAISED,
            footer: Token::SURFACE_RAISED,
            divider: Token::DIVIDER,
        }
    }
}

#[must_use]
pub fn emit_card(desc: &CardDesc, tokens: CardTokens) -> WidgetOutput {
    emit_card_with_defaults(desc, tokens, None)
}

#[must_use]
pub fn emit_card_with_defaults(
    desc: &CardDesc,
    tokens: CardTokens,
    style_defaults: Option<&crate::style_patch::WidgetStyleDefaults>,
) -> WidgetOutput {
    let patch = crate::style_patch::resolve_patch_with_defaults(
        desc.style_patch,
        style_defaults,
        crate::style_patch::WidgetStyleKind::Card,
    );
    let tokens = CardTokens {
        surface: patch.bg.unwrap_or(tokens.surface),
        border: patch.border.unwrap_or(tokens.border),
        header: patch.bg_hover.unwrap_or(tokens.header),
        footer: patch.bg_hover.unwrap_or(tokens.footer),
        divider: patch.border_disabled.unwrap_or(tokens.divider),
    };
    let radius = patch.radius.unwrap_or(desc.radius);
    let mut chrome = SurfaceChrome::card(desc.rect, desc.z)
        .with_radius(radius)
        .with_shadow(desc.shadow())
        .with_override_opt(desc.surface_override);
    if let Some(border_width) = patch.border_width {
        chrome = chrome.with_border_width(border_width);
    }
    if tokens.surface != Token::CARD_BG {
        chrome = chrome.with_fill_token(tokens.surface);
    }
    if tokens.border != Token::CARD_BORDER {
        chrome = chrome.with_border_token(tokens.border);
    }
    let mut primitives = Vec::with_capacity(4);
    if let Some(header) = desc.header_rect() {
        primitives.push(outlined(
            header,
            radius,
            tokens.header,
            Token::NONE,
            0.0,
            0.0,
            desc.z,
        ));
        primitives.push(hairline(
            Rect::new(header.origin.x, header.max().y - 1.0, header.size.x, 1.0),
            tokens.divider,
            desc.z,
        ));
    }
    if let Some(footer) = desc.footer_rect() {
        primitives.push(outlined(
            footer,
            radius,
            tokens.footer,
            Token::NONE,
            0.0,
            0.0,
            desc.z,
        ));
        primitives.push(hairline(
            Rect::new(footer.origin.x, footer.origin.y, footer.size.x, 1.0),
            tokens.divider,
            desc.z,
        ));
    }
    WidgetOutput {
        primitives,
        payloads: Vec::<GpuPayload>::new(),
        hit: None,
        a11y: Some(A11yNode::new(Role::Group, "Card", desc.rect)),
        focusable: false,
        ..Default::default()
    }
    .with_surface(chrome)
}

#[must_use]
pub fn emit_border(desc: &CardDesc, surface: Token, border: Token) -> WidgetOutput {
    WidgetOutput {
        primitives: vec![outlined(
            desc.rect,
            desc.radius,
            surface,
            border,
            CARD_BORDER_WIDTH,
            desc.shadow(),
            desc.z,
        )],
        payloads: Vec::new(),
        hit: None,
        a11y: Some(A11yNode::new(Role::Group, "Border", desc.rect)),
        focusable: false,
        ..Default::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WrapDesc {
    pub rect: Rect,
    pub gap_x: f32,
    pub gap_y: f32,
    pub line_height: f32,
    pub flags: NodeFlags,
}

impl WrapDesc {
    #[must_use]
    pub fn new(rect: Rect, line_height: f32) -> Self {
        Self {
            rect,
            gap_x: 8.0,
            gap_y: 8.0,
            line_height: line_height.max(1.0),
            flags: WRAP_FLAG,
        }
    }

    #[must_use]
    pub fn with_gaps(mut self, x: f32, y: f32) -> Self {
        self.gap_x = x.max(0.0);
        self.gap_y = y.max(0.0);
        self
    }

    #[must_use]
    pub fn layout(&self, sizes: &[Vec2]) -> Vec<Rect> {
        let mut out = Vec::with_capacity(sizes.len());
        let mut x = self.rect.origin.x;
        let mut y = self.rect.origin.y;
        let mut line_height = self.line_height;
        for size in sizes {
            if x > self.rect.origin.x && x + size.x > self.rect.max().x {
                x = self.rect.origin.x;
                y += line_height + self.gap_y;
                line_height = self.line_height;
            }
            out.push(Rect::new(x, y, size.x, size.y.max(self.line_height)));
            x += size.x + self.gap_x;
            line_height = line_height.max(size.y);
        }
        out
    }

    #[must_use]
    pub fn line_count(&self, sizes: &[Vec2]) -> usize {
        let mut lines = usize::from(!sizes.is_empty());
        let mut x = 0.0;
        for size in sizes {
            if x > 0.0 && x + size.x > self.rect.size.x {
                lines += 1;
                x = 0.0;
            }
            x += size.x + self.gap_x;
        }
        lines
    }

    #[must_use]
    pub fn content_height(&self, sizes: &[Vec2]) -> f32 {
        let lines = self.line_count(sizes);
        if lines == 0 {
            0.0
        } else {
            lines as f32 * self.line_height + (lines - 1) as f32 * self.gap_y
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StackDesc {
    pub rect: Rect,
    pub z: u16,
    pub z_step: u16,
}

impl StackDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            z: 100,
            z_step: 1,
        }
    }

    #[must_use]
    pub fn layer_rect(&self, _index: usize) -> Rect {
        self.rect
    }

    #[must_use]
    pub fn layer_z(&self, index: usize) -> u16 {
        self.z.saturating_add(
            self.z_step
                .saturating_mul(index.min(u16::MAX as usize) as u16),
        )
    }

    #[must_use]
    pub fn layout(&self, count: usize) -> Vec<Rect> {
        (0..count).map(|index| self.layer_rect(index)).collect()
    }
}

#[must_use]
pub fn emit_stack(desc: &StackDesc, fill: Token) -> WidgetOutput {
    WidgetOutput {
        primitives: if fill == Token::NONE {
            Vec::new()
        } else {
            vec![surface(desc.rect, 0.0, fill, desc.z)]
        },
        payloads: Vec::new(),
        hit: None,
        a11y: Some(A11yNode::new(Role::Group, "Stack", desc.rect)),
        focusable: false,
        ..Default::default()
    }
}

fn hairline(rect: Rect, color: Token, z: u16) -> unbound_gpu::data::GpuPrimitiveInstance {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_without_bands_fills_with_its_body() {
        let desc = CardDesc::new(Rect::new(0.0, 0.0, 300.0, 200.0));
        assert_eq!(desc.body_rect(), desc.rect);
        assert!(desc.header_rect().is_none());
        assert!(desc.footer_rect().is_none());
    }

    #[test]
    fn the_body_sits_between_the_bands() {
        let desc = CardDesc::new(Rect::new(0.0, 0.0, 300.0, 200.0))
            .with_header(40.0)
            .with_footer(30.0);
        assert_eq!(desc.header_rect().expect("header").size.y, 40.0);
        assert_eq!(desc.footer_rect().expect("footer").origin.y, 170.0);
        let body = desc.body_rect();
        assert_eq!(body.origin.y, 40.0);
        assert_eq!(body.size.y, 130.0);
    }

    #[test]
    fn elevation_maps_to_shadow_blur() {
        let desc = CardDesc::new(Rect::new(0.0, 0.0, 10.0, 10.0)).elevated(2);
        assert_eq!(desc.shadow(), CARD_ELEVATIONS[2]);
        assert_eq!(desc.clone().elevated(9).shadow(), CARD_ELEVATIONS[4]);
    }

    #[test]
    fn a_card_emits_its_bands_and_separators() {
        let desc = CardDesc::new(Rect::new(0.0, 0.0, 300.0, 200.0))
            .with_header(40.0)
            .with_footer(30.0);
        let output = emit_card(&desc, CardTokens::standard());
        assert_eq!(output.surfaces.len(), 1);
        assert_eq!(output.primitives.len(), 4);
        assert!(output.hit.is_none());

        let mut collector = crate::SceneCollector::new(0);
        collector.set_surface_context(crate::SurfaceContext {
            theme: unbound_theme::ThemeKind::Dark,
            style: crate::SurfaceStyle::Solid,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
            supports_backdrop: true,
            ..crate::SurfaceContext::default()
        });
        collector.push(1, output);
        assert_eq!(collector.primitives.len(), 5);
        assert!(collector.backdrops.is_empty());
    }

    #[test]
    fn wrap_breaks_a_row_at_the_right_edge() {
        let desc = WrapDesc::new(Rect::new(0.0, 0.0, 100.0, 40.0), 20.0);
        let rects = desc.layout(&[
            Vec2::new(40.0, 20.0),
            Vec2::new(40.0, 20.0),
            Vec2::new(40.0, 20.0),
        ]);
        assert_eq!(rects[0].origin, Vec2::new(0.0, 0.0));
        assert_eq!(rects[1].origin, Vec2::new(48.0, 0.0));
        assert_eq!(rects[2].origin, Vec2::new(0.0, 28.0));
        assert_eq!(desc.line_count(&[Vec2::new(40.0, 20.0); 3]), 2);
        assert_eq!(desc.content_height(&[Vec2::new(40.0, 20.0); 3]), 48.0);
    }

    #[test]
    fn an_oversized_item_gets_its_own_line() {
        let desc = WrapDesc::new(Rect::new(0.0, 0.0, 100.0, 40.0), 20.0);
        let rects = desc.layout(&[Vec2::new(200.0, 20.0), Vec2::new(30.0, 20.0)]);
        assert_eq!(rects[0].origin, Vec2::new(0.0, 0.0));
        assert_eq!(rects[1].origin, Vec2::new(0.0, 28.0));
    }

    #[test]
    fn wrap_carries_the_layout_flag() {
        let desc = WrapDesc::new(Rect::new(0.0, 0.0, 100.0, 40.0), 20.0);
        assert_eq!(desc.flags, NodeFlags::WRAP);
    }

    #[test]
    fn a_stack_shares_one_rectangle_and_raises_each_layer() {
        let desc = StackDesc::new(Rect::new(0.0, 0.0, 100.0, 100.0));
        let rects = desc.layout(3);
        assert_eq!(rects.len(), 3);
        assert!(rects.iter().all(|rect| *rect == desc.rect));
        assert_eq!(desc.layer_z(0), 100);
        assert_eq!(desc.layer_z(1), 101);
        assert_eq!(desc.layer_z(2), 102);
    }

    #[test]
    fn an_empty_stack_paints_nothing() {
        let desc = StackDesc::new(Rect::new(0.0, 0.0, 100.0, 100.0));
        let output = emit_stack(&desc, Token::NONE);
        assert!(output.primitives.is_empty());
    }
}
