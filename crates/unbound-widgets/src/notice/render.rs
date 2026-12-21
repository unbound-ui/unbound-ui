//! Fluent 2 notice card renderer, glyph isolation, and independent sub-control state.
//!
//! Renders [`NoticeEntry`] across all three visual variants (`CompactPill`, `StandardCard`,
//! and `SystemBannerCard`) exclusively through `SurfaceChrome::overlay` (`8.0dp` outer
//! corner radius, `1px Token::CARD_BORDER`, zero `BadgeDesc`, zero `999.0` pill radius).
//!
//! Key rendering invariants:
//! - Scrollable body glyphs are clipped to `layout.body_rect`, while action, details, and
//!   expand button glyphs are emitted in a separate pass outside the body clip region.
//! - Each sub-control (`close`, `copy`, `details`, `expand`, and every `actions[i]`)
//!   carries an independent [`ControlState`] so hovering the card never bleeds hover/press
//!   feedback into child buttons.
//! - At most one `Token::PRIMARY` filled CTA is emitted per notice card; peer primary
//!   actions are automatically demoted to `Token::CONTROL_FILL`.

use accesskit::{Live, Role};
use smallvec::SmallVec;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::alert::Severity;
use crate::copy_button::{NoticeCopyState, emit_compact_copy_button};
use crate::icon_renderer::IconDrawCommand;
use crate::notice::layout::{
    NOTICE_CLOSE_ICON_SIZE, NOTICE_CONTROL_RADIUS, NOTICE_DETAILS_DEFAULT_LABEL, NOTICE_ICON_SIZE,
    NOTICE_RADIUS, NoticeCardLayout, layout_notice_card, notice_max_body_scroll,
};
use crate::notice::{NoticeActionEmphasis, NoticeEntry, NoticeVariant};
use crate::primitive::surface;
use crate::shell::{WidgetIcon, push_widget_icon_command_with_opacity};
use crate::toast::TOAST_SCROLLBAR_WIDTH;
use crate::{
    ControlState, OverlayElevationTier, OverlaySurface, PointerPhase, SurfaceChrome,
    SurfaceOverride, WidgetOutput,
};

/// Returns the sub-control hit node ID for a notice's close button.
#[must_use]
pub const fn notice_close_node(node: u64) -> u64 {
    node ^ (1 << 62)
}

/// Returns the sub-control hit node ID for a notice's compact copy button.
#[must_use]
pub const fn notice_copy_node(node: u64) -> u64 {
    node ^ (1 << 60)
}

/// Returns the sub-control hit node ID for a notice's Details button.
#[must_use]
pub const fn notice_details_node(node: u64) -> u64 {
    node ^ (1 << 59)
}

/// Returns the sub-control hit node ID for a notice's Expand / Collapse button.
#[must_use]
pub const fn notice_expand_node(node: u64) -> u64 {
    node ^ (1 << 58)
}

/// Returns the sub-control hit node ID for a notice's custom content slot.
#[must_use]
pub const fn notice_custom_slot_node(node: u64) -> u64 {
    node ^ (1 << 57)
}

/// Returns a distinct, deterministic sub-control hit node ID for `actions[index]`.
#[must_use]
pub const fn notice_action_node(node: u64, index: usize) -> u64 {
    let idx = (index as u64).wrapping_add(1);
    node ^ (1 << 61) ^ idx.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// Independent interaction states for a notice card and all of its interactive child buttons.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoticeControlStates {
    /// Outer card state (governs disabled opacity and overall availability).
    pub card: ControlState,
    /// Independent state for the close button.
    pub close: ControlState,
    /// Independent state for the compact copy button.
    pub copy: ControlState,
    /// Independent state for the Details button.
    pub details: ControlState,
    /// Independent state for the Expand / Collapse button.
    pub expand: ControlState,
    /// Independent state for each action button indexed by `NoticeEntry::actions`.
    pub actions: SmallVec<[ControlState; 4]>,
}

impl NoticeControlStates {
    /// Creates a state set with `card` set and all child buttons isolated in the idle state
    /// (inheriting only `card.disabled`, never hover or press).
    #[must_use]
    pub fn card_only(card: ControlState) -> Self {
        let child = Self::idle_child(card.disabled);
        Self {
            card,
            close: child,
            copy: child,
            details: child,
            expand: child,
            actions: SmallVec::new(),
        }
    }

    /// Creates an idle child button state inheriting only `disabled`.
    #[must_use]
    pub const fn idle_child(disabled: bool) -> ControlState {
        ControlState {
            phase: PointerPhase::Idle,
            focused: false,
            focus_visible: false,
            disabled,
            selected: false,
        }
    }

    /// Sets the independent close button state.
    #[must_use]
    pub const fn with_close(mut self, close: ControlState) -> Self {
        self.close = close;
        self
    }

    /// Sets the independent copy button state.
    #[must_use]
    pub const fn with_copy(mut self, copy: ControlState) -> Self {
        self.copy = copy;
        self
    }

    /// Sets the independent Details button state.
    #[must_use]
    pub const fn with_details(mut self, details: ControlState) -> Self {
        self.details = details;
        self
    }

    /// Sets the independent Expand / Collapse button state.
    #[must_use]
    pub const fn with_expand(mut self, expand: ControlState) -> Self {
        self.expand = expand;
        self
    }

    /// Sets the independent state for `actions[index]`.
    #[must_use]
    pub fn with_action(mut self, index: usize, state: ControlState) -> Self {
        if self.actions.len() <= index {
            self.actions
                .resize(index + 1, Self::idle_child(self.card.disabled));
        }
        self.actions[index] = state;
        self
    }

    /// Replaces the action button states from an iterator.
    #[must_use]
    pub fn with_actions(mut self, states: impl IntoIterator<Item = ControlState>) -> Self {
        self.actions = states.into_iter().collect();
        self
    }

    /// Returns the effective [`ControlState`] for `actions[index]`.
    #[must_use]
    pub fn action_state(&self, index: usize) -> ControlState {
        self.actions
            .get(index)
            .copied()
            .unwrap_or_else(|| Self::idle_child(self.card.disabled))
    }
}

impl From<ControlState> for NoticeControlStates {
    fn from(card: ControlState) -> Self {
        Self::card_only(card)
    }
}

/// Interactive child target hit inside a [`NoticeCardLayout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoticeHitTarget {
    /// Close / dismiss button.
    Close,
    /// Built-in compact copy button.
    Copy,
    /// Details utility button.
    Details,
    /// Expand / Collapse body button.
    Expand,
    /// Action button at the given index into `NoticeEntry::actions`.
    Action(usize),
}

/// Persistent widget state for [`NoticeEntry`] when mounted via `UiWidget`.
///
/// Combines text selection / copy / body-scroll state ([`NoticeCopyState`]) with
/// independent per-button hover/press tracking ([`NoticeControlStates`]) and local
/// expand/collapse state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoticeWidgetState {
    /// Shared text selection, clipboard copy, and body scroll state.
    pub copy_state: NoticeCopyState,
    /// Whether the body is currently expanded.
    pub expanded: bool,
    /// Currently hovered sub-button target (if any).
    pub hovered_target: Option<NoticeHitTarget>,
    /// Currently pressed sub-button target (if any).
    pub pressed_target: Option<NoticeHitTarget>,
    /// Last invoked action ID awaiting consumption by a host.
    pub pending_action_id: Option<String>,
    /// Whether a dismiss click was recorded and awaits consumption by a host.
    pub dismiss_requested: bool,
    /// Whether a details click was recorded and awaits consumption by a host.
    pub details_requested: bool,
}

impl NoticeWidgetState {
    /// Creates a fresh widget state.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            copy_state: NoticeCopyState::new(),
            expanded: false,
            hovered_target: None,
            pressed_target: None,
            pending_action_id: None,
            dismiss_requested: false,
            details_requested: false,
        }
    }

    /// Hit-tests `pos` against all interactive child buttons in `layout`.
    #[must_use]
    pub fn hit_test_target(layout: &NoticeCardLayout, pos: Vec2) -> Option<NoticeHitTarget> {
        if layout.close_rect.is_some_and(|r| r.contains_point(pos)) {
            return Some(NoticeHitTarget::Close);
        }
        if layout.copy_rect.is_some_and(|r| r.contains_point(pos)) {
            return Some(NoticeHitTarget::Copy);
        }
        if layout.details_rect.is_some_and(|r| r.contains_point(pos)) {
            return Some(NoticeHitTarget::Details);
        }
        if layout.expand_rect.is_some_and(|r| r.contains_point(pos)) {
            return Some(NoticeHitTarget::Expand);
        }
        for action in &layout.actions {
            if action.rect.contains_point(pos) {
                return Some(NoticeHitTarget::Action(action.index));
            }
        }
        None
    }

    /// Builds per-button [`NoticeControlStates`] from the current hover/press targets
    /// without allowing card-level hover to bleed into child buttons.
    #[must_use]
    pub fn control_states(&self, card: ControlState, action_count: usize) -> NoticeControlStates {
        let mut states = NoticeControlStates::card_only(card);
        if card.disabled {
            states
                .actions
                .resize(action_count, NoticeControlStates::idle_child(true));
            return states;
        }
        let phase_for = |target: NoticeHitTarget| -> PointerPhase {
            if self.pressed_target == Some(target) {
                PointerPhase::Pressed
            } else if self.hovered_target == Some(target) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            }
        };
        states.close.phase = phase_for(NoticeHitTarget::Close);
        states.copy.phase = phase_for(NoticeHitTarget::Copy);
        states.details.phase = phase_for(NoticeHitTarget::Details);
        states.expand.phase = phase_for(NoticeHitTarget::Expand);
        states.actions = (0..action_count)
            .map(|i| {
                let mut cs = NoticeControlStates::idle_child(false);
                cs.phase = phase_for(NoticeHitTarget::Action(i));
                cs
            })
            .collect();
        states
    }

    /// Takes the last invoked action ID, if any.
    pub fn take_pending_action_id(&mut self) -> Option<String> {
        self.pending_action_id.take()
    }

    /// Consumes the pending dismiss flag.
    pub fn take_dismiss_requested(&mut self) -> bool {
        core::mem::take(&mut self.dismiss_requested)
    }

    /// Consumes the pending details flag.
    pub fn take_details_requested(&mut self) -> bool {
        core::mem::take(&mut self.details_requested)
    }
}

/// Separated glyph buckets guaranteeing that title and button labels are never clipped by `body_rect`.
#[derive(Clone, Debug, Default)]
pub struct NoticeGlyphSet {
    /// Title glyphs rendered outside the scrollable `body_rect` clip region with `Token::TEXT_PRIMARY`.
    pub title_glyphs: Vec<GlyphQuad>,
    /// Scrollable body glyphs scrolled by `body_scroll_y` and hardware-clipped to `body_rect`.
    pub body_glyphs: Vec<GlyphQuad>,
    /// Neutral / subtle button glyphs (standard/subtle actions, details, expand) rendered
    /// outside the scrollable `body_rect` clip region with `Token::TEXT_PRIMARY`.
    pub button_glyphs: Vec<GlyphQuad>,
    /// Primary CTA button glyphs rendered outside `body_rect` with `Token::ON_PRIMARY`.
    pub primary_button_glyphs: Vec<GlyphQuad>,
}

/// Rendering options for [`emit_notice`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoticeRenderOptions {
    /// Overall card opacity in `[0.0, 1.0]`.
    pub opacity: f32,
    /// Vertical animation displacement in logical pixels (entry/exit/reflow spring offset).
    pub offset_y: f32,
    /// Whether the card body is expanded.
    pub expanded: bool,
    /// Vertical body scroll offset in logical pixels when `expanded == true`.
    pub body_scroll_y: f32,
    /// Whether the built-in copy button is currently showing the copied checkmark state.
    pub copied: bool,
    /// Whether to draw the `3dp` left semantic accent bar on `StandardCard`/`SystemBannerCard`.
    pub show_accent_bar: bool,
    /// Optional local surface material override (ADR-0085).
    pub surface_override: Option<SurfaceOverride>,
}

impl Default for NoticeRenderOptions {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            offset_y: 0.0,
            expanded: false,
            body_scroll_y: 0.0,
            copied: false,
            show_accent_bar: true,
            surface_override: None,
        }
    }
}

/// Output emitted by [`emit_notice`].
#[derive(Clone, Debug)]
pub struct NoticeRenderOutput {
    /// Top-most `OverlaySurface::toast` payload, primitives, icons, hits, and a11y tree.
    pub output: WidgetOutput,
    /// Resolved card layout (in unshifted card coordinates).
    pub layout: NoticeCardLayout,
    /// Close button hit region (when `dismissible == true`).
    pub close: Option<HitRegion>,
    /// Copy button hit region (when `copyable == true`).
    pub copy: Option<HitRegion>,
    /// Details button hit region (when `details.is_some()`).
    pub details: Option<HitRegion>,
    /// Expand / Collapse button hit region (when `layout.expandable == true`).
    pub expand: Option<HitRegion>,
    /// Action button hit regions in the same order as `NoticeEntry::actions`.
    pub actions: Vec<HitRegion>,
    /// Shifted custom content slot rectangle for declarative child mounting.
    pub custom_slot: Option<Rect>,
}

/// Returns the default monochrome Fluent semantic icon for a [`Severity`].
#[must_use]
pub const fn default_notice_severity_icon(severity: Severity) -> FluentIcon {
    match severity {
        Severity::Info => FluentIcon::Info,
        Severity::Success => FluentIcon::Check,
        Severity::Warning => FluentIcon::Warning,
        Severity::Error => FluentIcon::Error,
    }
}

/// Returns the Expand / Collapse accessible label for a notice.
#[must_use]
pub const fn notice_expand_label(expanded: bool) -> &'static str {
    if expanded { "Collapse" } else { "Expand" }
}

const fn shift_rect(rect: Rect, offset_y: f32) -> Rect {
    Rect::new(
        rect.origin.x,
        rect.origin.y + offset_y,
        rect.size.x,
        rect.size.y,
    )
}

/// Emits a Fluent 2 notice card (`CompactPill`, `StandardCard`, or `SystemBannerCard`)
/// onto the top-most `OverlaySurface::toast` channel.
#[must_use]
pub fn emit_notice(
    node: u64,
    entry: &NoticeEntry,
    card_rect: Rect,
    glyphs: &NoticeGlyphSet,
    controls: impl Into<NoticeControlStates>,
    options: NoticeRenderOptions,
) -> NoticeRenderOutput {
    let layout = layout_notice_card(entry, card_rect, options.expanded);
    emit_notice_with_layout(node, entry, layout, glyphs, controls, options)
}

/// Emits a Fluent 2 notice card using a pre-computed [`NoticeCardLayout`].
#[must_use]
pub fn emit_notice_with_layout(
    node: u64,
    entry: &NoticeEntry,
    layout: NoticeCardLayout,
    glyphs: &NoticeGlyphSet,
    controls: impl Into<NoticeControlStates>,
    options: NoticeRenderOptions,
) -> NoticeRenderOutput {
    let controls = controls.into();
    let opacity = options.opacity.clamp(0.0, 1.0);
    let effective_opacity = opacity * if controls.card.disabled { 0.6 } else { 1.0 };
    let offset_y = options.offset_y;
    let shifted_card = shift_rect(layout.card_rect, offset_y);
    let accent = entry.severity.accent();

    // Sole permitted overlay surface emitter: `SurfaceChrome::overlay` with `8.0dp` radius
    // and `1px Token::CARD_BORDER`.
    let mut overlay = OverlaySurface::toast(node, shifted_card)
        .with_clip_to_bounds(false)
        .with_surface_chrome(
            SurfaceChrome::overlay(shifted_card, 0)
                .with_node(node)
                .with_radius(NOTICE_RADIUS)
                .with_border_token(Token::CARD_BORDER)
                .with_border_width(1.0)
                .with_elevation(OverlayElevationTier::Menu)
                .with_opacity(effective_opacity)
                .with_override_opt(options.surface_override),
        );

    // Optional 3dp left semantic accent bar (StandardCard / SystemBannerCard only).
    if options.show_accent_bar
        && let Some(bar_r) = layout.accent_bar_rect
        && !matches!(entry.variant, NoticeVariant::CompactPill)
    {
        let bar_color = if controls.card.disabled {
            Token::TEXT_DISABLED
        } else {
            accent
        };
        overlay
            .primitives
            .push(surface(shift_rect(bar_r, offset_y), 2.0, bar_color, 1));
    }

    // 1. Leading semantic or custom icon (16dp monochrome / dual-coded with text).
    let leading_icon_color = if controls.card.disabled {
        Token::TEXT_DISABLED
    } else {
        accent
    };
    let shifted_icon = shift_rect(layout.icon_rect, offset_y);
    if entry.icon != WidgetIcon::None {
        push_widget_icon_command_with_opacity(
            &entry.icon,
            shifted_icon,
            NOTICE_ICON_SIZE,
            leading_icon_color,
            opacity,
            controls.card.disabled,
            2,
            &mut overlay.icons,
        );
    } else {
        overlay.icons.push(IconDrawCommand::centered(
            IconSource::fluent(default_notice_severity_icon(entry.severity)),
            shifted_icon,
            NOTICE_ICON_SIZE,
            IconRenderOptions::new(leading_icon_color)
                .with_opacity(opacity)
                .with_disabled(controls.card.disabled)
                .with_z(2),
        ));
    }

    // 2. Optional close button (independent controls.close).
    let close_hit = layout.close_rect.map(|r| {
        let shifted = shift_rect(r, offset_y);
        let (fill, icon_color) = if controls.close.disabled {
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
            .push(surface(shifted, NOTICE_CONTROL_RADIUS, fill, 1));
        overlay.icons.push(IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::Close),
            shifted,
            NOTICE_CLOSE_ICON_SIZE,
            IconRenderOptions::new(icon_color)
                .with_opacity(opacity)
                .with_disabled(controls.close.disabled)
                .with_z(2),
        ));
        HitRegion::new(notice_close_node(node), HitLayer::GlobalNotice, 2, shifted)
            .with_cursor(CursorKind::Pointer)
    });

    // 3. Optional compact copy button (independent controls.copy).
    let copy_hit = layout.copy_rect.map(|r| {
        let shifted = shift_rect(r, offset_y);
        emit_compact_copy_button(
            shifted,
            1,
            options.copied,
            controls.copy,
            opacity,
            &mut overlay.primitives,
            &mut overlay.icons,
        );
        HitRegion::new(notice_copy_node(node), HitLayer::GlobalNotice, 2, shifted)
            .with_cursor(CursorKind::Pointer)
    });

    // 4. Optional Details utility button (independent controls.details).
    let details_hit = layout.details_rect.map(|r| {
        let shifted = shift_rect(r, offset_y);
        let fill = if controls.details.disabled {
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
            .push(surface(shifted, NOTICE_CONTROL_RADIUS, fill, 1));
        HitRegion::new(
            notice_details_node(node),
            HitLayer::GlobalNotice,
            2,
            shifted,
        )
        .with_cursor(CursorKind::Pointer)
    });

    // 5. Optional Expand / Collapse button (independent controls.expand).
    let expand_hit = layout.expand_rect.map(|r| {
        let shifted = shift_rect(r, offset_y);
        let fill = if controls.expand.disabled {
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
            .push(surface(shifted, NOTICE_CONTROL_RADIUS, fill, 1));
        HitRegion::new(notice_expand_node(node), HitLayer::GlobalNotice, 2, shifted)
            .with_cursor(CursorKind::Pointer)
    });

    // 6. Action buttons (single-primary-CTA restraint + independent controls.action_state(i)).
    let mut action_hits = Vec::with_capacity(layout.actions.len());
    for action_layout in &layout.actions {
        let shifted = shift_rect(action_layout.rect, offset_y);
        let action_ctrl = controls.action_state(action_layout.index);
        let fill = match action_layout.emphasis {
            NoticeActionEmphasis::Primary => {
                if action_ctrl.disabled {
                    Token::CONTROL_FILL
                } else if action_ctrl.phase == PointerPhase::Pressed {
                    Token::PRIMARY_PRESSED
                } else if action_ctrl.phase == PointerPhase::Hovered {
                    Token::PRIMARY_HOVER
                } else {
                    Token::PRIMARY
                }
            }
            NoticeActionEmphasis::Standard => {
                if action_ctrl.disabled {
                    Token::NONE
                } else if action_ctrl.phase == PointerPhase::Pressed {
                    Token::PRESSED
                } else if action_ctrl.phase == PointerPhase::Hovered {
                    Token::CONTROL_HOVER
                } else {
                    Token::CONTROL_FILL
                }
            }
            NoticeActionEmphasis::Subtle => {
                if action_ctrl.disabled {
                    Token::NONE
                } else if action_ctrl.phase == PointerPhase::Pressed {
                    Token::PRESSED
                } else if action_ctrl.phase == PointerPhase::Hovered {
                    Token::CONTROL_HOVER
                } else {
                    Token::NONE
                }
            }
        };
        overlay
            .primitives
            .push(surface(shifted, NOTICE_CONTROL_RADIUS, fill, 1));

        if let Some(action) = entry.actions.get(action_layout.index)
            && let Some(ref icon) = action.icon
        {
            let icon_color = match action_layout.emphasis {
                NoticeActionEmphasis::Primary => {
                    if action_ctrl.disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::ON_PRIMARY
                    }
                }
                NoticeActionEmphasis::Standard | NoticeActionEmphasis::Subtle => {
                    if action_ctrl.disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::TEXT_PRIMARY
                    }
                }
            };
            let icon_box = Rect::new(
                shifted.origin.x + 8.0,
                shifted.origin.y + (shifted.height() - NOTICE_ICON_SIZE) * 0.5,
                NOTICE_ICON_SIZE,
                NOTICE_ICON_SIZE,
            );
            push_widget_icon_command_with_opacity(
                icon,
                icon_box,
                NOTICE_ICON_SIZE,
                icon_color,
                opacity,
                action_ctrl.disabled,
                2,
                &mut overlay.icons,
            );
        }

        action_hits.push(
            HitRegion::new(
                notice_action_node(node, action_layout.index),
                HitLayer::GlobalNotice,
                2,
                shifted,
            )
            .with_cursor(CursorKind::Pointer),
        );
    }

    // 7. Pass A1: Title glyphs emitted OUTSIDE `body_rect` clip (never scrolled or body-clipped),
    // but hardware-clipped to `layout.title_rect` (clamped away from copy/close icons and card border).
    let text_color = if controls.card.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    if !glyphs.title_glyphs.is_empty() {
        let base_title_r = if layout.title_rect.width() > 0.0 && layout.title_rect.height() > 0.0 {
            shift_rect(layout.title_rect, offset_y)
        } else {
            shifted_card
        };
        let title_clip_left = (base_title_r.origin.x - 1.0)
            .max(shifted_card.origin.x + 1.0)
            .min(shifted_card.max().x);
        let mut title_clip_right = (base_title_r.max().x + 1.0).min(shifted_card.max().x - 2.0);
        if let Some(copy_r) = layout.copy_rect {
            title_clip_right = title_clip_right.min(copy_r.origin.x - 2.0);
        }
        if let Some(close_r) = layout.close_rect {
            title_clip_right = title_clip_right.min(close_r.origin.x - 2.0);
        }
        let title_clip_right = title_clip_right.max(title_clip_left);
        let title_clip_top = (base_title_r.origin.y - 1.0)
            .max(shifted_card.origin.y + 1.0)
            .min(shifted_card.max().y);
        let title_clip_bottom = (base_title_r.max().y + 1.0)
            .min(shifted_card.max().y - 1.0)
            .max(title_clip_top);
        let title_clip_idx = u32::try_from(overlay.clips.len()).unwrap_or(CLIP_NONE - 1);
        overlay.clips.push(GpuClipNode::from_aabb([
            title_clip_left,
            title_clip_top,
            title_clip_right,
            title_clip_bottom,
        ]));

        let shifted_title_glyphs: Vec<GlyphQuad> = glyphs
            .title_glyphs
            .iter()
            .copied()
            .map(|mut quad| {
                quad.rect.origin.y += offset_y;
                quad
            })
            .collect();
        let title_prim_start = overlay.primitives.len();
        crate::primitive::glyphs(
            &shifted_title_glyphs,
            text_color,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
        if let Some(slice) = overlay.primitives.get_mut(title_prim_start..) {
            for prim in slice {
                prim.clip_idx = title_clip_idx;
            }
        }
    }

    // 7b. Pass A2: Scrollable body glyphs — coarse-cull only completely disjoint quads and
    // apply pixel-accurate hardware clipping via `OverlaySurface.clips` (`GpuClipNode`).
    let body_view = layout.body_rect;
    let scroll = if options.expanded {
        options.body_scroll_y.max(0.0)
    } else {
        0.0
    };
    if !glyphs.body_glyphs.is_empty() && body_view.width() > 0.0 && body_view.height() > 0.0 {
        let visible_body_glyphs: Vec<GlyphQuad> = glyphs
            .body_glyphs
            .iter()
            .copied()
            .filter_map(|mut quad| {
                quad.rect.origin.y -= scroll;
                if quad.rect.max().y <= body_view.origin.y
                    || quad.rect.origin.y >= body_view.max().y
                    || quad.rect.max().x <= body_view.origin.x
                    || quad.rect.origin.x >= body_view.max().x
                {
                    return None;
                }
                quad.rect.origin.y += offset_y;
                Some(quad)
            })
            .collect();
        if !visible_body_glyphs.is_empty() {
            let shifted_body_view = shift_rect(body_view, offset_y);
            let body_clip_idx = u32::try_from(overlay.clips.len()).unwrap_or(CLIP_NONE - 1);
            overlay
                .clips
                .push(GpuClipNode::from_aabb(shifted_body_view.to_min_max_array()));
            let body_prim_start = overlay.primitives.len();
            crate::primitive::glyphs(
                &visible_body_glyphs,
                text_color,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
            if let Some(slice) = overlay.primitives.get_mut(body_prim_start..) {
                for prim in slice {
                    prim.clip_idx = body_clip_idx;
                }
            }
        }
    }

    // 8. Pass B: Button glyphs (actions, details, expand) emitted OUTSIDE `body_rect` clip,
    // hardware-clipped to the card safe region (excluding top-row icon buttons when inline).
    if !glyphs.button_glyphs.is_empty() || !glyphs.primary_button_glyphs.is_empty() {
        let btn_clip_left = (shifted_card.origin.x + 2.0).min(shifted_card.max().x);
        let mut btn_clip_right = shifted_card.max().x - 2.0;
        if !layout.actions_wrapped_to_bottom {
            if let Some(copy_r) = layout.copy_rect {
                btn_clip_right = btn_clip_right.min(copy_r.origin.x - 2.0);
            }
            if let Some(close_r) = layout.close_rect {
                btn_clip_right = btn_clip_right.min(close_r.origin.x - 2.0);
            }
        }
        let btn_clip_right = btn_clip_right.max(btn_clip_left);
        let btn_clip_top = (shifted_card.origin.y + 2.0).min(shifted_card.max().y);
        let btn_clip_bottom = (shifted_card.max().y - 2.0).max(btn_clip_top);
        let btn_clip_idx = u32::try_from(overlay.clips.len()).unwrap_or(CLIP_NONE - 1);
        overlay.clips.push(GpuClipNode::from_aabb([
            btn_clip_left,
            btn_clip_top,
            btn_clip_right,
            btn_clip_bottom,
        ]));

        if !glyphs.button_glyphs.is_empty() {
            let shifted_btn_glyphs: Vec<GlyphQuad> = glyphs
                .button_glyphs
                .iter()
                .copied()
                .map(|mut quad| {
                    quad.rect.origin.y += offset_y;
                    quad
                })
                .collect();
            let btn_prim_start = overlay.primitives.len();
            crate::primitive::glyphs(
                &shifted_btn_glyphs,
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
        if !glyphs.primary_button_glyphs.is_empty() {
            let primary_text_color = if controls.card.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::ON_PRIMARY
            };
            let shifted_primary_glyphs: Vec<GlyphQuad> = glyphs
                .primary_button_glyphs
                .iter()
                .copied()
                .map(|mut quad| {
                    quad.rect.origin.y += offset_y;
                    quad
                })
                .collect();
            let pri_prim_start = overlay.primitives.len();
            crate::primitive::glyphs(
                &shifted_primary_glyphs,
                primary_text_color,
                3,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
            if let Some(slice) = overlay.primitives.get_mut(pri_prim_start..) {
                for prim in slice {
                    prim.clip_idx = btn_clip_idx;
                }
            }
        }
    }

    // 9. Optional expanded-body scrollbar thumb when scrollable.
    let body_scroll_max = notice_max_body_scroll(entry, &layout, options.expanded);
    if body_scroll_max > 0.5 {
        let thumb_view = shift_rect(layout.body_rect, offset_y);
        let thumb = surface(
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
        overlay.primitives.push(thumb);
    }

    // Apply uniform card opacity to all emitted primitives.
    for primitive in &mut overlay.primitives {
        primitive.z_and_opacity =
            GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), effective_opacity);
    }

    // 10. Hit regions and accessibility tree.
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
    let a11y = A11yNode::new(Role::Status, a11y_label, shifted_card)
        .with_description(entry.body.clone())
        .with_value(entry.severity.label())
        .with_live(live);

    // 退场态通知完全停止发射本体与子按钮命中区，实现指针穿透且不改变光标。
    let dismissing = entry.is_dismissing();
    if !dismissing {
        overlay.hits.push(
            HitRegion::new(node, HitLayer::GlobalNotice, 1, shifted_card)
                .with_cursor(CursorKind::Default),
        );
        if let Some(ref close_h) = close_hit {
            overlay.with_sub_control(
                notice_close_node(node),
                close_h.clone(),
                A11yNode::new(Role::Button, "Dismiss notification", close_h.bounds).clickable(),
                false,
            );
        }
        if let Some(ref copy_h) = copy_hit {
            let builtin = crate::BuiltinWidgetLabels::current();
            let btn_label = if options.copied {
                builtin.copied
            } else {
                builtin.copy
            };
            overlay.with_sub_control(
                notice_copy_node(node),
                copy_h.clone(),
                A11yNode::new(Role::Button, btn_label, copy_h.bounds).clickable(),
                false,
            );
        }
        if let Some(ref details_h) = details_hit {
            overlay.with_sub_control(
                notice_details_node(node),
                details_h.clone(),
                A11yNode::new(Role::Button, NOTICE_DETAILS_DEFAULT_LABEL, details_h.bounds)
                    .clickable(),
                false,
            );
        }
        if let Some(ref expand_h) = expand_hit {
            overlay.with_sub_control(
                notice_expand_node(node),
                expand_h.clone(),
                A11yNode::new(
                    Role::Button,
                    notice_expand_label(options.expanded),
                    expand_h.bounds,
                )
                .clickable()
                .expanded(options.expanded),
                false,
            );
        }
        for (idx, action_h) in action_hits.iter().enumerate() {
            let label = entry
                .actions
                .get(idx)
                .map(|a| a.label.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("Action");
            overlay.with_sub_control(
                notice_action_node(node, idx),
                action_h.clone(),
                A11yNode::new(Role::Button, label, action_h.bounds).clickable(),
                false,
            );
        }
    }

    let custom_slot = layout.custom_slot_rect.map(|r| shift_rect(r, offset_y));

    NoticeRenderOutput {
        output: WidgetOutput {
            overlays: smallvec::smallvec![overlay],
            a11y: Some(a11y),
            focusable: false,
            ..Default::default()
        },
        layout,
        close: if dismissing { None } else { close_hit },
        copy: if dismissing { None } else { copy_hit },
        details: if dismissing { None } else { details_hit },
        expand: if dismissing { None } else { expand_hit },
        actions: if dismissing { Vec::new() } else { action_hits },
        custom_slot,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notice::{NoticeAction, NoticeLifecycle};

    #[test]
    fn dismissing_notice_emits_zero_overlay_hits_while_preserving_visuals() {
        let mut entry = NoticeEntry::standard_card(1, "Saved", "Line1\nLine2\nLine3\nLine4\nLine5")
            .with_copyable(true)
            .with_details("Full details")
            .with_action(NoticeAction::primary("open", "Open"));
        let rect = Rect::new(900.0, 560.0, 360.0, 140.0);

        // 活跃态应发射本体及全部子按钮命中区。
        let active_out = emit_notice(
            42,
            &entry,
            rect,
            &NoticeGlyphSet::default(),
            ControlState::default(),
            NoticeRenderOptions::default(),
        );
        assert!(!active_out.output.overlays[0].hits.is_empty());
        assert!(active_out.close.is_some());
        assert!(active_out.copy.is_some());
        assert!(active_out.details.is_some());
        assert!(active_out.expand.is_some());
        assert_eq!(active_out.actions.len(), 1);

        // 退场态必须零命中（本体与所有子按钮均穿透），但仍保留退场视觉图元。
        entry.lifecycle = NoticeLifecycle::Dismissing;
        let dismissing_out = emit_notice(
            42,
            &entry,
            rect,
            &NoticeGlyphSet::default(),
            ControlState::default(),
            NoticeRenderOptions {
                opacity: 0.5,
                offset_y: 8.0,
                ..Default::default()
            },
        );
        let ov = &dismissing_out.output.overlays[0];
        assert!(
            ov.hits.is_empty(),
            "dismissing notice must emit zero overlay hits"
        );
        assert!(dismissing_out.close.is_none());
        assert!(dismissing_out.copy.is_none());
        assert!(dismissing_out.details.is_none());
        assert!(dismissing_out.expand.is_none());
        assert!(dismissing_out.actions.is_empty());
        assert!(ov.surface_chrome.is_some());
        assert!(!ov.primitives.is_empty());
    }

    #[test]
    fn notice_glyphs_bind_hardware_clips_within_card_bounds() {
        use unbound_gpu::data::PrimType;

        let entry =
            NoticeEntry::standard_card(2, "Long Title", "Line1\nLine2\nLine3\nLine4\nLine5")
                .with_copyable(true)
                .with_details("Details")
                .with_action(NoticeAction::primary("open", "Open"));
        let rect = Rect::new(100.0, 200.0, 360.0, 140.0);
        let layout = layout_notice_card(&entry, rect, false);
        let make_glyph = |r: Rect| GlyphQuad {
            rect: r,
            uv: [0.0; 4],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        let glyphs = NoticeGlyphSet {
            title_glyphs: vec![make_glyph(Rect::new(
                layout.title_rect.origin.x,
                layout.title_rect.origin.y + 2.0,
                16.0,
                12.0,
            ))],
            body_glyphs: vec![make_glyph(Rect::new(
                layout.body_rect.origin.x,
                layout.body_rect.origin.y + 2.0,
                16.0,
                12.0,
            ))],
            button_glyphs: vec![make_glyph(Rect::new(120.0, 300.0, 16.0, 12.0))],
            primary_button_glyphs: vec![make_glyph(Rect::new(200.0, 300.0, 16.0, 12.0))],
        };
        let out = emit_notice_with_layout(
            99,
            &entry,
            layout.clone(),
            &glyphs,
            ControlState::default(),
            NoticeRenderOptions::default(),
        );
        let ov = &out.output.overlays[0];
        assert!(
            ov.clips.len() >= 3,
            "expected title, body, and button clips"
        );
        for clip in &ov.clips {
            let [l, t, r, b] = clip.aabb_clip;
            assert!(l >= rect.origin.x);
            assert!(t >= rect.origin.y);
            assert!(r <= rect.max().x);
            assert!(b <= rect.max().y);
        }
        let glyph_prims: Vec<_> = ov
            .primitives
            .iter()
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .collect();
        assert_eq!(glyph_prims.len(), 4);
        for prim in glyph_prims {
            assert_ne!(prim.clip_idx, CLIP_NONE);
            assert!((prim.clip_idx as usize) < ov.clips.len());
        }
        let title_clip = &ov.clips[0];
        if let Some(copy_r) = layout.copy_rect {
            assert!(title_clip.aabb_clip[2] <= copy_r.origin.x);
        }
    }
}
