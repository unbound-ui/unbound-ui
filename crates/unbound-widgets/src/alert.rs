//! Inline notification banner (`Alert` / canonical Fluent 2 `InfoBar`).
//!
//! `AlertDesc` is an in-page persistent status and remediation banner: unlike floating toasts
//! it does not auto-expire, and unlike modal dialogs it does not block the user's workflow.
//! Severity is communicated simultaneously through semantic `WidgetIcon` + text dual coding,
//! a left semantic accent bar, a `1px Token::CARD_BORDER` outline, and an accessible live region.
//!
//! Fluent 2 visual restraint invariants:
//! - Zero `BadgeDesc` usage and zero `999.0` full-pill radii (`4.0dp` banner and action corners).
//! - At most one `Token::PRIMARY` filled CTA per banner; two or more equal-emphasis primary
//!   actions automatically demote to neutral `Token::CONTROL_FILL`.
//! - Default `copyable = true` with selectable text and one-click copy support.

use core::ops::Range;

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuClipNode, GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphQuad, TextEngine, TextStyle};
use unbound_theme::Token;

use crate::copy_button::{
    NOTICE_COPY_BUTTON_SIZE, emit_compact_copy_button, format_copyable_notice_text,
};
use crate::notice::{
    NoticeAction, NoticeActionEmphasis, effective_action_emphasis, normalize_notice_actions,
};
use crate::primitive::{instance, outlined, surface};
use crate::shell::{WidgetIcon, push_widget_icon_command};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// Left semantic accent bar width (`4dp`, matching WinUI `InfoBar`).
pub const ALERT_ACCENT_WIDTH: f32 = 4.0;
/// Horizontal banner padding (`16dp`, matching WinUI `InfoBarContentRootPadding`).
pub const ALERT_PADDING: f32 = 16.0;
/// Semantic severity icon diameter (`16dp`, matching WinUI `InfoBarIconFontSize`).
pub const ALERT_ICON_SIZE: f32 = 16.0;
/// Close button square size (`38dp`, matching WinUI `InfoBarCloseButtonSize`).
pub const ALERT_CLOSE_SIZE: f32 = 38.0;
/// Outer margin of the close button from top/right edges (`5dp`).
const ALERT_CLOSE_MARGIN: f32 = 5.0;
/// Close cross stroke inset (`38 - 2*11 = 16dp` glyph size).
const ALERT_CLOSE_INSET: f32 = 11.0;
/// Banner corner radius (`4dp`, matching WinUI `ControlCornerRadius`).
pub const ALERT_RADIUS: f32 = 4.0;
/// Title font size in logical pixels.
pub const ALERT_TITLE_FONT_SIZE: f32 = 13.5;
/// Title font weight (SemiBold, avoiding Bold 700).
pub const ALERT_TITLE_WEIGHT: u16 = 600;
/// Single-line title height in logical pixels.
pub const ALERT_TITLE_LINE_HEIGHT: f32 = 18.0;
/// Body message font size in logical pixels.
pub const ALERT_MESSAGE_FONT_SIZE: f32 = 12.0;
/// Body message font weight.
pub const ALERT_MESSAGE_WEIGHT: u16 = 400;
/// Single-line body message height in logical pixels.
pub const ALERT_MESSAGE_LINE_HEIGHT: f32 = 18.0;
/// Vertical gap between title and body message blocks.
pub const ALERT_SECTION_GAP: f32 = 4.0;
/// Symmetric vertical padding in logical pixels.
pub const ALERT_VERTICAL_PADDING: f32 = 12.0;
/// Local clip-table index for the alert text content region.
pub const ALERT_CONTENT_CLIP_IDX: u32 = 0;

/// Minimum action button width in logical pixels.
pub const ALERT_ACTION_MIN_WIDTH: f32 = 56.0;
/// Action button height in logical pixels.
pub const ALERT_ACTION_HEIGHT: f32 = 32.0;
/// Action button corner radius (`4dp`, never `999.0` full-pill).
pub const ALERT_ACTION_RADIUS: f32 = 4.0;
/// Horizontal and vertical gap between action buttons.
pub const ALERT_ACTION_GAP: f32 = 8.0;
/// Horizontal inner padding on each side of an action button label.
pub const ALERT_ACTION_PAD_X: f32 = 12.0;
/// Action button label font size in logical pixels.
pub const ALERT_ACTION_FONT_SIZE: f32 = 12.5;
/// Action button label font weight (Medium 500, avoiding Bold 700).
pub const ALERT_ACTION_FONT_WEIGHT: u16 = 500;
/// Leading icon size inside an action button.
pub const ALERT_ACTION_ICON_SIZE: f32 = 14.0;
/// Gap between an action button's leading icon and its label.
pub const ALERT_ACTION_ICON_GAP: f32 = 6.0;
/// Vertical gap between text content and wrapped bottom-row action buttons.
pub const ALERT_ACTION_ROW_TOP_GAP: f32 = 10.0;
/// Minimum comfortable inline text width before actions wrap to a bottom row.
const ALERT_MIN_INLINE_TEXT_WIDTH: f32 = 180.0;
/// Top header band height used to vertically align chrome icons when actions wrap to bottom.
const ALERT_HEADER_BAND_HEIGHT: f32 = 48.0;

/// Returns the deterministic sub-control node key for the built-in copy button.
#[must_use]
pub const fn alert_copy_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA1E7
}

/// Returns the deterministic sub-control node key for the action button at `index`.
#[must_use]
pub const fn alert_action_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xA1AC_0000_u64.wrapping_add(index as u64))
}

/// Maps a hit sub-control node key back to its action index, if it belongs to `node`.
#[must_use]
pub fn alert_action_index_for_hit(node: u64, hit_node: u64, action_count: usize) -> Option<usize> {
    (0..action_count).find(|&idx| alert_action_node(node, idx) == hit_node)
}

/// Semantic severity category for inline alerts, banners, and notices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Severity {
    /// Neutral informational status.
    #[default]
    Info,
    /// Completed or healthy state.
    Success,
    /// Attention needed before failure occurs.
    Warning,
    /// Error or failure state.
    Error,
}

impl Severity {
    /// Low-saturation banner surface fill token.
    #[must_use]
    pub fn fill(self) -> Token {
        match self {
            Self::Info => Token::INFO_SOFT,
            Self::Success => Token::SUCCESS_SOFT,
            Self::Warning => Token::WARNING_SOFT,
            Self::Error => Token::ERROR_SOFT,
        }
    }

    /// Semantic accent token used for the left bar and leading icon.
    #[must_use]
    pub fn accent(self) -> Token {
        match self {
            Self::Info => Token::INFO,
            Self::Success => Token::SUCCESS,
            Self::Warning => Token::WARNING,
            Self::Error => Token::ERROR,
        }
    }

    /// Screen-reader severity prefix announced alongside the title.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Success => "Success",
            Self::Warning => "Warning",
            Self::Error => "Error",
        }
    }
}

/// Computed layout for multi-action buttons inside an inline `InfoBar` or `Banner`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlertActionLayout {
    /// Bounding rectangles for each action in `desc.actions` order.
    pub rects: Vec<Rect>,
    /// Whether the actions wrapped onto a dedicated bottom row below the text block.
    pub wrapped_to_bottom: bool,
    /// Total vertical height occupied by the wrapped bottom action rows (`0.0` when inline or empty).
    pub bottom_rows_height: f32,
}

/// Per-sub-control interaction states for [`AlertDesc::render_with_actions`].
///
/// Keeping separate `ControlState` entries per interactive part prevents hovering or
/// pressing one button from collapsing into a whole-banner hover/press state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlertControlStates {
    /// Banner container state (disabled and focus ring).
    pub container: ControlState,
    /// Independent state for the optional dismiss close button.
    pub close: ControlState,
    /// Independent state for the optional built-in copy button.
    pub copy: ControlState,
    /// Independent states for each action button in `desc.actions` order.
    pub actions: Vec<ControlState>,
}

impl AlertControlStates {
    /// Builds legacy-compatible states from a single container [`ControlState`].
    ///
    /// Action buttons inherit only `disabled` so hovering the banner surface does not
    /// highlight every action button simultaneously.
    #[must_use]
    pub fn from_container(control: ControlState, action_count: usize) -> Self {
        let idle_action = ControlState {
            disabled: control.disabled,
            ..ControlState::default()
        };
        Self {
            container: control,
            close: control,
            copy: control,
            actions: vec![idle_action; action_count],
        }
    }

    /// Builds container-only states where sub-controls stay idle (preserving `disabled`)
    /// unless explicitly overridden.
    #[must_use]
    pub fn container_only(control: ControlState, action_count: usize) -> Self {
        let idle_sub = ControlState {
            disabled: control.disabled,
            ..ControlState::default()
        };
        Self {
            container: control,
            close: idle_sub,
            copy: idle_sub,
            actions: vec![idle_sub; action_count],
        }
    }

    /// Returns the interaction state for the action at `index`.
    #[must_use]
    pub fn action_state(&self, index: usize) -> ControlState {
        let mut st = self.actions.get(index).copied().unwrap_or_default();
        if self.container.disabled {
            st.disabled = true;
        }
        st
    }
}

/// Inline notification banner (`InfoBar`) descriptor.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertDesc {
    /// Outer banner rectangle.
    pub rect: Rect,
    /// Semantic severity category.
    pub severity: Severity,
    /// Primary title text.
    pub title: String,
    /// Optional descriptive body message.
    pub message: String,
    /// Optional custom semantic icon; replaces the default severity mark when non-`None`.
    pub icon: WidgetIcon,
    /// Remediation or follow-up action buttons (normalized to at most one `Primary` CTA).
    pub actions: Vec<NoticeAction>,
    /// Whether the dismiss close button is shown.
    pub dismissible: bool,
    /// Whether the built-in one-click copy button is shown (defaults to `true`).
    pub copyable: bool,
    /// Whether the built-in copy button is currently showing the 1500ms copied checkmark.
    pub copied: bool,
    /// Banner corner radius (`4.0dp` by default).
    pub radius: f32,
    /// Base draw-order key.
    pub z: u16,
}

impl AlertDesc {
    /// Creates an inline `AlertDesc` (`InfoBar`) with default `copyable = true`.
    #[must_use]
    pub fn new(rect: Rect, severity: Severity, title: impl Into<String>) -> Self {
        Self {
            rect,
            severity,
            title: title.into(),
            message: String::new(),
            icon: WidgetIcon::None,
            actions: Vec::new(),
            dismissible: false,
            copyable: true,
            copied: false,
            radius: ALERT_RADIUS,
            z: 540,
        }
    }

    /// Attaches a custom semantic icon (replaces the default severity geometry when non-`None`).
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// Attaches descriptive body copy.
    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }

    /// Appends an action button and enforces the Fluent 2 single-primary-CTA restraint.
    #[must_use]
    pub fn with_action(mut self, action: NoticeAction) -> Self {
        self.actions.push(action);
        normalize_notice_actions(&mut self.actions);
        self
    }

    /// Replaces the action list and enforces the Fluent 2 single-primary-CTA restraint.
    #[must_use]
    pub fn with_actions(mut self, mut actions: Vec<NoticeAction>) -> Self {
        normalize_notice_actions(&mut actions);
        self.actions = actions;
        self
    }

    /// Enables the dismiss close button.
    #[must_use]
    pub fn dismissible(mut self) -> Self {
        self.dismissible = true;
        self
    }

    /// Configures whether the built-in one-click copy button is displayed (default `true`).
    #[must_use]
    pub const fn copyable(mut self, copyable: bool) -> Self {
        self.copyable = copyable;
        self
    }

    /// Sets whether the built-in copy button displays the copied checkmark state.
    #[must_use]
    pub const fn with_copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    /// Returns the full text written to the clipboard on one-click copy.
    #[must_use]
    pub fn copy_text(&self) -> String {
        format_copyable_notice_text(&self.title, &self.message)
    }

    /// Left semantic accent bar rectangle.
    #[must_use]
    pub fn accent_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            ALERT_ACCENT_WIDTH.min(self.rect.size.x),
            self.rect.size.y,
        )
    }

    /// Vertical alignment band height for leading/trailing chrome controls.
    fn chrome_band_height(&self) -> f32 {
        if !self.actions.is_empty() && self.rect.height() > ALERT_HEADER_BAND_HEIGHT + 16.0 {
            ALERT_HEADER_BAND_HEIGHT
        } else {
            self.rect.height()
        }
    }

    /// Leading severity icon rectangle.
    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        let band_h = self.chrome_band_height();
        Rect::new(
            self.rect.origin.x + ALERT_ACCENT_WIDTH + ALERT_PADDING,
            self.rect.origin.y + (band_h - ALERT_ICON_SIZE) * 0.5,
            ALERT_ICON_SIZE,
            ALERT_ICON_SIZE,
        )
    }

    /// Dismiss close button rectangle when `dismissible == true`.
    #[must_use]
    pub fn close_rect(&self) -> Option<Rect> {
        self.dismissible.then(|| {
            let band_h = self.chrome_band_height();
            let size = ALERT_CLOSE_SIZE.min(band_h.max(16.0));
            Rect::new(
                self.rect.max().x - ALERT_CLOSE_MARGIN - size,
                self.rect.origin.y + (band_h - size) * 0.5,
                size,
                size,
            )
        })
    }

    /// Built-in compact copy button rectangle when `copyable == true`.
    #[must_use]
    pub fn copy_rect(&self) -> Option<Rect> {
        self.copyable.then(|| {
            let band_h = self.chrome_band_height();
            let size = NOTICE_COPY_BUTTON_SIZE.min(band_h.max(16.0));
            let right_edge = match self.close_rect() {
                Some(close) => close.origin.x - 4.0,
                None => self.rect.max().x - ALERT_PADDING,
            };
            Rect::new(
                (right_edge - size).max(self.rect.origin.x),
                self.rect.origin.y + (band_h - size) * 0.5,
                size,
                size,
            )
        })
    }

    /// Right boundary available for header text or inline actions (left of copy/close chrome).
    fn header_right_edge(&self) -> f32 {
        if let Some(copy) = self.copy_rect() {
            copy.origin.x - 8.0
        } else if let Some(close) = self.close_rect() {
            close.origin.x - 6.0
        } else {
            self.rect.max().x - ALERT_PADDING
        }
    }

    /// Computes dynamic action button layout using measured label widths from `engine`.
    #[must_use]
    pub fn layout_actions(&self, engine: &mut TextEngine) -> AlertActionLayout {
        if self.actions.is_empty() {
            return AlertActionLayout::default();
        }
        let widths = measure_action_label_widths(&self.actions, engine);
        self.layout_actions_with_widths(&widths)
    }

    /// Computes dynamic action button layout using a heuristic width estimate when no
    /// [`TextEngine`] is available.
    #[must_use]
    pub fn layout_actions_estimated(&self) -> AlertActionLayout {
        if self.actions.is_empty() {
            return AlertActionLayout::default();
        }
        let widths = estimate_action_label_widths(&self.actions);
        self.layout_actions_with_widths(&widths)
    }

    /// Computes inline or bottom-row wrapped action button rectangles for pre-measured label widths.
    #[must_use]
    pub fn layout_actions_with_widths(&self, label_widths: &[f32]) -> AlertActionLayout {
        let text_left = self.icon_rect().max().x + 10.0;
        let inline_right = self.header_right_edge();
        let row_right = (self.rect.max().x - ALERT_PADDING).max(text_left);
        layout_notice_actions_in_bar(
            &self.actions,
            label_widths,
            self.rect,
            text_left,
            inline_right,
            row_right,
            ALERT_VERTICAL_PADDING,
            self.message.is_empty(),
        )
    }

    /// Text content rectangle excluding leading chrome, trailing chrome, and laid-out actions.
    #[must_use]
    pub fn content_rect_with_actions(&self, action_layout: &AlertActionLayout) -> Rect {
        let icon = self.icon_rect();
        let left = icon.max().x + 10.0;
        let mut right = self.header_right_edge();
        let pad_y = ALERT_VERTICAL_PADDING.min((self.rect.height() * 0.25).max(0.0));
        let top = self.rect.origin.y + pad_y;
        let mut bottom = self.rect.max().y - pad_y;

        if !action_layout.rects.is_empty() {
            if action_layout.wrapped_to_bottom {
                bottom = (action_layout.rects[0].origin.y - ALERT_ACTION_ROW_TOP_GAP).max(top);
            } else {
                right = right.min(action_layout.rects[0].origin.x - ALERT_ACTION_GAP);
            }
        }

        Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
    }

    /// Symmetric text content area between the leading icon and trailing controls.
    #[must_use]
    pub fn content_rect(&self) -> Rect {
        if self.actions.is_empty() {
            let icon = self.icon_rect();
            let left = icon.max().x + 10.0;
            let right = self.header_right_edge();
            let pad_y = ALERT_VERTICAL_PADDING.min((self.rect.height() * 0.25).max(0.0));
            return Rect::new(
                left,
                self.rect.origin.y + pad_y,
                (right - left).max(0.0),
                (self.rect.size.y - pad_y * 2.0).max(0.0),
            );
        }
        let action_layout = self.layout_actions_estimated();
        self.content_rect_with_actions(&action_layout)
    }

    /// Total horizontal width consumed by non-text chrome (accent bar, icon, padding, copy/close).
    #[must_use]
    pub fn chrome_horizontal_inset(&self) -> f32 {
        let right_inset = match (self.copyable, self.dismissible) {
            (true, true) => {
                ALERT_CLOSE_MARGIN + ALERT_CLOSE_SIZE + 4.0 + NOTICE_COPY_BUTTON_SIZE + 8.0
            }
            (true, false) => ALERT_PADDING + NOTICE_COPY_BUTTON_SIZE + 8.0,
            (false, true) => ALERT_CLOSE_MARGIN + ALERT_CLOSE_SIZE + 6.0,
            (false, false) => ALERT_PADDING,
        };
        ALERT_ACCENT_WIDTH + ALERT_PADDING + ALERT_ICON_SIZE + 10.0 + right_inset
    }

    /// Computes available horizontal text width for a given outer banner width.
    #[must_use]
    pub fn content_width_for(&self, total_width: f32) -> f32 {
        let mut probe = self.clone();
        probe.rect = Rect::new(0.0, 0.0, total_width.max(1.0), 48.0);
        probe.content_rect().width()
    }

    /// Measures required width and height for `max_width`, including text wrapping and
    /// inline vs bottom-row wrapped action buttons.
    #[must_use]
    pub fn measure_for_width(&self, max_width: f32, engine: &mut TextEngine) -> Vec2 {
        let outer_w = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            max_width.max(1.0)
        };
        let mut probe = self.clone();
        probe.rect = Rect::new(0.0, 0.0, outer_w, 48.0);

        let action_widths = measure_action_label_widths(&self.actions, engine);
        let action_layout = probe.layout_actions_with_widths(&action_widths);
        let avail_w = if action_layout.rects.is_empty() || action_layout.wrapped_to_bottom {
            (probe.header_right_edge() - (probe.icon_rect().max().x + 10.0)).max(1.0)
        } else {
            probe.content_rect_with_actions(&action_layout).width().max(1.0)
        };

        let (title_ranges, title_w) = if self.title.is_empty() {
            (Vec::new(), 0.0)
        } else {
            wrap_text_ranges(
                engine,
                &self.title,
                ALERT_TITLE_FONT_SIZE,
                ALERT_TITLE_WEIGHT,
                avail_w,
            )
        };
        let (msg_ranges, msg_w) = if self.message.is_empty() {
            (Vec::new(), 0.0)
        } else {
            wrap_text_ranges(
                engine,
                &self.message,
                ALERT_MESSAGE_FONT_SIZE,
                ALERT_MESSAGE_WEIGHT,
                avail_w,
            )
        };
        let title_h = (title_ranges.len() as f32) * ALERT_TITLE_LINE_HEIGHT;
        let msg_h = (msg_ranges.len() as f32) * ALERT_MESSAGE_LINE_HEIGHT;
        let gap = if !title_ranges.is_empty() && !msg_ranges.is_empty() {
            ALERT_SECTION_GAP
        } else {
            0.0
        };
        let actions_extra_h = if action_layout.wrapped_to_bottom {
            ALERT_ACTION_ROW_TOP_GAP + action_layout.bottom_rows_height
        } else {
            0.0
        };
        let block_h = title_h + gap + msg_h + actions_extra_h;
        let min_h = if !action_layout.rects.is_empty() && !action_layout.wrapped_to_bottom {
            (ALERT_ACTION_HEIGHT + ALERT_VERTICAL_PADDING * 2.0)
                .max(if self.message.is_empty() { 48.0 } else { 68.0 })
        } else if self.message.is_empty() {
            48.0
        } else {
            68.0
        };
        let total_h = (block_h + ALERT_VERTICAL_PADDING * 2.0)
            .max(min_h)
            .max(self.rect.height())
            .ceil();
        let inline_actions_w = if !action_layout.rects.is_empty() && !action_layout.wrapped_to_bottom
        {
            let first_x = action_layout.rects[0].origin.x;
            let last_x = action_layout.rects.last().map_or(first_x, |r| r.max().x);
            (last_x - first_x).max(0.0) + ALERT_ACTION_GAP
        } else {
            0.0
        };
        let measured_w = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            (title_w.max(msg_w) + inline_actions_w + self.chrome_horizontal_inset())
                .min(outer_w)
                .max(220.0_f32.min(outer_w))
                .ceil()
        };
        Vec2::new(measured_w, total_h)
    }

    /// Wraps title and message into `content_r.width()` and returns selectable text lines
    /// aligned with [`Self::copy_text`].
    #[must_use]
    pub fn wrapped_selectable_lines(
        &self,
        _rect: Rect,
        content_r: Rect,
        engine: &mut TextEngine,
    ) -> Vec<crate::selectable_text::SelectableTextLine> {
        let avail_w = content_r.width().max(1.0);
        let (title_ranges, _) = if self.title.is_empty() {
            (Vec::new(), 0.0)
        } else {
            wrap_text_ranges(
                engine,
                &self.title,
                ALERT_TITLE_FONT_SIZE,
                ALERT_TITLE_WEIGHT,
                avail_w,
            )
        };
        let (msg_ranges, _) = if self.message.is_empty() {
            (Vec::new(), 0.0)
        } else {
            wrap_text_ranges(
                engine,
                &self.message,
                ALERT_MESSAGE_FONT_SIZE,
                ALERT_MESSAGE_WEIGHT,
                avail_w,
            )
        };
        let title_h = (title_ranges.len() as f32) * ALERT_TITLE_LINE_HEIGHT;
        let msg_h = (msg_ranges.len() as f32) * ALERT_MESSAGE_LINE_HEIGHT;
        let gap = if !title_ranges.is_empty() && !msg_ranges.is_empty() {
            ALERT_SECTION_GAP
        } else {
            0.0
        };
        let block_h = title_h + gap + msg_h;
        let top = if block_h <= content_r.height() {
            content_r.origin.y + (content_r.height() - block_h) * 0.5
        } else {
            content_r.origin.y
        };
        let mut lines = Vec::with_capacity(title_ranges.len() + msg_ranges.len());
        let mut y = top;
        for range in title_ranges {
            lines.push(crate::selectable_text::SelectableTextLine::new(
                range,
                Rect::new(
                    content_r.origin.x,
                    y,
                    content_r.width(),
                    ALERT_TITLE_LINE_HEIGHT,
                ),
                ALERT_TITLE_FONT_SIZE,
                ALERT_TITLE_WEIGHT,
            ));
            y += ALERT_TITLE_LINE_HEIGHT;
        }
        if !self.title.is_empty() && !msg_ranges.is_empty() {
            y += ALERT_SECTION_GAP;
        }
        let msg_base = if !self.title.is_empty() {
            self.title.len() + 1
        } else {
            0
        };
        for range in msg_ranges {
            lines.push(crate::selectable_text::SelectableTextLine::new(
                (msg_base + range.start)..(msg_base + range.end),
                Rect::new(
                    content_r.origin.x,
                    y,
                    content_r.width(),
                    ALERT_MESSAGE_LINE_HEIGHT,
                ),
                ALERT_MESSAGE_FONT_SIZE,
                ALERT_MESSAGE_WEIGHT,
            ));
            y += ALERT_MESSAGE_LINE_HEIGHT;
        }
        lines
    }
}

/// Measures label widths for a slice of [`NoticeAction`] using `engine`.
pub(crate) fn measure_action_label_widths(
    actions: &[NoticeAction],
    engine: &mut TextEngine,
) -> Vec<f32> {
    let mut style = TextStyle::sized(ALERT_ACTION_FONT_SIZE);
    style.weight = ALERT_ACTION_FONT_WEIGHT;
    actions
        .iter()
        .map(|action| engine.shape(&action.label, &style).width)
        .collect()
}

/// Estimates label widths for a slice of [`NoticeAction`] without a [`TextEngine`].
pub(crate) fn estimate_action_label_widths(actions: &[NoticeAction]) -> Vec<f32> {
    actions
        .iter()
        .map(|action| (action.label.chars().count() as f32) * 7.2)
        .collect()
}

/// Computes the button width for a single [`NoticeAction`].
pub(crate) fn compute_action_button_width(
    action: &NoticeAction,
    label_width: f32,
    max_row_width: f32,
) -> f32 {
    let icon_extra = match &action.icon {
        Some(icon) if !matches!(icon, WidgetIcon::None) => {
            ALERT_ACTION_ICON_SIZE + ALERT_ACTION_ICON_GAP
        }
        _ => 0.0,
    };
    let raw = (label_width + icon_extra + ALERT_ACTION_PAD_X * 2.0).max(ALERT_ACTION_MIN_WIDTH);
    raw.min(max_row_width.max(ALERT_ACTION_MIN_WIDTH)).ceil()
}

/// Shared inline-or-bottom-wrap action button layout for `AlertDesc` and `BannerDesc`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_notice_actions_in_bar(
    actions: &[NoticeAction],
    label_widths: &[f32],
    bar_rect: Rect,
    text_left: f32,
    inline_right: f32,
    row_right: f32,
    vertical_padding: f32,
    single_line_preferred: bool,
) -> AlertActionLayout {
    if actions.is_empty() {
        return AlertActionLayout::default();
    }
    let row_avail = (row_right - text_left).max(ALERT_ACTION_MIN_WIDTH);
    let btn_widths: Vec<f32> = actions
        .iter()
        .enumerate()
        .map(|(i, action)| {
            let lw = label_widths.get(i).copied().unwrap_or(0.0);
            compute_action_button_width(action, lw, row_avail)
        })
        .collect();
    let total_inline_w: f32 = btn_widths.iter().sum::<f32>()
        + ALERT_ACTION_GAP * (btn_widths.len().saturating_sub(1) as f32);
    let inline_avail = (inline_right - text_left).max(0.0);
    let fits_inline = single_line_preferred
        && total_inline_w + ALERT_ACTION_GAP + ALERT_MIN_INLINE_TEXT_WIDTH <= inline_avail;

    if fits_inline {
        let btn_y = bar_rect.origin.y + (bar_rect.height() - ALERT_ACTION_HEIGHT) * 0.5;
        let mut cur_x = (inline_right - total_inline_w).max(text_left);
        let mut rects = Vec::with_capacity(btn_widths.len());
        for w in btn_widths {
            rects.push(Rect::new(cur_x, btn_y, w, ALERT_ACTION_HEIGHT));
            cur_x += w + ALERT_ACTION_GAP;
        }
        return AlertActionLayout {
            rects,
            wrapped_to_bottom: false,
            bottom_rows_height: 0.0,
        };
    }

    // Wrap into one or more bottom rows flowing left-to-right from `text_left` to `row_right`.
    let mut rows: Vec<Vec<f32>> = Vec::new();
    let mut cur_row: Vec<f32> = Vec::new();
    let mut cur_w = 0.0_f32;
    for w in btn_widths {
        let next_w = if cur_row.is_empty() {
            w
        } else {
            cur_w + ALERT_ACTION_GAP + w
        };
        if !cur_row.is_empty() && next_w > row_avail {
            rows.push(cur_row);
            cur_row = vec![w];
            cur_w = w;
        } else {
            cur_row.push(w);
            cur_w = next_w;
        }
    }
    if !cur_row.is_empty() {
        rows.push(cur_row);
    }

    let row_count = rows.len();
    let bottom_rows_height = (row_count as f32) * ALERT_ACTION_HEIGHT
        + (row_count.saturating_sub(1) as f32) * ALERT_ACTION_GAP;
    let start_y = (bar_rect.max().y - vertical_padding - bottom_rows_height)
        .max(bar_rect.origin.y + vertical_padding);

    let mut rects = Vec::with_capacity(actions.len());
    for (row_idx, row) in rows.into_iter().enumerate() {
        let y = start_y + (row_idx as f32) * (ALERT_ACTION_HEIGHT + ALERT_ACTION_GAP);
        let mut x = text_left;
        for w in row {
            rects.push(Rect::new(x, y, w, ALERT_ACTION_HEIGHT));
            x += w + ALERT_ACTION_GAP;
        }
    }

    AlertActionLayout {
        rects,
        wrapped_to_bottom: true,
        bottom_rows_height,
    }
}

/// Computes the label rectangle inside an action button (accounting for an optional leading icon).
#[must_use]
pub(crate) fn action_button_label_rect(btn_rect: Rect, action: &NoticeAction) -> Rect {
    let has_icon = matches!(&action.icon, Some(icon) if !matches!(icon, WidgetIcon::None));
    let left_pad = if has_icon {
        ALERT_ACTION_PAD_X + ALERT_ACTION_ICON_SIZE + ALERT_ACTION_ICON_GAP
    } else {
        ALERT_ACTION_PAD_X
    };
    Rect::new(
        btn_rect.origin.x + left_pad,
        btn_rect.origin.y,
        (btn_rect.width() - left_pad - ALERT_ACTION_PAD_X).max(0.0),
        btn_rect.height(),
    )
}

/// Resolves Fluent 2 fill, border, border-width, and foreground tokens for an action button.
pub(crate) fn action_button_tokens(
    emphasis: NoticeActionEmphasis,
    state: ControlState,
) -> (Token, Token, f32, Token) {
    if state.disabled {
        return match emphasis {
            NoticeActionEmphasis::Subtle => {
                (Token::NONE, Token::NONE, 0.0, Token::TEXT_DISABLED)
            }
            NoticeActionEmphasis::Primary | NoticeActionEmphasis::Standard => (
                Token::CONTROL_DISABLED_BG,
                Token::CONTROL_DISABLED_BORDER,
                1.0,
                Token::TEXT_DISABLED,
            ),
        };
    }
    let hovered = state.phase == PointerPhase::Hovered;
    let pressed = state.phase == PointerPhase::Pressed;
    match emphasis {
        NoticeActionEmphasis::Primary => {
            let fill = if pressed {
                Token::PRIMARY_PRESSED
            } else if hovered {
                Token::PRIMARY_HOVER
            } else {
                Token::PRIMARY
            };
            (fill, Token::NONE, 0.0, Token::ON_PRIMARY)
        }
        NoticeActionEmphasis::Standard => {
            let fill = if pressed {
                Token::PRESSED
            } else if hovered {
                Token::CONTROL_HOVER
            } else {
                Token::CONTROL_FILL
            };
            let border = if hovered || pressed {
                Token::INPUT_BORDER_HOVER
            } else {
                Token::CARD_BORDER
            };
            (fill, border, 1.0, Token::TEXT_PRIMARY)
        }
        NoticeActionEmphasis::Subtle => {
            let fill = if pressed {
                Token::PRESSED
            } else if hovered {
                Token::CONTROL_HOVER
            } else {
                Token::NONE
            };
            (fill, Token::NONE, 0.0, Token::TEXT_PRIMARY)
        }
    }
}

/// Emits multi-action buttons, icons, glyphs (unclipped), and sub-control hit/a11y nodes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_notice_action_buttons(
    node: u64,
    actions: &[NoticeAction],
    action_rects: &[Rect],
    action_glyphs: &[Vec<GlyphQuad>],
    base_z: u16,
    container_disabled: bool,
    state_for: impl Fn(usize) -> ControlState,
    action_node_for: impl Fn(u64, usize) -> u64,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
    icons: &mut Vec<crate::icon_renderer::IconDrawCommand>,
    out: &mut WidgetOutput,
) {
    for (idx, (action, &btn_rect)) in actions.iter().zip(action_rects.iter()).enumerate() {
        let mut btn_state = state_for(idx);
        if container_disabled {
            btn_state.disabled = true;
        }
        let emphasis =
            effective_action_emphasis(actions, idx).unwrap_or(NoticeActionEmphasis::Standard);
        let (fill, border, border_w, fg) = action_button_tokens(emphasis, btn_state);
        primitives.push(outlined(
            btn_rect,
            ALERT_ACTION_RADIUS,
            fill,
            border,
            border_w,
            0.0,
            base_z,
        ));
        if let Some(icon) = &action.icon
            && !matches!(icon, WidgetIcon::None)
        {
            let icon_rect = Rect::new(
                btn_rect.origin.x + ALERT_ACTION_PAD_X,
                btn_rect.origin.y + (btn_rect.height() - ALERT_ACTION_ICON_SIZE) * 0.5,
                ALERT_ACTION_ICON_SIZE,
                ALERT_ACTION_ICON_SIZE,
            );
            push_widget_icon_command(
                icon,
                icon_rect,
                ALERT_ACTION_ICON_SIZE,
                fg,
                btn_state.disabled,
                base_z + 1,
                icons,
            );
        }
        if let Some(quads) = action_glyphs.get(idx)
            && !quads.is_empty()
        {
            crate::primitive::glyphs(quads, fg, base_z + 1, primitives, payloads);
        }
        if !btn_state.disabled {
            let sub_id = action_node_for(node, idx);
            out.with_sub_control(
                sub_id,
                HitRegion::new(sub_id, CONTROL_LAYER, u32::from(base_z + 1), btn_rect)
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::Button, action.label.clone(), btn_rect).clickable(),
                true,
            );
        }
    }
}

/// Wraps a single paragraph to `max_width`, hard-breaking spaceless runs (such as CJK prose,
/// long paths, or URLs) at UTF-8 character boundaries so no line exceeds `max_width`.
pub(crate) fn wrap_text_ranges(
    engine: &mut TextEngine,
    text: &str,
    size: f32,
    weight: u16,
    max_width: f32,
) -> (Vec<Range<usize>>, f32) {
    let limit = if max_width.is_finite() && max_width > 1.0 {
        max_width
    } else {
        1.0
    };
    if text.is_empty() {
        return (Vec::new(), 0.0);
    }
    let mut style = TextStyle::sized(size);
    style.weight = weight;
    let wrapped = engine.wrap(text, &style, limit);
    let mut ranges = Vec::with_capacity(wrapped.lines.len().max(1));
    let mut max_line_w = 0.0_f32;
    if wrapped.lines.is_empty() {
        hard_break_byte_ranges(
            engine,
            text,
            0..text.len(),
            &style,
            limit,
            &mut ranges,
            &mut max_line_w,
        );
        return (ranges, max_line_w.min(limit));
    }
    for line in &wrapped.lines {
        let start = (line.start as usize).min(text.len());
        let mut end = (line.end as usize).min(text.len()).max(start);
        while end > start && matches!(text.as_bytes()[end - 1], b'\n' | b'\r') {
            end -= 1;
        }
        if start == end {
            continue;
        }
        let Some(slice) = text.get(start..end) else {
            continue;
        };
        let measured = engine.shape(slice, &style).width;
        if line.width > limit || measured > limit {
            hard_break_byte_ranges(
                engine,
                text,
                start..end,
                &style,
                limit,
                &mut ranges,
                &mut max_line_w,
            );
        } else {
            max_line_w = max_line_w.max(measured.max(line.width));
            ranges.push(start..end);
        }
    }
    if ranges.is_empty() {
        hard_break_byte_ranges(
            engine,
            text,
            0..text.len(),
            &style,
            limit,
            &mut ranges,
            &mut max_line_w,
        );
    }
    (ranges, max_line_w.min(limit))
}

/// Greedily splits an over-wide spaceless text run at UTF-8 character boundaries so every
/// emitted line fits within `limit` (always consuming at least one character).
fn hard_break_byte_ranges(
    engine: &mut TextEngine,
    text: &str,
    range: Range<usize>,
    style: &TextStyle,
    limit: f32,
    out: &mut Vec<Range<usize>>,
    max_line_w: &mut f32,
) {
    let mut seg_start = range.start;
    while seg_start < range.end {
        let Some(rest) = text.get(seg_start..range.end) else {
            break;
        };
        let mut char_ends: Vec<usize> = rest
            .char_indices()
            .map(|(i, ch)| seg_start + i + ch.len_utf8())
            .collect();
        if char_ends.is_empty() {
            break;
        }
        // Binary search for the longest prefix within `limit` (minimum 1 character).
        let mut lo = 1usize;
        let mut hi = char_ends.len();
        let mut best_len = 1usize;
        let mut best_w = engine
            .shape(text.get(seg_start..char_ends[0]).unwrap_or(""), style)
            .width;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let cand_end = char_ends[mid - 1];
            let w = engine
                .shape(text.get(seg_start..cand_end).unwrap_or(""), style)
                .width;
            if w <= limit {
                best_len = mid;
                best_w = w;
                lo = mid + 1;
            } else {
                if mid == 1 {
                    break;
                }
                hi = mid - 1;
            }
        }
        let seg_end = char_ends.swap_remove(best_len - 1);
        *max_line_w = (*max_line_w).max(best_w);
        out.push(seg_start..seg_end);
        seg_start = seg_end;
    }
}

/// Emits an inline alert (`InfoBar`) using legacy single-control state and estimated action widths.
#[must_use]
pub fn emit_alert(
    node: u64,
    desc: &AlertDesc,
    alert_glyphs: &[GlyphQuad],
    control: ControlState,
) -> WidgetOutput {
    let action_layout = desc.layout_actions_estimated();
    let states = AlertControlStates::from_container(control, desc.actions.len());
    desc.render_with_actions(node, alert_glyphs, &action_layout, &[], &states)
}

impl AlertDesc {
    /// Emits an inline alert (`InfoBar`) with measured multi-action layout, independently shaped
    /// action button glyphs (kept outside the text clip region), and per-sub-control states.
    #[must_use]
    pub fn render_with_actions(
        &self,
        node: u64,
        alert_glyphs: &[GlyphQuad],
        action_layout: &AlertActionLayout,
        action_glyphs: &[Vec<GlyphQuad>],
        states: &AlertControlStates,
    ) -> WidgetOutput {
        let desc = self;
    let control = states.container;
    let action_glyph_count: usize = action_glyphs.iter().map(Vec::len).sum();
    let mut primitives =
        Vec::with_capacity(8 + alert_glyphs.len() + desc.actions.len() + action_glyph_count);
    let mut payloads = Vec::with_capacity(alert_glyphs.len() + action_glyph_count);
    let accent = desc.severity.accent();

    // Fluent 2 InfoBar surface: soft semantic tint + 1px `Token::CARD_BORDER` outline.
    primitives.push(outlined(
        desc.rect,
        desc.radius,
        desc.severity.fill(),
        Token::CARD_BORDER,
        1.0,
        0.0,
        desc.z,
    ));
    primitives.push(surface(desc.accent_rect(), 2.0, accent, desc.z + 1));

    let mut icons = Vec::new();
    let icon = desc.icon_rect();
    if desc.icon == WidgetIcon::None {
        primitives.push(surface(icon, icon.size.x * 0.5, accent, desc.z + 1));
        severity_mark(
            desc.severity,
            icon,
            Token::ON_PRIMARY,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
    } else {
        push_widget_icon_command(
            &desc.icon,
            icon,
            ALERT_ICON_SIZE,
            if control.disabled {
                Token::TEXT_DISABLED
            } else {
                accent
            },
            control.disabled,
            desc.z + 2,
            &mut icons,
        );
    }

    let content_r = desc.content_rect_with_actions(action_layout);
    let clip_left = (content_r.origin.x - 2.0).max(desc.rect.origin.x + ALERT_ACCENT_WIDTH);
    let clip_right = (content_r.max().x + 2.0)
        .min(
            desc.copy_rect()
                .map_or(desc.rect.max().x - 2.0, |r| r.origin.x - 2.0),
        )
        .min(
            desc.close_rect()
                .map_or(desc.rect.max().x - 2.0, |r| r.origin.x - 2.0),
        )
        .max(clip_left);
    let clip_top = (desc.rect.origin.y + 4.0).min(desc.rect.max().y);
    let clip_bottom = if action_layout.wrapped_to_bottom {
        (content_r.max().y + 2.0)
            .min(desc.rect.max().y - 4.0)
            .max(clip_top)
    } else {
        (desc.rect.max().y - 4.0).max(clip_top)
    };
    let clips = vec![GpuClipNode::from_aabb([
        clip_left,
        clip_top,
        clip_right,
        clip_bottom,
    ])];

    let glyph_start = primitives.len();
    crate::primitive::glyphs(
        alert_glyphs,
        Token::TEXT_PRIMARY,
        desc.z + 2,
        &mut primitives,
        &mut payloads,
    );
    for prim in &mut primitives[glyph_start..] {
        prim.clip_idx = ALERT_CONTENT_CLIP_IDX;
    }

    let mut hit = None;
    if let Some(close) = desc.close_rect() {
        let close_state = ControlState {
            disabled: control.disabled || states.close.disabled,
            ..states.close
        };
        let close_ink = if close_state.disabled {
            Token::TEXT_DISABLED
        } else if matches!(
            close_state.phase,
            PointerPhase::Hovered | PointerPhase::Pressed
        ) {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        let inset = ALERT_CLOSE_INSET;
        stroke(
            (close.origin.x + inset, close.origin.y + inset),
            (close.max().x - inset, close.max().y - inset),
            1.5,
            close_ink,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
        stroke(
            (close.max().x - inset, close.origin.y + inset),
            (close.origin.x + inset, close.max().y - inset),
            1.5,
            close_ink,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
        hit = Some(
            HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), close)
                .with_cursor(CursorKind::Pointer),
        );
    }

    let copy_rect = desc.copy_rect();
    if let Some(copy_r) = copy_rect {
        let copy_state = ControlState {
            disabled: control.disabled || states.copy.disabled,
            ..states.copy
        };
        emit_compact_copy_button(
            copy_r,
            desc.z + 3,
            desc.copied,
            copy_state,
            1.0,
            &mut primitives,
            &mut icons,
        );
    }

    let focus_visual =
        (control.focus_visible).then(|| crate::FocusVisualSpec::standard(desc.rect, desc.radius));

    let live = match desc.severity {
        Severity::Error | Severity::Warning => Live::Assertive,
        Severity::Info | Severity::Success => Live::Polite,
    };
    let a11y = A11yNode::new(
        Role::Alert,
        format!("{}: {}", desc.severity.label(), desc.title),
        desc.rect,
    )
    .with_description(desc.message.clone())
    .with_live(live)
    .disabled(control.disabled);

    let mut out = WidgetOutput {
        primitives: Vec::new(),
        payloads: Vec::new(),
        clips,
        icons: Vec::new(),
        hit,
        a11y: Some(a11y),
        focusable: (desc.dismissible || !desc.actions.is_empty()) && !control.disabled,
        focus_visual,
        ..Default::default()
    };

    emit_notice_action_buttons(
        node,
        &desc.actions,
        &action_layout.rects,
        action_glyphs,
        desc.z + 2,
        control.disabled,
        |idx| states.action_state(idx),
        alert_action_node,
        &mut primitives,
        &mut payloads,
        &mut icons,
        &mut out,
    );

    if let Some(copy_r) = copy_rect
        && !control.disabled
    {
        let copy_id = alert_copy_node(node);
        let builtin = crate::BuiltinWidgetLabels::current();
        let btn_label = if desc.copied {
            builtin.copied
        } else {
            builtin.copy
        };
        out.with_sub_control(
            copy_id,
            HitRegion::new(copy_id, CONTROL_LAYER, u32::from(desc.z + 3), copy_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, btn_label, copy_r).clickable(),
            true,
        );
    }

    out.primitives = primitives;
    out.payloads = payloads;
    out.icons = icons;
    out
    }
}

/// Small geometric severity mark drawn inside the default leading circle.
fn severity_mark(
    severity: Severity,
    icon: Rect,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let x = icon.origin.x;
    let y = icon.origin.y;
    let w = icon.size.x;
    let h = icon.size.y;
    match severity {
        Severity::Success => {
            stroke(
                (x + w * 0.26, y + h * 0.53),
                (x + w * 0.44, y + h * 0.71),
                2.0,
                color,
                z,
                primitives,
                payloads,
            );
            stroke(
                (x + w * 0.44, y + h * 0.71),
                (x + w * 0.75, y + h * 0.31),
                2.0,
                color,
                z,
                primitives,
                payloads,
            );
        }
        Severity::Error => {
            stroke(
                (x + w * 0.32, y + h * 0.32),
                (x + w * 0.68, y + h * 0.68),
                2.0,
                color,
                z,
                primitives,
                payloads,
            );
            stroke(
                (x + w * 0.68, y + h * 0.32),
                (x + w * 0.32, y + h * 0.68),
                2.0,
                color,
                z,
                primitives,
                payloads,
            );
        }
        Severity::Info | Severity::Warning => {
            primitives.push(surface(
                Rect::new(x + w * 0.5 - 1.0, y + h * 0.26, 2.0, h * 0.28),
                1.0,
                color,
                z,
            ));
            primitives.push(surface(
                Rect::new(x + w * 0.5 - 1.0, y + h * 0.62, 2.0, 2.0),
                1.0,
                color,
                z,
            ));
        }
    }
}

/// Straight line segment encoded as a degenerate quadratic Bezier curve.
#[allow(clippy::too_many_arguments)]
fn stroke(
    from: (f32, f32),
    to: (f32, f32),
    width: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (width * 0.5 + 1.5).ceil();
    let origin = Rect::new(
        from.0.min(to.0) - pad,
        from.1.min(to.1) - pad,
        (from.0 - to.0).abs() + pad * 2.0,
        (from.1 - to.1).abs() + pad * 2.0,
    );
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::curve(
        [from.0 - origin.origin.x, from.1 - origin.origin.y],
        [
            (from.0 + to.0) * 0.5 - origin.origin.x,
            (from.1 + to.1) * 0.5 - origin.origin.y,
        ],
        [to.0 - origin.origin.x, to.1 - origin.origin.y],
        width,
    ));
    let mut primitive = instance(
        origin,
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    primitive.extra_payload_idx = payload_idx;
    primitives.push(primitive);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> AlertDesc {
        AlertDesc::new(
            Rect::new(0.0, 0.0, 400.0, 64.0),
            Severity::Warning,
            "Low disk space",
        )
    }

    #[test]
    fn every_severity_has_a_distinct_fill_and_accent() {
        let severities = [
            Severity::Info,
            Severity::Success,
            Severity::Warning,
            Severity::Error,
        ];
        let fills: Vec<Token> = severities.iter().map(|severity| severity.fill()).collect();
        let accents: Vec<Token> = severities
            .iter()
            .map(|severity| severity.accent())
            .collect();
        for (index, fill) in fills.iter().enumerate() {
            assert!(!fills[..index].contains(fill));
        }
        for (index, accent) in accents.iter().enumerate() {
            assert!(!accents[..index].contains(accent));
        }
    }

    #[test]
    fn the_accent_bar_hugs_the_left_edge() {
        let alert = desc();
        let accent = alert.accent_rect();
        assert_eq!(accent.origin.x, alert.rect.origin.x);
        assert_eq!(accent.size.x, ALERT_ACCENT_WIDTH);
        assert_eq!(accent.size.y, alert.rect.size.y);
    }

    #[test]
    fn the_close_button_only_exists_when_dismissible() {
        let alert = desc();
        assert!(alert.close_rect().is_none());
        let alert = alert.dismissible();
        let close = alert.close_rect().expect("close");
        assert!(alert.rect.contains_rect(&close));
        assert_eq!(close.size.x, ALERT_CLOSE_SIZE);
    }

    #[test]
    fn the_content_stops_before_the_close_button() {
        let alert = desc().dismissible();
        let content = alert.content_rect();
        let close = alert.close_rect().expect("close");
        assert!(content.max().x <= close.origin.x);
        assert!(content.origin.x > alert.icon_rect().max().x);
    }

    #[test]
    fn the_banner_announces_its_severity_and_title() {
        let alert = desc().with_message("Delete the cache to continue.");
        let output = emit_alert(9, &alert, &[], ControlState::default());
        let a11y = output.a11y.expect("alert");
        assert_eq!(a11y.role, Role::Alert);
        assert!(a11y.label.contains("Warning"));
        assert!(a11y.label.contains("Low disk space"));
        assert_eq!(a11y.description, "Delete the cache to continue.");
        assert!(output.hit.is_none());
        assert!(!output.focusable);
    }

    #[test]
    fn a_dismissible_banner_routes_the_click_to_the_close_button() {
        let alert = desc().dismissible();
        let output = emit_alert(9, &alert, &[], ControlState::default());
        let hit = output.hit.expect("close hit");
        assert_eq!(hit.node, 9);
        assert_eq!(hit.cursor, Some(CursorKind::Pointer));
        assert_eq!(hit.bounds, alert.close_rect().unwrap());
        assert!(output.focusable);
    }

    #[test]
    fn the_icon_mark_stays_inside_the_icon_circle() {
        for severity in [
            Severity::Info,
            Severity::Success,
            Severity::Warning,
            Severity::Error,
        ] {
            let alert = AlertDesc::new(Rect::new(0.0, 0.0, 400.0, 64.0), severity, "x");
            let output = emit_alert(1, &alert, &[], ControlState::default());
            let icon = alert.icon_rect();
            // Background, accent bar, and icon circle occupy indices 0..=2; marks are 3..5.
            let marks = &output.primitives[3..5];
            for primitive in marks {
                let bounds = Rect::new(
                    primitive.local_pos[0],
                    primitive.local_pos[1],
                    primitive.size[0],
                    primitive.size[1],
                );
                assert!(
                    icon.inflate(0.5).contains_rect(&bounds),
                    "mark {bounds:?} escaped icon {icon:?}"
                );
            }
        }
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc().dismissible();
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
                        let output = emit_alert(9, &desc, &[], control);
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

    #[test]
    fn custom_widget_icon_replaces_default_severity_geometry_and_keeps_24_state_stable_shape() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{DuotonePreset, IconAtlas};

        use unbound_icons::{FluentIcon, IconSource};

        let default_alert = desc();
        let default_out = emit_alert(9, &default_alert, &[], ControlState::default());
        assert_eq!(default_out.icons.len(), 1);
        assert_eq!(
            default_out.icons[0].source,
            IconSource::fluent(FluentIcon::Copy)
        );
        // Background + accent bar + icon circle + 2 severity marks + copy button surface = 6.
        assert_eq!(default_out.primitives.len(), 6);

        let mut copied_alert = desc();
        copied_alert.copied = true;
        let copied_out = emit_alert(9, &copied_alert, &[], ControlState::default());
        assert_eq!(copied_out.primitives.len(), default_out.primitives.len());
        assert_eq!(copied_out.icons.len(), 1);
        assert_eq!(
            copied_out.icons[0].source,
            IconSource::fluent(FluentIcon::Check)
        );

        let custom_alert = desc().with_icon(DuotonePreset::Info);
        let mut atlas = IconAtlas::new();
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
                        let mut out = emit_alert(9, &custom_alert, &[], control);
                        // Custom icon skips default circle + 2 marks: background + accent + copy = 3.
                        assert_eq!(out.primitives.len(), 3);
                        assert_eq!(out.icons.len(), 2);
                        assert_eq!(out.icons[0].rect, custom_alert.icon_rect());
                        assert_eq!(out.icons[0].options.disabled, disabled);
                        assert_eq!(out.icons[1].source, IconSource::fluent(FluentIcon::Copy));
                        assert_eq!(out.icons[1].options.disabled, disabled);
                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(&mut out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "Alert custom icon 24-state primitive counts diverged: {counts:?}"
        );
        assert!(counts[0] > 3);
    }

    #[test]
    fn icon_copy_and_close_are_vertically_centered_and_copyable_defaults_true() {
        let alert = AlertDesc::new(
            Rect::new(10.0, 20.0, 420.0, 72.0),
            Severity::Error,
            "Sync failed",
        )
        .with_message("Connection timed out")
        .dismissible();
        assert!(alert.copyable);
        assert_eq!(alert.copy_text(), "Sync failed\nConnection timed out");

        let mid_y = alert.rect.origin.y + alert.rect.height() * 0.5;
        let icon = alert.icon_rect();
        let copy = alert.copy_rect().expect("default copyable");
        let close = alert.close_rect().expect("dismissible");
        let content = alert.content_rect();

        assert!((icon.center().y - mid_y).abs() < 1e-3);
        assert!((copy.center().y - mid_y).abs() < 1e-3);
        assert!((close.center().y - mid_y).abs() < 1e-3);
        assert!(content.max().x <= copy.origin.x);
        assert!(copy.max().x <= close.origin.x);
        let top_pad = content.origin.y - alert.rect.origin.y;
        let bot_pad = alert.rect.max().y - content.max().y;
        assert!((top_pad - bot_pad).abs() < 1e-3);

        let no_copy = alert.clone().copyable(false);
        assert!(no_copy.copy_rect().is_none());
        let out = emit_alert(9, &no_copy, &[], ControlState::default());
        assert!(out.sub_hits.is_empty());
    }

    #[test]
    fn long_chinese_spaceless_body_wraps_before_copy_and_close_buttons_and_expands_height() {
        use crate::ergonomics::{TextCtx, UiWidget};
        use unbound_gpu::CLIP_NONE;
        use unbound_text::{GlyphCache, TextEngine};

        let long_cn = "高影响（仅只读扫描来源库，未在源库写入备份）：库级元数据1处包含未识别字段，对应字段未能导入目标库·本次扫描检测到1个未适配字段（累计覆盖1个元数据来源，受影响条目0个）；源库保持原状未被修改，且所有目录索引完整保留。"; // lang-ok: CJK spaceless wrapping fixture

        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let alert_copy = AlertDesc::new(
            Rect::ZERO,
            Severity::Warning,
            "检测到未识别的源库字段", // lang-ok: CJK spaceless wrapping fixture
        )
        .with_message(long_cn)
        .copyable(true);

        let outer_w = 520.0;
        let measured = alert_copy.measure_for_width(outer_w, text_ctx.engine);
        assert!(
            measured.y > 68.0,
            "wrapped multi-line Chinese alert height ({}) must expand beyond single-line 68px",
            measured.y
        );
        let laid_out_rect = Rect::new(140.0, 100.0, outer_w, measured.y);
        let state = alert_copy.initial_state();
        let out = alert_copy.emit_laid_out(
            42,
            laid_out_rect,
            ControlState::default(),
            &state,
            &mut text_ctx,
        );
        let mut probe = alert_copy.clone();
        probe.rect = laid_out_rect;
        let copy_rect = probe.copy_rect().expect("copy button must exist");

        let glyph_prims: Vec<&GpuPrimitiveInstance> = out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .collect();
        assert!(
            !glyph_prims.is_empty(),
            "wrapped alert must emit visible glyph primitives"
        );
        let max_glyph_x = glyph_prims
            .iter()
            .map(|p| p.local_pos[0] + p.size[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let max_glyph_y = glyph_prims
            .iter()
            .map(|p| p.local_pos[1] + p.size[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_glyph_x < copy_rect.origin.x,
            "alert glyphs max_x ({max_glyph_x}) must stay strictly left of Copy button ({})",
            copy_rect.origin.x
        );
        assert!(
            max_glyph_x < laid_out_rect.max().x,
            "alert glyphs max_x ({max_glyph_x}) must not overflow banner right edge ({})",
            laid_out_rect.max().x
        );
        assert!(
            max_glyph_y <= laid_out_rect.max().y,
            "alert wrapped glyphs max_y ({max_glyph_y}) must fit inside expanded banner bottom ({})",
            laid_out_rect.max().y
        );
        assert!(
            glyph_prims
                .iter()
                .all(|p| p.clip_idx == ALERT_CONTENT_CLIP_IDX && p.clip_idx != CLIP_NONE),
            "every alert glyph primitive must bind to ALERT_CONTENT_CLIP_IDX"
        );

        let alert_both = alert_copy.dismissible();
        let measured_both = alert_both.measure_for_width(outer_w, text_ctx.engine);
        assert!(
            measured_both.y >= measured.y,
            "dismissible + copyable has narrower content width so height ({}) must be >= copyable-only ({})",
            measured_both.y,
            measured.y
        );
        let rect_both = Rect::new(140.0, 260.0, outer_w, measured_both.y);
        let out_both = alert_both.emit_laid_out(
            43,
            rect_both,
            ControlState::default(),
            &state,
            &mut text_ctx,
        );
        let mut probe_both = alert_both.clone();
        probe_both.rect = rect_both;
        let copy_both = probe_both.copy_rect().expect("copy rect");
        let close_both = probe_both.close_rect().expect("close rect");
        let max_x_both = out_both
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .map(|p| p.local_pos[0] + p.size[0])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            max_x_both < copy_both.origin.x && copy_both.max().x < close_both.origin.x,
            "glyphs ({max_x_both}) must stay left of Copy ({}) and Close ({})",
            copy_both.origin.x,
            close_both.origin.x
        );
    }

    #[test]
    fn alert_multi_action_inline_and_narrow_bottom_wrap_preserve_zero_overlap() {
        let mut engine = TextEngine::new();
        let actions = vec![
            NoticeAction::primary("retry", "Retry sync"),
            NoticeAction::new("details", "Inspect log"),
        ];

        // Wide single-line alert keeps actions inline to the right of title.
        let wide = AlertDesc::new(
            Rect::new(0.0, 0.0, 680.0, 56.0),
            Severity::Warning,
            "Sync paused",
        )
        .with_actions(actions.clone());
        let wide_layout = wide.layout_actions(&mut engine);
        assert!(!wide_layout.wrapped_to_bottom);
        assert_eq!(wide_layout.rects.len(), 2);
        let wide_content = wide.content_rect_with_actions(&wide_layout);
        assert!(wide_content.max().x <= wide_layout.rects[0].origin.x);
        assert!(wide_layout.rects[0].max().x <= wide_layout.rects[1].origin.x);

        // Narrow alert wraps actions onto a dedicated bottom row and expands measured height.
        let narrow = AlertDesc::new(Rect::ZERO, Severity::Warning, "Sync paused")
            .with_message("Network adapter disconnected while syncing.")
            .with_actions(actions);
        let narrow_size = narrow.measure_for_width(300.0, &mut engine);
        assert!(
            narrow_size.y > 96.0,
            "narrow wrapped action alert height ({}) must include bottom action row",
            narrow_size.y
        );
        let mut laid_out = narrow;
        laid_out.rect = Rect::new(0.0, 0.0, 300.0, narrow_size.y);
        let narrow_layout = laid_out.layout_actions(&mut engine);
        assert!(narrow_layout.wrapped_to_bottom);
        assert!(narrow_layout.bottom_rows_height >= ALERT_ACTION_HEIGHT);
        let narrow_content = laid_out.content_rect_with_actions(&narrow_layout);
        assert!(narrow_content.max().y <= narrow_layout.rects[0].origin.y);
    }

    #[test]
    fn alert_cta_restraint_demotes_multiple_primary_actions_and_uses_no_pill_radius() {
        let alert = AlertDesc::new(
            Rect::new(0.0, 0.0, 560.0, 96.0),
            Severity::Error,
            "Conflict detected",
        )
        .with_message("Choose how to resolve the workspace conflict.")
        .with_action(NoticeAction::primary("keep_local", "Keep local"))
        .with_action(NoticeAction::primary("use_remote", "Use remote"));

        // Two primary actions must both demote to Standard (zero Token::PRIMARY fills).
        assert!(
            alert
                .actions
                .iter()
                .all(|a| a.emphasis == NoticeActionEmphasis::Standard)
        );
        let out = emit_alert(15, &alert, &[], ControlState::default());
        assert_eq!(
            out.primitives[0].border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        let primary_count = out
            .primitives
            .iter()
            .filter(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw()))
            .count();
        assert_eq!(
            primary_count, 0,
            "demoted peer actions must not emit any Token::PRIMARY fill"
        );
        let control_fill_count = out
            .primitives
            .iter()
            .filter(|p| p.fill_token_or_uv == u32::from(Token::CONTROL_FILL.raw()))
            .count();
        assert_eq!(control_fill_count, 2);
        // Zero 999.0 pill radii anywhere in the emitted primitives.
        assert!(
            out.primitives
                .iter()
                .all(|p| p.radii().iter().all(|&r| r < 100.0))
        );
    }

    #[test]
    fn alert_action_buttons_have_independent_hover_state_and_unclipped_glyphs() {
        use crate::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx};
        use unbound_gpu::CLIP_NONE;
        use unbound_input::PointerButton;
        use unbound_text::{GlyphCache, TextEngine};

        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let alert = AlertDesc::new(
            Rect::new(0.0, 0.0, 520.0, 108.0),
            Severity::Info,
            "Index ready",
        )
        .with_message("Rebuild or inspect the workspace index.")
        .with_action(NoticeAction::primary("rebuild", "Rebuild"))
        .with_action(NoticeAction::new("inspect", "Inspect"));

        let layout = alert.layout_actions(text_ctx.engine);
        let mut states = AlertControlStates::container_only(ControlState::default(), 2);
        states.actions[1].phase = PointerPhase::Hovered;

        let out = alert.render_with_actions(99, &[], &layout, &[], &states);
        // Action 0 is Primary idle (Token::PRIMARY); Action 1 is Standard hovered (Token::CONTROL_HOVER).
        assert!(
            out.primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw()))
        );
        assert!(
            out.primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::CONTROL_HOVER.raw()))
        );
        assert!(
            !out.primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY_HOVER.raw()))
        );

        // UiWidget adapter shapes action glyphs outside ALERT_CONTENT_CLIP_IDX and dispatches click.
        let mut widget_state = alert.initial_state();
        let laid_out = alert.emit_laid_out(
            99,
            alert.rect,
            ControlState::default(),
            &widget_state,
            &mut text_ctx,
        );
        let unclipped_action_glyphs = laid_out
            .primitives
            .iter()
            .filter(|p| {
                matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor)
                    && p.clip_idx == CLIP_NONE
            })
            .count();
        assert!(
            unclipped_action_glyphs > 0,
            "action button label glyphs must be shaped and emitted outside content clip"
        );
        assert!(
            laid_out
                .sub_hits
                .iter()
                .any(|h| h.node == alert_action_node(99, 0))
        );
        assert!(
            laid_out
                .sub_hits
                .iter()
                .any(|h| h.node == alert_action_node(99, 1))
        );

        let click_pos = layout.rects[1].center();
        let outcome = alert.reduce(
            &mut widget_state,
            alert.rect,
            &WidgetInputEvent::PointerDown {
                pos: click_pos,
                button: PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &WidgetReduceCtx::new(99),
        );
        assert!(outcome.consumed);
        assert_eq!(
            outcome.intent,
            Some(WidgetIntent::Activate {
                sub_key: Some(alert_action_node(99, 1)),
            })
        );
    }

    #[test]
    fn long_multiline_error_measure_for_width_expands_height_and_preserves_selectable_text() {
        use unbound_text::TextEngine;

        let mut engine = TextEngine::new();
        let error_msg = "Failed to fetch update manifest from https://v4.gh-proxy.org/https://github.com/unbound-ui/unbound-ui/releases/latest/download/manifest.json after 3 retries: TLS handshake timed out while verifying peer certificate chain.";
        let alert = AlertDesc::new(Rect::ZERO, Severity::Error, "Update check failed")
            .with_message(error_msg);

        let outer_w = 380.0;
        let measured = alert.measure_for_width(outer_w, &mut engine);
        assert!(
            measured.y > 68.0,
            "multi-line error banner height ({}) must expand beyond 68px",
            measured.y
        );

        let mut laid_out = alert.clone();
        laid_out.rect = Rect::new(0.0, 0.0, outer_w, measured.y);
        let content_r = laid_out.content_rect();
        let lines = laid_out.wrapped_selectable_lines(laid_out.rect, content_r, &mut engine);
        assert!(
            lines.len() >= 3,
            "expected title + multi-line message, got {} selectable lines",
            lines.len()
        );
        let last_bottom = lines.last().map_or(0.0, |l| l.rect.max().y);
        assert!(
            last_bottom <= laid_out.rect.max().y + 0.5,
            "last selectable line bottom ({last_bottom}) must fit inside banner bottom ({})",
            laid_out.rect.max().y
        );
        let full_text = alert.copy_text();
        for line in &lines {
            assert!(
                full_text.get(line.text_range.clone()).is_some(),
                "selectable line range {:?} must stay within copy_text()",
                line.text_range
            );
        }
    }

    #[test]
    fn alert_copyable_default_and_disabled_gate_copy_hit_and_selection_behavior() {
        use crate::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx};
        use unbound_input::PointerButton;
        use unbound_text::{GlyphCache, TextEngine};

        let mut engine = TextEngine::new();
        let mut cache = GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let rect = Rect::new(0.0, 0.0, 420.0, 72.0);

        // Default copyable = true: copy button hit, text cursor hit, selectable lines, and click queues copy.
        let copyable_alert = AlertDesc::new(rect, Severity::Error, "Network error")
            .with_message("Connection reset by peer");
        assert!(copyable_alert.copyable);
        let mut state = copyable_alert.initial_state();
        let out_copy = copyable_alert.emit_laid_out(
            77,
            rect,
            ControlState::default(),
            &state,
            &mut text_ctx,
        );
        assert!(
            out_copy
                .sub_hits
                .iter()
                .any(|h| h.node == alert_copy_node(77)),
            "default copyable AlertDesc must expose copy button hit region"
        );
        assert_eq!(
            out_copy.hit.as_ref().and_then(|h| h.cursor),
            Some(CursorKind::Text)
        );
        let copy_pos = copyable_alert.copy_rect().expect("copy rect").center();
        let click_outcome = copyable_alert.reduce(
            &mut state,
            rect,
            &WidgetInputEvent::PointerDown {
                pos: copy_pos,
                button: PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &WidgetReduceCtx::new(77),
        );
        assert!(click_outcome.consumed);
        assert_eq!(
            state.take_pending_clipboard_copy().as_deref(),
            Some("Network error\nConnection reset by peer")
        );

        // Explicit .copyable(false): hides copy button hit, disables text cursor hit and drag selection.
        let static_alert = copyable_alert.copyable(false);
        let mut static_state = static_alert.initial_state();
        let out_static = static_alert.emit_laid_out(
            78,
            rect,
            ControlState::default(),
            &static_state,
            &mut text_ctx,
        );
        assert!(
            !out_static
                .sub_hits
                .iter()
                .any(|h| h.node == alert_copy_node(78)),
            "copyable(false) AlertDesc must not expose copy button hit region"
        );
        assert!(
            out_static.hit.is_none(),
            "copyable(false) non-dismissible AlertDesc must not expose text selection hit region"
        );
        assert!(!out_static.focusable);
        let drag_pos = static_alert.content_rect().center();
        let sel_outcome = static_alert.reduce(
            &mut static_state,
            rect,
            &WidgetInputEvent::PointerDown {
                pos: drag_pos,
                button: PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &WidgetReduceCtx::new(78),
        );
        assert!(
            !sel_outcome.consumed,
            "copyable(false) AlertDesc must not start text selection on pointer down"
        );
        assert!(static_state.selection().selection_range().is_none());
        assert!(static_state.take_pending_clipboard_copy().is_none());
    }

    #[test]
    fn severity_info_uses_low_saturation_info_tokens() {
        assert_eq!(Severity::Info.fill(), Token::INFO_SOFT);
        assert_eq!(Severity::Info.accent(), Token::INFO);
    }
}
