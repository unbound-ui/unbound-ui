
use core::ops::Range;

use rustc_hash::FxHashMap;
use unbound_a11y::A11yNode;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitLayer, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::alert::Severity;
use crate::copy_button::{
    NOTICE_COPY_BUTTON_SIZE, emit_compact_copy_button, format_copyable_notice_text,
};
use crate::icon_renderer::IconDrawCommand;
use crate::primitive::surface;
use crate::selectable_text::{SelectableTextLine, approx_char_advance};
use crate::shell::{WidgetIcon, push_widget_icon_command_with_opacity};
use crate::{
    ControlState, OverlayElevationTier, OverlaySurface, PointerPhase, SurfaceChrome,
    SurfaceOverride, WidgetOutput,
};

use accesskit::{Live, Role};
use unbound_math::Vec2;
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome, attach_notice_selection_highlights};

pub const TOAST_DURATION_MS: f32 = 4000.0;
pub const TOAST_SLIDE_IN: f32 = 16.0;
pub const TOAST_SLIDE_OUT: f32 = 12.0;
pub const TOAST_CLOSE_SIZE: f32 = 24.0;
pub const TOAST_CLOSE_ICON_SIZE: f32 = 12.0;
pub const TOAST_ACTION_SIZE: (f32, f32) = (76.0, 32.0);
pub const TOAST_RADIUS: f32 = 8.0;
pub const TOAST_CONTROL_RADIUS: f32 = 4.0;
pub const TOAST_ICON_SIZE: f32 = 16.0;
pub const TOAST_COMPACT_HEIGHT: f32 = 48.0;
pub const TOAST_MIN_MULTI_HEIGHT: f32 = 68.0;
pub const TOAST_DEFAULT_MAX_VISIBLE: usize = 3;
pub const TOAST_WIDTH: f32 = 360.0;
pub const TOAST_COLLAPSED_MAX_HEIGHT: f32 = 168.0;
pub const TOAST_EXPANDED_MAX_HEIGHT: f32 = 280.0;
pub const TOAST_COLLAPSED_MAX_LINES: usize = 4;
pub const TOAST_DETAILS_ONLY_CHARS: usize = 1200;
pub const TOAST_MORE_ROW_HEIGHT: f32 = 26.0;
pub const TOAST_EXPAND_ROW_HEIGHT: f32 = 24.0;
pub const TOAST_SCROLLBAR_WIDTH: f32 = 3.0;
pub const TOAST_WHEEL_STEP: f32 = TOAST_BODY_LINE_HEIGHT * 3.0;

const TOAST_PAD_X: f32 = 16.0;
const TOAST_PAD_Y: f32 = 12.0;
const TOAST_ICON_GAP: f32 = 10.0;
const TOAST_TITLE_SIZE: f32 = 13.5;
const TOAST_BODY_SIZE: f32 = 12.0;
const TOAST_TITLE_LINE_HEIGHT: f32 = 18.0;
const TOAST_BODY_LINE_HEIGHT: f32 = 16.0;
const TOAST_TITLE_BODY_GAP: f32 = 2.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToastControlStates {
    pub card: ControlState,
    pub close: ControlState,
    pub copy: ControlState,
    pub action: ControlState,
    pub details: ControlState,
    pub expand: ControlState,
}

impl ToastControlStates {
    #[must_use]
    pub const fn card_only(card: ControlState) -> Self {
        let child = ControlState {
            phase: PointerPhase::Idle,
            focused: false,
            focus_visible: false,
            disabled: card.disabled,
            selected: false,
        };
        Self {
            card,
            close: child,
            copy: child,
            action: child,
            details: child,
            expand: child,
        }
    }

    #[must_use]
    pub const fn with_close(mut self, close: ControlState) -> Self {
        self.close = close;
        self
    }

    #[must_use]
    pub const fn with_expand(mut self, expand: ControlState) -> Self {
        self.expand = expand;
        self
    }

    #[must_use]
    pub const fn with_details(mut self, details: ControlState) -> Self {
        self.details = details;
        self
    }

    #[must_use]
    pub const fn with_copy(mut self, copy: ControlState) -> Self {
        self.copy = copy;
        self
    }

    #[must_use]
    pub const fn with_action(mut self, action: ControlState) -> Self {
        self.action = action;
        self
    }
}

impl From<ControlState> for ToastControlStates {
    fn from(card: ControlState) -> Self {
        Self::card_only(card)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastLifecycle {
    #[default]
    Active,
    Dismissing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastAnchor {
    TopStart,
    TopEnd,
    BottomStart,
    #[default]
    BottomEnd,
}

impl ToastAnchor {
    #[must_use]
    pub const fn slide_sign(self) -> f32 {
        match self {
            Self::TopStart | Self::TopEnd => -1.0,
            Self::BottomStart | Self::BottomEnd => 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ToastSpring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl ToastSpring {
    #[must_use]
    pub fn new(value: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
        }
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if dt <= 0.0 {
            return false;
        }
        let dt = dt.min(0.05);
        let before = self.value;
        let force = (self.target - self.value) * 260.0;
        self.velocity = (self.velocity + force * dt) * (-26.0 * dt).exp();
        self.value += self.velocity * dt;
        if (self.target - self.value).abs() < 0.001 && self.velocity.abs() < 0.01 {
            self.value = self.target;
            self.velocity = 0.0;
        }
        (self.value - before).abs() > f32::EPSILON
    }

    #[must_use]
    pub fn settled(&self) -> bool {
        (self.target - self.value).abs() < 0.001 && self.velocity.abs() < 0.01
    }
}

#[must_use]
pub const fn severity_duration_ms(severity: Severity) -> f32 {
    match severity {
        Severity::Info | Severity::Success => 4000.0,
        Severity::Warning => 6000.0,
        Severity::Error => 8000.0,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToastEntry {
    pub id: u64,
    pub title: String,
    pub message: String,
    pub severity: Severity,
    pub icon: WidgetIcon,
    pub duration_ms: f32,
    pub remaining_ms: f32,
    pub action_label: Option<String>,
    pub details_label: Option<String>,
    pub expanded: bool,
    pub body_scroll_y: f32,
    pub copyable: bool,
    pub copied: bool,
    pub lifecycle: ToastLifecycle,
    pub anchor: ToastAnchor,
    pub dedup_key: Option<String>,
    pub duplicate_count: u32,
    pub y_spring: ToastSpring,
    pub opacity_spring: ToastSpring,
    pub layout_y_spring: ToastSpring,
    pub last_slot_y: Option<f32>,
    pub surface_override: Option<SurfaceOverride>,
    pub control_states: Option<ToastControlStates>,
}

impl ToastEntry {
    #[must_use]
    pub fn new(id: u64, title: impl Into<String>, severity: Severity) -> Self {
        let duration_ms = severity_duration_ms(severity);
        Self {
            id,
            title: title.into(),
            message: String::new(),
            severity,
            icon: WidgetIcon::None,
            duration_ms,
            remaining_ms: duration_ms,
            action_label: None,
            details_label: None,
            expanded: false,
            body_scroll_y: 0.0,
            copyable: false,
            copied: false,
            lifecycle: ToastLifecycle::Active,
            anchor: ToastAnchor::BottomEnd,
            dedup_key: None,
            duplicate_count: 1,
            y_spring: ToastSpring {
                value: TOAST_SLIDE_IN,
                velocity: 0.0,
                target: 0.0,
            },
            opacity_spring: ToastSpring {
                value: 0.0,
                velocity: 0.0,
                target: 1.0,
            },
            layout_y_spring: ToastSpring::new(0.0),
            last_slot_y: None,
            surface_override: None,
            control_states: None,
        }
    }

    #[must_use]
    pub const fn with_anchor(mut self, anchor: ToastAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub const fn with_control_states(mut self, control_states: ToastControlStates) -> Self {
        self.control_states = Some(control_states);
        self
    }

    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }

    #[must_use]
    pub fn with_action(mut self, label: impl Into<String>) -> Self {
        self.action_label = Some(label.into());
        self
    }

    #[must_use]
    pub fn with_details(mut self, label: impl Into<String>) -> Self {
        self.details_label = Some(label.into());
        self
    }

    #[must_use]
    pub const fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn toggle_expanded(&mut self) {
        self.expanded = !self.expanded;
        if !self.expanded {
            self.body_scroll_y = 0.0;
        }
    }

    #[must_use]
    pub fn with_duration(mut self, duration_ms: f32) -> Self {
        self.duration_ms = duration_ms.max(0.0);
        self.remaining_ms = self.duration_ms;
        self
    }

    #[must_use]
    pub fn persistent(mut self) -> Self {
        self.duration_ms = 0.0;
        self.remaining_ms = 0.0;
        self
    }

    #[must_use]
    pub fn with_dedup_key(mut self, key: impl Into<String>) -> Self {
        self.dedup_key = Some(key.into());
        self
    }

    #[must_use]
    pub const fn copyable(mut self, copyable: bool) -> Self {
        self.copyable = copyable;
        self
    }

    #[must_use]
    pub const fn with_copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    #[must_use]
    pub fn is_persistent(&self) -> bool {
        self.duration_ms <= 0.0
            || self.action_label.is_some()
            || (self.expanded && self.severity == Severity::Error)
    }

    #[must_use]
    pub fn is_expandable_for_width(&self, card_width: f32) -> bool {
        if self.message.is_empty() || self.is_details_only() {
            return false;
        }
        self.estimated_body_lines(card_width) > TOAST_COLLAPSED_MAX_LINES
    }

    #[must_use]
    pub fn is_expandable(&self) -> bool {
        self.is_expandable_for_width(TOAST_WIDTH)
    }

    #[must_use]
    pub fn is_details_only(&self) -> bool {
        self.message.chars().count() > TOAST_DETAILS_ONLY_CHARS
    }

    #[must_use]
    pub fn body_line_ranges(&self, content_width: f32) -> Vec<Range<usize>> {
        wrap_notice_ranges(&self.message, TOAST_BODY_SIZE, content_width)
    }

    #[must_use]
    pub fn estimated_body_lines(&self, card_width: f32) -> usize {
        if self.message.is_empty() {
            return 0;
        }
        let probe = Rect::new(0.0, 0.0, card_width.max(120.0), TOAST_COMPACT_HEIGHT);
        let content_width = self.content_rect(probe).size.x.max(40.0);
        self.body_line_ranges(content_width).len()
    }

    #[must_use]
    pub fn max_height(&self, viewport_height: f32) -> f32 {
        if self.expanded {
            TOAST_EXPANDED_MAX_HEIGHT.min((viewport_height.max(0.0) * 0.4).max(120.0))
        } else {
            TOAST_COLLAPSED_MAX_HEIGHT
        }
    }

    #[must_use]
    pub fn details_rect(&self, rect: Rect) -> Option<Rect> {
        self.details_label.as_ref().map(|_| {
            let trailing_left = self.action_rect(rect).map_or_else(
                || {
                    self.copy_rect(rect)
                        .map_or_else(|| self.close_rect(rect).origin.x, |c| c.origin.x)
                },
                |a| a.origin.x,
            );
            let w = 76.0_f32.min((rect.width() * 0.4).max(48.0));
            let h = TOAST_ACTION_SIZE
                .1
                .min((rect.height() - 12.0).max(24.0))
                .min(rect.height().max(16.0));
            Rect::new(
                (trailing_left - 8.0 - w).max(rect.origin.x + TOAST_PAD_X),
                rect.origin.y + (rect.height() - h) * 0.5,
                w,
                h,
            )
        })
    }

    #[must_use]
    pub fn body_rect(&self, rect: Rect) -> Rect {
        let content = self.content_rect(rect);
        let body_top = content.origin.y + TOAST_TITLE_LINE_HEIGHT + TOAST_TITLE_BODY_GAP;
        let reserved = if self.is_expandable_for_width(rect.width()) {
            TOAST_EXPAND_ROW_HEIGHT
        } else {
            0.0
        };
        let body_bottom = (content.max().y - reserved).max(body_top);
        let collapsed_limit = TOAST_COLLAPSED_MAX_LINES as f32 * TOAST_BODY_LINE_HEIGHT;
        let body_height = if self.expanded {
            (body_bottom - body_top).max(0.0)
        } else {
            (body_bottom - body_top).min(collapsed_limit).max(0.0)
        };
        Rect::new(content.origin.x, body_top, content.width(), body_height)
    }

    #[must_use]
    pub fn expand_rect(&self, rect: Rect) -> Option<Rect> {
        if !self.is_expandable_for_width(rect.width()) {
            return None;
        }
        let content = self.content_rect(rect);
        let body = self.body_rect(rect);
        Some(Rect::new(
            (content.max().x - 48.0).max(content.origin.x),
            (body.max().y - TOAST_EXPAND_ROW_HEIGHT).max(content.origin.y),
            48.0,
            TOAST_EXPAND_ROW_HEIGHT,
        ))
    }

    #[must_use]
    pub fn expand_label(&self) -> &'static str {
        if self.expanded { "Collapse" } else { "Expand" }
    }

    #[must_use]
    pub fn wrapped_selectable_lines(
        &self,
        rect: Rect,
        scroll: f32,
    ) -> (String, Vec<SelectableTextLine>) {
        let title = self.display_title();
        let full_text = format_copyable_notice_text(&title, &self.message);
        let content = self.content_rect(rect);
        let body = self.body_rect(rect);
        let mut lines = Vec::new();
        let mut body_offset = 0usize;
        if !title.is_empty() {
            lines.push(SelectableTextLine::new(
                0..title.len(),
                Rect::new(
                    content.origin.x,
                    content.origin.y,
                    content.width(),
                    TOAST_TITLE_LINE_HEIGHT,
                ),
                TOAST_TITLE_SIZE,
                600,
            ));
            body_offset = title.len() + 1;
        }
        if self.message.is_empty() {
            return (full_text, lines);
        }
        let scroll = scroll.max(0.0);
        let limit = if self.expanded {
            usize::MAX
        } else {
            TOAST_COLLAPSED_MAX_LINES
        };
        for (index, range) in self
            .body_line_ranges(body.width())
            .into_iter()
            .take(limit)
            .enumerate()
        {
            let top = body.origin.y + index as f32 * TOAST_BODY_LINE_HEIGHT;
            if self.expanded {
                let shifted_top = top - scroll;
                if shifted_top < body.origin.y - 0.5
                    || shifted_top + TOAST_BODY_LINE_HEIGHT > body.max().y + 0.5
                {
                    continue;
                }
            }
            lines.push(SelectableTextLine::new(
                body_offset + range.start..body_offset + range.end,
                Rect::new(
                    content.origin.x,
                    top,
                    content.width(),
                    TOAST_BODY_LINE_HEIGHT,
                ),
                TOAST_BODY_SIZE,
                400,
            ));
        }
        (full_text, lines)
    }

    #[must_use]
    pub fn effective_body_scroll(&self, state_scroll: Option<f32>, rect: Rect) -> f32 {
        if !self.expanded {
            return 0.0;
        }
        state_scroll
            .unwrap_or(self.body_scroll_y)
            .clamp(0.0, self.max_body_scroll(rect))
    }

    #[must_use]
    pub fn max_body_scroll(&self, rect: Rect) -> f32 {
        if !self.expanded || self.is_details_only() {
            return 0.0;
        }
        let content_width = self.content_rect(rect).width().max(1.0);
        let body_height =
            self.body_line_ranges(content_width).len() as f32 * TOAST_BODY_LINE_HEIGHT;
        (body_height - self.body_rect(rect).height()).max(0.0)
    }

    pub fn scroll_body_by(&mut self, delta: f32, rect: Rect) -> bool {
        if !self.expanded || self.is_details_only() {
            return false;
        }
        let max = self.max_body_scroll(rect);
        let next = clamped_body_scroll(self.body_scroll_y, delta, max);
        let changed = (next - self.body_scroll_y).abs() > f32::EPSILON;
        self.body_scroll_y = next;
        changed || max > 0.0
    }

    #[must_use]
    pub const fn is_dismissing(&self) -> bool {
        matches!(self.lifecycle, ToastLifecycle::Dismissing)
    }

    #[must_use]
    pub fn opacity(&self) -> f32 {
        self.opacity_spring.value.clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn progress(&self) -> f32 {
        if self.is_persistent() {
            return 0.0;
        }
        (1.0 - self.remaining_ms / self.duration_ms).clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn display_title(&self) -> String {
        if self.duplicate_count > 1 {
            format!("{} (×{})", self.title, self.duplicate_count)
        } else {
            self.title.clone()
        }
    }

    #[must_use]
    pub const fn default_severity_icon(&self) -> FluentIcon {
        match self.severity {
            Severity::Info => FluentIcon::Info,
            Severity::Success => FluentIcon::Check,
            Severity::Warning => FluentIcon::Warning,
            Severity::Error => FluentIcon::Error,
        }
    }

    pub fn begin_dismiss(&mut self) {
        self.lifecycle = ToastLifecycle::Dismissing;
        self.opacity_spring.target = 0.0;
        self.y_spring.target = TOAST_SLIDE_OUT;
    }

    pub fn tick(&mut self, dt_ms: f32) -> bool {
        if self.is_persistent() || self.is_dismissing() || dt_ms <= 0.0 {
            return false;
        }
        self.remaining_ms = (self.remaining_ms - dt_ms).max(0.0);
        self.remaining_ms <= 0.0
    }

    #[must_use]
    pub fn copy_text(&self) -> String {
        format_copyable_notice_text(&self.title, &self.message)
    }

    #[must_use]
    pub fn close_rect(&self, rect: Rect) -> Rect {
        let size = TOAST_CLOSE_SIZE.min(rect.height().max(16.0));
        Rect::new(
            rect.max().x - 8.0 - size,
            rect.origin.y + (rect.height() - size) * 0.5,
            size,
            size,
        )
    }

    #[must_use]
    pub fn copy_rect(&self, rect: Rect) -> Option<Rect> {
        self.copyable.then(|| {
            let size = NOTICE_COPY_BUTTON_SIZE.min(rect.height().max(16.0));
            let close = self.close_rect(rect);
            Rect::new(
                (close.origin.x - 4.0 - size).max(rect.origin.x),
                rect.origin.y + (rect.height() - size) * 0.5,
                size,
                size,
            )
        })
    }

    #[must_use]
    pub fn action_rect(&self, rect: Rect) -> Option<Rect> {
        self.action_label.as_ref().map(|_| {
            let trailing_left = self
                .copy_rect(rect)
                .map_or_else(|| self.close_rect(rect).origin.x, |c| c.origin.x);
            let h = TOAST_ACTION_SIZE
                .1
                .min((rect.height() - 12.0).max(24.0))
                .min(rect.height().max(16.0));
            let w = TOAST_ACTION_SIZE.0;
            Rect::new(
                (trailing_left - 8.0 - w).max(rect.origin.x + TOAST_PAD_X),
                rect.origin.y + (rect.height() - h) * 0.5,
                w,
                h,
            )
        })
    }

    #[must_use]
    pub fn icon_rect(&self, rect: Rect) -> Rect {
        Rect::new(
            rect.origin.x + TOAST_PAD_X,
            rect.origin.y + (rect.height() - TOAST_ICON_SIZE) * 0.5,
            TOAST_ICON_SIZE,
            TOAST_ICON_SIZE,
        )
    }

    #[must_use]
    pub fn content_rect(&self, rect: Rect) -> Rect {
        let left = rect.origin.x + TOAST_PAD_X + TOAST_ICON_SIZE + TOAST_ICON_GAP;
        let mut right = self.close_rect(rect).origin.x - 10.0;
        if let Some(copy) = self.copy_rect(rect) {
            right = right.min(copy.origin.x - 8.0);
        }
        if let Some(action) = self.action_rect(rect) {
            right = right.min(action.origin.x - 8.0);
        }
        if let Some(details) = self.details_rect(rect) {
            right = right.min(details.origin.x - 8.0);
        }
        let origin_x = left.min(right).max(rect.origin.x);
        let pad_y = TOAST_PAD_Y.min((rect.height() * 0.25).max(0.0));
        Rect::new(
            origin_x,
            rect.origin.y + pad_y,
            (right - origin_x).max(0.0),
            (rect.size.y - pad_y * 2.0).max(0.0),
        )
    }

    #[must_use]
    pub fn measure_height_with<F>(&self, card_width: f32, mut measure_block: F) -> f32
    where
        F: FnMut(&str, f32, f32) -> f32,
    {
        let probe = Rect::new(0.0, 0.0, card_width.max(120.0), TOAST_COMPACT_HEIGHT);
        let content_width = self.content_rect(probe).size.x.max(40.0);
        let title = self.display_title();
        if self.message.is_empty() {
            let title_h =
                measure_block(&title, TOAST_TITLE_SIZE, content_width).max(TOAST_TITLE_LINE_HEIGHT);
            if title_h <= TOAST_TITLE_LINE_HEIGHT + 2.0 {
                TOAST_COMPACT_HEIGHT
            } else {
                (title_h + TOAST_PAD_Y * 2.0)
                    .max(TOAST_COMPACT_HEIGHT)
                    .ceil()
            }
        } else {
            let title_h =
                measure_block(&title, TOAST_TITLE_SIZE, content_width).max(TOAST_TITLE_LINE_HEIGHT);
            let body_h = measure_block(&self.message, TOAST_BODY_SIZE, content_width)
                .max(TOAST_BODY_LINE_HEIGHT);
            let feedback_row = if self.is_expandable_for_width(card_width) {
                TOAST_EXPAND_ROW_HEIGHT
            } else {
                0.0
            };
            let total = TOAST_PAD_Y * 2.0 + title_h + TOAST_TITLE_BODY_GAP + body_h + feedback_row;
            total.max(TOAST_MIN_MULTI_HEIGHT).ceil()
        }
    }

    #[must_use]
    pub fn estimated_height(&self, card_width: f32) -> f32 {
        self.measure_height_with(card_width, estimate_wrapped_text_height)
    }

    #[must_use]
    pub fn clamped_height_with<F>(
        &self,
        card_width: f32,
        viewport_height: f32,
        measure_block: F,
    ) -> f32
    where
        F: FnMut(&str, f32, f32) -> f32,
    {
        self.measure_height_with(card_width, measure_block)
            .min(self.max_height(viewport_height))
            .max(TOAST_COMPACT_HEIGHT)
    }

    #[must_use]
    pub fn estimated_height_clamped(&self, card_width: f32, viewport_height: f32) -> f32 {
        self.clamped_height_with(card_width, viewport_height, estimate_wrapped_text_height)
    }
}

#[must_use]
pub fn clamped_body_scroll(current: f32, delta: f32, max: f32) -> f32 {
    (current + delta).clamp(0.0, max.max(0.0))
}

fn wrap_notice_ranges(text: &str, font_size: f32, max_width: f32) -> Vec<Range<usize>> {
    if text.is_empty() {
        return Vec::new();
    }
    let limit = max_width.max(1.0);
    let mut ranges = Vec::new();
    let mut line_start = 0usize;
    let mut line_width = 0.0_f32;
    let mut last_break: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if ch == '\n' {
            ranges.push(line_start..idx);
            line_start = idx + ch.len_utf8();
            line_width = 0.0;
            last_break = None;
            continue;
        }
        let advance = approx_char_advance(ch, font_size);
        if line_width + advance > limit && idx > line_start {
            let brk = last_break.filter(|b| *b > line_start).unwrap_or(idx);
            ranges.push(line_start..brk);
            line_start = brk;
            line_width = text
                .get(line_start..idx)
                .unwrap_or("")
                .chars()
                .map(|c| approx_char_advance(c, font_size))
                .sum();
            last_break = None;
        }
        line_width += advance;
        if ch.is_whitespace() {
            last_break = Some(idx + ch.len_utf8());
        }
    }
    ranges.push(line_start..text.len());
    ranges
}

fn estimate_wrapped_text_height(text: &str, font_size: f32, max_width: f32) -> f32 {
    if font_size >= 13.0 {
        if text.is_empty() {
            return TOAST_TITLE_LINE_HEIGHT;
        }
        let avg_char_w = (font_size * 0.56).max(1.0);
        let chars_per_line = (max_width / avg_char_w).floor().max(1.0) as usize;
        let mut lines: usize = 0;
        for raw_line in text.split('\n') {
            let char_count = raw_line.chars().count();
            if char_count == 0 {
                lines = lines.saturating_add(1);
            } else {
                lines = lines.saturating_add(char_count.div_ceil(chars_per_line));
            }
        }
        return (lines.max(1) as f32) * TOAST_TITLE_LINE_HEIGHT;
    }
    (wrap_notice_ranges(text, font_size, max_width).len().max(1) as f32) * TOAST_BODY_LINE_HEIGHT
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToastTick {
    pub expired: Vec<u64>,
    pub animating: bool,
}

#[derive(Clone, Debug)]
pub struct ToastStack {
    entries: Vec<ToastEntry>,
    dismissing_slots: FxHashMap<u64, usize>,
    hovered: bool,
    selection_active: bool,
    window_focused: bool,
    max_visible: usize,
    dedup_by_content: bool,
}

impl Default for ToastStack {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            dismissing_slots: FxHashMap::default(),
            hovered: false,
            selection_active: false,
            window_focused: true,
            max_visible: TOAST_DEFAULT_MAX_VISIBLE,
            dedup_by_content: false,
        }
    }
}

pub const TOAST_STACK_EXCLUDES_LAYOUT_TRANSITION: bool = true;

impl ToastStack {
    #[must_use]
    pub const fn uses_layout_transition() -> bool {
        !TOAST_STACK_EXCLUDES_LAYOUT_TRANSITION
    }

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn with_max_visible(mut self, max_visible: usize) -> Self {
        self.max_visible = if max_visible == 0 { 1 } else { max_visible };
        self
    }

    #[must_use]
    pub const fn with_dedup_by_content(mut self, enabled: bool) -> Self {
        self.dedup_by_content = enabled;
        self
    }

    #[must_use]
    pub const fn max_visible(&self) -> usize {
        self.max_visible
    }

    pub fn push(&mut self, entry: ToastEntry) {
        if let Some(existing) = self.find_dedup_match_mut(&entry) {
            existing.duplicate_count = existing.duplicate_count.saturating_add(1);
            if !existing.is_persistent() {
                existing.remaining_ms = existing.duration_ms;
            }
            if entry.action_label.is_some() {
                existing.action_label = entry.action_label;
            }
            if entry.details_label.is_some() {
                existing.details_label = entry.details_label;
            }
            return;
        }

        self.dismissing_slots.remove(&entry.id);
        self.entries.push(entry);
    }

    fn find_dedup_match_mut(&mut self, incoming: &ToastEntry) -> Option<&mut ToastEntry> {
        if let Some(ref key) = incoming.dedup_key {
            return self
                .entries
                .iter_mut()
                .find(|e| !e.is_dismissing() && e.dedup_key.as_deref() == Some(key.as_str()));
        }
        if self.dedup_by_content {
            return self.entries.iter_mut().find(|e| {
                !e.is_dismissing()
                    && e.dedup_key.is_none()
                    && e.title == incoming.title
                    && e.message == incoming.message
                    && e.severity == incoming.severity
            });
        }
        None
    }

    pub fn dismiss(&mut self, id: u64) -> bool {
        let Some(idx) = self
            .entries
            .iter()
            .position(|e| e.id == id && !e.is_dismissing())
        else {
            return false;
        };

        if let Some(slot_index) = self.render_slot_index(id) {
            self.entries[idx].begin_dismiss();
            self.dismissing_slots.insert(id, slot_index);
        } else {
            self.entries.remove(idx);
            self.dismissing_slots.remove(&id);
        }
        true
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        self.dismissing_slots.remove(&id);
        before != self.entries.len()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.dismissing_slots.clear();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn active_len(&self) -> usize {
        self.entries.iter().filter(|e| !e.is_dismissing()).count()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn entries(&self) -> &[ToastEntry] {
        &self.entries
    }

    #[must_use]
    pub fn entry(&self, id: u64) -> Option<&ToastEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    #[must_use]
    pub fn paused(&self) -> bool {
        self.hovered || self.selection_active || !self.window_focused
    }

    #[must_use]
    pub const fn window_focused(&self) -> bool {
        self.window_focused
    }

    pub fn set_window_focused(&mut self, focused: bool) -> bool {
        let changed = self.window_focused != focused;
        self.window_focused = focused;
        changed
    }

    #[must_use]
    pub fn visible_entries(&self) -> Vec<&ToastEntry> {
        let active: Vec<&ToastEntry> = self
            .entries
            .iter()
            .filter(|entry| !entry.is_dismissing())
            .collect();
        let start = active.len().saturating_sub(self.max_visible);
        active[start..].to_vec()
    }

    #[must_use]
    pub fn render_entries(&self) -> Vec<&ToastEntry> {
        let cap = self.max_visible;
        let mut dismissing: Vec<(usize, usize, &ToastEntry)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.is_dismissing())
            .map(|(order, entry)| {
                let slot_idx = self
                    .dismissing_slots
                    .get(&entry.id)
                    .copied()
                    .unwrap_or(usize::MAX);
                (slot_idx, order, entry)
            })
            .collect();
        dismissing.sort_by_key(|&(slot_idx, order, _)| (slot_idx, order));
        dismissing.truncate(cap);

        let active: Vec<&ToastEntry> = self
            .entries
            .iter()
            .filter(|entry| !entry.is_dismissing())
            .collect();
        let available_active = cap.saturating_sub(dismissing.len());
        let active_start = active.len().saturating_sub(available_active);
        let selected_active = &active[active_start..];

        let total = (dismissing.len() + selected_active.len()).min(cap);
        let mut slots: Vec<Option<&ToastEntry>> = vec![None; total];
        let mut overflow = Vec::new();

        for (desired_slot, _, entry) in dismissing {
            if desired_slot < total && slots[desired_slot].is_none() {
                slots[desired_slot] = Some(entry);
            } else {
                overflow.push(entry);
            }
        }
        for entry in overflow {
            if let Some(slot) = slots.iter_mut().rev().find(|slot| slot.is_none()) {
                *slot = Some(entry);
            }
        }

        let mut active_iter = selected_active.iter().copied();
        for slot in &mut slots {
            if slot.is_none() {
                *slot = active_iter.next();
            }
        }

        slots.into_iter().flatten().collect()
    }

    fn render_slot_index(&self, id: u64) -> Option<usize> {
        self.render_entries()
            .into_iter()
            .position(|entry| entry.id == id)
    }

    #[must_use]
    pub fn hidden_count(&self) -> usize {
        let dismissing_count = self
            .entries
            .iter()
            .filter(|entry| entry.is_dismissing())
            .count();
        let active_cap = self.max_visible.saturating_sub(dismissing_count);
        self.active_len().saturating_sub(active_cap)
    }

    #[must_use]
    pub const fn hovered(&self) -> bool {
        self.hovered
    }

    #[must_use]
    pub const fn selection_active(&self) -> bool {
        self.selection_active
    }

    pub fn set_hovered(&mut self, hovered: bool) -> bool {
        let changed = self.hovered != hovered;
        self.hovered = hovered;
        changed
    }

    pub fn set_selection_active(&mut self, active: bool) -> bool {
        let changed = self.selection_active != active;
        self.selection_active = active;
        changed
    }

    pub fn sync_layout_targets_by_id(&mut self, slots: &[(u64, Rect)], policy: MotionPolicy) {
        let snap_move = policy.should_snap_for(MotionCategory::Movement, false);
        for &(id, slot) in slots {
            if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
                if let Some(prev_y) = entry.last_slot_y {
                    let delta = prev_y - slot.origin.y;
                    if delta.abs() > f32::EPSILON {
                        if snap_move {
                            entry.layout_y_spring.value = 0.0;
                            entry.layout_y_spring.velocity = 0.0;
                        } else {
                            entry.layout_y_spring.value += delta;
                        }
                        entry.layout_y_spring.target = 0.0;
                    }
                }
                entry.last_slot_y = Some(slot.origin.y);
            }
        }
    }

    pub fn sync_layout_targets(&mut self, slots: &[Rect], policy: MotionPolicy) {
        let target_ids: Vec<u64> = self
            .render_entries()
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        let pairs: Vec<(u64, Rect)> = target_ids.into_iter().zip(slots.iter().copied()).collect();
        self.sync_layout_targets_by_id(&pairs, policy);
    }

    pub fn tick(&mut self, dt_ms: f32, policy: MotionPolicy) -> ToastTick {
        let dt = dt_ms.max(0.0);
        let dt_s = dt / 1000.0;
        let snap_fade = policy.should_snap_for(MotionCategory::SurfaceFade, false);
        let snap_move = policy.should_snap_for(MotionCategory::Movement, false);
        let fade_dt_s = policy.effective_dt_for(MotionCategory::SurfaceFade, dt_s);
        let move_dt_s = policy.effective_dt_for(MotionCategory::Movement, dt_s);

        let mut instant_expired = Vec::new();
        if !self.paused() {
            let visible_slots: FxHashMap<u64, usize> = self
                .render_entries()
                .into_iter()
                .enumerate()
                .map(|(slot_idx, entry)| (entry.id, slot_idx))
                .collect();
            for entry in &mut self.entries {
                if entry.expanded {
                    continue;
                }
                if entry.tick(dt) {
                    if let Some(&slot_index) = visible_slots.get(&entry.id) {
                        entry.begin_dismiss();
                        self.dismissing_slots.insert(entry.id, slot_index);
                    } else {
                        instant_expired.push(entry.id);
                    }
                }
            }
        }

        let mut animating = false;
        for entry in &mut self.entries {
            if snap_move {
                entry.y_spring.value = 0.0;
                entry.y_spring.velocity = 0.0;
                entry.y_spring.target = 0.0;
                entry.layout_y_spring.value = 0.0;
                entry.layout_y_spring.velocity = 0.0;
                entry.layout_y_spring.target = 0.0;
            } else {
                if entry.y_spring.step(move_dt_s) {
                    animating = true;
                }
                if entry.layout_y_spring.step(move_dt_s) {
                    animating = true;
                }
                if !entry.y_spring.settled() || !entry.layout_y_spring.settled() {
                    animating = true;
                }
            }

            if snap_fade {
                entry.opacity_spring.value = entry.opacity_spring.target;
                entry.opacity_spring.velocity = 0.0;
            } else {
                if entry.opacity_spring.step(fade_dt_s) {
                    animating = true;
                }
                if !entry.opacity_spring.settled() {
                    animating = true;
                }
            }
        }

        let mut expired = instant_expired;
        for entry in &self.entries {
            if entry.is_dismissing() {
                let fade_done = if snap_fade {
                    entry.opacity_spring.value <= 0.01
                } else {
                    entry.opacity_spring.settled() && entry.opacity_spring.value <= 0.01
                };
                let move_done = snap_move || entry.y_spring.settled();
                if fade_done && move_done {
                    expired.push(entry.id);
                }
            }
        }
        if !expired.is_empty() {
            self.entries.retain(|entry| !expired.contains(&entry.id));
            for id in &expired {
                self.dismissing_slots.remove(id);
            }
        }

        ToastTick { expired, animating }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToastLayout {
    pub viewport: Rect,
    pub width: f32,
    pub gap: f32,
    pub margin: f32,
    pub margin_y: Option<f32>,
    pub anchor: ToastAnchor,
}

impl ToastLayout {
    #[must_use]
    pub fn new(viewport: Rect, width: f32) -> Self {
        Self {
            viewport,
            width,
            gap: 8.0,
            margin: 16.0,
            margin_y: None,
            anchor: ToastAnchor::BottomEnd,
        }
    }

    #[must_use]
    pub const fn with_anchor(mut self, anchor: ToastAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    #[must_use]
    pub const fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    #[must_use]
    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self.margin_y = None;
        self
    }

    #[must_use]
    pub const fn with_vertical_margin(mut self, vertical: f32) -> Self {
        self.margin_y = Some(vertical);
        self
    }

    #[must_use]
    pub const fn with_margin_xy(mut self, horizontal: f32, vertical: f32) -> Self {
        self.margin = horizontal;
        self.margin_y = Some(vertical);
        self
    }

    #[must_use]
    pub const fn horizontal_margin(&self) -> f32 {
        self.margin
    }

    #[must_use]
    pub const fn vertical_margin(&self) -> f32 {
        match self.margin_y {
            Some(y) => y,
            None => self.margin,
        }
    }

    #[must_use]
    pub fn slots_for_heights(&self, heights: &[f32]) -> Vec<Rect> {
        let margin_x = self.horizontal_margin();
        let margin_y = self.vertical_margin();
        let x = match self.anchor {
            ToastAnchor::TopStart | ToastAnchor::BottomStart => {
                (self.viewport.origin.x + margin_x).min(self.viewport.max().x)
            }
            ToastAnchor::TopEnd | ToastAnchor::BottomEnd => {
                (self.viewport.max().x - margin_x - self.width).max(self.viewport.origin.x)
            }
        };
        let mut rects = Vec::with_capacity(heights.len());
        match self.anchor {
            ToastAnchor::BottomStart | ToastAnchor::BottomEnd => {
                let mut cursor_y = self.viewport.max().y - margin_y;
                for &raw_h in heights {
                    let h = raw_h.max(1.0);
                    let y = (cursor_y - h).max(self.viewport.origin.y);
                    rects.push(Rect::new(x, y, self.width, h));
                    cursor_y -= h + self.gap;
                }
            }
            ToastAnchor::TopStart | ToastAnchor::TopEnd => {
                let mut cursor_y = self.viewport.origin.y + margin_y;
                for &raw_h in heights {
                    let h = raw_h.max(1.0);
                    let max_y = (self.viewport.max().y - h).max(self.viewport.origin.y);
                    let y = cursor_y.min(max_y);
                    rects.push(Rect::new(x, y, self.width, h));
                    cursor_y += h + self.gap;
                }
            }
        }
        rects
    }

    #[must_use]
    pub fn slots_for_entries(&self, entries: &[ToastEntry]) -> Vec<Rect> {
        let heights: Vec<f32> = entries
            .iter()
            .map(|entry| entry.estimated_height(self.width))
            .collect();
        self.slots_for_heights(&heights)
    }

    #[must_use]
    pub fn slots_for_entries_clamped(&self, entries: &[ToastEntry]) -> Vec<Rect> {
        let heights: Vec<f32> = entries
            .iter()
            .map(|entry| entry.estimated_height_clamped(self.width, self.viewport.height()))
            .collect();
        self.slots_for_heights(&heights)
    }

    #[must_use]
    pub fn summary_rect(&self, visible_slots: &[Rect]) -> Rect {
        let margin_x = self.horizontal_margin();
        let margin_y = self.vertical_margin();
        let x = match self.anchor {
            ToastAnchor::TopStart | ToastAnchor::BottomStart => {
                (self.viewport.origin.x + margin_x).min(self.viewport.max().x)
            }
            ToastAnchor::TopEnd | ToastAnchor::BottomEnd => {
                (self.viewport.max().x - margin_x - self.width).max(self.viewport.origin.x)
            }
        };
        let y = match (self.anchor, visible_slots.last()) {
            (ToastAnchor::BottomStart | ToastAnchor::BottomEnd, Some(last)) => {
                (last.origin.y - self.gap - TOAST_MORE_ROW_HEIGHT).max(self.viewport.origin.y)
            }
            (ToastAnchor::BottomStart | ToastAnchor::BottomEnd, None) => {
                (self.viewport.max().y - margin_y - TOAST_MORE_ROW_HEIGHT)
                    .max(self.viewport.origin.y)
            }
            (ToastAnchor::TopStart | ToastAnchor::TopEnd, Some(last)) => {
                (last.max().y + self.gap).min(self.viewport.max().y)
            }
            (ToastAnchor::TopStart | ToastAnchor::TopEnd, None) => {
                self.viewport.origin.y + margin_y
            }
        };
        Rect::new(x, y, self.width, TOAST_MORE_ROW_HEIGHT)
    }

    #[must_use]
    pub fn stack_rect_for_heights(&self, heights: &[f32]) -> Rect {
        let slots = self.slots_for_heights(heights);
        let Some(first) = slots.first().copied() else {
            let margin_x = self.horizontal_margin();
            let margin_y = self.vertical_margin();
            let x = match self.anchor {
                ToastAnchor::TopStart | ToastAnchor::BottomStart => {
                    self.viewport.origin.x + margin_x
                }
                ToastAnchor::TopEnd | ToastAnchor::BottomEnd => self.viewport.max().x - margin_x,
            };
            let y = match self.anchor {
                ToastAnchor::TopStart | ToastAnchor::TopEnd => self.viewport.origin.y + margin_y,
                ToastAnchor::BottomStart | ToastAnchor::BottomEnd => {
                    self.viewport.max().y - margin_y
                }
            };
            return Rect::new(x, y, 0.0, 0.0);
        };
        let mut min_y = first.origin.y;
        let mut max_y = first.max().y;
        for slot in &slots[1..] {
            min_y = min_y.min(slot.origin.y);
            max_y = max_y.max(slot.max().y);
        }
        Rect::new(
            first.origin.x,
            min_y,
            first.size.x,
            (max_y - min_y).max(0.0),
        )
    }
}

#[must_use]
pub const fn toast_close_node(node: u64) -> u64 {
    node ^ (1 << 62)
}

#[must_use]
pub const fn toast_action_node(node: u64) -> u64 {
    node ^ (1 << 61)
}

#[must_use]
pub const fn toast_copy_node(node: u64) -> u64 {
    node ^ (1 << 60)
}

#[must_use]
pub const fn toast_details_node(node: u64) -> u64 {
    node ^ (1 << 59)
}

#[must_use]
pub const fn toast_expand_node(node: u64) -> u64 {
    node ^ (1 << 58)
}

#[derive(Clone, Debug)]
pub struct ToastOutput {
    pub output: WidgetOutput,
    pub close: HitRegion,
    pub action: Option<HitRegion>,
    pub details: Option<HitRegion>,
    pub expand: Option<HitRegion>,
    pub copy: Option<HitRegion>,
}

#[must_use]
pub fn emit_toast(
    node: u64,
    entry: &ToastEntry,
    rect: Rect,
    toast_glyphs: &[GlyphQuad],
    controls: impl Into<ToastControlStates>,
) -> ToastOutput {
    render_toast_with_button_glyphs(node, entry, rect, toast_glyphs, &[], controls)
}

#[must_use]
pub fn render_toast_with_button_glyphs(
    node: u64,
    entry: &ToastEntry,
    rect: Rect,
    toast_glyphs: &[GlyphQuad],
    button_glyphs: &[GlyphQuad],
    controls: impl Into<ToastControlStates>,
) -> ToastOutput {
    let controls = controls.into();
    let opacity = entry.opacity();
    let effective_opacity = opacity * if controls.card.disabled { 0.6 } else { 1.0 };
    let offset_y = entry.y_spring.value * entry.anchor.slide_sign() + entry.layout_y_spring.value;
    let base_rect = rect;
    let rect = Rect::new(
        rect.origin.x,
        rect.origin.y + offset_y,
        rect.size.x,
        rect.size.y,
    );
    let accent = entry.severity.accent();

    let mut overlay = OverlaySurface::toast(node, rect)
        .with_clip_to_bounds(false)
        .with_surface_chrome(
            SurfaceChrome::overlay(rect, 0)
                .with_node(node)
                .with_radius(TOAST_RADIUS)
                .with_elevation(OverlayElevationTier::Menu)
                .with_opacity(effective_opacity)
                .with_override_opt(entry.surface_override),
        );

    let leading_icon_color = if controls.card.disabled {
        Token::TEXT_DISABLED
    } else {
        accent
    };
    let icon_rect = entry.icon_rect(rect);
    if entry.icon != WidgetIcon::None {
        push_widget_icon_command_with_opacity(
            &entry.icon,
            icon_rect,
            TOAST_ICON_SIZE,
            leading_icon_color,
            opacity,
            controls.card.disabled,
            2,
            &mut overlay.icons,
        );
    } else {
        overlay.icons.push(IconDrawCommand::centered(
            IconSource::fluent(entry.default_severity_icon()),
            icon_rect,
            TOAST_ICON_SIZE,
            IconRenderOptions::new(leading_icon_color)
                .with_opacity(opacity)
                .with_disabled(controls.card.disabled)
                .with_z(2),
        ));
    }

    let close = entry.close_rect(rect);
    let (close_fill, close_icon_color) = if controls.close.disabled {
        (Token::NONE, Token::TEXT_DISABLED)
    } else if controls.close.phase == PointerPhase::Pressed {
        (Token::PRESSED, Token::TEXT_PRIMARY)
    } else if controls.close.phase == PointerPhase::Hovered {
        (Token::CONTROL_HOVER, Token::TEXT_PRIMARY)
    } else {
        (Token::NONE, Token::TEXT_SECONDARY)
    };
    overlay
        .primitives
        .push(surface(close, TOAST_CONTROL_RADIUS, close_fill, 1));
    overlay.icons.push(IconDrawCommand::centered(
        IconSource::fluent(FluentIcon::Close),
        close,
        TOAST_CLOSE_ICON_SIZE,
        IconRenderOptions::new(close_icon_color)
            .with_opacity(opacity)
            .with_disabled(controls.close.disabled)
            .with_z(2),
    ));

    let copy = entry.copy_rect(rect);
    if let Some(copy_r) = copy {
        emit_compact_copy_button(
            copy_r,
            1,
            entry.copied,
            controls.copy,
            opacity,
            &mut overlay.primitives,
            &mut overlay.icons,
        );
    }

    let action = entry.action_rect(rect);
    if let Some(action_r) = action {
        let action_fill = if controls.action.disabled {
            Token::NONE
        } else if controls.action.phase == PointerPhase::Pressed {
            Token::PRIMARY_PRESSED
        } else if controls.action.phase == PointerPhase::Hovered {
            Token::PRIMARY_HOVER
        } else {
            Token::PRIMARY_SOFT
        };
        overlay
            .primitives
            .push(surface(action_r, TOAST_CONTROL_RADIUS, action_fill, 1));
    }

    let details = entry.details_rect(rect);
    if let Some(details_r) = details {
        let details_fill = if controls.details.disabled {
            Token::NONE
        } else if controls.details.phase == PointerPhase::Pressed {
            Token::PRESSED
        } else if controls.details.phase == PointerPhase::Hovered {
            Token::CONTROL_HOVER
        } else {
            Token::NONE
        };
        overlay
            .primitives
            .push(surface(details_r, TOAST_CONTROL_RADIUS, details_fill, 1));
    }

    let expand = entry.expand_rect(rect);
    if let Some(expand_r) = expand {
        let expand_fill = if controls.expand.disabled {
            Token::NONE
        } else if controls.expand.phase == PointerPhase::Pressed {
            Token::PRESSED
        } else if controls.expand.phase == PointerPhase::Hovered {
            Token::CONTROL_HOVER
        } else {
            Token::NONE
        };
        overlay
            .primitives
            .push(surface(expand_r, TOAST_CONTROL_RADIUS, expand_fill, 1));
    }

    let text_color = if controls.card.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let body_view = entry.body_rect(base_rect);
    let body_top = body_view.origin.y;
    let scroll = if entry.expanded {
        entry.body_scroll_y.max(0.0)
    } else {
        0.0
    };
    let visible_glyphs: Vec<GlyphQuad> = toast_glyphs
        .iter()
        .copied()
        .filter_map(|mut quad| {
            if quad.rect.origin.y >= body_top - 0.5 {
                quad.rect.origin.y -= scroll;
                if quad.rect.origin.y < body_view.origin.y - 0.5
                    || quad.rect.max().y > body_view.max().y + 0.5
                {
                    return None;
                }
            }
            quad.rect.origin.y += offset_y;
            Some(quad)
        })
        .collect();
    if !visible_glyphs.is_empty() {
        let content_clip_left = (icon_rect.max().x + 2.0)
            .max(rect.origin.x + 2.0)
            .min(rect.max().x);
        let mut content_clip_right = (rect.max().x - 2.0).min(close.origin.x - 2.0);
        if let Some(copy_r) = copy {
            content_clip_right = content_clip_right.min(copy_r.origin.x - 2.0);
        }
        let content_clip_right = content_clip_right.max(content_clip_left);
        let content_clip_top = (rect.origin.y + 2.0).min(rect.max().y);
        let content_clip_bottom = (rect.max().y - 2.0).max(content_clip_top);
        let content_clip_idx = u32::try_from(overlay.clips.len()).unwrap_or(CLIP_NONE - 1);
        overlay.clips.push(GpuClipNode::from_aabb([
            content_clip_left,
            content_clip_top,
            content_clip_right,
            content_clip_bottom,
        ]));
        let glyph_prim_start = overlay.primitives.len();
        crate::primitive::glyphs(
            &visible_glyphs,
            text_color,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
        if let Some(slice) = overlay.primitives.get_mut(glyph_prim_start..) {
            for prim in slice {
                prim.clip_idx = content_clip_idx;
            }
        }
    }
    if !button_glyphs.is_empty() {
        let mut btn_union: Option<Rect> = None;
        for r in [action, details, expand].into_iter().flatten() {
            btn_union = Some(match btn_union {
                Some(u) => u.union(&r),
                None => r,
            });
        }
        let btn_bounds = btn_union.unwrap_or(rect);
        let btn_clip_left = btn_bounds
            .origin
            .x
            .max(rect.origin.x + 2.0)
            .min(rect.max().x);
        let btn_clip_right = btn_bounds
            .max()
            .x
            .min(rect.max().x - 2.0)
            .max(btn_clip_left);
        let btn_clip_top = btn_bounds
            .origin
            .y
            .max(rect.origin.y + 2.0)
            .min(rect.max().y);
        let btn_clip_bottom = btn_bounds
            .max()
            .y
            .min(rect.max().y - 2.0)
            .max(btn_clip_top);
        let btn_clip_idx = u32::try_from(overlay.clips.len()).unwrap_or(CLIP_NONE - 1);
        overlay.clips.push(GpuClipNode::from_aabb([
            btn_clip_left,
            btn_clip_top,
            btn_clip_right,
            btn_clip_bottom,
        ]));
        let shifted_button_glyphs: Vec<GlyphQuad> = button_glyphs
            .iter()
            .copied()
            .map(|mut quad| {
                quad.rect.origin.y += offset_y;
                quad
            })
            .collect();
        let btn_prim_start = overlay.primitives.len();
        crate::primitive::glyphs(
            &shifted_button_glyphs,
            text_color,
            3,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
        if let Some(slice) = overlay.primitives.get_mut(btn_prim_start..) {
            for prim in slice {
                prim.clip_idx = btn_clip_idx;
            }
        }
    }

    let body_scroll_max = entry.max_body_scroll(rect);
    let thumb_view = entry.body_rect(rect);
    let mut thumb = surface(
        Rect::new(
            thumb_view.max().x - TOAST_SCROLLBAR_WIDTH,
            thumb_view.origin.y,
            TOAST_SCROLLBAR_WIDTH,
            thumb_view.height().max(0.0),
        ),
        0.0,
        Token::CONTROL_STROKE,
        1,
    );
    let thumb_opacity = if body_scroll_max > 0.5 { 1.0 } else { 0.0 };
    thumb.z_and_opacity =
        GpuPrimitiveInstance::pack_z_opacity(thumb.depth_u16(), thumb_opacity * effective_opacity);

    for primitive in &mut overlay.primitives {
        primitive.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), effective_opacity);
    }
    if body_scroll_max > 0.5 {
        overlay.primitives.push(thumb);
    }

    let live = match entry.severity {
        Severity::Error | Severity::Warning => Live::Assertive,
        Severity::Info | Severity::Success => Live::Polite,
    };
    let a11y_label = {
        let title = entry.display_title();
        if title.is_empty() {
            entry.severity.label().to_owned()
        } else {
            title
        }
    };
    let a11y = A11yNode::new(Role::Status, a11y_label, rect)
        .with_description(entry.message.clone())
        .with_value(entry.severity.label())
        .with_live(live);

    let body_hit = HitRegion::new(node, HitLayer::GlobalNotice, 1, rect).with_cursor(CursorKind::Default);
    let close_hit = HitRegion::new(toast_close_node(node), HitLayer::GlobalNotice, 2, close)
        .with_cursor(CursorKind::Pointer);
    let action_hit = action.map(|action_r| {
        HitRegion::new(toast_action_node(node), HitLayer::GlobalNotice, 2, action_r)
            .with_cursor(CursorKind::Pointer)
    });
    let details_hit = details.map(|details_r| {
        HitRegion::new(toast_details_node(node), HitLayer::GlobalNotice, 2, details_r)
            .with_cursor(CursorKind::Pointer)
    });
    let expand_hit = expand.map(|expand_r| {
        HitRegion::new(toast_expand_node(node), HitLayer::GlobalNotice, 2, expand_r)
            .with_cursor(CursorKind::Pointer)
    });
    let copy_hit = copy.map(|copy_r| {
        HitRegion::new(toast_copy_node(node), HitLayer::GlobalNotice, 2, copy_r)
            .with_cursor(CursorKind::Pointer)
    });

    let dismissing = entry.is_dismissing();
    if !dismissing {
        overlay.hits.push(body_hit);
        overlay.with_sub_control(
            toast_close_node(node),
            close_hit.clone(),
            A11yNode::new(Role::Button, "Dismiss notification", close).clickable(),
            false,
        );
        if let (Some(details_h), Some(label)) = (&details_hit, &entry.details_label) {
            let details_label = if label.is_empty() {
                "View details".to_owned()
            } else {
                label.clone()
            };
            overlay.with_sub_control(
                toast_details_node(node),
                details_h.clone(),
                A11yNode::new(Role::Button, details_label, details_h.bounds).clickable(),
                false,
            );
        }
        if let Some(expand_h) = &expand_hit {
            overlay.with_sub_control(
                toast_expand_node(node),
                expand_h.clone(),
                A11yNode::new(Role::Button, entry.expand_label(), expand_h.bounds)
                    .clickable()
                    .expanded(entry.expanded),
                false,
            );
        }
        if let (Some(action_h), Some(label)) = (&action_hit, &entry.action_label) {
            let action_label = if label.is_empty() {
                "Action".to_owned()
            } else {
                label.clone()
            };
            overlay.with_sub_control(
                toast_action_node(node),
                action_h.clone(),
                A11yNode::new(Role::Button, action_label, action_h.bounds).clickable(),
                false,
            );
        }
        if let Some(ref copy_h) = copy_hit {
            let builtin = crate::BuiltinWidgetLabels::current();
            let btn_label = if entry.copied {
                builtin.copied
            } else {
                builtin.copy
            };
            overlay.with_sub_control(
                toast_copy_node(node),
                copy_h.clone(),
                A11yNode::new(Role::Button, btn_label, copy_h.bounds).clickable(),
                false,
            );
        }
    }

    ToastOutput {
        output: WidgetOutput {
            overlays: smallvec::smallvec![overlay],
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        },
        close: close_hit,
        action: if dismissing { None } else { action_hit },
        details: if dismissing { None } else { details_hit },
        expand: if dismissing { None } else { expand_hit },
        copy: if dismissing { None } else { copy_hit },
    }
}

impl UiWidget for ToastEntry {
    type State = crate::copy_button::NoticeCopyState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn initial_state(&self) -> Self::State {
        crate::copy_button::NoticeCopyState::new()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let title = self.display_title();
        let t = text_ctx.measure_line(&title, 13.5, 600);
        let m = text_ctx.measure_line(&self.message, 12.0, 400);
        let copy_pad = if self.copyable { 32.0 } else { 0.0 };
        let action_pad = if self.action_label.is_some() {
            84.0
        } else {
            0.0
        };
        let width = (t.x.max(m.x) + 100.0 + copy_pad + action_pad).max(260.0);
        let height = self
            .measure_height_with(width, |text, font_size, max_w| {
                let weight = if font_size >= 13.0 { 600 } else { 400 };
                let measured = text_ctx.measure_line(text, font_size, weight);
                let line_h = measured.y.max(if font_size >= 13.0 { 18.0 } else { 16.0 });
                let lines = (measured.x / max_w.max(1.0)).ceil().max(1.0);
                lines * line_h
            })
            .min(self.max_height(f32::MAX))
            .max(crate::toast::TOAST_COMPACT_HEIGHT);
        Vec2::new(width, height)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let offset_y = self.y_spring.value + self.layout_y_spring.value;
        let shifted = Rect::new(
            rect.origin.x,
            rect.origin.y + offset_y,
            rect.width(),
            rect.height(),
        );
        if let WidgetInputEvent::PointerDown { pos, .. } = event
            && self
                .copy_rect(shifted)
                .is_some_and(|r| r.contains_point(*pos))
        {
            let _ = state.queue_copy(self.copy_text());
            return WidgetReduceOutcome::absorbed();
        }
        let max_scroll = self.max_body_scroll(shifted);
        if let WidgetInputEvent::Wheel { delta } = event
            && self.expanded
            && max_scroll > 0.5
            && delta.y.abs() > f32::EPSILON
        {
            let step = -delta.y * crate::toast::TOAST_WHEEL_STEP;
            let _ = state.scroll_notice_body_by(step, self.body_scroll_y, max_scroll);
            return WidgetReduceOutcome::consumed();
        }
        let scroll = self.effective_body_scroll(state.notice_body_scroll_y(), shifted);
        let (full_text, mut lines) = self.wrapped_selectable_lines(shifted, scroll);
        if scroll > 0.0 {
            let body_top = self.body_rect(shifted).origin.y;
            for line in &mut lines {
                if line.rect.origin.y >= body_top - 0.5 {
                    line.rect.origin.y -= scroll;
                }
            }
        }
        let content_r = self.content_rect(shifted);
        WidgetReduceOutcome::from_consumed(crate::selectable_text::reduce_notice_selection(
            state, &full_text, &lines, content_r, event,
        ))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut entry = self.clone();
        entry.copied = self.copied || state.is_copied();
        let scroll = entry.effective_body_scroll(state.notice_body_scroll_y(), rect);
        entry.body_scroll_y = scroll;
        let (full_text, lines) = entry.wrapped_selectable_lines(rect, scroll);
        let mut glyphs = Vec::new();
        for line in &lines {
            glyphs.extend(text_ctx.shape_line(
                full_text.get(line.text_range.clone()).unwrap_or(""),
                line.rect,
                line.font_size,
                line.weight,
                AlignX::Left,
                AlignY::Middle,
            ));
        }
        let mut button_glyphs = Vec::new();
        if let (Some(action_r), Some(label)) =
            (entry.action_rect(rect), entry.action_label.as_deref())
            && !label.is_empty()
        {
            button_glyphs.extend(text_ctx.shape_line(
                label,
                action_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }
        if let (Some(details_r), Some(label)) =
            (entry.details_rect(rect), entry.details_label.as_deref())
        {
            let text = if label.is_empty() {
                "View details"
            } else {
                label
            };
            button_glyphs.extend(text_ctx.shape_line(
                text,
                details_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }
        if let Some(expand_r) = entry.expand_rect(rect) {
            button_glyphs.extend(text_ctx.shape_line(
                entry.expand_label(),
                expand_r,
                12.0,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }
        let body_top = entry.body_rect(rect).origin.y;
        let offset_y = entry.y_spring.value + entry.layout_y_spring.value;
        let controls = entry
            .control_states
            .unwrap_or_else(|| crate::toast::ToastControlStates::card_only(control));
        let mut out = crate::toast::render_toast_with_button_glyphs(
            node,
            &entry,
            rect,
            &glyphs,
            &button_glyphs,
            controls,
        )
        .output;
        out.focusable = !control.disabled;
        let shifted_lines: Vec<crate::selectable_text::SelectableTextLine> = lines
            .into_iter()
            .map(|mut l| {
                l.rect.origin.y += if l.rect.origin.y >= body_top - 0.5 {
                    offset_y - scroll
                } else {
                    offset_y
                };
                l
            })
            .collect();
        attach_notice_selection_highlights(
            node,
            &mut out,
            &full_text,
            &shifted_lines,
            state.selection(),
            entry.opacity(),
            text_ctx,
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::OverlayKind;
    use unbound_gpu::data::PrimType;

    fn entry(id: u64) -> ToastEntry {
        ToastEntry::new(id, "Saved", Severity::Success).with_message("All changes stored.")
    }

    #[test]
    fn pushing_and_removing_keeps_insertion_order() {
        let mut stack = ToastStack::new();
        stack.push(entry(1));
        stack.push(entry(2));
        assert_eq!(
            stack
                .entries()
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(stack.remove(1));
        assert!(!stack.remove(1));
        assert_eq!(stack.len(), 1);
    }

    #[test]
    fn countdown_transitions_to_dismissing_and_drops_after_exit_spring_settles() {
        let mut stack = ToastStack::new();
        let mut t = entry(7).with_duration(100.0);
        t.y_spring.value = 0.0;
        t.opacity_spring.value = 1.0;
        stack.push(t);

        let first = stack.tick(60.0, MotionPolicy::normal());
        assert!(first.expired.is_empty());
        assert!(!stack.entry(7).unwrap().is_dismissing());

        let trigger = stack.tick(60.0, MotionPolicy::normal());
        assert!(trigger.expired.is_empty());
        assert!(trigger.animating);
        let dismissing = stack.entry(7).expect("toast stays during exit fade");
        assert!(dismissing.is_dismissing());
        assert_eq!(dismissing.opacity_spring.target, 0.0);
        assert_eq!(dismissing.y_spring.target, TOAST_SLIDE_OUT);

        let mut dropped = Vec::new();
        for _ in 0..120 {
            dropped.extend(stack.tick(16.0, MotionPolicy::normal()).expired);
            if !dropped.is_empty() {
                break;
            }
        }
        assert_eq!(dropped, vec![7]);
        assert!(stack.is_empty());
    }

    #[test]
    fn reduced_motion_suppresses_displacement_and_snaps_exit_immediately() {
        let mut stack = ToastStack::new();
        stack.push(entry(9).with_duration(100.0));

        let tick1 = stack.tick(16.0, MotionPolicy::reduced());
        assert!(!tick1.animating);
        let item = stack.entry(9).unwrap();
        assert_eq!(item.y_spring.value, 0.0);
        assert_eq!(item.opacity_spring.value, 1.0);

        let tick2 = stack.tick(100.0, MotionPolicy::reduced());
        assert_eq!(tick2.expired, vec![9]);
        assert!(stack.is_empty());
    }

    #[test]
    fn hovering_the_stack_pauses_every_countdown() {
        let mut stack = ToastStack::new();
        stack.push(entry(7).with_duration(100.0));
        assert!(stack.set_hovered(true));
        assert!(stack.paused());
        assert!(
            stack
                .tick(500.0, MotionPolicy::reduced())
                .expired
                .is_empty()
        );
        assert_eq!(stack.entry(7).unwrap().remaining_ms, 100.0);
        stack.set_hovered(false);
        assert_eq!(stack.tick(500.0, MotionPolicy::reduced()).expired, vec![7]);
    }

    #[test]
    fn a_persistent_toast_never_expires() {
        let mut stack = ToastStack::new();
        stack.push(entry(3).persistent());
        assert!(
            stack
                .tick(60_000.0, MotionPolicy::reduced())
                .expired
                .is_empty()
        );
        assert!(stack.entry(3).unwrap().is_persistent());
    }

    #[test]
    fn max_visible_folds_oldest_into_overflow_summary_instead_of_evicting() {
        let mut stack = ToastStack::new().with_max_visible(2);
        stack.push(entry(1).persistent());
        stack.push(entry(2));
        stack.push(entry(3));
        assert_eq!(stack.active_len(), 3);
        assert_eq!(stack.hidden_count(), 1);
        assert_eq!(
            stack
                .visible_entries()
                .iter()
                .map(|toast| toast.id)
                .collect::<Vec<_>>(),
            vec![2, 3]
        );
    }

    #[test]
    fn dedup_merges_count_and_refreshes_countdown() {
        let mut stack = ToastStack::new().with_dedup_by_content(true);
        stack.push(entry(1).with_duration(1000.0));
        let _ = stack.tick(600.0, MotionPolicy::reduced());
        assert_eq!(stack.entry(1).unwrap().remaining_ms, 400.0);

        stack.push(entry(2).with_duration(1000.0));
        assert_eq!(stack.len(), 1);
        let merged = stack.entry(1).unwrap();
        assert_eq!(merged.duplicate_count, 2);
        assert_eq!(merged.remaining_ms, 1000.0);
        assert_eq!(merged.display_title(), "Saved (×2)");

        let mut keyed = ToastStack::new();
        keyed.push(
            ToastEntry::new(10, "Syncing", Severity::Info)
                .with_dedup_key("sync")
                .with_duration(1000.0),
        );
        keyed.push(
            ToastEntry::new(11, "Syncing again", Severity::Info)
                .with_dedup_key("sync")
                .with_duration(1000.0),
        );
        assert_eq!(keyed.len(), 1);
        assert_eq!(keyed.entry(10).unwrap().duplicate_count, 2);
    }

    #[test]
    fn variable_height_reflow_injects_delta_into_layout_y_spring() {
        let mut stack = ToastStack::new();
        stack.push(entry(1));
        stack.push(entry(2));
        let layout = ToastLayout::new(Rect::new(0.0, 0.0, 1280.0, 720.0), 320.0);
        let initial_slots = layout.slots_for_heights(&[48.0, 72.0]);
        stack.sync_layout_targets(&initial_slots, MotionPolicy::normal());
        assert_eq!(stack.entries()[1].layout_y_spring.value, 0.0);

        let expanded_slots = layout.slots_for_heights(&[96.0, 72.0]);
        stack.sync_layout_targets(&expanded_slots, MotionPolicy::normal());
        assert!(stack.entries()[1].layout_y_spring.value > 40.0);

        for _ in 0..180 {
            let _ = stack.tick(16.0, MotionPolicy::normal());
        }
        assert!(stack.entries()[1].layout_y_spring.settled());
        assert_eq!(stack.entries()[1].layout_y_spring.value, 0.0);
    }

    #[test]
    fn variable_height_layout_supports_all_four_anchors() {
        let vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let heights = [48.0, 84.0];

        let be = ToastLayout::new(vp, 320.0).with_anchor(ToastAnchor::BottomEnd);
        let be_slots = be.slots_for_heights(&heights);
        assert_eq!(be_slots[0].height(), 48.0);
        assert_eq!(be_slots[1].height(), 84.0);
        assert_eq!(be_slots[0].max().x, 1280.0 - 16.0);
        assert_eq!(be_slots[0].max().y, 720.0 - 16.0);
        assert_eq!(be_slots[1].max().y, be_slots[0].origin.y - 8.0);
        assert!(vp.contains_rect(&be.stack_rect_for_heights(&heights)));

        let ts = ToastLayout::new(vp, 320.0).with_anchor(ToastAnchor::TopStart);
        let ts_slots = ts.slots_for_heights(&heights);
        assert_eq!(ts_slots[0].origin.x, 16.0);
        assert_eq!(ts_slots[0].origin.y, 16.0);
        assert_eq!(ts_slots[1].origin.y, ts_slots[0].max().y + 8.0);
    }

    #[test]
    fn adaptive_height_distinguishes_compact_single_line_and_multiline() {
        let compact = ToastEntry::new(1, "Saved", Severity::Success);
        let compact_h = compact.estimated_height(320.0);
        assert!((44.0..=48.0).contains(&compact_h));

        let standard = ToastEntry::new(2, "Export complete", Severity::Success)
            .with_message("All 14 layout files written cleanly.");
        let standard_h = standard.estimated_height(320.0);
        assert!(standard_h >= TOAST_MIN_MULTI_HEIGHT);

        let wrapped = ToastEntry::new(3, "Long warning", Severity::Warning).with_message(
            "This is a much longer multi-line notification description that wraps across multiple lines inside a 320px toast card.",
        );
        assert!(wrapped.estimated_height(320.0) > standard_h);
    }

    #[test]
    fn emit_toast_uses_topmost_overlay_surface_with_fluent2_acrylic_chrome_and_8px_radius() {
        let mut toast = entry(4).with_action("Undo");
        toast.y_spring.value = 0.0;
        toast.opacity_spring.value = 0.75;
        let rect = Rect::new(900.0, 600.0, 340.0, 68.0);
        let output = emit_toast(11, &toast, rect, &[], ControlState::default());

        assert!(output.output.primitives.is_empty());
        assert!(output.output.icons.is_empty());
        assert_eq!(output.output.overlays.len(), 1);
        let ov = &output.output.overlays[0];
        assert_eq!(ov.kind, OverlayKind::Toast);
        assert!(!ov.clip_to_bounds);
        let chrome = ov.surface_chrome.expect("SurfaceChrome::overlay required");
        assert_eq!(chrome.corner_radii, [TOAST_RADIUS; 4]);
        assert!((chrome.opacity - 0.75).abs() < 1e-4);

        assert_eq!(ov.icons.len(), 2);
        assert_eq!(ov.icons[0].source, IconSource::fluent(FluentIcon::Check));
        assert_eq!(ov.icons[1].source, IconSource::fluent(FluentIcon::Close));

        let action_r = output.action.as_ref().unwrap().bounds;
        assert!(action_r.max().x <= output.close.bounds.origin.x);
    }

    #[test]
    fn independent_control_states_isolate_card_hover_from_sub_buttons() {
        let mut toast = entry(12).copyable(true);
        toast.y_spring.value = 0.0;
        toast.opacity_spring.value = 1.0;
        let rect = Rect::new(900.0, 600.0, 340.0, 68.0);

        let hovered = ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        };
        let card_hovered = emit_toast(
            12,
            &toast,
            rect,
            &[],
            ToastControlStates::card_only(hovered),
        );
        let ov_card = &card_hovered.output.overlays[0];
        assert_eq!(
            ov_card.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            ov_card.primitives[1].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );

        let close_hovered = emit_toast(
            12,
            &toast,
            rect,
            &[],
            ToastControlStates::default().with_close(hovered),
        );
        let ov_close = &close_hovered.output.overlays[0];
        assert_eq!(
            ov_close.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_HOVER.raw())
        );
        assert_eq!(
            ov_close.primitives[1].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
    }

    #[test]
    fn slide_in_offset_moves_overlay_and_glyphs_together() {
        let mut toast = entry(5);
        toast.y_spring.value = 12.5;
        toast.opacity_spring.value = 1.0;
        let rect = Rect::new(900.0, 600.0, 320.0, 68.0);
        let glyph = GlyphQuad {
            rect: Rect::new(950.0, 616.0, 8.0, 12.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let output = emit_toast(11, &toast, rect, &[glyph], ControlState::default());
        let expected_card_y = rect.origin.y + 12.5;
        let ov = &output.output.overlays[0];
        assert_eq!(ov.bounds.origin.y, expected_card_y);
        assert_eq!(
            output.close.bounds.origin.y,
            expected_card_y + (rect.height() - TOAST_CLOSE_SIZE) * 0.5
        );
        let glyph_prim = ov
            .primitives
            .iter()
            .find(|p| GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags).0 == PrimType::Glyph)
            .expect("glyph primitive");
        assert_eq!(glyph_prim.local_pos[0], glyph.rect.origin.x);
        assert_eq!(glyph_prim.local_pos[1], glyph.rect.origin.y + 12.5);
    }

    #[test]
    fn copyable_defaults_false_and_custom_icon_keeps_24_state_stable_shape() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{FluentColorIcon, IconAtlas};

        let rect = Rect::new(900.0, 600.0, 340.0, 68.0);
        let mut default_toast = entry(20);
        assert!(!default_toast.copyable);
        default_toast.y_spring.value = 0.0;
        default_toast.opacity_spring.value = 1.0;
        let default_out = emit_toast(11, &default_toast, rect, &[], ControlState::default());
        assert!(default_out.copy.is_none());
        let default_ov = &default_out.output.overlays[0];
        assert_eq!(default_ov.icons.len(), 2);
        assert_eq!(default_ov.primitives.len(), 1);

        let copyable_toast = default_toast.clone().copyable(true);
        let copyable_out = emit_toast(11, &copyable_toast, rect, &[], ControlState::default());
        let copyable_ov = &copyable_out.output.overlays[0];
        assert_eq!(copyable_ov.icons.len(), 3);
        assert_eq!(
            copyable_ov.icons[2].source,
            IconSource::fluent(FluentIcon::Copy)
        );

        let custom_toast = copyable_toast.with_icon(FluentColorIcon::TaskCenter);
        let mut atlas = IconAtlas::new();
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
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
                        let mut out = emit_toast(11, &custom_toast, rect, &[], control);
                        assert_eq!(out.output.overlays[0].icons.len(), 3);
                        assert_eq!(out.output.overlays[0].icons[0].options.disabled, disabled);
                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                            &mut out.output,
                            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                        );
                        counts.push(out.output.overlays[0].primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "Toast 24-state overlay primitive counts diverged: {counts:?}"
        );
    }

    #[test]
    fn active_selection_pauses_and_resumes_toast_expiration() {
        let mut stack = ToastStack::new();
        stack.push(ToastEntry::new(7, "Build failed", Severity::Error).with_duration(1000.0));
        assert!(!stack.paused());
        assert!(!stack.selection_active());

        assert!(stack.set_selection_active(true));
        assert!(stack.paused());
        assert!(
            stack
                .tick(2500.0, MotionPolicy::reduced())
                .expired
                .is_empty()
        );
        assert_eq!(stack.entry(7).unwrap().remaining_ms, 1000.0);

        assert!(stack.set_hovered(true));
        assert!(stack.set_hovered(false));
        assert!(stack.paused());
        assert!(
            stack
                .tick(2500.0, MotionPolicy::reduced())
                .expired
                .is_empty()
        );

        assert!(stack.set_selection_active(false));
        assert!(!stack.paused());
        assert_eq!(stack.tick(1000.0, MotionPolicy::reduced()).expired, vec![7]);
        assert!(stack.is_empty());
    }

    #[test]
    fn toast_maps_severity_to_live_region_and_clickable_actions() {
        let mut info = ToastEntry::new(1, "Saved", Severity::Info);
        info.opacity_spring.value = 1.0;
        info.action_label = Some("Undo".to_owned());
        let info_out = emit_toast(
            10,
            &info,
            Rect::new(0.0, 0.0, 320.0, 64.0),
            &[],
            ControlState::default(),
        );
        let info_a11y = info_out.output.a11y.expect("toast a11y");
        assert_eq!(info_a11y.live, Some(Live::Polite));
        let overlay_a11y = &info_out.output.overlays[0].a11y;
        assert!(
            overlay_a11y
                .iter()
                .any(|(_, n)| n.label == "Dismiss notification")
        );
        assert!(overlay_a11y.iter().any(|(_, n)| n.label == "Undo"));

        let mut err = ToastEntry::new(2, "Failed", Severity::Error);
        err.opacity_spring.value = 1.0;
        let err_out = emit_toast(
            20,
            &err,
            Rect::new(0.0, 0.0, 320.0, 64.0),
            &[],
            ControlState::default(),
        );
        assert_eq!(
            err_out.output.a11y.expect("err a11y").live,
            Some(Live::Assertive)
        );
    }

    #[test]
    fn severity_sets_default_dwell_time_and_expanded_error_is_persistent() {
        assert_eq!(
            ToastEntry::new(1, "Saved", Severity::Success).duration_ms,
            4000.0
        );
        assert_eq!(
            ToastEntry::new(2, "Careful", Severity::Warning).duration_ms,
            6000.0
        );
        assert_eq!(
            ToastEntry::new(3, "Failed", Severity::Error).duration_ms,
            8000.0
        );
        assert!(
            ToastEntry::new(4, "Undo", Severity::Info)
                .with_action("Undo")
                .is_persistent()
        );
        assert!(
            ToastEntry::new(5, "Failed", Severity::Error)
                .with_expanded(true)
                .is_persistent()
        );
        assert!(
            !ToastEntry::new(6, "Saved", Severity::Success)
                .with_expanded(true)
                .is_persistent()
        );
    }

    #[test]
    fn long_body_collapses_to_four_lines_and_very_long_body_falls_back_to_details() {
        let long = ToastEntry::new(1, "Scan finished", Severity::Info).with_message(
            "Found 340882 unknown fields across the Eagle library metadata files while scanning the imported library. ".repeat(6),
        );
        assert!(long.estimated_body_lines(TOAST_WIDTH) > TOAST_COLLAPSED_MAX_LINES);
        assert!(long.is_expandable());
        assert!(long.estimated_height(TOAST_WIDTH) > 0.0);
        assert!(long.estimated_height_clamped(TOAST_WIDTH, 720.0) <= TOAST_COLLAPSED_MAX_HEIGHT);
        assert!(
            long.clone()
                .with_expanded(true)
                .estimated_height_clamped(TOAST_WIDTH, 720.0)
                <= TOAST_EXPANDED_MAX_HEIGHT
        );

        let huge = ToastEntry::new(2, "Report", Severity::Error).with_message("x ".repeat(1300));
        assert!(huge.is_details_only());
        assert!(!huge.is_expandable());
        assert_eq!(
            huge.max_body_scroll(Rect::new(0.0, 0.0, TOAST_WIDTH, 168.0)),
            0.0
        );
    }

    #[test]
    fn window_blur_and_expansion_pause_the_countdown_then_resume() {
        let mut stack = ToastStack::new();
        stack.push(entry(1).with_duration(1000.0));
        assert!(stack.set_window_focused(false));
        assert!(stack.paused());
        assert!(
            stack
                .tick(5000.0, MotionPolicy::reduced())
                .expired
                .is_empty()
        );
        assert_eq!(stack.entry(1).unwrap().remaining_ms, 1000.0);
        assert!(stack.set_window_focused(true));
        assert!(!stack.paused());
        assert_eq!(stack.tick(1000.0, MotionPolicy::reduced()).expired, vec![1]);
    }

    #[test]
    fn overflow_summary_sits_outside_the_visible_stack() {
        let layout = ToastLayout::new(Rect::new(0.0, 0.0, 1280.0, 720.0), TOAST_WIDTH);
        let slots = layout.slots_for_heights(&[68.0, 68.0, 68.0]);
        let summary = layout.summary_rect(&slots);
        assert_eq!(summary.height(), TOAST_MORE_ROW_HEIGHT);
        assert_eq!(summary.width(), TOAST_WIDTH);
        assert!(summary.max().y <= slots[2].origin.y);
    }

    #[test]
    fn details_outlet_emits_hit_and_a11y_before_the_action_button() {
        let mut toast = entry(1).with_details("View details").with_action("Retry");
        toast.y_spring.value = 0.0;
        toast.opacity_spring.value = 1.0;
        let rect = Rect::new(900.0, 600.0, TOAST_WIDTH, 68.0);
        let out = emit_toast(21, &toast, rect, &[], ControlState::default());
        let details = out.details.as_ref().expect("details hit");
        assert!(details.bounds.max().x <= out.action.as_ref().unwrap().bounds.origin.x);
        assert!(
            out.output.overlays[0]
                .a11y
                .iter()
                .any(|(_, node)| node.label == "View details")
        );
    }

    #[test]
    fn long_body_exposes_expand_hit_with_aria_expanded() {
        let mut toast = ToastEntry::new(1, "Scan finished", Severity::Info).with_message(
            "Imported library contains many entries that need review before the next step. "
                .repeat(5),
        );
        toast.y_spring.value = 0.0;
        toast.opacity_spring.value = 1.0;
        assert!(toast.is_expandable());
        let rect = Rect::new(900.0, 560.0, TOAST_WIDTH, TOAST_COLLAPSED_MAX_HEIGHT);
        let out = emit_toast(31, &toast, rect, &[], ControlState::default());
        let expand = out.expand.as_ref().expect("expand hit");
        assert!(expand.bounds.height() >= 24.0);
        let labels: Vec<&str> = out.output.overlays[0]
            .a11y
            .iter()
            .map(|(_, node)| node.label.as_str())
            .collect();
        assert!(labels.contains(&"Expand"), "{labels:?}");

        let mut expanded = toast.clone();
        expanded.toggle_expanded();
        let out = emit_toast(32, &expanded, rect, &[], ControlState::default());
        assert!(
            out.output.overlays[0]
                .a11y
                .iter()
                .any(|(_, node)| node.label == "Collapse")
        );
        assert!(expanded.max_height(720.0) <= TOAST_EXPANDED_MAX_HEIGHT);
    }

    #[test]
    fn clamped_slot_heights_never_exceed_the_collapsed_budget() {
        let mut toast = entry(1);
        toast.message = "wrapped body ".repeat(80);
        let heights = [
            toast.estimated_height_clamped(TOAST_WIDTH, 720.0),
            toast
                .clone()
                .with_expanded(true)
                .estimated_height_clamped(TOAST_WIDTH, 480.0),
        ];
        assert!(heights[0] <= TOAST_COLLAPSED_MAX_HEIGHT);
        assert!(heights[1] <= (480.0 * 0.4_f32).max(120.0));
    }

    fn long_entry() -> ToastEntry {
        ToastEntry::new(1, "Scan finished", Severity::Info).with_message(
            "Found 340882 unknown fields across the Eagle library metadata files while scanning the imported library. ".repeat(6),
        )
    }

    fn glyph_at(rect: Rect) -> GlyphQuad {
        GlyphQuad {
            rect,
            uv: [0.0; 4],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        }
    }

    fn glyph_primitive_count(primitives: &[GpuPrimitiveInstance]) -> usize {
        primitives
            .iter()
            .filter(|prim| {
                matches!(
                    GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags).0,
                    PrimType::Glyph
                )
            })
            .count()
    }

    #[test]
    fn collapsed_body_is_strictly_four_lines_and_expanded_fills_the_viewport() {
        let toast = long_entry();
        let collapsed_h = toast.estimated_height_clamped(TOAST_WIDTH, 720.0);
        assert!(collapsed_h <= TOAST_COLLAPSED_MAX_HEIGHT);
        let collapsed_r = Rect::new(900.0, 400.0, TOAST_WIDTH, collapsed_h);
        let (_, collapsed_lines) = toast.wrapped_selectable_lines(collapsed_r, 0.0);
        let collapsed_body = collapsed_lines.len().saturating_sub(1);
        assert_eq!(collapsed_body, TOAST_COLLAPSED_MAX_LINES);
        let body_view = toast.body_rect(collapsed_r);
        let last = collapsed_lines.last().expect("collapsed body line");
        assert!(last.rect.max().y <= body_view.max().y + 0.5);
        let collapsed_body_budget = TOAST_COLLAPSED_MAX_LINES as f32 * TOAST_BODY_LINE_HEIGHT;
        assert!((body_view.height() - collapsed_body_budget).abs() < 0.5);

        let expanded = toast.clone().with_expanded(true);
        let expanded_h = expanded.estimated_height_clamped(TOAST_WIDTH, 720.0);
        assert!((expanded_h - TOAST_EXPANDED_MAX_HEIGHT).abs() < 0.5);
        let expanded_r = Rect::new(900.0, 400.0, TOAST_WIDTH, expanded_h);
        let expanded_body_view = expanded.body_rect(expanded_r);
        let capacity = (expanded_body_view.height() / TOAST_BODY_LINE_HEIGHT).floor() as usize;
        assert!(capacity > TOAST_COLLAPSED_MAX_LINES);
        let (_, expanded_lines) = expanded.wrapped_selectable_lines(expanded_r, 0.0);
        assert_eq!(expanded_lines.len().saturating_sub(1), capacity);
        for line in expanded_lines.iter().skip(1) {
            assert!(line.rect.origin.y >= expanded_body_view.origin.y - 0.5);
            assert!(line.rect.max().y <= expanded_body_view.max().y + 0.5);
        }
    }

    #[test]
    fn wheel_scrolls_expanded_body_through_state_and_is_consumed() {
        use crate::copy_button::NoticeCopyState;
        use crate::ergonomics::{UiWidget, WidgetInputEvent, WidgetReduceCtx};
        use unbound_math::Vec2;

        let expanded = long_entry().with_expanded(true);
        let rect = Rect::new(900.0, 400.0, TOAST_WIDTH, TOAST_EXPANDED_MAX_HEIGHT);
        let max_scroll = expanded.max_body_scroll(rect);
        assert!(max_scroll > 0.0);

        let mut state = NoticeCopyState::new();
        let outcome = expanded.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::Wheel {
                delta: Vec2::new(0.0, -1.0),
            },
            &WidgetReduceCtx::default(),
        );
        assert!(outcome.is_consumed());
        let first = state.notice_body_scroll_y();
        assert!(first.is_some_and(|offset| (offset - TOAST_WHEEL_STEP).abs() < 0.01));

        let _ = expanded.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::Wheel {
                delta: Vec2::new(0.0, 3.0),
            },
            &WidgetReduceCtx::default(),
        );
        assert_eq!(state.notice_body_scroll_y(), Some(0.0));
        let _ = expanded.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::Wheel {
                delta: Vec2::new(0.0, -1000.0),
            },
            &WidgetReduceCtx::default(),
        );
        let clamped = state.notice_body_scroll_y();
        assert!(clamped.is_some_and(|offset| (offset - max_scroll).abs() < 0.01));

        let collapsed = long_entry();
        let collapsed_r = Rect::new(900.0, 400.0, TOAST_WIDTH, TOAST_COLLAPSED_MAX_HEIGHT);
        let mut collapsed_state = NoticeCopyState::new();
        let collapsed_outcome = collapsed.reduce(
            &mut collapsed_state,
            collapsed_r,
            &WidgetInputEvent::Wheel {
                delta: Vec2::new(0.0, -1.0),
            },
            &WidgetReduceCtx::default(),
        );
        assert!(!collapsed_outcome.is_consumed());
        assert_eq!(collapsed_state.notice_body_scroll_y(), None);

        let mut host_entry = expanded.clone();
        assert!(host_entry.scroll_body_by(TOAST_WHEEL_STEP, rect));
        assert!((host_entry.body_scroll_y - TOAST_WHEEL_STEP).abs() < 0.01);
        assert!(host_entry.scroll_body_by(max_scroll * 4.0, rect));
        assert!((host_entry.body_scroll_y - max_scroll).abs() < 0.01);
        assert!((host_entry.effective_body_scroll(None, rect) - max_scroll).abs() < 0.01);
    }

    #[test]
    fn emit_toast_keeps_body_lines_scrolled_into_view() {
        let mut toast = long_entry().with_expanded(true);
        toast.y_spring.value = 0.0;
        toast.opacity_spring.value = 1.0;
        let rect = Rect::new(900.0, 400.0, TOAST_WIDTH, TOAST_EXPANDED_MAX_HEIGHT);
        let body_view = toast.body_rect(rect);
        let content = toast.content_rect(rect);
        let total = toast.body_line_ranges(content.width()).len();
        assert!(total > 10, "message must wrap into many lines");
        let glyphs: Vec<GlyphQuad> = (0..total)
            .map(|index| {
                glyph_at(Rect::new(
                    content.origin.x,
                    body_view.origin.y + index as f32 * TOAST_BODY_LINE_HEIGHT,
                    content.width(),
                    TOAST_BODY_LINE_HEIGHT,
                ))
            })
            .collect();

        let scroll = TOAST_BODY_LINE_HEIGHT * 5.0;
        toast.body_scroll_y = scroll;
        let out = emit_toast(41, &toast, rect, &glyphs, ControlState::default());
        let rendered = glyph_primitive_count(&out.output.overlays[0].primitives);
        let expected = (0..total)
            .filter(|index| {
                let top = body_view.origin.y + *index as f32 * TOAST_BODY_LINE_HEIGHT - scroll;
                top >= body_view.origin.y - 0.5
                    && top + TOAST_BODY_LINE_HEIGHT <= body_view.max().y + 0.5
            })
            .count();
        let legacy = (0..total)
            .filter(|index| {
                let top = body_view.origin.y + *index as f32 * TOAST_BODY_LINE_HEIGHT;
                top >= body_view.origin.y - 0.5
                    && top + TOAST_BODY_LINE_HEIGHT <= body_view.max().y + 0.5
            })
            .count();
        assert_eq!(rendered, expected, "scrolled-in lines must survive");
        assert!(expected < legacy, "scroll must leave the viewport top");
        assert!(rendered > TOAST_COLLAPSED_MAX_LINES);
    }

    #[test]
    fn expanded_scrollable_toast_keeps_24_state_primitive_count_stable() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{FluentColorIcon, IconAtlas};

        let mut toast = long_entry()
            .with_expanded(true)
            .copyable(true)
            .with_icon(FluentColorIcon::TaskCenter);
        toast.y_spring.value = 0.0;
        toast.opacity_spring.value = 1.0;
        let rect = Rect::new(900.0, 400.0, TOAST_WIDTH, TOAST_EXPANDED_MAX_HEIGHT);
        let (_, lines) = toast.wrapped_selectable_lines(rect, 0.0);
        assert!(lines.len() > TOAST_COLLAPSED_MAX_LINES + 1);
        let glyphs: Vec<GlyphQuad> = lines.iter().map(|line| glyph_at(line.rect)).collect();

        let mut atlas = IconAtlas::new();
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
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
                        let mut out = emit_toast(42, &toast, rect, &glyphs, control);
                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                            &mut out.output,
                            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                        );
                        counts.push(out.output.overlays[0].primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "expanded Toast 24-state overlay primitive counts diverged: {counts:?}"
        );
    }

    #[test]
    fn render_entries_locks_dismissing_slot_without_head_insertion_when_hidden_exists() {
        let mut stack = ToastStack::new().with_max_visible(3);
        for id in 1..=4 {
            stack.push(entry(id));
        }
        let before: Vec<u64> = stack.render_entries().into_iter().map(|e| e.id).collect();
        assert_eq!(before, vec![2, 3, 4]);
        assert_eq!(stack.hidden_count(), 1);

        assert!(stack.dismiss(2));
        let after_slot0: Vec<u64> = stack.render_entries().into_iter().map(|e| e.id).collect();
        assert_eq!(after_slot0, vec![2, 3, 4]);
        assert!(after_slot0.len() <= 3);
        assert_eq!(stack.hidden_count(), 1);

        stack.push(entry(5));
        let after_push: Vec<u64> = stack.render_entries().into_iter().map(|e| e.id).collect();
        assert_eq!(after_push, vec![2, 4, 5]);
        assert!(after_push.len() <= 3);
    }

    #[test]
    fn hidden_toast_dismiss_and_expiry_remove_immediately() {
        let mut stack = ToastStack::new().with_max_visible(2);
        stack.push(entry(1).with_duration(100.0));
        stack.push(entry(2).with_duration(5000.0));
        stack.push(entry(3).with_duration(5000.0));
        stack.push(entry(4).with_duration(5000.0));

        assert!(stack.dismiss(2));
        assert!(stack.entry(2).is_none());
        let visible_ids: Vec<u64> = stack.render_entries().into_iter().map(|e| e.id).collect();
        assert_eq!(visible_ids, vec![3, 4]);

        let tick = stack.tick(150.0, MotionPolicy::normal());
        assert!(tick.expired.contains(&1));
        assert!(stack.entry(1).is_none());
    }

    #[test]
    fn toast_anchor_slide_sign_moves_top_upward_and_bottom_downward() {
        let slot = Rect::new(900.0, 200.0, 340.0, 68.0);
        for (anchor, expected_sign) in [
            (ToastAnchor::TopStart, -1.0_f32),
            (ToastAnchor::TopEnd, -1.0_f32),
            (ToastAnchor::BottomStart, 1.0_f32),
            (ToastAnchor::BottomEnd, 1.0_f32),
        ] {
            assert_eq!(anchor.slide_sign(), expected_sign);

            let entering = entry(1).with_anchor(anchor);
            let enter_out = emit_toast(10, &entering, slot, &[], ControlState::default());
            let enter_y = enter_out.output.overlays[0].bounds.origin.y;
            assert!((enter_y - (slot.origin.y + TOAST_SLIDE_IN * expected_sign)).abs() < 1e-4);

            let mut exiting = entry(2).with_anchor(anchor);
            exiting.y_spring.value = TOAST_SLIDE_OUT;
            exiting.layout_y_spring.value = 5.0;
            exiting.begin_dismiss();
            let exit_out = emit_toast(11, &exiting, slot, &[], ControlState::default());
            let exit_y = exit_out.output.overlays[0].bounds.origin.y;
            let expected_y = slot.origin.y + TOAST_SLIDE_OUT * expected_sign + 5.0;
            assert!((exit_y - expected_y).abs() < 1e-4);
        }
    }

    #[test]
    fn emit_toast_suppresses_all_overlay_hits_while_dismissing() {
        let mut toast = entry(9)
            .with_action("Undo")
            .with_details("Details")
            .copyable(true);
        toast.y_spring.value = 0.0;
        toast.opacity_spring.value = 1.0;
        let rect = Rect::new(900.0, 600.0, 340.0, 68.0);

        let active_out = emit_toast(20, &toast, rect, &[], ControlState::default());
        assert!(!active_out.output.overlays[0].hits.is_empty());
        assert!(active_out.action.is_some());
        assert!(active_out.details.is_some());
        assert!(active_out.copy.is_some());

        toast.begin_dismiss();
        let dismissing_out = emit_toast(20, &toast, rect, &[], ControlState::default());
        assert!(
            dismissing_out.output.overlays[0].hits.is_empty(),
            "dismissing toast must emit zero overlay hits"
        );
        assert!(dismissing_out.action.is_none());
        assert!(dismissing_out.details.is_none());
        assert!(dismissing_out.expand.is_none());
        assert!(dismissing_out.copy.is_none());
    }

    #[test]
    fn sync_layout_targets_and_by_id_align_visible_window_without_corrupting_hidden() {
        let mut stack = ToastStack::new().with_max_visible(2);
        stack.push(entry(1));
        stack.push(entry(2));
        stack.push(entry(3));

        let layout = ToastLayout::new(Rect::new(0.0, 0.0, 1280.0, 720.0), 320.0);
        let initial_slots = layout.slots_for_heights(&[48.0, 72.0]);
        stack.sync_layout_targets(&initial_slots, MotionPolicy::normal());

        assert_eq!(stack.entry(1).unwrap().last_slot_y, None);
        assert_eq!(stack.entry(1).unwrap().layout_y_spring.value, 0.0);
        assert_eq!(
            stack.entry(2).unwrap().last_slot_y,
            Some(initial_slots[0].origin.y)
        );
        assert_eq!(
            stack.entry(3).unwrap().last_slot_y,
            Some(initial_slots[1].origin.y)
        );

        let expanded_slots = layout.slots_for_heights(&[96.0, 72.0]);
        stack.sync_layout_targets_by_id(
            &[(2, expanded_slots[0]), (3, expanded_slots[1])],
            MotionPolicy::normal(),
        );
        assert_eq!(stack.entry(1).unwrap().layout_y_spring.value, 0.0);
        assert!(stack.entry(3).unwrap().layout_y_spring.value > 40.0);
    }

    #[test]
    fn emit_toast_binds_hardware_clips_for_text_and_button_glyphs() {
        use unbound_gpu::data::PrimType;

        let toast = ToastEntry::new(77, "Clipped", Severity::Info)
            .copyable(true)
            .with_action("Retry");
        let rect = Rect::new(880.0, 560.0, 320.0, 88.0);
        let title_glyph = glyph_at(Rect::new(rect.origin.x + 40.0, rect.origin.y + 12.0, 12.0, 12.0));
        let btn_glyph = glyph_at(Rect::new(rect.origin.x + 40.0, rect.max().y - 24.0, 12.0, 12.0));
        let out = render_toast_with_button_glyphs(
            77,
            &toast,
            rect,
            &[title_glyph],
            &[btn_glyph],
            ControlState::default(),
        );
        let ov = &out.output.overlays[0];
        assert!(ov.clips.len() >= 2, "expected content and button clips");
        let bounds = ov.bounds;
        for clip in &ov.clips {
            let [l, t, r, b] = clip.aabb_clip;
            assert!(l >= bounds.origin.x);
            assert!(t >= bounds.origin.y);
            assert!(r <= bounds.max().x);
            assert!(b <= bounds.max().y);
        }
        let content_clip = &ov.clips[0];
        let close_r = toast.close_rect(rect);
        assert!(content_clip.aabb_clip[2] <= close_r.origin.x);
        if let Some(copy_r) = toast.copy_rect(rect) {
            assert!(content_clip.aabb_clip[2] <= copy_r.origin.x);
        }
        let glyph_prims: Vec<_> = ov
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .collect();
        assert_eq!(glyph_prims.len(), 2);
        for prim in glyph_prims {
            assert_ne!(prim.clip_idx, CLIP_NONE);
            assert!((prim.clip_idx as usize) < ov.clips.len());
        }
    }

    #[test]
    fn bottom_end_independent_vertical_margin_keeps_right_edge_aligned() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let layout = ToastLayout::new(viewport, 360.0)
            .with_anchor(ToastAnchor::BottomEnd)
            .with_margin(16.0)
            .with_vertical_margin(114.0);

        assert_eq!(layout.horizontal_margin(), 16.0);
        assert_eq!(layout.vertical_margin(), 114.0);

        let slots = layout.slots_for_heights(&[48.0, 68.0]);
        assert_eq!(slots.len(), 2);
        assert!((slots[0].max().x - (viewport.max().x - 16.0)).abs() < 0.001);
        assert!((slots[1].max().x - (viewport.max().x - 16.0)).abs() < 0.001);
        assert!((slots[0].max().y - (viewport.max().y - 114.0)).abs() < 0.001);

        let summary = layout.summary_rect(&[]);
        assert!((summary.max().x - (viewport.max().x - 16.0)).abs() < 0.001);
        assert!((summary.max().y - (viewport.max().y - 114.0)).abs() < 0.001);

        let empty_stack = layout.stack_rect_for_heights(&[]);
        assert!((empty_stack.origin.x - (viewport.max().x - 16.0)).abs() < 0.001);
        assert!((empty_stack.origin.y - (viewport.max().y - 114.0)).abs() < 0.001);

        let xy = ToastLayout::new(viewport, 360.0).with_margin_xy(16.0, 114.0);
        assert_eq!(xy, layout);
        let reset = xy.with_margin(24.0);
        assert_eq!(reset.horizontal_margin(), 24.0);
        assert_eq!(reset.vertical_margin(), 24.0);
    }
}
