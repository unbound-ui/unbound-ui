use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_workspace::DockEdge;

use crate::overlay::{ACRYLIC_OVERLAY_RADIUS, ACRYLIC_OVERLAY_SHADOW};
use crate::primitive::{glyphs, surface};
use crate::surface_chrome::SurfaceChrome;
use crate::{AlignX, AlignY, TextCtx, WidgetOutput};

pub const DRAG_PROXY_DEFAULT_HEIGHT: f32 = 56.0;

const DRAG_PROXY_TITLE_FONT_SIZE: f32 = 12.5;

const DRAG_PROXY_BADGE_FONT_SIZE: f32 = 10.5;

const DRAG_PROXY_HINT_FONT_SIZE: f32 = 11.0;

const DRAG_PROXY_PAD_Y: f32 = 6.0;

const DRAG_PROXY_MIN_PAD_Y: f32 = 3.0;

const DRAG_PROXY_ROW_GAP: f32 = 3.0;

const DRAG_PROXY_CJK_LINE_RATIO: f32 = 1.5;

const DRAG_PROXY_CJK_LINE_EXTRA: f32 = 2.0;

pub const REORDER_INDICATOR_WIDTH: f32 = 2.0;

pub const TAB_BAR_MAGNET_MARGIN_PX: f32 = 8.0;

pub const ROOT_EDGE_BAND_PX: f32 = 24.0;

pub const ALLOWED_FILL_ALPHA: f32 = 0.22;

pub const BLOCKED_FILL_ALPHA: f32 = 0.14;

pub const NEST_FILL_ALPHA: f32 = 0.22;

pub const PREVIEW_BORDER_WIDTH: f32 = 1.0;

pub const HINT_PILL_MAX_WIDTH: f32 = 220.0;

pub const HINT_PILL_HEIGHT: f32 = 26.0;

pub const HINT_PILL_OFFSET: Vec2 = Vec2::new(14.0, 18.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockDropKind {
    Edge(DockEdge),
    RootEdge(DockEdge),
    Center,
    Reorder { insert_index: usize, line_x: f32 },
    Nest,
    TearOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockDropSemantic {
    Allowed,
    Blocked,
    NestArmed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockOverlayTokens {
    pub allowed_fill: Token,
    pub allowed_border: Token,
    pub allowed_alpha: f32,
    pub blocked_fill: Token,
    pub blocked_border: Token,
    pub blocked_alpha: f32,
    pub nest_fill: Option<Token>,
    pub nest_border: Option<Token>,
    pub nest_alpha: f32,
    pub reorder_line: Token,
    pub pill_bg: Token,
    pub pill_border: Token,
    pub pill_text: Token,
    pub proxy_bg: Token,
    pub proxy_border: Token,
    pub proxy_accent: Token,
}

impl Default for DockOverlayTokens {
    fn default() -> Self {
        Self::standard()
    }
}

impl DockOverlayTokens {
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            allowed_fill: Token::PRIMARY,
            allowed_border: Token::PRIMARY,
            allowed_alpha: ALLOWED_FILL_ALPHA,
            blocked_fill: Token::ON_SURFACE_MUTED,
            blocked_border: Token::OUTLINE,
            blocked_alpha: BLOCKED_FILL_ALPHA,
            nest_fill: None,
            nest_border: None,
            nest_alpha: NEST_FILL_ALPHA,
            reorder_line: Token::PRIMARY,
            pill_bg: Token::CARD_BG,
            pill_border: Token::CARD_BORDER,
            pill_text: Token::TEXT_PRIMARY,
            proxy_bg: Token::CARD_BG,
            proxy_border: Token::CARD_BORDER,
            proxy_accent: Token::PRIMARY,
        }
    }

    #[must_use]
    pub const fn with_nest_accent(mut self, fill: Token, border: Token) -> Self {
        self.nest_fill = Some(fill);
        self.nest_border = Some(border);
        self
    }

    #[must_use]
    pub fn resolve_semantic(&self, semantic: DockDropSemantic) -> (Token, Token, f32) {
        match semantic {
            DockDropSemantic::Allowed => (
                self.allowed_fill,
                self.allowed_border,
                self.allowed_alpha.clamp(0.0, 1.0),
            ),
            DockDropSemantic::Blocked => (
                self.blocked_fill,
                self.blocked_border,
                self.blocked_alpha.clamp(0.12, 0.16),
            ),
            DockDropSemantic::NestArmed => (
                self.nest_fill.unwrap_or(self.allowed_fill),
                self.nest_border.unwrap_or(self.allowed_border),
                self.nest_alpha.clamp(0.0, 1.0),
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DockDragProxy {
    pub title: String,
    pub badge: Option<String>,
    pub pointer: Vec2,
    pub size: Vec2,
    pub detached: bool,
    pub semantic: DockDropSemantic,
    pub hint: String,
}

impl DockDragProxy {
    #[must_use]
    pub fn new(title: impl Into<String>, pointer: Vec2) -> Self {
        Self {
            title: title.into(),
            badge: None,
            pointer,
            size: Vec2::new(196.0, DRAG_PROXY_DEFAULT_HEIGHT),
            detached: false,
            semantic: DockDropSemantic::Allowed,
            hint: "Drop Here".to_owned(),
        }
    }

    #[must_use]
    pub fn effective_hint(&self) -> &str {
        let trimmed = self.hint.trim();
        if !trimmed.is_empty() {
            return trimmed;
        }
        if self.detached {
            "Drop Outside"
        } else {
            match self.semantic {
                DockDropSemantic::Allowed => "Drop Here",
                DockDropSemantic::Blocked => "Cannot Drop Here",
                DockDropSemantic::NestArmed => "Drop Into Target",
            }
        }
    }

    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    #[must_use]
    pub fn with_size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }

    #[must_use]
    pub fn with_detached(mut self, detached: bool) -> Self {
        self.detached = detached;
        self
    }

    #[must_use]
    pub fn with_semantic(mut self, semantic: DockDropSemantic) -> Self {
        self.semantic = semantic;
        self
    }

    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
}

#[must_use]
pub fn clamp_rect_to_bounds(rect: Rect, bounds: Rect) -> Option<Rect> {
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 || bounds.size.x <= 0.0 || bounds.size.y <= 0.0 {
        return None;
    }
    let x0 = rect.origin.x.max(bounds.origin.x);
    let y0 = rect.origin.y.max(bounds.origin.y);
    let x1 = rect.max().x.min(bounds.max().x);
    let y1 = rect.max().y.min(bounds.max().y);
    let w = x1 - x0;
    let h = y1 - y0;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    Some(Rect::new(x0, y0, w, h))
}

#[must_use]
pub fn layout_hint_pill(pointer: Vec2, desired_width: f32, overlay_bounds: Rect) -> Option<Rect> {
    if overlay_bounds.size.x <= 0.0 || overlay_bounds.size.y <= 0.0 {
        return None;
    }
    let max_w = (overlay_bounds.size.x - 8.0).clamp(0.0, HINT_PILL_MAX_WIDTH);
    let pill_w = desired_width.max(48.0).min(max_w);
    let pill_h = HINT_PILL_HEIGHT.min(overlay_bounds.size.y);
    if pill_w <= 0.0 || pill_h <= 0.0 {
        return None;
    }

    let mut x = pointer.x + HINT_PILL_OFFSET.x;
    if x + pill_w > overlay_bounds.max().x {
        x = pointer.x - HINT_PILL_OFFSET.x - pill_w;
    }
    let mut y = pointer.y + HINT_PILL_OFFSET.y;
    if y + pill_h > overlay_bounds.max().y {
        y = pointer.y - HINT_PILL_OFFSET.y - pill_h;
    }

    let max_x = (overlay_bounds.max().x - pill_w).max(overlay_bounds.origin.x);
    let max_y = (overlay_bounds.max().y - pill_h).max(overlay_bounds.origin.y);
    Some(Rect::new(
        x.clamp(overlay_bounds.origin.x, max_x),
        y.clamp(overlay_bounds.origin.y, max_y),
        pill_w,
        pill_h,
    ))
}

#[must_use]
pub fn elide_hint_label(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 3 {
        return ".".repeat(max_chars);
    }
    let mut out: String = text.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

#[must_use]
pub fn emit_drag_proxy(
    proxy: &DockDragProxy,
    viewport: Rect,
    tokens: DockOverlayTokens,
    label_glyphs: &[GlyphQuad],
    z: u16,
) -> WidgetOutput {
    emit_drag_proxy_with_text(proxy, viewport, tokens, label_glyphs, None, z)
}

fn proxy_measured_line_height(
    ctx: &mut TextCtx<'_>,
    text: &str,
    font_size: f32,
    weight: u16,
) -> f32 {
    let measured = ctx.measure_line(text, font_size, weight).y;
    measured.max(font_size * DRAG_PROXY_CJK_LINE_RATIO).ceil() + DRAG_PROXY_CJK_LINE_EXTRA
}

#[must_use]
pub fn emit_drag_proxy_with_text(
    proxy: &DockDragProxy,
    viewport: Rect,
    tokens: DockOverlayTokens,
    label_glyphs: &[GlyphQuad],
    mut text_ctx: Option<&mut TextCtx<'_>>,
    z: u16,
) -> WidgetOutput {
    if proxy.size.x <= 0.0
        || proxy.size.y <= 0.0
        || viewport.size.x <= 0.0
        || viewport.size.y <= 0.0
    {
        return WidgetOutput::default();
    }

    let title_text = {
        let trimmed = proxy.title.trim();
        if trimmed.is_empty() {
            "Drag Item"
        } else {
            trimmed
        }
    };
    let badge_text = proxy
        .badge
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty());
    let hint_text = proxy.effective_hint();

    let measured_rows = if label_glyphs.is_empty() {
        text_ctx.as_deref_mut().map(|ctx| {
            let mut title_h =
                proxy_measured_line_height(ctx, title_text, DRAG_PROXY_TITLE_FONT_SIZE, 600);
            if let Some(badge) = badge_text {
                title_h = title_h.max(proxy_measured_line_height(
                    ctx,
                    badge,
                    DRAG_PROXY_BADGE_FONT_SIZE,
                    600,
                ));
            }
            let hint_h = if !hint_text.is_empty() {
                Some(proxy_measured_line_height(
                    ctx,
                    hint_text,
                    DRAG_PROXY_HINT_FONT_SIZE,
                    400,
                ))
            } else {
                None
            };
            let preferred_h = if let Some(hh) = hint_h {
                DRAG_PROXY_PAD_Y * 2.0 + title_h + DRAG_PROXY_ROW_GAP + hh
            } else {
                DRAG_PROXY_PAD_Y * 2.0 + title_h
            };
            (title_h, hint_h, preferred_h)
        })
    } else {
        None
    };

    let w = proxy.size.x.min(viewport.size.x);
    let desired_h = measured_rows.map_or(proxy.size.y, |(_, _, pref)| proxy.size.y.max(pref));
    let h = desired_h.min(viewport.size.y);
    let max_x = (viewport.max().x - w).max(viewport.origin.x);
    let max_y = (viewport.max().y - h).max(viewport.origin.y);
    let rect = Rect::new(
        (proxy.pointer.x + 12.0).clamp(viewport.origin.x, max_x),
        (proxy.pointer.y + 12.0).clamp(viewport.origin.y, max_y),
        w,
        h,
    );

    let (_, semantic_border, _) = tokens.resolve_semantic(proxy.semantic);
    let border = if proxy.detached {
        tokens.proxy_accent
    } else {
        semantic_border
    };

    let mut primitives = Vec::with_capacity(4 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let chrome = SurfaceChrome::overlay(rect, z)
        .with_radius(ACRYLIC_OVERLAY_RADIUS)
        .with_border_token(border)
        .with_border_width(PREVIEW_BORDER_WIDTH)
        .with_shadow(ACRYLIC_OVERLAY_SHADOW);

    let bar_inset = 6.0_f32.min((rect.size.y - 2.0).max(0.0) * 0.5);
    let bar_rect = Rect::new(
        rect.origin.x + 2.0,
        rect.origin.y + bar_inset,
        3.0,
        (rect.size.y - bar_inset * 2.0).max(2.0),
    );
    primitives.push(surface(bar_rect, 1.5, border, z));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            tokens.pill_text,
            z,
            &mut primitives,
            &mut payloads,
        );
    } else if let (Some(ctx), Some((title_h, hint_h, _))) = (text_ctx, measured_rows) {
        let text_x = rect.origin.x + 12.0;
        let text_w = (rect.size.x - 22.0).max(0.0);
        if text_w > 4.0 {
            let show_hint = hint_h.is_some_and(|hh| {
                rect.size.y >= DRAG_PROXY_MIN_PAD_Y * 2.0 + title_h + DRAG_PROXY_ROW_GAP + hh
            });
            let show_title = rect.size.y >= title_h;

            if show_title {
                let (top_y, bottom_slot) = if let (true, Some(hh)) = (show_hint, hint_h) {
                    let block_h = title_h + DRAG_PROXY_ROW_GAP + hh;
                    let start_y = rect.origin.y + ((rect.size.y - block_h) * 0.5).max(0.0);
                    let hint_y = start_y + title_h + DRAG_PROXY_ROW_GAP;
                    (start_y, Some((hint_y, hh)))
                } else {
                    let start_y = rect.origin.y + ((rect.size.y - title_h) * 0.5).max(0.0);
                    (start_y, None)
                };

                let mut title_w = text_w;
                if let Some(badge) = badge_text {
                    let badge_m = ctx.measure_line(badge, DRAG_PROXY_BADGE_FONT_SIZE, 600);
                    let badge_w = badge_m.x.min(text_w * 0.45);
                    if badge_w > 4.0 {
                        let badge_rect =
                            Rect::new(text_x + text_w - badge_w, top_y, badge_w, title_h);
                        let badge_quads = ctx.shape_line_ellipsized(
                            badge,
                            badge_rect,
                            DRAG_PROXY_BADGE_FONT_SIZE,
                            600,
                            AlignX::Right,
                            AlignY::Middle,
                        );
                        if !badge_quads.is_empty() {
                            glyphs(&badge_quads, border, z, &mut primitives, &mut payloads);
                        }
                        title_w = (text_w - badge_w - 6.0).max(0.0);
                    }
                }

                if title_w > 4.0 {
                    let title_rect = Rect::new(text_x, top_y, title_w, title_h);
                    let title_quads = ctx.shape_line_ellipsized(
                        title_text,
                        title_rect,
                        DRAG_PROXY_TITLE_FONT_SIZE,
                        600,
                        AlignX::Left,
                        AlignY::Middle,
                    );
                    if !title_quads.is_empty() {
                        glyphs(
                            &title_quads,
                            tokens.pill_text,
                            z,
                            &mut primitives,
                            &mut payloads,
                        );
                    }
                }

                if let Some((hint_y, hh)) = bottom_slot {
                    let hint_rect = Rect::new(text_x, hint_y, text_w, hh);
                    let hint_quads = ctx.shape_line_ellipsized(
                        hint_text,
                        hint_rect,
                        DRAG_PROXY_HINT_FONT_SIZE,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    );
                    if !hint_quads.is_empty() {
                        glyphs(
                            &hint_quads,
                            Token::TEXT_SECONDARY,
                            z,
                            &mut primitives,
                            &mut payloads,
                        );
                    }
                }
            }
        }
    }

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: None,
        focusable: false,
        ..Default::default()
    }
    .with_surface(chrome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::PrimType;

    #[test]
    fn drag_proxy_emits_non_interactive_card_and_skips_zero_bounds() {
        let proxy = DockDragProxy::new("Inspector", Vec2::new(280.0, 190.0));
        let out = emit_drag_proxy(
            &proxy,
            Rect::new(0.0, 0.0, 300.0, 200.0),
            DockOverlayTokens::standard(),
            &[],
            20,
        );
        assert_eq!(out.primitives.len(), 1);
        assert!(out.hit.is_none());
        assert!(!out.focusable);
        assert_eq!(out.surfaces.len(), 1);
        let chrome = out.surfaces[0];
        assert_eq!(chrome.corner_radii, [ACRYLIC_OVERLAY_RADIUS; 4]);
        assert!((chrome.elevation_shadow - ACRYLIC_OVERLAY_SHADOW).abs() < 1e-4);
        assert!(chrome.rect.max().x <= 300.0 + 1e-4);
        assert!(chrome.rect.max().y <= 200.0 + 1e-4);
        let mut collector = crate::SceneCollector::new(1);
        collector.push(901, out);
        assert!(
            !collector.backdrops.is_empty(),
            "docking drag proxy must emit non-empty acrylic backdrops via SurfaceChrome::overlay"
        );

        let empty = emit_drag_proxy(&proxy, Rect::ZERO, DockOverlayTokens::standard(), &[], 20);
        assert!(empty.primitives.is_empty());
    }

    #[test]
    fn drag_proxy_new_has_non_empty_default_hint_and_text_fallback() {
        let proxy = DockDragProxy::new("Tab Alpha", Vec2::new(120.0, 80.0));
        assert!(
            !proxy.hint.trim().is_empty(),
            "default hint must be non-empty"
        );
        assert_eq!(proxy.effective_hint(), "Drop Here");
        assert!(proxy.size.y >= DRAG_PROXY_DEFAULT_HEIGHT);

        let detached = DockDragProxy::new("   ", Vec2::new(120.0, 80.0))
            .with_hint("")
            .with_detached(true);
        assert_eq!(detached.effective_hint(), "Drop Outside");

        let blocked = DockDragProxy::new("Pane B", Vec2::new(120.0, 80.0))
            .with_hint(" ")
            .with_semantic(DockDropSemantic::Blocked);
        assert_eq!(blocked.effective_hint(), "Cannot Drop Here");

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        let out = emit_drag_proxy_with_text(
            &proxy,
            bounds,
            DockOverlayTokens::standard(),
            &[],
            Some(&mut ctx),
            100,
        );
        assert!(
            out.primitives.len() >= 2,
            "drag proxy card must emit background/border"
        );
        let _glyph_count = out
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Glyph)
            .count();
    }
}
