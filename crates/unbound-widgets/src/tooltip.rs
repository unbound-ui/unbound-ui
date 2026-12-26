
use accesskit::Role;
use unbound_input::{KeyDisplayDialect, ShortcutDisplaySpec, ShortcutParseError};
use unbound_math::{Rect, Vec2, clamp_safe};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::kbd::{KbdSize, KbdVariant};
use crate::overlay::{place_tooltip_in_window, OverlayEntry, PlacedPopup, Placement, POPUP_GAP};
use crate::primitive::glyphs as emit_glyphs;
use crate::surface_chrome::{OverlayElevationTier, SurfaceChrome};
use crate::shortcut_hint::{
    emit_shortcut_hint, emit_shortcut_hint_with_shaper, OverflowPolicy, ShortcutHintDesc,
    ShortcutHintLayout,
};
use crate::{ControlState, OverlaySurface, WidgetDesc, WidgetOutput};

pub const TOOLTIP_DELAY_MS: f32 = 400.0;
pub const TOOLTIP_WARMUP_MS: f32 = 300.0;
pub const TOOLTIP_MAX_WIDTH: f32 = 320.0;
pub const TOOLTIP_SHADOW: f32 = OverlayElevationTier::Tooltip.shadow_radius();
pub const TOOLTIP_RADIUS: f32 = 4.0;
pub const TOOLTIP_BORDER_WIDTH: f32 = 1.0;
pub const TOOLTIP_FONT_SIZE: f32 = 12.0;
pub const TOOLTIP_LINE_HEIGHT: f32 = 16.0;
pub const TOOLTIP_PADDING: TooltipPadding = TooltipPadding::WINUI_DEFAULT;
pub const TOOLTIP_SHORTCUT_GAP: f32 = 8.0;
pub const TOOLTIP_SHORTCUT_ROW_GAP: f32 = 4.0;
pub const TOOLTIP_SHORTCUT_MIN_TEXT_WIDTH: f32 = 48.0;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TooltipPadding {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl TooltipPadding {
    pub const WINUI_DEFAULT: Self = Self {
        left: 9.0,
        top: 6.0,
        right: 9.0,
        bottom: 8.0,
    };

    #[must_use]
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    #[must_use]
    pub const fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Self {
            left: horizontal,
            top: vertical,
            right: horizontal,
            bottom: vertical,
        }
    }

    #[must_use]
    pub fn horizontal(self) -> f32 {
        self.left + self.right
    }

    #[must_use]
    pub fn vertical(self) -> f32 {
        self.top + self.bottom
    }

    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            left: self.left.max(0.0),
            top: self.top.max(0.0),
            right: self.right.max(0.0),
            bottom: self.bottom.max(0.0),
        }
    }
}

impl Default for TooltipPadding {
    fn default() -> Self {
        Self::WINUI_DEFAULT
    }
}

impl From<Vec2> for TooltipPadding {
    fn from(v: Vec2) -> Self {
        Self::symmetric(v.x, v.y).sanitized()
    }
}

impl From<[f32; 4]> for TooltipPadding {
    fn from(edges: [f32; 4]) -> Self {
        Self::new(edges[0], edges[1], edges[2], edges[3]).sanitized()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TooltipShortcutLayout {
    pub text_rect: Rect,
    pub hint: ShortcutHintDesc,
    pub hint_layout: ShortcutHintLayout,
    pub stacked_below: bool,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TooltipLayout {
    pub outer_rect: Rect,
    pub content_rect: Rect,
    pub chosen_placement: Placement,
    pub arrow_tip: Vec2,
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TooltipDelay {
    pub started_ms: f32,
    pub delay_ms: f32,
}

impl TooltipDelay {
    #[must_use]
    pub fn start(now_ms: f32, delay_ms: f32) -> Self {
        Self {
            started_ms: now_ms,
            delay_ms: delay_ms.max(0.0),
        }
    }

    #[must_use]
    pub fn deadline_ms(&self) -> f32 {
        self.started_ms + self.delay_ms
    }

    #[must_use]
    pub fn is_due(&self, now_ms: f32) -> bool {
        now_ms >= self.deadline_ms()
    }

    #[must_use]
    pub fn remaining(&self, now_ms: f32) -> f32 {
        (self.deadline_ms() - now_ms).max(0.0)
    }
}

#[must_use]
pub fn wrap_text(text: &str, max_width: f32, char_width: f32) -> Vec<String> {
    let max_width = if max_width > 0.0 {
        max_width
    } else {
        TOOLTIP_MAX_WIDTH
    };
    let char_width = if char_width > 0.0 { char_width } else { 1.0 };
    let max_chars = (max_width / char_width).floor().max(1.0) as usize;

    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let mut remaining = word;
        while remaining.chars().count() > max_chars {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            let chunk: String = remaining.chars().take(max_chars).collect();
            remaining = remaining.get(chunk.len()..).unwrap_or("");
            lines.push(chunk);
        }
        if remaining.is_empty() {
            continue;
        }
        let used = current.chars().count();
        let candidate = if used == 0 {
            remaining.chars().count()
        } else {
            used + 1 + remaining.chars().count()
        };
        if candidate > max_chars && used > 0 {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(remaining);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

#[derive(Clone, Debug, PartialEq)]
pub struct TooltipDesc {
    pub anchor: Rect,
    pub viewport: Rect,
    pub size: Vec2,
    pub placement: Placement,
    pub delay_ms: f32,
    pub max_width: f32,
    pub radius: f32,
    pub z: u16,
    pub label: String,
    pub gap: f32,
    pub viewport_margin: f32,
    pub padding: TooltipPadding,
    pub shortcut: Option<ShortcutDisplaySpec>,
    pub shortcut_dialect: KeyDisplayDialect,
    pub shortcut_size: KbdSize,
    pub shortcut_variant: KbdVariant,
}

impl TooltipDesc {
    #[must_use]
    pub fn new(anchor: Rect, viewport: Rect, size: Vec2) -> Self {
        Self {
            anchor,
            viewport,
            size,
            placement: Placement::TopStart,
            delay_ms: TOOLTIP_DELAY_MS,
            max_width: TOOLTIP_MAX_WIDTH,
            radius: TOOLTIP_RADIUS,
            z: 940,
            label: String::new(),
            gap: POPUP_GAP,
            viewport_margin: 0.0,
            padding: TOOLTIP_PADDING,
            shortcut: None,
            shortcut_dialect: KeyDisplayDialect::host_default(),
            shortcut_size: KbdSize::Xs,
            shortcut_variant: KbdVariant::Plain,
        }
    }

    #[must_use]
    pub fn labeled(anchor: Rect, viewport: Rect, label: impl Into<String>) -> Self {
        let label = label.into();
        let padding = TOOLTIP_PADDING;
        let max_content_w = (TOOLTIP_MAX_WIDTH - padding.horizontal()).max(1.0);
        let lines = wrap_text(&label, max_content_w, 7.2);
        let line_count = lines.len().max(1) as f32;
        let widest = lines
            .iter()
            .map(|l| l.chars().count() as f32 * 7.2)
            .fold(40.0_f32, f32::max);
        let size = Vec2::new(
            (widest + padding.horizontal()).min(TOOLTIP_MAX_WIDTH),
            line_count * TOOLTIP_LINE_HEIGHT + padding.vertical(),
        );
        Self {
            anchor,
            viewport,
            size,
            placement: Placement::Top,
            delay_ms: TOOLTIP_DELAY_MS,
            max_width: TOOLTIP_MAX_WIDTH,
            radius: TOOLTIP_RADIUS,
            z: 940,
            label,
            gap: 6.0,
            viewport_margin: crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
            padding,
            shortcut: None,
            shortcut_dialect: KeyDisplayDialect::host_default(),
            shortcut_size: KbdSize::Xs,
            shortcut_variant: KbdVariant::Plain,
        }
    }

    #[must_use]
    pub fn rich(anchor: Rect, viewport: Rect, content_size: Vec2) -> Self {
        let mut desc = Self {
            anchor,
            viewport,
            size: Vec2::ZERO,
            placement: Placement::Top,
            delay_ms: TOOLTIP_DELAY_MS,
            max_width: TOOLTIP_MAX_WIDTH,
            radius: TOOLTIP_RADIUS,
            z: 940,
            label: String::new(),
            gap: 6.0,
            viewport_margin: crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
            padding: TOOLTIP_PADDING,
            shortcut: None,
            shortcut_dialect: KeyDisplayDialect::host_default(),
            shortcut_size: KbdSize::Xs,
            shortcut_variant: KbdVariant::Plain,
        };
        desc.size = desc.outer_size_for_content(content_size);
        desc
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn with_shortcut(mut self, shortcut: ShortcutDisplaySpec) -> Self {
        self.shortcut = (!shortcut.is_empty()).then_some(shortcut);
        self.expand_size_for_shortcut(None);
        self
    }

    #[must_use]
    pub fn with_shortcut_opt(mut self, shortcut: Option<ShortcutDisplaySpec>) -> Self {
        self.shortcut = shortcut.filter(|spec| !spec.is_empty());
        self.expand_size_for_shortcut(None);
        self
    }

    #[must_use]
    pub fn with_shortcut_str(self, raw: &str) -> Self {
        let parsed = unbound_input::parse_shortcut_str(raw).ok();
        self.with_shortcut_opt(parsed)
    }

    pub fn try_with_shortcut_str(self, raw: &str) -> Result<Self, ShortcutParseError> {
        let parsed = unbound_input::parse_shortcut_str(raw)?;
        Ok(self.with_shortcut(parsed))
    }

    #[must_use]
    pub const fn with_shortcut_dialect(mut self, dialect: KeyDisplayDialect) -> Self {
        self.shortcut_dialect = dialect;
        self
    }

    #[must_use]
    pub const fn with_shortcut_size(mut self, size: KbdSize) -> Self {
        self.shortcut_size = size;
        self
    }

    #[must_use]
    pub const fn with_shortcut_variant(mut self, variant: KbdVariant) -> Self {
        self.shortcut_variant = variant;
        self
    }

    #[must_use]
    pub fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    #[must_use]
    pub fn with_delay_ms(mut self, delay_ms: f32) -> Self {
        self.delay_ms = delay_ms.max(0.0);
        self
    }

    #[must_use]
    pub fn with_max_width(mut self, max_width: f32) -> Self {
        self.max_width = max_width.max(40.0);
        self
    }

    #[must_use]
    pub fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    #[must_use]
    pub fn with_viewport_margin(mut self, margin: f32) -> Self {
        self.viewport_margin = margin.max(0.0);
        self
    }

    #[must_use]
    pub fn with_padding(mut self, padding: impl Into<TooltipPadding>) -> Self {
        self.padding = padding.into().sanitized();
        self
    }

    #[must_use]
    pub fn with_asymmetric_padding(mut self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        self.padding = TooltipPadding::new(left, top, right, bottom).sanitized();
        self
    }

    #[must_use]
    pub fn with_content_size(mut self, content_size: Vec2) -> Self {
        self.size = self.outer_size_for_content(content_size);
        self
    }

    #[must_use]
    pub fn outer_size_for_content(&self, content_size: Vec2) -> Vec2 {
        let min_outer_w = self.padding.horizontal();
        let max_outer_w = self.max_width.max(min_outer_w);
        Vec2::new(
            (content_size.x.max(0.0) + self.padding.horizontal()).min(max_outer_w),
            content_size.y.max(0.0) + self.padding.vertical(),
        )
    }

    #[must_use]
    pub fn max_content_width(&self) -> f32 {
        (self.max_width - self.padding.horizontal()).max(1.0)
    }

    #[must_use]
    pub fn with_wrapped_text(mut self, text: &str, char_width: f32, line_height: f32) -> Self {
        self.label = text.to_string();
        let lines = wrap_text(text, self.max_width, char_width);
        let widest = lines
            .iter()
            .map(|line| line.chars().count() as f32 * char_width)
            .fold(0.0, f32::max);
        self.size = Vec2::new(widest.min(self.max_width), lines.len() as f32 * line_height);
        self
    }

    #[must_use]
    pub fn wrapped_lines(&self, text: &str, char_width: f32) -> Vec<String> {
        wrap_text(text, self.max_width, char_width)
    }

    #[must_use]
    pub fn placed(&self) -> PlacedPopup {
        place_tooltip_in_window(
            self.anchor,
            self.size,
            self.viewport,
            self.placement,
            self.gap,
            self.viewport_margin,
        )
    }

    #[must_use]
    pub fn layout(&self) -> TooltipLayout {
        let placed = self.placed();
        let r = placed.rect;
        let content_rect = Rect::new(
            r.origin.x + self.padding.left,
            r.origin.y + self.padding.top,
            (r.width() - self.padding.horizontal()).max(0.0),
            (r.height() - self.padding.vertical()).max(0.0),
        );
        TooltipLayout {
            outer_rect: r,
            content_rect,
            chosen_placement: placed.chosen_placement,
            arrow_tip: placed.arrow_tip,
        }
    }

    #[must_use]
    pub fn rect(&self) -> Rect {
        self.placed().rect
    }

    #[must_use]
    pub fn chosen_placement(&self) -> Placement {
        self.placed().chosen_placement
    }

    #[must_use]
    pub fn arrow_tip(&self) -> Vec2 {
        self.placed().arrow_tip
    }

    #[must_use]
    pub fn content_rect(&self) -> Rect {
        self.layout().content_rect
    }

    #[must_use]
    pub fn render_with_glyphs(
        &self,
        node: u64,
        anchor_node: u64,
        state: ControlState,
        glyphs: &[GlyphQuad],
    ) -> (WidgetOutput, OverlayEntry) {
        let (mut output, entry) = emit_tooltip(node, anchor_node, self, state);
        crate::primitive::glyphs(
            glyphs,
            Token::TEXT_PRIMARY,
            self.z.saturating_add(1),
            &mut output.primitives,
            &mut output.payloads,
        );
        (output, entry)
    }

    #[must_use]
    pub fn render_with_content(
        &self,
        node: u64,
        anchor_node: u64,
        state: ControlState,
        build_content: impl FnOnce(Rect, u16) -> WidgetOutput,
    ) -> (WidgetOutput, OverlayEntry) {
        let layout = self.layout();
        let (mut output, entry) = emit_tooltip(node, anchor_node, self, state);
        let content_z = self.z.saturating_add(1);
        let child = build_content(layout.content_rect, content_z);
        output.append_child_primitives(child);
        output.hit = None;
        output.sub_hits.clear();
        output.focusable = false;
        (output, entry)
    }

    #[must_use]
    pub fn a11y_label(&self) -> String {
        let Some(spec) = self.shortcut.as_ref().filter(|s| !s.is_empty()) else {
            return self.label.clone();
        };
        if self.label.is_empty() {
            spec.a11y_label(self.shortcut_dialect)
        } else {
            format!(
                "{} ({})",
                self.label,
                spec.plain_text(self.shortcut_dialect)
            )
        }
    }

    fn expand_size_for_shortcut(&mut self, text_ctx: Option<&mut TextCtx<'_>>) {
        let Some(spec) = self.shortcut.as_ref().filter(|s| !s.is_empty()) else {
            return;
        };
        if self.label.is_empty() {
            return;
        }
        let max_content_w = self.max_content_width();
        let mut text_ctx = text_ctx;
        let hint_probe = ShortcutHintDesc::from_spec(Rect::ZERO, spec.clone())
            .with_dialect(self.shortcut_dialect)
            .with_size(self.shortcut_size)
            .with_variant(self.shortcut_variant)
            .with_available_width(Some(max_content_w))
            .with_overflow_policy(OverflowPolicy::Hide);
        let hint_layout = hint_probe.compute_layout(text_ctx.as_deref_mut());
        let hint_w = hint_layout.bounds.width();
        let hint_h = if hint_layout.is_hidden() {
            0.0
        } else {
            hint_layout.bounds.height()
        };

        let char_w = 7.2;
        let single_w = if let Some(ctx) = text_ctx {
            ctx.measure_line(&self.label, TOOLTIP_FONT_SIZE, 400).x
        } else {
            self.label.chars().count() as f32 * char_w
        };

        let (content_w, content_h) = if hint_layout.is_hidden() {
            let lines = wrap_text(&self.label, max_content_w, char_w);
            let widest = lines
                .iter()
                .map(|l| l.chars().count() as f32 * char_w)
                .fold(40.0_f32, f32::max);
            (
                widest.min(max_content_w),
                lines.len().max(1) as f32 * TOOLTIP_LINE_HEIGHT,
            )
        } else if !self.label.contains('\n')
            && single_w + TOOLTIP_SHORTCUT_GAP + hint_w <= max_content_w
        {
            (
                (single_w + TOOLTIP_SHORTCUT_GAP + hint_w).min(max_content_w),
                TOOLTIP_LINE_HEIGHT.max(hint_h),
            )
        } else {
            let lines = wrap_text(&self.label, max_content_w, char_w);
            let widest = lines
                .iter()
                .map(|l| l.chars().count() as f32 * char_w)
                .fold(40.0_f32, f32::max);
            (
                widest.max(hint_w).min(max_content_w),
                lines.len().max(1) as f32 * TOOLTIP_LINE_HEIGHT + TOOLTIP_SHORTCUT_ROW_GAP + hint_h,
            )
        };

        let min_outer_w = self.padding.horizontal();
        let max_outer_w = self.max_width.max(min_outer_w);
        self.size = Vec2::new(
            self.size
                .x
                .max(content_w + self.padding.horizontal())
                .min(max_outer_w),
            self.size.y.max(content_h + self.padding.vertical()),
        );
    }

    #[must_use]
    pub fn measured_with_text_ctx(&self, text_ctx: &mut TextCtx<'_>) -> Self {
        let mut out = self.clone();
        if out.label.is_empty()
            && out
                .shortcut
                .as_ref()
                .is_none_or(ShortcutDisplaySpec::is_empty)
        {
            return out;
        }
        let max_content_w = out.max_content_width();
        let scale = text_ctx.effective_raster_scale();
        let mut style = unbound_text::TextStyle::sized(TOOLTIP_FONT_SIZE * scale);
        style.weight = 400;

        let single_w = if out.label.is_empty() {
            0.0
        } else {
            text_ctx.measure_line(&out.label, TOOLTIP_FONT_SIZE, 400).x
        };

        let Some(spec) = out.shortcut.as_ref().filter(|s| !s.is_empty()) else {
            let wrapped = text_ctx
                .engine
                .wrap(&out.label, &style, max_content_w * scale);
            let line_h = (wrapped.line_height / scale).max(TOOLTIP_LINE_HEIGHT);
            let line_count = wrapped.lines.len().max(1) as f32;
            let content_w = clamp_safe((wrapped.width / scale).ceil(), 16.0, max_content_w);
            let content_h = (wrapped.height / scale).max(line_count * line_h);
            out.size = out.outer_size_for_content(Vec2::new(content_w, content_h));
            return out;
        };

        let hint_probe = ShortcutHintDesc::from_spec(Rect::ZERO, spec.clone())
            .with_dialect(out.shortcut_dialect)
            .with_size(out.shortcut_size)
            .with_variant(out.shortcut_variant)
            .with_available_width(Some(max_content_w))
            .with_overflow_policy(OverflowPolicy::Hide);
        let hint_layout = hint_probe.compute_layout(Some(text_ctx));
        let hint_w = hint_layout.bounds.width();
        let hint_h = if hint_layout.is_hidden() {
            0.0
        } else {
            hint_layout.bounds.height()
        };

        let content_size = if out.label.is_empty() {
            Vec2::new(hint_w.max(16.0), hint_h.max(TOOLTIP_LINE_HEIGHT))
        } else if hint_layout.is_hidden() {
            let wrapped = text_ctx
                .engine
                .wrap(&out.label, &style, max_content_w * scale);
            let line_h = (wrapped.line_height / scale).max(TOOLTIP_LINE_HEIGHT);
            let line_count = wrapped.lines.len().max(1) as f32;
            Vec2::new(
                clamp_safe((wrapped.width / scale).ceil(), 16.0, max_content_w),
                (wrapped.height / scale).max(line_count * line_h),
            )
        } else if !out.label.contains('\n')
            && single_w.ceil() + TOOLTIP_SHORTCUT_GAP + hint_w <= max_content_w
        {
            Vec2::new(
                clamp_safe(single_w.ceil() + TOOLTIP_SHORTCUT_GAP + hint_w, 16.0, max_content_w),
                TOOLTIP_LINE_HEIGHT.max(hint_h),
            )
        } else {
            let wrapped = text_ctx
                .engine
                .wrap(&out.label, &style, max_content_w * scale);
            let line_h = (wrapped.line_height / scale).max(TOOLTIP_LINE_HEIGHT);
            let line_count = wrapped.lines.len().max(1) as f32;
            let text_w = (wrapped.width / scale).ceil().min(max_content_w);
            let text_h = (wrapped.height / scale).max(line_count * line_h);
            Vec2::new(
                clamp_safe(text_w.max(hint_w), 16.0, max_content_w),
                text_h + TOOLTIP_SHORTCUT_ROW_GAP + hint_h,
            )
        };
        out.size = out.outer_size_for_content(content_size);
        out
    }

    #[must_use]
    pub fn measured_with_shaper<M: FnMut(&str, f32) -> Vec2>(&self, mut measure_line: M) -> Self {
        let mut out = self.clone();
        let max_content_w = out.max_content_width();
        let single_w = if out.label.is_empty() {
            0.0
        } else {
            measure_line(&out.label, TOOLTIP_FONT_SIZE).x
        };
        let Some(spec) = out.shortcut.as_ref().filter(|s| !s.is_empty()) else {
            let lines = wrap_text(&out.label, max_content_w, 7.2);
            let widest = lines
                .iter()
                .map(|l| measure_line(l, TOOLTIP_FONT_SIZE).x)
                .fold(16.0_f32, f32::max)
                .min(max_content_w);
            let text_h = lines.len().max(1) as f32 * TOOLTIP_LINE_HEIGHT;
            out.size = out.outer_size_for_content(Vec2::new(widest, text_h));
            return out;
        };

        let hint_probe = ShortcutHintDesc::from_spec(Rect::ZERO, spec.clone())
            .with_dialect(out.shortcut_dialect)
            .with_size(out.shortcut_size)
            .with_variant(out.shortcut_variant)
            .with_available_width(Some(max_content_w))
            .with_overflow_policy(OverflowPolicy::Hide);
        let hint_layout = hint_probe.compute_layout(None);
        let hint_w = hint_layout.bounds.width();
        let hint_h = if hint_layout.is_hidden() {
            0.0
        } else {
            hint_layout.bounds.height()
        };

        let content_size = if out.label.is_empty() {
            Vec2::new(hint_w.max(16.0), hint_h.max(TOOLTIP_LINE_HEIGHT))
        } else if hint_layout.is_hidden() {
            let lines = wrap_text(&out.label, max_content_w, 7.2);
            let widest = lines
                .iter()
                .map(|l| measure_line(l, TOOLTIP_FONT_SIZE).x)
                .fold(16.0_f32, f32::max)
                .min(max_content_w);
            Vec2::new(widest, lines.len().max(1) as f32 * TOOLTIP_LINE_HEIGHT)
        } else if !out.label.contains('\n')
            && single_w.ceil() + TOOLTIP_SHORTCUT_GAP + hint_w <= max_content_w
        {
            Vec2::new(
                clamp_safe(single_w.ceil() + TOOLTIP_SHORTCUT_GAP + hint_w, 16.0, max_content_w),
                TOOLTIP_LINE_HEIGHT.max(hint_h),
            )
        } else {
            let lines = wrap_text(&out.label, max_content_w, 7.2);
            let widest = lines
                .iter()
                .map(|l| measure_line(l, TOOLTIP_FONT_SIZE).x)
                .fold(16.0_f32, f32::max)
                .min(max_content_w);
            let text_h = lines.len().max(1) as f32 * TOOLTIP_LINE_HEIGHT;
            Vec2::new(
                clamp_safe(widest.max(hint_w), 16.0, max_content_w),
                text_h + TOOLTIP_SHORTCUT_ROW_GAP + hint_h,
            )
        };
        out.size = out.outer_size_for_content(content_size);
        out
    }

    #[must_use]
    pub fn shortcut_layout(
        &self,
        mut text_ctx: Option<&mut TextCtx<'_>>,
    ) -> Option<TooltipShortcutLayout> {
        let spec = self.shortcut.as_ref().filter(|s| !s.is_empty())?;
        let content_rect = self.content_rect();
        let content_z = self.z.saturating_add(1);
        let probe = ShortcutHintDesc::from_spec(Rect::ZERO, spec.clone())
            .with_dialect(self.shortcut_dialect)
            .with_size(self.shortcut_size)
            .with_variant(self.shortcut_variant)
            .with_available_width(Some(content_rect.width().max(0.0)))
            .with_overflow_policy(OverflowPolicy::Hide)
            .with_z(content_z);
        let probe_layout = probe.compute_layout(text_ctx.as_deref_mut());
        let hint_w = probe_layout.bounds.width();
        let hint_h = probe_layout.bounds.height();

        let text_w = if self.label.is_empty() {
            0.0
        } else if let Some(ctx) = text_ctx.as_deref_mut() {
            ctx.measure_line(&self.label, TOOLTIP_FONT_SIZE, 400).x
        } else {
            self.label.chars().count() as f32 * 7.2
        };

        let same_row = !self.label.contains('\n')
            && (self.label.is_empty()
                || (!probe_layout.is_hidden()
                    && text_w + TOOLTIP_SHORTCUT_GAP + hint_w <= content_rect.width() + 0.5));

        if same_row {
            let hint_x = (content_rect.max().x - hint_w).max(content_rect.origin.x);
            let hint_y = content_rect.origin.y + (content_rect.height() - hint_h) * 0.5;
            let text_w_avail = if self.label.is_empty() {
                0.0
            } else {
                (hint_x - content_rect.origin.x - TOOLTIP_SHORTCUT_GAP).max(0.0)
            };
            let text_rect = Rect::new(
                content_rect.origin.x,
                content_rect.origin.y,
                text_w_avail,
                content_rect.height(),
            );
            let hint = ShortcutHintDesc::from_spec(
                Rect::new(hint_x, hint_y, hint_w, hint_h),
                spec.clone(),
            )
            .with_dialect(self.shortcut_dialect)
            .with_size(self.shortcut_size)
            .with_variant(self.shortcut_variant)
            .with_available_width(Some((content_rect.max().x - hint_x).max(0.0)))
            .with_overflow_policy(OverflowPolicy::Hide)
            .with_z(content_z);
            let hint_layout = hint.compute_layout(text_ctx);
            Some(TooltipShortcutLayout {
                text_rect,
                hint,
                hint_layout,
                stacked_below: false,
            })
        } else {
            let reserve_h = if probe_layout.is_hidden() {
                0.0
            } else {
                hint_h + TOOLTIP_SHORTCUT_ROW_GAP
            };
            let text_h = (content_rect.height() - reserve_h).max(TOOLTIP_LINE_HEIGHT);
            let text_rect = Rect::new(
                content_rect.origin.x,
                content_rect.origin.y,
                content_rect.width(),
                text_h.min(content_rect.height()),
            );
            let hint_y = content_rect.origin.y + text_rect.height() + TOOLTIP_SHORTCUT_ROW_GAP;
            let hint = ShortcutHintDesc::from_spec(
                Rect::new(content_rect.origin.x, hint_y, content_rect.width(), hint_h),
                spec.clone(),
            )
            .with_dialect(self.shortcut_dialect)
            .with_size(self.shortcut_size)
            .with_variant(self.shortcut_variant)
            .with_available_width(Some(content_rect.width().max(0.0)))
            .with_overflow_policy(OverflowPolicy::Hide)
            .with_z(content_z);
            let hint_layout = hint.compute_layout(text_ctx);
            Some(TooltipShortcutLayout {
                text_rect,
                hint,
                hint_layout,
                stacked_below: true,
            })
        }
    }

    #[must_use]
    pub fn render_with_text_ctx(
        &self,
        node: u64,
        anchor_node: u64,
        state: ControlState,
        text_ctx: &mut TextCtx<'_>,
    ) -> (WidgetOutput, OverlayEntry) {
        let measured = self.measured_with_text_ctx(text_ctx);
        let (mut output, entry) = emit_tooltip_shell_only(node, anchor_node, &measured, state);
        let content_z = measured.z.saturating_add(1);
        let shortcut_layout = measured.shortcut_layout(Some(text_ctx));
        let text_rect = shortcut_layout
            .as_ref()
            .map_or_else(|| measured.content_rect(), |sc| sc.text_rect);

        if !measured.label.is_empty() && text_rect.width() > 0.0 {
            let inline_single_line = shortcut_layout.as_ref().is_some_and(|sc| !sc.stacked_below)
                && !measured.label.contains('\n');
            let scale = text_ctx.effective_raster_scale();
            let mut style = unbound_text::TextStyle::sized(TOOLTIP_FONT_SIZE * scale);
            style.weight = 400;
            let wrapped = text_ctx.engine.wrap(
                &measured.label,
                &style,
                (text_rect.width().max(1.0) + 0.5) * scale,
            );
            let line_h = (wrapped.line_height / scale).max(TOOLTIP_LINE_HEIGHT);
            let mut text_quads = Vec::new();
            if inline_single_line || wrapped.lines.len() <= 1 {
                text_quads.extend(text_ctx.shape_line(
                    &measured.label,
                    text_rect,
                    TOOLTIP_FONT_SIZE,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            } else {
                for (idx, line) in wrapped.lines.iter().enumerate() {
                    let start = (line.start as usize).min(measured.label.len());
                    let end = (line.end as usize).min(measured.label.len()).max(start);
                    let Some(slice) = measured.label.get(start..end) else {
                        continue;
                    };
                    let trimmed = slice.trim_end_matches(['\n', '\r']);
                    if trimmed.is_empty() {
                        continue;
                    }
                    let line_r = Rect::new(
                        text_rect.origin.x,
                        text_rect.origin.y + idx as f32 * line_h,
                        text_rect.width(),
                        line_h,
                    );
                    text_quads.extend(text_ctx.shape_line(
                        trimmed,
                        line_r,
                        TOOLTIP_FONT_SIZE,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                    ));
                }
            }
            emit_glyphs(
                &text_quads,
                Token::TEXT_PRIMARY,
                content_z,
                &mut output.primitives,
                &mut output.payloads,
            );
        }

        if let Some(sc) = shortcut_layout {
            let hint_out = emit_shortcut_hint(node, &sc.hint, state, Some(text_ctx));
            output.append_child_primitives(hint_out);
        }

        output.hit = None;
        output.sub_hits.clear();
        output.focusable = false;
        (output, entry)
    }

    #[must_use]
    pub fn render_with_shaper<M, S>(
        &self,
        node: u64,
        anchor_node: u64,
        state: ControlState,
        mut measure_line: M,
        mut shape: S,
    ) -> (WidgetOutput, OverlayEntry)
    where
        M: FnMut(&str, f32) -> Vec2,
        S: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
    {
        let measured = self.measured_with_shaper(&mut measure_line);
        let (mut output, entry) = emit_tooltip_shell_only(node, anchor_node, &measured, state);
        let content_z = measured.z.saturating_add(1);
        let shortcut_layout = measured.shortcut_layout(None);
        let text_rect = shortcut_layout
            .as_ref()
            .map_or_else(|| measured.content_rect(), |sc| sc.text_rect);

        if !measured.label.is_empty() && text_rect.width() > 0.0 {
            let lines = wrap_text(&measured.label, text_rect.width().max(1.0), 7.2);
            let mut text_quads = Vec::new();
            if lines.len() <= 1 {
                let y = text_rect.origin.y + (text_rect.height() - TOOLTIP_FONT_SIZE) * 0.5;
                text_quads.extend(shape(
                    &measured.label,
                    Vec2::new(text_rect.origin.x, y),
                    TOOLTIP_FONT_SIZE,
                ));
            } else {
                for (idx, line) in lines.iter().enumerate() {
                    let y = text_rect.origin.y
                        + idx as f32 * TOOLTIP_LINE_HEIGHT
                        + (TOOLTIP_LINE_HEIGHT - TOOLTIP_FONT_SIZE) * 0.5;
                    text_quads.extend(shape(
                        line,
                        Vec2::new(text_rect.origin.x, y),
                        TOOLTIP_FONT_SIZE,
                    ));
                }
            }
            emit_glyphs(
                &text_quads,
                Token::TEXT_PRIMARY,
                content_z,
                &mut output.primitives,
                &mut output.payloads,
            );
        }

        if let Some(sc) = shortcut_layout {
            let hint_out = emit_shortcut_hint_with_shaper(node, &sc.hint, state, &mut shape);
            output.append_child_primitives(hint_out);
        }

        output.hit = None;
        output.sub_hits.clear();
        output.focusable = false;
        (output, entry)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TooltipState {
    hovered_ms: f32,
    visible: bool,
    hovered_anchor: Option<u64>,
    now_ms: f32,
    deadline: Option<TooltipDelay>,
    warmup_ms: f32,
    last_hidden_ms: Option<f32>,
}

impl TooltipState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_warmup_ms(mut self, warmup_ms: f32) -> Self {
        self.warmup_ms = warmup_ms.max(0.0);
        self
    }

    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    #[must_use]
    pub const fn hovered_ms(&self) -> f32 {
        self.hovered_ms
    }

    #[must_use]
    pub const fn hovered_anchor(&self) -> Option<u64> {
        self.hovered_anchor
    }

    #[must_use]
    pub const fn delay(&self) -> Option<TooltipDelay> {
        self.deadline
    }

    #[must_use]
    pub fn remaining_delay_ms(&self) -> Option<f32> {
        if self.visible {
            return None;
        }
        self.deadline.map(|d| d.remaining(self.now_ms))
    }

    fn in_warmup(&self, now_ms: f32) -> bool {
        if self.warmup_ms <= 0.0 {
            return false;
        }
        if self.visible {
            return true;
        }
        self.last_hidden_ms
            .is_some_and(|hidden_at| now_ms >= hidden_at && (now_ms - hidden_at) <= self.warmup_ms)
    }

    pub fn schedule(&mut self, desc: &TooltipDesc, hovered: Option<u64>, now_ms: f32) {
        self.now_ms = now_ms;
        match hovered {
            Some(node) => {
                if self.hovered_anchor != Some(node) {
                    let warm = self.in_warmup(now_ms);
                    if self.visible {
                        self.last_hidden_ms = Some(now_ms);
                    }
                    self.hovered_anchor = Some(node);
                    self.hovered_ms = 0.0;
                    let delay = if warm { 0.0 } else { desc.delay_ms };
                    self.visible = delay <= 0.0;
                    self.deadline = Some(TooltipDelay::start(now_ms, delay));
                }
            }
            None => {
                if self.visible {
                    self.last_hidden_ms = Some(now_ms);
                }
                self.hovered_anchor = None;
                self.hovered_ms = 0.0;
                self.deadline = None;
                self.visible = false;
            }
        }
    }

    pub fn poll(&mut self, now_ms: f32) -> bool {
        self.now_ms = now_ms;
        let was = self.visible;
        if let Some(deadline) = self.deadline {
            self.hovered_ms = (now_ms - deadline.started_ms).max(0.0);
            self.visible = deadline.is_due(now_ms);
        } else {
            self.hovered_ms = 0.0;
            self.visible = false;
        }
        self.visible != was
    }

    pub fn update(&mut self, desc: &TooltipDesc, hovered: Option<u64>, dt_ms: f32) -> bool {
        let dt = dt_ms.max(0.0);
        let now = self.now_ms + dt;
        let was = self.visible;
        match hovered {
            Some(node) if self.hovered_anchor == Some(node) => {}
            Some(node) => {
                let warm = self.in_warmup(now);
                if self.visible {
                    self.last_hidden_ms = Some(now);
                }
                self.hovered_anchor = Some(node);
                self.hovered_ms = 0.0;
                let delay = if warm { 0.0 } else { desc.delay_ms };
                self.deadline = Some(TooltipDelay::start(now - dt, delay));
            }
            None => {
                if self.visible {
                    self.last_hidden_ms = Some(now);
                }
                self.hovered_anchor = None;
                self.hovered_ms = 0.0;
                self.deadline = None;
                self.visible = false;
                self.now_ms = now;
                return self.visible != was;
            }
        }
        self.poll(now)
    }

    pub fn hide(&mut self) {
        if self.visible {
            self.last_hidden_ms = Some(self.now_ms);
        }
        self.visible = false;
        self.hovered_ms = 0.0;
        self.deadline = None;
    }
}

#[derive(Clone, Debug)]
pub struct TooltipWidget {
    pub node: u64,
    pub anchor_node: u64,
    pub desc: TooltipDesc,
}

impl WidgetDesc for TooltipWidget {
    fn rect(&self) -> Rect {
        self.desc.rect()
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn emit(&self, state: ControlState, glyphs: &mut [unbound_text::GlyphQuad]) -> WidgetOutput {
        self.desc
            .render_with_glyphs(self.node, self.anchor_node, state, glyphs)
            .0
    }
}

fn emit_tooltip_shell_only(
    node: u64,
    anchor_node: u64,
    desc: &TooltipDesc,
    state: ControlState,
) -> (WidgetOutput, OverlayEntry) {
    let rect = desc.rect();
    let chrome = SurfaceChrome::overlay(rect, desc.z)
        .with_node(node)
        .with_radius(desc.radius)
        .with_elevation(OverlayElevationTier::Tooltip)
        .with_border_width(TOOLTIP_BORDER_WIDTH);

    let a11y = unbound_a11y::A11yNode::new(Role::Tooltip, desc.a11y_label(), rect)
        .disabled(state.disabled);

    (
        WidgetOutput {
            primitives: Vec::new(),
            payloads: Vec::new(),
            hit: None,
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        }
        .with_surface(chrome),
        OverlayEntry::tooltip(node, anchor_node, rect),
    )
}

#[must_use]
pub fn emit_tooltip(
    node: u64,
    anchor_node: u64,
    desc: &TooltipDesc,
    state: ControlState,
) -> (WidgetOutput, OverlayEntry) {
    let (mut output, entry) = emit_tooltip_shell_only(node, anchor_node, desc, state);
    if let Some(sc) = desc.shortcut_layout(None) {
        let hint_out = emit_shortcut_hint(node, &sc.hint, state, None);
        output.append_child_primitives(hint_out);
        output.hit = None;
        output.sub_hits.clear();
        output.focusable = false;
    }
    (output, entry)
}

#[must_use]
pub fn emit_tooltip_overlay(
    node: u64,
    anchor_node: u64,
    desc: &TooltipDesc,
    state: ControlState,
) -> (WidgetOutput, OverlayEntry) {
    let mut local_desc = desc.clone();
    local_desc.z = 0;
    let (mut inner, entry) = emit_tooltip(node, anchor_node, &local_desc, state);
    let chrome = inner.surfaces.pop();
    let a11y = inner.a11y.take();
    let mut overlay = OverlaySurface::tooltip(node, entry.bounds);
    if let Some(chrome) = chrome {
        overlay = overlay.with_surface_chrome(chrome.with_node(node));
    }
    if let Some(a11y) = a11y {
        overlay.a11y.push((node, a11y));
    }
    overlay.append_child_primitives(inner);
    let mut out = WidgetOutput::default();
    out.overlays.push(overlay);
    (out, entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::OverlayKind;
    use unbound_input::HitRegion;

    fn desc() -> TooltipDesc {
        TooltipDesc::new(
            Rect::new(100.0, 100.0, 80.0, 32.0),
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            Vec2::new(120.0, 28.0),
        )
    }

    #[test]
    fn the_bubble_waits_for_the_delay() {
        let desc = desc();
        let mut state = TooltipState::new();
        assert!(!state.visible());
        assert!(!state.update(&desc, Some(7), 399.0));
        assert!(!state.visible());
        assert!(state.update(&desc, Some(7), 2.0));
        assert!(state.visible());
    }

    #[test]
    fn moving_to_another_trigger_restarts_the_timer() {
        let desc = desc();
        let mut state = TooltipState::new();
        state.update(&desc, Some(7), 399.0);
        assert!(!state.update(&desc, Some(8), 16.0));
        assert!(!state.visible());
        assert_eq!(state.hovered_ms(), 16.0);
    }

    #[test]
    fn leaving_the_trigger_hides_it_immediately() {
        let desc = desc();
        let mut state = TooltipState::new();
        state.update(&desc, Some(7), 500.0);
        assert!(state.visible());
        assert!(state.update(&desc, None, 16.0));
        assert!(!state.visible());
        assert_eq!(state.hovered_ms(), 0.0);
    }

    #[test]
    fn a_tooltip_never_receives_pointer_events() {
        let desc = desc();
        let (output, entry) = emit_tooltip(3, 2, &desc, ControlState::default());
        assert!(output.hit.is_none());
        assert!(!output.focusable);
        assert_eq!(entry.kind, OverlayKind::Tooltip);
        assert!(desc.viewport.contains_rect(&entry.bounds));
        assert!(output.primitives.is_empty());
        assert_eq!(output.surfaces.len(), 1);
    }

    #[test]
    fn win11_fluent_default_tokens_radius_shadow_and_asymmetric_padding() {
        use crate::surface_chrome::{SurfaceContext, SurfaceRole, SurfaceStyle};
        use crate::SceneCollector;
        use unbound_theme::ThemeKind;

        let d = desc();
        assert_eq!(d.radius, 4.0);
        assert_eq!(d.max_width, 320.0);
        assert_eq!(d.padding, TooltipPadding::new(9.0, 6.0, 9.0, 8.0));
        assert_eq!(d.padding.horizontal(), 18.0);
        assert_eq!(d.padding.vertical(), 14.0);

        let (output, entry) = emit_tooltip(10, 1, &d, ControlState::default());
        assert_eq!(entry.kind, OverlayKind::Tooltip);
        assert!(output.primitives.is_empty());
        assert_eq!(output.surfaces.len(), 1);

        let chrome = output.surfaces[0];
        assert_eq!(chrome.role, SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [TOOLTIP_RADIUS; 4]);
        assert_eq!(chrome.elevation_shadow, TOOLTIP_SHADOW);
        assert_eq!(chrome.border_width_override, Some(TOOLTIP_BORDER_WIDTH));
        assert!(chrome.fill_override.is_none());

        let mut acrylic = SceneCollector::default();
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        acrylic.push(10, emit_tooltip(10, 1, &d, ControlState::default()).0);
        assert_eq!(acrylic.backdrops.len(), 1);
        assert!(acrylic.primitives[0].opacity() < 1.0);
        assert_eq!(acrylic.primitives[0].border_width(), TOOLTIP_BORDER_WIDTH);

        let mut translucent = SceneCollector::default();
        translucent.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Translucent,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        translucent.push(10, emit_tooltip(10, 1, &d, ControlState::default()).0);
        assert!(translucent.backdrops.is_empty());
        assert!(translucent.primitives[0].opacity() < 1.0);

        let mut solid = SceneCollector::default();
        solid.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Solid,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        solid.push(10, emit_tooltip(10, 1, &d, ControlState::default()).0);
        assert!(solid.backdrops.is_empty());
        assert_eq!(solid.primitives[0].opacity(), 1.0);
        assert_ne!(solid.primitives[0].shadow_blur, 0);

        let mut flat = SceneCollector::default();
        flat.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        flat.push(10, emit_tooltip(10, 1, &d, ControlState::default()).0);
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].opacity(), 1.0);
        assert_eq!(flat.primitives[0].shadow_blur, 0);

        for ctx in [
            SurfaceContext {
                theme: ThemeKind::HighContrast,
                style: SurfaceStyle::Acrylic,
                system_transparency_enabled: true,
                ..SurfaceContext::default()
            },
            SurfaceContext {
                theme: ThemeKind::Dark,
                style: SurfaceStyle::Acrylic,
                system_transparency_enabled: false,
                ..SurfaceContext::default()
            },
        ] {
            let mut degraded = SceneCollector::default();
            degraded.set_surface_context(ctx);
            degraded.push(10, emit_tooltip(10, 1, &d, ControlState::default()).0);
            assert!(degraded.backdrops.is_empty());
            assert_eq!(degraded.primitives[0].opacity(), 1.0);
        }

        let (ov_out, ov_entry) = emit_tooltip_overlay(10, 1, &d, ControlState::default());
        assert_eq!(ov_entry.kind, OverlayKind::Tooltip);
        assert_eq!(ov_out.overlays.len(), 1);
        assert_eq!(ov_out.overlays[0].kind, OverlayKind::Tooltip);
        assert!(ov_out.overlays[0].surface_chrome.is_some());
        assert!(ov_out.overlays[0].hits.is_empty());
    }

    #[test]
    fn rich_tooltip_layout_applies_asymmetric_padding_and_strips_child_hits() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = Rect::new(300.0, 200.0, 80.0, 32.0);
        let content_size = Vec2::new(180.0, 44.0);
        let d = TooltipDesc::rich(anchor, viewport, content_size).with_label("Shortcut hint");

        assert_eq!(d.size, Vec2::new(180.0 + 18.0, 44.0 + 14.0));
        let layout = d.layout();
        assert_eq!(
            layout.content_rect.origin.x,
            layout.outer_rect.origin.x + 9.0
        );
        assert_eq!(
            layout.content_rect.origin.y,
            layout.outer_rect.origin.y + 6.0
        );
        assert_eq!(layout.content_rect.width(), 180.0);
        assert_eq!(layout.content_rect.height(), 44.0);

        let (output, entry) =
            d.render_with_content(42, 7, ControlState::default(), |content_r, z| {
                let mut child = WidgetOutput::default();
                child
                    .primitives
                    .push(crate::primitive::surface(content_r, 2.0, Token::CARD_BG, z));
                child.hit = Some(HitRegion::ui(99, u32::from(z), content_r));
                child
                    .sub_hits
                    .push(HitRegion::ui(100, u32::from(z), content_r));
                child.focusable = true;
                child
            });
        assert_eq!(entry.kind, OverlayKind::Tooltip);
        assert_eq!(output.surfaces.len(), 1, "1 SurfaceChrome::overlay shell");
        assert_eq!(
            output.primitives.len(),
            1,
            "1 rich child primitive"
        );
        assert!(output.hit.is_none());
        assert!(output.sub_hits.is_empty());
        assert!(!output.focusable);
    }

    #[test]
    fn the_bubble_flips_above_a_trigger_near_the_top() {
        let mut desc = desc();
        desc.anchor = Rect::new(100.0, 0.0, 80.0, 30.0);
        desc.placement = Placement::TopStart;
        let rect = desc.rect();
        assert!(rect.origin.y >= desc.viewport.origin.y);
        assert!(desc.viewport.contains_rect(&rect));
        assert_eq!(desc.chosen_placement(), Placement::BottomStart);
    }

    #[test]
    fn labeled_tooltip_never_overflows_any_window_corner() {
        let viewport = Rect::new(0.0, 0.0, 640.0, 480.0);
        let corners = [
            Rect::new(2.0, 2.0, 72.0, 28.0),
            Rect::new(566.0, 2.0, 72.0, 28.0),
            Rect::new(2.0, 450.0, 72.0, 28.0),
            Rect::new(566.0, 450.0, 72.0, 28.0),
        ];
        for anchor in corners {
            for placement in [
                Placement::Top,
                Placement::Bottom,
                Placement::Left,
                Placement::Right,
            ] {
                let t = TooltipDesc::labeled(anchor, viewport, "Auto-adjusted in-window tooltip")
                    .with_placement(placement);
                let r = t.rect();
                assert!(
                    viewport.contains_rect(&r),
                    "tooltip {r:?} overflowed viewport {viewport:?} at anchor {anchor:?}"
                );
            }
        }
    }

    #[test]
    fn warmup_window_skips_delay_for_adjacent_trigger_and_expires() {
        let desc = desc();
        let mut state = TooltipState::new().with_warmup_ms(TOOLTIP_WARMUP_MS);
        assert!(!state.update(&desc, Some(7), 200.0));
        assert!(!state.visible());
        assert_eq!(state.remaining_delay_ms(), Some(200.0));
        assert!(state.update(&desc, Some(7), 200.0));
        assert!(state.visible());
        assert_eq!(state.remaining_delay_ms(), None);

        assert!(state.update(&desc, None, 16.0));
        assert!(!state.visible());
        assert!(state.update(&desc, Some(8), 150.0));
        assert!(state.visible());

        assert!(state.update(&desc, None, 16.0));
        assert!(!state.visible());
        assert!(!state.update(&desc, None, 350.0));
        assert!(!state.update(&desc, Some(9), 16.0));
        assert!(!state.visible());
        assert!(state.update(&desc, Some(9), 390.0));
        assert!(state.visible());
    }

    #[test]
    fn shortcut_slot_reserves_non_overlapping_space_and_keeps_passthrough() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = Rect::new(100.0, 100.0, 40.0, 32.0);
        let d = TooltipDesc::labeled(anchor, viewport, "Command Palette")
            .with_shortcut_dialect(KeyDisplayDialect::Windows)
            .with_shortcut_str("Ctrl+Shift+P");

        assert_eq!(d.shortcut_variant, KbdVariant::Plain);
        assert_eq!(d.shortcut_size, KbdSize::Xs);
        assert!(d.size.x <= TOOLTIP_MAX_WIDTH);

        let sc = d.shortcut_layout(None).expect("shortcut layout present");
        assert!(!sc.stacked_below);
        assert!(sc.text_rect.max().x <= sc.hint_layout.bounds.origin.x + 0.5);

        let (output, entry) = emit_tooltip(50, 1, &d, ControlState::default());
        assert_eq!(entry.kind, OverlayKind::Tooltip);
        assert!(output.hit.is_none());
        assert!(output.sub_hits.is_empty());
        assert!(!output.focusable);
        assert_eq!(output.surfaces.len(), 1);
        assert!(!output.primitives.is_empty());
        let a11y_name = output.a11y.expect("a11y").label;
        assert!(a11y_name.contains("Command Palette"));
        assert!(a11y_name.contains("Ctrl+Shift+P"));
    }

    #[test]
    fn long_label_with_shortcut_stacks_below_within_max_width() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = Rect::new(100.0, 100.0, 40.0, 32.0);
        let long_text = "Toggle high-precision pixel grid snapping across all canvas layers";
        let d = TooltipDesc::labeled(anchor, viewport, long_text)
            .with_shortcut_dialect(KeyDisplayDialect::Windows)
            .with_shortcut_str("Ctrl+Alt+Shift+G");

        assert!(d.size.x <= TOOLTIP_MAX_WIDTH);
        let sc = d.shortcut_layout(None).expect("shortcut layout present");
        assert!(sc.stacked_below);
        assert!(sc.text_rect.max().y <= sc.hint_layout.bounds.origin.y + 0.5);
    }

    #[test]
    fn unbound_or_empty_shortcut_degrades_to_plain_tooltip() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
        let anchor = Rect::new(100.0, 100.0, 40.0, 32.0);
        let plain = TooltipDesc::labeled(anchor, viewport, "Save");
        let degraded = TooltipDesc::labeled(anchor, viewport, "Save").with_shortcut_opt(None);
        assert_eq!(plain.size, degraded.size);
        assert!(degraded.shortcut_layout(None).is_none());
        let (out, _) = emit_tooltip(51, 1, &degraded, ControlState::default());
        assert_eq!(out.surfaces.len(), 1);
        assert!(out.primitives.is_empty());
    }
}
