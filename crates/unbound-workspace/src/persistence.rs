use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::WorkspaceError;
use crate::history::{ClosedTabHistory, PersistedClosedHistory};
use crate::id::{ContentId, NodeId, WindowId};
use crate::policy::WorkspacePolicy;
use crate::tree::{LayoutNode, MAX_LAYOUT_TREE_DEPTH, TabSlot, TabSlotKind, normalize_tree};
use crate::workspace::Workspace;

pub const WORKSPACE_SESSION_SCHEMA_VERSION: u32 = 1;

pub const MIN_VISIBLE_TITLEBAR_WIDTH: i32 = 120;

pub const MIN_VISIBLE_TITLEBAR_HEIGHT: i32 = 32;

const FALLBACK_WINDOW_WIDTH: i32 = 800;

const FALLBACK_WINDOW_HEIGHT: i32 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PrimaryClosePolicy {
    #[default]
    ExitOrTrayAllWindows,
    PromoteSecondary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkAreaRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl WorkAreaRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn right(self) -> i64 {
        (self.x as i64) + (self.width as i64)
    }

    pub const fn bottom(self) -> i64 {
        (self.y as i64) + (self.height as i64)
    }

    pub const fn is_valid(self) -> bool {
        self.width > 0 && self.height > 0
    }

    pub fn overlap_width(self, other: Self) -> i64 {
        if !self.is_valid() || !other.is_valid() {
            return 0;
        }
        let left = i64::from(self.x).max(i64::from(other.x));
        let right = self.right().min(other.right());
        (right - left).max(0)
    }

    pub fn overlap_height(self, other: Self) -> i64 {
        if !self.is_valid() || !other.is_valid() {
            return 0;
        }
        let top = i64::from(self.y).max(i64::from(other.y));
        let bottom = self.bottom().min(other.bottom());
        (bottom - top).max(0)
    }

    pub fn intersection_area(self, other: Self) -> i64 {
        self.overlap_width(other)
            .saturating_mul(self.overlap_height(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometrySnapshot {
    pub normal_bounds: WorkAreaRect,
    pub is_maximized: bool,
    pub is_pinned: bool,
    pub monitor_id: Option<String>,
}

pub fn clamp_window_to_work_areas(
    geometry: &WindowGeometrySnapshot,
    monitors: &[WorkAreaRect],
) -> WindowGeometrySnapshot {
    let Some(primary_monitor) = monitors.iter().copied().find(|rect| rect.is_valid()) else {
        return geometry.clone();
    };

    let mut bounds = geometry.normal_bounds;
    if bounds.width <= 0 {
        bounds.width = FALLBACK_WINDOW_WIDTH;
    }
    if bounds.height <= 0 {
        bounds.height = FALLBACK_WINDOW_HEIGHT;
    }

    if has_sufficient_titlebar_visibility(bounds, monitors) {
        return WindowGeometrySnapshot {
            normal_bounds: bounds,
            is_maximized: geometry.is_maximized,
            is_pinned: geometry.is_pinned,
            monitor_id: geometry.monitor_id.clone(),
        };
    }

    let mut best_target = primary_monitor;
    let mut best_area: i64 = 0;
    for &mon in monitors {
        if !mon.is_valid() {
            continue;
        }
        let area = bounds.intersection_area(mon);
        if area > best_area {
            best_area = area;
            best_target = mon;
        }
    }

    let clamped_bounds = clamp_rect_into_monitor(bounds, best_target);

    WindowGeometrySnapshot {
        normal_bounds: clamped_bounds,
        is_maximized: geometry.is_maximized,
        is_pinned: geometry.is_pinned,
        monitor_id: geometry.monitor_id.clone(),
    }
}

fn has_sufficient_titlebar_visibility(bounds: WorkAreaRect, monitors: &[WorkAreaRect]) -> bool {
    let titlebar_height = bounds.height.min(MIN_VISIBLE_TITLEBAR_HEIGHT);
    let min_visible_width = i64::from(bounds.width.min(MIN_VISIBLE_TITLEBAR_WIDTH));
    let min_visible_height = i64::from(titlebar_height);

    let titlebar_rect = WorkAreaRect::new(bounds.x, bounds.y, bounds.width, titlebar_height);

    monitors
        .iter()
        .copied()
        .filter(|rect| rect.is_valid())
        .any(|mon| {
            let top_within_monitor =
                i64::from(bounds.y) >= i64::from(mon.y) && i64::from(bounds.y) < mon.bottom();
            top_within_monitor
                && titlebar_rect.overlap_width(mon) >= min_visible_width
                && titlebar_rect.overlap_height(mon) >= min_visible_height
        })
}

fn clamp_rect_into_monitor(bounds: WorkAreaRect, target: WorkAreaRect) -> WorkAreaRect {
    let clamped_width = bounds.width.clamp(1, target.width);
    let clamped_height = bounds.height.clamp(1, target.height);

    let max_x = (i64::from(target.x) + i64::from(target.width) - i64::from(clamped_width))
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let max_y = (i64::from(target.y) + i64::from(target.height) - i64::from(clamped_height))
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;

    let clamped_x = bounds.x.clamp(target.x, max_x);
    let clamped_y = bounds.y.clamp(target.y, max_y);

    WorkAreaRect::new(clamped_x, clamped_y, clamped_width, clamped_height)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowSessionSnapshot {
    pub window_id: WindowId,
    pub geometry: WindowGeometrySnapshot,
    pub root: LayoutNode,
    pub focused_group_id: NodeId,
    pub zoomed_group_id: Option<NodeId>,
}

impl WindowSessionSnapshot {
    pub fn from_workspace(workspace: &Workspace, geometry: WindowGeometrySnapshot) -> Self {
        Self {
            window_id: workspace.window_id(),
            geometry,
            root: workspace.root().clone(),
            focused_group_id: workspace.focused_group_id(),
            zoomed_group_id: workspace.zoomed_group_id(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceSessionSnapshot {
    pub schema_version: u32,
    pub primary_close_policy: PrimaryClosePolicy,
    pub primary_window: WindowSessionSnapshot,
    pub secondary_windows: Vec<WindowSessionSnapshot>,
    pub closed_history: PersistedClosedHistory,
    pub page_payloads: BTreeMap<ContentId, String>,
}

impl WorkspaceSessionSnapshot {
    pub fn new(
        primary_close_policy: PrimaryClosePolicy,
        primary_window: WindowSessionSnapshot,
        secondary_windows: Vec<WindowSessionSnapshot>,
        closed_history: &ClosedTabHistory,
        page_payloads: BTreeMap<ContentId, String>,
    ) -> Self {
        Self {
            schema_version: WORKSPACE_SESSION_SCHEMA_VERSION,
            primary_close_policy,
            primary_window,
            secondary_windows,
            closed_history: closed_history.to_persisted_snapshot(),
            page_payloads,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedCorruptedPage {
    pub window_id: WindowId,
    pub content_id: ContentId,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RestoredWindowSession {
    pub window_id: WindowId,
    pub is_main_window: bool,
    pub workspace: Workspace,
    pub geometry: WindowGeometrySnapshot,
    pub payloads: BTreeMap<ContentId, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RestoredWorkspaceSession {
    pub primary_close_policy: PrimaryClosePolicy,
    pub primary_window: RestoredWindowSession,
    pub secondary_windows: Vec<RestoredWindowSession>,
    pub closed_history: ClosedTabHistory,
    pub skipped_pages: Vec<SkippedCorruptedPage>,
    pub dropped_secondary_windows: Vec<WindowId>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SessionRestoreError {
    UnsupportedSchemaVersion {
        found: u32,
        supported: u32,
    },
    PrimaryWindowEmpty,
    InvalidLayout {
        window_id: WindowId,
        error: WorkspaceError,
    },
}

impl fmt::Display for SessionRestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedSchemaVersion { found, supported } => {
                write!(
                    f,
                    "unsupported workspace session schema version {found}, expected {supported}"
                )
            }
            Self::PrimaryWindowEmpty => {
                write!(
                    f,
                    "primary window has no valid pages left after tolerant recovery"
                )
            }
            Self::InvalidLayout { window_id, error } => {
                write!(
                    f,
                    "restored layout validation failed for {window_id}: {error}"
                )
            }
        }
    }
}

impl std::error::Error for SessionRestoreError {}

pub fn restore_session_tolerant<F>(
    snapshot: &WorkspaceSessionSnapshot,
    monitors: &[WorkAreaRect],
    policy: &WorkspacePolicy,
    mut validate_payload: F,
) -> Result<RestoredWorkspaceSession, SessionRestoreError>
where
    F: FnMut(ContentId, Option<&str>) -> Result<(), String>,
{
    if snapshot.schema_version != WORKSPACE_SESSION_SCHEMA_VERSION {
        return Err(SessionRestoreError::UnsupportedSchemaVersion {
            found: snapshot.schema_version,
            supported: WORKSPACE_SESSION_SCHEMA_VERSION,
        });
    }

    let mut skipped_pages = Vec::new();
    let mut dropped_secondary_windows = Vec::new();

    let primary_window = restore_single_window(
        &snapshot.primary_window,
        true,
        &snapshot.page_payloads,
        monitors,
        policy,
        &mut validate_payload,
        &mut skipped_pages,
    )?
    .ok_or(SessionRestoreError::PrimaryWindowEmpty)?;

    let mut secondary_windows = Vec::with_capacity(snapshot.secondary_windows.len());
    for secondary in &snapshot.secondary_windows {
        match restore_single_window(
            secondary,
            false,
            &snapshot.page_payloads,
            monitors,
            policy,
            &mut validate_payload,
            &mut skipped_pages,
        )? {
            Some(restored) => secondary_windows.push(restored),
            None => dropped_secondary_windows.push(secondary.window_id),
        }
    }

    let closed_history = ClosedTabHistory::from_persisted_snapshot(
        &snapshot.closed_history,
        policy.closed_history_limit,
    );

    Ok(RestoredWorkspaceSession {
        primary_close_policy: snapshot.primary_close_policy,
        primary_window,
        secondary_windows,
        closed_history,
        skipped_pages,
        dropped_secondary_windows,
    })
}

fn restore_single_window<F>(
    window_snapshot: &WindowSessionSnapshot,
    is_main_window: bool,
    all_payloads: &BTreeMap<ContentId, String>,
    monitors: &[WorkAreaRect],
    policy: &WorkspacePolicy,
    validate_payload: &mut F,
    skipped_pages: &mut Vec<SkippedCorruptedPage>,
) -> Result<Option<RestoredWindowSession>, SessionRestoreError>
where
    F: FnMut(ContentId, Option<&str>) -> Result<(), String>,
{
    let mut kept_payloads = BTreeMap::new();
    let window_id = window_snapshot.window_id;

    let pruned = prune_layout_slots(window_snapshot.root.clone(), &mut |content_id| {
        let payload = all_payloads.get(&content_id).map(String::as_str);
        match validate_payload(content_id, payload) {
            Ok(()) => {
                if let Some(raw) = payload {
                    kept_payloads.insert(content_id, raw.to_owned());
                }
                false
            }
            Err(reason) => {
                skipped_pages.push(SkippedCorruptedPage {
                    window_id,
                    content_id,
                    reason,
                });
                true
            }
        }
    });

    let Some(pruned_root) = pruned else {
        return Ok(None);
    };
    let Some(normalized_root) = normalize_tree(pruned_root, policy) else {
        return Ok(None);
    };

    let mut workspace =
        Workspace::from_tree(window_id, is_main_window, normalized_root, policy.clone())
            .map_err(|error| SessionRestoreError::InvalidLayout { window_id, error })?;

    let _ = workspace.focus_group(window_snapshot.focused_group_id);
    if let Some(zoomed_id) = window_snapshot.zoomed_group_id {
        let _ = workspace.toggle_zoom(Some(zoomed_id));
    }

    let clamped_geometry = clamp_window_to_work_areas(&window_snapshot.geometry, monitors);

    Ok(Some(RestoredWindowSession {
        window_id,
        is_main_window,
        workspace,
        geometry: clamped_geometry,
        payloads: kept_payloads,
    }))
}

pub(crate) fn prune_layout_slots(
    node: LayoutNode,
    should_remove: &mut impl FnMut(ContentId) -> bool,
) -> Option<LayoutNode> {
    prune_layout_slots_inner(node, should_remove, 0)
}

fn prune_layout_slots_inner(
    node: LayoutNode,
    should_remove: &mut impl FnMut(ContentId) -> bool,
    depth: usize,
) -> Option<LayoutNode> {
    if depth > MAX_LAYOUT_TREE_DEPTH {
        return None;
    }
    match node {
        LayoutNode::TabGroup(mut group) => {
            let mut kept_slots = Vec::with_capacity(group.slots.len());
            for slot in group.slots.drain(..) {
                match slot.kind {
                    TabSlotKind::Page(cid) => {
                        if !should_remove(cid) {
                            kept_slots.push(slot);
                        }
                    }
                    TabSlotKind::Nested(sub) => {
                        if let Some(pruned_sub) =
                            prune_layout_slots_inner(*sub, should_remove, depth + 1)
                        {
                            kept_slots.push(TabSlot {
                                id: slot.id,
                                pinned: slot.pinned,
                                custom_title: slot.custom_title,
                                color_group_id: slot.color_group_id,
                                kind: TabSlotKind::Nested(Box::new(pruned_sub)),
                            });
                        }
                    }
                }
            }

            if kept_slots.is_empty() {
                return None;
            }

            group.slots = kept_slots;
            let active_valid = group
                .active_slot
                .is_some_and(|sid| group.slots.iter().any(|s| s.id == sid));
            if !active_valid {
                group.active_slot = group.slots.first().map(|s| s.id);
            }
            Some(LayoutNode::TabGroup(group))
        }
        LayoutNode::Split(mut split) => {
            let mut kept_children = Vec::with_capacity(split.children.len());
            let mut kept_weights = Vec::with_capacity(split.weights.len());

            for (idx, child) in split.children.into_iter().enumerate() {
                let weight = split.weights.get(idx).copied().unwrap_or(1.0);
                if let Some(pruned_child) =
                    prune_layout_slots_inner(child, should_remove, depth + 1)
                {
                    kept_children.push(pruned_child);
                    kept_weights.push(weight);
                }
            }

            if kept_children.is_empty() {
                return None;
            }

            split.children = kept_children;
            split.weights = kept_weights;
            Some(LayoutNode::Split(split))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{ClosedTabCapturePolicy, ClosedTabPayload, RestoreAnchor};
    use crate::id::SlotId;
    use crate::tree::{SplitNode, SplitOrientation, TabGroupNode};

    fn make_geometry(x: i32, y: i32, width: i32, height: i32) -> WindowGeometrySnapshot {
        WindowGeometrySnapshot {
            normal_bounds: WorkAreaRect::new(x, y, width, height),
            is_maximized: false,
            is_pinned: false,
            monitor_id: Some("display-1".to_owned()),
        }
    }

    fn make_split_tree() -> LayoutNode {
        let left = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(2),
            vec![
                TabSlot::page(SlotId::new(1), ContentId::new(101)),
                TabSlot::page(SlotId::new(2), ContentId::new(102)),
            ],
        ));
        let right = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(3),
            vec![TabSlot::page(SlotId::new(3), ContentId::new(103))],
        ));
        LayoutNode::Split(SplitNode::new_equal(
            NodeId::new(1),
            SplitOrientation::Horizontal,
            vec![left, right],
        ))
    }

    #[test]
    fn primary_close_policy_defaults_to_exit_or_tray() {
        assert_eq!(
            PrimaryClosePolicy::default(),
            PrimaryClosePolicy::ExitOrTrayAllWindows
        );
    }

    #[test]
    fn clamp_preserves_window_on_negative_coordinate_secondary_monitor() {
        let primary = WorkAreaRect::new(0, 0, 1920, 1080);
        let left_monitor = WorkAreaRect::new(-1920, 0, 1920, 1080);
        let geom = make_geometry(-1600, 120, 1200, 800);

        let clamped = clamp_window_to_work_areas(&geom, &[primary, left_monitor]);
        assert_eq!(clamped.normal_bounds, geom.normal_bounds);
    }

    #[test]
    fn clamp_pulls_unplugged_monitor_window_back_to_primary_and_caps_size() {
        let primary = WorkAreaRect::new(0, 0, 1920, 1080);
        let geom = make_geometry(2400, 100, 2560, 1440);

        let clamped = clamp_window_to_work_areas(&geom, &[primary]);
        assert_eq!(clamped.normal_bounds, WorkAreaRect::new(0, 0, 1920, 1080));
    }

    #[test]
    fn clamp_pulls_negative_unplugged_monitor_window_back_to_primary() {
        let primary = WorkAreaRect::new(0, 0, 1920, 1080);
        let geom = make_geometry(-1400, 80, 1000, 700);

        let clamped = clamp_window_to_work_areas(&geom, &[primary]);
        assert_eq!(clamped.normal_bounds, WorkAreaRect::new(0, 80, 1000, 700));
    }

    #[test]
    fn clamp_fixes_window_whose_titlebar_is_off_top_edge() {
        let primary = WorkAreaRect::new(0, 0, 1920, 1080);
        let geom = make_geometry(200, -60, 900, 600);

        let clamped = clamp_window_to_work_areas(&geom, &[primary]);
        assert_eq!(clamped.normal_bounds, WorkAreaRect::new(200, 0, 900, 600));
    }

    #[test]
    fn restore_session_tolerant_skips_corrupted_page_and_normalizes_split() {
        let policy = WorkspacePolicy::default();
        let primary_monitor = WorkAreaRect::new(0, 0, 1920, 1080);

        let primary_win = WindowSessionSnapshot {
            window_id: WindowId::new(1),
            geometry: make_geometry(2500, 50, 1280, 720),
            root: make_split_tree(),
            focused_group_id: NodeId::new(3),
            zoomed_group_id: None,
        };

        let mut history = ClosedTabHistory::default();
        history.push_single_tab(
            ClosedTabPayload {
                content_id: ContentId::new(901),
                title: "Notes".to_owned(),
                icon_key: None,
                pinned: false,
                opaque_state: Some("state-ok".to_owned()),
                persistable: true,
            },
            RestoreAnchor {
                window_id: WindowId::new(1),
                group_id: NodeId::new(2),
                tab_index: 0,
            },
            ClosedTabCapturePolicy::normal(),
            1_700_000_000_000,
        );
        history.push_single_tab(
            ClosedTabPayload {
                content_id: ContentId::new(902),
                title: "Secret".to_owned(),
                icon_key: None,
                pinned: false,
                opaque_state: Some("secret-token".to_owned()),
                persistable: false,
            },
            RestoreAnchor {
                window_id: WindowId::new(1),
                group_id: NodeId::new(2),
                tab_index: 1,
            },
            ClosedTabCapturePolicy::ephemeral(),
            1_700_000_001_000,
        );

        let mut payloads = BTreeMap::new();
        payloads.insert(ContentId::new(101), "{\"kind\":\"editor\"}".to_owned());
        payloads.insert(ContentId::new(102), "{\"kind\":\"terminal\"}".to_owned());
        payloads.insert(ContentId::new(103), "CORRUPTED_JSON".to_owned());

        let snapshot = WorkspaceSessionSnapshot::new(
            PrimaryClosePolicy::PromoteSecondary,
            primary_win,
            Vec::new(),
            &history,
            payloads,
        );

        let json = serde_json::to_string(&snapshot).expect("serialize session snapshot");
        let decoded: WorkspaceSessionSnapshot =
            serde_json::from_str(&json).expect("deserialize session snapshot");

        let restored = restore_session_tolerant(
            &decoded,
            &[primary_monitor],
            &policy,
            |_cid, raw| match raw {
                Some(text) if text.starts_with('{') => Ok(()),
                _ => Err("invalid json payload".to_owned()),
            },
        )
        .expect("tolerant restore should succeed");

        assert_eq!(restored.skipped_pages.len(), 1);
        assert_eq!(restored.skipped_pages[0].content_id, ContentId::new(103));
        assert!(matches!(
            restored.primary_window.workspace.root(),
            LayoutNode::TabGroup(group) if group.id == NodeId::new(2) && group.slots.len() == 2
        ));
        assert_eq!(
            restored.primary_window.workspace.focused_group_id(),
            NodeId::new(2)
        );
        assert_eq!(
            restored.primary_window.geometry.normal_bounds,
            WorkAreaRect::new(640, 50, 1280, 720)
        );
        assert_eq!(restored.closed_history.len(), 1);
        assert_eq!(
            restored.primary_close_policy,
            PrimaryClosePolicy::PromoteSecondary
        );
    }

    #[test]
    fn restore_session_tolerant_rejects_unsupported_schema_version() {
        let policy = WorkspacePolicy::default();
        let primary_win = WindowSessionSnapshot {
            window_id: WindowId::new(1),
            geometry: make_geometry(0, 0, 1200, 800),
            root: make_split_tree(),
            focused_group_id: NodeId::new(2),
            zoomed_group_id: None,
        };
        let mut snapshot = WorkspaceSessionSnapshot::new(
            PrimaryClosePolicy::ExitOrTrayAllWindows,
            primary_win,
            Vec::new(),
            &ClosedTabHistory::default(),
            BTreeMap::new(),
        );
        snapshot.schema_version = 999;

        let err = restore_session_tolerant(&snapshot, &[], &policy, |_, _| Ok(()))
            .expect_err("future schema version must fail");
        assert_eq!(
            err,
            SessionRestoreError::UnsupportedSchemaVersion {
                found: 999,
                supported: WORKSPACE_SESSION_SCHEMA_VERSION,
            }
        );
    }

    #[test]
    fn restore_session_tolerant_drops_fully_corrupted_secondary_window() {
        let policy = WorkspacePolicy::default();
        let primary_monitor = WorkAreaRect::new(0, 0, 1920, 1080);

        let primary_win = WindowSessionSnapshot {
            window_id: WindowId::new(1),
            geometry: make_geometry(100, 100, 1000, 700),
            root: LayoutNode::TabGroup(TabGroupNode::new(
                NodeId::new(1),
                vec![TabSlot::page(SlotId::new(1), ContentId::new(1))],
            )),
            focused_group_id: NodeId::new(1),
            zoomed_group_id: None,
        };
        let broken_secondary = WindowSessionSnapshot {
            window_id: WindowId::new(2),
            geometry: make_geometry(200, 200, 800, 600),
            root: LayoutNode::TabGroup(TabGroupNode::new(
                NodeId::new(10),
                vec![TabSlot::page(SlotId::new(10), ContentId::new(2))],
            )),
            focused_group_id: NodeId::new(10),
            zoomed_group_id: None,
        };

        let mut payloads = BTreeMap::new();
        payloads.insert(ContentId::new(1), "ok".to_owned());
        payloads.insert(ContentId::new(2), "bad".to_owned());

        let snapshot = WorkspaceSessionSnapshot::new(
            PrimaryClosePolicy::ExitOrTrayAllWindows,
            primary_win,
            vec![broken_secondary],
            &ClosedTabHistory::default(),
            payloads,
        );

        let restored = restore_session_tolerant(
            &snapshot,
            &[primary_monitor],
            &policy,
            |_cid, raw| match raw {
                Some("ok") => Ok(()),
                _ => Err("corrupted secondary page".to_owned()),
            },
        )
        .expect("broken secondary window should not crash primary restore");

        assert!(restored.secondary_windows.is_empty());
        assert_eq!(restored.dropped_secondary_windows, vec![WindowId::new(2)]);
        assert_eq!(restored.skipped_pages.len(), 1);
        assert_eq!(restored.skipped_pages[0].window_id, WindowId::new(2));
    }
}
