use core::cmp::Reverse;
use core::time::Duration;
use std::collections::VecDeque;

use rustc_hash::FxHashMap;

use crate::alert::Severity;
use crate::notice::history::{DEFAULT_HISTORY_CAPACITY, NotificationHistoryStore};
use crate::notice::{
    DedupPolicy, NoticeAnchor, NoticeChannel, NoticeEntry, NoticeLifecycle, NoticePriority,
    normalize_notice_actions,
};

pub const DEFAULT_NOTICE_MAX_VISIBLE: usize = 3;

pub const DEFAULT_NOTICE_EXIT_DURATION: Duration = Duration::from_millis(180);

pub const DEFAULT_STORM_WINDOW: Duration = Duration::from_secs(2);

pub const DEFAULT_STORM_MAX_PER_WINDOW: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoticeStormPolicy {
    pub window: Duration,
    pub max_per_window: usize,
}

impl Default for NoticeStormPolicy {
    fn default() -> Self {
        Self {
            window: DEFAULT_STORM_WINDOW,
            max_per_window: DEFAULT_STORM_MAX_PER_WINDOW,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticePushOutcome {
    Inserted { id: u64 },
    MergedCount { target_id: u64, repeat_count: u32 },
    ReplacedInPlace { target_id: u64 },
    DroppedDuplicate { existing_id: u64 },
    Throttled { target_id: u64, repeat_count: u32 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoticeTick {
    pub dismissed_ids: Vec<u64>,
    pub archived_ids: Vec<u64>,
    pub animating: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DismissingSlotMeta {
    slot_index: usize,
    total_duration: Duration,
}

#[derive(Clone, Debug)]
pub struct NoticeManager {
    entries: Vec<NoticeEntry>,
    dismissing_meta: FxHashMap<u64, DismissingSlotMeta>,
    next_id: u64,
    now: Duration,
    default_max_visible: usize,
    slot_max_visible: FxHashMap<(NoticeChannel, NoticeAnchor), usize>,
    storm_policy: NoticeStormPolicy,
    source_windows: FxHashMap<String, VecDeque<Duration>>,
    hovered: bool,
    selection_active: bool,
    window_focused: bool,
    reduced_motion: bool,
    exit_duration: Duration,
    history: NotificationHistoryStore,
}

impl Default for NoticeManager {
    fn default() -> Self {
        Self::new()
    }
}

impl NoticeManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            dismissing_meta: FxHashMap::default(),
            next_id: 1,
            now: Duration::ZERO,
            default_max_visible: DEFAULT_NOTICE_MAX_VISIBLE,
            slot_max_visible: FxHashMap::default(),
            storm_policy: NoticeStormPolicy::default(),
            source_windows: FxHashMap::default(),
            hovered: false,
            selection_active: false,
            window_focused: true,
            reduced_motion: false,
            exit_duration: DEFAULT_NOTICE_EXIT_DURATION,
            history: NotificationHistoryStore::new(DEFAULT_HISTORY_CAPACITY),
        }
    }

    #[must_use]
    pub const fn with_default_max_visible(mut self, max_visible: usize) -> Self {
        self.default_max_visible = if max_visible == 0 { 1 } else { max_visible };
        self
    }

    #[must_use]
    pub fn with_slot_max_visible(
        mut self,
        channel: NoticeChannel,
        anchor: NoticeAnchor,
        max_visible: usize,
    ) -> Self {
        self.slot_max_visible
            .insert((channel, anchor), max_visible.max(1));
        self
    }

    #[must_use]
    pub const fn with_storm_policy(mut self, policy: NoticeStormPolicy) -> Self {
        self.storm_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_exit_duration(mut self, duration: Duration) -> Self {
        self.exit_duration = duration;
        self
    }

    #[must_use]
    pub const fn exit_duration(&self) -> Duration {
        self.exit_duration
    }

    pub fn set_exit_duration(&mut self, duration: Duration) {
        self.exit_duration = duration;
    }

    #[must_use]
    pub fn exit_total_duration(&self, id: u64) -> Option<Duration> {
        self.dismissing_meta
            .get(&id)
            .map(|meta| meta.total_duration)
    }

    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    #[must_use]
    pub fn with_history_capacity(mut self, capacity: usize) -> Self {
        self.history = NotificationHistoryStore::new(capacity);
        self
    }

    pub fn allocate_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    #[must_use]
    pub const fn now(&self) -> Duration {
        self.now
    }

    #[must_use]
    pub fn max_visible(&self, channel: NoticeChannel, anchor: NoticeAnchor) -> usize {
        self.slot_max_visible
            .get(&(channel, anchor))
            .copied()
            .unwrap_or(self.default_max_visible)
    }

    pub fn set_slot_max_visible(
        &mut self,
        channel: NoticeChannel,
        anchor: NoticeAnchor,
        max_visible: usize,
    ) {
        self.slot_max_visible
            .insert((channel, anchor), max_visible.max(1));
    }

    #[must_use]
    pub const fn paused(&self) -> bool {
        self.hovered || self.selection_active || !self.window_focused
    }

    #[must_use]
    pub const fn hovered(&self) -> bool {
        self.hovered
    }

    pub fn set_hovered(&mut self, hovered: bool) -> bool {
        let changed = self.hovered != hovered;
        self.hovered = hovered;
        changed
    }

    #[must_use]
    pub const fn selection_active(&self) -> bool {
        self.selection_active
    }

    pub fn set_selection_active(&mut self, active: bool) -> bool {
        let changed = self.selection_active != active;
        self.selection_active = active;
        changed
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
    pub const fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    pub fn set_reduced_motion(&mut self, reduced_motion: bool) -> bool {
        let changed = self.reduced_motion != reduced_motion;
        self.reduced_motion = reduced_motion;
        changed
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn entries(&self) -> &[NoticeEntry] {
        &self.entries
    }

    #[must_use]
    pub fn entry(&self, id: u64) -> Option<&NoticeEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    #[must_use]
    pub const fn history(&self) -> &NotificationHistoryStore {
        &self.history
    }

    #[must_use]
    pub const fn history_mut(&mut self) -> &mut NotificationHistoryStore {
        &mut self.history
    }

    pub fn push(&mut self, mut entry: NoticeEntry) -> NoticePushOutcome {
        if entry.id == 0 {
            entry.id = self.allocate_id();
        } else if entry.id >= self.next_id {
            self.next_id = entry.id.saturating_add(1);
        }

        normalize_notice_actions(&mut entry.actions);
        entry.lifecycle = NoticeLifecycle::Active;
        entry.exit_remaining = Duration::ZERO;
        entry.repeat_count = entry.repeat_count.max(1);
        entry.created_at = self.now;
        entry.updated_at = self.now;
        entry.remaining = if entry.is_persistent() {
            None
        } else {
            entry.duration
        };

        if let Some(ref key) = entry.dedup_key
            && let Some(existing_idx) = self.entries.iter().position(|existing| {
                existing.is_active()
                    && existing.channel == entry.channel
                    && existing.dedup_key.as_deref() == Some(key.as_str())
            })
        {
            let policy = entry.dedup_policy;
            let now = self.now;
            let existing = &mut self.entries[existing_idx];
            match policy {
                DedupPolicy::MergeCount => {
                    existing.repeat_count = existing
                        .repeat_count
                        .saturating_add(entry.repeat_count.max(1));
                    existing.updated_at = now;
                    if !existing.is_persistent() {
                        existing.remaining = existing.duration;
                    }
                    if entry.priority > existing.priority {
                        existing.priority = entry.priority;
                    }
                    if entry.pinned {
                        existing.pinned = true;
                        existing.remaining = None;
                    }
                    if entry.archive_to_history {
                        existing.archive_to_history = true;
                    }
                    return NoticePushOutcome::MergedCount {
                        target_id: existing.id,
                        repeat_count: existing.repeat_count,
                    };
                }
                DedupPolicy::ReplaceInPlace => {
                    let preserved_id = existing.id;
                    let preserved_created_at = existing.created_at;
                    let preserved_repeat_count = existing.repeat_count;
                    *existing = entry;
                    existing.id = preserved_id;
                    existing.created_at = preserved_created_at;
                    existing.updated_at = now;
                    existing.repeat_count = preserved_repeat_count;
                    return NoticePushOutcome::ReplacedInPlace {
                        target_id: existing.id,
                    };
                }
                DedupPolicy::DropDuplicate => {
                    return NoticePushOutcome::DroppedDuplicate {
                        existing_id: existing.id,
                    };
                }
            }
        }

        if let Some(ref source_key) = entry.source_key {
            let throttled = self.record_source_push_and_check_storm(source_key);
            if throttled
                && let Some(target_idx) =
                    self.find_latest_active_by_source(entry.channel, entry.anchor, source_key)
            {
                let now = self.now;
                let existing = &mut self.entries[target_idx];
                existing.repeat_count = existing
                    .repeat_count
                    .saturating_add(entry.repeat_count.max(1));
                existing.updated_at = now;
                if entry.priority > existing.priority {
                    existing.priority = entry.priority;
                }
                if matches!(entry.severity, Severity::Error)
                    && !matches!(existing.severity, Severity::Error)
                {
                    existing.severity = Severity::Error;
                    existing.duration = None;
                    existing.remaining = None;
                } else if !existing.is_persistent() {
                    existing.remaining = existing.duration;
                }
                if entry.pinned {
                    existing.pinned = true;
                    existing.remaining = None;
                }
                if entry.archive_to_history {
                    existing.archive_to_history = true;
                }
                return NoticePushOutcome::Throttled {
                    target_id: existing.id,
                    repeat_count: existing.repeat_count,
                };
            }
        }

        let id = entry.id;
        self.dismissing_meta.remove(&id);
        self.entries.push(entry);
        NoticePushOutcome::Inserted { id }
    }

    pub fn dismiss(&mut self, id: u64) -> bool {
        let Some(idx) = self
            .entries
            .iter()
            .position(|entry| entry.id == id && entry.is_active())
        else {
            return false;
        };

        let (channel, anchor) = (self.entries[idx].channel, self.entries[idx].anchor);
        let slot_index = self.render_slot_index(channel, anchor, id);

        if self.reduced_motion || self.exit_duration.is_zero() || slot_index.is_none() {
            let mut removed = self.entries.remove(idx);
            removed.lifecycle = NoticeLifecycle::Dismissed;
            self.dismissing_meta.remove(&removed.id);
            if removed.archive_to_history {
                self.history.archive_notice(&removed, self.now);
            }
        } else if let Some(slot_index) = slot_index {
            let total_duration = self.exit_duration;
            let entry = &mut self.entries[idx];
            entry.lifecycle = NoticeLifecycle::Dismissing;
            entry.exit_remaining = total_duration;
            self.dismissing_meta.insert(
                id,
                DismissingSlotMeta {
                    slot_index,
                    total_duration,
                },
            );
        }
        true
    }

    pub fn dismiss_by_suppression_key(&mut self, suppression_key: &str) -> usize {
        let ids: Vec<u64> = self
            .entries
            .iter()
            .filter(|entry| {
                entry.is_active() && entry.suppression_key.as_deref() == Some(suppression_key)
            })
            .map(|entry| entry.id)
            .collect();
        let mut count = 0;
        for id in ids {
            if self.dismiss(id) {
                count += 1;
            }
        }
        count
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        self.dismissing_meta.remove(&id);
        self.entries.len() != before
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.dismissing_meta.clear();
        self.source_windows.clear();
    }

    pub fn tick(&mut self, dt: Duration) -> NoticeTick {
        self.now = self.now.saturating_add(dt);
        self.prune_expired_source_windows();

        let paused = self.paused();
        let instant_exit = self.reduced_motion || self.exit_duration.is_zero();

        let visible_slots: FxHashMap<u64, usize> = if !paused && !dt.is_zero() && !instant_exit {
            let mut map = FxHashMap::default();
            for (channel, anchor) in self.occupied_slots() {
                for (slot_idx, entry) in
                    self.render_entries(channel, anchor).into_iter().enumerate()
                {
                    map.insert(entry.id, slot_idx);
                }
            }
            map
        } else {
            FxHashMap::default()
        };

        let exit_duration = self.exit_duration;
        for entry in &mut self.entries {
            match entry.lifecycle {
                NoticeLifecycle::Active => {
                    if !paused
                        && !dt.is_zero()
                        && !entry.is_persistent()
                        && let Some(remaining) = entry.remaining.as_mut()
                    {
                        *remaining = remaining.saturating_sub(dt);
                        if remaining.is_zero() {
                            if instant_exit {
                                entry.lifecycle = NoticeLifecycle::Dismissed;
                                entry.exit_remaining = Duration::ZERO;
                            } else if let Some(&slot_index) = visible_slots.get(&entry.id) {
                                entry.lifecycle = NoticeLifecycle::Dismissing;
                                entry.exit_remaining = exit_duration;
                                self.dismissing_meta.insert(
                                    entry.id,
                                    DismissingSlotMeta {
                                        slot_index,
                                        total_duration: exit_duration,
                                    },
                                );
                            } else {
                                entry.lifecycle = NoticeLifecycle::Dismissed;
                                entry.exit_remaining = Duration::ZERO;
                            }
                        }
                    }
                }
                NoticeLifecycle::Dismissing => {
                    if instant_exit {
                        entry.exit_remaining = Duration::ZERO;
                        entry.lifecycle = NoticeLifecycle::Dismissed;
                    } else {
                        entry.exit_remaining = entry.exit_remaining.saturating_sub(dt);
                        if entry.exit_remaining.is_zero() {
                            entry.lifecycle = NoticeLifecycle::Dismissed;
                        }
                    }
                }
                NoticeLifecycle::Dismissed => {}
            }
        }

        let mut dismissed_ids = Vec::new();
        let mut archived_ids = Vec::new();
        let mut kept = Vec::with_capacity(self.entries.len());

        for entry in self.entries.drain(..) {
            if entry.lifecycle == NoticeLifecycle::Dismissed {
                dismissed_ids.push(entry.id);
                self.dismissing_meta.remove(&entry.id);
                if entry.archive_to_history {
                    archived_ids.push(entry.id);
                    self.history.archive_notice(&entry, self.now);
                }
            } else {
                kept.push(entry);
            }
        }
        self.entries = kept;

        let animating = self.entries.iter().any(NoticeEntry::is_dismissing);
        NoticeTick {
            dismissed_ids,
            archived_ids,
            animating,
        }
    }

    #[must_use]
    pub fn visible_entries(
        &self,
        channel: NoticeChannel,
        anchor: NoticeAnchor,
    ) -> Vec<&NoticeEntry> {
        let mut active: Vec<&NoticeEntry> = self
            .entries
            .iter()
            .filter(|entry| entry.is_active() && entry.channel == channel && entry.anchor == anchor)
            .collect();
        sort_by_visibility_rank(&mut active);
        active.truncate(self.max_visible(channel, anchor));
        active
    }

    #[must_use]
    pub fn render_entries(
        &self,
        channel: NoticeChannel,
        anchor: NoticeAnchor,
    ) -> Vec<&NoticeEntry> {
        let cap = self.max_visible(channel, anchor);
        let mut dismissing: Vec<(usize, &NoticeEntry)> = self
            .entries
            .iter()
            .filter(|entry| {
                entry.is_dismissing() && entry.channel == channel && entry.anchor == anchor
            })
            .map(|entry| {
                let slot_idx = self
                    .dismissing_meta
                    .get(&entry.id)
                    .map_or(usize::MAX, |meta| meta.slot_index);
                (slot_idx, entry)
            })
            .collect();
        dismissing.sort_by_key(|&(slot_idx, entry)| (slot_idx, entry.id));
        dismissing.truncate(cap);

        let mut active: Vec<&NoticeEntry> = self
            .entries
            .iter()
            .filter(|entry| entry.is_active() && entry.channel == channel && entry.anchor == anchor)
            .collect();
        sort_by_visibility_rank(&mut active);

        let total = (dismissing.len() + active.len()).min(cap);
        let mut slots: Vec<Option<&NoticeEntry>> = vec![None; total];
        let mut overflow = Vec::new();

        for (desired_slot, entry) in dismissing {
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

        let mut active_iter = active.into_iter();
        for slot in &mut slots {
            if slot.is_none() {
                *slot = active_iter.next();
            }
        }

        slots.into_iter().flatten().collect()
    }

    fn render_slot_index(
        &self,
        channel: NoticeChannel,
        anchor: NoticeAnchor,
        id: u64,
    ) -> Option<usize> {
        self.render_entries(channel, anchor)
            .into_iter()
            .position(|entry| entry.id == id)
    }

    #[must_use]
    pub fn hidden_count_for(&self, channel: NoticeChannel, anchor: NoticeAnchor) -> usize {
        let mut active_count = 0usize;
        let mut dismissing_count = 0usize;
        for entry in &self.entries {
            if entry.channel == channel && entry.anchor == anchor {
                if entry.is_active() {
                    active_count += 1;
                } else if entry.is_dismissing() {
                    dismissing_count += 1;
                }
            }
        }
        let active_cap = self
            .max_visible(channel, anchor)
            .saturating_sub(dismissing_count);
        active_count.saturating_sub(active_cap)
    }

    #[must_use]
    pub fn hidden_count(&self, anchor: NoticeAnchor) -> usize {
        [
            NoticeChannel::Transient,
            NoticeChannel::SystemStack,
            NoticeChannel::InlineInfoBar,
        ]
        .into_iter()
        .map(|channel| self.hidden_count_for(channel, anchor))
        .sum()
    }

    #[must_use]
    pub fn occupied_slots(&self) -> Vec<(NoticeChannel, NoticeAnchor)> {
        let mut slots = Vec::new();
        for entry in &self.entries {
            let slot = (entry.channel, entry.anchor);
            if !slots.contains(&slot) {
                slots.push(slot);
            }
        }
        slots
    }

    fn prune_expired_source_windows(&mut self) {
        let cutoff = self.now.saturating_sub(self.storm_policy.window);
        self.source_windows.retain(|_, timestamps| {
            while let Some(&oldest) = timestamps.front() {
                if oldest < cutoff {
                    timestamps.pop_front();
                } else {
                    break;
                }
            }
            !timestamps.is_empty()
        });
    }

    fn record_source_push_and_check_storm(&mut self, source_key: &str) -> bool {
        let cutoff = self.now.saturating_sub(self.storm_policy.window);
        let timestamps = self
            .source_windows
            .entry(source_key.to_owned())
            .or_default();
        while let Some(&oldest) = timestamps.front() {
            if oldest < cutoff {
                timestamps.pop_front();
            } else {
                break;
            }
        }
        timestamps.push_back(self.now);
        timestamps.len() > self.storm_policy.max_per_window
    }

    fn find_latest_active_by_source(
        &self,
        channel: NoticeChannel,
        anchor: NoticeAnchor,
        source_key: &str,
    ) -> Option<usize> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                entry.is_active()
                    && entry.channel == channel
                    && entry.anchor == anchor
                    && entry.source_key.as_deref() == Some(source_key)
            })
            .max_by_key(|(_, entry)| (entry.updated_at, entry.id))
            .map(|(idx, _)| idx)
    }
}

fn sort_by_visibility_rank(entries: &mut [&NoticeEntry]) {
    entries.sort_by_key(|entry| {
        (
            Reverse(entry.priority),
            Reverse(entry.pinned),
            Reverse(entry.updated_at),
            Reverse(entry.id),
        )
    });
}

#[must_use]
pub const fn is_high_priority(priority: NoticePriority) -> bool {
    matches!(priority, NoticePriority::High | NoticePriority::Critical)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notice::{
        CustomContentSlot, NoticeAction, NoticeActionEmphasis, NoticeCustomSlot, NoticeVariant,
        NotificationHistoryFilter, effective_action_emphasis, is_primary_notice_anchor,
        notice_anchor_from_toast_anchor,
    };
    use crate::toast::ToastAnchor;
    use unbound_math::RectAnchor;

    #[test]
    fn priority_protection_never_evicts_critical_or_error_notices() {
        let mut manager = NoticeManager::new().with_default_max_visible(3);

        let err_entry = NoticeEntry::standard_card(1, "Disk Full", "Cannot save project.")
            .with_severity(Severity::Error);
        assert_eq!(err_entry.priority, NoticePriority::Critical);
        assert_eq!(err_entry.duration, None);
        assert!(err_entry.is_persistent());
        manager.push(err_entry);

        for i in 2..=11 {
            manager.tick(Duration::from_millis(10));
            manager.push(
                NoticeEntry::standard_card(i, format!("Info {i}"), "Routine update")
                    .with_severity(Severity::Info),
            );
        }

        let visible = manager.visible_entries(NoticeChannel::Transient, RectAnchor::BottomRight);
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[0].id, 1, "Critical error must remain first");
        assert_eq!(visible[1].id, 11, "Newest normal notice fills second slot");
        assert_eq!(
            visible[2].id, 10,
            "Second newest normal notice fills third slot"
        );
        assert_eq!(
            manager.hidden_count_for(NoticeChannel::Transient, RectAnchor::BottomRight),
            8
        );
        assert_eq!(manager.hidden_count(RectAnchor::BottomRight), 8);
    }

    #[test]
    fn pinned_notices_outrank_unpinned_of_same_priority() {
        let mut manager = NoticeManager::new().with_default_max_visible(2);

        manager.push(NoticeEntry::standard_card(1, "Pinned", "Stay visible").with_pinned(true));
        manager.tick(Duration::from_millis(50));
        manager.push(NoticeEntry::standard_card(2, "Newer A", "Normal"));
        manager.tick(Duration::from_millis(50));
        manager.push(NoticeEntry::standard_card(3, "Newer B", "Normal"));

        let visible = manager.visible_entries(NoticeChannel::Transient, RectAnchor::BottomRight);
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].id, 1);
        assert_eq!(visible[1].id, 3);
    }

    #[test]
    fn dedup_merge_count_increments_and_refreshes_ttl() {
        let mut manager = NoticeManager::new();
        let outcome1 = manager.push(
            NoticeEntry::standard_card(1, "Sync Failed", "Retry later")
                .with_dedup("sync-fail", DedupPolicy::MergeCount)
                .with_duration(Some(Duration::from_secs(4))),
        );
        assert_eq!(outcome1, NoticePushOutcome::Inserted { id: 1 });

        manager.tick(Duration::from_secs(3));
        assert_eq!(
            manager.entry(1).and_then(|e| e.remaining),
            Some(Duration::from_secs(1))
        );

        let outcome2 = manager.push(
            NoticeEntry::standard_card(2, "Sync Failed", "Retry later")
                .with_dedup("sync-fail", DedupPolicy::MergeCount)
                .with_duration(Some(Duration::from_secs(4))),
        );
        assert_eq!(
            outcome2,
            NoticePushOutcome::MergedCount {
                target_id: 1,
                repeat_count: 2
            }
        );

        let entry = manager.entry(1).expect("merged entry must exist");
        assert_eq!(entry.repeat_count, 2);
        assert_eq!(entry.display_title(), "Sync Failed (x2)");
        assert_eq!(entry.remaining, Some(Duration::from_secs(4)));
        assert_eq!(entry.updated_at, Duration::from_secs(3));
        assert_eq!(manager.len(), 1);
    }

    #[test]
    fn dedup_replace_in_place_updates_content_and_preserves_id() {
        let mut manager = NoticeManager::new();
        manager.push(
            NoticeEntry::standard_card(10, "Uploading", "10% complete")
                .with_dedup("upload-job", DedupPolicy::ReplaceInPlace)
                .with_duration(Some(Duration::from_secs(5))),
        );

        manager.tick(Duration::from_secs(2));
        let outcome = manager.push(
            NoticeEntry::standard_card(99, "Uploading", "80% complete")
                .with_dedup("upload-job", DedupPolicy::ReplaceInPlace)
                .with_action(NoticeAction::new("cancel", "Cancel"))
                .with_duration(Some(Duration::from_secs(5))),
        );
        assert_eq!(
            outcome,
            NoticePushOutcome::ReplacedInPlace { target_id: 10 }
        );

        let entry = manager.entry(10).expect("replaced entry keeps original id");
        assert_eq!(entry.body, "80% complete");
        assert_eq!(entry.actions.len(), 1);
        assert_eq!(entry.created_at, Duration::ZERO);
        assert_eq!(entry.updated_at, Duration::from_secs(2));
        assert_eq!(entry.remaining, Some(Duration::from_secs(5)));
        assert_eq!(manager.len(), 1);
    }

    #[test]
    fn dedup_drop_duplicate_ignores_incoming_notice() {
        let mut manager = NoticeManager::new();
        manager.push(
            NoticeEntry::standard_card(7, "Connected", "Initial")
                .with_dedup("net-up", DedupPolicy::DropDuplicate)
                .with_duration(Some(Duration::from_secs(4))),
        );
        manager.tick(Duration::from_secs(2));

        let outcome = manager.push(
            NoticeEntry::standard_card(8, "Connected", "Updated body ignored")
                .with_dedup("net-up", DedupPolicy::DropDuplicate),
        );
        assert_eq!(
            outcome,
            NoticePushOutcome::DroppedDuplicate { existing_id: 7 }
        );

        let entry = manager.entry(7).expect("original entry must remain");
        assert_eq!(entry.body, "Initial");
        assert_eq!(entry.repeat_count, 1);
        assert_eq!(entry.remaining, Some(Duration::from_secs(2)));
        assert_eq!(manager.len(), 1);
    }

    #[test]
    fn source_key_sliding_window_storm_throttling_collapses_burst() {
        let mut manager = NoticeManager::new().with_storm_policy(NoticeStormPolicy {
            window: Duration::from_secs(2),
            max_per_window: 2,
        });

        let o1 = manager
            .push(NoticeEntry::standard_card(1, "Watcher", "File 1").with_source_key("fs-watch"));
        manager.tick(Duration::from_millis(100));
        let o2 = manager
            .push(NoticeEntry::standard_card(2, "Watcher", "File 2").with_source_key("fs-watch"));
        manager.tick(Duration::from_millis(100));
        let o3 = manager
            .push(NoticeEntry::standard_card(3, "Watcher", "File 3").with_source_key("fs-watch"));
        manager.tick(Duration::from_millis(100));
        let o4 = manager
            .push(NoticeEntry::standard_card(4, "Watcher", "File 4").with_source_key("fs-watch"));

        assert_eq!(o1, NoticePushOutcome::Inserted { id: 1 });
        assert_eq!(o2, NoticePushOutcome::Inserted { id: 2 });
        assert_eq!(
            o3,
            NoticePushOutcome::Throttled {
                target_id: 2,
                repeat_count: 2
            }
        );
        assert_eq!(
            o4,
            NoticePushOutcome::Throttled {
                target_id: 2,
                repeat_count: 3
            }
        );
        assert_eq!(manager.len(), 2);

        manager.tick(Duration::from_secs(3));
        let o5 = manager
            .push(NoticeEntry::standard_card(5, "Watcher", "File 5").with_source_key("fs-watch"));
        assert_eq!(o5, NoticePushOutcome::Inserted { id: 5 });
    }

    #[test]
    fn pause_states_strictly_freeze_ttl_countdown() {
        let mut manager = NoticeManager::new();
        manager.push(
            NoticeEntry::standard_card(1, "Saved", "Document saved")
                .with_duration(Some(Duration::from_secs(4))),
        );

        manager.set_hovered(true);
        assert!(manager.paused());
        manager.tick(Duration::from_secs(10));
        assert_eq!(
            manager.entry(1).and_then(|e| e.remaining),
            Some(Duration::from_secs(4))
        );

        manager.set_hovered(false);
        manager.set_selection_active(true);
        assert!(manager.paused());
        manager.tick(Duration::from_secs(10));
        assert_eq!(
            manager.entry(1).and_then(|e| e.remaining),
            Some(Duration::from_secs(4))
        );

        manager.set_selection_active(false);
        manager.set_window_focused(false);
        assert!(manager.paused());
        manager.tick(Duration::from_secs(10));
        assert_eq!(
            manager.entry(1).and_then(|e| e.remaining),
            Some(Duration::from_secs(4))
        );

        manager.set_window_focused(true);
        assert!(!manager.paused());
        manager.tick(Duration::from_secs(2));
        assert_eq!(
            manager.entry(1).and_then(|e| e.remaining),
            Some(Duration::from_secs(2))
        );
    }

    #[test]
    fn dismissing_keepalive_and_reduced_motion_instant_snap() {
        let mut manager = NoticeManager::new()
            .with_exit_duration(Duration::from_millis(200))
            .with_reduced_motion(false);

        manager.push(
            NoticeEntry::standard_card(1, "Warning", "Check connection")
                .with_severity(Severity::Warning)
                .with_duration(Some(Duration::from_secs(1))),
        );

        let tick1 = manager.tick(Duration::from_secs(1));
        assert!(tick1.animating);
        assert!(tick1.dismissed_ids.is_empty());
        assert_eq!(
            manager.entry(1).map(|e| e.lifecycle),
            Some(NoticeLifecycle::Dismissing)
        );
        assert_eq!(
            manager
                .render_entries(NoticeChannel::Transient, RectAnchor::BottomRight)
                .len(),
            1
        );

        let tick2 = manager.tick(Duration::from_millis(100));
        assert!(tick2.animating);
        assert!(tick2.dismissed_ids.is_empty());

        let tick3 = manager.tick(Duration::from_millis(100));
        assert!(!tick3.animating);
        assert_eq!(tick3.dismissed_ids, vec![1]);
        assert_eq!(tick3.archived_ids, vec![1]);
        assert!(manager.is_empty());
        assert_eq!(manager.history().len(), 1);

        manager.set_reduced_motion(true);
        manager.push(
            NoticeEntry::standard_card(2, "Error", "Immediate dismiss")
                .with_severity(Severity::Error),
        );
        assert!(manager.dismiss(2));
        assert!(manager.is_empty());
        assert_eq!(manager.history().len(), 2);
    }

    #[test]
    fn multi_anchor_rect_anchor_slots_are_independent() {
        let mut manager = NoticeManager::new().with_default_max_visible(2);

        let anchors = [
            RectAnchor::TopLeft,
            RectAnchor::TopCenter,
            RectAnchor::TopRight,
            RectAnchor::BottomLeft,
            RectAnchor::BottomCenter,
            RectAnchor::BottomRight,
        ];
        for (idx, &anchor) in anchors.iter().enumerate() {
            assert!(is_primary_notice_anchor(anchor));
            manager.push(
                NoticeEntry::standard_card((idx as u64) + 1, format!("Anchor {idx}"), "Body")
                    .with_anchor(anchor),
            );
        }

        for &anchor in &anchors {
            let visible = manager.visible_entries(NoticeChannel::Transient, anchor);
            assert_eq!(visible.len(), 1);
            assert_eq!(visible[0].anchor, anchor);
        }

        manager.push(NoticeEntry::system_banner(
            100,
            "Renderer Recovery",
            "GPU device reset detected",
        ));
        assert_eq!(
            manager
                .visible_entries(NoticeChannel::SystemStack, RectAnchor::TopCenter)
                .len(),
            1
        );
        assert_eq!(
            manager
                .visible_entries(NoticeChannel::Transient, RectAnchor::TopCenter)
                .len(),
            1
        );

        assert_eq!(
            notice_anchor_from_toast_anchor(ToastAnchor::TopStart),
            RectAnchor::TopLeft
        );
        assert_eq!(
            notice_anchor_from_toast_anchor(ToastAnchor::BottomEnd),
            RectAnchor::BottomRight
        );
    }

    #[test]
    fn history_ring_buffer_evicts_oldest_and_supports_read_query_clear() {
        let mut store = NotificationHistoryStore::new(3);
        assert_eq!(store.capacity(), 3);

        for id in 1..=4 {
            let severity = if id % 2 == 0 {
                Severity::Error
            } else {
                Severity::Warning
            };
            let notice = NoticeEntry::standard_card(id, format!("N{id}"), "Body")
                .with_severity(severity)
                .with_source_key(if id == 4 { "net" } else { "disk" });
            let evicted = store.archive_notice(&notice, Duration::from_secs(id));
            if id <= 3 {
                assert!(evicted.is_none());
            } else {
                assert_eq!(evicted.map(|e| e.id), Some(1));
            }
        }

        assert_eq!(store.len(), 3);
        assert_eq!(store.unread_count(), 3);
        let newest_ids: Vec<u64> = store
            .entries_newest_first()
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(newest_ids, vec![4, 3, 2]);

        assert!(store.mark_read(4));
        assert!(!store.mark_read(4));
        assert_eq!(store.unread_count(), 2);

        let filter = NotificationHistoryFilter {
            severity: Some(Severity::Error),
            unread_only: true,
            ..Default::default()
        };
        let filtered_ids: Vec<u64> = store.query(&filter).into_iter().map(|e| e.id).collect();
        assert_eq!(filtered_ids, vec![2]);

        assert_eq!(store.mark_all_read(), 2);
        assert_eq!(store.unread_count(), 0);

        assert!(store.remove(3));
        assert_eq!(store.len(), 2);

        store.clear();
        assert!(store.is_empty());
    }

    #[test]
    fn copyable_and_archive_defaults_follow_tiered_contract() {
        let pill = NoticeEntry::compact_pill(1, "Copied");
        assert_eq!(pill.variant, NoticeVariant::CompactPill);
        assert_eq!(pill.anchor, RectAnchor::BottomCenter);
        assert!(!pill.copyable);
        assert!(!pill.archive_to_history);

        let info_card = NoticeEntry::standard_card(2, "Done", "Finished");
        assert!(info_card.copyable);
        assert!(!info_card.archive_to_history);

        let actionable_card = NoticeEntry::standard_card(3, "Exported", "File ready")
            .with_action(NoticeAction::primary("open", "Open"));
        assert!(actionable_card.copyable);
        assert!(actionable_card.archive_to_history);

        let warn_card = NoticeEntry::standard_card(4, "Low Space", "1 GB left")
            .with_severity(Severity::Warning);
        assert!(warn_card.copyable);
        assert!(warn_card.archive_to_history);

        let err_card =
            NoticeEntry::standard_card(5, "Failed", "Write error").with_severity(Severity::Error);
        assert!(err_card.copyable);
        assert!(err_card.archive_to_history);
        assert_eq!(err_card.duration, None);

        let banner = NoticeEntry::system_banner(6, "Update", "Restart required")
            .with_severity(Severity::Warning);
        assert!(banner.copyable);
        assert!(banner.archive_to_history);
        assert_eq!(banner.channel, NoticeChannel::SystemStack);
        assert_eq!(banner.anchor, RectAnchor::TopCenter);
        assert_eq!(banner.duration, None);

        let custom = NoticeEntry::compact_pill(7, "Custom")
            .with_copyable(true)
            .with_archive_to_history(true)
            .with_severity(Severity::Info);
        assert!(custom.copyable);
        assert!(custom.archive_to_history);
    }

    #[test]
    fn suppression_key_and_primary_cta_restraint_and_custom_slot() {
        let mut manager = NoticeManager::new().with_reduced_motion(true);

        let entry = NoticeEntry::standard_card(1, "Tip", "Use shortcut")
            .with_suppression_key("tips.shortcut")
            .with_custom_slot(
                CustomContentSlot::new("rating-stars")
                    .with_min_size(120.0, 28.0)
                    .with_accessible_label("Rate this tip"),
            )
            .with_actions(vec![
                NoticeAction::primary("accept", "Accept"),
                NoticeAction::primary("configure", "Configure"),
            ]);

        assert!(entry.is_suppressible());
        assert_eq!(entry.suppression_key.as_deref(), Some("tips.shortcut"));
        assert_eq!(
            entry.custom_slot,
            Some(
                NoticeCustomSlot::new("rating-stars")
                    .with_min_size(120.0, 28.0)
                    .with_accessible_label("Rate this tip")
            )
        );
        assert_eq!(entry.actions[0].emphasis, NoticeActionEmphasis::Standard);
        assert_eq!(entry.actions[1].emphasis, NoticeActionEmphasis::Standard);

        let single_primary = vec![
            NoticeAction::primary("retry", "Retry"),
            NoticeAction::subtle("ignore", "Ignore"),
        ];
        assert_eq!(
            effective_action_emphasis(&single_primary, 0),
            Some(NoticeActionEmphasis::Primary)
        );
        assert_eq!(
            effective_action_emphasis(&single_primary, 1),
            Some(NoticeActionEmphasis::Subtle)
        );

        manager.push(entry);
        assert_eq!(manager.dismiss_by_suppression_key("tips.shortcut"), 1);
        assert!(manager.is_empty());
        assert_eq!(
            manager
                .history()
                .get(1)
                .and_then(|e| e.suppression_key.as_deref()),
            Some("tips.shortcut")
        );
    }

    #[test]
    fn source_windows_prunes_expired_dynamic_keys_and_clears_on_clear() {
        let mut manager = NoticeManager::new().with_storm_policy(NoticeStormPolicy {
            window: Duration::from_secs(5),
            max_per_window: 3,
        });

        for i in 0..16 {
            let entry = NoticeEntry::standard_card(0, format!("Job {i}"), "Completed")
                .with_source_key(format!("dynamic.job.{i}"));
            manager.push(entry);
        }
        assert_eq!(manager.source_windows.len(), 16);

        manager.tick(Duration::from_secs(3));
        assert_eq!(manager.source_windows.len(), 16);

        manager.push(
            NoticeEntry::standard_card(0, "Fresh", "Still inside window")
                .with_source_key("dynamic.fresh"),
        );
        assert_eq!(manager.source_windows.len(), 17);

        manager.tick(Duration::from_secs(3));
        assert_eq!(manager.source_windows.len(), 1);
        assert!(manager.source_windows.contains_key("dynamic.fresh"));

        manager.clear();
        assert!(manager.source_windows.is_empty());

        manager.push(
            NoticeEntry::standard_card(0, "Late", "Will expire").with_source_key("dynamic.late"),
        );
        assert_eq!(manager.source_windows.len(), 1);
        manager.tick(Duration::from_secs(6));
        assert!(manager.source_windows.is_empty());
    }

    #[test]
    fn render_entries_locks_dismissing_slot_and_counts_against_max_visible() {
        let mut manager = NoticeManager::new()
            .with_default_max_visible(3)
            .with_exit_duration(Duration::from_millis(180));

        for id in 1..=4 {
            manager.tick(Duration::from_millis(10));
            manager.push(NoticeEntry::standard_card(id, format!("N{id}"), "Body"));
        }

        let before: Vec<u64> = manager
            .render_entries(NoticeChannel::Transient, RectAnchor::BottomRight)
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(before, vec![4, 3, 2]);
        assert_eq!(
            manager.hidden_count_for(NoticeChannel::Transient, RectAnchor::BottomRight),
            1
        );

        assert!(manager.dismiss(4));
        let after_slot0: Vec<u64> = manager
            .render_entries(NoticeChannel::Transient, RectAnchor::BottomRight)
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(after_slot0, vec![4, 3, 2]);
        assert!(after_slot0.len() <= 3);
        assert_eq!(
            manager.hidden_count_for(NoticeChannel::Transient, RectAnchor::BottomRight),
            1
        );

        assert!(manager.dismiss(3));
        let after_rapid: Vec<u64> = manager
            .render_entries(NoticeChannel::Transient, RectAnchor::BottomRight)
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(after_rapid, vec![4, 3, 2]);
        assert!(after_rapid.len() <= 3);

        let tick = manager.tick(Duration::from_millis(180));
        assert_eq!(tick.dismissed_ids, vec![3, 4]);
        let after_exit: Vec<u64> = manager
            .render_entries(NoticeChannel::Transient, RectAnchor::BottomRight)
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(after_exit, vec![2, 1]);
    }

    #[test]
    fn render_entries_keeps_dismissing_slot_pinned_when_higher_priority_arrives() {
        let mut manager = NoticeManager::new()
            .with_default_max_visible(3)
            .with_exit_duration(Duration::from_millis(180));

        for id in 1..=3 {
            manager.tick(Duration::from_millis(10));
            manager.push(NoticeEntry::standard_card(id, format!("Info {id}"), "Body"));
        }
        assert!(manager.dismiss(3));

        manager.tick(Duration::from_millis(20));
        manager.push(
            NoticeEntry::standard_card(99, "Critical", "Disk full").with_severity(Severity::Error),
        );

        let rendered: Vec<u64> = manager
            .render_entries(NoticeChannel::Transient, RectAnchor::BottomRight)
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(rendered.len(), 3);
        assert_eq!(
            rendered[0], 3,
            "dismissing entry at slot 0 must not be pushed upward by incoming Critical notice"
        );
        assert_eq!(rendered[1], 99);
        assert_eq!(rendered[2], 2);
    }

    #[test]
    fn hidden_notice_dismiss_and_ttl_expiry_snap_immediately_without_entering_render() {
        let mut manager = NoticeManager::new()
            .with_default_max_visible(2)
            .with_exit_duration(Duration::from_millis(180));

        manager.push(
            NoticeEntry::standard_card(1, "Hidden TTL", "Expires while hidden")
                .with_severity(Severity::Warning)
                .with_duration(Some(Duration::from_millis(500))),
        );
        manager.tick(Duration::from_millis(10));
        manager.push(
            NoticeEntry::standard_card(2, "Hidden Dismiss", "Dismissed while hidden")
                .with_severity(Severity::Warning)
                .with_duration(Some(Duration::from_secs(10))),
        );
        manager.tick(Duration::from_millis(10));
        manager.push(
            NoticeEntry::standard_card(3, "Visible A", "Stay")
                .with_severity(Severity::Warning)
                .with_duration(Some(Duration::from_secs(10))),
        );
        manager.tick(Duration::from_millis(10));
        manager.push(
            NoticeEntry::standard_card(4, "Visible B", "Stay")
                .with_severity(Severity::Warning)
                .with_duration(Some(Duration::from_secs(10))),
        );

        assert!(manager.dismiss(2));
        assert!(manager.entry(2).is_none());
        assert!(manager.history().get(2).is_some());
        let rendered_ids: Vec<u64> = manager
            .render_entries(NoticeChannel::Transient, RectAnchor::BottomRight)
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert_eq!(rendered_ids, vec![4, 3]);

        let tick = manager.tick(Duration::from_millis(500));
        assert_eq!(tick.dismissed_ids, vec![1]);
        assert_eq!(tick.archived_ids, vec![1]);
        assert!(!tick.animating);
        assert!(manager.entry(1).is_none());
    }

    #[test]
    fn exit_total_duration_records_starting_duration_per_dismissing_entry() {
        let mut manager = NoticeManager::new().with_exit_duration(Duration::from_millis(240));
        manager.push(NoticeEntry::standard_card(1, "Title", "Body"));

        assert_eq!(manager.exit_duration(), Duration::from_millis(240));
        assert_eq!(manager.exit_total_duration(1), None);

        assert!(manager.dismiss(1));
        assert_eq!(
            manager.exit_total_duration(1),
            Some(Duration::from_millis(240))
        );
        assert_eq!(
            manager.entry(1).map(|e| e.exit_remaining),
            Some(Duration::from_millis(240))
        );

        manager.set_exit_duration(Duration::from_millis(120));
        assert_eq!(manager.exit_duration(), Duration::from_millis(120));
        assert_eq!(
            manager.exit_total_duration(1),
            Some(Duration::from_millis(240))
        );

        let tick = manager.tick(Duration::from_millis(240));
        assert_eq!(tick.dismissed_ids, vec![1]);
        assert_eq!(manager.exit_total_duration(1), None);
    }
}
