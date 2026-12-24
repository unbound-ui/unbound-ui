//! Managed multi-anchor Fluent 2 notice host (`ViewBuilder::notice_host`).
//!
//! Coordinates all floating notice channels (`Transient` and `SystemStack`) across
//! the six supported [`NoticeAnchor`] viewport slots (`TopCenter`, `BottomCenter`,
//! `TopLeft`, `TopRight`, `BottomLeft`, `BottomRight`):
//!
//! - Mounts each occupied `(channel, anchor)` stack inside an `OverlayKind::Toast`
//!   portal layer (`blocks_tooltips() == false`, `blocks_sibling_wheel() == false`,
//!   non-focus-stealing, does not consume default `Esc`).
//! - Registers per-frame [`ExclusionZone`] bounds for every active notice stack and
//!   Top System Stack into the viewport [`crate::avoidance_session::AvoidanceSession`]
//!   so orthogonal HUDs (`TaskHud`, `ScaleOsd`, `DragFeedbackHud`, `TeachingTip`)
//!   avoid overlapping notices automatically.
//! - Automatically bridges `hovered || NoticeCopyState::has_selection() || !window_focused`
//!   into [`NoticeManager`] every frame so TTL countdowns freeze during inspection or
//!   unfocused states without manual wiring.
//! - Renders both `Active` and `Dismissing` entries so exit fade/slide animations stay
//!   alive until completion (`reduced_motion = true` snaps dismissals in `0ms`).
//! - Mounts a calm Fluent 2 `"N more"` overflow summary bar (`SurfaceChrome::overlay`,
//!   `8.0dp` radius, zero `BadgeDesc`, zero `999.0` pill radius) whenever
//!   `hidden_count > 0`, opening a [`StandardModal::drawer_right`] Notification History
//!   drawer backed by [`unbound_widgets::notice::NotificationHistoryStore`].
//! - Bridges optional `suppression_key` ("Don't show again") controls directly into
//!   [`PromptDecisionRegistry`] / [`PromptDecisionStore`].

use core::time::Duration;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::FluentIcon;
use unbound_input::{CursorKind, HitLayer, HitRegion};
use unbound_math::{Rect, RectAnchor, Vec2};
use unbound_theme::Token;
use unbound_widgets::avoidance::ExclusionZone;
use unbound_widgets::notice::{
    DEFAULT_NOTICE_EXIT_DURATION, NOTICE_BUTTON_FONT_SIZE, NOTICE_CONTROL_RADIUS,
    NOTICE_DETAILS_DEFAULT_LABEL, NOTICE_ICON_SIZE, NOTICE_MORE_ROW_HEIGHT, NOTICE_RADIUS,
    NOTICE_STACK_GAP, NOTICE_VIEWPORT_MARGIN, NoticeActionEmphasis, NoticeAnchor, NoticeChannel,
    NoticeCustomSlot, NoticeEntry, NoticeGlyphSet, NoticeLifecycle, NoticeManager,
    NoticeRenderOptions, NoticeSeverity, NoticeStackLayout, NoticeVariant, NoticeWidgetState,
    NotificationHistoryEntry, NotificationHistoryFilter, NotificationHistoryStore,
    attach_notice_selection_highlights, emit_notice_with_layout, layout_notice_card,
    layout_notice_card_with, measure_notice_size, notice_entry_selectable_lines,
    notice_expand_label, notice_max_body_scroll,
};
use unbound_widgets::overlay::OverlayEntry;
use unbound_widgets::primitive::{glyphs as emit_glyphs, surface};
use unbound_widgets::shell::IconButtonDesc;
use unbound_widgets::{
    AlignX, AlignY, BuiltinWidgetLabels, ButtonDesc, ButtonVariant, ControlState, OverlaySurface,
    PointerPhase, SurfaceChrome, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput,
    WidgetReduceCtx, WidgetReduceOutcome,
};

use crate::dialogs::StandardModal;
use crate::prompt_decisions::{
    PromptDecisionError, PromptDecisionRegistry, PromptDecisionStore, PromptSuppressionScope,
};
use crate::{AnimationDemand, Edges, PendingWidget, ViewBuilder, WidgetSpec, mix_key};
use unbound_text::TextStyle;
use unbound_world::NodeId;

#[allow(dead_code)]
mod app_strings {
    include!(concat!(env!("OUT_DIR"), "/i18n_generated.rs"));
}

/// Default width of the right-docked Notification History drawer in logical pixels.
pub const NOTICE_HOST_DEFAULT_DRAWER_WIDTH: f32 = 380.0;

/// Default action identifier recorded in [`PromptDecisionStore`] when a user suppresses a notice.
pub const NOTICE_HOST_SUPPRESSION_ACTION_ID: &str = "suppress";

/// Height of the optional per-notice "Don't show again" footer row in logical pixels.
const NOTICE_SUPPRESS_ROW_HEIGHT: f32 = 24.0;
/// Gap between a notice card and its optional suppression footer row in logical pixels.
const NOTICE_SUPPRESS_ROW_GAP: f32 = 4.0;
/// Exit slide distance in logical pixels when `reduced_motion == false`.
const NOTICE_EXIT_SLIDE_DISTANCE: f32 = 16.0;
/// Shadow elevation for the overflow summary bar.
const NOTICE_SUMMARY_SHADOW: f32 = 14.0;
/// Width of the left filter rail inside the Notification History drawer in logical pixels.
const NOTICE_HISTORY_FILTER_RAIL_WIDTH: f32 = 104.0;
/// Font size for the non-shrinking `×N` merge count badge in logical pixels.
const NOTICE_MERGE_BADGE_FONT_SIZE: f32 = 11.5;
/// Height of the non-shrinking `×N` merge count badge in logical pixels.
const NOTICE_MERGE_BADGE_HEIGHT: f32 = 20.0;

/// Filter preset selectable in the left filter column of the Notification History drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NoticeHistoryFilterPreset {
    /// Show all archived notifications.
    #[default]
    All,
    /// Show only error-severity archived notifications.
    Error,
    /// Show only warning-severity archived notifications.
    Warning,
    /// Show only unread archived notifications.
    Unread,
}

impl NoticeHistoryFilterPreset {
    /// Ordered list of filter presets rendered in the drawer's left filter column.
    pub const ALL: [Self; 4] = [Self::All, Self::Error, Self::Warning, Self::Unread];

    /// Converts this preset into a [`NotificationHistoryFilter`] query predicate.
    #[must_use]
    pub fn to_history_filter(self) -> NotificationHistoryFilter {
        match self {
            Self::All => NotificationHistoryFilter::default(),
            Self::Error => NotificationHistoryFilter {
                severity: Some(NoticeSeverity::Error),
                ..NotificationHistoryFilter::default()
            },
            Self::Warning => NotificationHistoryFilter {
                severity: Some(NoticeSeverity::Warning),
                ..NotificationHistoryFilter::default()
            },
            Self::Unread => NotificationHistoryFilter {
                unread_only: true,
                ..NotificationHistoryFilter::default()
            },
        }
    }

    /// Counts how many entries in `store` currently match this filter preset.
    #[must_use]
    pub fn count_in(self, store: &NotificationHistoryStore) -> usize {
        match self {
            Self::All => store.len(),
            Self::Unread => store.unread_count(),
            Self::Error | Self::Warning => {
                let filter = self.to_history_filter();
                store.iter().filter(|entry| filter.matches(entry)).count()
            }
        }
    }
}

/// The six viewport anchors supported by [`ViewBuilder::notice_host`].
pub const SUPPORTED_NOTICE_ANCHORS: [NoticeAnchor; 6] = [
    RectAnchor::TopCenter,
    RectAnchor::BottomCenter,
    RectAnchor::TopLeft,
    RectAnchor::TopRight,
    RectAnchor::BottomLeft,
    RectAnchor::BottomRight,
];

/// Returns the deterministic overlay node key for a `(channel, anchor)` notice slot.
#[must_use]
pub const fn notice_host_slot_key(
    host_key: u64,
    channel: NoticeChannel,
    anchor: NoticeAnchor,
) -> u64 {
    let channel_tag: u64 = match channel {
        NoticeChannel::Transient => 1,
        NoticeChannel::SystemStack => 2,
        NoticeChannel::InlineInfoBar => 3,
        NoticeChannel::History => 4,
    };
    let anchor_tag: u64 = match anchor {
        RectAnchor::TopLeft => 1,
        RectAnchor::TopCenter => 2,
        RectAnchor::TopRight => 3,
        RectAnchor::CenterLeft => 4,
        RectAnchor::Center => 5,
        RectAnchor::CenterRight => 6,
        RectAnchor::BottomLeft => 7,
        RectAnchor::BottomCenter => 8,
        RectAnchor::BottomRight => 9,
    };
    mix_key(
        host_key,
        0x4E53_4C54_0000_0000 ^ (channel_tag << 8) ^ anchor_tag,
    )
}

/// Returns the deterministic widget node key for a rendered [`NoticeEntry`].
#[must_use]
pub const fn notice_host_item_key(host_key: u64, notice_id: u64) -> u64 {
    mix_key(host_key, 0x4E49_544D_0000_0000 ^ notice_id)
}

/// Returns the deterministic node key for the clickable `"N more"` overflow summary bar.
#[must_use]
pub const fn notice_host_summary_key(
    host_key: u64,
    channel: NoticeChannel,
    anchor: NoticeAnchor,
) -> u64 {
    mix_key(
        notice_host_slot_key(host_key, channel, anchor),
        0x4E53_554D_0000_0001,
    )
}

/// Returns the deterministic node key for a notice's `"Don't show again"` suppression control.
#[must_use]
pub const fn notice_host_suppress_key(host_key: u64, notice_id: u64) -> u64 {
    mix_key(host_key, 0x4E53_5550_0000_0000 ^ notice_id)
}

/// Returns the deterministic node key for a notice's custom content slot wrapper.
#[must_use]
pub const fn notice_host_custom_slot_key(host_key: u64, notice_id: u64) -> u64 {
    mix_key(host_key, 0x4E43_534C_0000_0000 ^ notice_id)
}

/// Returns the deterministic scrim key for the right-docked Notification History drawer.
#[must_use]
pub const fn notice_host_drawer_scrim_key(host_key: u64) -> u64 {
    mix_key(host_key, 0x4E48_4452_5343_0001)
}

/// Returns the deterministic card key for the right-docked Notification History drawer.
#[must_use]
pub const fn notice_host_drawer_key(host_key: u64) -> u64 {
    mix_key(host_key, 0x4E48_4452_4344_0002)
}

/// Returns the deterministic node key for the `"Mark all read"` button inside the history drawer.
#[must_use]
pub const fn notice_host_history_mark_all_key(host_key: u64) -> u64 {
    mix_key(host_key, 0x4E48_4D41_524B_0003)
}

/// Returns the deterministic node key for the `"Clear all"` button inside the history drawer.
#[must_use]
pub const fn notice_host_history_clear_key(host_key: u64) -> u64 {
    mix_key(host_key, 0x4E48_434C_4541_0004)
}

/// 返回通知历史抽屉头部 `FluentIcon::Close` 图标关闭按钮的确定性节点键。
#[must_use]
pub const fn notice_host_history_close_key(host_key: u64) -> u64 {
    mix_key(host_key, 0x4E48_434C_4F53_0005)
}

/// Returns the deterministic node key for a filter button in the history drawer's left rail.
#[must_use]
pub const fn notice_host_history_filter_key(
    host_key: u64,
    filter: NoticeHistoryFilterPreset,
) -> u64 {
    let tag: u64 = match filter {
        NoticeHistoryFilterPreset::All => 1,
        NoticeHistoryFilterPreset::Error => 2,
        NoticeHistoryFilterPreset::Warning => 3,
        NoticeHistoryFilterPreset::Unread => 4,
    };
    mix_key(host_key, 0x4E48_464C_5452_0000 ^ tag)
}

/// Returns the deterministic container key for an archived entry inside the history drawer.
#[must_use]
pub const fn notice_host_history_item_key(host_key: u64, history_id: u64) -> u64 {
    mix_key(host_key, 0x4E48_4954_0000_0000 ^ history_id)
}

/// Returns the deterministic node key for the non-shrinking `×N` merge badge on a history entry.
#[must_use]
pub const fn notice_host_history_item_badge_key(host_key: u64, history_id: u64) -> u64 {
    mix_key(host_key, 0x4E48_4244_4700_0000 ^ history_id)
}

/// Returns the deterministic `"Mark read"` button key for an archived history entry.
#[must_use]
pub const fn notice_host_history_item_read_key(host_key: u64, history_id: u64) -> u64 {
    mix_key(host_key, 0x4E48_5244_0000_0000 ^ history_id)
}

/// Returns the deterministic action button key for an archived history entry.
#[must_use]
pub const fn notice_host_history_item_action_key(
    host_key: u64,
    history_id: u64,
    action_index: usize,
) -> u64 {
    mix_key(
        notice_host_history_item_key(host_key, history_id),
        0x4E48_4143_0000_0000 ^ (action_index as u64),
    )
}

/// Returns the deterministic confirm-clear button key inside the history drawer.
#[must_use]
pub const fn notice_host_history_clear_confirm_key(host_key: u64) -> u64 {
    mix_key(host_key, 0x4E48_4343_4F4E_0006)
}

/// Returns the deterministic cancel-clear button key inside the history drawer.
#[must_use]
pub const fn notice_host_history_clear_cancel_key(host_key: u64) -> u64 {
    mix_key(host_key, 0x4E48_4343_414E_0007)
}

/// Returns the deterministic `"Undo clear"` button key inside the history drawer.
#[must_use]
pub const fn notice_host_history_clear_undo_key(host_key: u64) -> u64 {
    mix_key(host_key, 0x4E48_554E_444F_0008)
}

/// Returns the deterministic `"Remove"` button key for an archived history entry.
#[must_use]
pub const fn notice_host_history_item_remove_key(host_key: u64, history_id: u64) -> u64 {
    mix_key(host_key, 0x4E48_524D_0000_0000 ^ history_id)
}

/// Internal runtime state key stored in `ViewBuilder::widget_state`.
#[must_use]
const fn notice_host_runtime_key(host_key: u64) -> u64 {
    mix_key(host_key, 0x4E48_5254_5354_0009)
}

/// Declarative configuration for [`ViewBuilder::notice_host`] and [`ViewBuilder::notice_host_with`].
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeHostConfig {
    /// Vertical gap between stacked notice cards in logical pixels (default `8.0`).
    pub gap: f32,
    /// Viewport edge margin in logical pixels (default `16.0`).
    pub margin: f32,
    /// Whether active notice stacks and Top System Stacks register [`ExclusionZone`]s
    /// into [`crate::avoidance_session::AvoidanceSession`] every frame (default `true`).
    pub register_avoidance: bool,
    /// Optional additional clearance around registered avoidance exclusion zones.
    pub avoidance_gap: Option<f32>,
    /// Width of the right-docked Notification History drawer (default `380.0`).
    pub drawer_width: f32,
    /// Heading displayed at the top of the Notification History drawer.
    pub drawer_title: String,
    /// Label displayed on the optional `"Don't show again"` suppression button.
    pub suppress_label: String,
    /// Optional external override for whether the Notification History drawer is open.
    /// When `None`, the host manages drawer open/close state automatically across frames.
    pub history_drawer_open: Option<bool>,
    /// Exit animation duration used to interpolate opacity and slide displacement while
    /// entries are in [`NoticeLifecycle::Dismissing`].
    pub exit_duration: Duration,
}

impl Default for NoticeHostConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl NoticeHostConfig {
    /// Creates a default [`NoticeHostConfig`] with Fluent 2 spacing, automatic avoidance
    /// registration, and a 380dp right-docked history drawer.
    #[must_use]
    pub fn new() -> Self {
        Self {
            gap: NOTICE_STACK_GAP,
            margin: NOTICE_VIEWPORT_MARGIN,
            register_avoidance: false,
            avoidance_gap: None,
            drawer_width: NOTICE_HOST_DEFAULT_DRAWER_WIDTH,
            drawer_title: String::from("Notifications"),
            suppress_label: String::from("Don't show again"),
            history_drawer_open: None,
            exit_duration: DEFAULT_NOTICE_EXIT_DURATION,
        }
    }

    /// Sets the vertical spacing between stacked notices.
    #[must_use]
    pub const fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Sets the viewport edge margin.
    #[must_use]
    pub const fn with_margin(mut self, margin: f32) -> Self {
        self.margin = margin;
        self
    }

    /// Enables or disables per-frame [`ExclusionZone`] registration into `AvoidanceSession`.
    #[must_use]
    pub const fn with_avoidance(mut self, enabled: bool) -> Self {
        self.register_avoidance = enabled;
        self
    }

    /// Sets an explicit clearance gap on registered [`ExclusionZone`]s.
    #[must_use]
    pub const fn with_avoidance_gap(mut self, gap: f32) -> Self {
        self.avoidance_gap = Some(gap);
        self
    }

    /// Sets the width of the right-docked Notification History drawer.
    #[must_use]
    pub const fn with_drawer_width(mut self, width: f32) -> Self {
        self.drawer_width = width;
        self
    }

    /// Sets the title shown in the Notification History drawer header.
    #[must_use]
    pub fn with_drawer_title(mut self, title: impl Into<String>) -> Self {
        self.drawer_title = title.into();
        self
    }

    /// Sets the label shown on the per-notice suppression control.
    #[must_use]
    pub fn with_suppress_label(mut self, label: impl Into<String>) -> Self {
        self.suppress_label = label.into();
        self
    }

    /// Externally overrides whether the Notification History drawer is open.
    #[must_use]
    pub const fn with_history_drawer_open(mut self, open: bool) -> Self {
        self.history_drawer_open = Some(open);
        self
    }

    /// Sets the exit animation duration used to interpolate dismissing entries.
    #[must_use]
    pub const fn with_exit_duration(mut self, duration: Duration) -> Self {
        self.exit_duration = duration;
        self
    }
}

/// Snapshot of the automatic TTL pause inputs bridged into [`NoticeManager`] on a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoticePauseSnapshot {
    /// Whether the pointer is currently hovering over any active notice surface or control.
    pub hovered: bool,
    /// Whether any rendered notice currently holds an active text selection.
    pub selection_active: bool,
    /// Whether the host window currently has focus.
    pub window_focused: bool,
}

impl NoticePauseSnapshot {
    /// Returns `true` when notice TTL countdowns are paused (`hovered || selection_active || !window_focused`).
    #[must_use]
    pub const fn is_paused(&self) -> bool {
        self.hovered || self.selection_active || !self.window_focused
    }
}

/// Diagnostic report for a single mounted `(channel, anchor)` overlay slot.
#[derive(Clone, Debug, PartialEq)]
pub struct NoticeHostSlotReport {
    /// Channel rendered in this slot (`Transient` or `SystemStack`).
    pub channel: NoticeChannel,
    /// Viewport anchor of this slot.
    pub anchor: NoticeAnchor,
    /// Deterministic overlay key registered in [`crate::OverlayManager`].
    pub overlay_key: u64,
    /// Scene node ID of the mounted overlay layer.
    pub overlay_node: NodeId,
    /// Viewport-space union bounding box registered as an `ExclusionZone`.
    pub bounds: Rect,
    /// Deterministic widget keys of all rendered entries (both `Active` and `Dismissing`).
    pub item_keys: Vec<u64>,
    /// Deterministic widget key of the `"N more"` overflow summary bar, if mounted.
    pub summary_key: Option<u64>,
    /// Number of overflow notices hidden behind the slot's visibility cap.
    pub hidden_count: usize,
}

/// Events emitted by [`ViewBuilder::notice_host`] during a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeHostEvent {
    /// An action button on a floating notice was invoked.
    ActionInvoked {
        /// Identifier of the notice entry.
        notice_id: u64,
        /// Identifier of the invoked [`unbound_widgets::notice::NoticeAction`].
        action_id: String,
    },
    /// A floating notice was dismissed by the user.
    Dismissed {
        /// Identifier of the dismissed notice entry.
        notice_id: u64,
    },
    /// The user clicked the Details utility button on a floating notice.
    DetailsRequested {
        /// Identifier of the notice entry.
        notice_id: u64,
    },
    /// The user clicked `"Don't show again"` on a suppressible notice.
    Suppressed {
        /// Identifier of the notice entry.
        notice_id: u64,
        /// Suppression key recorded into [`PromptDecisionStore`].
        suppression_key: String,
    },
    /// The Notification History drawer opened or closed.
    HistoryDrawerChanged {
        /// New open state of the drawer.
        open: bool,
    },
    /// The active filter preset in the Notification History drawer changed.
    HistoryFilterChanged {
        /// Newly selected filter preset.
        filter: NoticeHistoryFilterPreset,
    },
    /// A single archived history entry was marked as read.
    HistoryMarkedRead {
        /// Identifier of the archived entry.
        notice_id: u64,
    },
    /// All archived history entries matching the active filter were marked as read.
    HistoryMarkedAllRead,
    /// All archived history entries matching the active filter were cleared.
    HistoryCleared,
    /// A cleared history snapshot was restored via Undo.
    HistoryClearUndone {
        /// Number of archived entries restored.
        restored_count: usize,
    },
    /// A single archived history entry was removed.
    HistoryItemRemoved {
        /// Identifier of the removed entry.
        notice_id: u64,
    },
    /// An action button on an archived history entry was invoked.
    HistoryActionInvoked {
        /// Identifier of the archived entry.
        notice_id: u64,
        /// Identifier of the invoked action.
        action_id: String,
    },
}

/// Output returned by [`ViewBuilder::notice_host`] and [`ViewBuilder::notice_host_with`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoticeHostOutput {
    /// Mounted overlay slots rendered on this frame.
    pub slots: Vec<NoticeHostSlotReport>,
    /// Interaction events drained and processed on this frame.
    pub events: Vec<NoticeHostEvent>,
    /// Pause state snapshot bridged into [`NoticeManager`].
    pub pause: NoticePauseSnapshot,
    /// Whether the right-docked Notification History drawer is currently open.
    pub history_drawer_open: bool,
    /// Active filter preset in the Notification History drawer.
    pub history_filter: NoticeHistoryFilterPreset,
    /// Scene node ID of the Notification History drawer when open.
    pub history_drawer_node: Option<NodeId>,
    /// Non-fatal errors returned by [`PromptDecisionStore::remember`] (e.g., `NeverSuppress`).
    pub suppression_errors: Vec<(String, PromptDecisionError)>,
}

/// Callback invoked with a notice id and action or suppression key.
pub type NoticeIdStrCallback<'a> = &'a mut dyn FnMut(u64, &str);

/// Custom renderer for declarative [`NoticeCustomSlot`] regions inside notice cards.
pub type NoticeCustomSlotRenderer<'a> =
    &'a mut dyn FnMut(&mut ViewBuilder<'_>, &NoticeEntry, &NoticeCustomSlot, Rect);

/// Optional callbacks and external bridges for [`ViewBuilder::notice_host_with`].
#[derive(Default)]
pub struct NoticeHostCallbacks<'a> {
    /// Optional [`PromptDecisionRegistry`] used to validate `suppression_key` scopes.
    pub prompt_registry: Option<&'a PromptDecisionRegistry>,
    /// Optional [`PromptDecisionStore`] that receives `"Don't show again"` suppressions.
    pub prompt_store: Option<&'a mut PromptDecisionStore>,
    /// Callback invoked when a notice action (floating or history) is triggered.
    pub on_action: Option<NoticeIdStrCallback<'a>>,
    /// Callback invoked when a notice is dismissed by the user.
    pub on_dismiss: Option<&'a mut dyn FnMut(u64)>,
    /// Callback invoked when a notice's Details button is clicked.
    pub on_details: Option<&'a mut dyn FnMut(u64)>,
    /// Callback invoked when a notice is suppressed via `"Don't show again"`.
    pub on_suppress: Option<NoticeIdStrCallback<'a>>,
    /// Callback invoked when the Notification History drawer opens or closes.
    pub on_history_drawer: Option<&'a mut dyn FnMut(bool)>,
    /// Custom renderer for declarative [`NoticeCustomSlot`] regions inside notice cards.
    pub custom_slot: Option<NoticeCustomSlotRenderer<'a>>,
}

impl<'a> NoticeHostCallbacks<'a> {
    /// Creates an empty callback bundle.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Connects a [`PromptDecisionRegistry`] and [`PromptDecisionStore`] for suppression persistence.
    #[must_use]
    pub fn with_prompt_decisions(
        mut self,
        registry: &'a PromptDecisionRegistry,
        store: &'a mut PromptDecisionStore,
    ) -> Self {
        self.prompt_registry = Some(registry);
        self.prompt_store = Some(store);
        self
    }

    /// Connects a [`PromptDecisionStore`] without an explicit registry (defaults to `Persistent` scope).
    #[must_use]
    pub fn with_prompt_store(mut self, store: &'a mut PromptDecisionStore) -> Self {
        self.prompt_store = Some(store);
        self
    }

    /// Registers an action callback.
    #[must_use]
    pub fn with_on_action(mut self, cb: &'a mut dyn FnMut(u64, &str)) -> Self {
        self.on_action = Some(cb);
        self
    }

    /// Registers a dismiss callback.
    #[must_use]
    pub fn with_on_dismiss(mut self, cb: &'a mut dyn FnMut(u64)) -> Self {
        self.on_dismiss = Some(cb);
        self
    }

    /// Registers a details callback.
    #[must_use]
    pub fn with_on_details(mut self, cb: &'a mut dyn FnMut(u64)) -> Self {
        self.on_details = Some(cb);
        self
    }

    /// Registers a suppression callback.
    #[must_use]
    pub fn with_on_suppress(mut self, cb: &'a mut dyn FnMut(u64, &str)) -> Self {
        self.on_suppress = Some(cb);
        self
    }

    /// Registers a history drawer open/close callback.
    #[must_use]
    pub fn with_on_history_drawer(mut self, cb: &'a mut dyn FnMut(bool)) -> Self {
        self.on_history_drawer = Some(cb);
        self
    }

    /// Registers a custom content slot renderer.
    #[must_use]
    pub fn with_custom_slot(
        mut self,
        cb: &'a mut dyn FnMut(&mut ViewBuilder<'_>, &NoticeEntry, &NoticeCustomSlot, Rect),
    ) -> Self {
        self.custom_slot = Some(cb);
        self
    }
}

/// Internal per-host runtime state persisted across frames inside `WidgetStateStore`.
#[derive(Clone, Debug, Default, PartialEq)]
struct NoticeHostRuntimeState {
    history_drawer_open: bool,
    prev_drawer_mounted: bool,
    history_filter: NoticeHistoryFilterPreset,
    clear_confirm_pending: bool,
    clear_undo_snapshot: Option<Vec<NotificationHistoryEntry>>,
}

/// Internal click-flag state shared by host-managed interactive pills/buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct NoticeHostClickState {
    clicked: bool,
}

/// Host wrapper around [`NoticeEntry`] that preserves [`NoticeWidgetState`] while applying
/// exit fade/slide interpolation for [`NoticeLifecycle::Dismissing`] entries.
#[derive(Clone, Debug)]
pub(crate) struct ManagedNoticeCardWidget {
    entry: NoticeEntry,
    opacity: f32,
    offset_y: f32,
}

impl ManagedNoticeCardWidget {
    pub(crate) fn entry(&self) -> &NoticeEntry {
        &self.entry
    }

    fn new(entry: NoticeEntry, exit_total_duration: Duration, motion_policy: MotionPolicy) -> Self {
        let (opacity, offset_y) = compute_exit_motion(&entry, exit_total_duration, motion_policy);
        Self {
            entry,
            opacity,
            offset_y,
        }
    }
}

impl UiWidget for ManagedNoticeCardWidget {
    type State = NoticeWidgetState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::OverlayHost;

    fn initial_state(&self) -> Self::State {
        NoticeWidgetState::new()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.entry.intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.entry.is_dismissing() {
            return WidgetReduceOutcome::ignored();
        }
        self.entry.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let layout =
            layout_notice_card_with(&self.entry, rect, state.expanded, |text, font_size| {
                let weight = if font_size >= 13.0 { 600 } else { 400 };
                text_ctx.measure_line(text, font_size, weight).x
            });
        let max_scroll = notice_max_body_scroll(&self.entry, &layout, state.expanded);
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
            notice_entry_selectable_lines(&self.entry, &layout, state.expanded, scroll);
        let has_title = !self.entry.display_title().is_empty();
        let mut glyph_set = NoticeGlyphSet::default();
        for (line_idx, line) in lines.iter().enumerate() {
            let text_slice = full_text.get(line.text_range.clone()).unwrap_or("");
            let shaped = if has_title && line_idx == 0 {
                text_ctx.shape_line_ellipsized(
                    text_slice,
                    line.rect,
                    line.font_size,
                    line.weight,
                    AlignX::Left,
                    AlignY::Middle,
                )
            } else {
                text_ctx.shape_line(
                    text_slice,
                    line.rect,
                    line.font_size,
                    line.weight,
                    AlignX::Left,
                    AlignY::Middle,
                )
            };
            if has_title && line_idx == 0 {
                glyph_set.title_glyphs.extend(shaped);
            } else {
                glyph_set.body_glyphs.extend(shaped);
            }
        }

        for action_layout in &layout.actions {
            if let Some(action) = self.entry.actions.get(action_layout.index)
                && !action.label.is_empty()
            {
                let text_rect = if action.icon.is_some() {
                    let inset = NOTICE_ICON_SIZE + 12.0;
                    Rect::new(
                        action_layout.rect.origin.x + inset,
                        action_layout.rect.origin.y,
                        (action_layout.rect.width() - inset - 8.0).max(1.0),
                        action_layout.rect.height(),
                    )
                } else {
                    action_layout.rect
                };
                let shaped = text_ctx.shape_line_ellipsized(
                    &action.label,
                    text_rect,
                    NOTICE_BUTTON_FONT_SIZE,
                    500,
                    AlignX::Center,
                    AlignY::Middle,
                );
                if action_layout.emphasis == NoticeActionEmphasis::Primary {
                    glyph_set.primary_button_glyphs.extend(shaped);
                } else {
                    glyph_set.button_glyphs.extend(shaped);
                }
            }
        }
        if let Some(details_r) = layout.details_rect {
            glyph_set
                .button_glyphs
                .extend(text_ctx.shape_line_ellipsized(
                    NOTICE_DETAILS_DEFAULT_LABEL,
                    details_r,
                    NOTICE_BUTTON_FONT_SIZE,
                    500,
                    AlignX::Center,
                    AlignY::Middle,
                ));
        }
        if let Some(expand_r) = layout.expand_rect {
            glyph_set
                .button_glyphs
                .extend(text_ctx.shape_line_ellipsized(
                    notice_expand_label(state.expanded),
                    expand_r,
                    NOTICE_BUTTON_FONT_SIZE,
                    500,
                    AlignX::Center,
                    AlignY::Middle,
                ));
        }

        let controls = state.control_states(control, self.entry.actions.len());
        let options = NoticeRenderOptions {
            opacity: self.opacity,
            offset_y: self.offset_y,
            expanded: state.expanded,
            body_scroll_y: scroll,
            copied: state.copy_state.is_copied(),
            show_accent_bar: !matches!(self.entry.variant, NoticeVariant::CompactPill),
            surface_override: None,
        };
        let body_view = layout.body_rect;
        let mut out =
            emit_notice_with_layout(node, &self.entry, layout, &glyph_set, controls, options)
                .output;
        out.focusable = !control.disabled && !self.entry.is_dismissing();
        if self.entry.copyable {
            let shifted_lines: Vec<unbound_widgets::selectable_text::SelectableTextLine> = lines
                .into_iter()
                .enumerate()
                .filter_map(|(line_idx, mut line)| {
                    if !(has_title && line_idx == 0) {
                        if body_view.height() <= 0.0 {
                            return None;
                        }
                        line.rect.origin.y -= scroll;
                        if line.rect.max().y <= body_view.origin.y
                            || line.rect.origin.y >= body_view.max().y
                        {
                            return None;
                        }
                    }
                    line.rect.origin.y += self.offset_y;
                    Some(line)
                })
                .collect();
            attach_notice_selection_highlights(
                node,
                &mut out,
                &full_text,
                &shifted_lines,
                state.copy_state.selection(),
                self.opacity,
                text_ctx,
            );
        }
        out
    }
}

/// Calm Fluent 2 clickable `"N more"` overflow summary bar rendered via `SurfaceChrome::overlay`.
///
/// Uses `8.0dp` (`NOTICE_RADIUS`) corner radius and `1px Token::CARD_BORDER`, with zero `BadgeDesc`
/// and zero `999.0` pill radius.
#[derive(Clone, Debug)]
struct NoticeOverflowBarWidget {
    label: String,
}

impl NoticeOverflowBarWidget {
    fn new(hidden_count: usize) -> Self {
        let label = if hidden_count == 1 {
            String::from("1 more notification")
        } else {
            format!("{hidden_count} more notifications")
        };
        Self { label }
    }
}

impl UiWidget for NoticeOverflowBarWidget {
    type State = NoticeHostClickState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn initial_state(&self) -> Self::State {
        NoticeHostClickState::default()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let measured = text_ctx.measure_line(&self.label, NOTICE_BUTTON_FONT_SIZE, 500);
        Vec2::new((measured.x + 28.0).max(160.0), NOTICE_MORE_ROW_HEIGHT)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if let WidgetInputEvent::PointerDown { pos, .. } = event
            && rect.contains_point(*pos)
        {
            state.clicked = true;
            return WidgetReduceOutcome::absorbed();
        }
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut overlay = OverlaySurface::toast(node, rect)
            .with_clip_to_bounds(false)
            .with_surface_chrome(
                SurfaceChrome::overlay(rect, 0)
                    .with_node(node)
                    .with_radius(NOTICE_RADIUS)
                    .with_border_token(Token::CARD_BORDER)
                    .with_border_width(1.0)
                    .with_shadow(NOTICE_SUMMARY_SHADOW),
            );

        if matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed) {
            let tint = if control.phase == PointerPhase::Pressed {
                Token::PRESSED
            } else {
                Token::CONTROL_HOVER
            };
            overlay
                .primitives
                .push(surface(rect, NOTICE_RADIUS, tint, 1));
        }

        let shaped = text_ctx.shape_line_ellipsized(
            &self.label,
            rect,
            NOTICE_BUTTON_FONT_SIZE,
            500,
            AlignX::Center,
            AlignY::Middle,
        );
        if !shaped.is_empty() {
            emit_glyphs(
                &shaped,
                Token::TEXT_PRIMARY,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
        }

        overlay.hits.push(
            HitRegion::new(node, HitLayer::GlobalNotice, 1, rect).with_cursor(CursorKind::Pointer),
        );

        let mut out = WidgetOutput {
            a11y: Some(A11yNode::new(Role::Button, self.label.clone(), rect).clickable()),
            focusable: !control.disabled,
            ..Default::default()
        };
        out.overlays.push(overlay);
        out
    }
}

/// 紧凑 Fluent 2 悬浮宿主操作按钮（用于 `"Don't show again"` 抑制行）。
#[derive(Clone, Debug)]
struct NoticeHostActionButtonWidget {
    label: String,
    min_width: f32,
    height: f32,
    opacity: f32,
    offset_y: f32,
    dismissing: bool,
}

impl NoticeHostActionButtonWidget {
    fn floating_subtle(
        label: impl Into<String>,
        height: f32,
        opacity: f32,
        offset_y: f32,
        dismissing: bool,
    ) -> Self {
        Self {
            label: label.into(),
            min_width: 64.0,
            height,
            opacity: opacity.clamp(0.0, 1.0),
            offset_y,
            dismissing,
        }
    }
}

impl UiWidget for NoticeHostActionButtonWidget {
    type State = NoticeHostClickState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn initial_state(&self) -> Self::State {
        NoticeHostClickState::default()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let measured = text_ctx.measure_line(&self.label, NOTICE_BUTTON_FONT_SIZE, 500);
        Vec2::new((measured.x + 20.0).max(self.min_width), self.height)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.dismissing {
            return WidgetReduceOutcome::ignored();
        }
        if let WidgetInputEvent::PointerDown { pos, .. } = event
            && rect.contains_point(*pos)
        {
            state.clicked = true;
            return WidgetReduceOutcome::absorbed();
        }
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let draw_rect = Rect::new(
            rect.origin.x,
            rect.origin.y + self.offset_y,
            rect.width(),
            rect.height(),
        );
        let opacity = self.opacity.clamp(0.0, 1.0);
        let shaped = text_ctx.shape_line_ellipsized(
            &self.label,
            draw_rect,
            NOTICE_BUTTON_FONT_SIZE,
            500,
            AlignX::Center,
            AlignY::Middle,
        );
        let mut overlay = OverlaySurface::toast(node, draw_rect)
            .with_clip_to_bounds(false)
            .with_surface_chrome(
                SurfaceChrome::overlay(draw_rect, 0)
                    .with_node(node)
                    .with_radius(NOTICE_CONTROL_RADIUS)
                    .with_border_token(Token::CARD_BORDER)
                    .with_border_width(1.0)
                    .with_shadow(8.0)
                    .with_opacity(opacity),
            );
        if !self.dismissing
            && matches!(control.phase, PointerPhase::Hovered | PointerPhase::Pressed)
        {
            let tint = if control.phase == PointerPhase::Pressed {
                Token::PRESSED
            } else {
                Token::CONTROL_HOVER
            };
            overlay
                .primitives
                .push(surface(draw_rect, NOTICE_CONTROL_RADIUS, tint, 1));
        }
        if !shaped.is_empty() {
            emit_glyphs(
                &shaped,
                Token::TEXT_SECONDARY,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
        }
        if opacity < 0.9999 {
            for primitive in &mut overlay.primitives {
                primitive.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), opacity);
            }
        }
        if !self.dismissing {
            overlay.hits.push(
                HitRegion::new(node, HitLayer::GlobalNotice, 1, draw_rect)
                    .with_cursor(CursorKind::Pointer),
            );
        }
        let mut out = WidgetOutput {
            a11y: if self.dismissing {
                None
            } else {
                Some(A11yNode::new(Role::Button, self.label.clone(), draw_rect).clickable())
            },
            focusable: !control.disabled && !self.dismissing,
            ..Default::default()
        };
        out.overlays.push(overlay);
        out
    }
}

/// Independent non-shrinking `×N` merge-count badge rendered beside a history item's title.
///
/// Uses `NOTICE_CONTROL_RADIUS` (`4.0dp`, zero `999.0` pill radius) and `Token::SURFACE_SUNKEN`
/// so long multilingual titles truncate inside the flexible title slot without clipping the count.
#[derive(Clone, Debug)]
struct NoticeMergeCountBadgeWidget {
    label: String,
    a11y_label: String,
}

impl NoticeMergeCountBadgeWidget {
    fn new(repeat_count: u32, a11y_label: String) -> Self {
        Self {
            label: format!("×{repeat_count}"),
            a11y_label,
        }
    }
}

impl UiWidget for NoticeMergeCountBadgeWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn initial_state(&self) -> Self::State {}

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let measured = text_ctx.measure_line(&self.label, NOTICE_MERGE_BADGE_FONT_SIZE, 600);
        Vec2::new((measured.x + 12.0).max(28.0), NOTICE_MERGE_BADGE_HEIGHT)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut out = WidgetOutput {
            a11y: Some(A11yNode::new(Role::Status, self.a11y_label.clone(), rect)),
            focusable: false,
            ..Default::default()
        };
        out.primitives.push(surface(
            rect,
            NOTICE_CONTROL_RADIUS,
            Token::SURFACE_SUNKEN,
            0,
        ));
        let shaped = text_ctx.shape_line(
            &self.label,
            rect,
            NOTICE_MERGE_BADGE_FONT_SIZE,
            600,
            AlignX::Center,
            AlignY::Middle,
        );
        if !shaped.is_empty() {
            emit_glyphs(
                &shaped,
                Token::TEXT_SECONDARY,
                1,
                &mut out.primitives,
                &mut out.payloads,
            );
        }
        out
    }
}

/// Fluent 2 drawer button delegating rendering to [`ButtonDesc`] while recording clicks
/// in [`NoticeHostClickState`] so `NoticeHost` can handle history actions internally.
#[derive(Clone, Debug)]
struct NoticeHostDrawerButtonWidget {
    label: String,
    variant: ButtonVariant,
}

impl NoticeHostDrawerButtonWidget {
    fn new(label: impl Into<String>, variant: ButtonVariant) -> Self {
        Self {
            label: label.into(),
            variant,
        }
    }

    fn secondary(label: impl Into<String>) -> Self {
        Self::new(label, ButtonVariant::Secondary)
    }

    fn subtle(label: impl Into<String>) -> Self {
        Self::new(label, ButtonVariant::Subtle)
    }
}

/// 通知历史抽屉头部标准 `28px` 透明底 `FluentIcon::Close` 图标关闭按钮。
///
/// 视觉渲染与无障碍标签委托给 [`IconButtonDesc`]，点击状态记录于 [`NoticeHostClickState`]
/// 供 `NoticeHost` 内部收口关闭历史抽屉。
#[derive(Clone, Debug)]
struct NoticeHostDrawerCloseButtonWidget {
    label: &'static str,
}

impl NoticeHostDrawerCloseButtonWidget {
    fn new(label: &'static str) -> Self {
        Self { label }
    }

    fn icon_desc(&self) -> IconButtonDesc {
        let mut desc = IconButtonDesc::new(FluentIcon::Close, self.label)
            .size(28.0)
            .radius(NOTICE_CONTROL_RADIUS);
        // 关闭按钮采用透明幽灵底，避免在抽屉头部留下实底补丁。
        desc.background = Token::NONE;
        desc
    }
}

impl UiWidget for NoticeHostDrawerCloseButtonWidget {
    type State = NoticeHostClickState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn initial_state(&self) -> Self::State {
        NoticeHostClickState::default()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.icon_desc().intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if let WidgetInputEvent::PointerDown { pos, .. } = event
            && rect.contains_point(*pos)
        {
            state.clicked = true;
            return WidgetReduceOutcome::absorbed();
        }
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        self.icon_desc()
            .emit_laid_out(node, rect, control, &(), text_ctx)
    }
}

impl UiWidget for NoticeHostDrawerButtonWidget {
    type State = NoticeHostClickState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn initial_state(&self) -> Self::State {
        NoticeHostClickState::default()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        ButtonDesc::label(self.label.clone())
            .variant(self.variant)
            .intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if let WidgetInputEvent::PointerDown { pos, .. } = event
            && rect.contains_point(*pos)
        {
            state.clicked = true;
            return WidgetReduceOutcome::absorbed();
        }
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let desc = ButtonDesc::label(self.label.clone()).variant(self.variant);
        desc.emit_laid_out(
            node,
            rect,
            control,
            &unbound_widgets::SpinnerState::default(),
            text_ctx,
        )
    }
}

/// 判定当前 ADR-0123 `MotionPolicy` 下通知退场是否应直接 `0ms` 瞬切。
#[must_use]
const fn notice_exit_snaps(motion_policy: MotionPolicy) -> bool {
    !motion_policy.enabled
        || (motion_policy.should_snap_for(MotionCategory::Movement, false)
            && motion_policy.should_snap_for(MotionCategory::SurfaceFade, false))
}

/// 计算通知条目的退场透明度与垂直滑移偏移量（消费条目实际起始退场时长与 ADR-0123 五分类动效策略）。
#[must_use]
fn compute_exit_motion(
    entry: &NoticeEntry,
    exit_total_duration: Duration,
    motion_policy: MotionPolicy,
) -> (f32, f32) {
    if entry.lifecycle != NoticeLifecycle::Dismissing {
        return (1.0, 0.0);
    }
    let snap_move = motion_policy.should_snap_for(MotionCategory::Movement, false);
    let snap_fade = motion_policy.should_snap_for(MotionCategory::SurfaceFade, false);
    if !motion_policy.enabled || (snap_move && snap_fade) || exit_total_duration.is_zero() {
        return (0.0, 0.0);
    }
    let remaining_secs = entry.exit_remaining.as_secs_f32();
    let total_secs = exit_total_duration.as_secs_f32().max(f32::EPSILON);
    let progress = (remaining_secs / total_secs).clamp(0.0, 1.0);
    let opacity = if snap_fade { 1.0 } else { progress };
    let offset_y = if snap_move {
        0.0
    } else {
        let slide_sign = match entry.anchor {
            RectAnchor::TopLeft | RectAnchor::TopCenter | RectAnchor::TopRight => -1.0,
            _ => 1.0,
        };
        (1.0 - progress) * NOTICE_EXIT_SLIDE_DISTANCE * slide_sign
    };
    (opacity, offset_y)
}

/// Returns whether `anchor` is one of the 6 supported viewport notice anchors.
#[must_use]
const fn is_supported_anchor(anchor: NoticeAnchor) -> bool {
    matches!(
        anchor,
        RectAnchor::TopCenter
            | RectAnchor::BottomCenter
            | RectAnchor::TopLeft
            | RectAnchor::TopRight
            | RectAnchor::BottomLeft
            | RectAnchor::BottomRight
    )
}

/// Deterministic ordering key for `(channel, anchor)` slots (`SystemStack` before `Transient`).
#[must_use]
const fn slot_sort_rank(slot: (NoticeChannel, NoticeAnchor)) -> (u8, u8) {
    let channel_rank = match slot.0 {
        NoticeChannel::SystemStack => 0,
        NoticeChannel::Transient => 1,
        NoticeChannel::InlineInfoBar => 2,
        NoticeChannel::History => 3,
    };
    let anchor_rank = match slot.1 {
        RectAnchor::TopCenter => 0,
        RectAnchor::TopLeft => 1,
        RectAnchor::TopRight => 2,
        RectAnchor::BottomCenter => 3,
        RectAnchor::BottomLeft => 4,
        RectAnchor::BottomRight => 5,
        RectAnchor::CenterLeft => 6,
        RectAnchor::Center => 7,
        RectAnchor::CenterRight => 8,
    };
    (channel_rank, anchor_rank)
}

/// Returns the anchor index in `0..6` for tracking per-anchor stacked channel offsets.
#[must_use]
const fn anchor_slot_index(anchor: NoticeAnchor) -> Option<usize> {
    match anchor {
        RectAnchor::TopCenter => Some(0),
        RectAnchor::BottomCenter => Some(1),
        RectAnchor::TopLeft => Some(2),
        RectAnchor::TopRight => Some(3),
        RectAnchor::BottomLeft => Some(4),
        RectAnchor::BottomRight => Some(5),
        _ => None,
    }
}

/// Computes the union bounding box of a non-empty slice of rectangles.
#[must_use]
fn union_rects(rects: &[Rect]) -> Option<Rect> {
    let first = *rects.first()?;
    let mut min_x = first.origin.x;
    let mut min_y = first.origin.y;
    let mut max_x = first.max().x;
    let mut max_y = first.max().y;
    for rect in &rects[1..] {
        min_x = min_x.min(rect.origin.x);
        min_y = min_y.min(rect.origin.y);
        max_x = max_x.max(rect.max().x);
        max_y = max_y.max(rect.max().y);
    }
    Some(Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(1.0),
        (max_y - min_y).max(1.0),
    ))
}

/// Helper to build a [`TextStyle`] with explicit size and weight.
#[must_use]
fn notice_text_style(size: f32, weight: u16) -> TextStyle {
    let mut style = TextStyle::sized(size);
    style.weight = weight;
    style
}

impl ViewBuilder<'_> {
    /// Opens the right-docked Notification History drawer for the specified `host_key`.
    pub fn open_notice_history_drawer(&mut self, host_key: u64) {
        let rt_key = self.scoped_key(notice_host_runtime_key(host_key));
        let mut store = self.widget_state.borrow_mut();
        let mut state = store
            .get::<NoticeHostRuntimeState>(rt_key)
            .cloned()
            .unwrap_or_default();
        state.history_drawer_open = true;
        store.insert_state(rt_key, state);
    }

    /// Closes the right-docked Notification History drawer for the specified `host_key`.
    pub fn close_notice_history_drawer(&mut self, host_key: u64) {
        let rt_key = self.scoped_key(notice_host_runtime_key(host_key));
        let mut store = self.widget_state.borrow_mut();
        let mut state = store
            .get::<NoticeHostRuntimeState>(rt_key)
            .cloned()
            .unwrap_or_default();
        state.history_drawer_open = false;
        state.clear_confirm_pending = false;
        store.insert_state(rt_key, state);
    }

    /// Returns whether the Notification History drawer for `host_key` is currently open.
    #[must_use]
    pub fn is_notice_history_drawer_open(&self, host_key: u64) -> bool {
        let rt_key = self.scoped_key(notice_host_runtime_key(host_key));
        self.widget_state
            .borrow()
            .get::<NoticeHostRuntimeState>(rt_key)
            .is_some_and(|s| s.history_drawer_open)
    }

    /// Declarative managed notice host rendering all active and dismissing floating notices
    /// across the six supported [`NoticeAnchor`] viewport slots.
    #[track_caller]
    pub fn notice_host(
        &mut self,
        key: u64,
        manager: &mut NoticeManager,
        config: NoticeHostConfig,
    ) -> NoticeHostOutput {
        self.notice_host_with(key, manager, config, NoticeHostCallbacks::default())
    }

    /// Declarative managed notice host with optional callbacks, [`PromptDecisionStore`]
    /// suppression bridge, and custom content slot renderer.
    #[track_caller]
    pub fn notice_host_with(
        &mut self,
        key: u64,
        manager: &mut NoticeManager,
        config: NoticeHostConfig,
        mut callbacks: NoticeHostCallbacks<'_>,
    ) -> NoticeHostOutput {
        let mut output = NoticeHostOutput::default();

        let motion_policy = self.ctx.motion_policy;
        let snap_exit = notice_exit_snaps(motion_policy);
        let window_focused = self.ctx.window_focused;
        manager.set_reduced_motion(snap_exit);
        manager.set_window_focused(window_focused);

        let rt_key = self.scoped_key(notice_host_runtime_key(key));
        let mut rt_state = self
            .widget_state
            .borrow()
            .get::<NoticeHostRuntimeState>(rt_key)
            .cloned()
            .unwrap_or_default();

        let drawer_scrim_key = notice_host_drawer_scrim_key(key);
        let scoped_drawer_scrim = self.scoped_key(drawer_scrim_key);
        if let Some(forced_open) = config.history_drawer_open {
            rt_state.history_drawer_open = forced_open;
        } else if rt_state.prev_drawer_mounted && self.overlays.is_dismissed(scoped_drawer_scrim) {
            rt_state.history_drawer_open = false;
            rt_state.clear_confirm_pending = false;
            output
                .events
                .push(NoticeHostEvent::HistoryDrawerChanged { open: false });
            if let Some(cb) = callbacks.on_history_drawer.as_deref_mut() {
                cb(false);
            }
        }

        // 1. Drain pending per-notice widget interactions (dismiss, actions, details, suppress).
        let entry_snapshots: Vec<_> = manager
            .entries()
            .iter()
            .filter(|e| !e.is_dismissing())
            .map(|e| {
                let actions: Vec<_> = e
                    .actions
                    .iter()
                    .map(|a| (a.id.clone(), a.dismiss_on_invoke))
                    .collect();
                (e.id, e.suppression_key.clone(), actions)
            })
            .collect();

        for (notice_id, suppression_key, actions) in entry_snapshots {
            let scoped_item = self.scoped_key(notice_host_item_key(key, notice_id));
            let (dismiss_req, details_req, action_id) = {
                let mut store = self.widget_state.borrow_mut();
                if let Some(ws) = store.get_mut::<NoticeWidgetState>(scoped_item) {
                    (
                        ws.take_dismiss_requested(),
                        ws.take_details_requested(),
                        ws.take_pending_action_id(),
                    )
                } else {
                    (false, false, None)
                }
            };

            if dismiss_req {
                let _ = manager.dismiss(notice_id);
                output.events.push(NoticeHostEvent::Dismissed { notice_id });
                if let Some(cb) = callbacks.on_dismiss.as_deref_mut() {
                    cb(notice_id);
                }
            }
            if details_req {
                output
                    .events
                    .push(NoticeHostEvent::DetailsRequested { notice_id });
                if let Some(cb) = callbacks.on_details.as_deref_mut() {
                    cb(notice_id);
                }
            }
            if let Some(invoked_action_id) = action_id {
                let should_dismiss = actions
                    .iter()
                    .find(|(id, _)| id == &invoked_action_id)
                    .is_some_and(|(_, dismiss)| *dismiss);
                if should_dismiss {
                    let _ = manager.dismiss(notice_id);
                }
                if let Some(cb) = callbacks.on_action.as_deref_mut() {
                    cb(notice_id, &invoked_action_id);
                }
                output.events.push(NoticeHostEvent::ActionInvoked {
                    notice_id,
                    action_id: invoked_action_id,
                });
            }

            if let Some(supp_key) = suppression_key {
                let scoped_suppress = self.scoped_key(notice_host_suppress_key(key, notice_id));
                let suppress_clicked = self.take_notice_host_click(scoped_suppress);
                if suppress_clicked {
                    if let Some(store) = callbacks.prompt_store.as_deref_mut() {
                        let res = if let Some(registry) = callbacks.prompt_registry {
                            store.remember(registry, &supp_key, NOTICE_HOST_SUPPRESSION_ACTION_ID)
                        } else {
                            store.remember_with_scope(
                                supp_key.clone(),
                                NOTICE_HOST_SUPPRESSION_ACTION_ID,
                                PromptSuppressionScope::Persistent,
                            )
                        };
                        if let Err(err) = res {
                            output.suppression_errors.push((supp_key.clone(), err));
                        }
                    }
                    let _ = manager.dismiss_by_suppression_key(&supp_key);
                    if let Some(cb) = callbacks.on_suppress.as_deref_mut() {
                        cb(notice_id, &supp_key);
                    }
                    output.events.push(NoticeHostEvent::Suppressed {
                        notice_id,
                        suppression_key: supp_key,
                    });
                }
            }
        }

        // 2. Drain overflow summary bar clicks to open the right-docked history drawer.
        let occupied_for_clicks = manager.occupied_slots();
        for &(channel, anchor) in &occupied_for_clicks {
            if !matches!(
                channel,
                NoticeChannel::Transient | NoticeChannel::SystemStack
            ) || !is_supported_anchor(anchor)
            {
                continue;
            }
            let summary_key = notice_host_summary_key(key, channel, anchor);
            let scoped_summary = self.scoped_key(summary_key);
            if self.take_notice_host_click(scoped_summary) && !rt_state.history_drawer_open {
                rt_state.history_drawer_open = true;
                output
                    .events
                    .push(NoticeHostEvent::HistoryDrawerChanged { open: true });
                if let Some(cb) = callbacks.on_history_drawer.as_deref_mut() {
                    cb(true);
                }
            }
        }

        // 3. Drain history drawer interactions from the previous frame.
        if rt_state.prev_drawer_mounted {
            for preset in NoticeHistoryFilterPreset::ALL {
                let filter_scoped = self.scoped_key(notice_host_history_filter_key(key, preset));
                if self.take_notice_host_click(filter_scoped) && rt_state.history_filter != preset {
                    rt_state.history_filter = preset;
                    rt_state.clear_confirm_pending = false;
                    output
                        .events
                        .push(NoticeHostEvent::HistoryFilterChanged { filter: preset });
                }
            }

            let active_filter = rt_state.history_filter.to_history_filter();

            let mark_all_scoped = self.scoped_key(notice_host_history_mark_all_key(key));
            if self.take_notice_host_click(mark_all_scoped) {
                if rt_state.history_filter == NoticeHistoryFilterPreset::All {
                    manager.history_mut().mark_all_read();
                } else {
                    let matching_ids: Vec<u64> = manager
                        .history()
                        .query(&active_filter)
                        .into_iter()
                        .filter(|entry| !entry.read)
                        .map(|entry| entry.id)
                        .collect();
                    for id in matching_ids {
                        let _ = manager.history_mut().mark_read(id);
                    }
                }
                output.events.push(NoticeHostEvent::HistoryMarkedAllRead);
            }

            let clear_scoped = self.scoped_key(notice_host_history_clear_key(key));
            if self.take_notice_host_click(clear_scoped)
                && !manager.history().query(&active_filter).is_empty()
            {
                rt_state.clear_confirm_pending = true;
            }

            let clear_cancel_scoped = self.scoped_key(notice_host_history_clear_cancel_key(key));
            if self.take_notice_host_click(clear_cancel_scoped) {
                rt_state.clear_confirm_pending = false;
            }

            let clear_confirm_scoped = self.scoped_key(notice_host_history_clear_confirm_key(key));
            if self.take_notice_host_click(clear_confirm_scoped) {
                rt_state.clear_confirm_pending = false;
                let snapshot: Vec<NotificationHistoryEntry> =
                    if rt_state.history_filter == NoticeHistoryFilterPreset::All {
                        let all: Vec<_> = manager.history().iter().cloned().collect();
                        if !all.is_empty() {
                            manager.history_mut().clear();
                        }
                        all
                    } else {
                        let matched: Vec<_> = manager
                            .history()
                            .iter()
                            .filter(|entry| active_filter.matches(entry))
                            .cloned()
                            .collect();
                        for entry in &matched {
                            let _ = manager.history_mut().remove(entry.id);
                        }
                        matched
                    };
                if !snapshot.is_empty() {
                    rt_state.clear_undo_snapshot = Some(snapshot);
                    output.events.push(NoticeHostEvent::HistoryCleared);
                }
            }

            let clear_undo_scoped = self.scoped_key(notice_host_history_clear_undo_key(key));
            if self.take_notice_host_click(clear_undo_scoped)
                && let Some(snapshot) = rt_state.clear_undo_snapshot.take()
            {
                let restored_count = snapshot.len();
                for entry in snapshot {
                    let _ = manager.history_mut().push(entry);
                }
                output
                    .events
                    .push(NoticeHostEvent::HistoryClearUndone { restored_count });
            }

            let close_scoped = self.scoped_key(notice_host_history_close_key(key));
            if self.take_notice_host_click(close_scoped) && rt_state.history_drawer_open {
                rt_state.history_drawer_open = false;
                rt_state.clear_confirm_pending = false;
                output
                    .events
                    .push(NoticeHostEvent::HistoryDrawerChanged { open: false });
                if let Some(cb) = callbacks.on_history_drawer.as_deref_mut() {
                    cb(false);
                }
            }

            let history_snapshots: Vec<(u64, Vec<String>)> = manager
                .history()
                .entries_newest_first()
                .into_iter()
                .map(|entry| {
                    (
                        entry.id,
                        entry.actions.iter().map(|a| a.id.clone()).collect(),
                    )
                })
                .collect();

            for (history_id, action_ids) in history_snapshots {
                let read_scoped =
                    self.scoped_key(notice_host_history_item_read_key(key, history_id));
                if self.take_notice_host_click(read_scoped) {
                    let _ = manager.history_mut().mark_read(history_id);
                    output.events.push(NoticeHostEvent::HistoryMarkedRead {
                        notice_id: history_id,
                    });
                }
                let remove_scoped =
                    self.scoped_key(notice_host_history_item_remove_key(key, history_id));
                if self.take_notice_host_click(remove_scoped)
                    && manager.history_mut().remove(history_id)
                {
                    output.events.push(NoticeHostEvent::HistoryItemRemoved {
                        notice_id: history_id,
                    });
                    continue;
                }
                for (action_idx, action_id) in action_ids.into_iter().enumerate() {
                    let action_scoped = self.scoped_key(notice_host_history_item_action_key(
                        key, history_id, action_idx,
                    ));
                    if self.take_notice_host_click(action_scoped) {
                        if let Some(cb) = callbacks.on_action.as_deref_mut() {
                            cb(history_id, &action_id);
                        }
                        output.events.push(NoticeHostEvent::HistoryActionInvoked {
                            notice_id: history_id,
                            action_id,
                        });
                    }
                }
            }
        }

        // 4. Collect occupied floating slots in deterministic order.
        let mut slots: Vec<(NoticeChannel, NoticeAnchor)> = manager
            .occupied_slots()
            .into_iter()
            .filter(|&(channel, anchor)| {
                matches!(
                    channel,
                    NoticeChannel::Transient | NoticeChannel::SystemStack
                ) && is_supported_anchor(anchor)
            })
            .collect();
        slots.sort_by_key(|&slot| slot_sort_rank(slot));

        // 5. Auto-bridge hovered || NoticeCopyState::has_selection() || !window_focused.
        let mut any_hovered = false;
        let mut any_selection = false;
        let mut any_animating = false;

        for &(channel, anchor) in &slots {
            let slot_key = notice_host_slot_key(key, channel, anchor);
            let scoped_slot = self.scoped_key(slot_key);
            if self.ctx.is_hovered(scoped_slot) {
                any_hovered = true;
            }
            let summary_key = notice_host_summary_key(key, channel, anchor);
            if self.ctx.is_hovered(self.scoped_key(summary_key)) {
                any_hovered = true;
            }

            let entries = manager.render_entries(channel, anchor);
            for entry in entries {
                if entry.is_dismissing() {
                    any_animating = true;
                    continue;
                }
                let item_key = notice_host_item_key(key, entry.id);
                let scoped_item = self.scoped_key(item_key);
                if self.ctx.is_hovered(scoped_item) {
                    any_hovered = true;
                }
                if entry.is_suppressible()
                    && self
                        .ctx
                        .is_hovered(self.scoped_key(notice_host_suppress_key(key, entry.id)))
                {
                    any_hovered = true;
                }
                let store = self.widget_state.borrow();
                if let Some(ws) = store.get::<NoticeWidgetState>(scoped_item) {
                    if ws.hovered_target.is_some() {
                        any_hovered = true;
                    }
                    if ws.copy_state.has_selection() {
                        any_selection = true;
                    }
                }
            }
        }

        manager.set_hovered(any_hovered);
        manager.set_selection_active(any_selection);
        manager.set_window_focused(window_focused);
        output.pause = NoticePauseSnapshot {
            hovered: any_hovered,
            selection_active: any_selection,
            window_focused,
        };

        if any_animating {
            self.request_animation_demand(AnimationDemand::Continuous);
        }

        // 6. Render each occupied `(channel, anchor)` slot as an `OverlayKind::Toast` layer
        //    and register its bounds into `AvoidanceSession`.
        let viewport = self.viewport_rect();
        let mut anchor_extra_offset = [0.0_f32; 6];

        for (channel, anchor) in slots {
            let render_entries: Vec<NoticeEntry> = manager
                .render_entries(channel, anchor)
                .into_iter()
                .cloned()
                .collect();
            let hidden_count = manager.hidden_count_for(channel, anchor);
            if render_entries.is_empty() && hidden_count == 0 {
                continue;
            }

            let mut item_sizes = Vec::with_capacity(render_entries.len());
            let mut card_heights = Vec::with_capacity(render_entries.len());
            let mut expanded_flags = Vec::with_capacity(render_entries.len());

            for entry in &render_entries {
                let scoped_item = self.scoped_key(notice_host_item_key(key, entry.id));
                let expanded = self
                    .widget_state
                    .borrow()
                    .get::<NoticeWidgetState>(scoped_item)
                    .is_some_and(|s| s.expanded);
                let card_size = measure_notice_size(entry, viewport, expanded);
                let total_h = if entry.is_suppressible() {
                    card_size.y + NOTICE_SUPPRESS_ROW_GAP + NOTICE_SUPPRESS_ROW_HEIGHT
                } else {
                    card_size.y
                };
                item_sizes.push(Vec2::new(card_size.x, total_h));
                card_heights.push(card_size.y);
                expanded_flags.push(expanded);
            }

            let extra_margin = anchor_slot_index(anchor)
                .map(|idx| anchor_extra_offset[idx])
                .unwrap_or(0.0);
            let stack_layout = NoticeStackLayout::new(viewport, anchor)
                .with_gap(config.gap.max(0.0))
                .with_margin(config.margin.max(0.0) + extra_margin);
            let item_rects = stack_layout.slots_for_sizes(&item_sizes);

            let summary_rect = if hidden_count > 0 {
                let summary_w = item_rects.last().map_or(240.0, Rect::width).max(160.0);
                Some(stack_layout.summary_rect(&item_rects, summary_w))
            } else {
                None
            };

            let mut all_rects = item_rects.clone();
            if let Some(sr) = summary_rect {
                all_rects.push(sr);
            }
            let Some(stack_bounds) = union_rects(&all_rects) else {
                continue;
            };

            if let Some(idx) = anchor_slot_index(anchor) {
                anchor_extra_offset[idx] += stack_bounds.height() + config.gap.max(0.0);
            }

            if config.register_avoidance {
                let mut zone = ExclusionZone::new(stack_bounds);
                if let Some(gap) = config.avoidance_gap {
                    zone = zone.with_gap(gap);
                }
                self.register_avoidance_exclusion_zone(zone);
            }

            let slot_key = notice_host_slot_key(key, channel, anchor);
            let effective_slot_key = self.scoped_key(slot_key);
            let overlay_entry = OverlayEntry::toast(effective_slot_key, stack_bounds);

            let mut mounted_item_keys = Vec::with_capacity(render_entries.len());
            let summary_key_opt =
                summary_rect.map(|_| notice_host_summary_key(key, channel, anchor));
            let suppress_label = config.suppress_label.clone();
            let manager_exit_duration = manager.exit_duration();
            let fallback_exit_duration = if manager_exit_duration.is_zero() {
                config.exit_duration
            } else {
                manager_exit_duration
            };
            let entry_exit_durations: Vec<Duration> = render_entries
                .iter()
                .map(|entry| {
                    manager
                        .exit_total_duration(entry.id)
                        .unwrap_or(fallback_exit_duration)
                })
                .collect();

            let overlay_node = self.overlay_layer(slot_key, overlay_entry, |ov| {
                for ((((entry, rect), card_h), expanded), entry_exit_duration) in render_entries
                    .iter()
                    .zip(item_rects.iter().copied())
                    .zip(card_heights.iter().copied())
                    .zip(expanded_flags.iter().copied())
                    .zip(entry_exit_durations.iter().copied())
                {
                    let rel_x = (rect.origin.x - stack_bounds.origin.x).max(0.0);
                    let rel_y = (rect.origin.y - stack_bounds.origin.y).max(0.0);
                    let item_key = notice_host_item_key(key, entry.id);
                    mounted_item_keys.push(item_key);

                    let (opacity, offset_y) =
                        compute_exit_motion(entry, entry_exit_duration, motion_policy);

                    let card_layout_desc = RawNodeDesc::container().absolute().bounds(
                        rel_x,
                        rel_y,
                        rect.width().max(1.0),
                        card_h.max(1.0),
                    );
                    let widget = ManagedNoticeCardWidget::new(
                        entry.clone(),
                        entry_exit_duration,
                        motion_policy,
                    );
                    ov.add_with_layout(item_key, card_layout_desc, widget);

                    if let (Some(custom_slot), Some(render_slot)) = (
                        entry.custom_slot.as_ref(),
                        callbacks.custom_slot.as_deref_mut(),
                    ) {
                        let local_card_rect = Rect::new(rel_x, rel_y, rect.width(), card_h);
                        let card_layout = layout_notice_card(entry, local_card_rect, expanded);
                        if let Some(slot_rect) = card_layout.custom_slot_rect {
                            let slot_wrapper_key = notice_host_custom_slot_key(key, entry.id);
                            let mut wrapper_desc = RawNodeDesc::container()
                                .absolute()
                                .bounds(
                                    slot_rect.origin.x,
                                    slot_rect.origin.y + offset_y,
                                    slot_rect.width().max(1.0),
                                    slot_rect.height().max(1.0),
                                )
                                .opacity(opacity);
                            if entry.is_dismissing() {
                                wrapper_desc = wrapper_desc.flags(NodeFlags::POINTER_THROUGH);
                            }
                            let apply_slot_opacity = opacity < 0.9999;
                            ov.container(slot_wrapper_key, wrapper_desc, |slot_ui| {
                                let scope_node = slot_ui.parent;
                                let scope_z_base = slot_ui.z_base;
                                if apply_slot_opacity {
                                    slot_ui.pending.push(PendingWidget {
                                        key: 0,
                                        node: scope_node,
                                        spec: WidgetSpec::OpacityScopeBegin { opacity },
                                        z_base: scope_z_base,
                                        depth_z: crate::container_depth_z_offset(scope_z_base, 0),
                                    });
                                }
                                render_slot(
                                    slot_ui,
                                    entry,
                                    custom_slot,
                                    Rect::new(0.0, 0.0, slot_rect.width(), slot_rect.height()),
                                );
                                if apply_slot_opacity {
                                    slot_ui.pending.push(PendingWidget {
                                        key: 0,
                                        node: scope_node,
                                        spec: WidgetSpec::OpacityScopeEnd,
                                        z_base: scope_z_base,
                                        depth_z: crate::container_depth_z_offset(scope_z_base, 0),
                                    });
                                }
                            });
                        }
                    }

                    if entry.is_suppressible() {
                        let suppress_key = notice_host_suppress_key(key, entry.id);
                        let suppress_y = rel_y + card_h + NOTICE_SUPPRESS_ROW_GAP;
                        let suppress_w = rect.width().clamp(96.0, 148.0);
                        let suppress_x = (rel_x + rect.width() - suppress_w).max(rel_x);
                        let suppress_desc = RawNodeDesc::container().absolute().bounds(
                            suppress_x,
                            suppress_y,
                            suppress_w,
                            NOTICE_SUPPRESS_ROW_HEIGHT,
                        );
                        ov.add_with_layout(
                            suppress_key,
                            suppress_desc,
                            NoticeHostActionButtonWidget::floating_subtle(
                                suppress_label.clone(),
                                NOTICE_SUPPRESS_ROW_HEIGHT,
                                opacity,
                                offset_y,
                                entry.is_dismissing(),
                            ),
                        );
                    }
                }

                if let (Some(sr), Some(sum_key)) = (summary_rect, summary_key_opt) {
                    let rel_x = (sr.origin.x - stack_bounds.origin.x).max(0.0);
                    let rel_y = (sr.origin.y - stack_bounds.origin.y).max(0.0);
                    let sum_desc = RawNodeDesc::container().absolute().bounds(
                        rel_x,
                        rel_y,
                        sr.width().max(1.0),
                        sr.height().max(1.0),
                    );
                    ov.add_with_layout(
                        sum_key,
                        sum_desc,
                        NoticeOverflowBarWidget::new(hidden_count),
                    );
                }
            });

            output.slots.push(NoticeHostSlotReport {
                channel,
                anchor,
                overlay_key: effective_slot_key,
                overlay_node,
                bounds: stack_bounds,
                item_keys: mounted_item_keys,
                summary_key: summary_key_opt,
                hidden_count,
            });
        }

        // 7. Render right-docked Notification History drawer when open.
        if rt_state.history_drawer_open {
            let drawer_key = notice_host_drawer_key(key);
            let modal_cfg = StandardModal::drawer_right(
                drawer_scrim_key,
                drawer_key,
                config.drawer_width.max(260.0),
            )
            .top_inset(unbound_widgets::TITLE_BAR_HEIGHT)
            .label(config.drawer_title.clone());

            let total_count = manager.history().len();
            let error_count = NoticeHistoryFilterPreset::Error.count_in(manager.history());
            let warning_count = NoticeHistoryFilterPreset::Warning.count_in(manager.history());
            let unread_count = manager.history().unread_count();
            let active_filter_preset = rt_state.history_filter;
            let active_filter = active_filter_preset.to_history_filter();
            let history_entries: Vec<_> = manager
                .history()
                .query(&active_filter)
                .into_iter()
                .cloned()
                .collect();
            let copy = app_strings::AppDialogStrings::for_locale(self.ctx.locale);
            let drawer_title =
                if config.drawer_title == "Notifications" || config.drawer_title.is_empty() {
                    copy.notice_host_drawer_title.to_owned()
                } else {
                    config.drawer_title.clone()
                };
            let clear_confirm_pending = rt_state.clear_confirm_pending;
            let has_clear_undo = rt_state.clear_undo_snapshot.is_some();

            let drawer_node = self.modal(modal_cfg, |drawer| {
                let header_key = mix_key(key, 0x4E48_4844_5200_0001);
                drawer.container(
                    header_key,
                    RawNodeDesc::container()
                        .column()
                        .gap(6.0)
                        .width(Dim::percent(100.0)),
                    |header| {
                        header.container(
                            mix_key(key, 0x4E48_4844_5200_000D),
                            RawNodeDesc::container()
                                .row()
                                .align(unbound_abi::Align::Center)
                                .gap(8.0)
                                .width(Dim::percent(100.0)),
                            |title_row| {
                                let title_text = if unread_count > 0 {
                                    copy.fmt_notice_host_drawer_title_unread(
                                        unread_count,
                                        &drawer_title,
                                    )
                                } else {
                                    drawer_title.clone()
                                };
                                let mut title_slot_desc = RawNodeDesc::container()
                                    .flex_grow(1.0)
                                    .flags(NodeFlags::CLIP);
                                title_slot_desc.min_width = Dim::px(0.0);
                                title_row.container(
                                    mix_key(key, 0x4E48_5449_544C_000E),
                                    title_slot_desc,
                                    |title_slot| {
                                        title_slot.text(
                                            mix_key(key, 0x4E48_5449_544C_0002),
                                            title_text,
                                            notice_text_style(15.0, 600),
                                        );
                                    },
                                );
                                let close_label =
                                    BuiltinWidgetLabels::for_locale(title_row.ctx.locale).close;
                                let mut close_desc = RawNodeDesc::container();
                                close_desc.flex_shrink = 0.0;
                                title_row.add_with_layout(
                                    notice_host_history_close_key(key),
                                    close_desc,
                                    NoticeHostDrawerCloseButtonWidget::new(close_label),
                                );
                            },
                        );
                        header.container(
                            mix_key(key, 0x4E48_4844_5200_000F),
                            RawNodeDesc::container()
                                .row()
                                .align(unbound_abi::Align::Center)
                                .gap(6.0)
                                .width(Dim::percent(100.0)),
                            |actions_row| {
                                actions_row.add(
                                    notice_host_history_mark_all_key(key),
                                    NoticeHostDrawerButtonWidget::subtle(
                                        copy.notice_host_mark_all_read,
                                    ),
                                );
                                if !clear_confirm_pending {
                                    actions_row.add(
                                        notice_host_history_clear_key(key),
                                        NoticeHostDrawerButtonWidget::subtle(
                                            copy.notice_host_clear_all,
                                        ),
                                    );
                                }
                            },
                        );
                        if clear_confirm_pending {
                            header.container(
                                mix_key(key, 0x4E48_4844_5200_0010),
                                RawNodeDesc::container()
                                    .row()
                                    .align(unbound_abi::Align::Center)
                                    .gap(6.0)
                                    .width(Dim::percent(100.0)),
                                |confirm_row| {
                                    confirm_row.add(
                                        notice_host_history_clear_cancel_key(key),
                                        NoticeHostDrawerButtonWidget::secondary(
                                            copy.notice_host_clear_cancel,
                                        ),
                                    );
                                    confirm_row.add(
                                        notice_host_history_clear_confirm_key(key),
                                        NoticeHostDrawerButtonWidget::secondary(
                                            copy.notice_host_clear_confirm,
                                        ),
                                    );
                                },
                            );
                        }
                    },
                );

                let body_key = mix_key(key, 0x4E48_424F_4459_000B);
                drawer.container(
                    body_key,
                    RawNodeDesc::container()
                        .row()
                        .gap(10.0)
                        .width(Dim::percent(100.0)),
                    |body| {
                        let filter_rail_key = mix_key(key, 0x4E48_4652_4149_000C);
                        let mut filter_rail_desc = RawNodeDesc::container()
                            .column()
                            .gap(4.0)
                            .width(Dim::px(NOTICE_HISTORY_FILTER_RAIL_WIDTH));
                        filter_rail_desc.flex_shrink = 0.0;
                        body.container(filter_rail_key, filter_rail_desc, |rail| {
                            let filter_items = [
                                (
                                    NoticeHistoryFilterPreset::All,
                                    copy.fmt_notice_host_filter_all(total_count),
                                ),
                                (
                                    NoticeHistoryFilterPreset::Error,
                                    copy.fmt_notice_host_filter_error(error_count),
                                ),
                                (
                                    NoticeHistoryFilterPreset::Warning,
                                    copy.fmt_notice_host_filter_warning(warning_count),
                                ),
                                (
                                    NoticeHistoryFilterPreset::Unread,
                                    copy.fmt_notice_host_filter_unread(unread_count),
                                ),
                            ];
                            for (preset, label) in filter_items {
                                let variant = if preset == active_filter_preset {
                                    ButtonVariant::Secondary
                                } else {
                                    ButtonVariant::Subtle
                                };
                                rail.add_with_layout(
                                    notice_host_history_filter_key(key, preset),
                                    RawNodeDesc::container().width(Dim::percent(100.0)),
                                    NoticeHostDrawerButtonWidget::new(label, variant),
                                );
                            }
                        });

                        let list_key = mix_key(key, 0x4E48_4C49_5354_0003);
                        let mut list_desc =
                            RawNodeDesc::container().column().gap(8.0).flex_grow(1.0);
                        list_desc.min_width = Dim::px(0.0);
                        body.container(list_key, list_desc, |list| {
                            if history_entries.is_empty() {
                                if has_clear_undo {
                                    list.container(
                                        mix_key(key, 0x4E48_554E_444F_0009),
                                        RawNodeDesc::container()
                                            .row()
                                            .align(unbound_abi::Align::Center)
                                            .gap(8.0)
                                            .width(Dim::percent(100.0)),
                                        |undo_row| {
                                            undo_row.text(
                                                mix_key(key, 0x4E48_554E_444F_000A),
                                                copy.notice_host_cleared_hint,
                                                notice_text_style(13.0, 400),
                                            );
                                            undo_row.add(
                                                notice_host_history_clear_undo_key(key),
                                                NoticeHostDrawerButtonWidget::secondary(
                                                    copy.notice_host_clear_undo,
                                                ),
                                            );
                                        },
                                    );
                                } else {
                                    let empty_label = if total_count > 0 {
                                        copy.notice_host_filter_empty
                                    } else {
                                        copy.notice_host_empty
                                    };
                                    list.text(
                                        mix_key(key, 0x4E48_454D_5054_0004),
                                        empty_label,
                                        notice_text_style(13.0, 400),
                                    );
                                }
                            } else {
                                for entry in &history_entries {
                                    let row_key = notice_host_history_item_key(key, entry.id);
                                    let row_desc = RawNodeDesc::container()
                                        .column()
                                        .padding(Edges::all(10.0))
                                        .gap(4.0)
                                        .radius(NOTICE_CONTROL_RADIUS)
                                        .width(Dim::percent(100.0))
                                        .flags(NodeFlags::CLIP);
                                    list.container(row_key, row_desc, |row| {
                                        let title_line = if entry.read {
                                            entry.title.clone()
                                        } else {
                                            copy.fmt_notice_host_unread_suffix(&entry.title)
                                        };
                                        let title_row_desc = RawNodeDesc::container()
                                            .row()
                                            .align(unbound_abi::Align::Center)
                                            .gap(6.0)
                                            .width(Dim::percent(100.0));
                                        row.container(
                                            mix_key(row_key, 4),
                                            title_row_desc,
                                            |title_row| {
                                                let mut title_slot_desc = RawNodeDesc::container()
                                                    .flex_grow(1.0)
                                                    .flags(NodeFlags::CLIP);
                                                title_slot_desc.min_width = Dim::px(0.0);
                                                title_row.container(
                                                    mix_key(row_key, 5),
                                                    title_slot_desc,
                                                    |title_slot| {
                                                        title_slot.text(
                                                            mix_key(row_key, 1),
                                                            title_line,
                                                            notice_text_style(13.5, 600),
                                                        );
                                                    },
                                                );
                                                if entry.repeat_count > 1 {
                                                    let mut badge_desc = RawNodeDesc::container();
                                                    badge_desc.flex_shrink = 0.0;
                                                    title_row.add_with_layout(
                                                        notice_host_history_item_badge_key(
                                                            key, entry.id,
                                                        ),
                                                        badge_desc,
                                                        NoticeMergeCountBadgeWidget::new(
                                                            entry.repeat_count,
                                                            copy.fmt_notice_host_merge_count_a11y(
                                                                entry.repeat_count,
                                                            ),
                                                        ),
                                                    );
                                                }
                                            },
                                        );
                                        if !entry.body.is_empty() {
                                            row.text(
                                                mix_key(row_key, 2),
                                                entry.body.clone(),
                                                notice_text_style(12.0, 400),
                                            );
                                        }
                                        row.container(
                                            mix_key(row_key, 3),
                                            RawNodeDesc::container().row().gap(8.0),
                                            |actions_row| {
                                                if !entry.read {
                                                    actions_row.add(
                                                        notice_host_history_item_read_key(
                                                            key, entry.id,
                                                        ),
                                                        NoticeHostDrawerButtonWidget::subtle(
                                                            copy.notice_host_mark_read,
                                                        ),
                                                    );
                                                }
                                                for (idx, action) in
                                                    entry.actions.iter().enumerate()
                                                {
                                                    actions_row.add(
                                                        notice_host_history_item_action_key(
                                                            key, entry.id, idx,
                                                        ),
                                                        NoticeHostDrawerButtonWidget::secondary(
                                                            action.label.clone(),
                                                        ),
                                                    );
                                                }
                                                actions_row.add(
                                                    notice_host_history_item_remove_key(
                                                        key, entry.id,
                                                    ),
                                                    NoticeHostDrawerButtonWidget::subtle(
                                                        copy.notice_host_remove_item,
                                                    ),
                                                );
                                            },
                                        );
                                    });
                                }
                            }
                        });
                    },
                );
            });

            output.history_drawer_node = Some(drawer_node);
        }

        output.history_drawer_open = rt_state.history_drawer_open;
        output.history_filter = rt_state.history_filter;
        rt_state.prev_drawer_mounted = rt_state.history_drawer_open;
        self.widget_state
            .borrow_mut()
            .insert_state(rt_key, rt_state);

        output
    }

    /// Consumes a one-shot click flag stored in `NoticeHostClickState` for `scoped_key`.
    fn take_notice_host_click(&self, scoped_key: u64) -> bool {
        let mut store = self.widget_state.borrow_mut();
        if let Some(state) = store.get_mut::<NoticeHostClickState>(scoped_key)
            && state.clicked
        {
            state.clicked = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_widgets::notice::{NoticeEntry, NoticeVariant};

    #[test]
    fn deterministic_keys_are_distinct_across_channels_and_anchors() {
        let k1 = notice_host_slot_key(42, NoticeChannel::Transient, RectAnchor::TopCenter);
        let k2 = notice_host_slot_key(42, NoticeChannel::SystemStack, RectAnchor::TopCenter);
        let k3 = notice_host_slot_key(42, NoticeChannel::Transient, RectAnchor::BottomCenter);
        assert_ne!(k1, k2);
        assert_ne!(k1, k3);
        assert_ne!(k2, k3);
        assert_ne!(
            notice_host_summary_key(42, NoticeChannel::Transient, RectAnchor::TopCenter),
            k1
        );
    }

    #[test]
    fn exit_motion_respects_categorized_motion_policy_and_first_frame_zero_jump() {
        let mut entry = NoticeEntry::compact_pill(1, "Saved").with_anchor(RectAnchor::BottomCenter);
        entry.lifecycle = NoticeLifecycle::Dismissing;
        entry.exit_remaining = Duration::from_millis(180);

        // 首帧 remaining == total_duration 时严格为 opacity=1.0, offset_y=0.0。
        let (first_op, first_dy) =
            compute_exit_motion(&entry, Duration::from_millis(180), MotionPolicy::normal());
        assert_eq!(first_op, 1.0);
        assert_eq!(first_dy, 0.0);

        // 中途帧：正常动效下同时淡出并向下滑移。
        entry.exit_remaining = Duration::from_millis(90);
        let (op_anim, dy_anim) =
            compute_exit_motion(&entry, Duration::from_millis(180), MotionPolicy::normal());
        assert!((op_anim - 0.5).abs() < 1e-4);
        assert!((dy_anim - 8.0).abs() < 1e-4);

        // reduced_motion 或总开关关闭 -> 瞬切 (0.0, 0.0)。
        let (op_reduced, dy_reduced) =
            compute_exit_motion(&entry, Duration::from_millis(180), MotionPolicy::reduced());
        assert_eq!(op_reduced, 0.0);
        assert_eq!(dy_reduced, 0.0);
        assert!(notice_exit_snaps(MotionPolicy::reduced()));

        let disabled_policy = MotionPolicy::disabled();
        assert!(notice_exit_snaps(disabled_policy));
        assert_eq!(
            compute_exit_motion(&entry, Duration::from_millis(180), disabled_policy),
            (0.0, 0.0)
        );

        // 仅禁 Movement -> 原地纯淡出（offset_y == 0.0, opacity == 0.5）。
        let no_move = MotionPolicy::normal().with_category(
            MotionCategory::Movement,
            unbound_anim::CategoryMotionPolicy::new(false, 1.0),
        );
        assert!(!notice_exit_snaps(no_move));
        let (op_no_move, dy_no_move) =
            compute_exit_motion(&entry, Duration::from_millis(180), no_move);
        assert!((op_no_move - 0.5).abs() < 1e-4);
        assert_eq!(dy_no_move, 0.0);

        // 仅禁 SurfaceFade -> 保持不透明滑出（opacity == 1.0, offset_y == 8.0）。
        let no_fade = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            unbound_anim::CategoryMotionPolicy::new(false, 1.0),
        );
        assert!(!notice_exit_snaps(no_fade));
        let (op_no_fade, dy_no_fade) =
            compute_exit_motion(&entry, Duration::from_millis(180), no_fade);
        assert_eq!(op_no_fade, 1.0);
        assert!((dy_no_fade - 8.0).abs() < 1e-4);

        // Movement 与 SurfaceFade 双分类均禁用 -> 0ms 瞬切。
        let both_off = MotionPolicy::normal()
            .with_category(
                MotionCategory::Movement,
                unbound_anim::CategoryMotionPolicy::new(false, 1.0),
            )
            .with_category(
                MotionCategory::SurfaceFade,
                unbound_anim::CategoryMotionPolicy::new(false, 1.0),
            );
        assert!(notice_exit_snaps(both_off));
        assert_eq!(
            compute_exit_motion(&entry, Duration::from_millis(180), both_off),
            (0.0, 0.0)
        );
    }

    #[test]
    fn top_anchor_exit_slides_upward() {
        let mut entry = NoticeEntry::system_banner(2, "System", "Updating")
            .with_anchor(RectAnchor::TopCenter)
            .with_variant(NoticeVariant::SystemBannerCard);
        entry.lifecycle = NoticeLifecycle::Dismissing;
        entry.exit_remaining = Duration::from_millis(90);

        let (_, dy) =
            compute_exit_motion(&entry, Duration::from_millis(180), MotionPolicy::normal());
        assert!(dy < 0.0, "TopCenter dismissing notice should slide upward");
    }

    #[test]
    fn suppress_action_button_fades_shifts_and_disables_hits_while_dismissing() {
        let rect = Rect::new(200.0, 300.0, 140.0, 24.0);
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let active = NoticeHostActionButtonWidget::floating_subtle(
            "Don't show again",
            24.0,
            1.0,
            0.0,
            false,
        );
        let active_out = active.emit_laid_out(
            201,
            rect,
            ControlState::default(),
            &NoticeHostClickState::default(),
            &mut text_ctx,
        );
        assert_eq!(active_out.overlays[0].hits.len(), 1);
        assert!(active_out.focusable);
        let active_glyph_y = active_out.overlays[0].primitives[0].local_pos[1];

        let dismissing =
            NoticeHostActionButtonWidget::floating_subtle("Don't show again", 24.0, 0.5, 8.0, true);
        let mut click_state = NoticeHostClickState::default();
        let outcome = dismissing.reduce(
            &mut click_state,
            rect,
            &WidgetInputEvent::PointerDown {
                pos: Vec2::new(240.0, 312.0),
                button: unbound_input::PointerButton::Left,
                click_count: 1,
                shift: false,
            },
            &WidgetReduceCtx::default(),
        );
        assert!(!outcome.is_consumed());
        assert!(!click_state.clicked);

        let dismissing_out = dismissing.emit_laid_out(
            202,
            rect,
            ControlState::default(),
            &click_state,
            &mut text_ctx,
        );
        assert!(dismissing_out.overlays[0].hits.is_empty());
        assert!(!dismissing_out.focusable);
        assert!(dismissing_out.a11y.is_none());
        let dismissing_glyph_y = dismissing_out.overlays[0].primitives[0].local_pos[1];
        assert!((dismissing_glyph_y - (active_glyph_y + 8.0)).abs() < 1e-3);
        assert!((dismissing_out.overlays[0].primitives[0].opacity() - 0.5).abs() < 1e-2);
    }

    #[test]
    fn managed_copyable_card_emits_selection_highlights_with_offset_and_opacity() {
        let entry = NoticeEntry::standard_card(10, "Export failed", "Could not write output file.")
            .with_anchor(RectAnchor::BottomRight)
            .with_copyable(true);
        let rect = Rect::new(40.0, 80.0, 360.0, 96.0);

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };

        let layout = layout_notice_card(&entry, rect, false);
        let (full_text, _) = notice_entry_selectable_lines(&entry, &layout, false, 0.0);
        let mut state = NoticeWidgetState::new();
        assert!(state.copy_state.select_all(&full_text));

        // Active hosted card (offset_y = 0, opacity = 1.0)
        let active_widget = ManagedNoticeCardWidget::new(
            entry.clone(),
            Duration::from_millis(180),
            MotionPolicy::normal(),
        );
        let active_out =
            active_widget.emit_laid_out(101, rect, ControlState::default(), &state, &mut text_ctx);
        let active_overlay = active_out
            .overlays
            .first()
            .expect("hosted notice should emit an overlay surface");
        let active_highlights: Vec<_> = active_overlay
            .primitives
            .iter()
            .filter(|p| p.is_filled_with(Token::ACCENT_SOFT))
            .collect();
        assert!(
            !active_highlights.is_empty(),
            "copyable hosted notice with active selection must emit ACCENT_SOFT highlight primitives"
        );
        let first_highlight_idx = active_overlay
            .primitives
            .iter()
            .position(|p| p.is_filled_with(Token::ACCENT_SOFT))
            .unwrap();
        let first_glyph_idx = active_overlay
            .primitives
            .iter()
            .position(|p| p.prim_type() == unbound_gpu::data::PrimType::Glyph)
            .unwrap();
        assert!(
            first_highlight_idx < first_glyph_idx,
            "selection highlights must be inserted before glyph primitives"
        );
        let active_y = active_highlights[0].local_pos[1];

        // Dismissing hosted card (non-zero offset_y and faded opacity)
        let mut dismissing_entry = entry;
        dismissing_entry.lifecycle = NoticeLifecycle::Dismissing;
        dismissing_entry.exit_remaining = Duration::from_millis(90);
        let dismissing_widget = ManagedNoticeCardWidget::new(
            dismissing_entry,
            Duration::from_millis(180),
            MotionPolicy::normal(),
        );
        assert!(dismissing_widget.offset_y > 0.0);
        assert!((dismissing_widget.opacity - 0.5).abs() < 1e-4);

        let dismissing_out = dismissing_widget.emit_laid_out(
            102,
            rect,
            ControlState::default(),
            &state,
            &mut text_ctx,
        );
        let dismissing_overlay = dismissing_out
            .overlays
            .first()
            .expect("dismissing hosted notice should still emit an overlay surface");
        let dismissing_highlights: Vec<_> = dismissing_overlay
            .primitives
            .iter()
            .filter(|p| p.is_filled_with(Token::ACCENT_SOFT))
            .collect();
        assert_eq!(dismissing_highlights.len(), active_highlights.len());
        assert!(
            (dismissing_highlights[0].local_pos[1] - (active_y + dismissing_widget.offset_y)).abs()
                < 1e-3,
            "selection highlight Y must track card exit offset_y"
        );
        assert!(
            (dismissing_highlights[0].opacity() - dismissing_widget.opacity).abs() < 1e-2,
            "selection highlight opacity must track card exit opacity"
        );
    }

    #[test]
    fn history_action_keys_and_locales_are_distinct_and_non_empty() {
        let host = 0x5431_3100_u64;
        let keys = [
            notice_host_history_mark_all_key(host),
            notice_host_history_clear_key(host),
            notice_host_history_clear_confirm_key(host),
            notice_host_history_clear_cancel_key(host),
            notice_host_history_clear_undo_key(host),
            notice_host_history_close_key(host),
            notice_host_history_filter_key(host, NoticeHistoryFilterPreset::All),
            notice_host_history_filter_key(host, NoticeHistoryFilterPreset::Error),
            notice_host_history_filter_key(host, NoticeHistoryFilterPreset::Warning),
            notice_host_history_filter_key(host, NoticeHistoryFilterPreset::Unread),
            notice_host_history_item_read_key(host, 42),
            notice_host_history_item_remove_key(host, 42),
            notice_host_history_item_badge_key(host, 42),
        ];
        for i in 0..keys.len() {
            for j in (i + 1)..keys.len() {
                assert_ne!(keys[i], keys[j], "history drawer keys must be unique");
            }
        }
        for locale in unbound_i18n::Locale::ALL {
            let copy = app_strings::AppDialogStrings::for_locale(locale);
            for text in [
                copy.notice_host_drawer_title,
                copy.notice_host_mark_all_read,
                copy.notice_host_clear_all,
                copy.notice_host_clear_confirm,
                copy.notice_host_clear_cancel,
                copy.notice_host_clear_undo,
                copy.notice_host_cleared_hint,
                copy.notice_host_empty,
                copy.notice_host_filter_empty,
                copy.notice_host_mark_read,
                copy.notice_host_remove_item,
            ] {
                assert!(!text.trim().is_empty());
            }
            let unread_title = copy.fmt_notice_host_drawer_title_unread(3, "Alerts");
            let unread_suffix = copy.fmt_notice_host_unread_suffix("Notice");
            assert!(!unread_title.trim().is_empty());
            assert!(!unread_suffix.trim().is_empty());
            assert!(unread_title.contains("Alerts"));
            assert!(unread_title.contains('3'));
            assert!(unread_suffix.contains("Notice"));
            for formatted in [
                copy.fmt_notice_host_filter_all(5),
                copy.fmt_notice_host_filter_error(2),
                copy.fmt_notice_host_filter_warning(1),
                copy.fmt_notice_host_filter_unread(4),
                copy.fmt_notice_host_merge_count_a11y(7),
            ] {
                assert!(!formatted.trim().is_empty());
            }
        }
    }
}
