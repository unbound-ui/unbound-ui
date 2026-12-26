use core::time::Duration;
use std::collections::VecDeque;

use crate::notice::{
    NoticeAction, NoticeChannel, NoticeEntry, NoticePriority, NoticeSeverity, NoticeVariant,
};

pub const DEFAULT_HISTORY_CAPACITY: usize = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct NotificationHistoryEntry {
    pub id: u64,
    pub channel: NoticeChannel,
    pub variant: NoticeVariant,
    pub severity: NoticeSeverity,
    pub priority: NoticePriority,
    pub title: String,
    pub body: String,
    pub details: Option<String>,
    pub actions: Vec<NoticeAction>,
    pub source_key: Option<String>,
    pub suppression_key: Option<String>,
    pub repeat_count: u32,
    pub created_at: Duration,
    pub archived_at: Duration,
    pub read: bool,
}

impl NotificationHistoryEntry {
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationHistoryFilter {
    pub severity: Option<NoticeSeverity>,
    pub channel: Option<NoticeChannel>,
    pub unread_only: bool,
    pub source_key: Option<String>,
}

impl NotificationHistoryFilter {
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
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            entries: VecDeque::with_capacity(capacity.min(256)),
            capacity,
        }
    }

    #[must_use]
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn push(&mut self, entry: NotificationHistoryEntry) -> Option<NotificationHistoryEntry> {
        let evicted = if self.entries.len() >= self.capacity {
            self.entries.pop_front()
        } else {
            None
        };
        self.entries.push_back(entry);
        evicted
    }

    pub fn archive_notice(
        &mut self,
        entry: &NoticeEntry,
        archived_at: Duration,
    ) -> Option<NotificationHistoryEntry> {
        self.push(NotificationHistoryEntry::from_notice(entry, archived_at))
    }

    pub fn iter(&self) -> std::collections::vec_deque::Iter<'_, NotificationHistoryEntry> {
        self.entries.iter()
    }

    #[must_use]
    pub fn entries_newest_first(&self) -> Vec<&NotificationHistoryEntry> {
        self.entries.iter().rev().collect()
    }

    #[must_use]
    pub fn get(&self, id: u64) -> Option<&NotificationHistoryEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn mark_read(&mut self, id: u64) -> bool {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id)
            && !entry.read
        {
            entry.read = true;
            return true;
        }
        false
    }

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

    #[must_use]
    pub fn unread_count(&self) -> usize {
        self.entries.iter().filter(|entry| !entry.read).count()
    }

    pub fn remove(&mut self, id: u64) -> bool {
        if let Some(pos) = self.entries.iter().position(|entry| entry.id == id) {
            self.entries.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[must_use]
    pub fn query(&self, filter: &NotificationHistoryFilter) -> Vec<&NotificationHistoryEntry> {
        self.entries
            .iter()
            .rev()
            .filter(|entry| filter.matches(entry))
            .collect()
    }
}
