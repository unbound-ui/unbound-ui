use std::collections::HashSet;
use std::fmt;

use crate::docking::{
    BaselineHitSnapshot, DockCandidate, DockEdge, GroupHitSnapshot, LayoutRect,
    OsTopmostWindowHint, Point2D, SnapshotLayoutMetrics, TabCardHitSnapshot,
    detect_content_quadrant_edge, is_within_content_quadrant_hysteresis,
};
use crate::drag::{
    SlowDragDropOutcome, SlowDragGroupIntent, SlowDragGroupStateMachine, SlowDragHoverTarget,
    TabStripMainAxis,
};
use crate::error::WorkspaceError;
use crate::events::WorkspaceLifecycleEvent;
use crate::id::{ColorGroupId, ContentId, IdGenerator, NodeId, SlotId, WindowId};
use crate::persistence::WorkAreaRect;
use crate::policy::DragPolicy;
use crate::tree::{
    LayoutNode, SplitDirection, TabColorGroup, TabGroupColor, TabGroupNode, TabSlot, TabSlotKind,
};
use crate::undo::TopologyChangeKind;
use crate::workspace::Workspace;

pub const DEFAULT_TAB_REATTACH_MARGIN_DP: f64 = 8.0;

pub const DEFAULT_LIVE_DOCK_EXIT_HYSTERESIS_DP: f64 = 12.0;

pub const DEFAULT_LIVE_DOCK_DWELL_MS: u64 = 80;

pub const PREVIEW_DRAGGED_WINDOW_ALPHA: f32 = 0.65;

#[derive(Clone, Debug)]
pub struct LiveWindowEntry {
    pub window_id: WindowId,
    pub native_handle: Option<isize>,
    pub is_main_window: bool,
    pub bounds: LayoutRect,
    pub normal_bounds: LayoutRect,
    pub workspace: Workspace,
    pub metrics: SnapshotLayoutMetrics,
    pub accepts_dock_drop: bool,
}

impl LiveWindowEntry {
    #[must_use]
    pub fn new(
        window_id: WindowId,
        is_main_window: bool,
        bounds: LayoutRect,
        workspace: Workspace,
        metrics: SnapshotLayoutMetrics,
    ) -> Self {
        Self {
            window_id,
            native_handle: None,
            is_main_window,
            bounds,
            normal_bounds: bounds,
            workspace,
            metrics,
            accepts_dock_drop: true,
        }
    }

    #[must_use]
    pub const fn with_accepts_dock_drop(mut self, accepts_dock_drop: bool) -> Self {
        self.accepts_dock_drop = accepts_dock_drop;
        self
    }

    #[must_use]
    pub const fn with_native_handle(mut self, native_handle: Option<isize>) -> Self {
        self.native_handle = native_handle;
        self
    }

    #[must_use]
    pub fn with_normal_bounds(mut self, normal_bounds: LayoutRect) -> Self {
        self.normal_bounds = normal_bounds;
        self
    }

    #[must_use]
    pub fn is_single_tab_window(&self) -> bool {
        self.workspace.root().top_level_slot_count() == 1
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveDockIndicator {
    pub target_window_id: WindowId,
    pub target_group_id: NodeId,
    pub candidate: DockCandidate,
    pub indicator_rect: LayoutRect,
    pub is_nest: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LiveTabDragPhase {
    AttachedInTabStrip {
        window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
        insert_index: usize,
        tab_bar_rect: LayoutRect,
        is_vertical: bool,
    },
    DetachedLiveWindow {
        live_window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
        window_bounds: LayoutRect,
        is_ephemeral_window: bool,
        hover_indicator: Option<LiveDockIndicator>,
    },
}

#[derive(Clone, Debug)]
pub struct LiveTabDragStartParams {
    pub source_window: WindowId,
    pub slot_id: SlotId,
    pub press_cursor: Point2D,
    pub duplicate_requested: bool,
    pub is_singleton: bool,
    pub next_window_id: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LiveTabDragAction {
    None,
    ReorderedInTabStrip {
        window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
        insert_index: usize,
    },
    DetachedToNewLiveWindow {
        source_window: WindowId,
        new_window_id: WindowId,
        new_window_bounds: LayoutRect,
        slot_id: SlotId,
        content_ids: Vec<ContentId>,
        source_window_became_empty: bool,
        duplicated: bool,
        singleton_degraded: bool,
    },
    StartedSingleTabWindowMove {
        window_id: WindowId,
        window_bounds: LayoutRect,
        slot_id: SlotId,
    },
    MovedLiveWindow {
        window_id: WindowId,
        new_bounds: LayoutRect,
        indicator: Option<LiveDockIndicator>,
    },
    ReattachedToTabStrip {
        destroyed_window_id: WindowId,
        target_window_id: WindowId,
        target_group_id: NodeId,
        slot_id: SlotId,
        insert_index: usize,
        target_tab_bar_rect: LayoutRect,
    },
    CommittedInPlace {
        active_window_id: WindowId,
        slot_id: SlotId,
    },
    CommittedEdgeOrNestDock {
        destroyed_window_id: WindowId,
        target_window_id: WindowId,
        target_group_id: NodeId,
        candidate: DockCandidate,
        slot_id: SlotId,
    },
    RolledBack {
        restored_window_ids: Vec<WindowId>,
        destroyed_temp_windows: Vec<WindowId>,
    },
}

#[derive(Clone, Debug)]
pub struct LiveTabDragStep {
    pub action: LiveTabDragAction,
    pub phase: Option<LiveTabDragPhase>,
    pub lifecycle_events: Vec<WorkspaceLifecycleEvent>,
    pub hidden_windows: Vec<WindowId>,
    pub shown_windows: Vec<WindowId>,
    pub destroyed_windows: Vec<WindowId>,
    pub cloned_content_origins: Vec<(ContentId, ContentId)>,
    pub live_dock_applied: bool,
    pub dim_dragged_window: bool,
}

impl LiveTabDragStep {
    fn new(
        action: LiveTabDragAction,
        phase: Option<LiveTabDragPhase>,
        lifecycle_events: Vec<WorkspaceLifecycleEvent>,
    ) -> Self {
        Self {
            action,
            phase,
            lifecycle_events,
            hidden_windows: Vec::new(),
            shown_windows: Vec::new(),
            destroyed_windows: Vec::new(),
            cloned_content_origins: Vec::new(),
            live_dock_applied: false,
            dim_dragged_window: false,
        }
    }

    #[must_use]
    pub const fn should_dim_dragged_window(&self) -> bool {
        self.dim_dragged_window
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LiveTabDragError {
    WindowNotFound(WindowId),
    SlotNotFound(SlotId),
    Workspace(WorkspaceError),
    UnsupportedDockCandidate(DockCandidate),
}

impl fmt::Display for LiveTabDragError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WindowNotFound(id) => write!(f, "live tab drag window not found: {:?}", id),
            Self::SlotNotFound(id) => write!(f, "live tab drag slot not found: {:?}", id),
            Self::Workspace(err) => write!(f, "workspace error during live tab drag: {}", err),
            Self::UnsupportedDockCandidate(candidate) => {
                write!(f, "unsupported live dock candidate: {:?}", candidate)
            }
        }
    }
}

impl std::error::Error for LiveTabDragError {}

impl From<WorkspaceError> for LiveTabDragError {
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(value)
    }
}

struct WholeWindowTabBarDockInput {
    live_window_id: WindowId,
    group_id: NodeId,
    slot_id: SlotId,
    new_bounds: LayoutRect,
    is_ephemeral_window: bool,
    target_window_id: WindowId,
    target_group_id: NodeId,
    insert_index: usize,
    target_tab_bar_rect: LayoutRect,
    hidden_windows: Vec<WindowId>,
    shown_windows: Vec<WindowId>,
}

enum FrozenHoverHit {
    ReattachTabStrip {
        target_window_id: WindowId,
        target_group_id: NodeId,
        insert_index: usize,
        target_tab_bar_rect: LayoutRect,
        target_is_vertical: bool,
    },
    ContentDock(LiveDockIndicator),
}

#[derive(Clone, Debug)]
struct BaselineWindowState {
    entry: LiveWindowEntry,
}

#[derive(Clone, Debug)]
struct FrozenTargetState {
    window_id: WindowId,
    window_bounds: LayoutRect,
    snapshot: BaselineHitSnapshot,
    pre_dock_workspace: Workspace,
}

#[derive(Clone, Debug)]
struct PendingDwellState {
    indicator: LiveDockIndicator,
    entered_at_ms: u64,
}

#[derive(Clone, Debug)]
struct ActiveLiveDockState {
    indicator: LiveDockIndicator,
    attached_slot_id: SlotId,
    live_window_id: WindowId,
    undo_kind: TopologyChangeKind,
}

#[derive(Clone, Debug)]
struct UnwrappedNestedMeta {
    original_slot_id: SlotId,
    custom_title: Option<String>,
}

enum DetachedDockPayload {
    SingleSlot(TabSlot),
    ColorGroup(TabColorGroup, Vec<TabSlot>),
    TabGroup(TabGroupNode),
    SplitSubtree(LayoutNode),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GroupMergePreview {
    pub window_id: WindowId,
    pub group_id: NodeId,
    pub dragged_slot_id: SlotId,
    pub target_slot_id: SlotId,
    pub existing_color_group: Option<ColorGroupId>,
    pub preview_color: TabGroupColor,
}

fn next_default_color_group_style(existing_count: usize) -> (String, TabGroupColor) {
    let presets = TabGroupColor::presets();
    (
        format!("Group {}", existing_count.saturating_add(1)),
        presets[existing_count % presets.len()],
    )
}

#[derive(Clone, Debug)]
struct SlowDragStripBaseline {
    window_id: WindowId,
    group_id: NodeId,
    tab_cards: Vec<TabCardHitSnapshot>,
    is_vertical: bool,
}

#[derive(Clone, Debug)]
pub struct LiveTabDragSession {
    policy: DragPolicy,
    windows: Vec<LiveWindowEntry>,
    baseline_windows: Vec<BaselineWindowState>,
    ephemeral_windows: Vec<WindowId>,
    hidden_windows: Vec<LiveWindowEntry>,
    grab_offset_in_tab: Point2D,
    grab_offset_in_window: Point2D,
    press_cursor: Point2D,
    phase: Option<LiveTabDragPhase>,
    duplicate_requested: bool,
    is_singleton: bool,
    duplicate_performed: bool,
    next_window_id: u64,
    next_cloned_id: u64,
    cloned_content_origins: Vec<(ContentId, ContentId)>,
    dragged_color_group: Option<ColorGroupId>,
    unwrapped_nested_meta: Option<UnwrappedNestedMeta>,
    os_topmost_hint: OsTopmostWindowHint,
    live_dock_dwell_ms: u64,
    live_dock_exit_hysteresis_dp: f64,
    frozen_target: Option<FrozenTargetState>,
    pending_dwell: Option<PendingDwellState>,
    active_live_dock: Option<ActiveLiveDockState>,
    active_content_preview: Option<LiveDockIndicator>,
    last_alt_held: bool,
    whole_window_drag: bool,
    slow_drag_group: Option<SlowDragGroupStateMachine>,
    slow_drag_strip_baseline: Option<SlowDragStripBaseline>,
    last_slow_drag_outcome: Option<SlowDragDropOutcome>,
    last_created_color_group_id: Option<ColorGroupId>,
    last_cursor: Point2D,
}

impl LiveTabDragSession {
    pub fn begin(
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        params: LiveTabDragStartParams,
        policy: DragPolicy,
    ) -> Result<Self, LiveTabDragError> {
        let source_entry = windows_top_to_bottom
            .iter()
            .find(|w| w.window_id == params.source_window)
            .ok_or(LiveTabDragError::WindowNotFound(params.source_window))?;

        let source_group_id = source_entry
            .workspace
            .root()
            .find_slot_group(params.slot_id)
            .ok_or(LiveTabDragError::SlotNotFound(params.slot_id))?;

        let source_group = source_entry
            .workspace
            .root()
            .find_group(source_group_id)
            .ok_or(LiveTabDragError::SlotNotFound(params.slot_id))?;
        let insert_index = source_group
            .slot_index(params.slot_id)
            .ok_or(LiveTabDragError::SlotNotFound(params.slot_id))?;

        let snapshot = capture_window_snapshot(source_entry);
        let group_hit = snapshot
            .groups
            .iter()
            .find(|g| g.group_id == source_group_id)
            .cloned();

        let (tab_bar_rect, grab_offset_in_tab, is_vertical, baseline_cards) = if let Some(gh) =
            group_hit
        {
            let tab_rect = gh
                .tab_cards
                .iter()
                .find(|c| c.slot_id == params.slot_id)
                .map(|c| c.rect)
                .unwrap_or(gh.tab_bar_rect);
            let offset_x = (params.press_cursor.x - tab_rect.x).clamp(0.0, tab_rect.width.max(1.0));
            let offset_y =
                (params.press_cursor.y - tab_rect.y).clamp(0.0, tab_rect.height.max(1.0));
            (
                gh.tab_bar_rect,
                Point2D::new(offset_x, offset_y),
                gh.is_vertical_strip,
                gh.tab_cards,
            )
        } else {
            let fallback_bar = LayoutRect::new(
                source_entry.bounds.x,
                source_entry.bounds.y,
                source_entry.bounds.width,
                source_entry.metrics.tab_bar_height_dp,
            );
            (
                fallback_bar,
                Point2D::new(
                    (params.press_cursor.x - fallback_bar.x).clamp(0.0, 120.0),
                    (params.press_cursor.y - fallback_bar.y)
                        .clamp(0.0, source_entry.metrics.tab_bar_height_dp.max(1.0)),
                ),
                false,
                Vec::new(),
            )
        };

        let dragged_slot_ref = source_group.find_slot(params.slot_id);
        let slow_drag_group = dragged_slot_ref.map(|slot| {
            SlowDragGroupStateMachine::new(
                params.slot_id,
                slot.pinned,
                slot.color_group_id,
                if is_vertical {
                    TabStripMainAxis::Vertical
                } else {
                    TabStripMainAxis::Horizontal
                },
            )
        });
        let slow_drag_strip_baseline = if baseline_cards.is_empty() {
            None
        } else {
            Some(SlowDragStripBaseline {
                window_id: params.source_window,
                group_id: source_group_id,
                tab_cards: baseline_cards,
                is_vertical,
            })
        };

        let is_dragging_unique_top_level_slot = matches!(
            source_entry.workspace.root(),
            LayoutNode::TabGroup(g) if g.id == source_group_id && g.slots.len() == 1
        );
        let grab_offset_in_window = if is_dragging_unique_top_level_slot {
            Point2D::new(
                (params.press_cursor.x - source_entry.bounds.x)
                    .clamp(0.0, source_entry.normal_bounds.width.max(1.0)),
                (params.press_cursor.y - source_entry.bounds.y)
                    .clamp(0.0, source_entry.normal_bounds.height.max(1.0)),
            )
        } else {
            grab_offset_in_tab
        };

        let baseline_windows = windows_top_to_bottom
            .iter()
            .map(|entry| BaselineWindowState {
                entry: entry.clone(),
            })
            .collect();

        let max_existing_win = windows_top_to_bottom
            .iter()
            .map(|w| w.window_id.raw())
            .max()
            .unwrap_or(0);
        let next_window_id = params
            .next_window_id
            .max(max_existing_win.saturating_add(1));

        let phase = LiveTabDragPhase::AttachedInTabStrip {
            window_id: params.source_window,
            group_id: source_group_id,
            slot_id: params.slot_id,
            insert_index,
            tab_bar_rect,
            is_vertical,
        };

        let live_dock_dwell_ms = policy.live_dock_dwell_ms;

        Ok(Self {
            policy,
            windows: windows_top_to_bottom,
            baseline_windows,
            ephemeral_windows: Vec::new(),
            hidden_windows: Vec::new(),
            grab_offset_in_tab,
            grab_offset_in_window,
            press_cursor: params.press_cursor,
            phase: Some(phase),
            duplicate_requested: params.duplicate_requested,
            is_singleton: params.is_singleton,
            duplicate_performed: false,
            next_window_id,
            next_cloned_id: 900_000,
            cloned_content_origins: Vec::new(),
            dragged_color_group: None,
            unwrapped_nested_meta: None,
            os_topmost_hint: OsTopmostWindowHint::Unconstrained,
            live_dock_dwell_ms,
            live_dock_exit_hysteresis_dp: DEFAULT_LIVE_DOCK_EXIT_HYSTERESIS_DP,
            frozen_target: None,
            pending_dwell: None,
            active_live_dock: None,
            active_content_preview: None,
            last_alt_held: false,
            whole_window_drag: false,
            slow_drag_group,
            slow_drag_strip_baseline,
            last_slow_drag_outcome: None,
            last_created_color_group_id: None,
            last_cursor: params.press_cursor,
        })
    }

    pub fn begin_color_group(
        windows_top_to_bottom: Vec<LiveWindowEntry>,
        source_window: WindowId,
        color_group_id: ColorGroupId,
        press_cursor: Point2D,
        next_window_id: u64,
        policy: DragPolicy,
    ) -> Result<Self, LiveTabDragError> {
        let source_entry = windows_top_to_bottom
            .iter()
            .find(|w| w.window_id == source_window)
            .ok_or(LiveTabDragError::WindowNotFound(source_window))?;

        let (group_id, first_slot_id) = {
            let mut found = None;
            for gid in source_entry.workspace.root().collect_group_ids() {
                if let Some(g) = source_entry.workspace.root().find_group(gid) {
                    if g.find_color_group(color_group_id).is_some() {
                        if let Some(first) = g.color_group_slot_ids(color_group_id).first().copied()
                        {
                            found = Some((gid, first));
                            break;
                        }
                    }
                }
            }
            found.ok_or(LiveTabDragError::Workspace(
                WorkspaceError::ColorGroupNotFound(color_group_id),
            ))?
        };

        let _ = group_id;
        let mut session = Self::begin(
            windows_top_to_bottom,
            LiveTabDragStartParams {
                source_window,
                slot_id: first_slot_id,
                press_cursor,
                duplicate_requested: false,
                is_singleton: false,
                next_window_id,
            },
            policy,
        )?;
        session.dragged_color_group = Some(color_group_id);
        session.slow_drag_group = None;
        session.slow_drag_strip_baseline = None;
        Ok(session)
    }

    pub fn begin_whole_window(
        mut windows_top_to_bottom: Vec<LiveWindowEntry>,
        source_window: WindowId,
        press_cursor: Point2D,
        next_window_id: u64,
        policy: DragPolicy,
    ) -> Result<Self, LiveTabDragError> {
        let source_idx = windows_top_to_bottom
            .iter()
            .position(|w| w.window_id == source_window)
            .ok_or(LiveTabDragError::WindowNotFound(source_window))?;

        let source_entry = &windows_top_to_bottom[source_idx];
        let focused_gid = source_entry.workspace.focused_group_id();
        let focus_group_id = if source_entry
            .workspace
            .root()
            .find_group(focused_gid)
            .is_some()
        {
            focused_gid
        } else {
            source_entry
                .workspace
                .root()
                .first_group_id()
                .ok_or(LiveTabDragError::Workspace(WorkspaceError::EmptyRoot))?
        };
        let anchor_slot_id = source_entry
            .workspace
            .root()
            .find_group(focus_group_id)
            .and_then(|g| g.active_slot.or_else(|| g.slots.first().map(|s| s.id)))
            .ok_or(LiveTabDragError::Workspace(WorkspaceError::EmptyRoot))?;

        let baseline_windows: Vec<BaselineWindowState> = windows_top_to_bottom
            .iter()
            .map(|entry| BaselineWindowState {
                entry: entry.clone(),
            })
            .collect();

        let grab_offset_x = if source_entry.bounds.width > source_entry.normal_bounds.width + 1.0
            && source_entry.bounds.width > 0.0
        {
            let ratio = ((press_cursor.x - source_entry.bounds.x) / source_entry.bounds.width)
                .clamp(0.0, 1.0);
            ratio * source_entry.normal_bounds.width
        } else {
            (press_cursor.x - source_entry.bounds.x)
                .clamp(0.0, source_entry.normal_bounds.width.max(1.0))
        };
        let grab_offset_y = (press_cursor.y - source_entry.bounds.y)
            .clamp(0.0, source_entry.normal_bounds.height.max(1.0));
        let grab_offset_in_window = Point2D::new(grab_offset_x, grab_offset_y);

        let initial_bounds = LayoutRect::new(
            press_cursor.x - grab_offset_in_window.x,
            press_cursor.y - grab_offset_in_window.y,
            source_entry.normal_bounds.width,
            source_entry.normal_bounds.height,
        );
        windows_top_to_bottom[source_idx].bounds = initial_bounds;
        if source_idx > 0 {
            let entry = windows_top_to_bottom.remove(source_idx);
            windows_top_to_bottom.insert(0, entry);
        }

        let max_existing_win = windows_top_to_bottom
            .iter()
            .map(|w| w.window_id.raw())
            .max()
            .unwrap_or(0);
        let next_window_id = next_window_id.max(max_existing_win.saturating_add(1));
        let live_dock_dwell_ms = policy.live_dock_dwell_ms;

        let phase = LiveTabDragPhase::DetachedLiveWindow {
            live_window_id: source_window,
            group_id: focus_group_id,
            slot_id: anchor_slot_id,
            window_bounds: initial_bounds,
            is_ephemeral_window: false,
            hover_indicator: None,
        };

        Ok(Self {
            policy,
            windows: windows_top_to_bottom,
            baseline_windows,
            ephemeral_windows: Vec::new(),
            hidden_windows: Vec::new(),
            grab_offset_in_tab: grab_offset_in_window,
            grab_offset_in_window,
            press_cursor,
            phase: Some(phase),
            duplicate_requested: false,
            is_singleton: false,
            duplicate_performed: false,
            next_window_id,
            next_cloned_id: 900_000,
            dragged_color_group: None,
            unwrapped_nested_meta: None,
            os_topmost_hint: OsTopmostWindowHint::Unconstrained,
            live_dock_dwell_ms,
            live_dock_exit_hysteresis_dp: DEFAULT_LIVE_DOCK_EXIT_HYSTERESIS_DP,
            frozen_target: None,
            pending_dwell: None,
            active_live_dock: None,
            active_content_preview: None,
            last_alt_held: false,
            cloned_content_origins: Vec::new(),
            whole_window_drag: true,
            slow_drag_group: None,
            slow_drag_strip_baseline: None,
            last_slow_drag_outcome: None,
            last_created_color_group_id: None,
            last_cursor: press_cursor,
        })
    }

    #[must_use]
    pub const fn with_live_dock_dwell_ms(mut self, dwell_ms: u64) -> Self {
        self.live_dock_dwell_ms = dwell_ms;
        self
    }

    #[must_use]
    pub fn with_live_dock_exit_hysteresis_dp(mut self, margin_dp: f64) -> Self {
        self.live_dock_exit_hysteresis_dp = if margin_dp.is_finite() {
            margin_dp.max(0.0)
        } else {
            DEFAULT_LIVE_DOCK_EXIT_HYSTERESIS_DP
        };
        self
    }

    pub fn set_os_topmost_hint(&mut self, hint: OsTopmostWindowHint) {
        self.os_topmost_hint = hint;
    }

    #[must_use]
    pub const fn os_topmost_hint(&self) -> OsTopmostWindowHint {
        self.os_topmost_hint
    }

    #[must_use]
    pub fn phase(&self) -> Option<&LiveTabDragPhase> {
        self.phase.as_ref()
    }

    #[must_use]
    pub fn windows(&self) -> &[LiveWindowEntry] {
        &self.windows
    }

    #[must_use]
    pub fn window(&self, id: WindowId) -> Option<&LiveWindowEntry> {
        self.windows.iter().find(|w| w.window_id == id)
    }

    #[must_use]
    pub fn hidden_window(&self, id: WindowId) -> Option<&LiveWindowEntry> {
        self.hidden_windows.iter().find(|h| h.window_id == id)
    }

    #[must_use]
    pub fn hidden_window_ids(&self) -> Vec<WindowId> {
        self.hidden_windows.iter().map(|h| h.window_id).collect()
    }

    #[must_use]
    pub fn is_window_hidden(&self, id: WindowId) -> bool {
        self.hidden_windows.iter().any(|h| h.window_id == id)
    }

    #[must_use]
    pub fn is_ephemeral_window(&self, id: WindowId) -> bool {
        self.ephemeral_windows.contains(&id)
    }

    #[must_use]
    pub fn ephemeral_window_ids(&self) -> &[WindowId] {
        &self.ephemeral_windows
    }

    #[must_use]
    pub fn window_native_handle(&self, id: WindowId) -> Option<isize> {
        self.windows
            .iter()
            .chain(self.hidden_windows.iter())
            .find(|w| w.window_id == id)
            .and_then(|w| w.native_handle)
    }

    pub fn set_window_native_handle(
        &mut self,
        window_id: WindowId,
        native_handle: Option<isize>,
    ) -> bool {
        let mut found = false;
        for entry in &mut self.windows {
            if entry.window_id == window_id {
                entry.native_handle = native_handle;
                found = true;
            }
        }
        for entry in &mut self.hidden_windows {
            if entry.window_id == window_id {
                entry.native_handle = native_handle;
                found = true;
            }
        }
        for baseline in &mut self.baseline_windows {
            if baseline.entry.window_id == window_id {
                baseline.entry.native_handle = native_handle;
                found = true;
            }
        }
        found
    }

    #[must_use]
    pub fn active_live_dock_target(&self) -> Option<&LiveDockIndicator> {
        self.active_live_dock.as_ref().map(|a| &a.indicator)
    }

    #[must_use]
    pub fn active_content_preview(&self) -> Option<&LiveDockIndicator> {
        self.active_content_preview.as_ref()
    }

    #[must_use]
    pub fn hover_indicator(&self) -> Option<&LiveDockIndicator> {
        self.active_content_preview
            .as_ref()
            .or_else(|| self.active_live_dock.as_ref().map(|a| &a.indicator))
    }

    #[must_use]
    pub const fn should_dim_dragged_window(&self) -> bool {
        self.active_content_preview.is_some()
    }

    #[must_use]
    pub fn pending_dwell_target(&self) -> Option<&LiveDockIndicator> {
        self.pending_dwell.as_ref().map(|p| &p.indicator)
    }

    #[must_use]
    pub fn frozen_target_snapshot(&self) -> Option<&BaselineHitSnapshot> {
        self.frozen_target.as_ref().map(|f| &f.snapshot)
    }

    #[must_use]
    pub const fn policy(&self) -> &DragPolicy {
        &self.policy
    }

    #[must_use]
    pub const fn is_whole_window_drag(&self) -> bool {
        self.whole_window_drag
    }

    #[must_use]
    pub fn slow_drag_group_intent(&self) -> Option<SlowDragGroupIntent> {
        self.slow_drag_group
            .as_ref()
            .and_then(SlowDragGroupStateMachine::current_intent)
    }

    #[must_use]
    pub fn slow_drag_group_preview(&self) -> Option<GroupMergePreview> {
        let sm = self.slow_drag_group.as_ref()?;
        let Some(SlowDragGroupIntent::GroupPreview {
            target_slot_id,
            existing_color_group,
        }) = sm.current_intent()
        else {
            return None;
        };
        let Some(LiveTabDragPhase::AttachedInTabStrip {
            window_id,
            group_id,
            ..
        }) = self.phase.as_ref()
        else {
            return None;
        };
        let group = self
            .windows
            .iter()
            .find(|w| w.window_id == *window_id)
            .and_then(|w| w.workspace.root().find_group(*group_id));
        let preview_color = match existing_color_group {
            Some(cg_id) => group
                .and_then(|g| g.find_color_group(cg_id))
                .map(|cg| cg.color)
                .unwrap_or_else(|| {
                    let count = group.map_or(0, |g| g.color_groups.len());
                    next_default_color_group_style(count).1
                }),
            None => {
                let count = group.map_or(0, |g| g.color_groups.len());
                next_default_color_group_style(count).1
            }
        };
        Some(GroupMergePreview {
            window_id: *window_id,
            group_id: *group_id,
            dragged_slot_id: sm.dragged_slot_id(),
            target_slot_id,
            existing_color_group,
            preview_color,
        })
    }

    #[must_use]
    pub fn slow_drag_remaining_dwell_ms(&self, now_ms: u64) -> Option<u64> {
        self.slow_drag_group
            .as_ref()
            .and_then(|sm| sm.remaining_dwell_ms(now_ms))
    }

    #[must_use]
    pub const fn last_slow_drag_outcome(&self) -> Option<SlowDragDropOutcome> {
        self.last_slow_drag_outcome
    }

    #[must_use]
    pub const fn last_created_color_group_id(&self) -> Option<ColorGroupId> {
        self.last_created_color_group_id
    }

    #[must_use]
    pub const fn grab_offset_in_window(&self) -> Point2D {
        self.grab_offset_in_window
    }

    pub fn update_with_context(
        &mut self,
        cursor: Point2D,
        ctrl_held: bool,
        alt_held: bool,
        now_ms: u64,
        os_topmost: OsTopmostWindowHint,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        self.os_topmost_hint = os_topmost;
        self.update_internal(cursor, ctrl_held, alt_held, now_ms, false)
    }

    pub fn update(
        &mut self,
        cursor: Point2D,
        ctrl_held: bool,
        alt_held: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        self.update_internal(cursor, ctrl_held, alt_held, 0, true)
    }

    fn update_internal(
        &mut self,
        cursor: Point2D,
        ctrl_held: bool,
        alt_held: bool,
        now_ms: u64,
        immediate_dwell: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        if ctrl_held {
            self.duplicate_requested = true;
        }
        let Some(current_phase) = self.phase.clone() else {
            return Ok(LiveTabDragStep::new(
                LiveTabDragAction::None,
                None,
                Vec::new(),
            ));
        };

        let result = match current_phase {
            LiveTabDragPhase::AttachedInTabStrip {
                window_id,
                group_id,
                slot_id,
                insert_index,
                tab_bar_rect,
                is_vertical,
            } => self.update_attached(
                window_id,
                group_id,
                slot_id,
                insert_index,
                tab_bar_rect,
                is_vertical,
                cursor,
                alt_held,
                now_ms,
            ),
            LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                group_id,
                slot_id,
                is_ephemeral_window,
                ..
            } => self.update_detached(
                live_window_id,
                group_id,
                slot_id,
                is_ephemeral_window,
                cursor,
                alt_held,
                now_ms,
                immediate_dwell,
            ),
        };
        self.last_alt_held = alt_held;
        self.last_cursor = cursor;
        result
    }

    #[expect(clippy::too_many_arguments)]
    fn update_attached(
        &mut self,
        window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
        current_insert_index: usize,
        tab_bar_rect: LayoutRect,
        is_vertical: bool,
        cursor: Point2D,
        alt_held: bool,
        now_ms: u64,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        let is_single_tab_window =
            self.window(window_id)
                .map(|w| {
                    if let Some(cg_id) = self.dragged_color_group {
                        w.workspace.root().collect_top_level_group_ids().len() == 1
                            && w.workspace.root().find_group(group_id).is_some_and(|g| {
                                g.slots.len() == g.color_group_slot_ids(cg_id).len()
                            })
                    } else {
                        w.workspace.root().id() == group_id && w.is_single_tab_window()
                    }
                })
                .unwrap_or(false);

        if is_single_tab_window && !(self.duplicate_requested && !self.is_singleton) {
            let dist = ((cursor.x - self.press_cursor.x).powi(2)
                + (cursor.y - self.press_cursor.y).powi(2))
            .sqrt();
            if dist >= self.policy.drag_start_threshold {
                let Some(win) = self.windows.iter_mut().find(|w| w.window_id == window_id) else {
                    return Err(LiveTabDragError::WindowNotFound(window_id));
                };
                let new_bounds = LayoutRect::new(
                    cursor.x - self.grab_offset_in_window.x,
                    cursor.y - self.grab_offset_in_window.y,
                    win.normal_bounds.width,
                    win.normal_bounds.height,
                );
                win.bounds = new_bounds;
                self.promote_window_to_top(window_id);
                let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                    live_window_id: window_id,
                    group_id,
                    slot_id,
                    window_bounds: new_bounds,
                    is_ephemeral_window: false,
                    hover_indicator: None,
                };
                self.slow_drag_group = None;
                self.slow_drag_strip_baseline = None;
                self.phase = Some(next_phase.clone());
                return Ok(LiveTabDragStep::new(
                    LiveTabDragAction::StartedSingleTabWindowMove {
                        window_id,
                        window_bounds: new_bounds,
                        slot_id,
                    },
                    Some(next_phase),
                    Vec::new(),
                ));
            }
            return Ok(LiveTabDragStep::new(
                LiveTabDragAction::None,
                self.phase.clone(),
                Vec::new(),
            ));
        }

        let Some(win_idx) = self.windows.iter().position(|w| w.window_id == window_id) else {
            return Err(LiveTabDragError::WindowNotFound(window_id));
        };
        let snapshot = capture_window_snapshot(&self.windows[win_idx]);

        if !alt_held && !tab_bar_rect.contains(cursor) {
            let margin = self.policy.tab_reattach_margin.max(0.0);
            let mut other_groups: Vec<&GroupHitSnapshot> = snapshot
                .groups
                .iter()
                .filter(|g| g.group_id != group_id)
                .collect();
            other_groups.sort_by_key(|a| std::cmp::Reverse(a.nesting_depth));
            for gh in other_groups {
                let bar = gh.tab_bar_rect;
                let expanded_bar = if gh.is_vertical_strip {
                    LayoutRect::new(bar.x - margin, bar.y, bar.width + margin * 2.0, bar.height)
                } else {
                    LayoutRect::new(bar.x, bar.y - margin, bar.width, bar.height + margin * 2.0)
                };
                if self.dragged_color_group.is_none() && expanded_bar.contains(cursor) {
                    let target_group_id = gh.group_id;
                    let target_index = if gh.is_vertical_strip {
                        compute_vertical_insert_index(gh, cursor.y)
                    } else {
                        compute_horizontal_insert_index(gh, cursor.x)
                    };
                    if let Ok(events) = self.windows[win_idx]
                        .workspace
                        .dock_tab_within_window_no_undo(
                            slot_id,
                            target_group_id,
                            Some(target_index),
                        )
                    {
                        let actual_index = self.windows[win_idx]
                            .workspace
                            .root()
                            .find_group(target_group_id)
                            .and_then(|g| g.slot_index(slot_id))
                            .unwrap_or(target_index);
                        let updated_snap = capture_window_snapshot(&self.windows[win_idx])
                            .groups
                            .into_iter()
                            .find(|g| g.group_id == target_group_id);
                        let updated_bar =
                            updated_snap.as_ref().map(|g| g.tab_bar_rect).unwrap_or(bar);
                        let target_is_vertical = updated_snap
                            .as_ref()
                            .map(|g| g.is_vertical_strip)
                            .unwrap_or(gh.is_vertical_strip);
                        let next_phase = LiveTabDragPhase::AttachedInTabStrip {
                            window_id,
                            group_id: target_group_id,
                            slot_id,
                            insert_index: actual_index,
                            tab_bar_rect: updated_bar,
                            is_vertical: target_is_vertical,
                        };
                        self.reset_slow_drag_for_group(window_id, target_group_id, slot_id);
                        self.phase = Some(next_phase.clone());
                        return Ok(LiveTabDragStep::new(
                            LiveTabDragAction::ReorderedInTabStrip {
                                window_id,
                                group_id: target_group_id,
                                slot_id,
                                insert_index: actual_index,
                            },
                            Some(next_phase),
                            events,
                        ));
                    }
                }
            }
        }

        let should_tear_out = if is_vertical {
            let horizontal_dist = horizontal_distance_from_rect(cursor.x, tab_bar_rect);
            let vertical_out = cursor.y < tab_bar_rect.y - self.policy.tab_tear_out_threshold
                || cursor.y > tab_bar_rect.bottom() + self.policy.tab_tear_out_threshold;
            horizontal_dist > self.policy.tab_tear_out_threshold || vertical_out
        } else {
            let vertical_dist = vertical_distance_from_rect(cursor.y, tab_bar_rect);
            let horizontal_out = cursor.x < tab_bar_rect.x - self.policy.tab_tear_out_threshold
                || cursor.x > tab_bar_rect.right() + self.policy.tab_tear_out_threshold;
            vertical_dist > self.policy.tab_tear_out_threshold || horizontal_out
        };

        if should_tear_out {
            self.slow_drag_group = None;
            self.slow_drag_strip_baseline = None;
            return self.detach_to_new_live_window(window_id, slot_id, cursor);
        }

        let target_index = snapshot
            .groups
            .iter()
            .find(|g| g.group_id == group_id)
            .map(|gh| {
                if is_vertical {
                    compute_vertical_insert_index(gh, cursor.y)
                } else {
                    compute_horizontal_insert_index(gh, cursor.x)
                }
            })
            .unwrap_or(current_insert_index);

        let group_len = self.windows[win_idx]
            .workspace
            .root()
            .find_group(group_id)
            .map(|g| g.slots.len())
            .unwrap_or(1);
        let clamped_index = target_index.min(group_len.saturating_sub(1));

        if clamped_index != current_insert_index {
            if let Some(cg_id) = self.dragged_color_group {
                self.windows[win_idx].workspace.reorder_color_group(
                    group_id,
                    cg_id,
                    clamped_index,
                )?;
            } else if is_vertical {
                self.windows[win_idx]
                    .workspace
                    .reorder_tab_with_color_group_follow(group_id, slot_id, clamped_index)?;
            } else {
                self.windows[win_idx]
                    .workspace
                    .reorder_tab(group_id, slot_id, clamped_index)?;
            }
            let updated_bar = capture_window_snapshot(&self.windows[win_idx])
                .groups
                .into_iter()
                .find(|g| g.group_id == group_id)
                .map(|g| g.tab_bar_rect)
                .unwrap_or(tab_bar_rect);
            let actual_index = self.windows[win_idx]
                .workspace
                .root()
                .find_group(group_id)
                .and_then(|g| g.slot_index(slot_id))
                .unwrap_or(clamped_index);
            let next_phase = LiveTabDragPhase::AttachedInTabStrip {
                window_id,
                group_id,
                slot_id,
                insert_index: actual_index,
                tab_bar_rect: updated_bar,
                is_vertical,
            };
            self.phase = Some(next_phase.clone());
            self.update_slow_drag_group_in_strip(window_id, group_id, updated_bar, cursor, now_ms);
            return Ok(LiveTabDragStep::new(
                LiveTabDragAction::ReorderedInTabStrip {
                    window_id,
                    group_id,
                    slot_id,
                    insert_index: clamped_index,
                },
                Some(next_phase),
                Vec::new(),
            ));
        }

        self.update_slow_drag_group_in_strip(window_id, group_id, tab_bar_rect, cursor, now_ms);
        Ok(LiveTabDragStep::new(
            LiveTabDragAction::None,
            self.phase.clone(),
            Vec::new(),
        ))
    }

    fn detach_to_new_live_window(
        &mut self,
        source_window_id: WindowId,
        slot_id: SlotId,
        cursor: Point2D,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        let Some(src_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == source_window_id)
        else {
            return Err(LiveTabDragError::WindowNotFound(source_window_id));
        };

        let do_duplicate =
            self.duplicate_requested && !self.is_singleton && !self.duplicate_performed;
        let singleton_degraded = self.duplicate_requested && self.is_singleton;

        let source_normal = self.windows[src_idx].normal_bounds;
        let source_metrics = self.windows[src_idx].metrics.clone();
        let source_policy = self.windows[src_idx].workspace.policy().clone();

        let (detached_slots, detached_cg, mut lifecycle_events, source_became_empty) =
            if let Some(cg_id) = self.dragged_color_group {
                let src_group_id = self.windows[src_idx]
                    .workspace
                    .root()
                    .find_slot_group(slot_id)
                    .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
                let (cg, slots, events, empty) = self.windows[src_idx]
                    .workspace
                    .detach_color_group_for_transfer(src_group_id, cg_id)?;
                (slots, Some(cg), events, empty)
            } else if do_duplicate {
                let src_group_id = self.windows[src_idx]
                    .workspace
                    .root()
                    .find_slot_group(slot_id)
                    .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
                let orig_slot = self.windows[src_idx]
                    .workspace
                    .root()
                    .find_group(src_group_id)
                    .and_then(|g| g.find_slot(slot_id))
                    .cloned()
                    .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
                let cloned_slot = self.clone_slot_for_detach(&orig_slot);
                self.duplicate_performed = true;
                (vec![cloned_slot], None, Vec::new(), false)
            } else {
                let (slot, events, empty) = self.windows[src_idx]
                    .workspace
                    .detach_tab_for_transfer(slot_id)?;
                (vec![slot], None, events, empty)
            };

        let mut content_ids = Vec::new();
        for s in &detached_slots {
            s.collect_content_ids(&mut content_ids);
        }

        let restored_hidden = if !do_duplicate {
            self.hidden_windows
                .iter()
                .rposition(|h| !self.ephemeral_windows.contains(&h.window_id))
                .map(|idx| self.hidden_windows.remove(idx))
        } else {
            None
        };

        let is_ephemeral_window = restored_hidden.is_none();
        let new_window_id = if let Some(ref reused) = restored_hidden {
            reused.window_id
        } else {
            let id = WindowId::new(self.next_window_id);
            self.next_window_id = self.next_window_id.saturating_add(1);
            self.ephemeral_windows.push(id);
            id
        };

        let target_normal = restored_hidden
            .as_ref()
            .map_or(source_normal, |w| w.normal_bounds);
        let new_window_bounds = LayoutRect::new(
            cursor.x - self.grab_offset_in_tab.x,
            cursor.y - self.grab_offset_in_tab.y,
            target_normal.width,
            target_normal.height,
        );
        self.grab_offset_in_window = self.grab_offset_in_tab;

        let (new_workspace, new_group_id, new_slot_id) = if let Some(mut cg) = detached_cg {
            self.unwrapped_nested_meta = None;
            let mut ids = IdGenerator::new();
            for s in &detached_slots {
                ids.observe_slot_id(s.id);
                if let TabSlotKind::Nested(sub) = &s.kind {
                    ids.sync_from_tree(sub);
                }
            }
            let group_id = ids.next_node_id();
            let new_cg_id = ids.next_color_group_id();
            cg.id = new_cg_id;
            let mut new_group_node = TabGroupNode::new(group_id, detached_slots);
            for s in &mut new_group_node.slots {
                s.color_group_id = Some(new_cg_id);
            }
            let first_sid = new_group_node
                .slots
                .first()
                .map(|s| s.id)
                .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
            new_group_node.color_groups.push(cg);
            self.dragged_color_group = Some(new_cg_id);
            let ws = Workspace::from_tree(
                new_window_id,
                false,
                LayoutNode::TabGroup(new_group_node),
                source_policy,
            )?;
            (ws, group_id, first_sid)
        } else {
            let only_slot = detached_slots
                .into_iter()
                .next()
                .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
            let orig_sid = only_slot.id;
            let was_pinned = only_slot.pinned;
            if matches!(only_slot.kind, TabSlotKind::Nested(_)) {
                self.unwrapped_nested_meta = Some(UnwrappedNestedMeta {
                    original_slot_id: orig_sid,
                    custom_title: only_slot.custom_title.clone(),
                });
            } else {
                self.unwrapped_nested_meta = None;
            }
            let ws = Workspace::from_detached_slot(new_window_id, only_slot, source_policy)?;
            let focused_gid = ws.focused_group_id();
            let active_sid = ws
                .root()
                .find_group(focused_gid)
                .and_then(|g| g.active_slot)
                .unwrap_or(orig_sid);
            if was_pinned {
                lifecycle_events.push(WorkspaceLifecycleEvent::UnpinnedByDrag {
                    slot_id: orig_sid,
                    content_ids: content_ids.clone(),
                    window_id: new_window_id,
                    group_id: focused_gid,
                });
            }
            (ws, focused_gid, active_sid)
        };

        let mut shown_windows = Vec::new();
        let new_entry = if let Some(mut reused) = restored_hidden {
            reused.workspace = new_workspace;
            reused.bounds = new_window_bounds;
            shown_windows.push(reused.window_id);
            reused
        } else {
            LiveWindowEntry::new(
                new_window_id,
                false,
                new_window_bounds,
                new_workspace,
                source_metrics,
            )
        };

        let mut hidden_windows = Vec::new();
        if source_became_empty {
            let src_entry = self.windows.remove(src_idx);
            self.hidden_windows.push(src_entry);
            hidden_windows.push(source_window_id);
        }
        self.windows.insert(0, new_entry);

        let next_phase = LiveTabDragPhase::DetachedLiveWindow {
            live_window_id: new_window_id,
            group_id: new_group_id,
            slot_id: new_slot_id,
            window_bounds: new_window_bounds,
            is_ephemeral_window,
            hover_indicator: None,
        };
        self.phase = Some(next_phase.clone());

        let mut step = LiveTabDragStep::new(
            LiveTabDragAction::DetachedToNewLiveWindow {
                source_window: source_window_id,
                new_window_id,
                new_window_bounds,
                slot_id: new_slot_id,
                content_ids,
                source_window_became_empty: source_became_empty,
                duplicated: do_duplicate,
                singleton_degraded,
            },
            Some(next_phase),
            lifecycle_events,
        );
        step.hidden_windows = hidden_windows;
        step.shown_windows = shown_windows;
        Ok(step)
    }

    #[expect(clippy::too_many_arguments)]
    fn update_detached(
        &mut self,
        live_window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
        is_ephemeral_window: bool,
        cursor: Point2D,
        alt_held: bool,
        now_ms: u64,
        immediate_dwell: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        let new_bounds = self.update_live_window_bounds(live_window_id, cursor)?;
        let mut hidden_windows = Vec::new();
        let mut shown_windows = Vec::new();

        if self.os_topmost_hint == OsTopmostWindowHint::OccludedOrExternal {
            self.revert_active_live_dock(&mut shown_windows);
            self.active_content_preview = None;
            self.frozen_target = None;
            self.pending_dwell = None;
            let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                group_id,
                slot_id,
                window_bounds: new_bounds,
                is_ephemeral_window,
                hover_indicator: None,
            };
            self.phase = Some(next_phase.clone());
            let mut step = LiveTabDragStep::new(
                LiveTabDragAction::MovedLiveWindow {
                    window_id: live_window_id,
                    new_bounds,
                    indicator: None,
                },
                Some(next_phase),
                Vec::new(),
            );
            step.shown_windows = shown_windows;
            return Ok(step);
        }

        if let Some(active) = self.active_live_dock.clone() {
            let target_accepts = self
                .windows
                .iter()
                .find(|w| w.window_id == active.indicator.target_window_id)
                .is_some_and(|w| w.accepts_dock_drop);
            let os_allows_active = target_accepts
                && match self.os_topmost_hint {
                    OsTopmostWindowHint::Unconstrained => true,
                    OsTopmostWindowHint::AppWindow(wid) => wid == active.indicator.target_window_id,
                    OsTopmostWindowHint::OccludedOrExternal => false,
                };
            if os_allows_active {
                if !alt_held
                    && let Some(FrozenHoverHit::ReattachTabStrip {
                        target_window_id,
                        target_group_id,
                        insert_index,
                        target_tab_bar_rect,
                        target_is_vertical,
                    }) =
                        self.probe_frozen_target_tab_bar(active.indicator.target_window_id, cursor)
                {
                    self.active_content_preview = None;
                    if self.whole_window_drag {
                        let tab_bar_indicator = LiveDockIndicator {
                            target_window_id,
                            target_group_id,
                            candidate: DockCandidate::TabBarInsert {
                                window_id: target_window_id,
                                target_group_id,
                                insert_index,
                            },
                            indicator_rect: target_tab_bar_rect,
                            is_nest: false,
                        };
                        self.pending_dwell = None;
                        if active.indicator.candidate == tab_bar_indicator.candidate {
                            let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                                live_window_id,
                                group_id,
                                slot_id,
                                window_bounds: new_bounds,
                                is_ephemeral_window,
                                hover_indicator: Some(tab_bar_indicator.clone()),
                            };
                            self.phase = Some(next_phase.clone());
                            let mut step = LiveTabDragStep::new(
                                LiveTabDragAction::MovedLiveWindow {
                                    window_id: live_window_id,
                                    new_bounds,
                                    indicator: Some(tab_bar_indicator),
                                },
                                Some(next_phase),
                                Vec::new(),
                            );
                            step.live_dock_applied = true;
                            return Ok(step);
                        }
                        let lifecycle_events = self.apply_live_dock_on_frozen_target(
                            &tab_bar_indicator,
                            live_window_id,
                            slot_id,
                            &mut hidden_windows,
                            &mut shown_windows,
                        )?;
                        let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                            live_window_id,
                            group_id,
                            slot_id,
                            window_bounds: new_bounds,
                            is_ephemeral_window,
                            hover_indicator: Some(tab_bar_indicator.clone()),
                        };
                        self.phase = Some(next_phase.clone());
                        let mut step = LiveTabDragStep::new(
                            LiveTabDragAction::MovedLiveWindow {
                                window_id: live_window_id,
                                new_bounds,
                                indicator: Some(tab_bar_indicator),
                            },
                            Some(next_phase),
                            lifecycle_events,
                        );
                        step.hidden_windows = hidden_windows;
                        step.shown_windows = shown_windows;
                        step.live_dock_applied = true;
                        return Ok(step);
                    }
                    self.revert_active_live_dock(&mut shown_windows);
                    self.frozen_target = None;
                    self.pending_dwell = None;
                    let mut step = self.reattach_into_tab_strip(
                        live_window_id,
                        slot_id,
                        target_window_id,
                        target_group_id,
                        insert_index,
                        target_tab_bar_rect,
                        target_is_vertical,
                    )?;
                    step.shown_windows.extend(shown_windows);
                    return Ok(step);
                }

                if alt_held == self.last_alt_held
                    && self.is_cursor_within_active_hysteresis(&active.indicator, cursor)
                {
                    self.pending_dwell = None;
                    let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                        live_window_id,
                        group_id,
                        slot_id,
                        window_bounds: new_bounds,
                        is_ephemeral_window,
                        hover_indicator: Some(active.indicator.clone()),
                    };
                    self.phase = Some(next_phase.clone());
                    let mut step = LiveTabDragStep::new(
                        LiveTabDragAction::MovedLiveWindow {
                            window_id: live_window_id,
                            new_bounds,
                            indicator: Some(active.indicator),
                        },
                        Some(next_phase),
                        Vec::new(),
                    );
                    step.live_dock_applied = true;
                    return Ok(step);
                }
            }
        } else if let Some(preview) = self.active_content_preview.clone() {
            let target_accepts = self
                .windows
                .iter()
                .find(|w| w.window_id == preview.target_window_id)
                .is_some_and(|w| w.accepts_dock_drop);
            let os_allows_preview = target_accepts
                && match self.os_topmost_hint {
                    OsTopmostWindowHint::Unconstrained => true,
                    OsTopmostWindowHint::AppWindow(wid) => wid == preview.target_window_id,
                    OsTopmostWindowHint::OccludedOrExternal => false,
                };
            if os_allows_preview {
                if !alt_held
                    && let Some(FrozenHoverHit::ReattachTabStrip {
                        target_window_id,
                        target_group_id,
                        insert_index,
                        target_tab_bar_rect,
                        target_is_vertical,
                    }) = self.probe_frozen_target_tab_bar(preview.target_window_id, cursor)
                {
                    self.active_content_preview = None;
                    self.pending_dwell = None;
                    if self.whole_window_drag {
                        return self.apply_whole_window_tab_bar_live_dock(
                            WholeWindowTabBarDockInput {
                                live_window_id,
                                group_id,
                                slot_id,
                                new_bounds,
                                is_ephemeral_window,
                                target_window_id,
                                target_group_id,
                                insert_index,
                                target_tab_bar_rect,
                                hidden_windows,
                                shown_windows,
                            },
                        );
                    }
                    self.frozen_target = None;
                    return self.reattach_into_tab_strip(
                        live_window_id,
                        slot_id,
                        target_window_id,
                        target_group_id,
                        insert_index,
                        target_tab_bar_rect,
                        target_is_vertical,
                    );
                }

                if alt_held == self.last_alt_held
                    && self.is_cursor_within_active_hysteresis(&preview, cursor)
                {
                    self.pending_dwell = None;
                    let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                        live_window_id,
                        group_id,
                        slot_id,
                        window_bounds: new_bounds,
                        is_ephemeral_window,
                        hover_indicator: Some(preview.clone()),
                    };
                    self.phase = Some(next_phase.clone());
                    let mut step = LiveTabDragStep::new(
                        LiveTabDragAction::MovedLiveWindow {
                            window_id: live_window_id,
                            new_bounds,
                            indicator: Some(preview),
                        },
                        Some(next_phase),
                        Vec::new(),
                    );
                    step.dim_dragged_window = true;
                    return Ok(step);
                }
            }
        }

        let Some(target_window_id) =
            self.find_hover_target_window(live_window_id, cursor, alt_held)
        else {
            self.revert_active_live_dock(&mut shown_windows);
            self.active_content_preview = None;
            self.frozen_target = None;
            self.pending_dwell = None;
            let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                group_id,
                slot_id,
                window_bounds: new_bounds,
                is_ephemeral_window,
                hover_indicator: None,
            };
            self.phase = Some(next_phase.clone());
            let mut step = LiveTabDragStep::new(
                LiveTabDragAction::MovedLiveWindow {
                    window_id: live_window_id,
                    new_bounds,
                    indicator: None,
                },
                Some(next_phase),
                Vec::new(),
            );
            step.shown_windows = shown_windows;
            return Ok(step);
        };

        if self
            .frozen_target
            .as_ref()
            .is_none_or(|f| f.window_id != target_window_id)
        {
            self.revert_active_live_dock(&mut shown_windows);
            self.active_content_preview = None;
            self.pending_dwell = None;
            self.freeze_target_window(target_window_id)?;
        }

        match self.probe_frozen_target(cursor, alt_held) {
            Some(FrozenHoverHit::ReattachTabStrip {
                target_window_id,
                target_group_id,
                insert_index,
                target_tab_bar_rect,
                target_is_vertical,
            }) => {
                self.active_content_preview = None;
                self.pending_dwell = None;
                if self.whole_window_drag {
                    return self.apply_whole_window_tab_bar_live_dock(WholeWindowTabBarDockInput {
                        live_window_id,
                        group_id,
                        slot_id,
                        new_bounds,
                        is_ephemeral_window,
                        target_window_id,
                        target_group_id,
                        insert_index,
                        target_tab_bar_rect,
                        hidden_windows,
                        shown_windows,
                    });
                }
                self.revert_active_live_dock(&mut shown_windows);
                self.frozen_target = None;
                let mut step = self.reattach_into_tab_strip(
                    live_window_id,
                    slot_id,
                    target_window_id,
                    target_group_id,
                    insert_index,
                    target_tab_bar_rect,
                    target_is_vertical,
                )?;
                step.shown_windows.extend(shown_windows);
                Ok(step)
            }
            Some(FrozenHoverHit::ContentDock(raw_indicator)) => {
                self.revert_active_live_dock(&mut shown_windows);

                if self
                    .active_content_preview
                    .as_ref()
                    .is_some_and(|p| p.candidate == raw_indicator.candidate)
                {
                    self.pending_dwell = None;
                    self.active_content_preview = Some(raw_indicator.clone());
                    let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                        live_window_id,
                        group_id,
                        slot_id,
                        window_bounds: new_bounds,
                        is_ephemeral_window,
                        hover_indicator: Some(raw_indicator.clone()),
                    };
                    self.phase = Some(next_phase.clone());
                    let mut step = LiveTabDragStep::new(
                        LiveTabDragAction::MovedLiveWindow {
                            window_id: live_window_id,
                            new_bounds,
                            indicator: Some(raw_indicator),
                        },
                        Some(next_phase),
                        Vec::new(),
                    );
                    step.shown_windows = shown_windows;
                    step.dim_dragged_window = true;
                    return Ok(step);
                }

                let dwell_satisfied = if immediate_dwell || self.live_dock_dwell_ms == 0 {
                    true
                } else if let Some(pending) = &self.pending_dwell {
                    if pending.indicator.candidate == raw_indicator.candidate {
                        now_ms.saturating_sub(pending.entered_at_ms) >= self.live_dock_dwell_ms
                    } else {
                        false
                    }
                } else {
                    false
                };

                if dwell_satisfied {
                    self.pending_dwell = None;
                    self.active_content_preview = Some(raw_indicator.clone());
                    let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                        live_window_id,
                        group_id,
                        slot_id,
                        window_bounds: new_bounds,
                        is_ephemeral_window,
                        hover_indicator: Some(raw_indicator.clone()),
                    };
                    self.phase = Some(next_phase.clone());
                    let mut step = LiveTabDragStep::new(
                        LiveTabDragAction::MovedLiveWindow {
                            window_id: live_window_id,
                            new_bounds,
                            indicator: Some(raw_indicator),
                        },
                        Some(next_phase),
                        Vec::new(),
                    );
                    step.shown_windows = shown_windows;
                    step.dim_dragged_window = true;
                    Ok(step)
                } else {
                    self.active_content_preview = None;
                    let should_reset_timer = self
                        .pending_dwell
                        .as_ref()
                        .is_none_or(|p| p.indicator.candidate != raw_indicator.candidate);
                    if should_reset_timer {
                        self.pending_dwell = Some(PendingDwellState {
                            indicator: raw_indicator,
                            entered_at_ms: now_ms,
                        });
                    }
                    let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                        live_window_id,
                        group_id,
                        slot_id,
                        window_bounds: new_bounds,
                        is_ephemeral_window,
                        hover_indicator: None,
                    };
                    self.phase = Some(next_phase.clone());
                    let mut step = LiveTabDragStep::new(
                        LiveTabDragAction::MovedLiveWindow {
                            window_id: live_window_id,
                            new_bounds,
                            indicator: None,
                        },
                        Some(next_phase),
                        Vec::new(),
                    );
                    step.shown_windows = shown_windows;
                    Ok(step)
                }
            }
            None => {
                self.revert_active_live_dock(&mut shown_windows);
                self.active_content_preview = None;
                self.pending_dwell = None;
                let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                    live_window_id,
                    group_id,
                    slot_id,
                    window_bounds: new_bounds,
                    is_ephemeral_window,
                    hover_indicator: None,
                };
                self.phase = Some(next_phase.clone());
                let mut step = LiveTabDragStep::new(
                    LiveTabDragAction::MovedLiveWindow {
                        window_id: live_window_id,
                        new_bounds,
                        indicator: None,
                    },
                    Some(next_phase),
                    Vec::new(),
                );
                step.shown_windows = shown_windows;
                Ok(step)
            }
        }
    }

    fn update_live_window_bounds(
        &mut self,
        live_window_id: WindowId,
        cursor: Point2D,
    ) -> Result<LayoutRect, LiveTabDragError> {
        if let Some(live_win) = self
            .windows
            .iter_mut()
            .find(|w| w.window_id == live_window_id)
        {
            let bounds = LayoutRect::new(
                cursor.x - self.grab_offset_in_window.x,
                cursor.y - self.grab_offset_in_window.y,
                live_win.bounds.width,
                live_win.bounds.height,
            );
            live_win.bounds = bounds;
            return Ok(bounds);
        }
        if let Some(hidden) = self
            .hidden_windows
            .iter_mut()
            .find(|h| h.window_id == live_window_id)
        {
            let bounds = LayoutRect::new(
                cursor.x - self.grab_offset_in_window.x,
                cursor.y - self.grab_offset_in_window.y,
                hidden.bounds.width,
                hidden.bounds.height,
            );
            hidden.bounds = bounds;
            return Ok(bounds);
        }
        Err(LiveTabDragError::WindowNotFound(live_window_id))
    }

    fn find_hover_target_window(
        &self,
        skip_window_id: WindowId,
        cursor: Point2D,
        alt_held: bool,
    ) -> Option<WindowId> {
        let margin = self.policy.tab_reattach_margin.max(0.0);
        let matches_window = |win: &LiveWindowEntry| -> bool {
            if win.window_id == skip_window_id {
                return false;
            }
            if win.bounds.contains(cursor) {
                return true;
            }
            if !alt_held && margin > 0.0 {
                return win.bounds.contains_expanded(cursor, margin);
            }
            false
        };

        match self.os_topmost_hint {
            OsTopmostWindowHint::OccludedOrExternal => None,
            OsTopmostWindowHint::AppWindow(target_wid) => self
                .windows
                .iter()
                .find(|w| w.window_id == target_wid && w.accepts_dock_drop && matches_window(w))
                .map(|w| w.window_id),
            OsTopmostWindowHint::Unconstrained => {
                if let Some(top_opaque) = self
                    .windows
                    .iter()
                    .find(|w| w.window_id != skip_window_id && w.bounds.contains(cursor))
                {
                    return top_opaque.accepts_dock_drop.then_some(top_opaque.window_id);
                }
                self.windows
                    .iter()
                    .find(|w| w.accepts_dock_drop && matches_window(w))
                    .map(|w| w.window_id)
            }
        }
    }

    fn freeze_target_window(&mut self, target_window_id: WindowId) -> Result<(), LiveTabDragError> {
        let Some(target) = self
            .windows
            .iter()
            .find(|w| w.window_id == target_window_id)
        else {
            return Err(LiveTabDragError::WindowNotFound(target_window_id));
        };
        let snapshot = BaselineHitSnapshot::from_workspace(
            &target.workspace,
            target.bounds,
            target.metrics.clone(),
        );
        self.frozen_target = Some(FrozenTargetState {
            window_id: target_window_id,
            window_bounds: target.bounds,
            snapshot,
            pre_dock_workspace: target.workspace.clone(),
        });
        Ok(())
    }

    fn probe_frozen_target_tab_bar(
        &self,
        target_window_id: WindowId,
        cursor: Point2D,
    ) -> Option<FrozenHoverHit> {
        let frozen = self.frozen_target.as_ref()?;
        if frozen.window_id != target_window_id {
            return None;
        }
        let win_snap = frozen.snapshot.windows.first()?;
        let margin = self.policy.tab_reattach_margin.max(0.0);
        let mut groups: Vec<&GroupHitSnapshot> = win_snap.groups.iter().collect();
        groups.sort_by_key(|a| std::cmp::Reverse(a.nesting_depth));
        for gh in groups {
            let bar = gh.tab_bar_rect;
            let expanded_bar = if gh.is_vertical_strip {
                LayoutRect::new(bar.x - margin, bar.y, bar.width + margin * 2.0, bar.height)
            } else {
                LayoutRect::new(bar.x, bar.y - margin, bar.width, bar.height + margin * 2.0)
            };
            if expanded_bar.contains(cursor) {
                let insert_index = if gh.is_vertical_strip {
                    compute_vertical_insert_index(gh, cursor.y)
                } else {
                    compute_horizontal_insert_index(gh, cursor.x)
                };
                return Some(FrozenHoverHit::ReattachTabStrip {
                    target_window_id: frozen.window_id,
                    target_group_id: gh.group_id,
                    insert_index,
                    target_tab_bar_rect: bar,
                    target_is_vertical: gh.is_vertical_strip,
                });
            }
        }
        None
    }

    fn probe_frozen_target(&self, cursor: Point2D, alt_held: bool) -> Option<FrozenHoverHit> {
        let frozen = self.frozen_target.as_ref()?;
        let win_snap = frozen.snapshot.windows.first()?;
        let margin = self.policy.tab_reattach_margin.max(0.0);
        let mut groups: Vec<&GroupHitSnapshot> = win_snap.groups.iter().collect();
        groups.sort_by_key(|a| std::cmp::Reverse(a.nesting_depth));

        if !alt_held {
            for gh in &groups {
                let bar = gh.tab_bar_rect;
                let expanded_bar = if gh.is_vertical_strip {
                    LayoutRect::new(bar.x - margin, bar.y, bar.width + margin * 2.0, bar.height)
                } else {
                    LayoutRect::new(bar.x, bar.y - margin, bar.width, bar.height + margin * 2.0)
                };
                if expanded_bar.contains(cursor) {
                    let insert_index = if gh.is_vertical_strip {
                        compute_vertical_insert_index(gh, cursor.y)
                    } else {
                        compute_horizontal_insert_index(gh, cursor.x)
                    };
                    return Some(FrozenHoverHit::ReattachTabStrip {
                        target_window_id: frozen.window_id,
                        target_group_id: gh.group_id,
                        insert_index,
                        target_tab_bar_rect: bar,
                        target_is_vertical: gh.is_vertical_strip,
                    });
                }
            }
        }

        if !frozen.window_bounds.contains(cursor) {
            return None;
        }

        for gh in &groups {
            if !gh.content_rect.contains(cursor) {
                continue;
            }
            if alt_held {
                let target_slot_id = gh
                    .active_slot_id
                    .or_else(|| gh.tab_cards.first().map(|c| c.slot_id))
                    .unwrap_or(SlotId::new(1));
                return Some(FrozenHoverHit::ContentDock(LiveDockIndicator {
                    target_window_id: frozen.window_id,
                    target_group_id: gh.group_id,
                    candidate: DockCandidate::Nest {
                        window_id: frozen.window_id,
                        target_group_id: gh.group_id,
                        target_slot_id,
                    },
                    indicator_rect: gh.content_rect,
                    is_nest: true,
                }));
            }
            if let Some(edge) = detect_content_quadrant_edge(gh.content_rect, cursor) {
                let rect = edge_split_indicator_rect(gh.content_rect, edge);
                return Some(FrozenHoverHit::ContentDock(LiveDockIndicator {
                    target_window_id: frozen.window_id,
                    target_group_id: gh.group_id,
                    candidate: DockCandidate::EdgeSplit {
                        window_id: frozen.window_id,
                        target_group_id: gh.group_id,
                        edge,
                    },
                    indicator_rect: rect,
                    is_nest: false,
                }));
            }
        }
        None
    }

    fn is_cursor_within_active_hysteresis(
        &self,
        indicator: &LiveDockIndicator,
        cursor: Point2D,
    ) -> bool {
        let Some(frozen) = self.frozen_target.as_ref() else {
            return false;
        };
        if frozen.window_id != indicator.target_window_id {
            return false;
        }
        let Some(win_snap) = frozen.snapshot.windows.first() else {
            return false;
        };
        let Some(gh) = win_snap
            .groups
            .iter()
            .find(|g| g.group_id == indicator.target_group_id)
        else {
            return false;
        };
        let hysteresis = self.live_dock_exit_hysteresis_dp.max(0.0);
        if !frozen.window_bounds.contains_expanded(cursor, hysteresis) {
            return false;
        }
        match indicator.candidate {
            DockCandidate::EdgeSplit { edge, .. } => {
                is_within_content_quadrant_hysteresis(gh.content_rect, cursor, edge, hysteresis)
            }
            DockCandidate::TabBarInsert { .. } => {
                gh.tab_bar_rect.contains_expanded(cursor, hysteresis)
            }
            DockCandidate::Nest { .. } => gh.content_rect.contains_expanded(cursor, hysteresis),
            DockCandidate::RootEdge { .. }
            | DockCandidate::NoOp
            | DockCandidate::TearOut
            | DockCandidate::UpgradeToWindowMove { .. } => false,
        }
    }

    fn extract_payload_from_live_window(
        &self,
        live_window_id: WindowId,
        slot_id: SlotId,
    ) -> Result<DetachedDockPayload, LiveTabDragError> {
        let live_entry = self
            .windows
            .iter()
            .find(|w| w.window_id == live_window_id)
            .or_else(|| {
                self.hidden_windows
                    .iter()
                    .find(|h| h.window_id == live_window_id)
            })
            .ok_or(LiveTabDragError::WindowNotFound(live_window_id))?;

        if let Some(cg_id) = self.dragged_color_group {
            let mut ws_clone = live_entry.workspace.clone();
            let live_group_id = ws_clone
                .root()
                .find_slot_group(slot_id)
                .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
            let (cg, slots, _, _) =
                ws_clone.detach_color_group_for_transfer(live_group_id, cg_id)?;
            return Ok(DetachedDockPayload::ColorGroup(cg, slots));
        }

        if self.whole_window_drag {
            return match live_entry.workspace.root() {
                LayoutNode::Split(_) => Ok(DetachedDockPayload::SplitSubtree(
                    live_entry.workspace.root().clone(),
                )),
                LayoutNode::TabGroup(group) if group.slots.len() > 1 => {
                    Ok(DetachedDockPayload::TabGroup(group.clone()))
                }
                LayoutNode::TabGroup(group) => {
                    let only_slot = group
                        .slots
                        .first()
                        .cloned()
                        .ok_or(LiveTabDragError::Workspace(WorkspaceError::EmptyRoot))?;
                    Ok(DetachedDockPayload::SingleSlot(only_slot))
                }
            };
        }

        if let Some(meta) = &self.unwrapped_nested_meta {
            let slot = TabSlot::nested(
                meta.original_slot_id,
                live_entry.workspace.root().clone(),
                meta.custom_title.clone(),
            );
            return Ok(DetachedDockPayload::SingleSlot(slot));
        }

        if matches!(live_entry.workspace.root(), LayoutNode::Split(_))
            || live_entry.workspace.root().top_level_slot_count() > 1
        {
            let slot = TabSlot::nested(slot_id, live_entry.workspace.root().clone(), None);
            return Ok(DetachedDockPayload::SingleSlot(slot));
        }

        let src_group_id = live_entry
            .workspace
            .root()
            .find_slot_group(slot_id)
            .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
        let slot = live_entry
            .workspace
            .root()
            .find_group(src_group_id)
            .and_then(|g| g.find_slot(slot_id))
            .cloned()
            .ok_or(LiveTabDragError::SlotNotFound(slot_id))?;
        Ok(DetachedDockPayload::SingleSlot(slot))
    }

    fn apply_whole_window_tab_bar_live_dock(
        &mut self,
        mut input: WholeWindowTabBarDockInput,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        let tab_bar_indicator = LiveDockIndicator {
            target_window_id: input.target_window_id,
            target_group_id: input.target_group_id,
            candidate: DockCandidate::TabBarInsert {
                window_id: input.target_window_id,
                target_group_id: input.target_group_id,
                insert_index: input.insert_index,
            },
            indicator_rect: input.target_tab_bar_rect,
            is_nest: false,
        };
        let lifecycle_events = self.apply_live_dock_on_frozen_target(
            &tab_bar_indicator,
            input.live_window_id,
            input.slot_id,
            &mut input.hidden_windows,
            &mut input.shown_windows,
        )?;
        let next_phase = LiveTabDragPhase::DetachedLiveWindow {
            live_window_id: input.live_window_id,
            group_id: input.group_id,
            slot_id: input.slot_id,
            window_bounds: input.new_bounds,
            is_ephemeral_window: input.is_ephemeral_window,
            hover_indicator: Some(tab_bar_indicator.clone()),
        };
        self.phase = Some(next_phase.clone());
        let mut step = LiveTabDragStep::new(
            LiveTabDragAction::MovedLiveWindow {
                window_id: input.live_window_id,
                new_bounds: input.new_bounds,
                indicator: Some(tab_bar_indicator),
            },
            Some(next_phase),
            lifecycle_events,
        );
        step.hidden_windows = input.hidden_windows;
        step.shown_windows = input.shown_windows;
        step.live_dock_applied = true;
        Ok(step)
    }

    fn apply_live_dock_on_frozen_target(
        &mut self,
        indicator: &LiveDockIndicator,
        live_window_id: WindowId,
        slot_id: SlotId,
        hidden_windows: &mut Vec<WindowId>,
        shown_windows: &mut Vec<WindowId>,
    ) -> Result<Vec<WorkspaceLifecycleEvent>, LiveTabDragError> {
        let payload = self.extract_payload_from_live_window(live_window_id, slot_id)?;

        if let Some(frozen) = &self.frozen_target
            && frozen.window_id == indicator.target_window_id
            && let Some(target_win) = self
                .windows
                .iter_mut()
                .find(|w| w.window_id == indicator.target_window_id)
        {
            target_win.workspace = frozen.pre_dock_workspace.clone();
        }

        let Some(target_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == indicator.target_window_id)
        else {
            return Err(LiveTabDragError::WindowNotFound(indicator.target_window_id));
        };

        let target_ws = &mut self.windows[target_idx].workspace;
        let (attached_slot_id, undo_kind, events) = match (payload, &indicator.candidate) {
            (
                DetachedDockPayload::ColorGroup(cg, cg_slots),
                DockCandidate::EdgeSplit {
                    target_group_id,
                    edge,
                    ..
                },
            ) => {
                let (_, first_sid, evs) = target_ws.attach_color_group_as_split(
                    cg,
                    cg_slots,
                    *target_group_id,
                    dock_edge_to_split_direction(*edge),
                )?;
                (first_sid, TopologyChangeKind::Split, evs)
            }
            (
                DetachedDockPayload::ColorGroup(cg, cg_slots),
                DockCandidate::TabBarInsert {
                    target_group_id,
                    insert_index,
                    ..
                },
            ) => {
                let evs = target_ws.attach_color_group_from_transfer(
                    cg,
                    cg_slots,
                    *target_group_id,
                    Some(*insert_index),
                )?;
                let sid = target_ws
                    .root()
                    .find_group(*target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                (sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::ColorGroup(cg, cg_slots),
                DockCandidate::Nest {
                    target_group_id, ..
                },
            ) => {
                let evs = target_ws.attach_color_group_from_transfer(
                    cg,
                    cg_slots,
                    *target_group_id,
                    None,
                )?;
                let sid = target_ws
                    .root()
                    .find_group(*target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                (sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::SingleSlot(slot),
                DockCandidate::EdgeSplit {
                    target_group_id,
                    edge,
                    ..
                },
            ) => {
                let (_, sid, evs) = target_ws.attach_slot_as_split(
                    slot,
                    *target_group_id,
                    dock_edge_to_split_direction(*edge),
                )?;
                (sid, TopologyChangeKind::Split, evs)
            }
            (
                DetachedDockPayload::SingleSlot(slot),
                DockCandidate::Nest {
                    target_group_id,
                    target_slot_id,
                    ..
                },
            ) => {
                let (nested_sid, evs) =
                    target_ws.attach_slot_as_nested(slot, *target_group_id, *target_slot_id)?;
                (nested_sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::SingleSlot(slot),
                DockCandidate::TabBarInsert {
                    target_group_id,
                    insert_index,
                    ..
                },
            ) => {
                let evs = target_ws.attach_tab_from_transfer(
                    slot,
                    *target_group_id,
                    Some(*insert_index),
                )?;
                let sid = target_ws
                    .root()
                    .find_group(*target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                (sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::TabGroup(source_group),
                DockCandidate::TabBarInsert {
                    target_group_id,
                    insert_index,
                    ..
                },
            ) => {
                let (sid, evs) = target_ws.attach_tab_group_flattened_from_transfer(
                    source_group,
                    *target_group_id,
                    Some(*insert_index),
                )?;
                (sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::TabGroup(source_group),
                DockCandidate::EdgeSplit {
                    target_group_id,
                    edge,
                    ..
                },
            ) => {
                let (_, sid, evs) = target_ws.attach_subtree_as_split(
                    LayoutNode::TabGroup(source_group),
                    *target_group_id,
                    dock_edge_to_split_direction(*edge),
                )?;
                (sid, TopologyChangeKind::Split, evs)
            }
            (
                DetachedDockPayload::TabGroup(source_group),
                DockCandidate::Nest {
                    target_group_id,
                    target_slot_id,
                    ..
                },
            ) => {
                let nested_slot =
                    TabSlot::nested(slot_id, LayoutNode::TabGroup(source_group), None);
                let (nested_sid, evs) = target_ws.attach_slot_as_nested(
                    nested_slot,
                    *target_group_id,
                    *target_slot_id,
                )?;
                (nested_sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::SplitSubtree(subtree),
                DockCandidate::EdgeSplit {
                    target_group_id,
                    edge,
                    ..
                },
            ) => {
                let (_, sid, evs) = target_ws.attach_subtree_as_split(
                    subtree,
                    *target_group_id,
                    dock_edge_to_split_direction(*edge),
                )?;
                (sid, TopologyChangeKind::Split, evs)
            }
            (
                DetachedDockPayload::SplitSubtree(subtree),
                DockCandidate::TabBarInsert {
                    target_group_id,
                    insert_index,
                    ..
                },
            ) => {
                let nested_slot = TabSlot::nested(slot_id, subtree, None);
                let evs = target_ws.attach_tab_from_transfer(
                    nested_slot,
                    *target_group_id,
                    Some(*insert_index),
                )?;
                let sid = target_ws
                    .root()
                    .find_group(*target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                (sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                DetachedDockPayload::SplitSubtree(subtree),
                DockCandidate::Nest {
                    target_group_id,
                    target_slot_id,
                    ..
                },
            ) => {
                let nested_slot = TabSlot::nested(slot_id, subtree, None);
                let (nested_sid, evs) = target_ws.attach_slot_as_nested(
                    nested_slot,
                    *target_group_id,
                    *target_slot_id,
                )?;
                (nested_sid, TopologyChangeKind::DockWithinWindow, evs)
            }
            (
                _,
                DockCandidate::RootEdge { .. }
                | DockCandidate::NoOp
                | DockCandidate::TearOut
                | DockCandidate::UpgradeToWindowMove { .. },
            ) => {
                return Err(LiveTabDragError::UnsupportedDockCandidate(
                    indicator.candidate.clone(),
                ));
            }
        };

        if let Some(live_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == live_window_id)
        {
            let entry = self.windows.remove(live_idx);
            self.hidden_windows.push(entry);
            hidden_windows.push(live_window_id);
            shown_windows.retain(|&id| id != live_window_id);
        }

        self.active_live_dock = Some(ActiveLiveDockState {
            indicator: indicator.clone(),
            attached_slot_id,
            live_window_id,
            undo_kind,
        });
        Ok(events)
    }

    fn revert_active_live_dock(&mut self, shown_windows: &mut Vec<WindowId>) {
        let Some(active) = self.active_live_dock.take() else {
            return;
        };
        if let Some(frozen) = &self.frozen_target
            && frozen.window_id == active.indicator.target_window_id
            && let Some(target_win) = self
                .windows
                .iter_mut()
                .find(|w| w.window_id == active.indicator.target_window_id)
        {
            target_win.workspace = frozen.pre_dock_workspace.clone();
        }
        if let Some(pos) = self
            .hidden_windows
            .iter()
            .position(|h| h.window_id == active.live_window_id)
        {
            let restored = self.hidden_windows.remove(pos);
            self.windows.insert(0, restored);
            if !shown_windows.contains(&active.live_window_id) {
                shown_windows.push(active.live_window_id);
            }
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn reattach_into_tab_strip(
        &mut self,
        live_window_id: WindowId,
        slot_id: SlotId,
        target_window_id: WindowId,
        target_group_id: NodeId,
        insert_index: usize,
        target_tab_bar_rect: LayoutRect,
        target_is_vertical: bool,
    ) -> Result<LiveTabDragStep, LiveTabDragError> {
        let payload = self.extract_payload_from_live_window(live_window_id, slot_id)?;

        let mut hidden_windows = Vec::new();
        if let Some(live_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == live_window_id)
        {
            let live_entry = self.windows.remove(live_idx);
            self.hidden_windows.push(live_entry);
            hidden_windows.push(live_window_id);
        }

        let Some(target_idx) = self
            .windows
            .iter()
            .position(|w| w.window_id == target_window_id)
        else {
            return Err(LiveTabDragError::WindowNotFound(target_window_id));
        };

        let (attached_slot_id, events) = match payload {
            DetachedDockPayload::ColorGroup(cg, cg_slots) => {
                let attach_events = self.windows[target_idx]
                    .workspace
                    .attach_color_group_from_transfer(
                        cg,
                        cg_slots,
                        target_group_id,
                        Some(insert_index),
                    )?;
                let first_sid = attach_events
                    .iter()
                    .find_map(|ev| match ev {
                        WorkspaceLifecycleEvent::AttachedFromTransfer { slot_id, .. } => {
                            Some(*slot_id)
                        }
                        _ => None,
                    })
                    .unwrap_or(slot_id);
                let new_cg_id = self.windows[target_idx]
                    .workspace
                    .root()
                    .find_group(target_group_id)
                    .and_then(|g| g.find_slot(first_sid))
                    .and_then(|s| s.color_group_id);
                self.dragged_color_group = new_cg_id;
                (first_sid, attach_events)
            }
            DetachedDockPayload::SingleSlot(detached_slot) => {
                let attach_events = self.windows[target_idx]
                    .workspace
                    .attach_tab_from_transfer(detached_slot, target_group_id, Some(insert_index))?;
                let attached_sid = self.windows[target_idx]
                    .workspace
                    .root()
                    .find_group(target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                self.unwrapped_nested_meta = None;
                (attached_sid, attach_events)
            }
            DetachedDockPayload::TabGroup(source_group) => {
                let (attached_sid, attach_events) = self.windows[target_idx]
                    .workspace
                    .attach_tab_group_flattened_from_transfer(
                        source_group,
                        target_group_id,
                        Some(insert_index),
                    )?;
                self.unwrapped_nested_meta = None;
                (attached_sid, attach_events)
            }
            DetachedDockPayload::SplitSubtree(subtree) => {
                let nested_slot = TabSlot::nested(slot_id, subtree, None);
                let attach_events = self.windows[target_idx]
                    .workspace
                    .attach_tab_from_transfer(nested_slot, target_group_id, Some(insert_index))?;
                let attached_sid = self.windows[target_idx]
                    .workspace
                    .root()
                    .find_group(target_group_id)
                    .and_then(|g| g.active_slot)
                    .unwrap_or(slot_id);
                self.unwrapped_nested_meta = None;
                (attached_sid, attach_events)
            }
        };

        let actual_index = self.windows[target_idx]
            .workspace
            .root()
            .find_group(target_group_id)
            .and_then(|g| g.slot_index(attached_slot_id))
            .unwrap_or(insert_index);
        self.promote_window_to_top(target_window_id);

        let next_phase = LiveTabDragPhase::AttachedInTabStrip {
            window_id: target_window_id,
            group_id: target_group_id,
            slot_id: attached_slot_id,
            insert_index: actual_index,
            tab_bar_rect: target_tab_bar_rect,
            is_vertical: target_is_vertical,
        };
        if self.dragged_color_group.is_none() {
            self.reset_slow_drag_for_group(target_window_id, target_group_id, attached_slot_id);
        }
        self.phase = Some(next_phase.clone());

        let mut step = LiveTabDragStep::new(
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id: live_window_id,
                target_window_id,
                target_group_id,
                slot_id: attached_slot_id,
                insert_index: actual_index,
                target_tab_bar_rect,
            },
            Some(next_phase),
            events,
        );
        step.hidden_windows = hidden_windows;
        Ok(step)
    }

    pub fn set_window_accepts_dock_drop(
        &mut self,
        window_id: WindowId,
        accepts_dock_drop: bool,
    ) -> Option<LiveTabDragStep> {
        for entry in &mut self.windows {
            if entry.window_id == window_id {
                entry.accepts_dock_drop = accepts_dock_drop;
            }
        }
        for entry in &mut self.hidden_windows {
            if entry.window_id == window_id {
                entry.accepts_dock_drop = accepts_dock_drop;
            }
        }
        if accepts_dock_drop {
            return None;
        }
        let active_matches = self
            .active_live_dock
            .as_ref()
            .is_some_and(|a| a.indicator.target_window_id == window_id);
        let preview_matches = self
            .active_content_preview
            .as_ref()
            .is_some_and(|p| p.target_window_id == window_id);
        let hover_matches = matches!(
            self.phase.as_ref(),
            Some(LiveTabDragPhase::DetachedLiveWindow {
                hover_indicator: Some(ind),
                ..
            }) if ind.target_window_id == window_id
        );
        if !active_matches && !preview_matches && !hover_matches {
            if self
                .frozen_target
                .as_ref()
                .is_some_and(|f| f.window_id == window_id)
            {
                self.frozen_target = None;
                self.pending_dwell = None;
            }
            return None;
        }
        let mut shown_windows = Vec::new();
        if active_matches {
            self.revert_active_live_dock(&mut shown_windows);
        }
        if preview_matches {
            self.active_content_preview = None;
        }
        self.frozen_target = None;
        self.pending_dwell = None;
        if let Some(LiveTabDragPhase::DetachedLiveWindow {
            live_window_id,
            group_id,
            slot_id,
            window_bounds,
            is_ephemeral_window,
            ..
        }) = self.phase.clone()
        {
            let next_phase = LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                group_id,
                slot_id,
                window_bounds,
                is_ephemeral_window,
                hover_indicator: None,
            };
            self.phase = Some(next_phase.clone());
            let mut step = LiveTabDragStep::new(
                LiveTabDragAction::MovedLiveWindow {
                    window_id: live_window_id,
                    new_bounds: window_bounds,
                    indicator: None,
                },
                Some(next_phase),
                Vec::new(),
            );
            step.shown_windows = shown_windows;
            return Some(step);
        }
        None
    }

    pub fn commit(&mut self) -> Result<LiveTabDragStep, LiveTabDragError> {
        let mut reverted_shown_windows = Vec::new();
        if let Some(active) = self.active_live_dock.as_ref() {
            let target_accepts = self
                .windows
                .iter()
                .find(|w| w.window_id == active.indicator.target_window_id)
                .is_some_and(|w| w.accepts_dock_drop);
            if !target_accepts {
                self.revert_active_live_dock(&mut reverted_shown_windows);
                if let Some(LiveTabDragPhase::DetachedLiveWindow {
                    hover_indicator, ..
                }) = self.phase.as_mut()
                {
                    *hover_indicator = None;
                }
            }
        }

        let mut commit_lifecycle_events = Vec::new();
        if let Some(preview) = self.active_content_preview.take() {
            let target_accepts = self
                .windows
                .iter()
                .find(|w| w.window_id == preview.target_window_id)
                .is_some_and(|w| w.accepts_dock_drop);
            if !target_accepts {
                if let Some(LiveTabDragPhase::DetachedLiveWindow {
                    hover_indicator, ..
                }) = self.phase.as_mut()
                {
                    *hover_indicator = None;
                }
            } else if let Some(LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                slot_id,
                ..
            }) = self.phase.as_ref()
            {
                let (live_window_id, slot_id) = (*live_window_id, *slot_id);
                let mut commit_hidden = Vec::new();
                let mut commit_shown = Vec::new();
                commit_lifecycle_events = self.apply_live_dock_on_frozen_target(
                    &preview,
                    live_window_id,
                    slot_id,
                    &mut commit_hidden,
                    &mut commit_shown,
                )?;
            }
        }

        let Some(phase) = self.phase.take() else {
            return Ok(LiveTabDragStep::new(
                LiveTabDragAction::None,
                None,
                Vec::new(),
            ));
        };

        self.frozen_target = None;
        self.pending_dwell = None;
        self.active_content_preview = None;
        let hidden_windows = std::mem::take(&mut self.hidden_windows);
        let cloned_content_origins = std::mem::take(&mut self.cloned_content_origins);
        self.unwrapped_nested_meta = None;
        let slow_drag_outcome = self.slow_drag_group.take().and_then(|sm| sm.resolve_drop());
        self.slow_drag_strip_baseline = None;
        self.last_slow_drag_outcome = None;
        self.last_created_color_group_id = None;

        let collect_destroyed = |active_window_id: WindowId| -> Vec<WindowId> {
            let mut destroyed = Vec::new();
            for hidden in &hidden_windows {
                if hidden.window_id != active_window_id && !destroyed.contains(&hidden.window_id) {
                    destroyed.push(hidden.window_id);
                }
            }
            destroyed
        };

        if let Some(active) = self.active_live_dock.take() {
            self.record_commit_topology_undo(active.indicator.target_window_id, active.undo_kind);
            let mut step = LiveTabDragStep::new(
                LiveTabDragAction::CommittedEdgeOrNestDock {
                    destroyed_window_id: active.live_window_id,
                    target_window_id: active.indicator.target_window_id,
                    target_group_id: active.indicator.target_group_id,
                    candidate: active.indicator.candidate,
                    slot_id: active.attached_slot_id,
                },
                None,
                commit_lifecycle_events,
            );
            step.destroyed_windows = collect_destroyed(active.indicator.target_window_id);
            step.cloned_content_origins = cloned_content_origins;
            return Ok(step);
        }

        match &phase {
            LiveTabDragPhase::AttachedInTabStrip {
                window_id,
                group_id,
                slot_id,
                ..
            } => {
                let (window_id, slot_id) = (*window_id, *slot_id);
                self.last_slow_drag_outcome = slow_drag_outcome;
                if let Some(
                    outcome @ (SlowDragDropOutcome::FormNewColorGroup { .. }
                    | SlowDragDropOutcome::JoinColorGroup { .. }
                    | SlowDragDropOutcome::LeaveColorGroup { .. }),
                ) = slow_drag_outcome
                    && let Some(win) = self.windows.iter_mut().find(|w| w.window_id == window_id)
                {
                    let (default_title, default_color) =
                        win.workspace.root().find_group(*group_id).map_or_else(
                            || next_default_color_group_style(0),
                            |g| next_default_color_group_style(g.color_groups.len()),
                        );
                    let committed_cg = win.workspace.apply_slow_drag_drop_outcome(
                        *group_id,
                        outcome,
                        default_title,
                        default_color,
                    )?;
                    if matches!(outcome, SlowDragDropOutcome::FormNewColorGroup { .. }) {
                        self.last_created_color_group_id = committed_cg;
                    }
                }
                self.record_commit_topology_undo(window_id, TopologyChangeKind::DockWithinWindow);
                let mut step = LiveTabDragStep::new(
                    LiveTabDragAction::CommittedInPlace {
                        active_window_id: window_id,
                        slot_id,
                    },
                    None,
                    Vec::new(),
                );
                step.destroyed_windows = collect_destroyed(window_id);
                step.cloned_content_origins = cloned_content_origins;
                Ok(step)
            }
            LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                slot_id,
                is_ephemeral_window,
                ..
            } => {
                let (live_window_id, slot_id, is_ephemeral_window) =
                    (*live_window_id, *slot_id, *is_ephemeral_window);
                if self.last_alt_held
                    && is_ephemeral_window
                    && self
                        .find_hover_target_window(live_window_id, self.last_cursor, true)
                        .is_some()
                {
                    self.hidden_windows = hidden_windows;
                    self.phase = Some(phase);
                    return Ok(self.cancel());
                }
                let mut step = LiveTabDragStep::new(
                    LiveTabDragAction::CommittedInPlace {
                        active_window_id: live_window_id,
                        slot_id,
                    },
                    None,
                    Vec::new(),
                );
                step.shown_windows = reverted_shown_windows;
                step.destroyed_windows = collect_destroyed(live_window_id);
                step.cloned_content_origins = cloned_content_origins;
                Ok(step)
            }
        }
    }

    fn record_commit_topology_undo(
        &mut self,
        target_window_id: WindowId,
        kind: TopologyChangeKind,
    ) {
        let Some(baseline) = self
            .baseline_windows
            .iter()
            .find(|b| b.entry.window_id == target_window_id)
        else {
            return;
        };
        let Some(current) = self
            .windows
            .iter_mut()
            .find(|w| w.window_id == target_window_id)
        else {
            return;
        };
        if current.workspace.root() != baseline.entry.workspace.root() {
            current.workspace.record_external_topology_undo(
                baseline.entry.workspace.root().clone(),
                baseline.entry.workspace.focused_group_id(),
                kind,
            );
        }
    }

    pub fn cancel(&mut self) -> LiveTabDragStep {
        let _ = self.phase.take();
        self.frozen_target = None;
        self.pending_dwell = None;
        self.active_live_dock = None;
        self.active_content_preview = None;
        self.unwrapped_nested_meta = None;
        self.slow_drag_group = None;
        self.slow_drag_strip_baseline = None;
        self.last_slow_drag_outcome = None;
        self.last_created_color_group_id = None;

        let baseline_ids: HashSet<WindowId> = self
            .baseline_windows
            .iter()
            .map(|b| b.entry.window_id)
            .collect();
        let mut seen_temp: HashSet<WindowId> = HashSet::new();
        let mut destroyed_temp_windows = Vec::new();
        for id in self
            .windows
            .iter()
            .map(|w| w.window_id)
            .chain(self.hidden_windows.iter().map(|h| h.window_id))
        {
            if !baseline_ids.contains(&id) && seen_temp.insert(id) {
                destroyed_temp_windows.push(id);
            }
        }

        let mut shown_windows = Vec::new();
        for hidden in &self.hidden_windows {
            if baseline_ids.contains(&hidden.window_id)
                && !shown_windows.contains(&hidden.window_id)
            {
                shown_windows.push(hidden.window_id);
            }
        }

        self.windows = self
            .baseline_windows
            .iter()
            .map(|b| b.entry.clone())
            .collect();
        let restored_window_ids = self.windows.iter().map(|w| w.window_id).collect();
        self.ephemeral_windows.clear();
        self.hidden_windows.clear();

        let mut step = LiveTabDragStep::new(
            LiveTabDragAction::RolledBack {
                restored_window_ids,
                destroyed_temp_windows,
            },
            None,
            Vec::new(),
        );
        step.shown_windows = shown_windows;
        step
    }

    fn promote_window_to_top(&mut self, id: WindowId) {
        if let Some(idx) = self.windows.iter().position(|w| w.window_id == id) {
            if idx > 0 {
                let entry = self.windows.remove(idx);
                self.windows.insert(0, entry);
            }
        }
    }

    fn reset_slow_drag_for_group(
        &mut self,
        window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
    ) {
        if self.whole_window_drag || self.dragged_color_group.is_some() {
            self.slow_drag_group = None;
            self.slow_drag_strip_baseline = None;
            return;
        }
        let Some(win) = self.window(window_id) else {
            self.slow_drag_group = None;
            self.slow_drag_strip_baseline = None;
            return;
        };
        let Some(slot) = win
            .workspace
            .root()
            .find_group(group_id)
            .and_then(|g| g.find_slot(slot_id))
        else {
            self.slow_drag_group = None;
            self.slow_drag_strip_baseline = None;
            return;
        };
        let snapshot = capture_window_snapshot(win);
        let Some(gh) = snapshot.groups.into_iter().find(|g| g.group_id == group_id) else {
            self.slow_drag_group = None;
            self.slow_drag_strip_baseline = None;
            return;
        };
        self.slow_drag_group = Some(SlowDragGroupStateMachine::new(
            slot_id,
            slot.pinned,
            slot.color_group_id,
            if gh.is_vertical_strip {
                TabStripMainAxis::Vertical
            } else {
                TabStripMainAxis::Horizontal
            },
        ));
        self.slow_drag_strip_baseline = Some(SlowDragStripBaseline {
            window_id,
            group_id,
            tab_cards: gh.tab_cards,
            is_vertical: gh.is_vertical_strip,
        });
    }

    fn update_slow_drag_group_in_strip(
        &mut self,
        window_id: WindowId,
        group_id: NodeId,
        tab_bar_rect: LayoutRect,
        cursor: Point2D,
        now_ms: u64,
    ) {
        if self.whole_window_drag || self.dragged_color_group.is_some() {
            return;
        }
        if !tab_bar_rect.contains(cursor) {
            if let Some(sm) = &mut self.slow_drag_group {
                sm.reset();
            }
            return;
        }
        let Some(baseline) = self.slow_drag_strip_baseline.as_ref() else {
            return;
        };
        if baseline.window_id != window_id || baseline.group_id != group_id {
            return;
        }
        let Some(win) = self.windows.iter().find(|w| w.window_id == window_id) else {
            return;
        };
        let Some(group) = win.workspace.root().find_group(group_id) else {
            return;
        };
        let is_vertical = baseline.is_vertical;
        let hovered = baseline.tab_cards.iter().find_map(|card| {
            let in_main = if is_vertical {
                cursor.y >= card.rect.y && cursor.y <= card.rect.bottom()
            } else {
                cursor.x >= card.rect.x && cursor.x <= card.rect.right()
            };
            if !in_main {
                return None;
            }
            let target_slot = group.find_slot(card.slot_id)?;
            let slot_index = group.slot_index(card.slot_id)?;
            let (main_axis_start, main_axis_extent) = if is_vertical {
                (card.rect.y as f32, card.rect.height as f32)
            } else {
                (card.rect.x as f32, card.rect.width as f32)
            };
            Some(SlowDragHoverTarget {
                slot_id: card.slot_id,
                pinned: target_slot.pinned,
                color_group_id: target_slot.color_group_id,
                main_axis_start,
                main_axis_extent,
                slot_index,
            })
        });
        if let Some(sm) = &mut self.slow_drag_group {
            let _ = sm.update(cursor.x as f32, cursor.y as f32, hovered, now_ms);
        }
    }

    fn clone_slot_for_detach(&mut self, orig: &TabSlot) -> TabSlot {
        let new_slot_id = SlotId::new(self.next_cloned_id);
        self.next_cloned_id = self.next_cloned_id.saturating_add(1);
        let new_kind = match &orig.kind {
            TabSlotKind::Page(orig_cid) => {
                let new_content = ContentId::new(self.next_cloned_id);
                self.next_cloned_id = self.next_cloned_id.saturating_add(1);
                self.cloned_content_origins.push((new_content, *orig_cid));
                TabSlotKind::Page(new_content)
            }
            TabSlotKind::Nested(sub) => {
                let mut cloned_sub = sub.clone();
                for orig_cid in sub.collect_content_ids() {
                    let new_content = ContentId::new(self.next_cloned_id);
                    self.next_cloned_id = self.next_cloned_id.saturating_add(1);
                    if cloned_sub.replace_content_id(orig_cid, new_content) {
                        self.cloned_content_origins.push((new_content, orig_cid));
                    }
                }
                TabSlotKind::Nested(cloned_sub)
            }
        };
        TabSlot {
            id: new_slot_id,
            kind: new_kind,
            pinned: orig.pinned,
            custom_title: orig.custom_title.clone(),
            color_group_id: None,
        }
    }
}

fn dock_edge_to_split_direction(edge: DockEdge) -> SplitDirection {
    match edge {
        DockEdge::Left => SplitDirection::Left,
        DockEdge::Right => SplitDirection::Right,
        DockEdge::Top => SplitDirection::Up,
        DockEdge::Bottom => SplitDirection::Down,
    }
}

fn capture_window_snapshot(entry: &LiveWindowEntry) -> crate::docking::WindowHitSnapshot {
    let baseline =
        BaselineHitSnapshot::from_workspace(&entry.workspace, entry.bounds, entry.metrics.clone());
    baseline
        .windows
        .into_iter()
        .next()
        .unwrap_or_else(|| crate::docking::WindowHitSnapshot {
            window_id: entry.window_id,
            native_handle: entry.native_handle,
            bounds: entry.bounds,
            groups: Vec::new(),
        })
}

fn vertical_distance_from_rect(y: f64, rect: LayoutRect) -> f64 {
    if y < rect.y {
        rect.y - y
    } else if y > rect.bottom() {
        y - rect.bottom()
    } else {
        0.0
    }
}

fn horizontal_distance_from_rect(x: f64, rect: LayoutRect) -> f64 {
    if x < rect.x {
        rect.x - x
    } else if x > rect.right() {
        x - rect.right()
    } else {
        0.0
    }
}

fn compute_horizontal_insert_index(group: &GroupHitSnapshot, cursor_x: f64) -> usize {
    for (idx, card) in group.tab_cards.iter().enumerate() {
        if cursor_x < card.rect.x + card.rect.width * 0.5 {
            return idx;
        }
    }
    group.tab_cards.len()
}

fn compute_vertical_insert_index(group: &GroupHitSnapshot, cursor_y: f64) -> usize {
    for (idx, card) in group.tab_cards.iter().enumerate() {
        if cursor_y < card.rect.y + card.rect.height * 0.5 {
            return idx;
        }
    }
    group.tab_cards.len()
}

fn edge_split_indicator_rect(content: LayoutRect, edge: DockEdge) -> LayoutRect {
    match edge {
        DockEdge::Left => {
            LayoutRect::new(content.x, content.y, content.width * 0.5, content.height)
        }
        DockEdge::Right => LayoutRect::new(
            content.x + content.width * 0.5,
            content.y,
            content.width * 0.5,
            content.height,
        ),
        DockEdge::Top => LayoutRect::new(content.x, content.y, content.width, content.height * 0.5),
        DockEdge::Bottom => LayoutRect::new(
            content.x,
            content.y + content.height * 0.5,
            content.width,
            content.height * 0.5,
        ),
    }
}

pub const DEFAULT_TEAR_OUT_SIZE_RATIO: f32 = 0.85;

pub const DEFAULT_TEAR_OUT_MIN_SIZE: (f32, f32) = (480.0, 360.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TearOutWindowSizeSpec {
    pub ratio: f32,
    pub min_size: (f32, f32),
}

impl Default for TearOutWindowSizeSpec {
    fn default() -> Self {
        Self {
            ratio: DEFAULT_TEAR_OUT_SIZE_RATIO,
            min_size: DEFAULT_TEAR_OUT_MIN_SIZE,
        }
    }
}

impl TearOutWindowSizeSpec {
    #[must_use]
    pub const fn new(ratio: f32, min_size: (f32, f32)) -> Self {
        Self { ratio, min_size }
    }

    #[must_use]
    pub fn compute(self, source_window_size: (f32, f32), work_area: WorkAreaRect) -> (f32, f32) {
        compute_tear_out_window_size(source_window_size, work_area, self.min_size, self.ratio)
    }
}

#[must_use]
pub fn compute_tear_out_window_size(
    source_window_size: (f32, f32),
    work_area: WorkAreaRect,
    min_size: (f32, f32),
    ratio: f32,
) -> (f32, f32) {
    let effective_ratio = if ratio.is_finite() && ratio > 0.0 {
        ratio
    } else {
        1.0
    };
    let max_w = (work_area.width > 0).then_some(work_area.width as f32);
    let max_h = (work_area.height > 0).then_some(work_area.height as f32);

    let width = clamp_tear_out_axis(source_window_size.0, min_size.0, max_w, effective_ratio);
    let height = clamp_tear_out_axis(source_window_size.1, min_size.1, max_h, effective_ratio);
    (width, height)
}

fn clamp_tear_out_axis(
    source_extent: f32,
    min_extent: f32,
    work_area_max: Option<f32>,
    ratio: f32,
) -> f32 {
    let safe_min = if min_extent.is_finite() && min_extent > 0.0 {
        min_extent
    } else {
        1.0
    };

    let scaled = if source_extent.is_finite() && source_extent > 0.0 {
        let product = source_extent * ratio;
        if product.is_finite() {
            product
        } else {
            work_area_max.filter(|v| v.is_finite()).unwrap_or(safe_min)
        }
    } else {
        safe_min
    };

    match work_area_max {
        Some(max_extent) if !max_extent.is_finite() => scaled.max(safe_min),
        Some(max_extent) if max_extent < safe_min => max_extent,
        Some(max_extent) => scaled.clamp(safe_min, max_extent),
        None => scaled.max(safe_min),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::WorkspacePolicy;

    fn make_window(
        win_id: u64,
        is_main: bool,
        bounds: LayoutRect,
        content_ids: &[u64],
    ) -> (LiveWindowEntry, Vec<SlotId>) {
        let mut ws = Workspace::new(
            WindowId::new(win_id),
            is_main,
            ContentId::new(content_ids[0]),
            WorkspacePolicy::default(),
        );
        let group_id = ws.root().first_group_id().unwrap();
        let mut slots = vec![ws.root().find_group(group_id).unwrap().slots[0].id];
        for &cid in &content_ids[1..] {
            let sid = ws.add_tab(group_id, ContentId::new(cid), false).unwrap();
            slots.push(sid);
        }
        let entry = LiveWindowEntry::new(
            WindowId::new(win_id),
            is_main,
            bounds,
            ws,
            SnapshotLayoutMetrics::default(),
        );
        (entry, slots)
    }

    #[test]
    fn detach_hysteresis_and_seamless_multi_round_trip_reattach() {
        let (win_a, slots_a) = make_window(
            1,
            true,
            LayoutRect::new(100.0, 100.0, 900.0, 600.0),
            &[10, 20],
        );
        let (win_b, _) = make_window(
            2,
            false,
            LayoutRect::new(1100.0, 100.0, 800.0, 600.0),
            &[30],
        );
        let tab2 = slots_a[1];

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: tab2,
                press_cursor: Point2D::new(600.0, 118.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let step_hyst = session
            .update(Point2D::new(600.0, 156.0), false, false)
            .unwrap();
        assert!(matches!(
            step_hyst.phase,
            Some(LiveTabDragPhase::AttachedInTabStrip { .. })
        ));
        assert_eq!(session.windows().len(), 2);

        let step_detach = session
            .update(Point2D::new(600.0, 180.0), false, false)
            .unwrap();
        let new_win_id = match step_detach.action {
            LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_id,
                new_window_bounds,
                duplicated,
                ..
            } => {
                assert!(!duplicated);
                assert_eq!(new_window_bounds.width, 900.0);
                assert_eq!(new_window_bounds.height, 600.0);
                assert!((new_window_bounds.y - 162.0).abs() < 0.01);
                new_window_id
            }
            other => panic!("expected DetachedToNewLiveWindow, got {:?}", other),
        };
        assert_eq!(session.windows().len(), 3);

        let step_reattach_b = session
            .update(Point2D::new(1250.0, 115.0), false, false)
            .unwrap();
        assert!(matches!(
            step_reattach_b.action,
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == new_win_id && target_window_id == WindowId::new(2)
        ));
        assert_eq!(session.windows().len(), 2);
        assert_eq!(
            session
                .window(WindowId::new(2))
                .unwrap()
                .workspace
                .root()
                .top_level_slot_count(),
            2
        );

        let step_stay = session
            .update(Point2D::new(1250.0, 160.0), false, false)
            .unwrap();
        assert!(matches!(
            step_stay.phase,
            Some(LiveTabDragPhase::AttachedInTabStrip { window_id, .. }) if window_id == WindowId::new(2)
        ));

        let step_detach2 = session
            .update(Point2D::new(1250.0, 190.0), false, false)
            .unwrap();
        assert!(matches!(
            step_detach2.action,
            LiveTabDragAction::DetachedToNewLiveWindow { .. }
        ));
        assert_eq!(session.windows().len(), 3);

        let step_reattach_a = session
            .update(Point2D::new(300.0, 118.0), false, false)
            .unwrap();
        assert!(matches!(
            step_reattach_a.action,
            LiveTabDragAction::ReattachedToTabStrip { target_window_id, .. } if target_window_id == WindowId::new(1)
        ));
        assert_eq!(session.windows().len(), 2);

        let committed = session.commit().unwrap();
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedInPlace { active_window_id, .. } if active_window_id == WindowId::new(1)
        ));
    }

    #[test]
    fn single_tab_window_moves_directly_and_reattaches_into_other_window() {
        let (win_a, slots_a) =
            make_window(1, false, LayoutRect::new(100.0, 100.0, 800.0, 500.0), &[10]);
        let (win_b, _) = make_window(2, true, LayoutRect::new(1000.0, 100.0, 900.0, 600.0), &[20]);

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[0],
                press_cursor: Point2D::new(200.0, 118.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let move_step = session
            .update(Point2D::new(250.0, 200.0), false, false)
            .unwrap();
        assert!(matches!(
            move_step.action,
            LiveTabDragAction::StartedSingleTabWindowMove { window_id, .. } if window_id == WindowId::new(1)
        ));
        assert_eq!(session.windows().len(), 2);

        let reattach = session
            .update(Point2D::new(1150.0, 118.0), false, false)
            .unwrap();
        assert!(matches!(
            reattach.action,
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == WindowId::new(1) && target_window_id == WindowId::new(2)
        ));
        assert_eq!(session.windows().len(), 1);
    }

    #[test]
    fn cancel_atomically_rolls_back_after_detach_and_reattach() {
        let (win_a, slots_a) = make_window(
            1,
            true,
            LayoutRect::new(100.0, 100.0, 900.0, 600.0),
            &[10, 20],
        );
        let (win_b, _) = make_window(
            2,
            false,
            LayoutRect::new(1100.0, 100.0, 800.0, 600.0),
            &[30],
        );
        let tab2 = slots_a[1];

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: tab2,
                press_cursor: Point2D::new(600.0, 118.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let _ = session
            .update(Point2D::new(600.0, 220.0), false, false)
            .unwrap();
        assert_eq!(session.windows().len(), 3);

        let rolled = session.cancel();
        assert!(matches!(
            rolled.action,
            LiveTabDragAction::RolledBack { ref destroyed_temp_windows, .. } if destroyed_temp_windows.len() == 1
        ));
        assert_eq!(session.windows().len(), 2);
        assert_eq!(
            session
                .window(WindowId::new(1))
                .unwrap()
                .workspace
                .root()
                .top_level_slot_count(),
            2
        );
    }

    #[test]
    fn edge_split_and_alt_nest_indicators_commit_cleanly() {
        let (win_a, slots_a) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);
        let (win_b, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[30]);

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(500.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let _ = session
            .update(Point2D::new(500.0, 120.0), false, false)
            .unwrap();
        let edge_step = session
            .update(Point2D::new(1660.0, 300.0), false, false)
            .unwrap();
        assert!(matches!(
            edge_step.action,
            LiveTabDragAction::MovedLiveWindow {
                indicator: Some(LiveDockIndicator {
                    target_window_id,
                    is_nest: false,
                    candidate: DockCandidate::EdgeSplit { edge: DockEdge::Right, .. },
                    ..
                }),
                ..
            } if target_window_id == WindowId::new(2)
        ));
        assert!(!edge_step.live_dock_applied);
        assert!(edge_step.dim_dragged_window);
        assert!(session.should_dim_dragged_window());
        assert!(edge_step.hidden_windows.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .unwrap()
                .workspace
                .root()
                .collect_group_ids()
                .len(),
            1
        );

        let committed = session.commit().unwrap();
        assert!(!committed.dim_dragged_window);
        assert!(!session.should_dim_dragged_window());
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock { target_window_id, .. } if target_window_id == WindowId::new(2)
        ));
        assert_eq!(session.windows().len(), 2);
        assert_eq!(
            session
                .window(WindowId::new(2))
                .unwrap()
                .workspace
                .root()
                .collect_group_ids()
                .len(),
            2
        );
    }

    #[test]
    fn maximized_source_restores_normal_bounds_and_ctrl_duplicates() {
        let (mut win_a, slots_a) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 1920.0, 1040.0),
            &[10, 20],
        );
        win_a = win_a.with_normal_bounds(LayoutRect::new(120.0, 80.0, 1024.0, 720.0));

        let mut session = LiveTabDragSession::begin(
            vec![win_a],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(1200.0, 18.0),
                duplicate_requested: true,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let detached = session
            .update(Point2D::new(1200.0, 120.0), true, false)
            .unwrap();
        match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_bounds,
                duplicated,
                ..
            } => {
                assert!(duplicated);
                assert_eq!(new_window_bounds.width, 1024.0);
                assert_eq!(new_window_bounds.height, 720.0);
            }
            other => panic!("expected DetachedToNewLiveWindow, got {:?}", other),
        }
        assert_eq!(
            session
                .window(WindowId::new(1))
                .unwrap()
                .workspace
                .root()
                .top_level_slot_count(),
            2
        );
        assert_eq!(session.windows().len(), 2);
    }

    #[test]
    fn same_window_cross_group_direct_tab_bar_merge_selects_insert_index() {
        let mut ws = Workspace::new(
            WindowId::new(1),
            true,
            ContentId::new(10),
            WorkspacePolicy::default(),
        );
        let left_group = ws.focused_group_id();
        let tab_a1 = ws.root().find_group(left_group).unwrap().slots[0].id;
        let _tab_a2 = ws.add_tab(left_group, ContentId::new(11), false).unwrap();
        let (right_group, _, _) = ws
            .split_group(left_group, crate::SplitDirection::Right, ContentId::new(20))
            .unwrap();
        let _tab_b2 = ws.add_tab(right_group, ContentId::new(21), false).unwrap();

        let win = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 1000.0, 600.0),
            ws,
            SnapshotLayoutMetrics::default(),
        );

        let mut session = LiveTabDragSession::begin(
            vec![win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: tab_a1,
                press_cursor: Point2D::new(80.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let step = session
            .update(Point2D::new(760.0, 18.0), false, false)
            .unwrap();
        match step.action {
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                target_group_id,
                insert_index,
                ..
            } => {
                assert_eq!(target_window_id, WindowId::new(1));
                assert_eq!(target_group_id, right_group);
                assert!(insert_index <= 2);
            }
            LiveTabDragAction::ReorderedInTabStrip {
                window_id,
                group_id,
                insert_index,
                ..
            } => {
                assert_eq!(window_id, WindowId::new(1));
                assert_eq!(group_id, right_group);
                assert!(insert_index <= 2);
            }
            other => panic!("expected direct cross-group tab bar merge, got {other:?}"),
        }

        assert_eq!(session.windows().len(), 1);
        let ws_after = &session.window(WindowId::new(1)).unwrap().workspace;
        assert_eq!(
            ws_after.root().find_group(left_group).unwrap().slots.len(),
            1
        );
        assert_eq!(
            ws_after.root().find_group(right_group).unwrap().slots.len(),
            3
        );
    }

    #[test]
    fn cross_window_tab_bar_magnetic_snap_within_8dp_reattaches() {
        let (win_a, slots_a) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 100.0, 800.0, 600.0),
            &[10, 20],
        );
        let (win_b, _) = make_window(
            2,
            false,
            LayoutRect::new(900.0, 100.0, 800.0, 600.0),
            &[30, 40],
        );

        let policy = DragPolicy {
            tab_reattach_margin: 8.0,
            ..DragPolicy::default()
        };

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(450.0, 118.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            policy,
        )
        .unwrap();

        let detached = session
            .update(Point2D::new(450.0, 240.0), false, false)
            .unwrap();
        assert!(matches!(
            detached.action,
            LiveTabDragAction::DetachedToNewLiveWindow { .. }
        ));

        let snapped = session
            .update(Point2D::new(1250.0, 94.0), false, false)
            .unwrap();
        assert!(matches!(
            snapped.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == WindowId::new(2)
        ));
        assert_eq!(session.windows().len(), 2);
        assert_eq!(
            session
                .window(WindowId::new(2))
                .unwrap()
                .workspace
                .root()
                .top_level_slot_count(),
            3
        );
    }
    #[test]
    fn vertical_strip_main_axis_mirroring_reorders_tears_out_and_reattaches() {
        let policy = WorkspacePolicy {
            vertical_tabs: true,
            vertical_strip_pinned: true,
            vertical_strip_width_dp: 240.0,
            ..WorkspacePolicy::default()
        };

        let mut ws = Workspace::new(WindowId::new(1), true, ContentId::new(101), policy);
        let g = ws.focused_group_id();
        let s1 = ws.root().find_group(g).unwrap().slots[0].id;
        let s2 = ws.add_tab(g, ContentId::new(102), false).unwrap();
        let s3 = ws.add_tab(g, ContentId::new(103), false).unwrap();
        let _ = s1;

        let entry = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 1280.0, 800.0),
            ws,
            SnapshotLayoutMetrics::default(),
        );
        let mut session = LiveTabDragSession::begin(
            vec![entry],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: s1,
                press_cursor: Point2D::new(100.0, 50.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 2,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let reordered = session
            .update(Point2D::new(100.0, 120.0), false, false)
            .unwrap();
        assert!(matches!(
            reordered.action,
            LiveTabDragAction::ReorderedInTabStrip { .. }
        ));

        let hyster = session
            .update(Point2D::new(260.0, 120.0), false, false)
            .unwrap();
        assert!(matches!(
            hyster.phase,
            Some(LiveTabDragPhase::AttachedInTabStrip {
                is_vertical: true,
                ..
            })
        ));
        let _ = hyster;

        let detached = session
            .update(Point2D::new(280.0, 120.0), false, false)
            .unwrap();
        assert!(matches!(
            detached.action,
            LiveTabDragAction::DetachedToNewLiveWindow { .. }
        ));

        let reattached = session
            .update(Point2D::new(246.0, 80.0), false, false)
            .unwrap();
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip { .. }
        ));
        let _ = (s2, s3);
    }

    #[test]
    fn vertical_strip_same_window_edge_dock_creates_split_pane() {
        let policy = WorkspacePolicy {
            vertical_tabs: true,
            ..WorkspacePolicy::default()
        };
        let mut ws = Workspace::new(WindowId::new(1), true, ContentId::new(101), policy);
        let g = ws.focused_group_id();
        let s1 = ws.root().find_group(g).unwrap().slots[0].id;
        let _s2 = ws.add_tab(g, ContentId::new(102), false).unwrap();

        let entry = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 1200.0, 800.0),
            ws,
            SnapshotLayoutMetrics::default(),
        );
        let mut session = LiveTabDragSession::begin(
            vec![entry],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: s1,
                press_cursor: Point2D::new(100.0, 50.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 2,
            },
            DragPolicy::default(),
        )
        .unwrap();

        let _ = session
            .update(Point2D::new(320.0, 100.0), false, false)
            .unwrap();
        let hovered = session
            .update(Point2D::new(1170.0, 400.0), false, false)
            .unwrap();
        assert!(matches!(
            hovered.action,
            LiveTabDragAction::MovedLiveWindow {
                indicator: Some(LiveDockIndicator {
                    candidate: DockCandidate::EdgeSplit {
                        edge: DockEdge::Right,
                        ..
                    },
                    ..
                }),
                ..
            }
        ));
        let committed = session.commit().unwrap();
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock { .. }
        ));
        assert!(matches!(
            session.window(WindowId::new(1)).unwrap().workspace.root(),
            crate::tree::LayoutNode::Split(_)
        ));
    }

    #[test]
    fn color_group_header_drag_reorders_detaches_and_docks_whole_group() {
        let policy = WorkspacePolicy {
            vertical_tabs: true,
            ..WorkspacePolicy::default()
        };
        let mut ws = Workspace::new(WindowId::new(1), true, ContentId::new(101), policy);
        let g = ws.focused_group_id();
        let s2 = ws.add_tab(g, ContentId::new(102), false).unwrap();
        let s3 = ws.add_tab(g, ContentId::new(103), false).unwrap();
        let cg = ws
            .create_color_group(g, &[s2, s3], "Work", crate::tree::TabGroupColor::Blue)
            .unwrap();

        let entry = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 1200.0, 800.0),
            ws,
            SnapshotLayoutMetrics::default(),
        );
        let mut session = LiveTabDragSession::begin_color_group(
            vec![entry],
            WindowId::new(1),
            cg,
            Point2D::new(100.0, 80.0),
            2,
            DragPolicy::default(),
        )
        .unwrap();

        let detached = session
            .update(Point2D::new(300.0, 80.0), false, false)
            .unwrap();
        let new_win_id = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        assert_eq!(
            session
                .window(new_win_id)
                .unwrap()
                .workspace
                .root()
                .top_level_slot_count(),
            2
        );

        let _ = session
            .update(Point2D::new(1170.0, 400.0), false, false)
            .unwrap();
        let committed = session.commit().unwrap();
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock { .. }
        ));
        let main_ws = &session.window(WindowId::new(1)).unwrap().workspace;
        assert!(matches!(main_ws.root(), crate::tree::LayoutNode::Split(_)));
        assert_eq!(main_ws.root().top_level_slot_count(), 3);
    }

    #[test]
    fn compute_tear_out_window_size_scales_and_clamps_normally() {
        let work_area = WorkAreaRect::new(0, 0, 1920, 1040);
        let size = compute_tear_out_window_size((1200.0, 800.0), work_area, (480.0, 360.0), 0.75);
        assert_eq!(size, (900.0, 600.0));

        let small = compute_tear_out_window_size((500.0, 400.0), work_area, (480.0, 360.0), 0.5);
        assert_eq!(small, (480.0, 360.0));

        let oversized =
            compute_tear_out_window_size((2400.0, 1500.0), work_area, (480.0, 360.0), 0.9);
        assert_eq!(oversized, (1920.0, 1040.0));

        let spec = TearOutWindowSizeSpec::default();
        assert_eq!(spec.compute((1000.0, 800.0), work_area), (850.0, 680.0));
    }

    #[test]
    fn compute_tear_out_window_size_handles_nan_negative_and_tiny_work_area() {
        let tiny_work_area = WorkAreaRect::new(0, 0, 320, 240);
        let tiny_size =
            compute_tear_out_window_size((1200.0, 800.0), tiny_work_area, (480.0, 360.0), 0.8);
        assert_eq!(tiny_size, (320.0, 240.0));

        let normal_work_area = WorkAreaRect::new(-1920, 0, 1920, 1080);
        let sanitized = compute_tear_out_window_size(
            (f32::NAN, -200.0),
            normal_work_area,
            (-10.0, f32::INFINITY),
            f32::NAN,
        );
        assert_eq!(sanitized, (1.0, 1.0));

        let overflowed =
            compute_tear_out_window_size((f32::MAX, 600.0), normal_work_area, (480.0, 360.0), -0.5);
        assert_eq!(overflowed, (1920.0, 600.0));

        let invalid_work_area = WorkAreaRect::new(0, 0, 0, -100);
        let fallback =
            compute_tear_out_window_size((1000.0, 200.0), invalid_work_area, (480.0, 360.0), 0.8);
        assert_eq!(fallback, (800.0, 360.0));
    }

    #[test]
    fn detach_nested_split_with_node_id_1_unwraps_cleanly_and_cross_window_docks_without_collision()
    {
        let mut ws_a = Workspace::new(
            WindowId::new(1),
            true,
            ContentId::new(10),
            WorkspacePolicy::default(),
        );
        let ga = ws_a.focused_group_id();
        let nested_body = LayoutNode::Split(crate::tree::SplitNode::new_equal(
            NodeId::new(1),
            crate::tree::SplitOrientation::Horizontal,
            vec![
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId::new(2),
                    vec![TabSlot::page(SlotId::new(1), ContentId::new(21))],
                )),
                LayoutNode::TabGroup(TabGroupNode::new(
                    NodeId::new(3),
                    vec![TabSlot::page(SlotId::new(2), ContentId::new(22))],
                )),
            ],
        ));
        let nested_slot_id = SlotId::new(50);
        ws_a.attach_tab_from_transfer(
            TabSlot::nested(nested_slot_id, nested_body, Some("SplitDesk".to_string())),
            ga,
            None,
        )
        .expect("attach nested desk into source window");
        let mut raw_tree = ws_a.root().clone();
        if let LayoutNode::TabGroup(g) = &mut raw_tree {
            g.slots.push(TabSlot::nested(
                SlotId::new(99),
                LayoutNode::Split(crate::tree::SplitNode::new_equal(
                    NodeId::new(91),
                    crate::tree::SplitOrientation::Horizontal,
                    vec![
                        LayoutNode::TabGroup(TabGroupNode::new(
                            NodeId::new(92),
                            vec![TabSlot::page(SlotId::new(93), ContentId::new(31))],
                        )),
                        LayoutNode::TabGroup(TabGroupNode::new(
                            NodeId::new(94),
                            vec![TabSlot::page(SlotId::new(95), ContentId::new(32))],
                        )),
                    ],
                )),
                Some("Desk2".to_string()),
            ));
        }
        let ws_a =
            Workspace::from_tree(WindowId::new(1), true, raw_tree, WorkspacePolicy::default())
                .expect("valid ws_a");

        let (win_b, _) = make_window(2, false, LayoutRect::new(1000.0, 0.0, 800.0, 600.0), &[100]);
        let win_a = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(0.0, 0.0, 900.0, 600.0),
            ws_a,
            SnapshotLayoutMetrics::default(),
        );

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: SlotId::new(99),
                press_cursor: Point2D::new(700.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin nested detach session");

        let detached = session
            .update_with_context(
                Point2D::new(700.0, 140.0),
                false,
                false,
                10,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach nested split");
        let new_win_id = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_id,
                ref content_ids,
                ..
            } => {
                assert_eq!(content_ids, &vec![ContentId::new(31), ContentId::new(32)]);
                new_window_id
            }
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        let new_ws = &session
            .window(new_win_id)
            .expect("new detached window")
            .workspace;
        assert!(matches!(new_ws.root(), LayoutNode::Split(_)));
        assert_eq!(new_ws.root().max_nesting_depth(), 0);
        assert_eq!(new_ws.total_leaf_tab_count(), 2);

        let reattached = session
            .update_with_context(
                Point2D::new(1200.0, 18.0),
                false,
                false,
                10,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach unwrapped split into window B");
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == WindowId::new(2)
        ));
        let ws_b = &session.window(WindowId::new(2)).expect("win B").workspace;
        crate::tree::validate_tree(ws_b.root(), ws_b.policy()).expect("win B valid tree");
        let cids = ws_b.root().collect_content_ids();
        assert!(cids.contains(&ContentId::new(100)));
        assert!(cids.contains(&ContentId::new(31)));
        assert!(cids.contains(&ContentId::new(32)));
    }

    #[test]
    fn live_edge_split_hysteresis_12dp_zero_oscillation_across_20_round_trips() {
        let (win_a, slots_a) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);
        let (win_b, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[30]);

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(500.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin session");

        let _ = session
            .update_with_context(
                Point2D::new(500.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");

        let orig_b_root = session
            .window(WindowId::new(2))
            .expect("win B")
            .workspace
            .root()
            .clone();

        let _ = session
            .update_with_context(
                Point2D::new(1620.0, 318.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter right quadrant");
        let docked = session
            .update_with_context(
                Point2D::new(1620.0, 318.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("activate right split preview");
        assert!(!docked.live_dock_applied);
        assert!(docked.dim_dragged_window);
        assert!(docked.hidden_windows.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );

        for round in 0..20u64 {
            let x = if round % 2 == 0 { 1492.0 } else { 1508.0 };
            let step = session
                .update_with_context(
                    Point2D::new(x, 177.0),
                    false,
                    false,
                    200 + round * 16,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("jitter inside 12dp diagonal hysteresis");
            assert!(!step.live_dock_applied);
            assert!(step.dim_dragged_window);
            assert!(matches!(
                session.active_content_preview(),
                Some(LiveDockIndicator {
                    candidate: DockCandidate::EdgeSplit {
                        edge: DockEdge::Right,
                        ..
                    },
                    ..
                })
            ));
            assert_eq!(
                session
                    .window(WindowId::new(2))
                    .expect("win B")
                    .workspace
                    .root(),
                &orig_b_root
            );
        }

        let exited = session
            .update_with_context(
                Point2D::new(1460.0, 177.0),
                false,
                false,
                600,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("exit 12dp diagonal hysteresis");
        assert!(!exited.live_dock_applied);
        assert!(!exited.dim_dragged_window);
        assert!(session.active_content_preview().is_none());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );
        let top_docked = session
            .update_with_context(
                Point2D::new(1460.0, 177.0),
                false,
                false,
                680,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("activate top split preview");
        assert!(!top_docked.live_dock_applied);
        assert!(top_docked.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                candidate: DockCandidate::EdgeSplit {
                    edge: DockEdge::Top,
                    ..
                },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );

        let reattached = session
            .update_with_context(
                Point2D::new(1300.0, 42.0),
                false,
                false,
                700,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach tab bar overrides content hysteresis");
        assert!(matches!(
            reattached.phase,
            Some(LiveTabDragPhase::AttachedInTabStrip {
                window_id,
                ..
            }) if window_id == WindowId::new(2)
        ));
    }

    #[test]
    fn live_dock_80ms_anti_skim_dwell_vs_0ms_tab_bar_response() {
        let (win_a, slots_a) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);
        let (win_b, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[30]);

        let mut session = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(500.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin");

        let detached = session
            .update_with_context(
                Point2D::new(500.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };

        for &ts in &[100u64, 140, 179] {
            let step = session
                .update_with_context(
                    Point2D::new(940.0, 300.0),
                    false,
                    false,
                    ts,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("skim before 80ms");
            assert!(!step.live_dock_applied);
            assert!(session.pending_dwell_target().is_some());
            assert!(matches!(
                session
                    .window(WindowId::new(2))
                    .expect("win B")
                    .workspace
                    .root(),
                LayoutNode::TabGroup(_)
            ));
            assert!(!session.is_window_hidden(temp_wid));
        }

        let live_step = session
            .update_with_context(
                Point2D::new(940.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview at 80ms");
        assert!(!live_step.live_dock_applied);
        assert!(live_step.dim_dragged_window);
        assert!(session.should_dim_dragged_window());
        assert!(live_step.hidden_windows.is_empty());
        assert!(!session.is_window_hidden(temp_wid));
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                candidate: DockCandidate::EdgeSplit {
                    edge: DockEdge::Left,
                    ..
                },
                ..
            })
        ));
        assert!(matches!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));

        let tab_reattach = session
            .update_with_context(
                Point2D::new(1100.0, 18.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("0ms tab bar reattach");
        assert!(!tab_reattach.dim_dragged_window);
        assert!(!session.should_dim_dragged_window());
        assert!(session.active_content_preview().is_none());
        assert!(matches!(
            tab_reattach.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == WindowId::new(2)
        ));
        let ws_b = &session.window(WindowId::new(2)).expect("win B").workspace;
        assert!(matches!(ws_b.root(), LayoutNode::TabGroup(_)));
        assert_eq!(ws_b.root().top_level_slot_count(), 2);
    }

    #[test]
    fn cross_window_live_dock_exit_switch_alt_nest_and_esc_rollback_with_zero_undo_pollution() {
        let (win_a, slots_a) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 700.0, 600.0), &[10, 20]);
        let (win_b, _) = make_window(2, false, LayoutRect::new(800.0, 0.0, 700.0, 600.0), &[30]);
        let (win_c, _) = make_window(3, false, LayoutRect::new(1600.0, 0.0, 700.0, 600.0), &[40]);
        let orig_b_root = win_b.workspace.root().clone();
        let orig_c_root = win_c.workspace.root().clone();

        let mut session = LiveTabDragSession::begin(
            vec![win_a.clone(), win_b.clone(), win_c.clone()],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(400.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin");

        let detached = session
            .update_with_context(
                Point2D::new(400.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };

        let _ = session
            .update_with_context(
                Point2D::new(1150.0, 60.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter B top");
        let dock_b = session
            .update_with_context(
                Point2D::new(1150.0, 60.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview B top");
        assert!(!dock_b.live_dock_applied);
        assert!(dock_b.dim_dragged_window);
        assert!(dock_b.hidden_windows.is_empty());
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_window_id,
                candidate: DockCandidate::EdgeSplit { edge: DockEdge::Top, .. },
                ..
            }) if *target_window_id == WindowId::new(2)
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );

        let free_step = session
            .update_with_context(
                Point2D::new(750.0, 300.0),
                false,
                false,
                220,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("leave B");
        assert!(!free_step.dim_dragged_window);
        assert!(free_step.shown_windows.is_empty());
        assert!(session.active_content_preview().is_none());
        assert!(session.window(temp_wid).is_some());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );

        let _ = session
            .update_with_context(
                Point2D::new(1950.0, 300.0),
                false,
                false,
                300,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("enter C center");
        let dock_c_center = session
            .update_with_context(
                Point2D::new(1950.0, 300.0),
                false,
                false,
                380,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("preview C center split");
        assert!(!dock_c_center.live_dock_applied);
        assert!(dock_c_center.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_window_id,
                is_nest: false,
                candidate: DockCandidate::EdgeSplit { .. },
                ..
            }) if *target_window_id == WindowId::new(3)
        ));
        assert_eq!(
            session
                .window(WindowId::new(3))
                .expect("win C")
                .workspace
                .root(),
            &orig_c_root
        );

        let _ = session
            .update_with_context(
                Point2D::new(1950.0, 300.0),
                false,
                true,
                400,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("enter C alt nest");
        let dock_c_nest = session
            .update_with_context(
                Point2D::new(1950.0, 300.0),
                false,
                true,
                480,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("preview C alt nest");
        assert!(!dock_c_nest.live_dock_applied);
        assert!(dock_c_nest.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_window_id,
                is_nest: true,
                candidate: DockCandidate::Nest { .. },
                ..
            }) if *target_window_id == WindowId::new(3)
        ));
        assert_eq!(
            session
                .window(WindowId::new(3))
                .expect("win C")
                .workspace
                .root(),
            &orig_c_root
        );
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("win A")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        assert_eq!(
            session
                .window(WindowId::new(3))
                .expect("win C")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );

        let cancelled = session.cancel();
        assert!(matches!(
            cancelled.action,
            LiveTabDragAction::RolledBack {
                ref destroyed_temp_windows,
                ..
            } if destroyed_temp_windows == &vec![temp_wid]
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );
        assert_eq!(
            session
                .window(WindowId::new(3))
                .expect("win C")
                .workspace
                .root(),
            &orig_c_root
        );

        let mut session2 = LiveTabDragSession::begin(
            vec![win_a, win_b],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(400.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 200,
            },
            DragPolicy::default(),
        )
        .expect("begin session2");
        let _ = session2
            .update_with_context(
                Point2D::new(400.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach2");
        let _ = session2
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter B right");
        let _ = session2
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("dock B right");
        assert_eq!(
            session2
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        let committed = session2.commit().expect("commit");
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock {
                target_window_id,
                ..
            } if target_window_id == WindowId::new(2)
        ));
        let mut final_b = session2
            .window(WindowId::new(2))
            .expect("win B")
            .workspace
            .clone();
        assert_eq!(final_b.undo_stack().undo_len(), 1);
        final_b.undo_topology().expect("single atomic undo");
        assert_eq!(final_b.root(), &orig_b_root);
    }

    #[test]
    fn single_tab_main_window_hidden_during_live_dock_no_closed_event_and_restores_on_cancel() {
        let (main_win, main_slots) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10]);
        let (sec_win, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[20]);
        let main_orig_root = main_win.workspace.root().clone();
        let sec_orig_root = sec_win.workspace.root().clone();

        let mut session = LiveTabDragSession::begin(
            vec![main_win, sec_win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: main_slots[0],
                press_cursor: Point2D::new(120.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin single tab main drag");

        let started = session
            .update_with_context(
                Point2D::new(200.0, 120.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("start single tab move");
        assert!(matches!(
            started.action,
            LiveTabDragAction::StartedSingleTabWindowMove { window_id, .. }
                if window_id == WindowId::new(1)
        ));

        let _ = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter sec right");
        let docked = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview main into sec");
        assert!(!docked.live_dock_applied);
        assert!(docked.dim_dragged_window);
        assert!(docked.hidden_windows.is_empty());
        assert!(!session.is_window_hidden(WindowId::new(1)));
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("visible main snapshot")
                .workspace
                .root(),
            &main_orig_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("sec unchanged")
                .workspace
                .root(),
            &sec_orig_root
        );
        assert!(
            !docked
                .lifecycle_events
                .iter()
                .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. }))
        );

        let exited = session
            .update_with_context(
                Point2D::new(500.0, 300.0),
                false,
                false,
                220,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("exit sec");
        assert!(!exited.dim_dragged_window);
        assert!(exited.shown_windows.is_empty());
        assert!(session.active_content_preview().is_none());
        assert!(session.window(WindowId::new(1)).is_some());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("sec")
                .workspace
                .root(),
            &sec_orig_root
        );

        let cancelled = session.cancel();
        assert!(matches!(
            cancelled.action,
            LiveTabDragAction::RolledBack {
                ref destroyed_temp_windows,
                ..
            } if destroyed_temp_windows.is_empty()
        ));
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("main")
                .workspace
                .root(),
            &main_orig_root
        );
    }

    #[test]
    fn os_topmost_external_window_short_circuits_live_dock_and_locks_topmost_app_window() {
        let (win_src, slots_src) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 600.0, 600.0), &[10, 20]);
        let (win_a, _) = make_window(2, false, LayoutRect::new(700.0, 0.0, 800.0, 600.0), &[30]);
        let (win_b, _) = make_window(3, false, LayoutRect::new(700.0, 0.0, 800.0, 600.0), &[40]);
        let orig_b_root = win_b.workspace.root().clone();

        let mut session = LiveTabDragSession::begin(
            vec![
                win_src.with_native_handle(Some(1)),
                win_a.with_native_handle(Some(2)),
                win_b.with_native_handle(Some(3)),
            ],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_src[1],
                press_cursor: Point2D::new(350.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin");

        let detached = session
            .update_with_context(
                Point2D::new(350.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };

        let _ = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("enter B");
        let docked_b = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(3)),
            )
            .expect("preview B");
        assert!(!docked_b.live_dock_applied);
        assert!(docked_b.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_window_id,
                candidate: DockCandidate::EdgeSplit { edge: DockEdge::Right, .. },
                ..
            }) if *target_window_id == WindowId::new(3)
        ));
        assert!(matches!(
            session
                .window(WindowId::new(2))
                .expect("win A")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));
        assert!(matches!(
            session
                .window(WindowId::new(3))
                .expect("win B")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));
        assert!(session.window(temp_wid).is_some());

        let occluded = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                200,
                OsTopmostWindowHint::OccludedOrExternal,
            )
            .expect("occluded short circuit");
        assert!(!occluded.live_dock_applied);
        assert!(!occluded.dim_dragged_window);
        assert!(session.active_live_dock_target().is_none());
        assert!(session.active_content_preview().is_none());
        assert_eq!(
            session
                .window(WindowId::new(3))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );
    }

    #[test]
    fn drag_policy_live_dock_dwell_ms_defaults_to_80_and_supports_zero_latency_content_dock() {
        assert_eq!(DragPolicy::default().live_dock_dwell_ms, 80);

        let (win_src_default, slots_src_default) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 600.0, 600.0), &[10, 20]);
        let (win_dst_default, _) = make_window(
            2,
            false,
            LayoutRect::new(700.0, 0.0, 800.0, 600.0),
            &[30, 40],
        );
        let mut default_session = LiveTabDragSession::begin(
            vec![win_src_default, win_dst_default],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_src_default[1],
                press_cursor: Point2D::new(350.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin default dwell");

        let _ = default_session
            .update_with_context(
                Point2D::new(350.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");

        let s0 = default_session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter edge t=100");
        assert!(!s0.live_dock_applied);
        let s79 = default_session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                179,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("edge t=179");
        assert!(!s79.live_dock_applied);
        let s80 = default_session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("edge t=180");
        assert!(!s80.live_dock_applied);
        assert!(s80.dim_dragged_window);
        assert!(default_session.active_content_preview().is_some());
        assert!(matches!(
            default_session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));

        let reattached = default_session
            .update_with_context(
                Point2D::new(760.0, 18.0),
                false,
                false,
                180,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("tab bar 0ms reattach");
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                ..
            } if target_window_id == WindowId::new(2)
        ));

        let (win_src_zero, slots_src_zero) = make_window(
            11,
            true,
            LayoutRect::new(0.0, 0.0, 600.0, 600.0),
            &[110, 120],
        );
        let (win_dst_zero, _) =
            make_window(12, false, LayoutRect::new(700.0, 0.0, 800.0, 600.0), &[130]);
        let zero_policy = DragPolicy {
            live_dock_dwell_ms: 0,
            ..DragPolicy::default()
        };
        let mut zero_session = LiveTabDragSession::begin(
            vec![win_src_zero, win_dst_zero],
            LiveTabDragStartParams {
                source_window: WindowId::new(11),
                slot_id: slots_src_zero[1],
                press_cursor: Point2D::new(350.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 200,
            },
            zero_policy,
        )
        .expect("begin zero dwell");

        let _ = zero_session
            .update_with_context(
                Point2D::new(350.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach zero");
        let immediate = zero_session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                10,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("immediate content preview");
        assert!(!immediate.live_dock_applied);
        assert!(immediate.dim_dragged_window);
        assert!(zero_session.active_content_preview().is_some());
        assert!(matches!(
            zero_session
                .window(WindowId::new(12))
                .expect("dst zero")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));
        let committed_zero = zero_session.commit().expect("commit zero dwell preview");
        assert!(matches!(
            committed_zero.action,
            LiveTabDragAction::CommittedEdgeOrNestDock { .. }
        ));
        assert!(matches!(
            zero_session
                .window(WindowId::new(12))
                .expect("dst zero committed")
                .workspace
                .root(),
            LayoutNode::Split(_)
        ));
    }

    #[test]
    fn begin_whole_window_single_tab_docks_in_tab_bar_and_rolls_back_past_12dp_hysteresis() {
        let (win_src, _) = make_window(1, false, LayoutRect::new(0.0, 0.0, 600.0, 500.0), &[501]);
        let (win_dst, _) = make_window(
            2,
            true,
            LayoutRect::new(700.0, 0.0, 800.0, 600.0),
            &[601, 602],
        );
        let orig_dst_root = win_dst.workspace.root().clone();

        let mut session = LiveTabDragSession::begin_whole_window(
            vec![win_dst, win_src],
            WindowId::new(1),
            Point2D::new(200.0, 16.0),
            100,
            DragPolicy::default(),
        )
        .expect("begin whole single tab");
        assert!(session.is_whole_window_drag());
        assert!(matches!(
            session.phase(),
            Some(LiveTabDragPhase::DetachedLiveWindow {
                live_window_id,
                is_ephemeral_window: false,
                ..
            }) if *live_window_id == WindowId::new(1)
        ));

        let docked = session
            .update_with_context(
                Point2D::new(760.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("dock into tab bar");
        assert!(docked.live_dock_applied);
        assert_eq!(docked.hidden_windows, vec![WindowId::new(1)]);
        assert!(session.is_window_hidden(WindowId::new(1)));
        assert!(
            !docked
                .lifecycle_events
                .iter()
                .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. }))
        );
        let dst_ws = &session.window(WindowId::new(2)).expect("dst").workspace;
        assert_eq!(dst_ws.root().top_level_slot_count(), 3);
        assert_eq!(
            dst_ws.root().collect_content_ids(),
            vec![
                ContentId::new(501),
                ContentId::new(601),
                ContentId::new(602),
            ]
        );
        assert_eq!(dst_ws.undo_stack().undo_len(), 0);

        let within_hysteresis = session
            .update_with_context(
                Point2D::new(760.0, -10.0),
                false,
                false,
                20,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("within 12dp");
        assert!(within_hysteresis.live_dock_applied);
        assert!(session.is_window_hidden(WindowId::new(1)));

        let exited = session
            .update_with_context(
                Point2D::new(760.0, -15.0),
                false,
                false,
                40,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("exit past 12dp");
        assert!(!exited.live_dock_applied);
        assert_eq!(exited.shown_windows, vec![WindowId::new(1)]);
        assert!(session.window(WindowId::new(1)).is_some());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        let _ = session
            .update_with_context(
                Point2D::new(1400.0, 18.0),
                false,
                false,
                60,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("re-dock tab bar");
        let committed = session.commit().expect("commit");
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock {
                destroyed_window_id,
                target_window_id,
                candidate: DockCandidate::TabBarInsert { .. },
                ..
            } if destroyed_window_id == WindowId::new(1) && target_window_id == WindowId::new(2)
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .undo_stack()
                .undo_len(),
            1
        );
    }

    #[test]
    fn single_tab_reattach_commit_exports_destroyed_window_and_cancel_restores() {
        let (src_win, src_slots) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10]);
        let (dst_win, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[20]);
        let src_orig_root = src_win.workspace.root().clone();
        let dst_orig_root = dst_win.workspace.root().clone();

        let mut session = LiveTabDragSession::begin(
            vec![src_win.clone(), dst_win.clone()],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: src_slots[0],
                press_cursor: Point2D::new(120.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin single tab baseline drag");

        let started = session
            .update_with_context(
                Point2D::new(200.0, 120.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("start single tab move");
        assert!(started.destroyed_windows.is_empty());
        assert!(matches!(
            started.action,
            LiveTabDragAction::StartedSingleTabWindowMove { window_id, .. }
                if window_id == WindowId::new(1)
        ));

        let reattached = session
            .update_with_context(
                Point2D::new(1050.0, 18.0),
                false,
                false,
                40,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach into target tab strip");
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == WindowId::new(1) && target_window_id == WindowId::new(2)
        ));
        assert_eq!(reattached.hidden_windows, vec![WindowId::new(1)]);
        assert!(reattached.destroyed_windows.is_empty());
        assert!(session.is_window_hidden(WindowId::new(1)));
        assert!(
            !reattached
                .lifecycle_events
                .iter()
                .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. }))
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst during trial")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );

        let committed = session.commit().expect("commit reattached single tab");
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedInPlace { active_window_id, .. }
                if active_window_id == WindowId::new(2)
        ));
        assert_eq!(committed.destroyed_windows, vec![WindowId::new(1)]);
        assert!(!committed.destroyed_windows.contains(&WindowId::new(2)));
        assert!(session.hidden_window_ids().is_empty());
        assert!(
            !committed
                .lifecycle_events
                .iter()
                .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. }))
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst after commit")
                .workspace
                .undo_stack()
                .undo_len(),
            1
        );

        let mut session_cancel = LiveTabDragSession::begin(
            vec![src_win, dst_win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: src_slots[0],
                press_cursor: Point2D::new(120.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin single tab baseline drag for cancel");
        let _ = session_cancel
            .update_with_context(
                Point2D::new(200.0, 120.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("start single tab move for cancel");
        let reattached_cancel = session_cancel
            .update_with_context(
                Point2D::new(1050.0, 18.0),
                false,
                false,
                40,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach into target tab strip for cancel");
        assert!(reattached_cancel.destroyed_windows.is_empty());

        let cancelled = session_cancel.cancel();
        assert!(matches!(
            cancelled.action,
            LiveTabDragAction::RolledBack {
                ref destroyed_temp_windows,
                ..
            } if destroyed_temp_windows.is_empty()
        ));
        assert_eq!(cancelled.shown_windows, vec![WindowId::new(1)]);
        assert!(cancelled.destroyed_windows.is_empty());
        assert!(
            !cancelled
                .lifecycle_events
                .iter()
                .any(|e| matches!(e, WorkspaceLifecycleEvent::Closed { .. }))
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(1))
                .expect("restored src")
                .workspace
                .root(),
            &src_orig_root
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("restored dst")
                .workspace
                .root(),
            &dst_orig_root
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(1))
                .expect("restored src")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("restored dst")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
    }

    #[test]
    fn ephemeral_reattach_commit_exports_destroyed_window_and_keeps_histories_clean() {
        use crate::history::{
            ClosedTabCapturePolicy, ClosedTabHistory, ClosedTabPayload, RestoreAnchor,
        };

        let (src_win, src_slots) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 11]);
        let (dst_win, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[20]);
        let src_orig_root = src_win.workspace.root().clone();
        let dst_orig_root = dst_win.workspace.root().clone();

        let record_closed_events =
            |events: &[WorkspaceLifecycleEvent], history: &mut ClosedTabHistory| {
                for ev in events {
                    if let WorkspaceLifecycleEvent::Closed {
                        content_ids,
                        from_group,
                        tab_index,
                        ..
                    } = ev
                    {
                        let cid = content_ids.first().copied().unwrap_or(ContentId::new(0));
                        history.push_single_tab(
                            ClosedTabPayload {
                                content_id: cid,
                                title: "tab".to_string(),
                                icon_key: None,
                                pinned: false,
                                opaque_state: None,
                                persistable: true,
                            },
                            RestoreAnchor {
                                window_id: WindowId::new(1),
                                group_id: *from_group,
                                tab_index: *tab_index,
                            },
                            ClosedTabCapturePolicy::default(),
                            0,
                        );
                    }
                }
            };

        let mut closed_history = ClosedTabHistory::default();
        let mut session = LiveTabDragSession::begin(
            vec![src_win.clone(), dst_win.clone()],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: src_slots[1],
                press_cursor: Point2D::new(400.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin ephemeral detach");

        let detached = session
            .update_with_context(
                Point2D::new(400.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach to ephemeral window");
        record_closed_events(&detached.lifecycle_events, &mut closed_history);
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        assert!(detached.destroyed_windows.is_empty());
        assert!(closed_history.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("src after detach")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );

        let reattached = session
            .update_with_context(
                Point2D::new(1050.0, 18.0),
                false,
                false,
                40,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach ephemeral into dst tab strip");
        record_closed_events(&reattached.lifecycle_events, &mut closed_history);
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == temp_wid && target_window_id == WindowId::new(2)
        ));
        assert_eq!(reattached.hidden_windows, vec![temp_wid]);
        assert!(reattached.destroyed_windows.is_empty());
        assert!(session.is_window_hidden(temp_wid));
        assert!(closed_history.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst during trial")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );

        let committed = session.commit().expect("commit ephemeral reattach");
        record_closed_events(&committed.lifecycle_events, &mut closed_history);
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedInPlace { active_window_id, .. }
                if active_window_id == WindowId::new(2)
        ));
        assert_eq!(committed.destroyed_windows, vec![temp_wid]);
        assert!(!committed.destroyed_windows.contains(&WindowId::new(2)));
        assert!(session.hidden_window_ids().is_empty());
        assert!(closed_history.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("src after commit")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst after commit")
                .workspace
                .undo_stack()
                .undo_len(),
            1
        );

        let mut cancel_history = ClosedTabHistory::default();
        let mut session_cancel = LiveTabDragSession::begin(
            vec![src_win, dst_win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: src_slots[1],
                press_cursor: Point2D::new(400.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 200,
            },
            DragPolicy::default(),
        )
        .expect("begin ephemeral cancel");
        let detached_cancel = session_cancel
            .update_with_context(
                Point2D::new(400.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach for cancel");
        record_closed_events(&detached_cancel.lifecycle_events, &mut cancel_history);
        let temp_cancel_wid = match detached_cancel.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        let reattached_cancel = session_cancel
            .update_with_context(
                Point2D::new(1050.0, 18.0),
                false,
                false,
                40,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("reattach for cancel");
        record_closed_events(&reattached_cancel.lifecycle_events, &mut cancel_history);
        assert!(reattached_cancel.destroyed_windows.is_empty());

        let cancelled = session_cancel.cancel();
        record_closed_events(&cancelled.lifecycle_events, &mut cancel_history);
        assert!(matches!(
            cancelled.action,
            LiveTabDragAction::RolledBack {
                ref destroyed_temp_windows,
                ..
            } if destroyed_temp_windows == &vec![temp_cancel_wid]
        ));
        assert!(cancelled.destroyed_windows.is_empty());
        assert!(cancel_history.is_empty());
        assert_eq!(
            session_cancel
                .window(WindowId::new(1))
                .expect("restored src")
                .workspace
                .root(),
            &src_orig_root
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("restored dst")
                .workspace
                .root(),
            &dst_orig_root
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(1))
                .expect("restored src")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("restored dst")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
    }

    #[test]
    fn single_tab_baseline_live_edge_dock_commit_exports_destroyed_window() {
        let (src_win, src_slots) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10]);
        let (dst_win, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[20]);

        let mut session = LiveTabDragSession::begin(
            vec![src_win, dst_win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: src_slots[0],
                press_cursor: Point2D::new(120.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin single tab edge dock");

        let _ = session
            .update_with_context(
                Point2D::new(200.0, 120.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("start move");
        let _ = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter right edge");
        let docked = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("activate right edge preview");
        assert!(!docked.live_dock_applied);
        assert!(docked.dim_dragged_window);
        assert!(docked.hidden_windows.is_empty());
        assert!(docked.destroyed_windows.is_empty());
        assert!(matches!(
            session
                .window(WindowId::new(2))
                .expect("dst before edge commit")
                .workspace
                .root(),
            LayoutNode::TabGroup(_)
        ));

        let committed = session.commit().expect("commit edge dock");
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedEdgeOrNestDock {
                destroyed_window_id,
                target_window_id,
                ..
            } if destroyed_window_id == WindowId::new(1) && target_window_id == WindowId::new(2)
        ));
        assert_eq!(committed.destroyed_windows, vec![WindowId::new(1)]);
        assert!(!committed.destroyed_windows.contains(&WindowId::new(2)));
        assert!(session.hidden_window_ids().is_empty());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst after edge commit")
                .workspace
                .undo_stack()
                .undo_len(),
            1
        );
    }

    #[test]
    fn begin_whole_window_multi_tab_group_flattens_into_tab_bar_and_splits_in_content_area() {
        let (mut win_src, src_slots) = make_window(
            1,
            false,
            LayoutRect::new(0.0, 0.0, 600.0, 500.0),
            &[101, 102, 103],
        );
        let src_gid = win_src.workspace.focused_group_id();
        let _ = win_src
            .workspace
            .create_color_group(
                src_gid,
                &[src_slots[0], src_slots[1]],
                "Alpha",
                TabGroupColor::Green,
            )
            .expect("create color group");
        let orig_src_root = win_src.workspace.root().clone();

        let (win_dst, _) = make_window(
            2,
            true,
            LayoutRect::new(700.0, 0.0, 800.0, 600.0),
            &[201, 202],
        );
        let orig_dst_root = win_dst.workspace.root().clone();

        let mut session = LiveTabDragSession::begin_whole_window(
            vec![win_dst, win_src],
            WindowId::new(1),
            Point2D::new(250.0, 16.0),
            100,
            DragPolicy::default(),
        )
        .expect("begin whole multi-tab");

        let bar_dock = session
            .update_with_context(
                Point2D::new(720.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("tab bar flatten");
        assert!(bar_dock.live_dock_applied);
        assert_eq!(bar_dock.hidden_windows, vec![WindowId::new(1)]);
        let dst_ws = &session.window(WindowId::new(2)).expect("dst").workspace;
        assert_eq!(
            dst_ws.root().collect_content_ids(),
            vec![
                ContentId::new(101),
                ContentId::new(102),
                ContentId::new(103),
                ContentId::new(201),
                ContentId::new(202),
            ]
        );
        let dst_gid = dst_ws.focused_group_id();
        assert_eq!(
            dst_ws
                .root()
                .find_group(dst_gid)
                .expect("dst group")
                .color_groups
                .len(),
            1
        );
        assert_eq!(dst_ws.undo_stack().undo_len(), 0);

        let enter_center = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                false,
                100,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter center");
        assert_eq!(enter_center.shown_windows, vec![WindowId::new(1)]);
        assert!(!enter_center.live_dock_applied);
        let center_dock = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                false,
                180,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("center split preview");
        assert!(!center_dock.live_dock_applied);
        assert!(center_dock.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                candidate: DockCandidate::EdgeSplit { .. },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        let _ = session
            .update_with_context(
                Point2D::new(1460.0, 320.0),
                false,
                false,
                200,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter right edge");
        let edge_dock = session
            .update_with_context(
                Point2D::new(1460.0, 320.0),
                false,
                false,
                280,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("edge preview");
        assert!(!edge_dock.live_dock_applied);
        assert!(edge_dock.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                candidate: DockCandidate::EdgeSplit {
                    edge: DockEdge::Right,
                    ..
                },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        let cancelled = session.cancel();
        assert!(!cancelled.dim_dragged_window);
        assert!(cancelled.shown_windows.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("src")
                .workspace
                .root(),
            &orig_src_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
    }

    #[test]
    fn begin_whole_window_split_subtree_preserves_split_in_content_and_wraps_nested_on_tab_bar_or_alt()
     {
        let (mut win_src, _) = make_window(
            1,
            false,
            LayoutRect::new(0.0, 0.0, 600.0, 500.0),
            &[301, 302],
        );
        let src_gid = win_src.workspace.focused_group_id();
        let _ = win_src
            .workspace
            .split_group(src_gid, SplitDirection::Right, ContentId::new(303))
            .expect("split src window");
        assert!(matches!(win_src.workspace.root(), LayoutNode::Split(_)));
        let orig_src_root = win_src.workspace.root().clone();

        let (win_dst, _) = make_window(
            2,
            true,
            LayoutRect::new(700.0, 0.0, 800.0, 600.0),
            &[401, 402],
        );
        let orig_dst_root = win_dst.workspace.root().clone();

        let mut session = LiveTabDragSession::begin_whole_window(
            vec![win_dst, win_src],
            WindowId::new(1),
            Point2D::new(250.0, 16.0),
            100,
            DragPolicy::default(),
        )
        .expect("begin whole split window");

        let _ = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter edge");
        let edge_dock = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("edge split subtree preview");
        assert!(!edge_dock.live_dock_applied);
        assert!(edge_dock.dim_dragged_window);
        assert!(edge_dock.hidden_windows.is_empty());
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                candidate: DockCandidate::EdgeSplit {
                    edge: DockEdge::Right,
                    ..
                },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        let occluded = session
            .update_with_context(
                Point2D::new(1460.0, 300.0),
                false,
                false,
                200,
                OsTopmostWindowHint::OccludedOrExternal,
            )
            .expect("occluded");
        assert!(!occluded.live_dock_applied);
        assert!(!occluded.dim_dragged_window);
        assert!(session.active_content_preview().is_none());
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        let bar_nested = session
            .update_with_context(
                Point2D::new(760.0, 18.0),
                false,
                false,
                220,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("tab bar wrap nested");
        assert!(bar_nested.live_dock_applied);
        let dst_after_bar = session
            .window(WindowId::new(2))
            .expect("dst")
            .workspace
            .root();
        assert_eq!(dst_after_bar.top_level_slot_count(), 3);
        let dst_group = dst_after_bar
            .find_group(
                session
                    .window(WindowId::new(2))
                    .expect("dst")
                    .workspace
                    .focused_group_id(),
            )
            .expect("dst group");
        assert!(
            dst_group
                .slots
                .iter()
                .any(|s| matches!(s.kind, TabSlotKind::Nested(ref sub) if matches!(sub.as_ref(), LayoutNode::Split(_))))
        );

        let enter_center = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                false,
                250,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter center");
        assert_eq!(enter_center.shown_windows, vec![WindowId::new(1)]);
        let center_split = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                false,
                330,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("center split subtree preview");
        assert!(!center_split.live_dock_applied);
        assert!(center_split.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                is_nest: false,
                candidate: DockCandidate::EdgeSplit { .. },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        let _ = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                true,
                350,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter alt nest");
        let alt_nested = session
            .update_with_context(
                Point2D::new(1100.0, 320.0),
                false,
                true,
                430,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("alt wrap nested preview");
        assert!(!alt_nested.live_dock_applied);
        assert!(alt_nested.dim_dragged_window);
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                is_nest: true,
                candidate: DockCandidate::Nest { .. },
                ..
            })
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );

        let cancelled = session.cancel();
        assert!(!cancelled.dim_dragged_window);
        assert!(cancelled.shown_windows.is_empty());
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("src")
                .workspace
                .root(),
            &orig_src_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .root(),
            &orig_dst_root
        );
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
    }

    #[test]
    fn slow_drag_group_coexists_with_zero_ms_same_group_reorder_and_groups_only_after_400ms_dwell()
    {
        let (win, slots) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 600.0, 400.0),
            &[10, 20, 30],
        );
        let orig_root = win.workspace.root().clone();
        let gid = win.workspace.focused_group_id();

        let mut session = LiveTabDragSession::begin(
            vec![win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots[0],
                press_cursor: Point2D::new(50.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin same group drag");

        let step1 = session
            .update_with_context(
                Point2D::new(260.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("reorder past slot 1");
        assert!(matches!(
            step1.action,
            LiveTabDragAction::ReorderedInTabStrip {
                insert_index: 1,
                ..
            }
        ));
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("win")
                .workspace
                .root()
                .collect_content_ids(),
            vec![ContentId::new(20), ContentId::new(10), ContentId::new(30)]
        );
        assert!(matches!(
            session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::Reorder { .. })
        ));

        let step2 = session
            .update_with_context(
                Point2D::new(510.0, 18.0),
                false,
                false,
                100,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("reorder past slot 2");
        assert!(matches!(
            step2.action,
            LiveTabDragAction::ReorderedInTabStrip {
                insert_index: 2,
                ..
            }
        ));
        assert_eq!(
            session
                .window(WindowId::new(1))
                .expect("win")
                .workspace
                .root()
                .collect_content_ids(),
            vec![ContentId::new(20), ContentId::new(30), ContentId::new(10)]
        );
        assert!(matches!(
            session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::Reorder { .. })
        ));

        let _ = session
            .update_with_context(
                Point2D::new(510.0, 18.0),
                false,
                false,
                499,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("dwell 399ms");
        assert_eq!(session.slow_drag_remaining_dwell_ms(499), Some(1));
        assert!(!matches!(
            session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::GroupPreview { .. })
        ));
        assert_eq!(session.slow_drag_group_preview(), None);

        let _ = session
            .update_with_context(
                Point2D::new(510.0, 18.0),
                false,
                false,
                500,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("dwell 400ms");
        assert_eq!(
            session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::GroupPreview {
                target_slot_id: slots[2],
                existing_color_group: None,
            })
        );
        assert_eq!(session.slow_drag_remaining_dwell_ms(500), Some(0));
        assert_eq!(
            session.slow_drag_group_preview(),
            Some(GroupMergePreview {
                window_id: WindowId::new(1),
                group_id: gid,
                dragged_slot_id: slots[0],
                target_slot_id: slots[2],
                existing_color_group: None,
                preview_color: TabGroupColor::presets()[0],
            })
        );

        let _ = session.commit().expect("commit slow drag group");
        let ws = &session.window(WindowId::new(1)).expect("win").workspace;
        let group = ws.root().find_group(gid).expect("group");
        assert_eq!(group.color_groups.len(), 1);
        let cg_id = group.color_groups[0].id;
        assert_eq!(group.color_groups[0].title, "Group 1");
        assert_eq!(group.color_groups[0].color, TabGroupColor::presets()[0]);
        assert_eq!(session.last_created_color_group_id(), Some(cg_id));
        assert_eq!(
            session.last_slow_drag_outcome(),
            Some(SlowDragDropOutcome::FormNewColorGroup {
                dragged_slot_id: slots[0],
                target_slot_id: slots[2],
            })
        );
        assert_eq!(
            group.find_slot(slots[0]).expect("s0").color_group_id,
            Some(cg_id)
        );
        assert_eq!(
            group.find_slot(slots[2]).expect("s2").color_group_id,
            Some(cg_id)
        );
        assert_eq!(group.find_slot(slots[1]).expect("s1").color_group_id, None);
        assert_eq!(ws.undo_stack().undo_len(), 1);

        let (win2, slots2) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 600.0, 400.0),
            &[10, 20, 30],
        );
        let mut cancel_session = LiveTabDragSession::begin(
            vec![win2],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots2[0],
                press_cursor: Point2D::new(50.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin cancel slow drag");
        let _ = cancel_session
            .update_with_context(
                Point2D::new(310.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter s1");
        let _ = cancel_session
            .update_with_context(
                Point2D::new(310.0, 18.0),
                false,
                false,
                400,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("dwell 400ms");
        assert!(matches!(
            cancel_session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::GroupPreview { .. })
        ));
        let _ = cancel_session.cancel();
        let ws2 = &cancel_session
            .window(WindowId::new(1))
            .expect("win")
            .workspace;
        assert_eq!(ws2.root(), &orig_root);
        assert_eq!(ws2.undo_stack().undo_len(), 0);
        assert_eq!(cancel_session.last_slow_drag_outcome(), None);
        assert_eq!(cancel_session.last_created_color_group_id(), None);
    }

    #[test]
    fn slow_drag_join_and_leave_existing_color_group_bypass_dwell_and_cycle_new_group_style() {
        let (mut win, slots) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 600.0, 400.0),
            &[10, 20, 30],
        );
        let gid = win.workspace.focused_group_id();
        let existing_cg = win
            .workspace
            .create_color_group(gid, &[slots[1], slots[2]], "Work", TabGroupColor::Green)
            .expect("create green color group");

        let mut join_session = LiveTabDragSession::begin(
            vec![win],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots[0],
                press_cursor: Point2D::new(50.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin join drag");
        let _ = join_session
            .update_with_context(
                Point2D::new(260.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("hover grouped slot at 0ms");
        assert_eq!(join_session.slow_drag_remaining_dwell_ms(0), None);
        assert_eq!(
            join_session.slow_drag_group_preview(),
            Some(GroupMergePreview {
                window_id: WindowId::new(1),
                group_id: gid,
                dragged_slot_id: slots[0],
                target_slot_id: slots[1],
                existing_color_group: Some(existing_cg),
                preview_color: TabGroupColor::Green,
            })
        );
        let _ = join_session.commit().expect("commit join group");
        assert_eq!(join_session.last_created_color_group_id(), None);
        assert!(matches!(
            join_session.last_slow_drag_outcome(),
            Some(SlowDragDropOutcome::JoinColorGroup {
                dragged_slot_id,
                color_group_id,
                ..
            }) if dragged_slot_id == slots[0] && color_group_id == existing_cg
        ));
        let joined_win = join_session.window(WindowId::new(1)).expect("win");
        assert_eq!(
            joined_win
                .workspace
                .root()
                .find_group(gid)
                .expect("group")
                .find_slot(slots[0])
                .expect("slot0")
                .color_group_id,
            Some(existing_cg)
        );

        let (mut win_leave, lslots) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 600.0, 400.0),
            &[10, 20, 30],
        );
        let lgid = win_leave.workspace.focused_group_id();
        let leave_cg = win_leave
            .workspace
            .create_color_group(lgid, &[lslots[0], lslots[1]], "Docs", TabGroupColor::Purple)
            .expect("create purple group");

        let mut leave_session = LiveTabDragSession::begin(
            vec![win_leave],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: lslots[1],
                press_cursor: Point2D::new(250.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin leave drag");
        let _ = leave_session
            .update_with_context(
                Point2D::new(500.0, 18.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("hover ungrouped slot at 0ms");
        assert!(matches!(
            leave_session.slow_drag_group_intent(),
            Some(SlowDragGroupIntent::LeaveGroup {
                previous_color_group,
                ..
            }) if previous_color_group == leave_cg
        ));
        assert_eq!(leave_session.slow_drag_group_preview(), None);
        let _ = leave_session.commit().expect("commit leave group");
        assert_eq!(leave_session.last_created_color_group_id(), None);
        assert!(matches!(
            leave_session.last_slow_drag_outcome(),
            Some(SlowDragDropOutcome::LeaveColorGroup {
                dragged_slot_id,
                previous_color_group,
                ..
            }) if dragged_slot_id == lslots[1] && previous_color_group == leave_cg
        ));
        assert_eq!(
            leave_session
                .window(WindowId::new(1))
                .expect("win")
                .workspace
                .root()
                .find_group(lgid)
                .expect("group")
                .find_slot(lslots[1])
                .expect("slot1")
                .color_group_id,
            None
        );

        let (mut win_cycle, cslots) = make_window(
            1,
            true,
            LayoutRect::new(0.0, 0.0, 800.0, 400.0),
            &[10, 20, 30, 40],
        );
        let cgid = win_cycle.workspace.focused_group_id();
        let _ = win_cycle
            .workspace
            .create_color_group(cgid, &[cslots[0]], "Existing", TabGroupColor::Blue)
            .expect("create existing group");

        let mut cycle_session = LiveTabDragSession::begin(
            vec![win_cycle],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: cslots[2],
                press_cursor: Point2D::new(500.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin cycle drag");
        let _ = cycle_session
            .update_with_context(
                Point2D::new(700.0, 18.0),
                false,
                false,
                100,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("enter cslots[3] center");
        let _ = cycle_session
            .update_with_context(
                Point2D::new(700.0, 18.0),
                false,
                false,
                500,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("dwell 400ms");
        assert_eq!(
            cycle_session
                .slow_drag_group_preview()
                .expect("preview")
                .preview_color,
            TabGroupColor::presets()[1]
        );
        let _ = cycle_session.commit().expect("commit second group");
        let new_cg_id = cycle_session
            .last_created_color_group_id()
            .expect("created second group id");
        let created_cg = cycle_session
            .window(WindowId::new(1))
            .expect("win")
            .workspace
            .root()
            .find_group(cgid)
            .expect("group")
            .find_color_group(new_cg_id)
            .expect("new color group");
        assert_eq!(created_cg.title, "Group 2");
        assert_eq!(created_cg.color, TabGroupColor::presets()[1]);
    }

    fn make_unique_top_level_nested_workspace_window() -> (LiveWindowEntry, SlotId, SlotId, SlotId)
    {
        let top_slot = SlotId::new(10);
        let inner_slot_a = SlotId::new(21);
        let inner_slot_b = SlotId::new(22);
        let inner_group = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(2),
            vec![
                TabSlot::page(inner_slot_a, ContentId::new(101)),
                TabSlot::page(inner_slot_b, ContentId::new(102)),
            ],
        ));
        let root = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(1),
            vec![TabSlot::nested(
                top_slot,
                inner_group,
                Some("NestedDesk".to_string()),
            )],
        ));
        let ws = Workspace::from_tree(WindowId::new(1), true, root, WorkspacePolicy::default())
            .expect("valid unique top-level nested workspace");
        let entry = LiveWindowEntry::new(
            WindowId::new(1),
            true,
            LayoutRect::new(100.0, 200.0, 800.0, 600.0),
            ws,
            SnapshotLayoutMetrics::default(),
        );
        assert!(entry.is_single_tab_window());
        (entry, top_slot, inner_slot_a, inner_slot_b)
    }

    #[test]
    fn unique_top_level_nested_workspace_dragging_inner_sub_tab_uses_tab_grab_offset() {
        let (entry, _top_slot, _inner_slot_a, inner_slot_b) =
            make_unique_top_level_nested_workspace_window();
        let snapshot = capture_window_snapshot(&entry);
        let inner_card = snapshot
            .groups
            .iter()
            .flat_map(|g| g.tab_cards.iter())
            .find(|c| c.slot_id == inner_slot_b)
            .expect("inner sub-tab card rect")
            .rect;

        let press_cursor = Point2D::new(inner_card.x + 12.0, inner_card.y + 8.0);
        assert!((press_cursor.x - entry.bounds.x - 12.0).abs() > 20.0);
        assert!((press_cursor.y - entry.bounds.y - 8.0).abs() > 10.0);

        let mut session = LiveTabDragSession::begin(
            vec![entry],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: inner_slot_b,
                press_cursor,
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin dragging inner sub-tab");

        assert!((session.grab_offset_in_window().x - 12.0).abs() < 1e-6);
        assert!((session.grab_offset_in_window().y - 8.0).abs() < 1e-6);

        let step = session
            .update(
                Point2D::new(inner_card.x + 12.0, inner_card.bottom() + 120.0),
                false,
                false,
            )
            .expect("detach inner sub-tab");
        assert!(matches!(
            step.action,
            LiveTabDragAction::DetachedToNewLiveWindow {
                new_window_id,
                slot_id,
                ..
            } if new_window_id == WindowId::new(100) && slot_id == inner_slot_b
        ));
    }

    #[test]
    fn unique_top_level_nested_workspace_dragging_top_level_slot_uses_window_grab_offset() {
        let (entry, top_slot, _inner_slot_a, _inner_slot_b) =
            make_unique_top_level_nested_workspace_window();
        let press_cursor = Point2D::new(entry.bounds.x + 150.0, entry.bounds.y + 18.0);

        let mut session = LiveTabDragSession::begin(
            vec![entry],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: top_slot,
                press_cursor,
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin dragging unique top-level slot");

        assert!((session.grab_offset_in_window().x - 150.0).abs() < 1e-6);
        assert!((session.grab_offset_in_window().y - 18.0).abs() < 1e-6);

        let step = session
            .update(
                Point2D::new(press_cursor.x + 40.0, press_cursor.y + 30.0),
                false,
                false,
            )
            .expect("start single-tab window move for unique top-level slot");
        assert!(matches!(
            step.action,
            LiveTabDragAction::StartedSingleTabWindowMove {
                window_id,
                slot_id,
                ..
            } if window_id == WindowId::new(1) && slot_id == top_slot
        ));
    }

    #[test]
    fn ephemeral_window_native_handle_binds_updates_and_survives_hide_state() {
        let (entry, slots) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 900.0, 600.0), &[10, 20]);
        let entry = entry.with_native_handle(Some(0x1001));

        let mut session = LiveTabDragSession::begin(
            vec![entry],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots[0],
                press_cursor: Point2D::new(80.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin live tab drag");

        assert_eq!(session.window_native_handle(WindowId::new(1)), Some(0x1001));
        assert!(!session.is_ephemeral_window(WindowId::new(1)));

        let detach_step = session
            .update(Point2D::new(80.0, 180.0), false, false)
            .expect("detach to ephemeral window");
        let temp_id = match detach_step.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        assert!(session.is_ephemeral_window(temp_id));
        assert_eq!(session.ephemeral_window_ids(), &[temp_id]);
        assert_eq!(session.window_native_handle(temp_id), None);

        assert!(session.set_window_native_handle(temp_id, Some(0x9001)));
        assert_eq!(session.window_native_handle(temp_id), Some(0x9001));
        assert_eq!(
            session.window(temp_id).and_then(|w| w.native_handle),
            Some(0x9001)
        );

        let reattach_step = session
            .update(Point2D::new(120.0, 18.0), false, false)
            .expect("reattach into source tab strip");
        assert!(matches!(
            reattach_step.action,
            LiveTabDragAction::ReattachedToTabStrip { .. }
        ));
        assert!(session.is_window_hidden(temp_id));
        assert_eq!(session.window_native_handle(temp_id), Some(0x9001));
        assert_eq!(
            session.hidden_window(temp_id).and_then(|w| w.native_handle),
            Some(0x9001)
        );

        assert!(session.set_window_native_handle(temp_id, Some(0x9002)));
        assert_eq!(session.window_native_handle(temp_id), Some(0x9002));
        assert!(session.set_window_native_handle(temp_id, None));
        assert_eq!(session.window_native_handle(temp_id), None);
        assert!(!session.set_window_native_handle(WindowId::new(999), Some(0x9999)));
    }

    #[test]
    fn nested_tab_bar_0ms_overrides_outer_content_preview_and_reattaches_without_preemption() {
        let inner_group_id = NodeId::new(20);
        let inner_slot_1 = SlotId::new(21);
        let inner_slot_2 = SlotId::new(22);
        let inner_tree = LayoutNode::TabGroup(TabGroupNode::new(
            inner_group_id,
            vec![
                TabSlot::page(inner_slot_1, ContentId::new(201)),
                TabSlot::page(inner_slot_2, ContentId::new(202)),
            ],
        ));
        let outer_left_id = NodeId::new(10);
        let outer_right_id = NodeId::new(11);
        let target_root = LayoutNode::Split(crate::tree::SplitNode::new_equal(
            NodeId::new(1),
            crate::tree::SplitOrientation::Horizontal,
            vec![
                LayoutNode::TabGroup(TabGroupNode::new(
                    outer_left_id,
                    vec![TabSlot::page(SlotId::new(12), ContentId::new(101))],
                )),
                LayoutNode::TabGroup(TabGroupNode::new(
                    outer_right_id,
                    vec![TabSlot::nested(
                        SlotId::new(13),
                        inner_tree,
                        Some("InnerGroup".to_string()),
                    )],
                )),
            ],
        ));
        let target_ws = Workspace::from_tree(
            WindowId::new(2),
            false,
            target_root,
            WorkspacePolicy::default(),
        )
        .expect("valid split+nested target workspace");
        let orig_target_root = target_ws.root().clone();

        let target_metrics = SnapshotLayoutMetrics {
            nested_inset_dp: 16.0,
            ..SnapshotLayoutMetrics::default()
        };
        let win_dst = LiveWindowEntry::new(
            WindowId::new(2),
            false,
            LayoutRect::new(900.0, 0.0, 800.0, 600.0),
            target_ws,
            target_metrics,
        );
        let dst_snap = capture_window_snapshot(&win_dst);
        let inner_tab_bar = dst_snap
            .groups
            .iter()
            .find(|g| g.group_id == inner_group_id)
            .expect("inner nested group snapshot")
            .tab_bar_rect;

        let (win_src, slots_src) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);

        let mut session = LiveTabDragSession::begin(
            vec![win_src, win_dst],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_src[1],
                press_cursor: Point2D::new(450.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin session");

        let detached = session
            .update_with_context(
                Point2D::new(450.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach tab");
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };

        let _ = session
            .update_with_context(
                Point2D::new(1280.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter outer left content");
        let preview_step = session
            .update_with_context(
                Point2D::new(1280.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("activate outer left preview");
        assert!(!preview_step.live_dock_applied);
        assert!(preview_step.dim_dragged_window);
        assert!(preview_step.hidden_windows.is_empty());
        assert!(!session.is_window_hidden(temp_wid));
        assert!(matches!(
            session.active_content_preview(),
            Some(LiveDockIndicator {
                target_group_id,
                candidate: DockCandidate::EdgeSplit { edge: DockEdge::Right, .. },
                ..
            }) if *target_group_id == outer_left_id
        ));
        assert_eq!(
            session
                .window(WindowId::new(2))
                .expect("dst unchanged")
                .workspace
                .root(),
            &orig_target_root
        );

        let inner_bar_cursor = Point2D::new(
            inner_tab_bar.x + inner_tab_bar.width * 0.5,
            inner_tab_bar.y + inner_tab_bar.height * 0.5,
        );
        let reattached = session
            .update_with_context(
                inner_bar_cursor,
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("0ms reattach into nested tab bar");
        assert!(!reattached.dim_dragged_window);
        assert!(!session.should_dim_dragged_window());
        assert!(session.active_content_preview().is_none());
        assert!(matches!(
            reattached.action,
            LiveTabDragAction::ReattachedToTabStrip {
                target_window_id,
                target_group_id,
                ..
            } if target_window_id == WindowId::new(2) && target_group_id == inner_group_id
        ));
        let dst_ws = &session.window(WindowId::new(2)).expect("dst").workspace;
        assert_eq!(
            dst_ws
                .root()
                .find_group(inner_group_id)
                .expect("inner group")
                .slots
                .len(),
            3
        );
    }

    #[test]
    fn deferred_content_preview_commit_handles_all_four_edges_and_alt_nest_for_tab_and_whole_window()
     {
        assert!((PREVIEW_DRAGGED_WINDOW_ALPHA - 0.65).abs() < f32::EPSILON);

        let cases = [
            (Point2D::new(940.0, 318.0), false, Some(DockEdge::Left)),
            (Point2D::new(1660.0, 318.0), false, Some(DockEdge::Right)),
            (Point2D::new(1300.0, 60.0), false, Some(DockEdge::Top)),
            (Point2D::new(1300.0, 580.0), false, Some(DockEdge::Bottom)),
            (Point2D::new(1300.0, 318.0), true, None),
        ];

        for (cursor, alt_held, expected_edge) in cases {
            let (win_a, slots_a) =
                make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);
            let (win_b, _) =
                make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[30]);
            let orig_b_root = win_b.workspace.root().clone();

            let mut session = LiveTabDragSession::begin(
                vec![win_a, win_b],
                LiveTabDragStartParams {
                    source_window: WindowId::new(1),
                    slot_id: slots_a[1],
                    press_cursor: Point2D::new(450.0, 18.0),
                    duplicate_requested: false,
                    is_singleton: false,
                    next_window_id: 100,
                },
                DragPolicy::default(),
            )
            .expect("begin tab drag");

            let detached = session
                .update_with_context(
                    Point2D::new(450.0, 140.0),
                    false,
                    false,
                    0,
                    OsTopmostWindowHint::Unconstrained,
                )
                .expect("detach");
            let temp_wid = match detached.action {
                LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
                other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
            };

            let _ = session
                .update_with_context(
                    cursor,
                    false,
                    alt_held,
                    100,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("enter content");
            let preview = session
                .update_with_context(
                    cursor,
                    false,
                    alt_held,
                    180,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("activate preview");
            assert!(!preview.live_dock_applied);
            assert!(preview.dim_dragged_window);
            assert!(preview.hidden_windows.is_empty());
            assert_eq!(
                session
                    .window(WindowId::new(2))
                    .expect("win B during preview")
                    .workspace
                    .root(),
                &orig_b_root
            );

            let committed = session.commit().expect("commit preview");
            assert!(!committed.dim_dragged_window);
            assert_eq!(committed.destroyed_windows, vec![temp_wid]);
            let ws_b = &session
                .window(WindowId::new(2))
                .expect("win B committed")
                .workspace;
            assert_eq!(ws_b.undo_stack().undo_len(), 1);
            if let Some(edge) = expected_edge {
                assert!(matches!(
                    committed.action,
                    LiveTabDragAction::CommittedEdgeOrNestDock {
                        target_window_id,
                        candidate: DockCandidate::EdgeSplit { edge: e, .. },
                        ..
                    } if target_window_id == WindowId::new(2) && e == edge
                ));
                assert!(matches!(ws_b.root(), LayoutNode::Split(_)));
            } else {
                assert!(matches!(
                    committed.action,
                    LiveTabDragAction::CommittedEdgeOrNestDock {
                        target_window_id,
                        candidate: DockCandidate::Nest { .. },
                        ..
                    } if target_window_id == WindowId::new(2)
                ));
                assert_eq!(ws_b.root().max_nesting_depth(), 1);
            }
        }

        let (mut win_multi, multi_slots) = make_window(
            1,
            false,
            LayoutRect::new(0.0, 0.0, 600.0, 500.0),
            &[101, 102, 103],
        );
        let multi_gid = win_multi.workspace.focused_group_id();
        let _ = win_multi
            .workspace
            .create_color_group(
                multi_gid,
                &[multi_slots[0], multi_slots[1]],
                "Team",
                TabGroupColor::Green,
            )
            .expect("color group");
        let (win_dst_m, _) = make_window(
            2,
            true,
            LayoutRect::new(700.0, 0.0, 800.0, 600.0),
            &[201, 202],
        );
        let orig_dst_m = win_dst_m.workspace.root().clone();
        let mut session_m = LiveTabDragSession::begin_whole_window(
            vec![win_dst_m, win_multi],
            WindowId::new(1),
            Point2D::new(200.0, 16.0),
            100,
            DragPolicy::default(),
        )
        .expect("begin whole multi");
        let _ = session_m
            .update_with_context(
                Point2D::new(1460.0, 320.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter right");
        let p_m = session_m
            .update_with_context(
                Point2D::new(1460.0, 320.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview right");
        assert!(p_m.dim_dragged_window);
        assert_eq!(
            session_m
                .window(WindowId::new(2))
                .expect("dst m")
                .workspace
                .root(),
            &orig_dst_m
        );
        let c_m = session_m.commit().expect("commit whole multi");
        assert_eq!(c_m.destroyed_windows, vec![WindowId::new(1)]);
        let dst_m_ws = &session_m.window(WindowId::new(2)).expect("dst m").workspace;
        assert!(matches!(dst_m_ws.root(), LayoutNode::Split(_)));
        assert_eq!(dst_m_ws.root().collect_top_level_group_ids().len(), 2);
        assert_eq!(dst_m_ws.undo_stack().undo_len(), 1);

        for alt_held in [false, true] {
            let (mut win_split, _) = make_window(
                1,
                false,
                LayoutRect::new(0.0, 0.0, 600.0, 500.0),
                &[301, 302],
            );
            let sg = win_split.workspace.focused_group_id();
            let _ = win_split
                .workspace
                .split_group(sg, SplitDirection::Right, ContentId::new(303))
                .expect("split src");
            let (win_dst_s, _) = make_window(
                2,
                true,
                LayoutRect::new(700.0, 0.0, 800.0, 600.0),
                &[401, 402],
            );
            let mut session_s = LiveTabDragSession::begin_whole_window(
                vec![win_dst_s, win_split],
                WindowId::new(1),
                Point2D::new(200.0, 16.0),
                100,
                DragPolicy::default(),
            )
            .expect("begin whole split");
            let _ = session_s
                .update_with_context(
                    Point2D::new(1460.0, 320.0),
                    false,
                    alt_held,
                    100,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("enter");
            let p_s = session_s
                .update_with_context(
                    Point2D::new(1460.0, 320.0),
                    false,
                    alt_held,
                    180,
                    OsTopmostWindowHint::AppWindow(WindowId::new(2)),
                )
                .expect("preview");
            assert!(p_s.dim_dragged_window);
            let c_s = session_s.commit().expect("commit whole split");
            assert_eq!(c_s.destroyed_windows, vec![WindowId::new(1)]);
            let dst_s_ws = &session_s.window(WindowId::new(2)).expect("dst s").workspace;
            assert_eq!(dst_s_ws.undo_stack().undo_len(), 1);
            if alt_held {
                assert!(dst_s_ws.root().max_nesting_depth() >= 1);
            } else {
                assert!(matches!(dst_s_ws.root(), LayoutNode::Split(_)));
                assert_eq!(dst_s_ws.root().collect_top_level_group_ids().len(), 3);
            }
        }
    }

    #[test]
    fn content_preview_accepts_dock_drop_flip_and_leave_cancel_keep_tree_and_undo_clean() {
        let (win_a, slots_a) =
            make_window(1, true, LayoutRect::new(0.0, 0.0, 800.0, 600.0), &[10, 20]);
        let (win_b, _) = make_window(2, false, LayoutRect::new(900.0, 0.0, 800.0, 600.0), &[30]);
        let orig_b_root = win_b.workspace.root().clone();

        let mut session = LiveTabDragSession::begin(
            vec![win_a.clone(), win_b.clone()],
            LiveTabDragStartParams {
                source_window: WindowId::new(1),
                slot_id: slots_a[1],
                press_cursor: Point2D::new(450.0, 18.0),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: 100,
            },
            DragPolicy::default(),
        )
        .expect("begin");
        let detached = session
            .update_with_context(
                Point2D::new(450.0, 140.0),
                false,
                false,
                0,
                OsTopmostWindowHint::Unconstrained,
            )
            .expect("detach");
        let temp_wid = match detached.action {
            LiveTabDragAction::DetachedToNewLiveWindow { new_window_id, .. } => new_window_id,
            other => panic!("expected DetachedToNewLiveWindow, got {other:?}"),
        };
        let _ = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter");
        let preview = session
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview");
        assert!(preview.dim_dragged_window);
        assert!(session.should_dim_dragged_window());

        let flipped = session
            .set_window_accepts_dock_drop(WindowId::new(2), false)
            .expect("flip clears active preview");
        assert!(!flipped.dim_dragged_window);
        assert!(!session.should_dim_dragged_window());
        assert!(session.active_content_preview().is_none());

        let committed = session.commit().expect("commit degraded in place");
        assert!(matches!(
            committed.action,
            LiveTabDragAction::CommittedInPlace { active_window_id, .. }
                if active_window_id == temp_wid
        ));
        assert!(committed.destroyed_windows.is_empty());
        let ws_b = &session.window(WindowId::new(2)).expect("win B").workspace;
        assert_eq!(ws_b.root(), &orig_b_root);
        assert_eq!(ws_b.undo_stack().undo_len(), 0);

        let mut session_cancel = LiveTabDragSession::begin_whole_window(
            vec![win_b, win_a],
            WindowId::new(1),
            Point2D::new(200.0, 16.0),
            200,
            DragPolicy::default(),
        )
        .expect("begin whole cancel");
        let _ = session_cancel
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                100,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("enter");
        let p2 = session_cancel
            .update_with_context(
                Point2D::new(1660.0, 300.0),
                false,
                false,
                180,
                OsTopmostWindowHint::AppWindow(WindowId::new(2)),
            )
            .expect("preview");
        assert!(p2.dim_dragged_window);
        let cancelled = session_cancel.cancel();
        assert!(!cancelled.dim_dragged_window);
        assert!(!session_cancel.should_dim_dragged_window());
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .root(),
            &orig_b_root
        );
        assert_eq!(
            session_cancel
                .window(WindowId::new(2))
                .expect("win B")
                .workspace
                .undo_stack()
                .undo_len(),
            0
        );
    }
}
