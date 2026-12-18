//! Adaptive Fluent 2 geometry and layout calculation for the unified notice system.
//!
//! Covers all three floating notice variants ([`NoticeVariant::CompactPill`],
//! [`NoticeVariant::StandardCard`], and [`NoticeVariant::SystemBannerCard`]) plus
//! multi-anchor stack placement via [`NoticeAnchor`] (`unbound_math::RectAnchor`).
//!
//! Key layout invariants enforced by this module:
//! - `CompactPill`: fit-content width clamped to `[min(160, avail_w), min(520, avail_w)]`
//!   where `avail_w = (viewport_w - 32.0).max(0.0)`, `8.0dp` overlay corner radius
//!   (never `999.0` pill radius), single-row icon + message + inline actions + close,
//!   auto-wrapping actions onto a bottom row when inline space is insufficient.
//! - `StandardCard` (`360.0dp` default) and `SystemBannerCard` (`520.0dp` default,
//!   clamped to `[min(320, avail_w), min(640, avail_w)]`): content-measured height clamped
//!   to [`TOAST_COLLAPSED_MAX_HEIGHT`] / [`TOAST_EXPANDED_MAX_HEIGHT`] and `40%` of
//!   viewport height.
//! - Zero-overlap invariant: `content_rect.max().x <= details_rect.origin.x` (and
//!   strictly left of `copy_rect` and `close_rect`) across all viewport widths.
//! - Width-accurate expandability: `is_notice_expandable` measures body wrapping against
//!   the actual card width rather than a hardcoded constant.
//! - Flexible `actions: Vec<NoticeAction>`: dynamically measured button widths with
//!   automatic bottom-row wrapping and at-most-one `Primary` CTA emphasis.

use core::ops::Range;

use unbound_math::{Rect, RectAnchor, Vec2};

use crate::copy_button::{NOTICE_COPY_BUTTON_SIZE, format_copyable_notice_text};
use crate::notice::{
    NoticeAction, NoticeActionEmphasis, NoticeAnchor, NoticeEntry, NoticeVariant,
    effective_action_emphasis,
};
use crate::overlay::ACRYLIC_OVERLAY_RADIUS;
use crate::selectable_text::{SelectableTextLine, approx_char_advance};
use crate::toast::{
    TOAST_COLLAPSED_MAX_HEIGHT, TOAST_COLLAPSED_MAX_LINES, TOAST_CONTROL_RADIUS,
    TOAST_DETAILS_ONLY_CHARS, TOAST_EXPANDED_MAX_HEIGHT,
};

/// Outer corner radius for all floating notices (`8.0dp`, aligned with Fluent 2
/// `OverlayCornerRadius`; never `999.0` full-pill radius).
pub const NOTICE_RADIUS: f32 = ACRYLIC_OVERLAY_RADIUS;
/// Inner control corner radius (`4.0dp`, aligned with WinUI `ControlCornerRadius`).
pub const NOTICE_CONTROL_RADIUS: f32 = TOAST_CONTROL_RADIUS;
/// Minimum content-fitted width for `CompactPill` notices in logical pixels.
pub const NOTICE_COMPACT_PILL_MIN_WIDTH: f32 = 160.0;
/// Maximum content-fitted width for `CompactPill` notices in logical pixels.
pub const NOTICE_COMPACT_PILL_MAX_WIDTH: f32 = 520.0;
/// Default single-row height for `CompactPill` notices in logical pixels (`40..=48dp`).
pub const NOTICE_COMPACT_PILL_HEIGHT: f32 = 44.0;
/// Default width for `StandardCard` notices in logical pixels.
pub const NOTICE_STANDARD_CARD_WIDTH: f32 = 360.0;
/// Minimum width for `SystemBannerCard` notices in logical pixels.
pub const NOTICE_SYSTEM_BANNER_MIN_WIDTH: f32 = 320.0;
/// Default width for `SystemBannerCard` notices in logical pixels.
pub const NOTICE_SYSTEM_BANNER_DEFAULT_WIDTH: f32 = 520.0;
/// Maximum width for `SystemBannerCard` notices in logical pixels.
pub const NOTICE_SYSTEM_BANNER_MAX_WIDTH: f32 = 640.0;
/// Minimum height for multi-line standard/system notice cards in logical pixels.
pub const NOTICE_CARD_MIN_HEIGHT: f32 = 68.0;
/// Viewport safe margin on each edge (`16dp`, leaving `viewport_w - 32dp` available).
pub const NOTICE_VIEWPORT_MARGIN: f32 = 16.0;
/// Vertical gap between stacked notice cards in logical pixels.
pub const NOTICE_STACK_GAP: f32 = 8.0;
/// Horizontal padding inside a notice card.
pub const NOTICE_PAD_X: f32 = 16.0;
/// Vertical padding inside a notice card.
pub const NOTICE_PAD_Y: f32 = 12.0;
/// Leading semantic icon optical size (`16dp`).
pub const NOTICE_ICON_SIZE: f32 = 16.0;
/// Gap between the leading icon and text content.
pub const NOTICE_ICON_GAP: f32 = 10.0;
/// Left semantic accent bar width (`3.0dp`) on `StandardCard` / `SystemBannerCard`.
pub const NOTICE_ACCENT_BAR_WIDTH: f32 = 3.0;
/// Close button square hit size (`24dp`).
pub const NOTICE_CLOSE_SIZE: f32 = 24.0;
/// Close button vector icon size (`12dp`).
pub const NOTICE_CLOSE_ICON_SIZE: f32 = 12.0;
/// Minimum width of a notice action button (`56dp`).
pub const NOTICE_ACTION_MIN_WIDTH: f32 = 56.0;
/// Fixed height of a notice action button (`32dp`, aligned with WinUI `Button`).
pub const NOTICE_ACTION_HEIGHT: f32 = 32.0;
/// Horizontal inner padding per side inside an action button (`12dp`, `24dp` total).
pub const NOTICE_ACTION_PAD_X: f32 = 12.0;
/// Horizontal and vertical gap between action buttons (`8dp`).
pub const NOTICE_ACTION_GAP: f32 = 8.0;
/// Vertical spacing between stacked sections inside a notice card.
pub const NOTICE_SECTION_GAP: f32 = 8.0;
/// Title font size in logical pixels.
pub const NOTICE_TITLE_SIZE: f32 = 13.5;
/// Body font size in logical pixels.
pub const NOTICE_BODY_SIZE: f32 = 12.0;
/// Action and utility button label font size in logical pixels.
pub const NOTICE_BUTTON_FONT_SIZE: f32 = 12.0;
/// Title line height in logical pixels.
pub const NOTICE_TITLE_LINE_HEIGHT: f32 = 18.0;
/// Body line height in logical pixels.
pub const NOTICE_BODY_LINE_HEIGHT: f32 = 18.0;
/// Vertical gap between title and body lines.
pub const NOTICE_TITLE_BODY_GAP: f32 = 2.0;
/// Fixed height of the Expand / Collapse toggle row.
pub const NOTICE_EXPAND_ROW_HEIGHT: f32 = 24.0;
/// Height of the `"N more notifications"` overflow summary bar.
pub const NOTICE_MORE_ROW_HEIGHT: f32 = 26.0;
/// Minimum width of the Details utility button.
pub const NOTICE_DETAILS_MIN_WIDTH: f32 = 56.0;
/// Height of the Details utility button in the top-right utility strip.
pub const NOTICE_DETAILS_HEIGHT: f32 = 24.0;
/// Default label shown on the Details utility button.
pub const NOTICE_DETAILS_DEFAULT_LABEL: &str = "Details";
/// Minimum card height floor when viewport is very small.
const NOTICE_MIN_VIEWPORT_HEIGHT_CAP: f32 = 120.0;
/// Maximum viewport height ratio for a single notice card (`40%`).
const NOTICE_VIEWPORT_HEIGHT_RATIO: f32 = 0.4;

/// Laid-out position and effective Fluent 2 emphasis for a single [`NoticeAction`] button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoticeActionLayout {
    /// Original index into [`NoticeEntry::actions`].
    pub index: usize,
    /// Bounding rectangle of this action button in card coordinates.
    pub rect: Rect,
    /// Effective emphasis after enforcing the single-primary-CTA invariant.
    pub emphasis: NoticeActionEmphasis,
    /// Zero-based action row index (`0` for the first row, `1+` when wrapped).
    pub row: usize,
}

/// Complete resolved geometry for a single rendered [`NoticeEntry`].
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeCardLayout {
    /// Outer card bounding rectangle.
    pub card_rect: Rect,
    /// Optional `3dp` left semantic accent bar (`StandardCard` / `SystemBannerCard`).
    pub accent_bar_rect: Option<Rect>,
    /// Leading semantic or custom icon rectangle (`16x16dp`).
    pub icon_rect: Rect,
    /// Safe text content column strictly to the left of `details_rect`, `copy_rect`,
    /// `close_rect`, and any inline pill actions.
    pub content_rect: Rect,
    /// Title line bounding rectangle inside `content_rect`.
    pub title_rect: Rect,
    /// Scrollable body viewport rectangle below `title_rect`.
    pub body_rect: Rect,
    /// Optional declarative custom content slot bounding rectangle.
    pub custom_slot_rect: Option<Rect>,
    /// Laid-out action buttons (inline on `CompactPill` when space permits, otherwise
    /// wrapped in a dedicated bottom action strip).
    pub actions: Vec<NoticeActionLayout>,
    /// Whether the action buttons are placed on a dedicated bottom action row.
    pub actions_wrapped_to_bottom: bool,
    /// Optional close button rectangle (`dismissible == true`).
    pub close_rect: Option<Rect>,
    /// Optional compact copy button rectangle (`copyable == true`).
    pub copy_rect: Option<Rect>,
    /// Optional Details utility button rectangle (`details.is_some()`).
    pub details_rect: Option<Rect>,
    /// Optional Expand / Collapse button rectangle when body exceeds 4 lines.
    pub expand_rect: Option<Rect>,
    /// Whether the body exceeds the collapsed line budget at this card width.
    pub expandable: bool,
    /// Whether the body exceeds [`TOAST_DETAILS_ONLY_CHARS`] and falls back to details only.
    pub details_only: bool,
}

/// Estimates single-line text width in logical pixels without a font shaper.
#[must_use]
pub fn estimate_notice_text_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|ch| approx_char_advance(ch, font_size))
        .sum()
}

/// Computes the adaptive card height ceiling for a notice entry.
///
/// Reuses the whitelisted [`TOAST_COLLAPSED_MAX_HEIGHT`] (`168dp`) and
/// [`TOAST_EXPANDED_MAX_HEIGHT`] (`280dp`) ceilings and clamps both against
/// `max(120dp, viewport_height * 0.4)`.
#[must_use]
pub fn notice_max_height(expanded: bool, viewport_height: f32) -> f32 {
    let viewport_cap = (viewport_height.max(0.0) * NOTICE_VIEWPORT_HEIGHT_RATIO)
        .max(NOTICE_MIN_VIEWPORT_HEIGHT_CAP);
    if expanded {
        TOAST_EXPANDED_MAX_HEIGHT.min(viewport_cap)
    } else {
        TOAST_COLLAPSED_MAX_HEIGHT.min(viewport_cap)
    }
}

/// Greedily wraps `text` into visual byte ranges using the shared character-advance model.
#[must_use]
pub fn wrap_notice_text_ranges(text: &str, font_size: f32, max_width: f32) -> Vec<Range<usize>> {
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

/// Measures a single [`NoticeAction`] button width from its label and optional leading icon.
#[must_use]
pub fn measure_notice_action_width<F>(
    action: &NoticeAction,
    available_width: f32,
    mut measure_text_width: F,
) -> f32
where
    F: FnMut(&str, f32) -> f32,
{
    let text_w = measure_text_width(&action.label, NOTICE_BUTTON_FONT_SIZE).max(0.0);
    let icon_w = if action.icon.is_some() {
        NOTICE_ICON_SIZE + 6.0
    } else {
        0.0
    };
    let avail = available_width.max(1.0);
    let min_w = NOTICE_ACTION_MIN_WIDTH.min(avail);
    let raw = (text_w + icon_w + NOTICE_ACTION_PAD_X * 2.0).ceil();
    raw.max(min_w).min(avail)
}

/// Lays out a slice of [`NoticeAction`] buttons inside a wrapping bottom strip starting at
/// `area_origin` within `available_width`.
///
/// Returns `(laid_out_buttons, total_strip_height)` and enforces the Fluent 2
/// single-primary-CTA invariant via [`effective_action_emphasis`].
#[must_use]
pub fn layout_notice_actions<F>(
    actions: &[NoticeAction],
    area_origin: Vec2,
    available_width: f32,
    mut measure_text_width: F,
) -> (Vec<NoticeActionLayout>, f32)
where
    F: FnMut(&str, f32) -> f32,
{
    if actions.is_empty() {
        return (Vec::new(), 0.0);
    }
    let avail = available_width.max(1.0);
    let mut out = Vec::with_capacity(actions.len());
    let mut row = 0usize;
    let mut cursor_x = area_origin.x;
    let mut cursor_y = area_origin.y;

    for (index, action) in actions.iter().enumerate() {
        let width = measure_notice_action_width(action, avail, &mut measure_text_width);
        let at_row_start = (cursor_x - area_origin.x).abs() <= f32::EPSILON;
        if !at_row_start && cursor_x + width > area_origin.x + avail + 0.5 {
            row += 1;
            cursor_x = area_origin.x;
            cursor_y += NOTICE_ACTION_HEIGHT + NOTICE_ACTION_GAP;
        }
        let emphasis =
            effective_action_emphasis(actions, index).unwrap_or(NoticeActionEmphasis::Standard);
        out.push(NoticeActionLayout {
            index,
            rect: Rect::new(cursor_x, cursor_y, width, NOTICE_ACTION_HEIGHT),
            emphasis,
            row,
        });
        cursor_x += width + NOTICE_ACTION_GAP;
    }

    let total_height = (row + 1) as f32 * NOTICE_ACTION_HEIGHT + row as f32 * NOTICE_ACTION_GAP;
    (out, total_height)
}

/// Returns whether the notice body exceeds the details-only threshold.
#[must_use]
pub fn is_notice_details_only(entry: &NoticeEntry) -> bool {
    entry.body.chars().count() > TOAST_DETAILS_ONLY_CHARS
}

/// Computes the top-right utility strip rectangles (`close_rect`, `copy_rect`, `details_rect`)
/// and the guaranteed safe right boundary for `content_rect`.
fn compute_utility_strip<F>(
    entry: &NoticeEntry,
    card_rect: Rect,
    header_center_y: f32,
    measure_text_width: &mut F,
) -> (Option<Rect>, Option<Rect>, Option<Rect>, f32)
where
    F: FnMut(&str, f32) -> f32,
{
    let card_right = card_rect.max().x;
    let mut safe_right = card_right - NOTICE_PAD_X;

    let close_rect = entry.dismissible.then(|| {
        let size = NOTICE_CLOSE_SIZE.min(card_rect.height().max(16.0));
        let x = (card_right - 8.0 - size).max(card_rect.origin.x);
        let y = (header_center_y - size * 0.5).clamp(
            card_rect.origin.y,
            (card_rect.max().y - size).max(card_rect.origin.y),
        );
        safe_right = safe_right.min(x - 10.0);
        Rect::new(x, y, size, size)
    });

    let copy_rect = entry.copyable.then(|| {
        let size = NOTICE_COPY_BUTTON_SIZE.min(card_rect.height().max(16.0));
        let anchor_right = close_rect.map_or(card_right - 8.0, |c| c.origin.x - 4.0);
        let x = (anchor_right - size).max(card_rect.origin.x);
        let y = (header_center_y - size * 0.5).clamp(
            card_rect.origin.y,
            (card_rect.max().y - size).max(card_rect.origin.y),
        );
        safe_right = safe_right.min(x - 8.0);
        Rect::new(x, y, size, size)
    });

    let details_rect = entry.details.is_some().then(|| {
        let anchor_right = copy_rect
            .map(|c| c.origin.x - 8.0)
            .or_else(|| close_rect.map(|c| c.origin.x - 8.0))
            .unwrap_or(card_right - NOTICE_PAD_X);
        let max_details_w = (card_rect.width() * 0.35).max(NOTICE_DETAILS_MIN_WIDTH);
        let label_w = measure_text_width(NOTICE_DETAILS_DEFAULT_LABEL, NOTICE_BUTTON_FONT_SIZE);
        let w = (label_w + 16.0)
            .ceil()
            .max(NOTICE_DETAILS_MIN_WIDTH)
            .min(max_details_w)
            .min((anchor_right - card_rect.origin.x).max(1.0));
        let h = NOTICE_DETAILS_HEIGHT.min(card_rect.height().max(16.0));
        let x = (anchor_right - w).max(card_rect.origin.x);
        let y = (header_center_y - h * 0.5).clamp(
            card_rect.origin.y,
            (card_rect.max().y - h).max(card_rect.origin.y),
        );
        safe_right = safe_right.min(x - 8.0);
        Rect::new(x, y, w, h)
    });

    (close_rect, copy_rect, details_rect, safe_right)
}

/// Computes the available content column width for `entry` at a given `card_width`.
fn content_width_for_card<F>(
    entry: &NoticeEntry,
    card_width: f32,
    measure_text_width: &mut F,
) -> f32
where
    F: FnMut(&str, f32) -> f32,
{
    let probe = Rect::new(0.0, 0.0, card_width.max(1.0), NOTICE_CARD_MIN_HEIGHT);
    let accent_inset = match entry.variant {
        NoticeVariant::CompactPill => 0.0,
        NoticeVariant::StandardCard | NoticeVariant::SystemBannerCard => NOTICE_ACCENT_BAR_WIDTH,
    };
    let left = probe.origin.x + accent_inset + NOTICE_PAD_X + NOTICE_ICON_SIZE + NOTICE_ICON_GAP;
    let (_, _, _, safe_right) = compute_utility_strip(
        entry,
        probe,
        probe.origin.y + NOTICE_PAD_Y + NOTICE_TITLE_LINE_HEIGHT * 0.5,
        measure_text_width,
    );
    (safe_right - left).max(1.0)
}

/// Determines whether `entry` can expand/collapse at the actual `card_width`.
///
/// Unlike legacy fixed-width checks, this measures body line wrapping against
/// `card_width` (after deducting the icon and utility strip including `details_rect`).
#[must_use]
pub fn is_notice_expandable_with<F>(
    entry: &NoticeEntry,
    card_width: f32,
    mut measure_text_width: F,
) -> bool
where
    F: FnMut(&str, f32) -> f32,
{
    if entry.variant == NoticeVariant::CompactPill
        || entry.body.is_empty()
        || is_notice_details_only(entry)
    {
        return false;
    }
    let content_w = content_width_for_card(entry, card_width, &mut measure_text_width);
    wrap_notice_text_ranges(&entry.body, NOTICE_BODY_SIZE, content_w).len()
        > TOAST_COLLAPSED_MAX_LINES
}

/// Determines whether `entry` is expandable at `card_width` using estimated character advances.
#[must_use]
pub fn is_notice_expandable(entry: &NoticeEntry, card_width: f32) -> bool {
    is_notice_expandable_with(entry, card_width, estimate_notice_text_width)
}

/// Measures the adaptive target width for `entry` within `viewport_width`.
///
/// - `CompactPill`: fit-content width clamped to `[min(160, avail_w), min(520, avail_w)]`.
/// - `StandardCard`: `min(360, avail_w)`.
/// - `SystemBannerCard`: `520` clamped to `[min(320, avail_w), min(640, avail_w)]`.
#[must_use]
pub fn measure_notice_width_with<F>(
    entry: &NoticeEntry,
    viewport_width: f32,
    mut measure_text_width: F,
) -> f32
where
    F: FnMut(&str, f32) -> f32,
{
    let avail_w = (viewport_width.max(0.0) - NOTICE_VIEWPORT_MARGIN * 2.0).max(0.0);
    match entry.variant {
        NoticeVariant::CompactPill => {
            let title = entry.display_title();
            let title_w = measure_text_width(&title, NOTICE_TITLE_SIZE);
            let body_w = if entry.body.is_empty() {
                0.0
            } else {
                8.0 + measure_text_width(&entry.body, NOTICE_BODY_SIZE)
            };
            let text_w = title_w + body_w;
            let left_chrome = NOTICE_PAD_X + NOTICE_ICON_SIZE + NOTICE_ICON_GAP;
            let mut right_chrome = NOTICE_PAD_X;
            if entry.dismissible {
                right_chrome += NOTICE_CLOSE_SIZE + 8.0;
            }
            if entry.copyable {
                right_chrome += NOTICE_COPY_BUTTON_SIZE + 4.0;
            }
            if entry.details.is_some() {
                let details_w =
                    (measure_text_width(NOTICE_DETAILS_DEFAULT_LABEL, NOTICE_BUTTON_FONT_SIZE)
                        + 16.0)
                        .ceil()
                        .max(NOTICE_DETAILS_MIN_WIDTH);
                right_chrome += details_w + 8.0;
            }
            let slot_w = entry
                .custom_slot
                .as_ref()
                .map_or(0.0, |slot| slot.min_width + NOTICE_SECTION_GAP);
            let actions_w = if entry.actions.is_empty() {
                0.0
            } else {
                let sum: f32 = entry
                    .actions
                    .iter()
                    .map(|a| {
                        measure_notice_action_width(
                            a,
                            NOTICE_COMPACT_PILL_MAX_WIDTH,
                            &mut measure_text_width,
                        )
                    })
                    .sum();
                sum + NOTICE_ACTION_GAP * entry.actions.len() as f32
            };
            let raw = (left_chrome + text_w + slot_w + actions_w + right_chrome).ceil();
            let min_w = NOTICE_COMPACT_PILL_MIN_WIDTH.min(avail_w);
            let max_w = NOTICE_COMPACT_PILL_MAX_WIDTH.min(avail_w);
            raw.clamp(min_w, max_w)
        }
        NoticeVariant::StandardCard => NOTICE_STANDARD_CARD_WIDTH.min(avail_w),
        NoticeVariant::SystemBannerCard => {
            let min_w = NOTICE_SYSTEM_BANNER_MIN_WIDTH.min(avail_w);
            let max_w = NOTICE_SYSTEM_BANNER_MAX_WIDTH.min(avail_w);
            NOTICE_SYSTEM_BANNER_DEFAULT_WIDTH.clamp(min_w, max_w)
        }
    }
}

/// Measures the adaptive target width using estimated character advances.
#[must_use]
pub fn measure_notice_width(entry: &NoticeEntry, viewport_width: f32) -> f32 {
    measure_notice_width_with(entry, viewport_width, estimate_notice_text_width)
}

/// Measures the adaptive card size `(width, height)` for `entry` within `viewport`.
#[must_use]
pub fn measure_notice_size_with<F>(
    entry: &NoticeEntry,
    viewport: Rect,
    expanded: bool,
    mut measure_text_width: F,
) -> Vec2
where
    F: FnMut(&str, f32) -> f32,
{
    let width = measure_notice_width_with(entry, viewport.width(), &mut measure_text_width);
    let height = measure_notice_height_with(
        entry,
        width,
        viewport.height(),
        expanded,
        &mut measure_text_width,
    );
    Vec2::new(width, height)
}

/// Measures the adaptive card size using estimated character advances.
#[must_use]
pub fn measure_notice_size(entry: &NoticeEntry, viewport: Rect, expanded: bool) -> Vec2 {
    measure_notice_size_with(entry, viewport, expanded, estimate_notice_text_width)
}

/// Measures the content-fitted, viewport-clamped height of `entry` at a concrete `card_width`.
#[must_use]
pub fn measure_notice_height_with<F>(
    entry: &NoticeEntry,
    card_width: f32,
    viewport_height: f32,
    expanded: bool,
    mut measure_text_width: F,
) -> f32
where
    F: FnMut(&str, f32) -> f32,
{
    let max_h = notice_max_height(expanded, viewport_height);
    let inner_w = (card_width - NOTICE_PAD_X * 2.0).max(1.0);

    match entry.variant {
        NoticeVariant::CompactPill => {
            let probe = Rect::new(0.0, 0.0, card_width.max(1.0), NOTICE_COMPACT_PILL_HEIGHT);
            let left = probe.origin.x + NOTICE_PAD_X + NOTICE_ICON_SIZE + NOTICE_ICON_GAP;
            let (_, _, _, safe_right) = compute_utility_strip(
                entry,
                probe,
                probe.origin.y + NOTICE_COMPACT_PILL_HEIGHT * 0.5,
                &mut measure_text_width,
            );
            let title = entry.display_title();
            let text_w = measure_text_width(&title, NOTICE_TITLE_SIZE)
                + if entry.body.is_empty() {
                    0.0
                } else {
                    8.0 + measure_text_width(&entry.body, NOTICE_BODY_SIZE)
                };
            let inline_actions_w = measure_inline_actions_total_width(
                &entry.actions,
                inner_w,
                &mut measure_text_width,
            );
            let slot_inline_w = entry
                .custom_slot
                .as_ref()
                .filter(|s| s.min_height <= NOTICE_COMPACT_PILL_HEIGHT - 12.0)
                .map_or(0.0, |s| s.min_width + NOTICE_SECTION_GAP);
            let actions_fit_inline = !entry.actions.is_empty()
                && left + text_w + slot_inline_w + NOTICE_ACTION_GAP + inline_actions_w
                    <= safe_right + 0.5;

            let mut h = NOTICE_COMPACT_PILL_HEIGHT;
            if let Some(slot) = &entry.custom_slot {
                let slot_fits_inline = slot.min_height <= NOTICE_COMPACT_PILL_HEIGHT - 12.0
                    && left + text_w + NOTICE_SECTION_GAP + slot.min_width <= safe_right + 0.5;
                if !slot_fits_inline {
                    h += NOTICE_SECTION_GAP + slot.min_height.max(24.0);
                }
            }
            if !entry.actions.is_empty() && !actions_fit_inline {
                let (_, actions_h) = layout_notice_actions(
                    &entry.actions,
                    Vec2::ZERO,
                    inner_w,
                    &mut measure_text_width,
                );
                h += NOTICE_SECTION_GAP + actions_h;
            }
            h.ceil().min(max_h).max(NOTICE_COMPACT_PILL_HEIGHT)
        }
        NoticeVariant::StandardCard | NoticeVariant::SystemBannerCard => {
            let content_w = content_width_for_card(entry, card_width, &mut measure_text_width);
            let title = entry.display_title();
            let title_lines = wrap_notice_text_ranges(&title, NOTICE_TITLE_SIZE, content_w)
                .len()
                .max(1);
            let title_h = title_lines as f32 * NOTICE_TITLE_LINE_HEIGHT;

            let details_only = is_notice_details_only(entry);
            let body_lines_total = if entry.body.is_empty() {
                0
            } else if details_only {
                1
            } else {
                wrap_notice_text_ranges(&entry.body, NOTICE_BODY_SIZE, content_w).len()
            };
            let expandable = !entry.body.is_empty()
                && !details_only
                && body_lines_total > TOAST_COLLAPSED_MAX_LINES;
            let visible_body_lines = if expanded {
                body_lines_total
            } else {
                body_lines_total.min(TOAST_COLLAPSED_MAX_LINES)
            };

            let mut total = NOTICE_PAD_Y * 2.0 + title_h;
            if visible_body_lines > 0 {
                total +=
                    NOTICE_TITLE_BODY_GAP + visible_body_lines as f32 * NOTICE_BODY_LINE_HEIGHT;
            }
            if expandable {
                total += NOTICE_EXPAND_ROW_HEIGHT;
            }
            if let Some(slot) = &entry.custom_slot {
                total += NOTICE_SECTION_GAP + slot.min_height.max(24.0);
            }
            if !entry.actions.is_empty() {
                let action_avail_w =
                    (card_width - NOTICE_PAD_X * 2.0 - NOTICE_ACCENT_BAR_WIDTH).max(1.0);
                let (_, actions_h) = layout_notice_actions(
                    &entry.actions,
                    Vec2::ZERO,
                    action_avail_w,
                    &mut measure_text_width,
                );
                total += NOTICE_SECTION_GAP + actions_h;
            }

            let min_h =
                if entry.body.is_empty() && entry.actions.is_empty() && entry.custom_slot.is_none()
                {
                    NOTICE_COMPACT_PILL_HEIGHT
                } else {
                    NOTICE_CARD_MIN_HEIGHT
                };
            total.ceil().max(min_h).min(max_h)
        }
    }
}

fn measure_inline_actions_total_width<F>(
    actions: &[NoticeAction],
    available_width: f32,
    measure_text_width: &mut F,
) -> f32
where
    F: FnMut(&str, f32) -> f32,
{
    if actions.is_empty() {
        return 0.0;
    }
    let sum: f32 = actions
        .iter()
        .map(|a| measure_notice_action_width(a, available_width, &mut *measure_text_width))
        .sum();
    sum + NOTICE_ACTION_GAP * (actions.len().saturating_sub(1)) as f32
}

/// Computes the complete internal layout of a [`NoticeEntry`] inside `card_rect`.
///
/// Guarantees:
/// - `content_rect.max().x <= details_rect.origin.x` (when `details_rect` is present),
/// - `content_rect.max().x <= copy_rect.origin.x` (when `copy_rect` is present),
/// - `content_rect.max().x <= close_rect.origin.x` (when `close_rect` is present),
/// - bottom-row actions never overlap `body_rect`, `expand_rect`, or `custom_slot_rect`.
#[must_use]
pub fn layout_notice_card_with<F>(
    entry: &NoticeEntry,
    card_rect: Rect,
    expanded: bool,
    mut measure_text_width: F,
) -> NoticeCardLayout
where
    F: FnMut(&str, f32) -> f32,
{
    let accent_bar_rect = match entry.variant {
        NoticeVariant::CompactPill => None,
        NoticeVariant::StandardCard | NoticeVariant::SystemBannerCard => {
            let inset_y = 6.0_f32.min(card_rect.height() * 0.25);
            Some(Rect::new(
                card_rect.origin.x + 2.0,
                card_rect.origin.y + inset_y,
                NOTICE_ACCENT_BAR_WIDTH,
                (card_rect.height() - inset_y * 2.0).max(0.0),
            ))
        }
    };

    let accent_inset = if accent_bar_rect.is_some() {
        NOTICE_ACCENT_BAR_WIDTH
    } else {
        0.0
    };
    let content_left =
        card_rect.origin.x + accent_inset + NOTICE_PAD_X + NOTICE_ICON_SIZE + NOTICE_ICON_GAP;
    let pad_y = NOTICE_PAD_Y.min((card_rect.height() * 0.25).max(0.0));

    let header_center_y = match entry.variant {
        NoticeVariant::CompactPill => {
            card_rect.origin.y + NOTICE_COMPACT_PILL_HEIGHT.min(card_rect.height()) * 0.5
        }
        NoticeVariant::StandardCard | NoticeVariant::SystemBannerCard => {
            card_rect.origin.y + pad_y + NOTICE_TITLE_LINE_HEIGHT * 0.5
        }
    };

    let icon_rect = Rect::new(
        card_rect.origin.x + accent_inset + NOTICE_PAD_X,
        (header_center_y - NOTICE_ICON_SIZE * 0.5).clamp(
            card_rect.origin.y,
            (card_rect.max().y - NOTICE_ICON_SIZE).max(card_rect.origin.y),
        ),
        NOTICE_ICON_SIZE,
        NOTICE_ICON_SIZE,
    );

    let (close_rect, copy_rect, details_rect, mut safe_right) =
        compute_utility_strip(entry, card_rect, header_center_y, &mut measure_text_width);

    let inner_left = card_rect.origin.x + accent_inset + NOTICE_PAD_X;
    let inner_width = (card_rect.max().x - NOTICE_PAD_X - inner_left).max(1.0);

    if entry.variant == NoticeVariant::CompactPill {
        let title = entry.display_title();
        let text_w = measure_text_width(&title, NOTICE_TITLE_SIZE)
            + if entry.body.is_empty() {
                0.0
            } else {
                8.0 + measure_text_width(&entry.body, NOTICE_BODY_SIZE)
            };

        let mut custom_slot_rect = None;
        let mut slot_inline = false;
        let mut inline_actions = Vec::new();
        let mut actions_wrapped_to_bottom = false;

        let inline_actions_w = measure_inline_actions_total_width(
            &entry.actions,
            inner_width,
            &mut measure_text_width,
        );
        let slot_inline_w = entry
            .custom_slot
            .as_ref()
            .filter(|s| s.min_height <= NOTICE_COMPACT_PILL_HEIGHT - 12.0)
            .map_or(0.0, |s| s.min_width + NOTICE_SECTION_GAP);

        let actions_fit_inline = !entry.actions.is_empty()
            && content_left + text_w + slot_inline_w + NOTICE_ACTION_GAP + inline_actions_w
                <= safe_right + 0.5;

        if actions_fit_inline {
            let mut cursor_right = safe_right;
            let btn_h = NOTICE_ACTION_HEIGHT
                .min((NOTICE_COMPACT_PILL_HEIGHT - 10.0).max(24.0))
                .min(card_rect.height().max(16.0));
            let btn_y = (header_center_y - btn_h * 0.5).clamp(
                card_rect.origin.y,
                (card_rect.max().y - btn_h).max(card_rect.origin.y),
            );
            let mut reversed = Vec::with_capacity(entry.actions.len());
            for (index, action) in entry.actions.iter().enumerate().rev() {
                let w = measure_notice_action_width(action, inner_width, &mut measure_text_width);
                let x = (cursor_right - w).max(content_left);
                let emphasis = effective_action_emphasis(&entry.actions, index)
                    .unwrap_or(NoticeActionEmphasis::Standard);
                reversed.push(NoticeActionLayout {
                    index,
                    rect: Rect::new(x, btn_y, w, btn_h),
                    emphasis,
                    row: 0,
                });
                cursor_right = x - NOTICE_ACTION_GAP;
            }
            reversed.reverse();
            if let Some(first) = reversed.first() {
                safe_right = safe_right.min(first.rect.origin.x - NOTICE_ACTION_GAP);
            }
            inline_actions = reversed;
        }

        if let Some(slot) = &entry.custom_slot {
            if slot.min_height <= NOTICE_COMPACT_PILL_HEIGHT - 12.0
                && content_left + text_w + NOTICE_SECTION_GAP + slot.min_width <= safe_right + 0.5
            {
                let h = slot.min_height.max(20.0).min(card_rect.height());
                let x = (safe_right - slot.min_width).max(content_left);
                let y = (header_center_y - h * 0.5).clamp(
                    card_rect.origin.y,
                    (card_rect.max().y - h).max(card_rect.origin.y),
                );
                custom_slot_rect = Some(Rect::new(x, y, slot.min_width, h));
                safe_right = safe_right.min(x - NOTICE_SECTION_GAP);
                slot_inline = true;
            }
        }

        let content_x = content_left.min(safe_right).max(card_rect.origin.x);
        let content_w = (safe_right - content_x).max(0.0);
        let row_h = NOTICE_COMPACT_PILL_HEIGHT.min(card_rect.height());
        let title_y = (header_center_y - NOTICE_TITLE_LINE_HEIGHT * 0.5).clamp(
            card_rect.origin.y,
            (card_rect.max().y - NOTICE_TITLE_LINE_HEIGHT).max(card_rect.origin.y),
        );
        let title_rect = Rect::new(content_x, title_y, content_w, NOTICE_TITLE_LINE_HEIGHT);
        let content_rect = Rect::new(
            content_x,
            card_rect.origin.y + (row_h - NOTICE_TITLE_LINE_HEIGHT).max(0.0) * 0.5,
            content_w,
            NOTICE_TITLE_LINE_HEIGHT.min(card_rect.height()),
        );
        let body_rect = Rect::new(content_x, title_rect.max().y, content_w, 0.0);

        let mut cursor_y = card_rect.origin.y + row_h;
        if let Some(slot) = &entry.custom_slot
            && !slot_inline
        {
            let h = slot
                .min_height
                .max(24.0)
                .min((card_rect.max().y - cursor_y - NOTICE_SECTION_GAP).max(0.0));
            let y = cursor_y + NOTICE_SECTION_GAP * 0.5;
            custom_slot_rect = Some(Rect::new(inner_left, y, inner_width, h));
            cursor_y = y + h;
        }

        let actions = if actions_fit_inline {
            inline_actions
        } else if !entry.actions.is_empty() {
            actions_wrapped_to_bottom = true;
            let (laid_out, _) = layout_notice_actions(
                &entry.actions,
                Vec2::new(inner_left, cursor_y + NOTICE_SECTION_GAP * 0.5),
                inner_width,
                &mut measure_text_width,
            );
            laid_out
        } else {
            Vec::new()
        };

        return NoticeCardLayout {
            card_rect,
            accent_bar_rect,
            icon_rect,
            content_rect,
            title_rect,
            body_rect,
            custom_slot_rect,
            actions,
            actions_wrapped_to_bottom,
            close_rect,
            copy_rect,
            details_rect,
            expand_rect: None,
            expandable: false,
            details_only: false,
        };
    }

    // StandardCard / SystemBannerCard layout:
    // Top-down vertical stack with guaranteed non-overlapping bottom action strip.
    let content_x = content_left.min(safe_right).max(card_rect.origin.x);
    let content_w = (safe_right - content_x).max(0.0);
    let details_only = is_notice_details_only(entry);
    let body_line_count = if entry.body.is_empty() {
        0
    } else if details_only {
        1
    } else {
        wrap_notice_text_ranges(&entry.body, NOTICE_BODY_SIZE, content_w.max(1.0)).len()
    };
    let expandable =
        !entry.body.is_empty() && !details_only && body_line_count > TOAST_COLLAPSED_MAX_LINES;

    // Reserve bottom strips first so `body_rect` never collides with custom slot or actions.
    let mut bottom_cursor = card_rect.max().y - pad_y;
    let (actions, actions_wrapped_to_bottom) = if !entry.actions.is_empty() {
        let (_, strip_h) = layout_notice_actions(
            &entry.actions,
            Vec2::ZERO,
            inner_width,
            &mut measure_text_width,
        );
        let strip_top = (bottom_cursor - strip_h).max(card_rect.origin.y + pad_y);
        let (laid_out, _) = layout_notice_actions(
            &entry.actions,
            Vec2::new(inner_left, strip_top),
            inner_width,
            &mut measure_text_width,
        );
        bottom_cursor = (strip_top - NOTICE_SECTION_GAP).max(card_rect.origin.y + pad_y);
        (laid_out, true)
    } else {
        (Vec::new(), false)
    };

    let custom_slot_rect = entry.custom_slot.as_ref().map(|slot| {
        let slot_h = slot.min_height.max(24.0);
        let slot_top = (bottom_cursor - slot_h).max(card_rect.origin.y + pad_y);
        let actual_h = (bottom_cursor - slot_top).max(0.0);
        bottom_cursor = (slot_top - NOTICE_SECTION_GAP).max(card_rect.origin.y + pad_y);
        Rect::new(inner_left, slot_top, inner_width, actual_h)
    });

    let content_top = card_rect.origin.y + pad_y;
    let content_h = (bottom_cursor - content_top).max(0.0);
    let content_rect = Rect::new(content_x, content_top, content_w, content_h);

    let title_rect = Rect::new(
        content_rect.origin.x,
        content_rect.origin.y,
        content_rect.width(),
        NOTICE_TITLE_LINE_HEIGHT.min(content_rect.height()),
    );

    let body_top = title_rect.max().y + NOTICE_TITLE_BODY_GAP;
    let expand_reserved = if expandable {
        NOTICE_EXPAND_ROW_HEIGHT
    } else {
        0.0
    };
    let body_bottom = (content_rect.max().y - expand_reserved).max(body_top);
    let collapsed_limit = TOAST_COLLAPSED_MAX_LINES as f32 * NOTICE_BODY_LINE_HEIGHT;
    let body_height = if entry.body.is_empty() {
        0.0
    } else if expanded {
        (body_bottom - body_top).max(0.0)
    } else {
        (body_bottom - body_top).min(collapsed_limit).max(0.0)
    };
    let body_rect = Rect::new(
        content_rect.origin.x,
        body_top,
        content_rect.width(),
        body_height,
    );

    let expand_rect = expandable.then(|| {
        let w = 56.0_f32.min(content_rect.width().max(1.0));
        Rect::new(
            (content_rect.max().x - w).max(content_rect.origin.x),
            body_rect
                .max()
                .y
                .min((content_rect.max().y - NOTICE_EXPAND_ROW_HEIGHT).max(content_rect.origin.y)),
            w,
            NOTICE_EXPAND_ROW_HEIGHT,
        )
    });

    NoticeCardLayout {
        card_rect,
        accent_bar_rect,
        icon_rect,
        content_rect,
        title_rect,
        body_rect,
        custom_slot_rect,
        actions,
        actions_wrapped_to_bottom,
        close_rect,
        copy_rect,
        details_rect,
        expand_rect,
        expandable,
        details_only,
    }
}

/// Computes the complete internal layout of a [`NoticeEntry`] using estimated character advances.
#[must_use]
pub fn layout_notice_card(
    entry: &NoticeEntry,
    card_rect: Rect,
    expanded: bool,
) -> NoticeCardLayout {
    layout_notice_card_with(entry, card_rect, expanded, estimate_notice_text_width)
}

/// Returns the copyable plain text for a [`NoticeEntry`].
#[must_use]
pub fn notice_copy_text(entry: &NoticeEntry) -> String {
    let title = entry.display_title();
    format_copyable_notice_text(&title, &entry.body)
}

/// Computes the maximum vertical body scroll offset for an expanded [`NoticeEntry`].
#[must_use]
pub fn notice_max_body_scroll(
    entry: &NoticeEntry,
    layout: &NoticeCardLayout,
    expanded: bool,
) -> f32 {
    if !expanded || layout.details_only || entry.body.is_empty() {
        return 0.0;
    }
    let lines = wrap_notice_text_ranges(&entry.body, NOTICE_BODY_SIZE, layout.body_rect.width());
    let total_h = lines.len() as f32 * NOTICE_BODY_LINE_HEIGHT;
    (total_h - layout.body_rect.height()).max(0.0)
}

/// Builds selectable visual text lines (title + visible body lines) for a [`NoticeEntry`].
#[must_use]
pub fn notice_entry_selectable_lines(
    entry: &NoticeEntry,
    layout: &NoticeCardLayout,
    expanded: bool,
    scroll: f32,
) -> (String, Vec<SelectableTextLine>) {
    let title = entry.display_title();
    let full_text = format_copyable_notice_text(&title, &entry.body);
    let mut lines = Vec::new();
    let mut body_offset = 0usize;

    if !title.is_empty() {
        lines.push(SelectableTextLine::new(
            0..title.len(),
            layout.title_rect,
            NOTICE_TITLE_SIZE,
            600,
        ));
        body_offset = title.len() + 1;
    }

    if entry.body.is_empty() || layout.body_rect.height() <= 0.0 {
        return (full_text, lines);
    }

    let scroll = scroll.max(0.0);
    let limit = if layout.details_only {
        1
    } else if expanded {
        usize::MAX
    } else {
        TOAST_COLLAPSED_MAX_LINES
    };

    for (index, range) in
        wrap_notice_text_ranges(&entry.body, NOTICE_BODY_SIZE, layout.body_rect.width())
            .into_iter()
            .take(limit)
            .enumerate()
    {
        let top = layout.body_rect.origin.y + index as f32 * NOTICE_BODY_LINE_HEIGHT;
        if expanded {
            let shifted_top = top - scroll;
            let shifted_bottom = shifted_top + NOTICE_BODY_LINE_HEIGHT;
            if shifted_bottom <= layout.body_rect.origin.y
                || shifted_top >= layout.body_rect.max().y
            {
                continue;
            }
        }
        lines.push(SelectableTextLine::new(
            body_offset + range.start..body_offset + range.end,
            Rect::new(
                layout.body_rect.origin.x,
                top,
                layout.body_rect.width(),
                NOTICE_BODY_LINE_HEIGHT,
            ),
            NOTICE_BODY_SIZE,
            400,
        ));
    }

    (full_text, lines)
}

/// Multi-anchor stack layout calculator for floating notices supporting `TopCenter`,
/// `BottomCenter`, and all four viewport corners via [`NoticeAnchor`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoticeStackLayout {
    /// Viewport bounds within which the stack is anchored.
    pub viewport: Rect,
    /// Anchor slot on the 9-grid [`NoticeAnchor`].
    pub anchor: NoticeAnchor,
    /// Vertical spacing between stacked cards.
    pub gap: f32,
    /// Edge margin from the viewport boundary.
    pub margin: f32,
}

impl NoticeStackLayout {
    /// Creates a new stack layout for `viewport` and `anchor`.
    #[must_use]
    pub const fn new(viewport: Rect, anchor: NoticeAnchor) -> Self {
        Self {
            viewport,
            anchor,
            gap: NOTICE_STACK_GAP,
            margin: NOTICE_VIEWPORT_MARGIN,
        }
    }

    /// Overrides the vertical gap between stacked notices.
    #[must_use]
    pub const fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Overrides the viewport safe margin.
    #[must_use]
    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    fn slot_x(&self, width: f32) -> f32 {
        match self.anchor {
            RectAnchor::TopLeft | RectAnchor::CenterLeft | RectAnchor::BottomLeft => {
                (self.viewport.origin.x + self.margin).min(self.viewport.max().x)
            }
            RectAnchor::TopCenter | RectAnchor::Center | RectAnchor::BottomCenter => {
                self.viewport.origin.x + ((self.viewport.width() - width) * 0.5).max(0.0)
            }
            RectAnchor::TopRight | RectAnchor::CenterRight | RectAnchor::BottomRight => {
                (self.viewport.max().x - self.margin - width).max(self.viewport.origin.x)
            }
        }
    }

    const fn stacks_upward(&self) -> bool {
        matches!(
            self.anchor,
            RectAnchor::BottomLeft | RectAnchor::BottomCenter | RectAnchor::BottomRight
        )
    }

    /// Places variable-size cards along the configured anchor edge (`index 0` closest to edge).
    #[must_use]
    pub fn slots_for_sizes(&self, sizes: &[Vec2]) -> Vec<Rect> {
        let mut rects = Vec::with_capacity(sizes.len());
        if self.stacks_upward() {
            let mut cursor_y = self.viewport.max().y - self.margin;
            for &size in sizes {
                let w = size.x.max(1.0).min(self.viewport.width().max(1.0));
                let h = size.y.max(1.0);
                let x = self.slot_x(w);
                let y = (cursor_y - h).max(self.viewport.origin.y);
                rects.push(Rect::new(x, y, w, h));
                cursor_y -= h + self.gap;
            }
        } else {
            let mut cursor_y = self.viewport.origin.y + self.margin;
            for &size in sizes {
                let w = size.x.max(1.0).min(self.viewport.width().max(1.0));
                let h = size.y.max(1.0);
                let x = self.slot_x(w);
                let max_y = (self.viewport.max().y - h).max(self.viewport.origin.y);
                let y = cursor_y.min(max_y);
                rects.push(Rect::new(x, y, w, h));
                cursor_y += h + self.gap;
            }
        }
        rects
    }

    /// Computes slot rectangles for a slice of [`NoticeEntry`] items using estimated sizes.
    #[must_use]
    pub fn slots_for_entries(&self, entries: &[&NoticeEntry]) -> Vec<Rect> {
        let sizes: Vec<Vec2> = entries
            .iter()
            .map(|entry| measure_notice_size(entry, self.viewport, false))
            .collect();
        self.slots_for_sizes(&sizes)
    }

    /// Computes the bounding rectangle of the `"N more notifications"` overflow summary bar.
    #[must_use]
    pub fn summary_rect(&self, visible_slots: &[Rect], width: f32) -> Rect {
        let w = width
            .max(1.0)
            .min((self.viewport.width() - self.margin * 2.0).max(1.0));
        let x = self.slot_x(w);
        let y = match (self.stacks_upward(), visible_slots.last()) {
            (true, Some(last)) => {
                (last.origin.y - self.gap - NOTICE_MORE_ROW_HEIGHT).max(self.viewport.origin.y)
            }
            (true, None) => (self.viewport.max().y - self.margin - NOTICE_MORE_ROW_HEIGHT)
                .max(self.viewport.origin.y),
            (false, Some(last)) => (last.max().y + self.gap)
                .min((self.viewport.max().y - NOTICE_MORE_ROW_HEIGHT).max(self.viewport.origin.y)),
            (false, None) => self.viewport.origin.y + self.margin,
        };
        Rect::new(x, y, w, NOTICE_MORE_ROW_HEIGHT)
    }

    /// Computes the union bounding box covering all laid-out slots (for `ExclusionZone`).
    #[must_use]
    pub fn stack_bounds(&self, slots: &[Rect]) -> Option<Rect> {
        let first = *slots.first()?;
        let mut min_x = first.origin.x;
        let mut min_y = first.origin.y;
        let mut max_x = first.max().x;
        let mut max_y = first.max().y;
        for slot in &slots[1..] {
            min_x = min_x.min(slot.origin.x);
            min_y = min_y.min(slot.origin.y);
            max_x = max_x.max(slot.max().x);
            max_y = max_y.max(slot.max().y);
        }
        Some(Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        ))
    }
}
