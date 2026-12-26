pub mod history;
pub mod layout;
pub mod manager;
pub mod render;

use core::time::Duration;

use unbound_math::RectAnchor;

use crate::alert::Severity;
use crate::shell::WidgetIcon;
use crate::toast::ToastAnchor;

pub use crate::ergonomics::attach_notice_selection_highlights;
use crate::ergonomics::{
    AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome,
};
use crate::{ControlState, WidgetOutput};
pub use history::{
    DEFAULT_HISTORY_CAPACITY, NotificationHistoryEntry, NotificationHistoryFilter,
    NotificationHistoryStore,
};
pub use layout::{
    NOTICE_ACCENT_BAR_WIDTH, NOTICE_ACTION_GAP, NOTICE_ACTION_HEIGHT, NOTICE_ACTION_MIN_WIDTH,
    NOTICE_ACTION_PAD_X, NOTICE_BODY_LINE_HEIGHT, NOTICE_BODY_SIZE, NOTICE_BUTTON_FONT_SIZE,
    NOTICE_CARD_MIN_HEIGHT, NOTICE_CLOSE_ICON_SIZE, NOTICE_CLOSE_SIZE, NOTICE_COMPACT_PILL_HEIGHT,
    NOTICE_COMPACT_PILL_MAX_WIDTH, NOTICE_COMPACT_PILL_MIN_WIDTH, NOTICE_CONTROL_RADIUS,
    NOTICE_DETAILS_DEFAULT_LABEL, NOTICE_DETAILS_HEIGHT, NOTICE_DETAILS_MIN_WIDTH,
    NOTICE_EXPAND_ROW_HEIGHT, NOTICE_ICON_GAP, NOTICE_ICON_SIZE, NOTICE_MORE_ROW_HEIGHT,
    NOTICE_PAD_X, NOTICE_PAD_Y, NOTICE_RADIUS, NOTICE_SECTION_GAP, NOTICE_STACK_GAP,
    NOTICE_STANDARD_CARD_WIDTH, NOTICE_SYSTEM_BANNER_DEFAULT_WIDTH, NOTICE_SYSTEM_BANNER_MAX_WIDTH,
    NOTICE_SYSTEM_BANNER_MIN_WIDTH, NOTICE_TITLE_BODY_GAP, NOTICE_TITLE_LINE_HEIGHT,
    NOTICE_TITLE_SIZE, NOTICE_VIEWPORT_MARGIN, NoticeActionLayout, NoticeCardLayout,
    NoticeStackLayout, estimate_notice_text_width, is_notice_details_only, is_notice_expandable,
    is_notice_expandable_with, layout_notice_actions, layout_notice_card, layout_notice_card_with,
    measure_notice_action_width, measure_notice_height_with, measure_notice_size,
    measure_notice_size_with, measure_notice_width, measure_notice_width_with, notice_copy_text,
    notice_entry_selectable_lines, notice_max_body_scroll, notice_max_height,
    wrap_notice_text_ranges,
};
pub use manager::{
    DEFAULT_NOTICE_EXIT_DURATION, DEFAULT_NOTICE_MAX_VISIBLE, DEFAULT_STORM_MAX_PER_WINDOW,
    DEFAULT_STORM_WINDOW, NoticeManager, NoticePushOutcome, NoticeStormPolicy, NoticeTick,
};
pub use render::{
    NoticeControlStates, NoticeGlyphSet, NoticeHitTarget, NoticeRenderOptions, NoticeRenderOutput,
    NoticeWidgetState, default_notice_severity_icon, emit_notice, emit_notice_with_layout,
    notice_action_node, notice_close_node, notice_copy_node, notice_custom_slot_node,
    notice_details_node, notice_expand_label, notice_expand_node,
};
use unbound_math::{Rect, Vec2};

pub type NoticeAnchor = RectAnchor;

pub type NoticeSeverity = Severity;

pub type CustomContentSlot = NoticeCustomSlot;

pub const DEFAULT_TRANSIENT_ANCHOR: NoticeAnchor = RectAnchor::BottomRight;

pub const DEFAULT_PILL_ANCHOR: NoticeAnchor = RectAnchor::BottomCenter;

pub const DEFAULT_SYSTEM_STACK_ANCHOR: NoticeAnchor = RectAnchor::TopCenter;

pub const DEFAULT_COMPACT_PILL_DURATION: Duration = Duration::from_millis(3_000);

pub const DEFAULT_STANDARD_CARD_DURATION: Duration = Duration::from_millis(4_000);

pub const DEFAULT_WARNING_DURATION: Duration = Duration::from_millis(6_000);

#[must_use]
pub const fn notice_anchor_from_toast_anchor(anchor: ToastAnchor) -> NoticeAnchor {
    match anchor {
        ToastAnchor::TopStart => RectAnchor::TopLeft,
        ToastAnchor::TopEnd => RectAnchor::TopRight,
        ToastAnchor::BottomStart => RectAnchor::BottomLeft,
        ToastAnchor::BottomEnd => RectAnchor::BottomRight,
    }
}

#[must_use]
pub const fn is_primary_notice_anchor(anchor: NoticeAnchor) -> bool {
    matches!(
        anchor,
        RectAnchor::TopLeft
            | RectAnchor::TopCenter
            | RectAnchor::TopRight
            | RectAnchor::BottomLeft
            | RectAnchor::BottomCenter
            | RectAnchor::BottomRight
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NoticeChannel {
    #[default]
    Transient,
    SystemStack,
    InlineInfoBar,
    History,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NoticeVariant {
    CompactPill,
    #[default]
    StandardCard,
    SystemBannerCard,
}

impl NoticeVariant {
    #[must_use]
    pub const fn default_copyable(self) -> bool {
        match self {
            Self::CompactPill => false,
            Self::StandardCard | Self::SystemBannerCard => true,
        }
    }

    #[must_use]
    pub const fn default_anchor(self) -> NoticeAnchor {
        match self {
            Self::CompactPill => DEFAULT_PILL_ANCHOR,
            Self::StandardCard => DEFAULT_TRANSIENT_ANCHOR,
            Self::SystemBannerCard => DEFAULT_SYSTEM_STACK_ANCHOR,
        }
    }

    #[must_use]
    pub const fn default_channel(self) -> NoticeChannel {
        match self {
            Self::CompactPill | Self::StandardCard => NoticeChannel::Transient,
            Self::SystemBannerCard => NoticeChannel::SystemStack,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NoticePriority {
    Low = 0,
    #[default]
    Normal = 1,
    High = 2,
    Critical = 3,
}

impl NoticePriority {
    #[must_use]
    pub const fn from_severity(severity: NoticeSeverity) -> Self {
        match severity {
            Severity::Info | Severity::Success => Self::Normal,
            Severity::Warning => Self::High,
            Severity::Error => Self::Critical,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NoticeActionEmphasis {
    Primary,
    #[default]
    Standard,
    Subtle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoticeAction {
    pub id: String,
    pub label: String,
    pub icon: Option<WidgetIcon>,
    pub emphasis: NoticeActionEmphasis,
    pub dismiss_on_invoke: bool,
}

impl NoticeAction {
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            emphasis: NoticeActionEmphasis::Standard,
            dismiss_on_invoke: false,
        }
    }

    #[must_use]
    pub fn primary(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, label).with_emphasis(NoticeActionEmphasis::Primary)
    }

    #[must_use]
    pub fn subtle(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::new(id, label).with_emphasis(NoticeActionEmphasis::Subtle)
    }

    #[must_use]
    pub fn with_icon(mut self, icon: WidgetIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub const fn with_emphasis(mut self, emphasis: NoticeActionEmphasis) -> Self {
        self.emphasis = emphasis;
        self
    }

    #[must_use]
    pub const fn with_dismiss_on_invoke(mut self, dismiss_on_invoke: bool) -> Self {
        self.dismiss_on_invoke = dismiss_on_invoke;
        self
    }
}

pub fn normalize_notice_actions(actions: &mut [NoticeAction]) {
    let primary_count = actions
        .iter()
        .filter(|action| action.emphasis == NoticeActionEmphasis::Primary)
        .count();
    if primary_count > 1 {
        for action in actions.iter_mut() {
            if action.emphasis == NoticeActionEmphasis::Primary {
                action.emphasis = NoticeActionEmphasis::Standard;
            }
        }
    }
}

#[must_use]
pub fn effective_action_emphasis(
    actions: &[NoticeAction],
    index: usize,
) -> Option<NoticeActionEmphasis> {
    let action = actions.get(index)?;
    if action.emphasis != NoticeActionEmphasis::Primary {
        return Some(action.emphasis);
    }
    let primary_count = actions
        .iter()
        .filter(|item| item.emphasis == NoticeActionEmphasis::Primary)
        .count();
    if primary_count > 1 {
        Some(NoticeActionEmphasis::Standard)
    } else {
        Some(NoticeActionEmphasis::Primary)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoticeCustomSlot {
    pub slot_id: String,
    pub min_width: f32,
    pub min_height: f32,
    pub accessible_label: Option<String>,
}

impl NoticeCustomSlot {
    #[must_use]
    pub fn new(slot_id: impl Into<String>) -> Self {
        Self {
            slot_id: slot_id.into(),
            min_width: 0.0,
            min_height: 0.0,
            accessible_label: None,
        }
    }

    #[must_use]
    pub fn with_min_size(mut self, min_width: f32, min_height: f32) -> Self {
        self.min_width = if min_width.is_finite() && min_width > 0.0 {
            min_width
        } else {
            0.0
        };
        self.min_height = if min_height.is_finite() && min_height > 0.0 {
            min_height
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DedupPolicy {
    #[default]
    MergeCount,
    ReplaceInPlace,
    DropDuplicate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NoticeLifecycle {
    #[default]
    Active,
    Dismissing,
    Dismissed,
}

#[must_use]
pub const fn default_notice_duration(
    severity: NoticeSeverity,
    variant: NoticeVariant,
) -> Option<Duration> {
    if matches!(severity, Severity::Error) || matches!(variant, NoticeVariant::SystemBannerCard) {
        return None;
    }
    match severity {
        Severity::Warning => Some(DEFAULT_WARNING_DURATION),
        Severity::Info | Severity::Success => match variant {
            NoticeVariant::CompactPill => Some(DEFAULT_COMPACT_PILL_DURATION),
            NoticeVariant::StandardCard => Some(DEFAULT_STANDARD_CARD_DURATION),
            NoticeVariant::SystemBannerCard => None,
        },
        Severity::Error => None,
    }
}

#[must_use]
pub const fn default_archive_to_history(
    variant: NoticeVariant,
    severity: NoticeSeverity,
    has_actions: bool,
) -> bool {
    if matches!(variant, NoticeVariant::CompactPill) {
        return false;
    }
    matches!(severity, Severity::Warning | Severity::Error) || has_actions
}

#[derive(Clone, Debug, PartialEq)]
pub struct NoticeEntry {
    pub id: u64,
    pub channel: NoticeChannel,
    pub anchor: NoticeAnchor,
    pub variant: NoticeVariant,
    pub severity: NoticeSeverity,
    pub priority: NoticePriority,
    pub title: String,
    pub body: String,
    pub details: Option<String>,
    pub icon: WidgetIcon,
    pub actions: Vec<NoticeAction>,
    pub custom_slot: Option<NoticeCustomSlot>,
    pub dedup_key: Option<String>,
    pub dedup_policy: DedupPolicy,
    pub source_key: Option<String>,
    pub suppression_key: Option<String>,
    pub pinned: bool,
    pub dismissible: bool,
    pub copyable: bool,
    pub archive_to_history: bool,
    pub repeat_count: u32,
    pub lifecycle: NoticeLifecycle,
    pub duration: Option<Duration>,
    pub remaining: Option<Duration>,
    pub exit_remaining: Duration,
    pub created_at: Duration,
    pub updated_at: Duration,

    priority_override: bool,
    copyable_override: bool,
    archive_override: bool,
    duration_override: bool,
    anchor_override: bool,
    channel_override: bool,
}

impl NoticeEntry {
    #[must_use]
    pub fn new(id: u64, title: impl Into<String>, body: impl Into<String>) -> Self {
        let variant = NoticeVariant::StandardCard;
        let severity = Severity::Info;
        let duration = default_notice_duration(severity, variant);
        Self {
            id,
            channel: variant.default_channel(),
            anchor: variant.default_anchor(),
            variant,
            severity,
            priority: NoticePriority::from_severity(severity),
            title: title.into(),
            body: body.into(),
            details: None,
            icon: WidgetIcon::None,
            actions: Vec::new(),
            custom_slot: None,
            dedup_key: None,
            dedup_policy: DedupPolicy::MergeCount,
            source_key: None,
            suppression_key: None,
            pinned: false,
            dismissible: true,
            copyable: variant.default_copyable(),
            archive_to_history: default_archive_to_history(variant, severity, false),
            repeat_count: 1,
            lifecycle: NoticeLifecycle::Active,
            duration,
            remaining: duration,
            exit_remaining: Duration::ZERO,
            created_at: Duration::ZERO,
            updated_at: Duration::ZERO,
            priority_override: false,
            copyable_override: false,
            archive_override: false,
            duration_override: false,
            anchor_override: false,
            channel_override: false,
        }
    }

    #[must_use]
    pub fn compact_pill(id: u64, title: impl Into<String>) -> Self {
        Self::new(id, title, String::new()).with_variant(NoticeVariant::CompactPill)
    }

    #[must_use]
    pub fn standard_card(id: u64, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self::new(id, title, body).with_variant(NoticeVariant::StandardCard)
    }

    #[must_use]
    pub fn system_banner(id: u64, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self::new(id, title, body).with_variant(NoticeVariant::SystemBannerCard)
    }

    #[must_use]
    pub const fn with_channel(mut self, channel: NoticeChannel) -> Self {
        self.channel = channel;
        self.channel_override = true;
        self
    }

    #[must_use]
    pub const fn with_anchor(mut self, anchor: NoticeAnchor) -> Self {
        self.anchor = anchor;
        self.anchor_override = true;
        self
    }

    #[must_use]
    pub fn with_variant(mut self, variant: NoticeVariant) -> Self {
        self.variant = variant;
        if !self.channel_override {
            self.channel = variant.default_channel();
        }
        if !self.anchor_override {
            self.anchor = variant.default_anchor();
        }
        if !self.copyable_override {
            self.copyable = variant.default_copyable();
        }
        self.refresh_derived_defaults();
        self
    }

    #[must_use]
    pub fn with_severity(mut self, severity: NoticeSeverity) -> Self {
        self.severity = severity;
        if !self.priority_override {
            self.priority = NoticePriority::from_severity(severity);
        }
        self.refresh_derived_defaults();
        self
    }

    #[must_use]
    pub const fn with_priority(mut self, priority: NoticePriority) -> Self {
        self.priority = priority;
        self.priority_override = true;
        self
    }

    #[must_use]
    pub fn with_details(mut self, details: impl Into<String>) -> Self {
        self.details = Some(details.into());
        self
    }

    #[must_use]
    pub fn with_icon(mut self, icon: WidgetIcon) -> Self {
        self.icon = icon;
        self
    }

    #[must_use]
    pub fn with_action(mut self, action: NoticeAction) -> Self {
        self.actions.push(action);
        normalize_notice_actions(&mut self.actions);
        self.refresh_derived_defaults();
        self
    }

    #[must_use]
    pub fn with_actions(mut self, mut actions: Vec<NoticeAction>) -> Self {
        normalize_notice_actions(&mut actions);
        self.actions = actions;
        self.refresh_derived_defaults();
        self
    }

    #[must_use]
    pub fn with_custom_slot(mut self, slot: NoticeCustomSlot) -> Self {
        self.custom_slot = Some(slot);
        self
    }

    #[must_use]
    pub fn with_dedup(mut self, key: impl Into<String>, policy: DedupPolicy) -> Self {
        self.dedup_key = Some(key.into());
        self.dedup_policy = policy;
        self
    }

    #[must_use]
    pub fn with_dedup_key(mut self, key: impl Into<String>) -> Self {
        self.dedup_key = Some(key.into());
        self
    }

    #[must_use]
    pub const fn with_dedup_policy(mut self, policy: DedupPolicy) -> Self {
        self.dedup_policy = policy;
        self
    }

    #[must_use]
    pub fn with_source_key(mut self, source_key: impl Into<String>) -> Self {
        self.source_key = Some(source_key.into());
        self
    }

    #[must_use]
    pub fn with_suppression_key(mut self, suppression_key: impl Into<String>) -> Self {
        self.suppression_key = Some(suppression_key.into());
        self
    }

    #[must_use]
    pub const fn with_pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    #[must_use]
    pub const fn with_dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }

    #[must_use]
    pub const fn with_copyable(mut self, copyable: bool) -> Self {
        self.copyable = copyable;
        self.copyable_override = true;
        self
    }

    #[must_use]
    pub const fn with_archive_to_history(mut self, archive: bool) -> Self {
        self.archive_to_history = archive;
        self.archive_override = true;
        self
    }

    #[must_use]
    pub const fn with_duration(mut self, duration: Option<Duration>) -> Self {
        self.duration = duration;
        self.remaining = duration;
        self.duration_override = true;
        self
    }

    #[must_use]
    pub const fn is_persistent(&self) -> bool {
        self.duration.is_none() || self.pinned
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        matches!(self.lifecycle, NoticeLifecycle::Active)
    }

    #[must_use]
    pub const fn is_dismissing(&self) -> bool {
        matches!(self.lifecycle, NoticeLifecycle::Dismissing)
    }

    #[must_use]
    pub const fn is_suppressible(&self) -> bool {
        self.suppression_key.is_some()
    }

    #[must_use]
    pub fn display_title(&self) -> String {
        if self.repeat_count > 1 {
            format!("{} (x{})", self.title, self.repeat_count)
        } else {
            self.title.clone()
        }
    }

    fn refresh_derived_defaults(&mut self) {
        if !self.archive_override {
            self.archive_to_history =
                default_archive_to_history(self.variant, self.severity, !self.actions.is_empty());
        }
        if !self.duration_override {
            let duration = default_notice_duration(self.severity, self.variant);
            self.duration = duration;
            self.remaining = duration;
        }
    }
}

fn reduce_notice_entry_selection(
    entry: &crate::notice::NoticeEntry,
    state: &mut crate::notice::NoticeWidgetState,
    layout: &crate::notice::NoticeCardLayout,
    event: &WidgetInputEvent,
) -> bool {
    let max_scroll = crate::notice::notice_max_body_scroll(entry, layout, state.expanded);
    let scroll = if state.expanded {
        state
            .copy_state
            .notice_body_scroll_y()
            .unwrap_or(0.0)
            .clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let (full_text, mut lines) =
        crate::notice::notice_entry_selectable_lines(entry, layout, state.expanded, scroll);
    if scroll > 0.0 {
        let has_title = !entry.display_title().is_empty();
        for (line_idx, line) in lines.iter_mut().enumerate() {
            if !(has_title && line_idx == 0) {
                line.rect.origin.y -= scroll;
            }
        }
    }
    crate::selectable_text::reduce_notice_selection(
        &mut state.copy_state,
        &full_text,
        &lines,
        layout.content_rect,
        event,
    )
}

impl UiWidget for NoticeEntry {
    type State = crate::notice::NoticeWidgetState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn initial_state(&self) -> Self::State {
        crate::notice::NoticeWidgetState::new()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let probe_viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        crate::notice::measure_notice_size_with(self, probe_viewport, false, |text, font_size| {
            let weight = if font_size >= 13.0 { 600 } else { 400 };
            text_ctx.measure_line(text, font_size, weight).x
        })
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.is_dismissing() {
            return WidgetReduceOutcome::ignored();
        }
        let layout = crate::notice::layout_notice_card(self, rect, state.expanded);
        match event {
            WidgetInputEvent::PointerMove { pos } => {
                state.hovered_target =
                    crate::notice::NoticeWidgetState::hit_test_target(&layout, *pos);
                return WidgetReduceOutcome::ignored();
            }
            WidgetInputEvent::PointerDown { pos, .. } => {
                if !rect.contains_point(*pos) {
                    state.hovered_target = None;
                    state.pressed_target = None;
                    return WidgetReduceOutcome::ignored();
                }
                let target = crate::notice::NoticeWidgetState::hit_test_target(&layout, *pos);
                state.hovered_target = target;
                state.pressed_target = target;
                if let Some(hit) = target {
                    match hit {
                        crate::notice::NoticeHitTarget::Copy => {
                            let _ = state
                                .copy_state
                                .queue_copy(crate::notice::notice_copy_text(self));
                        }
                        crate::notice::NoticeHitTarget::Expand => {
                            state.expanded = !state.expanded;
                            if !state.expanded {
                                let _ = state.copy_state.scroll_notice_body_by(0.0, 0.0, 0.0);
                            }
                        }
                        crate::notice::NoticeHitTarget::Close => {
                            state.dismiss_requested = true;
                        }
                        crate::notice::NoticeHitTarget::Details => {
                            state.details_requested = true;
                        }
                        crate::notice::NoticeHitTarget::Action(index) => {
                            if let Some(action) = self.actions.get(index) {
                                state.pending_action_id = Some(action.id.clone());
                            }
                        }
                    }
                    return WidgetReduceOutcome::absorbed();
                }
                if self.copyable {
                    let _ = reduce_notice_entry_selection(self, state, &layout, event);
                }
                return WidgetReduceOutcome::absorbed();
            }
            WidgetInputEvent::PointerUp { pos, .. } => {
                let was_pressed = state.pressed_target.take();
                state.hovered_target =
                    crate::notice::NoticeWidgetState::hit_test_target(&layout, *pos);
                if was_pressed.is_some() {
                    return WidgetReduceOutcome::absorbed();
                }
                if self.copyable && reduce_notice_entry_selection(self, state, &layout, event) {
                    return WidgetReduceOutcome::absorbed();
                }
                return WidgetReduceOutcome::ignored();
            }
            WidgetInputEvent::Wheel { delta } => {
                let max_scroll =
                    crate::notice::notice_max_body_scroll(self, &layout, state.expanded);
                if state.expanded && max_scroll > 0.5 && delta.y.abs() > f32::EPSILON {
                    let step = -delta.y * crate::toast::TOAST_WHEEL_STEP;
                    let _ = state
                        .copy_state
                        .scroll_notice_body_by(step, 0.0, max_scroll);
                    return WidgetReduceOutcome::consumed();
                }
            }
            _ => {}
        }

        if !self.copyable {
            return WidgetReduceOutcome::ignored();
        }
        WidgetReduceOutcome::from_consumed(reduce_notice_entry_selection(
            self, state, &layout, event,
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
        let layout = crate::notice::layout_notice_card_with(
            self,
            rect,
            state.expanded,
            |text, font_size| {
                let weight = if font_size >= 13.0 { 600 } else { 400 };
                text_ctx.measure_line(text, font_size, weight).x
            },
        );
        let max_scroll = crate::notice::notice_max_body_scroll(self, &layout, state.expanded);
        let scroll = if state.expanded {
            state
                .copy_state
                .notice_body_scroll_y()
                .unwrap_or(0.0)
                .clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let (full_text, lines) =
            crate::notice::notice_entry_selectable_lines(self, &layout, state.expanded, scroll);
        let has_title = !self.display_title().is_empty();
        let mut glyph_set = crate::notice::NoticeGlyphSet::default();
        for (line_idx, line) in lines.iter().enumerate() {
            let shaped = text_ctx.shape_line(
                full_text.get(line.text_range.clone()).unwrap_or(""),
                line.rect,
                line.font_size,
                line.weight,
                AlignX::Left,
                AlignY::Middle,
            );
            if has_title && line_idx == 0 {
                glyph_set.title_glyphs.extend(shaped);
            } else {
                glyph_set.body_glyphs.extend(shaped);
            }
        }

        for action_layout in &layout.actions {
            if let Some(action) = self.actions.get(action_layout.index)
                && !action.label.is_empty()
            {
                let text_rect = if action.icon.is_some() {
                    let inset = crate::notice::NOTICE_ICON_SIZE + 12.0;
                    Rect::new(
                        action_layout.rect.origin.x + inset,
                        action_layout.rect.origin.y,
                        (action_layout.rect.width() - inset - 8.0).max(1.0),
                        action_layout.rect.height(),
                    )
                } else {
                    action_layout.rect
                };
                let shaped = text_ctx.shape_line(
                    &action.label,
                    text_rect,
                    crate::notice::NOTICE_BUTTON_FONT_SIZE,
                    500,
                    AlignX::Center,
                    AlignY::Middle,
                );
                if action_layout.emphasis == crate::notice::NoticeActionEmphasis::Primary {
                    glyph_set.primary_button_glyphs.extend(shaped);
                } else {
                    glyph_set.button_glyphs.extend(shaped);
                }
            }
        }
        if let Some(details_r) = layout.details_rect {
            glyph_set.button_glyphs.extend(text_ctx.shape_line(
                crate::notice::NOTICE_DETAILS_DEFAULT_LABEL,
                details_r,
                crate::notice::NOTICE_BUTTON_FONT_SIZE,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }
        if let Some(expand_r) = layout.expand_rect {
            glyph_set.button_glyphs.extend(text_ctx.shape_line(
                crate::notice::notice_expand_label(state.expanded),
                expand_r,
                crate::notice::NOTICE_BUTTON_FONT_SIZE,
                500,
                AlignX::Center,
                AlignY::Middle,
            ));
        }

        let controls = state.control_states(control, self.actions.len());
        let options = crate::notice::NoticeRenderOptions {
            opacity: 1.0,
            offset_y: 0.0,
            expanded: state.expanded,
            body_scroll_y: scroll,
            copied: state.copy_state.is_copied(),
            show_accent_bar: !matches!(self.variant, crate::notice::NoticeVariant::CompactPill),
            surface_override: None,
        };
        let mut out = crate::notice::emit_notice_with_layout(
            node, self, layout, &glyph_set, controls, options,
        )
        .output;
        out.focusable = !control.disabled;
        if self.copyable {
            let shifted_lines: Vec<crate::selectable_text::SelectableTextLine> = lines
                .into_iter()
                .enumerate()
                .map(|(line_idx, mut l)| {
                    if !(has_title && line_idx == 0) {
                        l.rect.origin.y -= scroll;
                    }
                    l
                })
                .collect();
            attach_notice_selection_highlights(
                node,
                &mut out,
                &full_text,
                &shifted_lines,
                state.copy_state.selection(),
                1.0,
                text_ctx,
            );
        }
        out
    }
}
