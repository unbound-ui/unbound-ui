//! Bounded ring-buffer archive for dismissed and expired notices.

use core::time::Duration;
use std::collections::VecDeque;

use crate::notice::{
    NoticeAction, NoticeChannel, NoticeEntry, NoticePriority, NoticeSeverity, NoticeVariant,
};

/// Default maximum number of archived notices retained in [`NotificationHistoryStore`].
pub const DEFAULT_HISTORY_CAPACITY: usize = 100;

/// Archived snapshot of a notice stored in [`NotificationHistoryStore`].
#[derive(Clone, Debug, PartialEq)]
pub struct NotificationHistoryEntry {
    /// Original notice identifier.
    pub id: u64,
    /// Channel from which the notice originated.
    pub channel: NoticeChannel,
    /// Visual variant of the original notice.
    pub variant: NoticeVariant,
    /// Semantic severity.
    pub severity: NoticeSeverity,
    /// Scheduling priority.
    pub priority: NoticePriority,
    /// Title text.
    pub title: String,
    /// Body text.
    pub body: String,
    /// Optional extended diagnostic details.
    pub details: Option<String>,
    /// Interactive actions carried by the original notice.
    pub actions: Vec<NoticeAction>,
    /// Optional emitter source key.
    pub source_key: Option<String>,
    /// Optional suppression key for `PromptDecisions` integration.
    pub suppression_key: Option<String>,
    /// Merged occurrence count at the time of archival.
    pub repeat_count: u32,
    /// Monotonic timestamp when the notice was originally created.
    pub created_at: Duration,
    /// Monotonic timestamp when the notice was archived.
    pub archived_at: Duration,
    /// Whether the user has read this archived entry.
    pub read: bool,
}

impl NotificationHistoryEntry {
    /// Creates an unread history snapshot from a [`NoticeEntry`].
    #[must_use]
    pub fn from_notice(entry: &NoticeEntry, archived_at: Duration) -> Self {
        Self {
            id: entry.id,
            channel: entry.channel,
            variant: entry.variant,
            severity: entry.severity,
            priority: entry.priority,
            title: entry.title.clone(),
            body: entry.body.clone(),
            details: entry.details.clone(),
            actions: entry.actions.clone(),
            source_key: entry.source_key.clone(),
            suppression_key: entry.suppression_key.clone(),
            repeat_count: entry.repeat_count,
            created_at: entry.created_at,
            archived_at,
            read: false,
        }
    }
}

/// Filter predicate for querying [`NotificationHistoryStore`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationHistoryFilter {
    /// Match only entries with this severity when `Some`.
    pub severity: Option<NoticeSeverity>,
    /// Match only entries originating from this channel when `Some`.
    pub channel: Option<NoticeChannel>,
    /// When `true`, return only unread entries.
    pub unread_only: bool,
    /// Match only entries with this `source_key` when `Some`.
    pub source_key: Option<String>,
}

impl NotificationHistoryFilter {
    /// Returns whether `entry` satisfies all configured filter constraints.
    #[must_use]
    pub fn matches(&self, entry: &NotificationHistoryEntry) -> bool {
        if let Some(severity) = self.severity
            && entry.severity != severity
        {
            return false;
        }
        if let Some(channel) = self.channel
            && entry.channel != channel
        {
            return false;
        }
        if self.unread_only && entry.read {
            return false;
        }
        if let Some(ref source_key) = self.source_key
            && entry.source_key.as_deref() != Some(source_key.as_str())
        {
            return false;
        }
        true
    }
}

/// Fixed-capacity ring buffer storing archived notices for the history drawer.
///
/// Entries are appended in chronological order; when the store is full, pushing a
/// new entry evicts the oldest entry from the front.
#[derive(Clone, Debug)]
pub struct NotificationHistoryStore {
    entries: VecDeque<NotificationHistoryEntry>,
    capacity: usize,
}

impl Default for NotificationHistoryStore {
    fn default() -> Self {
        Self::new(DEFAULT_HISTORY_CAPACITY)
    }
}

impl NotificationHistoryStore {
    /// Creates an empty history store with the given bounded capacity (clamped to `>= 1`).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            entries: VecDeque::with_capacity(capacity.min(256)),
            capacity,
        }
    }

    /// Returns the maximum number of entries retained by this ring buffer.
    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Returns the current number of archived entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns whether the history store contains no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Pushes an entry into the ring buffer, evicting and returning the oldest entry
    /// if the store is already at capacity.
    pub fn push(&mut self, entry: NotificationHistoryEntry) -> Option<NotificationHistoryEntry> {
        let evicted = if self.entries.len() >= self.capacity {
            self.entries.pop_front()
        } else {
            None
        };
        self.entries.push_back(entry);
        evicted
    }

    /// Archives a [`NoticeEntry`] snapshot into the ring buffer.
    pub fn archive_notice(
        &mut self,
        entry: &NoticeEntry,
        archived_at: Duration,
    ) -> Option<NotificationHistoryEntry> {
        self.push(NotificationHistoryEntry::from_notice(entry, archived_at))
    }

    /// Returns an iterator over entries from oldest to newest.
    pub fn iter(&self) -> std::collections::vec_deque::Iter<'_, NotificationHistoryEntry> {
        self.entries.iter()
    }

    /// Returns archived entries ordered newest-first for drawer presentation.
    #[must_use]
    pub fn entries_newest_first(&self) -> Vec<&NotificationHistoryEntry> {
        self.entries.iter().rev().collect()
    }

    /// Looks up an archived entry by its notice identifier.
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&NotificationHistoryEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// Marks the specified archived entry as read; returns `true` if its state changed.
    pub fn mark_read(&mut self, id: u64) -> bool {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id)
            && !entry.read
        {
            entry.read = true;
            return true;
        }
        false
    }

    /// Marks every archived entry as read and returns the count of newly read entries.
    pub fn mark_all_read(&mut self) -> usize {
        let mut changed = 0;
        for entry in &mut self.entries {
            if !entry.read {
                entry.read = true;
                changed += 1;
            }
        }
        changed
    }

    /// Returns the number of unread archived entries.
    #[must_use]
    pub fn unread_count(&self) -> usize {
        self.entries.iter().filter(|entry| !entry.read).count()
    }

    /// Removes a specific archived entry by identifier; returns `true` if removed.
    pub fn remove(&mut self, id: u64) -> bool {
        if let Some(pos) = self.entries.iter().position(|entry| entry.id == id) {
            self.entries.remove(pos);
            true
        } else {
            false
        }
    }

    /// Clears all archived entries.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Queries archived entries matching `filter`, ordered newest-first.
    #[must_use]
    pub fn query(&self, filter: &NotificationHistoryFilter) -> Vec<&NotificationHistoryEntry> {
        self.entries
            .iter()
            .rev()
            .filter(|entry| filter.matches(entry))
            .collect()
    }
}
