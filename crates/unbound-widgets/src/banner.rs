//! Full-width top-bar inline notification banner (`BannerDesc`).
//!
//! Converges with [`crate::alert::AlertDesc`] as the full-width top-bar variant of the
//! Fluent 2 inline `InfoBar`, supporting an optional title, toggleable dismiss control,
//! multi-action remediation slots with automatic narrow-width wrapping, selectable/copyable
//! text, and strict Fluent 2 visual restraint (zero `BadgeDesc`, zero `999.0` pill radii,
//! at most one `Token::PRIMARY` filled CTA, `1px Token::CARD_BORDER`).

use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, PrimType};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphQuad, TextEngine};
use unbound_theme::Token;

use crate::alert::{
    ALERT_ACTION_GAP, ALERT_ACTION_HEIGHT, ALERT_ACTION_ROW_TOP_GAP, AlertActionLayout, Severity,
    emit_notice_action_buttons, estimate_action_label_widths, layout_notice_actions_in_bar,
    measure_action_label_widths, wrap_text_ranges,
};
use crate::copy_button::{
    NOTICE_COPY_BUTTON_SIZE, emit_compact_copy_button, format_copyable_notice_text,
};
use crate::notice::{NoticeAction, normalize_notice_actions};
use crate::primitive::{curve_stroke, glyphs, outlined, surface};
use crate::shell::{WidgetIcon, push_widget_icon_command};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// Corner radius for the banner surface (`4dp`, matching WinUI `ControlCornerRadius`).
pub const BANNER_RADIUS: f32 = 4.0;
/// Leading semantic icon size (`16dp`).
pub const BANNER_ICON_SIZE: f32 = 16.0;
/// Leading horizontal inset before the semantic icon (`14dp`).
pub const BANNER_LEFT_PADDING: f32 = 14.0;
/// Trailing horizontal inset when no dismiss button is shown (`12dp`).
pub const BANNER_RIGHT_PADDING: f32 = 12.0;
/// Vertical padding around wrapped banner content (`8dp`).
pub const BANNER_VERTICAL_PADDING: f32 = 8.0;
/// Optional banner title font size in logical pixels.
pub const BANNER_TITLE_FONT_SIZE: f32 = 13.5;
/// Optional banner title font weight (SemiBold 600).
pub const BANNER_TITLE_WEIGHT: u16 = 600;
/// Single-line title height in logical pixels.
pub const BANNER_TITLE_LINE_HEIGHT: f32 = 18.0;
/// Banner message font size in logical pixels.
pub const BANNER_MESSAGE_FONT_SIZE: f32 = 13.0;
/// Banner message font weight (Regular 400).
pub const BANNER_MESSAGE_WEIGHT: u16 = 400;
/// Single-line message height in logical pixels.
pub const BANNER_MESSAGE_LINE_HEIGHT: f32 = 18.0;
/// Vertical gap between optional title and message blocks.
pub const BANNER_SECTION_GAP: f32 = 4.0;
/// Top header band height for chrome alignment when actions wrap onto a bottom row.
const BANNER_HEADER_BAND_HEIGHT: f32 = 44.0;

/// Returns the deterministic sub-control node key for the built-in copy button.
#[must_use]
pub const fn banner_copy_node(node: u64) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xBA4E
}

/// Returns the deterministic sub-control node key for the action button at `index`.
#[must_use]
pub const fn banner_action_node(node: u64, index: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0xBAAC_0000_u64.wrapping_add(index as u64))
}

/// Maps a hit sub-control node key back to its action index, if it belongs to `node`.
#[must_use]
pub fn banner_action_index_for_hit(node: u64, hit_node: u64, action_count: usize) -> Option<usize> {
    (0..action_count).find(|&idx| banner_action_node(node, idx) == hit_node)
}

/// Per-sub-control interaction states for [`BannerDesc::render_with_actions`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BannerControlStates {
    /// Banner container state (disabled and focus ring).
    pub container: ControlState,
    /// Independent state for the optional dismiss close button.
    pub close: ControlState,
    /// Independent state for the optional built-in copy button.
    pub copy: ControlState,
    /// Independent states for each action button in `desc.actions` order.
    pub actions: Vec<ControlState>,
}

impl BannerControlStates {
    /// Builds legacy-compatible states from a single [`ControlState`] (preserving
    /// close/copy hover parity for direct `emit_banner` callers while keeping actions idle).
    #[must_use]
    pub fn from_legacy(control: ControlState, action_count: usize) -> Self {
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

    /// Builds container-only states where sub-controls stay idle (inheriting `disabled`).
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

/// Full-width top-bar [`BannerDesc`] descriptor.
#[derive(Clone, Debug, PartialEq)]
pub struct BannerDesc {
    /// Outer banner bounds.
    pub rect: Rect,
    /// Optional concise banner title displayed above the message.
    pub title: String,
    /// Primary banner message text.
    pub message: String,
    /// Semantic severity tone.
    pub severity: Severity,
    /// Optional custom semantic icon; replaces the default circular severity icon when non-`None`.
    pub icon: WidgetIcon,
    /// Remediation or follow-up action buttons (normalized to at most one `Primary` CTA).
    pub actions: Vec<NoticeAction>,
    /// Whether the dismiss close button is shown (defaults to `true` for backward compatibility).
    pub dismissible: bool,
    /// Whether the built-in one-click copy button is shown (defaults to `true`).
    pub copyable: bool,
    /// Whether the built-in copy button is showing the 1500ms copied checkmark.
    pub copied: bool,
    /// Base z-index.
    pub z: u16,
}

impl BannerDesc {
    /// Creates a full-width top-bar banner descriptor with `dismissible = true` and `copyable = true`.
    #[must_use]
    pub fn new(rect: Rect, message: impl Into<String>, severity: Severity) -> Self {
        Self {
            rect,
            title: String::new(),
            message: message.into(),
            severity,
            icon: WidgetIcon::None,
            actions: Vec::new(),
            dismissible: true,
            copyable: true,
            copied: false,
            z: 700,
        }
    }

    /// Sets an optional title displayed above the message.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Attaches a custom semantic icon.
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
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

    /// Configures whether the dismiss close button is displayed (default `true`).
    #[must_use]
    pub const fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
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

    /// Vertical alignment band height for leading/trailing chrome controls.
    fn chrome_band_height(&self) -> f32 {
        if !self.actions.is_empty() && self.rect.height() > BANNER_HEADER_BAND_HEIGHT + 16.0 {
            BANNER_HEADER_BAND_HEIGHT
        } else {
            self.rect.height()
        }
    }

    /// Leading 16x16 semantic status icon rectangle.
    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        let band_h = self.chrome_band_height();
        Rect::new(
            self.rect.origin.x + BANNER_LEFT_PADDING,
            self.rect.origin.y + (band_h - BANNER_ICON_SIZE) * 0.5,
            BANNER_ICON_SIZE,
            BANNER_ICON_SIZE,
        )
    }

    /// Trailing close button rectangle geometry (always computed for layout compatibility).
    #[must_use]
    pub fn close_rect(&self) -> Rect {
        let band_h = self.chrome_band_height();
        let size = 24.0_f32.min(band_h.max(16.0));
        Rect::new(
            self.rect.max().x - size - 8.0,
            self.rect.origin.y + (band_h - size) * 0.5,
            size,
            size,
        )
    }

    /// Optional trailing close button rectangle (`None` when `dismissible == false`).
    #[must_use]
    pub fn dismiss_rect(&self) -> Option<Rect> {
        self.dismissible.then(|| self.close_rect())
    }

    /// Built-in compact copy button rectangle when `copyable == true`.
    #[must_use]
    pub fn copy_rect(&self) -> Option<Rect> {
        self.copyable.then(|| {
            let band_h = self.chrome_band_height();
            let size = NOTICE_COPY_BUTTON_SIZE.min(band_h.max(16.0));
            let right_edge = match self.dismiss_rect() {
                Some(close) => close.origin.x - 4.0,
                None => self.rect.max().x - BANNER_RIGHT_PADDING,
            };
            Rect::new(
                (right_edge - size).max(self.rect.origin.x),
                self.rect.origin.y + (band_h - size) * 0.5,
                size,
                size,
            )
        })
    }

    /// Right edge available for header text or inline actions (left of copy/close chrome).
    fn header_right_edge(&self) -> f32 {
        if let Some(copy) = self.copy_rect() {
            copy.origin.x - 8.0
        } else if let Some(close) = self.dismiss_rect() {
            close.origin.x - 8.0
        } else {
            self.rect.max().x - BANNER_RIGHT_PADDING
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
        let row_right = (self.rect.max().x - BANNER_RIGHT_PADDING).max(text_left);
        layout_notice_actions_in_bar(
            &self.actions,
            label_widths,
            self.rect,
            text_left,
            inline_right,
            row_right,
            BANNER_VERTICAL_PADDING,
            self.title.is_empty(),
        )
    }

    /// Text content rectangle excluding leading chrome, trailing chrome, and laid-out actions.
    #[must_use]
    pub fn content_rect_with_actions(&self, action_layout: &AlertActionLayout) -> Rect {
        let left = self.icon_rect().max().x + 10.0;
        let mut right = self.header_right_edge();
        let pad_y = BANNER_VERTICAL_PADDING.min((self.rect.height() * 0.2).max(0.0));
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

    /// Symmetric text content rectangle between the leading icon and trailing controls.
    #[must_use]
    pub fn content_rect(&self) -> Rect {
        if self.actions.is_empty() {
            let left = self.icon_rect().max().x + 10.0;
            let right = self.header_right_edge();
            let pad_y = BANNER_VERTICAL_PADDING.min((self.rect.height() * 0.2).max(0.0));
            return Rect::new(
                left,
                self.rect.origin.y + pad_y,
                (right - left).max(0.0),
                (self.rect.height() - pad_y * 2.0).max(0.0),
            );
        }
        let action_layout = self.layout_actions_estimated();
        self.content_rect_with_actions(&action_layout)
    }

    /// Total horizontal chrome width (icon, gaps, optional copy and dismiss buttons).
    #[must_use]
    pub fn chrome_horizontal_inset(&self) -> f32 {
        let right_inset = match (self.copyable, self.dismissible) {
            (true, true) => 8.0 + 24.0 + 4.0 + NOTICE_COPY_BUTTON_SIZE + 8.0,
            (true, false) => BANNER_RIGHT_PADDING + NOTICE_COPY_BUTTON_SIZE + 8.0,
            (false, true) => 8.0 + 24.0 + 8.0,
            (false, false) => BANNER_RIGHT_PADDING,
        };
        BANNER_LEFT_PADDING + BANNER_ICON_SIZE + 10.0 + right_inset
    }

    /// Measures required width and height for `max_width`, including wrapped title/message
    /// and inline vs bottom-row wrapped action buttons.
    #[must_use]
    pub fn measure_for_width(&self, max_width: f32, engine: &mut TextEngine) -> Vec2 {
        let outer_w = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            max_width.max(1.0)
        };
        let mut probe = self.clone();
        probe.rect = Rect::new(0.0, 0.0, outer_w, BANNER_HEADER_BAND_HEIGHT);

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
                BANNER_TITLE_FONT_SIZE,
                BANNER_TITLE_WEIGHT,
                avail_w,
            )
        };
        let (msg_ranges, msg_w) = if self.message.is_empty() {
            (Vec::new(), 0.0)
        } else {
            wrap_text_ranges(
                engine,
                &self.message,
                BANNER_MESSAGE_FONT_SIZE,
                BANNER_MESSAGE_WEIGHT,
                avail_w,
            )
        };

        let title_h = (title_ranges.len() as f32) * BANNER_TITLE_LINE_HEIGHT;
        let msg_h = (msg_ranges.len() as f32) * BANNER_MESSAGE_LINE_HEIGHT;
        let gap = if !title_ranges.is_empty() && !msg_ranges.is_empty() {
            BANNER_SECTION_GAP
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
            (ALERT_ACTION_HEIGHT + BANNER_VERTICAL_PADDING * 2.0).max(BANNER_HEADER_BAND_HEIGHT)
        } else if !self.title.is_empty() && !self.message.is_empty() {
            60.0
        } else {
            BANNER_HEADER_BAND_HEIGHT
        };
        let total_h = (block_h + BANNER_VERTICAL_PADDING * 2.0)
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

    /// Wraps optional title and message into `content_r.width()` and returns selectable text
    /// lines aligned with [`Self::copy_text`].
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
                BANNER_TITLE_FONT_SIZE,
                BANNER_TITLE_WEIGHT,
                avail_w,
            )
        };
        let (msg_ranges, _) = if self.message.is_empty() {
            (Vec::new(), 0.0)
        } else {
            wrap_text_ranges(
                engine,
                &self.message,
                BANNER_MESSAGE_FONT_SIZE,
                BANNER_MESSAGE_WEIGHT,
                avail_w,
            )
        };
        let title_h = (title_ranges.len() as f32) * BANNER_TITLE_LINE_HEIGHT;
        let msg_h = (msg_ranges.len() as f32) * BANNER_MESSAGE_LINE_HEIGHT;
        let gap = if !title_ranges.is_empty() && !msg_ranges.is_empty() {
            BANNER_SECTION_GAP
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
                    BANNER_TITLE_LINE_HEIGHT,
                ),
                BANNER_TITLE_FONT_SIZE,
                BANNER_TITLE_WEIGHT,
            ));
            y += BANNER_TITLE_LINE_HEIGHT;
        }
        if !self.title.is_empty() && !msg_ranges.is_empty() {
            y += BANNER_SECTION_GAP;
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
                    BANNER_MESSAGE_LINE_HEIGHT,
                ),
                BANNER_MESSAGE_FONT_SIZE,
                BANNER_MESSAGE_WEIGHT,
            ));
            y += BANNER_MESSAGE_LINE_HEIGHT;
        }
        lines
    }
}

/// Emits a Win11 Fluent 2 top-bar banner using legacy single-control state.
#[must_use]
pub fn emit_banner(
    node: u64,
    desc: &BannerDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let action_layout = desc.layout_actions_estimated();
    let states = BannerControlStates::from_legacy(state, desc.actions.len());
    desc.render_with_actions(node, label_glyphs, &action_layout, &[], &states)
}

impl BannerDesc {
    /// Emits a Win11 Fluent 2 top-bar banner with measured multi-action layout, independently
    /// shaped action button glyphs, and per-sub-control interaction states.
    #[must_use]
    pub fn render_with_actions(
        &self,
        node: u64,
        label_glyphs: &[GlyphQuad],
        action_layout: &AlertActionLayout,
        action_glyphs: &[Vec<GlyphQuad>],
        states: &BannerControlStates,
    ) -> WidgetOutput {
        let desc = self;
    let state = states.container;
    let action_glyph_count: usize = action_glyphs.iter().map(Vec::len).sum();
    let mut primitives =
        Vec::with_capacity(8 + label_glyphs.len() + desc.actions.len() + action_glyph_count);
    let mut payloads = Vec::with_capacity(4 + label_glyphs.len() + action_glyph_count);

    let (fill, accent) = match desc.severity {
        Severity::Info => (Token::INFO_SOFT, Token::INFO),
        Severity::Success => (Token::SUCCESS_SOFT, Token::SUCCESS),
        Severity::Warning => (Token::WARNING_SOFT, Token::WARNING),
        Severity::Error => (Token::ERROR_SOFT, Token::ERROR),
    };

    // Container matches WinUI `InfoBar`: `4dp` corner radius, soft tint + 1px `Token::CARD_BORDER`.
    primitives.push(outlined(
        desc.rect,
        BANNER_RADIUS,
        fill,
        Token::CARD_BORDER,
        1.0,
        0.0,
        desc.z,
    ));

    let mut icons = Vec::new();
    let badge_r = desc.icon_rect();
    if desc.icon == WidgetIcon::None {
        primitives.push(surface(badge_r, badge_r.width() * 0.5, accent, desc.z + 1));

        // Semantic mark inside the circular icon (constant primitive count across all 24 states).
        let bx = badge_r.center().x;
        let by = badge_r.center().y;
        match desc.severity {
            Severity::Info => {
                primitives.push(surface(
                    Rect::new(bx - 1.0, by - 4.2, 2.0, 2.0),
                    1.0,
                    Token::ON_PRIMARY,
                    desc.z + 2,
                ));
                curve_stroke(
                    [bx, by - 1.0],
                    [bx, by + 4.0],
                    1.5,
                    Token::ON_PRIMARY,
                    desc.z + 2,
                    &mut primitives,
                    &mut payloads,
                );
            }
            Severity::Success => {
                curve_stroke(
                    [bx - 3.5, by + 0.2],
                    [bx - 1.0, by + 2.8],
                    1.5,
                    Token::ON_PRIMARY,
                    desc.z + 2,
                    &mut primitives,
                    &mut payloads,
                );
                curve_stroke(
                    [bx - 1.0, by + 2.8],
                    [bx + 3.8, by - 2.6],
                    1.5,
                    Token::ON_PRIMARY,
                    desc.z + 2,
                    &mut primitives,
                    &mut payloads,
                );
            }
            Severity::Warning => {
                curve_stroke(
                    [bx, by - 4.0],
                    [bx, by + 1.0],
                    1.5,
                    Token::ON_PRIMARY,
                    desc.z + 2,
                    &mut primitives,
                    &mut payloads,
                );
                primitives.push(surface(
                    Rect::new(bx - 1.0, by + 2.5, 2.0, 2.0),
                    1.0,
                    Token::ON_PRIMARY,
                    desc.z + 2,
                ));
            }
            Severity::Error => {
                curve_stroke(
                    [bx - 3.0, by - 3.0],
                    [bx + 3.0, by + 3.0],
                    1.5,
                    Token::ON_PRIMARY,
                    desc.z + 2,
                    &mut primitives,
                    &mut payloads,
                );
                curve_stroke(
                    [bx + 3.0, by - 3.0],
                    [bx - 3.0, by + 3.0],
                    1.5,
                    Token::ON_PRIMARY,
                    desc.z + 2,
                    &mut primitives,
                    &mut payloads,
                );
            }
        }
    } else {
        push_widget_icon_command(
            &desc.icon,
            badge_r,
            BANNER_ICON_SIZE,
            if state.disabled {
                Token::TEXT_DISABLED
            } else {
                accent
            },
            state.disabled,
            desc.z + 2,
            &mut icons,
        );
    }

    // Optional subtle close button on the trailing edge.
    if let Some(close_r) = desc.dismiss_rect() {
        let close_disabled = state.disabled || states.close.disabled;
        let close_hovered = !close_disabled && states.close.phase == PointerPhase::Hovered;
        let close_pressed = !close_disabled && states.close.phase == PointerPhase::Pressed;
        let close_fill = if close_disabled {
            Token::NONE
        } else if close_pressed {
            Token::PRESSED
        } else if close_hovered {
            Token::CONTROL_HOVER
        } else {
            Token::NONE
        };
        let close_ink = if close_disabled {
            Token::TEXT_DISABLED
        } else if close_hovered || close_pressed {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        primitives.push(surface(close_r, BANNER_RADIUS, close_fill, desc.z + 1));
        let cx = close_r.center().x;
        let cy = close_r.center().y;
        curve_stroke(
            [cx - 3.5, cy - 3.5],
            [cx + 3.5, cy + 3.5],
            1.25,
            close_ink,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
        curve_stroke(
            [cx + 3.5, cy - 3.5],
            [cx - 3.5, cy + 3.5],
            1.25,
            close_ink,
            desc.z + 2,
            &mut primitives,
            &mut payloads,
        );
    }

    let copy_rect = desc.copy_rect();
    if let Some(copy_r) = copy_rect {
        let copy_state = ControlState {
            disabled: state.disabled || states.copy.disabled,
            ..states.copy
        };
        emit_compact_copy_button(
            copy_r,
            desc.z + 1,
            desc.copied,
            copy_state,
            1.0,
            &mut primitives,
            &mut icons,
        );
    }

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, BANNER_RADIUS));

    let content_r = desc.content_rect_with_actions(action_layout);
    let clip_left = (content_r.origin.x - 2.0)
        .max(badge_r.max().x + 2.0)
        .max(desc.rect.origin.x + 1.0)
        .min(desc.rect.max().x);
    let clip_right = (content_r.max().x + 2.0)
        .min(
            desc.copy_rect()
                .map_or(desc.rect.max().x - 2.0, |r| r.origin.x - 2.0),
        )
        .min(
            desc.dismiss_rect()
                .map_or(desc.rect.max().x - 2.0, |r| r.origin.x - 2.0),
        )
        .min(desc.rect.max().x - 2.0)
        .max(clip_left);
    let clip_top = (desc.rect.origin.y + 4.0).min(desc.rect.max().y);
    let clip_bottom = if action_layout.wrapped_to_bottom {
        (content_r.max().y + 2.0)
            .min(desc.rect.max().y - 4.0)
            .max(clip_top)
    } else {
        (desc.rect.max().y - 4.0).max(clip_top)
    };
    let mut clips = vec![GpuClipNode::from_aabb([
        clip_left,
        clip_top,
        clip_right,
        clip_bottom,
    ])];

    if !label_glyphs.is_empty() {
        let content_clip_idx = 0;
        let glyph_start = primitives.len();
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 3,
            &mut primitives,
            &mut payloads,
        );
        if let Some(slice) = primitives.get_mut(glyph_start..) {
            for prim in slice {
                prim.clip_idx = content_clip_idx;
            }
        }
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let live = match desc.severity {
        Severity::Error | Severity::Warning => Live::Assertive,
        Severity::Info | Severity::Success => Live::Polite,
    };
    let a11y_label = if !desc.title.is_empty() {
        desc.title.clone()
    } else if !desc.message.is_empty() {
        desc.message.clone()
    } else {
        desc.severity.label().to_owned()
    };
    let mut a11y = A11yNode::new(Role::Alert, a11y_label, desc.rect)
        .with_value(desc.severity.label())
        .with_live(live)
        .disabled(state.disabled);
    if !desc.title.is_empty() && !desc.message.is_empty() {
        a11y = a11y.with_description(desc.message.clone());
    }

    let mut out = WidgetOutput {
        primitives: Vec::new(),
        payloads: Vec::new(),
        icons: Vec::new(),
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    };

    let action_prim_start = primitives.len();
    emit_notice_action_buttons(
        node,
        &desc.actions,
        &action_layout.rects,
        action_glyphs,
        desc.z + 2,
        state.disabled,
        |idx| states.action_state(idx),
        banner_action_node,
        &mut primitives,
        &mut payloads,
        &mut icons,
        &mut out,
    );
    if !action_layout.rects.is_empty()
        && primitives[action_prim_start..]
            .iter()
            .any(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
    {
        let mut action_union = action_layout.rects[0];
        for r in &action_layout.rects[1..] {
            action_union = action_union.union(r);
        }
        let act_left = action_union
            .origin
            .x
            .max(desc.rect.origin.x + 2.0)
            .min(desc.rect.max().x);
        let mut act_right = action_union.max().x.min(desc.rect.max().x - 2.0);
        if !action_layout.wrapped_to_bottom {
            if let Some(copy_r) = desc.copy_rect() {
                act_right = act_right.min(copy_r.origin.x - 2.0);
            }
            if let Some(close_r) = desc.dismiss_rect() {
                act_right = act_right.min(close_r.origin.x - 2.0);
            }
        }
        let act_right = act_right.max(act_left);
        let act_top = action_union
            .origin
            .y
            .max(desc.rect.origin.y + 2.0)
            .min(desc.rect.max().y);
        let act_bottom = action_union
            .max()
            .y
            .min(desc.rect.max().y - 2.0)
            .max(act_top);
        let action_clip_idx = u32::try_from(clips.len()).unwrap_or(CLIP_NONE - 1);
        clips.push(GpuClipNode::from_aabb([
            act_left,
            act_top,
            act_right,
            act_bottom,
        ]));
        if let Some(slice) = primitives.get_mut(action_prim_start..) {
            for prim in slice {
                if matches!(prim.prim_type(), PrimType::Glyph | PrimType::GlyphColor) {
                    prim.clip_idx = action_clip_idx;
                }
            }
        }
    }

    if let Some(copy_r) = copy_rect
        && !state.disabled
    {
        let copy_id = banner_copy_node(node);
        let builtin = crate::BuiltinWidgetLabels::current();
        let btn_label = if desc.copied {
            builtin.copied
        } else {
            builtin.copy
        };
        out.with_sub_control(
            copy_id,
            HitRegion::new(copy_id, CONTROL_LAYER, u32::from(desc.z + 2), copy_r)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(Role::Button, btn_label, copy_r).clickable(),
            true,
        );
    }

    out.primitives = primitives;
    out.payloads = payloads;
    out.clips = clips;
    out.icons = icons;
    out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notice::NoticeActionEmphasis;

    #[test]
    fn icon_copy_and_close_are_vertically_centered_and_copyable_defaults_true() {
        let desc = BannerDesc::new(
            Rect::new(0.0, 12.0, 600.0, 48.0),
            "Hot reload complete",
            Severity::Info,
        );
        assert!(desc.copyable);
        assert!(desc.dismissible);
        assert_eq!(desc.copy_text(), "Hot reload complete");

        let mid_y = desc.rect.origin.y + desc.rect.height() * 0.5;
        let icon = desc.icon_rect();
        let copy = desc.copy_rect().expect("default copyable");
        let close = desc.close_rect();
        let content = desc.content_rect();

        assert!((icon.center().y - mid_y).abs() < 1e-3);
        assert!((copy.center().y - mid_y).abs() < 1e-3);
        assert!((close.center().y - mid_y).abs() < 1e-3);
        assert!(content.max().x <= copy.origin.x);
        assert!(copy.max().x <= close.origin.x);
        let top_pad = content.origin.y - desc.rect.origin.y;
        let bot_pad = desc.rect.max().y - content.max().y;
        assert!((top_pad - bot_pad).abs() < 1e-3);

        use unbound_icons::{FluentIcon, IconSource};

        let out = emit_banner(7, &desc, ControlState::default(), &[]);
        assert_eq!(out.sub_hits.len(), 1);
        assert_eq!(out.sub_hits[0].node, banner_copy_node(7));
        assert_eq!(out.icons.len(), 1);
        assert_eq!(out.icons[0].source, IconSource::fluent(FluentIcon::Copy));

        let mut copied_desc = desc.clone();
        copied_desc.copied = true;
        let copied_out = emit_banner(7, &copied_desc, ControlState::default(), &[]);
        assert_eq!(copied_out.primitives.len(), out.primitives.len());
        assert_eq!(copied_out.icons.len(), 1);
        assert_eq!(
            copied_out.icons[0].source,
            IconSource::fluent(FluentIcon::Check)
        );

        let no_copy = desc.copyable(false);
        assert!(no_copy.copy_rect().is_none());
        let out_no_copy = emit_banner(7, &no_copy, ControlState::default(), &[]);
        assert!(out_no_copy.sub_hits.is_empty());
        assert!(out_no_copy.icons.is_empty());
    }

    #[test]
    fn banner_supports_optional_title_non_dismissible_and_wrapped_actions() {
        let mut engine = TextEngine::new();
        let banner = BannerDesc::new(
            Rect::ZERO,
            "Shader pipeline fell back to software rendering.",
            Severity::Warning,
        )
        .with_title("Graphics fallback active")
        .dismissible(false)
        .with_action(NoticeAction::primary("retry_gpu", "Retry GPU"))
        .with_action(NoticeAction::new("diagnostics", "Open diagnostics"));

        assert!(banner.dismiss_rect().is_none());
        assert_eq!(
            banner.copy_text(),
            "Graphics fallback active\nShader pipeline fell back to software rendering."
        );

        let narrow_size = banner.measure_for_width(320.0, &mut engine);
        assert!(
            narrow_size.y > 90.0,
            "narrow banner with title and actions ({}) must expand height for wrapped row",
            narrow_size.y
        );
        let mut laid_out = banner;
        laid_out.rect = Rect::new(0.0, 0.0, 320.0, narrow_size.y);
        let action_layout = laid_out.layout_actions(&mut engine);
        assert!(action_layout.wrapped_to_bottom);
        assert_eq!(action_layout.rects.len(), 2);
        let content_r = laid_out.content_rect_with_actions(&action_layout);
        assert!(content_r.max().y <= action_layout.rects[0].origin.y);
    }

    #[test]
    fn banner_cta_restraint_demotes_multiple_primary_actions_and_dispatches_via_ui_widget() {
        use crate::ergonomics::{TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx};
        use unbound_gpu::data::PrimType;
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

        let banner = BannerDesc::new(
            Rect::new(0.0, 0.0, 640.0, 56.0),
            "Device lost during frame submission.",
            Severity::Error,
        )
        .with_action(NoticeAction::primary("recreate", "Recreate"))
        .with_action(NoticeAction::primary("reset", "Reset"));

        assert!(
            banner
                .actions
                .iter()
                .all(|a| a.emphasis == NoticeActionEmphasis::Standard)
        );
        let mut state = banner.initial_state();
        let out = banner.emit_laid_out(
            55,
            banner.rect,
            ControlState::default(),
            &state,
            &mut text_ctx,
        );
        assert!(
            !out.primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())),
            "multiple primary actions in BannerDesc must demote to neutral CONTROL_FILL"
        );
        assert!(
            out.primitives
                .iter()
                .all(|p| p.radii().iter().all(|&r| r < 100.0)),
            "BannerDesc must never emit 999.0 full-pill radii"
        );
        assert!(
            out.primitives
                .iter()
                .any(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor)),
            "BannerDesc adapter must emit shaped glyphs for message and actions"
        );
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.node == banner_action_node(55, 0))
        );
        assert!(
            out.sub_hits
                .iter()
                .any(|h| h.node == banner_action_node(55, 1))
        );

        let action_layout = banner.layout_actions(text_ctx.engine);
        let outcome = banner.reduce(
            &mut state,
            banner.rect,
            &WidgetInputEvent::PointerDown {
                pos: action_layout.rects[0].center(),
                button: PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &WidgetReduceCtx::new(55),
        );
        assert!(outcome.is_consumed());
        assert_eq!(
            outcome.intent,
            Some(WidgetIntent::Activate {
                sub_key: Some(banner_action_node(55, 0)),
            })
        );
    }

    #[test]
    fn banner_binds_hardware_clips_for_label_and_action_glyphs() {
        let desc = BannerDesc::new(
            Rect::new(0.0, 20.0, 520.0, 48.0),
            "Long banner status message",
            Severity::Warning,
        )
        .with_action(NoticeAction::primary("fix", "Fix"));
        let action_layout = desc.layout_actions_estimated();
        let make_glyph = |r: Rect| GlyphQuad {
            rect: r,
            uv: [0.0; 4],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let label_glyph = make_glyph(Rect::new(48.0, 36.0, 14.0, 12.0));
        let action_glyph = make_glyph(Rect::new(
            action_layout.rects[0].origin.x + 8.0,
            action_layout.rects[0].origin.y + 6.0,
            12.0,
            12.0,
        ));
        let states = BannerControlStates::from_legacy(ControlState::default(), desc.actions.len());
        let out = desc.render_with_actions(
            88,
            &[label_glyph],
            &action_layout,
            &[vec![action_glyph]],
            &states,
        );
        assert!(out.clips.len() >= 2, "expected content and action clips");
        for clip in &out.clips {
            let [l, t, r, b] = clip.aabb_clip;
            assert!(l >= desc.rect.origin.x);
            assert!(t >= desc.rect.origin.y);
            assert!(r <= desc.rect.max().x);
            assert!(b <= desc.rect.max().y);
        }
        let content_clip = &out.clips[0];
        if let Some(copy_r) = desc.copy_rect() {
            assert!(content_clip.aabb_clip[2] <= copy_r.origin.x);
        }
        if let Some(close_r) = desc.dismiss_rect() {
            assert!(content_clip.aabb_clip[2] <= close_r.origin.x);
        }
        let glyph_prims: Vec<_> = out
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .collect();
        assert_eq!(glyph_prims.len(), 2);
        for prim in glyph_prims {
            assert_ne!(prim.clip_idx, CLIP_NONE);
            assert!((prim.clip_idx as usize) < out.clips.len());
        }
    }
}
