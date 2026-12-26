use std::collections::HashMap;
use std::sync::Arc;

use crate::id::{ContentId, WindowId};

pub const DEFAULT_SPARE_POOL_LIMIT: usize = 64;

pub const DEFAULT_PAGE_STATE_TTL_MS: u64 = 5 * 60 * 1000;

#[derive(Debug)]
pub struct PageStateEntry<T> {
    pub content_id: ContentId,
    pub page_kind: Option<String>,
    pub owner_window: Option<WindowId>,
    pub state: Arc<T>,
    pub transfer_count: u64,
    pub updated_at_ms: u64,
    pub last_accessed_ms: u64,
    sequence: u64,
}

impl<T> Clone for PageStateEntry<T> {
    fn clone(&self) -> Self {
        Self {
            content_id: self.content_id,
            page_kind: self.page_kind.clone(),
            owner_window: self.owner_window,
            state: Arc::clone(&self.state),
            transfer_count: self.transfer_count,
            updated_at_ms: self.updated_at_ms,
            last_accessed_ms: self.last_accessed_ms,
            sequence: self.sequence,
        }
    }
}

impl<T> PageStateEntry<T> {
    #[must_use]
    pub fn state_arc(&self) -> Arc<T> {
        Arc::clone(&self.state)
    }

    pub fn make_mut(&mut self) -> &mut T
    where
        T: Clone,
    {
        Arc::make_mut(&mut self.state)
    }
}

#[derive(Debug)]
pub struct PageStateStore<T> {
    entries: HashMap<ContentId, PageStateEntry<T>>,
    spare_pool_limit: usize,
    per_kind_limits: HashMap<String, usize>,
    next_sequence: u64,
}

impl<T> Default for PageStateStore<T> {
    fn default() -> Self {
        Self::new(DEFAULT_SPARE_POOL_LIMIT)
    }
}

impl<T> PageStateStore<T> {
    #[must_use]
    pub fn new(spare_pool_limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            spare_pool_limit,
            per_kind_limits: HashMap::new(),
            next_sequence: 1,
        }
    }

    #[must_use]
    pub fn with_kind_limit(mut self, page_kind: impl Into<String>, limit: usize) -> Self {
        self.set_kind_limit(page_kind, limit);
        self
    }

    pub fn set_kind_limit(&mut self, page_kind: impl Into<String>, limit: usize) {
        let kind = page_kind.into();
        self.per_kind_limits.insert(kind.clone(), limit);
        self.evict_kind_overflow(&kind, None);
    }

    #[must_use]
    pub const fn spare_pool_limit(&self) -> usize {
        self.spare_pool_limit
    }

    pub fn set_spare_pool_limit(&mut self, limit: usize) {
        self.spare_pool_limit = limit;
        self.evict_global_overflow(None);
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
    pub fn contains(&self, content_id: ContentId) -> bool {
        self.entries.contains_key(&content_id)
    }

    pub fn insert(
        &mut self,
        content_id: ContentId,
        state: Arc<T>,
        owner_window: Option<WindowId>,
        now_ms: u64,
    ) -> Option<Arc<T>> {
        self.insert_internal(content_id, None, state, owner_window, now_ms)
    }

    pub fn insert_with_kind(
        &mut self,
        content_id: ContentId,
        page_kind: impl Into<String>,
        state: Arc<T>,
        owner_window: Option<WindowId>,
        now_ms: u64,
    ) -> Option<Arc<T>> {
        self.insert_internal(
            content_id,
            Some(page_kind.into()),
            state,
            owner_window,
            now_ms,
        )
    }

    #[must_use]
    pub fn get(&self, content_id: ContentId) -> Option<Arc<T>> {
        self.entries
            .get(&content_id)
            .map(|entry| Arc::clone(&entry.state))
    }

    #[must_use]
    pub fn get_entry(&self, content_id: ContentId) -> Option<&PageStateEntry<T>> {
        self.entries.get(&content_id)
    }

    pub fn touch(&mut self, content_id: ContentId, now_ms: u64) -> bool {
        let seq = self.alloc_sequence();
        if let Some(entry) = self.entries.get_mut(&content_id) {
            entry.last_accessed_ms = now_ms;
            entry.sequence = seq;
            true
        } else {
            false
        }
    }

    pub fn make_mut(&mut self, content_id: ContentId, now_ms: u64) -> Option<&mut T>
    where
        T: Clone,
    {
        let seq = self.alloc_sequence();
        let entry = self.entries.get_mut(&content_id)?;
        entry.updated_at_ms = now_ms;
        entry.last_accessed_ms = now_ms;
        entry.sequence = seq;
        Some(Arc::make_mut(&mut entry.state))
    }

    pub fn take(&mut self, content_id: ContentId) -> Option<PageStateEntry<T>> {
        self.entries.remove(&content_id)
    }

    pub fn transfer_to_window(
        &mut self,
        content_id: ContentId,
        target_window: WindowId,
        now_ms: u64,
    ) -> Option<Arc<T>> {
        let seq = self.alloc_sequence();
        let entry = self.entries.get_mut(&content_id)?;
        entry.owner_window = Some(target_window);
        entry.transfer_count = entry.transfer_count.saturating_add(1);
        entry.last_accessed_ms = now_ms;
        entry.sequence = seq;
        Some(Arc::clone(&entry.state))
    }

    #[must_use]
    pub fn transfer_count(&self, content_id: ContentId) -> Option<u64> {
        self.entries
            .get(&content_id)
            .map(|entry| entry.transfer_count)
    }

    pub fn evict_expired(&mut self, now_ms: u64, ttl_ms: u64) -> Vec<ContentId> {
        let mut expired: Vec<ContentId> = self
            .entries
            .iter()
            .filter_map(|(&id, entry)| {
                (now_ms.saturating_sub(entry.last_accessed_ms) >= ttl_ms).then_some(id)
            })
            .collect();
        expired.sort_unstable();
        for id in &expired {
            self.entries.remove(id);
        }
        expired
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn alloc_sequence(&mut self) -> u64 {
        let seq = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        seq
    }

    fn insert_internal(
        &mut self,
        content_id: ContentId,
        page_kind: Option<String>,
        state: Arc<T>,
        owner_window: Option<WindowId>,
        now_ms: u64,
    ) -> Option<Arc<T>> {
        let seq = self.alloc_sequence();
        let prev = self.entries.insert(
            content_id,
            PageStateEntry {
                content_id,
                page_kind: page_kind.clone(),
                owner_window,
                state,
                transfer_count: 0,
                updated_at_ms: now_ms,
                last_accessed_ms: now_ms,
                sequence: seq,
            },
        );

        if let Some(kind) = page_kind.as_deref() {
            self.evict_kind_overflow(kind, Some(content_id));
        }
        self.evict_global_overflow(Some(content_id));

        prev.map(|entry| entry.state)
    }

    fn evict_kind_overflow(&mut self, kind: &str, protected: Option<ContentId>) {
        let Some(&limit) = self.per_kind_limits.get(kind) else {
            return;
        };
        if limit == 0 {
            self.entries
                .retain(|_, entry| entry.page_kind.as_deref() != Some(kind));
            return;
        }
        loop {
            let matching_count = self
                .entries
                .values()
                .filter(|entry| entry.page_kind.as_deref() == Some(kind))
                .count();
            if matching_count <= limit {
                break;
            }
            let Some(oldest_id) = self
                .find_oldest_matching(|entry| entry.page_kind.as_deref() == Some(kind), protected)
            else {
                break;
            };
            self.entries.remove(&oldest_id);
        }
    }

    fn evict_global_overflow(&mut self, protected: Option<ContentId>) {
        if self.spare_pool_limit == 0 {
            self.entries.clear();
            return;
        }
        while self.entries.len() > self.spare_pool_limit {
            let Some(oldest_id) = self.find_oldest_matching(|_| true, protected) else {
                break;
            };
            self.entries.remove(&oldest_id);
        }
    }

    fn find_oldest_matching<F>(
        &self,
        predicate: F,
        protected: Option<ContentId>,
    ) -> Option<ContentId>
    where
        F: Fn(&PageStateEntry<T>) -> bool,
    {
        let oldest_unprotected = self
            .entries
            .iter()
            .filter(|&(&id, entry)| Some(id) != protected && predicate(entry))
            .min_by_key(|(_, entry)| (entry.last_accessed_ms, entry.sequence))
            .map(|(&id, _)| id);

        if oldest_unprotected.is_some() {
            return oldest_unprotected;
        }

        self.entries
            .iter()
            .filter(|&(_, entry)| predicate(entry))
            .min_by_key(|(_, entry)| (entry.last_accessed_ms, entry.sequence))
            .map(|(&id, _)| id)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::id::{ContentId, WindowId};
    use crate::page_state::PageStateStore;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DummyPageState {
        scroll_y: i32,
        draft: String,
    }

    #[test]
    fn supports_zero_copy_sharing_and_cow_mutation() {
        let mut store = PageStateStore::new(8);
        let id = ContentId::new(1);
        let original = Arc::new(DummyPageState {
            scroll_y: 120,
            draft: "alpha".to_string(),
        });

        assert!(
            store
                .insert(id, Arc::clone(&original), Some(WindowId::new(1)), 100)
                .is_none()
        );

        let Some(fetched) = store.get(id) else {
            panic!("expected stored page state");
        };
        assert!(Arc::ptr_eq(&original, &fetched));

        let mutable = store.make_mut(id, 200);
        assert!(mutable.is_some());
        if let Some(state) = mutable {
            state.scroll_y = 480;
            state.draft.push_str("-edited");
        }
        assert_eq!(original.scroll_y, 120);
        assert_eq!(original.draft, "alpha");

        let updated = store.get(id);
        assert!(updated.is_some());
        if let Some(state) = updated {
            assert_eq!(state.scroll_y, 480);
            assert_eq!(state.draft, "alpha-edited");
            assert!(!Arc::ptr_eq(&original, &state));
        }
    }

    #[test]
    fn tracks_cross_window_transfer_count_and_take() {
        let mut store = PageStateStore::new(8);
        let id = ContentId::new(7);
        let payload = Arc::new(DummyPageState {
            scroll_y: 42,
            draft: "doc".to_string(),
        });

        store.insert(id, Arc::clone(&payload), Some(WindowId::new(1)), 1000);
        assert_eq!(store.transfer_count(id), Some(0));

        let moved1 = store.transfer_to_window(id, WindowId::new(2), 1500);
        assert!(
            moved1
                .as_ref()
                .is_some_and(|arc| Arc::ptr_eq(arc, &payload))
        );
        assert_eq!(store.transfer_count(id), Some(1));

        let moved2 = store.transfer_to_window(id, WindowId::new(3), 2000);
        assert!(
            moved2
                .as_ref()
                .is_some_and(|arc| Arc::ptr_eq(arc, &payload))
        );
        assert_eq!(store.transfer_count(id), Some(2));

        let taken = store.take(id);
        assert!(taken.is_some());
        if let Some(entry) = taken {
            assert_eq!(entry.owner_window, Some(WindowId::new(3)));
            assert_eq!(entry.transfer_count, 2);
            assert_eq!(entry.last_accessed_ms, 2000);
        }
        assert!(!store.contains(id));
        assert!(
            store
                .transfer_to_window(id, WindowId::new(4), 2500)
                .is_none()
        );
    }

    #[test]
    fn evicts_expired_entries_deterministically_by_logical_clock() {
        let mut store = PageStateStore::new(16);
        store.insert(ContentId::new(1), Arc::new(10u32), None, 1000);
        store.insert(ContentId::new(2), Arc::new(20u32), None, 2000);
        store.insert(ContentId::new(3), Arc::new(30u32), None, 4000);

        assert!(store.touch(ContentId::new(1), 4500));

        let evicted = store.evict_expired(5000, 3000);
        assert_eq!(evicted, vec![ContentId::new(2)]);
        assert!(store.contains(ContentId::new(1)));
        assert!(!store.contains(ContentId::new(2)));
        assert!(store.contains(ContentId::new(3)));

        let evicted_rewind = store.evict_expired(100, 3000);
        assert!(evicted_rewind.is_empty());
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn enforces_global_and_per_kind_spare_pool_limits_by_oldest() {
        let mut store = PageStateStore::new(3).with_kind_limit("inspector", 2);

        store.insert_with_kind(ContentId::new(1), "inspector", Arc::new(1u32), None, 100);
        store.insert_with_kind(ContentId::new(2), "inspector", Arc::new(2u32), None, 200);
        store.insert_with_kind(ContentId::new(3), "inspector", Arc::new(3u32), None, 300);
        assert!(!store.contains(ContentId::new(1)));
        assert!(store.contains(ContentId::new(2)));
        assert!(store.contains(ContentId::new(3)));

        store.insert_with_kind(ContentId::new(4), "editor", Arc::new(4u32), None, 400);
        assert_eq!(store.len(), 3);

        store.insert_with_kind(ContentId::new(5), "editor", Arc::new(5u32), None, 500);
        assert_eq!(store.len(), 3);
        assert!(!store.contains(ContentId::new(2)));
        assert!(store.contains(ContentId::new(3)));
        assert!(store.contains(ContentId::new(4)));
        assert!(store.contains(ContentId::new(5)));
    }
}
