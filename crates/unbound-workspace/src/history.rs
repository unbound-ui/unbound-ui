use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::id::{ContentId, NodeId, SlotId, WindowId};
use crate::persistence::{
    WindowGeometrySnapshot, WorkAreaRect, clamp_window_to_work_areas, prune_layout_slots,
};
use crate::tree::{LayoutNode, TabSlot, TabSlotKind};
use crate::workspace::Workspace;

pub const DEFAULT_CLOSED_HISTORY_LIMIT: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedTabPayload {
    pub content_id: ContentId,
    pub title: String,
    pub icon_key: Option<String>,
    pub pinned: bool,
    pub opaque_state: Option<String>,
    pub persistable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ClosedTabCapturePolicy {
    pub skip_history: bool,
    pub persistable: bool,
}

impl Default for ClosedTabCapturePolicy {
    fn default() -> Self {
        Self::normal()
    }
}

impl ClosedTabCapturePolicy {
    pub const fn normal() -> Self {
        Self {
            skip_history: false,
            persistable: true,
        }
    }

    pub const fn ephemeral() -> Self {
        Self {
            skip_history: false,
            persistable: false,
        }
    }

    pub const fn incognito() -> Self {
        Self {
            skip_history: true,
            persistable: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RestoreAnchor {
    pub window_id: WindowId,
    pub group_id: NodeId,
    pub tab_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedTabItem {
    pub payload: ClosedTabPayload,
    pub anchor: RestoreAnchor,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClosedEntry {
    SingleTab {
        entry_id: u64,
        closed_at_epoch_ms: u64,
        payload: ClosedTabPayload,
        anchor: RestoreAnchor,
    },
    BatchTabs {
        entry_id: u64,
        closed_at_epoch_ms: u64,
        entries: Vec<ClosedTabItem>,
        reason: String,
    },
    NestedWorkbench {
        entry_id: u64,
        closed_at_epoch_ms: u64,
        title: Option<String>,
        pinned: bool,
        body_tree: LayoutNode,
        payloads: Vec<ClosedTabPayload>,
        anchor: RestoreAnchor,
    },
    ClosedWindow {
        entry_id: u64,
        closed_at_epoch_ms: u64,
        window_geometry: WindowGeometrySnapshot,
        root_tree: LayoutNode,
        payloads: Vec<ClosedTabPayload>,
    },
}

impl ClosedEntry {
    pub const fn entry_id(&self) -> u64 {
        match self {
            Self::SingleTab { entry_id, .. }
            | Self::BatchTabs { entry_id, .. }
            | Self::NestedWorkbench { entry_id, .. }
            | Self::ClosedWindow { entry_id, .. } => *entry_id,
        }
    }

    pub const fn closed_at_epoch_ms(&self) -> u64 {
        match self {
            Self::SingleTab {
                closed_at_epoch_ms, ..
            }
            | Self::BatchTabs {
                closed_at_epoch_ms, ..
            }
            | Self::NestedWorkbench {
                closed_at_epoch_ms, ..
            }
            | Self::ClosedWindow {
                closed_at_epoch_ms, ..
            } => *closed_at_epoch_ms,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PersistedClosedHistory {
    pub entries: Vec<ClosedEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClosedTabHistory {
    entries: Vec<ClosedEntry>,
    max_entries: usize,
    next_entry_id: u64,
}

impl Default for ClosedTabHistory {
    fn default() -> Self {
        Self::new(DEFAULT_CLOSED_HISTORY_LIMIT)
    }
}

impl ClosedTabHistory {
    pub const fn new(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            max_entries,
            next_entry_id: 1,
        }
    }

    pub const fn max_entries(&self) -> usize {
        self.max_entries
    }

    pub fn set_max_entries(&mut self, max_entries: usize) {
        self.max_entries = max_entries;
        self.enforce_capacity();
    }

    pub fn entries(&self) -> &[ClosedEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn push_single_tab(
        &mut self,
        mut payload: ClosedTabPayload,
        anchor: RestoreAnchor,
        policy: ClosedTabCapturePolicy,
        closed_at_epoch_ms: u64,
    ) -> Option<u64> {
        if policy.skip_history || self.max_entries == 0 {
            return None;
        }
        payload.persistable = payload.persistable && policy.persistable;
        let entry_id = self.allocate_entry_id();
        self.insert_latest(ClosedEntry::SingleTab {
            entry_id,
            closed_at_epoch_ms,
            payload,
            anchor,
        });
        Some(entry_id)
    }

    pub fn push_batch_tabs(
        &mut self,
        items: Vec<(ClosedTabItem, ClosedTabCapturePolicy)>,
        reason: impl Into<String>,
        closed_at_epoch_ms: u64,
    ) -> Option<u64> {
        if self.max_entries == 0 {
            return None;
        }
        let filtered: Vec<ClosedTabItem> = items
            .into_iter()
            .filter_map(|(mut item, policy)| {
                if policy.skip_history {
                    return None;
                }
                item.payload.persistable = item.payload.persistable && policy.persistable;
                Some(item)
            })
            .collect();
        if filtered.is_empty() {
            return None;
        }
        let entry_id = self.allocate_entry_id();
        self.insert_latest(ClosedEntry::BatchTabs {
            entry_id,
            closed_at_epoch_ms,
            entries: filtered,
            reason: reason.into(),
        });
        Some(entry_id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_nested_workbench(
        &mut self,
        title: Option<String>,
        pinned: bool,
        body_tree: LayoutNode,
        mut payloads: Vec<ClosedTabPayload>,
        anchor: RestoreAnchor,
        policy: ClosedTabCapturePolicy,
        closed_at_epoch_ms: u64,
    ) -> Option<u64> {
        if policy.skip_history || self.max_entries == 0 {
            return None;
        }
        if !policy.persistable {
            for payload in &mut payloads {
                payload.persistable = false;
            }
        }
        let entry_id = self.allocate_entry_id();
        self.insert_latest(ClosedEntry::NestedWorkbench {
            entry_id,
            closed_at_epoch_ms,
            title,
            pinned,
            body_tree,
            payloads,
            anchor,
        });
        Some(entry_id)
    }

    pub fn push_closed_window(
        &mut self,
        window_geometry: WindowGeometrySnapshot,
        root_tree: LayoutNode,
        mut payloads: Vec<ClosedTabPayload>,
        policy: ClosedTabCapturePolicy,
        closed_at_epoch_ms: u64,
    ) -> Option<u64> {
        if policy.skip_history || self.max_entries == 0 {
            return None;
        }
        if !policy.persistable {
            for payload in &mut payloads {
                payload.persistable = false;
            }
        }
        let entry_id = self.allocate_entry_id();
        self.insert_latest(ClosedEntry::ClosedWindow {
            entry_id,
            closed_at_epoch_ms,
            window_geometry,
            root_tree,
            payloads,
        });
        Some(entry_id)
    }

    pub fn push_closed_slot<F>(
        &mut self,
        slot: &TabSlot,
        anchor: RestoreAnchor,
        policy: ClosedTabCapturePolicy,
        closed_at_epoch_ms: u64,
        mut build_payload: F,
    ) -> Option<u64>
    where
        F: FnMut(ContentId) -> ClosedTabPayload,
    {
        match &slot.kind {
            TabSlotKind::Page(cid) => {
                let mut payload = build_payload(*cid);
                payload.pinned = slot.pinned;
                self.push_single_tab(payload, anchor, policy, closed_at_epoch_ms)
            }
            TabSlotKind::Nested(body) => {
                let payloads = body
                    .collect_content_ids()
                    .into_iter()
                    .map(build_payload)
                    .collect();
                self.push_nested_workbench(
                    slot.custom_title.clone(),
                    slot.pinned,
                    (**body).clone(),
                    payloads,
                    anchor,
                    policy,
                    closed_at_epoch_ms,
                )
            }
        }
    }

    pub fn pop_latest(&mut self) -> Option<ClosedEntry> {
        if self.entries.is_empty() {
            return None;
        }
        Some(self.entries.remove(0))
    }

    pub fn take_by_id(&mut self, entry_id: u64) -> Option<ClosedEntry> {
        let idx = self
            .entries
            .iter()
            .position(|entry| entry.entry_id() == entry_id)?;
        Some(self.entries.remove(idx))
    }

    pub fn take_batch_item(&mut self, entry_id: u64, item_index: usize) -> Option<ClosedTabItem> {
        let entry_pos = self
            .entries
            .iter()
            .position(|entry| entry.entry_id() == entry_id)?;

        let (removed_item, should_remove_entry) = match &mut self.entries[entry_pos] {
            ClosedEntry::BatchTabs { entries, .. } => {
                if item_index >= entries.len() {
                    return None;
                }
                let item = entries.remove(item_index);
                (item, entries.is_empty())
            }
            _ => return None,
        };

        if should_remove_entry {
            self.entries.remove(entry_pos);
        }

        Some(removed_item)
    }

    pub fn to_persisted_snapshot(&self) -> PersistedClosedHistory {
        let entries = self
            .entries
            .iter()
            .filter_map(filter_entry_for_persistence)
            .collect();
        PersistedClosedHistory { entries }
    }

    pub fn from_persisted_snapshot(snapshot: &PersistedClosedHistory, max_entries: usize) -> Self {
        let entries: Vec<ClosedEntry> = snapshot
            .entries
            .iter()
            .filter_map(filter_entry_for_persistence)
            .take(max_entries)
            .collect();
        let max_id = entries.iter().map(ClosedEntry::entry_id).max().unwrap_or(0);
        Self {
            entries,
            max_entries,
            next_entry_id: max_id.saturating_add(1),
        }
    }

    fn allocate_entry_id(&mut self) -> u64 {
        let id = self.next_entry_id;
        self.next_entry_id = self.next_entry_id.saturating_add(1);
        id
    }

    fn insert_latest(&mut self, entry: ClosedEntry) {
        self.entries.insert(0, entry);
        self.enforce_capacity();
    }

    fn enforce_capacity(&mut self) {
        if self.entries.len() > self.max_entries {
            self.entries.truncate(self.max_entries);
        }
    }
}

fn filter_entry_for_persistence(entry: &ClosedEntry) -> Option<ClosedEntry> {
    match entry {
        ClosedEntry::SingleTab {
            entry_id,
            closed_at_epoch_ms,
            payload,
            anchor,
        } => {
            if !payload.persistable {
                return None;
            }
            Some(ClosedEntry::SingleTab {
                entry_id: *entry_id,
                closed_at_epoch_ms: *closed_at_epoch_ms,
                payload: payload.clone(),
                anchor: *anchor,
            })
        }
        ClosedEntry::BatchTabs {
            entry_id,
            closed_at_epoch_ms,
            entries,
            reason,
        } => {
            let kept: Vec<ClosedTabItem> = entries
                .iter()
                .filter(|item| item.payload.persistable)
                .cloned()
                .collect();
            if kept.is_empty() {
                return None;
            }
            Some(ClosedEntry::BatchTabs {
                entry_id: *entry_id,
                closed_at_epoch_ms: *closed_at_epoch_ms,
                entries: kept,
                reason: reason.clone(),
            })
        }
        ClosedEntry::NestedWorkbench {
            entry_id,
            closed_at_epoch_ms,
            title,
            pinned,
            body_tree,
            payloads,
            anchor,
        } => {
            let (pruned_tree, kept_payloads) =
                filter_tree_and_payloads_for_persistence(body_tree, payloads)?;
            Some(ClosedEntry::NestedWorkbench {
                entry_id: *entry_id,
                closed_at_epoch_ms: *closed_at_epoch_ms,
                title: title.clone(),
                pinned: *pinned,
                body_tree: pruned_tree,
                payloads: kept_payloads,
                anchor: *anchor,
            })
        }
        ClosedEntry::ClosedWindow {
            entry_id,
            closed_at_epoch_ms,
            window_geometry,
            root_tree,
            payloads,
        } => {
            let (pruned_tree, kept_payloads) =
                filter_tree_and_payloads_for_persistence(root_tree, payloads)?;
            Some(ClosedEntry::ClosedWindow {
                entry_id: *entry_id,
                closed_at_epoch_ms: *closed_at_epoch_ms,
                window_geometry: window_geometry.clone(),
                root_tree: pruned_tree,
                payloads: kept_payloads,
            })
        }
    }
}

fn filter_tree_and_payloads_for_persistence(
    tree: &LayoutNode,
    payloads: &[ClosedTabPayload],
) -> Option<(LayoutNode, Vec<ClosedTabPayload>)> {
    let blocked_ids: HashSet<ContentId> = payloads
        .iter()
        .filter(|payload| !payload.persistable)
        .map(|payload| payload.content_id)
        .collect();

    if blocked_ids.is_empty() {
        return Some((tree.clone(), payloads.to_vec()));
    }

    let kept_payloads: Vec<ClosedTabPayload> = payloads
        .iter()
        .filter(|payload| payload.persistable)
        .cloned()
        .collect();
    if kept_payloads.is_empty() {
        return None;
    }

    let pruned_tree = prune_layout_slots(tree.clone(), &mut |cid| blocked_ids.contains(&cid))?;
    Some((pruned_tree, kept_payloads))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExistingTabLocation {
    pub window_id: WindowId,
    pub group_id: NodeId,
    pub slot_id: SlotId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RestoreTarget {
    pub window_id: WindowId,
    pub group_id: NodeId,
    pub insert_index: usize,
    pub activate: bool,
    pub used_fallback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatchRestoreItemPlan {
    ActivateExistingSingleton {
        content_id: ContentId,
        window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
    },
    RestoreTab {
        payload: ClosedTabPayload,
        target: RestoreTarget,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RestorePlan {
    ActivateExistingSingleton {
        window_id: WindowId,
        group_id: NodeId,
        slot_id: SlotId,
    },
    RestoreSingleTab {
        payload: ClosedTabPayload,
        target: RestoreTarget,
    },
    RestoreBatchTabs {
        items: Vec<BatchRestoreItemPlan>,
        reason: String,
    },
    RestoreNestedWorkbench {
        title: Option<String>,
        pinned: bool,
        body_tree: LayoutNode,
        payloads: Vec<ClosedTabPayload>,
        target: RestoreTarget,
    },
    RecreateWindow {
        clamped_geometry: WindowGeometrySnapshot,
        root_tree: LayoutNode,
        payloads: Vec<ClosedTabPayload>,
    },
    NoAvailableTarget,
}

#[derive(Debug, Clone, Copy)]
pub struct RestoreContext<'a> {
    pub live_windows: &'a [&'a Workspace],
    pub focused_window_id: Option<WindowId>,
    pub monitors: &'a [WorkAreaRect],
}

pub fn resolve_restore_plan<F>(
    entry: &ClosedEntry,
    ctx: &RestoreContext<'_>,
    mut find_existing_singleton: F,
) -> RestorePlan
where
    F: FnMut(ContentId) -> Option<ExistingTabLocation>,
{
    match entry {
        ClosedEntry::SingleTab {
            payload, anchor, ..
        } => {
            if let Some(existing) = find_existing_singleton(payload.content_id) {
                return RestorePlan::ActivateExistingSingleton {
                    window_id: existing.window_id,
                    group_id: existing.group_id,
                    slot_id: existing.slot_id,
                };
            }
            match resolve_anchor_target(*anchor, ctx) {
                Some(target) => RestorePlan::RestoreSingleTab {
                    payload: payload.clone(),
                    target,
                },
                None => RestorePlan::NoAvailableTarget,
            }
        }
        ClosedEntry::BatchTabs {
            entries, reason, ..
        } => {
            let mut item_plans = Vec::with_capacity(entries.len());
            for item in entries {
                if let Some(existing) = find_existing_singleton(item.payload.content_id) {
                    item_plans.push(BatchRestoreItemPlan::ActivateExistingSingleton {
                        content_id: item.payload.content_id,
                        window_id: existing.window_id,
                        group_id: existing.group_id,
                        slot_id: existing.slot_id,
                    });
                    continue;
                }
                let Some(target) = resolve_anchor_target(item.anchor, ctx) else {
                    return RestorePlan::NoAvailableTarget;
                };
                item_plans.push(BatchRestoreItemPlan::RestoreTab {
                    payload: item.payload.clone(),
                    target,
                });
            }
            RestorePlan::RestoreBatchTabs {
                items: item_plans,
                reason: reason.clone(),
            }
        }
        ClosedEntry::NestedWorkbench {
            title,
            pinned,
            body_tree,
            payloads,
            anchor,
            ..
        } => match resolve_anchor_target(*anchor, ctx) {
            Some(target) => RestorePlan::RestoreNestedWorkbench {
                title: title.clone(),
                pinned: *pinned,
                body_tree: body_tree.clone(),
                payloads: payloads.clone(),
                target,
            },
            None => RestorePlan::NoAvailableTarget,
        },
        ClosedEntry::ClosedWindow {
            window_geometry,
            root_tree,
            payloads,
            ..
        } => {
            let clamped_geometry = clamp_window_to_work_areas(window_geometry, ctx.monitors);
            RestorePlan::RecreateWindow {
                clamped_geometry,
                root_tree: root_tree.clone(),
                payloads: payloads.clone(),
            }
        }
    }
}

pub fn resolve_single_item_restore_plan<F>(
    item: &ClosedTabItem,
    ctx: &RestoreContext<'_>,
    mut find_existing_singleton: F,
) -> RestorePlan
where
    F: FnMut(ContentId) -> Option<ExistingTabLocation>,
{
    if let Some(existing) = find_existing_singleton(item.payload.content_id) {
        return RestorePlan::ActivateExistingSingleton {
            window_id: existing.window_id,
            group_id: existing.group_id,
            slot_id: existing.slot_id,
        };
    }
    match resolve_anchor_target(item.anchor, ctx) {
        Some(target) => RestorePlan::RestoreSingleTab {
            payload: item.payload.clone(),
            target,
        },
        None => RestorePlan::NoAvailableTarget,
    }
}

fn resolve_anchor_target(anchor: RestoreAnchor, ctx: &RestoreContext<'_>) -> Option<RestoreTarget> {
    if let Some(orig_window) = ctx
        .live_windows
        .iter()
        .copied()
        .find(|ws| ws.window_id() == anchor.window_id)
    {
        if let Some(orig_group) = orig_window.root().find_group(anchor.group_id) {
            return Some(RestoreTarget {
                window_id: anchor.window_id,
                group_id: anchor.group_id,
                insert_index: anchor.tab_index.min(orig_group.slots.len()),
                activate: true,
                used_fallback: false,
            });
        }
    }

    let fallback_window = ctx
        .focused_window_id
        .and_then(|fid| {
            ctx.live_windows
                .iter()
                .copied()
                .find(|ws| ws.window_id() == fid)
        })
        .or_else(|| ctx.live_windows.first().copied())?;

    let fallback_group_id = if fallback_window
        .root()
        .find_group(fallback_window.focused_group_id())
        .is_some()
    {
        fallback_window.focused_group_id()
    } else {
        fallback_window.root().first_group_id()?
    };

    let fallback_group = fallback_window.root().find_group(fallback_group_id)?;

    Some(RestoreTarget {
        window_id: fallback_window.window_id(),
        group_id: fallback_group_id,
        insert_index: fallback_group.slots.len(),
        activate: true,
        used_fallback: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::WorkspacePolicy;
    use crate::tree::{TabGroupNode, TabSlot};

    fn make_payload(id: u64, title: &str, persistable: bool) -> ClosedTabPayload {
        ClosedTabPayload {
            content_id: ContentId::new(id),
            title: title.to_owned(),
            icon_key: Some("file".to_owned()),
            pinned: false,
            opaque_state: Some(format!("state-{id}")),
            persistable,
        }
    }

    fn make_anchor(win: u64, group: u64, tab_index: usize) -> RestoreAnchor {
        RestoreAnchor {
            window_id: WindowId::new(win),
            group_id: NodeId::new(group),
            tab_index,
        }
    }

    fn make_simple_workspace(win_id: u64, initial_content: u64) -> Workspace {
        Workspace::new(
            WindowId::new(win_id),
            win_id == 1,
            ContentId::new(initial_content),
            WorkspacePolicy::default(),
        )
    }

    #[test]
    fn four_entry_kinds_push_and_resolve_restore_plans() {
        let mut ws = make_simple_workspace(1, 10);
        let group_id = ws.focused_group_id();
        ws.add_tab(group_id, ContentId::new(11), false)
            .expect("add tab");

        let monitor = WorkAreaRect::new(0, 0, 1920, 1080);
        let live = [&ws];
        let ctx = RestoreContext {
            live_windows: &live,
            focused_window_id: Some(WindowId::new(1)),
            monitors: &[monitor],
        };

        let mut history = ClosedTabHistory::default();

        let single_id = history
            .push_single_tab(
                make_payload(201, "Alpha", true),
                RestoreAnchor {
                    window_id: WindowId::new(1),
                    group_id,
                    tab_index: 99,
                },
                ClosedTabCapturePolicy::normal(),
                1000,
            )
            .expect("push single");

        let batch_id = history
            .push_batch_tabs(
                vec![
                    (
                        ClosedTabItem {
                            payload: make_payload(202, "Beta", true),
                            anchor: RestoreAnchor {
                                window_id: WindowId::new(1),
                                group_id,
                                tab_index: 1,
                            },
                        },
                        ClosedTabCapturePolicy::normal(),
                    ),
                    (
                        ClosedTabItem {
                            payload: make_payload(203, "Gamma", true),
                            anchor: RestoreAnchor {
                                window_id: WindowId::new(1),
                                group_id,
                                tab_index: 2,
                            },
                        },
                        ClosedTabCapturePolicy::normal(),
                    ),
                ],
                "close_right",
                2000,
            )
            .expect("push batch");

        let nested_tree = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(50),
            vec![TabSlot::page(SlotId::new(50), ContentId::new(204))],
        ));
        let nested_id = history
            .push_nested_workbench(
                Some("Workbench".to_owned()),
                false,
                nested_tree.clone(),
                vec![make_payload(204, "Delta", true)],
                RestoreAnchor {
                    window_id: WindowId::new(1),
                    group_id,
                    tab_index: 0,
                },
                ClosedTabCapturePolicy::normal(),
                3000,
            )
            .expect("push nested");

        let win_tree = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(60),
            vec![TabSlot::page(SlotId::new(60), ContentId::new(205))],
        ));
        let win_id = history
            .push_closed_window(
                WindowGeometrySnapshot {
                    normal_bounds: WorkAreaRect::new(2400, 120, 1200, 800),
                    is_maximized: false,
                    is_pinned: true,
                    monitor_id: Some("ext-display".to_owned()),
                },
                win_tree,
                vec![make_payload(205, "Epsilon", true)],
                ClosedTabCapturePolicy::normal(),
                4000,
            )
            .expect("push closed window");

        let ordered_ids: Vec<u64> = history
            .entries()
            .iter()
            .map(ClosedEntry::entry_id)
            .collect();
        assert_eq!(ordered_ids, vec![win_id, nested_id, batch_id, single_id]);

        let win_entry = history.pop_latest().expect("pop closed window");
        match resolve_restore_plan(&win_entry, &ctx, |_| None) {
            RestorePlan::RecreateWindow {
                clamped_geometry,
                payloads,
                ..
            } => {
                assert_eq!(
                    clamped_geometry.normal_bounds,
                    WorkAreaRect::new(720, 120, 1200, 800)
                );
                assert_eq!(payloads.len(), 1);
            }
            other => panic!("expected RecreateWindow, got {other:?}"),
        }

        let nested_entry = history.take_by_id(nested_id).expect("take nested");
        match resolve_restore_plan(&nested_entry, &ctx, |_| None) {
            RestorePlan::RestoreNestedWorkbench {
                title,
                body_tree,
                target,
                ..
            } => {
                assert_eq!(title.as_deref(), Some("Workbench"));
                assert_eq!(body_tree, nested_tree);
                assert_eq!(target.window_id, WindowId::new(1));
                assert_eq!(target.group_id, group_id);
                assert_eq!(target.insert_index, 0);
                assert!(!target.used_fallback);
            }
            other => panic!("expected RestoreNestedWorkbench, got {other:?}"),
        }

        let batch_entry = history.take_by_id(batch_id).expect("take batch");
        match resolve_restore_plan(&batch_entry, &ctx, |_| None) {
            RestorePlan::RestoreBatchTabs { items, reason } => {
                assert_eq!(reason, "close_right");
                assert_eq!(items.len(), 2);
            }
            other => panic!("expected RestoreBatchTabs, got {other:?}"),
        }

        let single_entry = history.take_by_id(single_id).expect("take single");
        match resolve_restore_plan(&single_entry, &ctx, |_| None) {
            RestorePlan::RestoreSingleTab { payload, target } => {
                assert_eq!(payload.content_id, ContentId::new(201));
                assert_eq!(target.insert_index, 2);
                assert!(!target.used_fallback);
            }
            other => panic!("expected RestoreSingleTab, got {other:?}"),
        }
    }

    #[test]
    fn batch_item_single_take_prunes_empty_batch_entry() {
        let mut history = ClosedTabHistory::default();
        let batch_id = history
            .push_batch_tabs(
                vec![
                    (
                        ClosedTabItem {
                            payload: make_payload(1, "One", true),
                            anchor: make_anchor(1, 1, 0),
                        },
                        ClosedTabCapturePolicy::normal(),
                    ),
                    (
                        ClosedTabItem {
                            payload: make_payload(2, "Two", true),
                            anchor: make_anchor(1, 1, 1),
                        },
                        ClosedTabCapturePolicy::normal(),
                    ),
                ],
                "close_others",
                100,
            )
            .expect("push batch");

        let first = history
            .take_batch_item(batch_id, 0)
            .expect("take first item");
        assert_eq!(first.payload.content_id, ContentId::new(1));
        assert_eq!(history.len(), 1);

        let second = history
            .take_batch_item(batch_id, 0)
            .expect("take remaining item");
        assert_eq!(second.payload.content_id, ContentId::new(2));
        assert!(history.is_empty());
    }

    #[test]
    fn collapsed_group_and_closed_window_fallback_to_focused_pane_end() {
        let mut ws = make_simple_workspace(2, 50);
        let focused_group = ws.focused_group_id();
        ws.add_tab(focused_group, ContentId::new(51), false)
            .expect("add tab");

        let live = [&ws];
        let ctx = RestoreContext {
            live_windows: &live,
            focused_window_id: Some(WindowId::new(2)),
            monitors: &[],
        };

        let entry = ClosedEntry::SingleTab {
            entry_id: 1,
            closed_at_epoch_ms: 500,
            payload: make_payload(300, "Orphan", true),
            anchor: make_anchor(99, 88, 0),
        };

        match resolve_restore_plan(&entry, &ctx, |_| None) {
            RestorePlan::RestoreSingleTab { target, .. } => {
                assert_eq!(target.window_id, WindowId::new(2));
                assert_eq!(target.group_id, focused_group);
                assert_eq!(target.insert_index, 2);
                assert!(target.activate);
                assert!(target.used_fallback);
            }
            other => panic!("expected fallback RestoreSingleTab, got {other:?}"),
        }
    }

    #[test]
    fn singleton_callback_activates_existing_tab_without_duplicating() {
        let ws = make_simple_workspace(1, 10);
        let live = [&ws];
        let ctx = RestoreContext {
            live_windows: &live,
            focused_window_id: Some(WindowId::new(1)),
            monitors: &[],
        };

        let existing_loc = ExistingTabLocation {
            window_id: WindowId::new(1),
            group_id: ws.focused_group_id(),
            slot_id: SlotId::new(1),
        };

        let entry = ClosedEntry::SingleTab {
            entry_id: 1,
            closed_at_epoch_ms: 600,
            payload: make_payload(10, "Settings", true),
            anchor: make_anchor(1, 1, 0),
        };

        let plan = resolve_restore_plan(&entry, &ctx, |cid| {
            if cid == ContentId::new(10) {
                Some(existing_loc)
            } else {
                None
            }
        });

        assert_eq!(
            plan,
            RestorePlan::ActivateExistingSingleton {
                window_id: existing_loc.window_id,
                group_id: existing_loc.group_id,
                slot_id: existing_loc.slot_id,
            }
        );
    }

    #[test]
    fn privacy_policies_skip_history_and_filter_persisted_snapshot() {
        let mut history = ClosedTabHistory::default();

        let skipped = history.push_single_tab(
            make_payload(1, "Incognito", true),
            make_anchor(1, 1, 0),
            ClosedTabCapturePolicy::incognito(),
            100,
        );
        assert!(skipped.is_none());
        assert!(history.is_empty());

        history
            .push_single_tab(
                make_payload(2, "Private", false),
                make_anchor(1, 1, 0),
                ClosedTabCapturePolicy::normal(),
                200,
            )
            .expect("push ephemeral single");

        history
            .push_batch_tabs(
                vec![
                    (
                        ClosedTabItem {
                            payload: make_payload(3, "PublicA", true),
                            anchor: make_anchor(1, 1, 0),
                        },
                        ClosedTabCapturePolicy::normal(),
                    ),
                    (
                        ClosedTabItem {
                            payload: make_payload(4, "PrivateB", true),
                            anchor: make_anchor(1, 1, 1),
                        },
                        ClosedTabCapturePolicy::ephemeral(),
                    ),
                ],
                "mixed_batch",
                300,
            )
            .expect("push mixed batch");

        history
            .push_batch_tabs(
                vec![(
                    ClosedTabItem {
                        payload: make_payload(5, "PrivateC", false),
                        anchor: make_anchor(1, 1, 0),
                    },
                    ClosedTabCapturePolicy::ephemeral(),
                )],
                "all_private_batch",
                400,
            )
            .expect("push all private batch");

        assert_eq!(history.len(), 3);

        let persisted = history.to_persisted_snapshot();
        assert_eq!(persisted.entries.len(), 1);
        match &persisted.entries[0] {
            ClosedEntry::BatchTabs { entries, .. } => {
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].payload.content_id, ContentId::new(3));
            }
            other => panic!("expected filtered BatchTabs, got {other:?}"),
        }

        let json = serde_json::to_string(&persisted).expect("serialize history");
        let decoded: PersistedClosedHistory =
            serde_json::from_str(&json).expect("deserialize history");
        let mut restored =
            ClosedTabHistory::from_persisted_snapshot(&decoded, DEFAULT_CLOSED_HISTORY_LIMIT);
        assert_eq!(restored.len(), 1);
        let next_id = restored
            .push_single_tab(
                make_payload(6, "NewTab", true),
                make_anchor(1, 1, 0),
                ClosedTabCapturePolicy::normal(),
                500,
            )
            .expect("push after restore");
        assert!(next_id > decoded.entries[0].entry_id());
    }

    #[test]
    fn default_capacity_50_evicts_oldest_entries_fifo() {
        let mut history = ClosedTabHistory::default();
        assert_eq!(history.max_entries(), 50);

        for i in 1..=65_u64 {
            history.push_single_tab(
                make_payload(i, &format!("Tab-{i}"), true),
                make_anchor(1, 1, 0),
                ClosedTabCapturePolicy::normal(),
                i * 10,
            );
        }

        assert_eq!(history.len(), 50);
        match &history.entries()[0] {
            ClosedEntry::SingleTab { payload, .. } => {
                assert_eq!(payload.content_id, ContentId::new(65));
            }
            other => panic!("unexpected entry: {other:?}"),
        }
        match &history.entries()[49] {
            ClosedEntry::SingleTab { payload, .. } => {
                assert_eq!(payload.content_id, ContentId::new(16));
            }
            other => panic!("unexpected entry: {other:?}"),
        }
    }

    #[test]
    fn push_closed_slot_preserves_nested_workbench_tree_and_tab_index() {
        let nested_tree = LayoutNode::TabGroup(TabGroupNode::new(
            NodeId::new(70),
            vec![
                TabSlot::page(SlotId::new(71), ContentId::new(701)),
                TabSlot::page(SlotId::new(72), ContentId::new(702)),
            ],
        ));
        let nested_slot = TabSlot::nested(
            SlotId::new(70),
            nested_tree.clone(),
            Some("Nested Desk".to_owned()),
        );
        let anchor = make_anchor(1, 2, 3);

        let mut history = ClosedTabHistory::default();
        let entry_id = history
            .push_closed_slot(
                &nested_slot,
                anchor,
                ClosedTabCapturePolicy::normal(),
                9000,
                |cid| make_payload(cid.0, &format!("Page-{}", cid.0), true),
            )
            .expect("push nested slot");

        assert_eq!(history.len(), 1);
        match history.take_by_id(entry_id).expect("entry") {
            ClosedEntry::NestedWorkbench {
                title,
                pinned,
                body_tree,
                payloads,
                anchor: saved_anchor,
                ..
            } => {
                assert_eq!(title.as_deref(), Some("Nested Desk"));
                assert!(!pinned);
                assert_eq!(body_tree, nested_tree);
                assert_eq!(payloads.len(), 2);
                assert_eq!(saved_anchor, anchor);
            }
            other => panic!("expected NestedWorkbench, got {other:?}"),
        }
    }
}
