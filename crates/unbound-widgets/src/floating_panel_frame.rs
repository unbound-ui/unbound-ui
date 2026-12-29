use accesskit::Role;
use serde::{Deserialize, Serialize};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_theme::{CornerContext, FloatingMetrics, FloatingSpacingPreset, SurfaceStyle, Token};

use crate::WidgetOutput;
use crate::badge::{BADGE_FONT_SIZE, BADGE_MAX_HEIGHT, BadgeDesc, emit_badge};
use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::primitive::{glyphs, outlined};
use crate::style_patch::{
    StylePatch, WidgetStyleDefaults, WidgetStyleKind, resolve_patch_with_defaults,
};
use crate::surface_chrome::{
    FloatingSurfaceRecipe, FloatingSurfaceSpec, FloatingTintPreset, OverlayElevationTier,
    ResolvedFloatingSurface, SurfaceChrome, SurfaceOverride,
};
use crate::switch::CONTROL_LAYER;

pub const DEFAULT_FLOATING_PANEL_WIDTH: f32 = 292.0;
pub const DEFAULT_FLOATING_PANEL_HEIGHT: f32 = 420.0;
pub const DEFAULT_FLOATING_MARGIN: f32 = 24.0;
pub const FLOATING_PANEL_HEADER_HEIGHT: f32 = 36.0;
pub const FLOATING_PANEL_CLOSE_BUTTON_SIZE: f32 = 24.0;
pub const FLOATING_PANEL_RADIUS: f32 = 8.0;
pub const DEFAULT_FLOATING_TWO_COLUMN_BREAKPOINT: f32 = 560.0;

#[must_use]
fn default_floating_metrics() -> FloatingMetrics {
    FloatingMetrics::for_preset(
        FloatingSpacingPreset::Standard,
        CornerContext::default(),
        1.0,
    )
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewportSize {
    pub width: f32,
    pub height: f32,
}

impl ViewportSize {
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SafeInsets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl SafeInsets {
    pub const ZERO: Self = Self {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    };

    #[must_use]
    pub const fn uniform(value: f32) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FloatingOffset {
    pub x: f32,
    pub y: f32,
}

impl FloatingOffset {
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloatingPlacementConfig {
    pub panel_width: f32,
    pub panel_height: f32,
    pub safe_insets: SafeInsets,
    pub margin: f32,
}

impl FloatingPlacementConfig {
    #[must_use]
    pub const fn from_metrics(metrics: FloatingMetrics) -> Self {
        Self {
            panel_width: metrics.panel_w,
            panel_height: DEFAULT_FLOATING_PANEL_HEIGHT,
            safe_insets: SafeInsets::ZERO,
            margin: metrics.edge_inset,
        }
    }

    #[must_use]
    pub const fn with_metrics(mut self, metrics: FloatingMetrics) -> Self {
        self.panel_width = metrics.panel_w;
        self.margin = metrics.edge_inset;
        self
    }
}

impl Default for FloatingPlacementConfig {
    fn default() -> Self {
        Self::from_metrics(default_floating_metrics())
    }
}

#[must_use]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[must_use]
pub fn clamp_floating_offset(
    offset: FloatingOffset,
    viewport: ViewportSize,
    config: &FloatingPlacementConfig,
) -> FloatingOffset {
    let vp_w = sanitize_non_negative(viewport.width);
    let vp_h = sanitize_non_negative(viewport.height);
    let panel_w = sanitize_non_negative(config.panel_width);
    let panel_h = sanitize_non_negative(config.panel_height);
    let margin = sanitize_non_negative(config.margin);

    let min_x = sanitize_non_negative(config.safe_insets.left) + margin;
    let min_y = sanitize_non_negative(config.safe_insets.top) + margin;
    let right_limit = vp_w - sanitize_non_negative(config.safe_insets.right) - margin - panel_w;
    let bottom_limit = vp_h - sanitize_non_negative(config.safe_insets.bottom) - margin - panel_h;

    let max_x = right_limit.max(min_x);
    let max_y = bottom_limit.max(min_y);

    let raw_x = if offset.x.is_finite() {
        offset.x
    } else {
        min_x
    };
    let raw_y = if offset.y.is_finite() {
        offset.y
    } else {
        min_y
    };

    FloatingOffset::new(raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FloatingPanelLayoutMode {
    WideTwoColumn,
    NarrowAccordion,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FloatingPanelContentLayout {
    pub mode: FloatingPanelLayoutMode,
    pub primary: Rect,
    pub secondary: Rect,
}

#[must_use]
pub const fn floating_panel_drag_handle_node(panel_key: u64) -> u64 {
    panel_key.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x4650_4452_4147
}

#[must_use]
pub const fn floating_panel_close_button_node(panel_key: u64) -> u64 {
    panel_key.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x4650_434C_4F53
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FloatingPanelEvent {
    DragStarted { pointer_id: u64 },
    Moved { offset: FloatingOffset },
    DragEnded { offset: FloatingOffset },
    Closed { restore_focus: Option<u64> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct FloatingPanelFrameDesc {
    pub title: String,
    pub badge: Option<String>,
    pub close_label: String,
    pub drag_handle_label: String,
    pub header_height: f32,
    pub two_column_breakpoint: f32,
    pub primary_column_ratio: f32,
    pub section_gap: f32,
    pub metrics: FloatingMetrics,
    pub z: u16,
    pub surface_override: Option<SurfaceOverride>,
    pub floating_surface: Option<FloatingSurfaceSpec>,
    pub style_patch: StylePatch,
}

impl FloatingPanelFrameDesc {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        let metrics = default_floating_metrics();
        Self {
            title: title.into(),
            badge: None,
            close_label: "Close".to_owned(),
            drag_handle_label: "Drag panel".to_owned(),
            header_height: metrics.cluster_h,
            two_column_breakpoint: DEFAULT_FLOATING_TWO_COLUMN_BREAKPOINT,
            primary_column_ratio: 0.55,
            section_gap: metrics.section_gap,
            metrics,
            z: 820,
            surface_override: None,
            floating_surface: None,
            style_patch: StylePatch::default(),
        }
    }

    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    #[must_use]
    pub fn with_close_label(mut self, label: impl Into<String>) -> Self {
        self.close_label = label.into();
        self
    }

    #[must_use]
    pub fn with_drag_handle_label(mut self, label: impl Into<String>) -> Self {
        self.drag_handle_label = label.into();
        self
    }

    #[must_use]
    pub const fn with_two_column_breakpoint(mut self, breakpoint: f32) -> Self {
        self.two_column_breakpoint = breakpoint;
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub const fn with_metrics(mut self, metrics: FloatingMetrics) -> Self {
        self.metrics = metrics;
        self.header_height = metrics.cluster_h;
        self.section_gap = metrics.section_gap;
        self
    }

    #[must_use]
    pub const fn with_floating_surface(mut self, surface: ResolvedFloatingSurface) -> Self {
        self.floating_surface = Some(FloatingSurfaceSpec::Resolved(surface));
        self
    }

    #[must_use]
    pub const fn with_floating_recipe(
        mut self,
        preset: FloatingTintPreset,
        recipe: FloatingSurfaceRecipe,
    ) -> Self {
        self.floating_surface = Some(FloatingSurfaceSpec::Recipe { preset, recipe });
        self
    }

    #[must_use]
    pub const fn with_floating_spec(mut self, spec: FloatingSurfaceSpec) -> Self {
        self.floating_surface = Some(spec);
        self
    }

    #[must_use]
    pub fn with_style_patch(mut self, patch: StylePatch) -> Self {
        self.style_patch = patch;
        self
    }

    #[must_use]
    pub fn resolve_layout_mode(&self, available_width: f32) -> FloatingPanelLayoutMode {
        let bp = if self.two_column_breakpoint.is_finite() {
            self.two_column_breakpoint.max(1.0)
        } else {
            DEFAULT_FLOATING_TWO_COLUMN_BREAKPOINT
        };
        if available_width.is_finite() && available_width >= bp {
            FloatingPanelLayoutMode::WideTwoColumn
        } else {
            FloatingPanelLayoutMode::NarrowAccordion
        }
    }

    #[must_use]
    pub fn header_rect(&self, panel_rect: Rect) -> Rect {
        Rect::new(
            panel_rect.origin.x,
            panel_rect.origin.y,
            panel_rect.size.x,
            self.header_height.clamp(24.0, panel_rect.size.y.max(0.0)),
        )
    }

    #[must_use]
    pub fn close_button_rect(&self, panel_rect: Rect) -> Rect {
        let header = self.header_rect(panel_rect);
        let btn_size = FLOATING_PANEL_CLOSE_BUTTON_SIZE
            .min(header.size.y)
            .min(header.size.x);
        let inset = self.metrics.bar_pad.max(4.0);
        Rect::new(
            (header.max().x - btn_size - inset).max(header.origin.x),
            header.origin.y + (header.size.y - btn_size) * 0.5,
            btn_size,
            btn_size,
        )
    }

    #[must_use]
    pub fn drag_handle_rect(&self, panel_rect: Rect) -> Rect {
        let header = self.header_rect(panel_rect);
        let close = self.close_button_rect(panel_rect);
        let gap = self.metrics.btn_gap.max(2.0);
        let width = (close.origin.x - header.origin.x - gap).max(0.0);
        Rect::new(header.origin.x, header.origin.y, width, header.size.y)
    }

    #[must_use]
    pub fn content_rect(&self, panel_rect: Rect) -> Rect {
        let header = self.header_rect(panel_rect);
        Rect::new(
            panel_rect.origin.x,
            header.max().y,
            panel_rect.size.x,
            (panel_rect.size.y - header.size.y).max(0.0),
        )
    }

    #[must_use]
    pub fn resolve_content_layout(
        &self,
        panel_rect: Rect,
        active_accordion_section: usize,
    ) -> FloatingPanelContentLayout {
        let content = self.content_rect(panel_rect);
        let gap = self.section_gap.max(0.0);
        match self.resolve_layout_mode(content.size.x) {
            FloatingPanelLayoutMode::WideTwoColumn => {
                let ratio = self.primary_column_ratio.clamp(0.25, 0.75);
                let avail_w = (content.size.x - gap).max(0.0);
                let primary_w = avail_w * ratio;
                let secondary_w = (avail_w - primary_w).max(0.0);
                FloatingPanelContentLayout {
                    mode: FloatingPanelLayoutMode::WideTwoColumn,
                    primary: Rect::new(
                        content.origin.x,
                        content.origin.y,
                        primary_w,
                        content.size.y,
                    ),
                    secondary: Rect::new(
                        content.origin.x + primary_w + gap,
                        content.origin.y,
                        secondary_w,
                        content.size.y,
                    ),
                }
            }
            FloatingPanelLayoutMode::NarrowAccordion => {
                let header_strip = self.metrics.ctrl_h.min(content.size.y * 0.35);
                let expanded_h = (content.size.y - header_strip - gap).max(0.0);
                let (primary, secondary) = if active_accordion_section == 0 {
                    (
                        Rect::new(
                            content.origin.x,
                            content.origin.y,
                            content.size.x,
                            expanded_h,
                        ),
                        Rect::new(
                            content.origin.x,
                            content.origin.y + expanded_h + gap,
                            content.size.x,
                            header_strip,
                        ),
                    )
                } else {
                    (
                        Rect::new(
                            content.origin.x,
                            content.origin.y,
                            content.size.x,
                            header_strip,
                        ),
                        Rect::new(
                            content.origin.x,
                            content.origin.y + header_strip + gap,
                            content.size.x,
                            expanded_h,
                        ),
                    )
                };
                FloatingPanelContentLayout {
                    mode: FloatingPanelLayoutMode::NarrowAccordion,
                    primary,
                    secondary,
                }
            }
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct DragSession {
    pointer_id: u64,
    start_pointer: Vec2,
    start_offset: FloatingOffset,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FloatingPanelFrameState {
    pub open: bool,
    pub offset: FloatingOffset,
    pub active_accordion_section: usize,
    previous_focus: Option<u64>,
    drag: Option<DragSession>,
}

impl Default for FloatingPanelFrameState {
    fn default() -> Self {
        Self::new()
    }
}

impl FloatingPanelFrameState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            open: false,
            offset: FloatingOffset::new(DEFAULT_FLOATING_MARGIN, DEFAULT_FLOATING_MARGIN),
            active_accordion_section: 0,
            previous_focus: None,
            drag: None,
        }
    }

    pub fn open(&mut self, previous_focus: Option<u64>) {
        if !self.open || self.previous_focus.is_none() {
            self.previous_focus = previous_focus;
        }
        self.open = true;
    }

    pub fn close(&mut self) -> Option<FloatingPanelEvent> {
        if !self.open {
            return None;
        }
        self.open = false;
        self.drag = None;
        Some(FloatingPanelEvent::Closed {
            restore_focus: self.previous_focus.take(),
        })
    }

    pub fn handle_escape(&mut self) -> Option<FloatingPanelEvent> {
        if !self.open {
            return None;
        }
        self.close()
    }

    pub fn handle_close_click(&mut self) -> Option<FloatingPanelEvent> {
        self.close()
    }

    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    #[must_use]
    pub const fn suppress_text_selection(&self) -> bool {
        self.drag.is_some()
    }

    #[must_use]
    pub const fn effective_surface_override(
        &self,
        desc: &FloatingPanelFrameDesc,
    ) -> Option<SurfaceOverride> {
        if self.drag.is_some() {
            Some(SurfaceOverride::Style(SurfaceStyle::Solid))
        } else {
            desc.surface_override
        }
    }

    #[must_use]
    pub const fn previous_focus(&self) -> Option<u64> {
        self.previous_focus
    }

    pub fn set_active_accordion_section(&mut self, section: usize) {
        self.active_accordion_section = section.min(1);
    }

    #[must_use]
    pub fn panel_rect(&self, config: &FloatingPlacementConfig) -> Rect {
        Rect::new(
            self.offset.x,
            self.offset.y,
            sanitize_non_negative(config.panel_width),
            sanitize_non_negative(config.panel_height),
        )
    }

    pub fn clamp_to_viewport(
        &mut self,
        viewport: ViewportSize,
        config: &FloatingPlacementConfig,
    ) -> FloatingOffset {
        self.offset = clamp_floating_offset(self.offset, viewport, config);
        self.offset
    }

    pub fn on_pointer_down(
        &mut self,
        pointer_id: u64,
        pos: Vec2,
        desc: &FloatingPanelFrameDesc,
        config: &FloatingPlacementConfig,
    ) -> Option<FloatingPanelEvent> {
        if !self.open {
            return None;
        }
        let panel_rect = self.panel_rect(config);
        let close_rect = desc.close_button_rect(panel_rect);
        if close_rect.contains_point(pos) {
            return None;
        }
        let drag_rect = desc.drag_handle_rect(panel_rect);
        if !drag_rect.contains_point(pos) {
            return None;
        }
        self.drag = Some(DragSession {
            pointer_id,
            start_pointer: pos,
            start_offset: self.offset,
        });
        Some(FloatingPanelEvent::DragStarted { pointer_id })
    }

    pub fn on_pointer_move(
        &mut self,
        pointer_id: u64,
        pos: Vec2,
        viewport: ViewportSize,
        config: &FloatingPlacementConfig,
    ) -> Option<FloatingPanelEvent> {
        let session = self.drag?;
        if session.pointer_id != pointer_id {
            return None;
        }
        let raw = FloatingOffset::new(
            session.start_offset.x + (pos.x - session.start_pointer.x),
            session.start_offset.y + (pos.y - session.start_pointer.y),
        );
        self.offset = clamp_floating_offset(raw, viewport, config);
        Some(FloatingPanelEvent::Moved {
            offset: self.offset,
        })
    }

    pub fn on_pointer_up(&mut self, pointer_id: u64) -> Option<FloatingPanelEvent> {
        let session = self.drag?;
        if session.pointer_id != pointer_id {
            return None;
        }
        self.drag = None;
        Some(FloatingPanelEvent::DragEnded {
            offset: self.offset,
        })
    }
}

#[must_use]
pub fn emit_floating_panel_frame(
    panel_key: u64,
    panel_rect: Rect,
    desc: &FloatingPanelFrameDesc,
    state: &FloatingPanelFrameState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    emit_floating_panel_frame_with_defaults(
        panel_key,
        panel_rect,
        desc,
        state,
        text_ctx,
        &WidgetStyleDefaults::default(),
    )
}

#[must_use]
pub fn emit_floating_panel_frame_with_defaults(
    panel_key: u64,
    panel_rect: Rect,
    desc: &FloatingPanelFrameDesc,
    state: &FloatingPanelFrameState,
    text_ctx: &mut TextCtx<'_>,
    defaults: &WidgetStyleDefaults,
) -> WidgetOutput {
    if !state.open || panel_rect.size.x <= 0.0 || panel_rect.size.y <= 0.0 {
        return WidgetOutput::default();
    }
    let resolved_patch = resolve_patch_with_defaults(
        desc.style_patch,
        Some(defaults),
        WidgetStyleKind::FloatingPanel,
    );
    let panel_radius = resolved_patch
        .radius
        .unwrap_or(desc.metrics.panel_outer_radius);
    let mut primitives = Vec::with_capacity(20);
    let mut payloads = Vec::with_capacity(16);
    let mut sub_hits = Vec::with_capacity(2);
    let mut sub_a11y = Vec::with_capacity(2);

    let mut panel_chrome = SurfaceChrome::panel(panel_rect, desc.z)
        .with_radius(panel_radius)
        .with_elevation(OverlayElevationTier::Flyout)
        .with_override_opt(state.effective_surface_override(desc))
        .with_floating_spec(desc.floating_surface);
    if let Some(border_width) = resolved_patch.border_width {
        panel_chrome = panel_chrome.with_border_width(border_width);
    }

    let header_rect = desc.header_rect(panel_rect);
    let close_rect = desc.close_button_rect(panel_rect);
    let drag_rect = desc.drag_handle_rect(panel_rect);
    let content_z = desc.z.saturating_add(1);

    primitives.push(outlined(
        Rect::new(
            header_rect.origin.x,
            (header_rect.max().y - 1.0).max(header_rect.origin.y),
            header_rect.size.x,
            1.0,
        ),
        0.0,
        Token::FLOATING_GLASS_SUBTLE_DIVIDER,
        Token::NONE,
        0.0,
        0.0,
        content_z,
    ));

    let title_left = drag_rect.origin.x + desc.metrics.panel_pad;
    let header_right = drag_rect.max().x - desc.metrics.bar_pad;
    let avail_w = (header_right - title_left).max(0.0);
    let badge_gap = desc.metrics.btn_gap.max(4.0);
    let badge_pad_x = 6.0;
    let badge_text = desc
        .badge
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty());

    let badge_layout = badge_text.and_then(|raw_badge| {
        let max_badge_w = if desc.title.is_empty() {
            avail_w
        } else {
            (avail_w * 0.4).min(avail_w)
        };
        let max_text_w = (max_badge_w - badge_pad_x * 2.0).max(0.0);
        if max_text_w <= 0.0 || header_rect.size.y <= 4.0 {
            return None;
        }
        let fitted = text_ctx.ellipsize_line(raw_badge, BADGE_FONT_SIZE, 500, max_text_w);
        if fitted.is_empty() {
            return None;
        }
        let measured = text_ctx.measure_line(&fitted, BADGE_FONT_SIZE, 500);
        let badge_w = (measured.x + badge_pad_x * 2.0)
            .min(max_badge_w)
            .max(badge_pad_x * 2.0);
        let badge_h = BADGE_MAX_HEIGHT.min((header_rect.size.y - 4.0).max(1.0));
        Some((fitted, badge_w, badge_h))
    });

    let title_max_w = match &badge_layout {
        Some((_, badge_w, _)) => (avail_w - *badge_w - badge_gap).max(0.0),
        None => avail_w,
    };

    let mut title_end_x = title_left;
    if title_max_w > 0.0 && !desc.title.is_empty() {
        let fitted = text_ctx.ellipsize_line(&desc.title, 13.0, 600, title_max_w);
        if !fitted.is_empty() {
            let measured = text_ctx.measure_line(&fitted, 13.0, 600);
            title_end_x = (title_left + measured.x.min(title_max_w)).min(header_right);
            let quads = text_ctx.shape_line(
                &fitted,
                Rect::new(
                    title_left,
                    header_rect.origin.y,
                    title_max_w,
                    header_rect.size.y,
                ),
                13.0,
                600,
                AlignX::Left,
                AlignY::Middle,
            );
            glyphs(
                &quads,
                Token::TEXT_PRIMARY,
                content_z,
                &mut primitives,
                &mut payloads,
            );
        }
    }

    if let Some((fitted_badge, badge_w, badge_h)) = badge_layout {
        let badge_x = if title_end_x > title_left {
            (title_end_x + badge_gap).min((header_right - badge_w).max(title_left))
        } else {
            title_left
        };
        let badge_rect = Rect::new(
            badge_x,
            header_rect.origin.y + (header_rect.size.y - badge_h) * 0.5,
            badge_w,
            badge_h,
        );
        let badge_quads = text_ctx.shape_line(
            &fitted_badge,
            badge_rect,
            BADGE_FONT_SIZE,
            500,
            AlignX::Center,
            AlignY::Middle,
        );
        let mut badge_desc = BadgeDesc::new(badge_rect, fitted_badge).subtle_rect();
        badge_desc.z = content_z;
        let badge_out = emit_badge(&badge_desc, &badge_quads);
        primitives.extend(badge_out.primitives);
        payloads.extend(badge_out.payloads);
    }

    let drag_node = floating_panel_drag_handle_node(panel_key);
    if drag_rect.size.x > 0.0 && drag_rect.size.y > 0.0 {
        sub_hits.push(
            HitRegion::new(drag_node, CONTROL_LAYER, u32::from(content_z), drag_rect).with_cursor(
                if state.is_dragging() {
                    CursorKind::Grabbing
                } else {
                    CursorKind::Grab
                },
            ),
        );
        sub_a11y.push((
            drag_node,
            A11yNode::new(Role::Group, desc.drag_handle_label.clone(), drag_rect)
                .with_focusable(false),
        ));
    }

    let close_node = floating_panel_close_button_node(panel_key);
    let close_z = content_z.saturating_add(1);
    let close_radius = desc.metrics.cluster_radius;
    primitives.push(outlined(
        close_rect,
        close_radius,
        Token::CONTROL_FILL,
        Token::NONE,
        0.0,
        0.0,
        close_z,
    ));
    let close_quads =
        text_ctx.shape_line("×", close_rect, 14.0, 500, AlignX::Center, AlignY::Middle);
    glyphs(
        &close_quads,
        Token::TEXT_PRIMARY,
        close_z,
        &mut primitives,
        &mut payloads,
    );
    sub_hits.push(
        HitRegion::new(close_node, CONTROL_LAYER, u32::from(close_z), close_rect)
            .with_shape(Shape::Rounded {
                radii: [close_radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer),
    );
    sub_a11y.push((
        close_node,
        A11yNode::new(Role::Button, desc.close_label.clone(), close_rect)
            .clickable()
            .with_focusable(true),
    ));

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(A11yNode::new(Role::Dialog, desc.title.clone(), panel_rect)),
        focusable: false,
        sub_hits: sub_hits.into(),
        sub_a11y: sub_a11y.into(),
        ..Default::default()
    }
    .with_surface(panel_chrome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_floating_offset_respects_safe_insets_and_small_viewports() {
        let cfg = FloatingPlacementConfig {
            panel_width: 320.0,
            panel_height: 420.0,
            safe_insets: SafeInsets {
                top: 40.0,
                right: 16.0,
                bottom: 24.0,
                left: 8.0,
            },
            margin: 12.0,
        };
        let vp = ViewportSize::new(1280.0, 720.0);
        let clamped_neg = clamp_floating_offset(FloatingOffset::new(-50.0, -10.0), vp, &cfg);
        assert_eq!(clamped_neg, FloatingOffset::new(20.0, 52.0));

        let clamped_far = clamp_floating_offset(FloatingOffset::new(2000.0, 1500.0), vp, &cfg);
        assert_eq!(clamped_far, FloatingOffset::new(932.0, 264.0));

        let tiny = clamp_floating_offset(
            FloatingOffset::new(100.0, 100.0),
            ViewportSize::new(200.0, 200.0),
            &cfg,
        );
        assert_eq!(tiny, FloatingOffset::new(20.0, 52.0));
    }

    #[test]
    fn pointer_drag_ignores_close_button_suppresses_selection_and_degrades_surface_to_solid() {
        let desc = FloatingPanelFrameDesc::new("History");
        let cfg = FloatingPlacementConfig::default();
        let vp = ViewportSize::new(1280.0, 720.0);
        let mut st = FloatingPanelFrameState::new();
        st.open(Some(42));
        let panel_rect = st.panel_rect(&cfg);

        let close_center = desc.close_button_rect(panel_rect).center();
        assert_eq!(st.on_pointer_down(1, close_center, &desc, &cfg), None);
        assert!(!st.is_dragging());
        assert!(!st.suppress_text_selection());
        assert_eq!(st.effective_surface_override(&desc), None);

        let drag_center = desc.drag_handle_rect(panel_rect).center();
        assert_eq!(
            st.on_pointer_down(1, drag_center, &desc, &cfg),
            Some(FloatingPanelEvent::DragStarted { pointer_id: 1 })
        );
        assert!(st.is_dragging());
        assert!(st.suppress_text_selection());
        assert_eq!(
            st.effective_surface_override(&desc),
            Some(SurfaceOverride::Style(SurfaceStyle::Solid))
        );

        let moved = st.on_pointer_move(
            1,
            Vec2::new(drag_center.x + 2000.0, drag_center.y + 100.0),
            vp,
            &cfg,
        );
        assert!(matches!(moved, Some(FloatingPanelEvent::Moved { .. })));
        assert!(st.offset.x <= vp.width - cfg.panel_width - cfg.margin + 0.01);

        assert!(matches!(
            st.on_pointer_up(1),
            Some(FloatingPanelEvent::DragEnded { .. })
        ));
        assert!(!st.is_dragging());
        assert!(!st.suppress_text_selection());
        assert_eq!(st.effective_surface_override(&desc), None);

        assert_eq!(
            st.handle_escape(),
            Some(FloatingPanelEvent::Closed {
                restore_focus: Some(42),
            })
        );
        assert!(!st.open);
    }

    #[test]
    fn adaptive_layout_switches_between_wide_two_column_and_narrow_accordion() {
        let desc = FloatingPanelFrameDesc::new("Inspector").with_two_column_breakpoint(560.0);
        let wide = desc.resolve_content_layout(Rect::new(0.0, 0.0, 720.0, 480.0), 0);
        assert_eq!(wide.mode, FloatingPanelLayoutMode::WideTwoColumn);
        assert!(wide.secondary.origin.x > wide.primary.origin.x);
        assert_eq!(wide.primary.origin.y, wide.secondary.origin.y);

        let narrow = desc.resolve_content_layout(Rect::new(0.0, 0.0, 360.0, 480.0), 1);
        assert_eq!(narrow.mode, FloatingPanelLayoutMode::NarrowAccordion);
        assert_eq!(narrow.primary.origin.x, narrow.secondary.origin.x);
        assert!(narrow.secondary.size.y > narrow.primary.size.y);
    }

    #[test]
    fn emit_floating_panel_frame_emits_dialog_drag_handle_and_close_button() {
        let desc = FloatingPanelFrameDesc::new("History")
            .with_close_label("Close History")
            .with_drag_handle_label("Move History");
        let cfg = FloatingPlacementConfig::default();
        let mut st = FloatingPanelFrameState::new();
        st.open(Some(7));
        let panel_rect = st.panel_rect(&cfg);
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let out = emit_floating_panel_frame(0x1234, panel_rect, &desc, &st, &mut text_ctx);
        assert_eq!(out.a11y.expect("dialog a11y").role, Role::Dialog);
        assert_eq!(out.sub_hits.len(), 2);
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.cursor == Some(CursorKind::Grab))
        );
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.cursor == Some(CursorKind::Pointer))
        );
        assert!(
            out.sub_a11y
                .iter()
                .any(|(_, node)| node.role == Role::Button && node.label == "Close History")
        );
    }

    #[test]
    fn floating_panel_consumes_floating_metrics_and_forwards_glass_with_hard_degradation() {
        use crate::SceneCollector;
        use crate::surface_chrome::SurfaceContext;
        use unbound_theme::{FloatingTintPreset, ThemeKind};

        let compact = FloatingMetrics::for_preset(
            FloatingSpacingPreset::Compact,
            CornerContext::default(),
            1.0,
        );
        let recipe = FloatingTintPreset::Obsidian.recipe(ThemeKind::Dark);
        let desc = FloatingPanelFrameDesc::new("Inspector")
            .with_metrics(compact)
            .with_floating_recipe(FloatingTintPreset::Obsidian, recipe);
        let cfg = FloatingPlacementConfig::from_metrics(compact);
        assert_eq!(cfg.panel_width, compact.panel_w);
        assert_eq!(cfg.margin, compact.edge_inset);
        assert_eq!(desc.header_height, compact.cluster_h);
        assert_eq!(desc.section_gap, compact.section_gap);

        let mut st = FloatingPanelFrameState::new();
        st.open(None);
        let panel_rect = st.panel_rect(&cfg);
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let out = emit_floating_panel_frame(0x5678, panel_rect, &desc, &st, &mut text_ctx);
        let mut collector = SceneCollector::default();
        collector.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        collector.push(0x5678, out.clone());
        assert_eq!(collector.backdrops.len(), 1);
        assert!((collector.backdrops[0].blur - recipe.blur_radius).abs() < 1e-4);
        assert!(
            (collector.backdrops[0]
                .saturation
                .expect("floating backdrop saturation")
                - recipe.saturation)
                .abs()
                < 1e-4
        );

        let mut hc_collector = SceneCollector::default();
        hc_collector.set_surface_context(SurfaceContext {
            theme: ThemeKind::HighContrast,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        hc_collector.push(0x5678, out.clone());
        assert!(hc_collector.backdrops.is_empty());

        let mut no_trans_collector = SceneCollector::default();
        no_trans_collector.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: false,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        no_trans_collector.push(0x5678, out);
        assert!(no_trans_collector.backdrops.is_empty());
    }

    #[test]
    fn floating_panel_uses_panel_role_subtle_divider_and_renders_badge() {
        use crate::SceneCollector;
        use crate::surface_chrome::{SurfaceContext, SurfaceRole};
        use unbound_theme::{FloatingTintPreset, ThemeKind};

        let mut recipe = FloatingTintPreset::Obsidian.recipe(ThemeKind::Dark);
        recipe.panel_alpha_delta = 0.08;
        let resolved = recipe.resolve(
            FloatingTintPreset::Obsidian,
            ThemeKind::Dark,
            SurfaceStyle::Acrylic,
            true,
        );
        assert!((resolved.panel_tint_srgb[3] - resolved.tint_srgb[3]).abs() > 0.01);

        let desc_without_badge =
            FloatingPanelFrameDesc::new("Inspector").with_floating_surface(resolved);
        let desc_with_badge = desc_without_badge.clone().with_badge("BETA");

        let cfg = FloatingPlacementConfig::default();
        let mut st = FloatingPanelFrameState::new();
        st.open(None);
        let panel_rect = st.panel_rect(&cfg);
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let out_plain =
            emit_floating_panel_frame(0x7777, panel_rect, &desc_without_badge, &st, &mut text_ctx);
        let out_badge =
            emit_floating_panel_frame(0x7778, panel_rect, &desc_with_badge, &st, &mut text_ctx);

        assert_eq!(out_badge.surfaces.len(), 1);
        assert_eq!(out_badge.surfaces[0].role, SurfaceRole::Panel);
        assert!(
            out_badge.primitives.iter().any(|p| {
                (p.size[1] - 1.0).abs() < 0.05
                    && p.fill_token_or_uv == u32::from(Token::FLOATING_GLASS_SUBTLE_DIVIDER.raw())
            }),
            "header divider must use Token::FLOATING_GLASS_SUBTLE_DIVIDER"
        );
        assert!(
            !out_badge.primitives.iter().any(|p| {
                (p.size[1] - 1.0).abs() < 0.05
                    && p.fill_token_or_uv == u32::from(Token::OUTLINE.raw())
            }),
            "header divider must not use Token::OUTLINE"
        );

        assert!(
            out_badge.primitives.len() > out_plain.primitives.len(),
            "with_badge must emit badge background and glyph primitives"
        );
        let close_rect = desc_with_badge.close_button_rect(panel_rect);
        let badge_bg = out_badge
            .primitives
            .iter()
            .find(|p| p.fill_token_or_uv == u32::from(Token::SURFACE_SUNKEN.raw()))
            .expect("badge background primitive");
        assert!(badge_bg.local_pos[0] + badge_bg.size[0] <= close_rect.origin.x + 0.5);

        let mut collector = SceneCollector::default();
        collector.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        collector.push(0x7778, out_badge);
        let panel_bg = collector
            .primitives
            .iter()
            .find(|p| p.fill_token_or_uv == u32::from(Token::FLOATING_GLASS_PANEL_TINT.raw()))
            .expect("panel surface must resolve to Token::FLOATING_GLASS_PANEL_TINT");
        assert!((panel_bg.opacity() - resolved.panel_tint_srgb[3]).abs() < 0.02);
    }
}
