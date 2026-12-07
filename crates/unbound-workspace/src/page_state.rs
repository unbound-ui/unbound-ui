//! 泛型零拷贝 COW 跨窗页面状态交接存储与备用池原语。
//!
//! 在标签跨窗格、跨窗口迁移或关闭暂存期间，宿主可将页面状态以 `Arc<T>` 存入
//! [`PageStateStore`]：
//! - 读访问与跨窗交接仅递增 `Arc` 引用计数（零深拷贝）；
//! - 修改时通过 [`PageStateStore::make_mut`] 或 [`PageStateEntry::make_mut`] 触发写时复制（COW）；
//! - 全程采用显式 `u64` 逻辑毫秒时间戳驱动 TTL 过期回收与按类型/全局上限淘汰最旧条目，
//!   不依赖 `std::time::Instant`，确保单元测试完全确定且零抖动。

use std::collections::HashMap;
use std::sync::Arc;

use crate::id::{ContentId, WindowId};

/// 全局备用池默认容量上限。
pub const DEFAULT_SPARE_POOL_LIMIT: usize = 64;

/// 页面状态默认逻辑 TTL（5 分钟，单位：毫秒）。
pub const DEFAULT_PAGE_STATE_TTL_MS: u64 = 5 * 60 * 1000;

/// 存储在 [`PageStateStore`] 中的单条页面状态记录。
#[derive(Debug)]
pub struct PageStateEntry<T> {
    /// 页面业务内容唯一标识。
    pub content_id: ContentId,
    /// 可选页面类型键（用于按类型实施独立的备用池上限）。
    pub page_kind: Option<String>,
    /// 当前归属窗口标识（处于游离备用池时为 `None`）。
    pub owner_window: Option<WindowId>,
    /// 基于 `Arc<T>` 的零拷贝共享/COW 状态载荷。
    pub state: Arc<T>,
    /// 累计跨窗转移次数。
    pub transfer_count: u64,
    /// 创建或最近一次写入的逻辑时间戳（毫秒）。
    pub updated_at_ms: u64,
    /// 最近一次访问或交接的逻辑时间戳（毫秒）。
    pub last_accessed_ms: u64,
    /// 单调递增逻辑序号，用于相同毫秒时间戳下确定性判定最旧条目。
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
    /// 获取底层 `Arc<T>` 的零拷贝克隆。
    #[must_use]
    pub fn state_arc(&self) -> Arc<T> {
        Arc::clone(&self.state)
    }

    /// 以写时复制（COW）方式获取状态的可变引用。
    ///
    /// 当 `Arc` 引用计数为 `1` 时零拷贝原地返回可变引用；若存在其他共享持有者，则仅在此时克隆 `T`。
    pub fn make_mut(&mut self) -> &mut T
    where
        T: Clone,
    {
        Arc::make_mut(&mut self.state)
    }
}

/// 泛型零拷贝 COW 跨窗页面状态交接存储与备用池。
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
    /// 使用指定的全局备用池上限创建页面状态存储。
    #[must_use]
    pub fn new(spare_pool_limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            spare_pool_limit,
            per_kind_limits: HashMap::new(),
            next_sequence: 1,
        }
    }

    /// 链式配置某个页面类型的独立备用池上限。
    #[must_use]
    pub fn with_kind_limit(mut self, page_kind: impl Into<String>, limit: usize) -> Self {
        self.set_kind_limit(page_kind, limit);
        self
    }

    /// 设置或更新某个页面类型的独立备用池上限，并立即按需淘汰该类型最旧条目。
    pub fn set_kind_limit(&mut self, page_kind: impl Into<String>, limit: usize) {
        let kind = page_kind.into();
        self.per_kind_limits.insert(kind.clone(), limit);
        self.evict_kind_overflow(&kind, None);
    }

    /// 返回当前全局备用池上限。
    #[must_use]
    pub const fn spare_pool_limit(&self) -> usize {
        self.spare_pool_limit
    }

    /// 更新全局备用池上限，并立即按需淘汰最旧条目。
    pub fn set_spare_pool_limit(&mut self, limit: usize) {
        self.spare_pool_limit = limit;
        self.evict_global_overflow(None);
    }

    /// 返回当前存储的条目总数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 判断当前存储是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 判断是否包含指定内容标识的状态。
    #[must_use]
    pub fn contains(&self, content_id: ContentId) -> bool {
        self.entries.contains_key(&content_id)
    }

    /// 插入或覆盖一条未区分类型的页面状态记录，返回被替换的旧状态（若存在）。
    ///
    /// 插入后若超出全局 `spare_pool_limit`，将自动淘汰最旧的条目。
    pub fn insert(
        &mut self,
        content_id: ContentId,
        state: Arc<T>,
        owner_window: Option<WindowId>,
        now_ms: u64,
    ) -> Option<Arc<T>> {
        self.insert_internal(content_id, None, state, owner_window, now_ms)
    }

    /// 插入或覆盖一条带有逻辑类型键的页面状态记录，返回被替换的旧状态（若存在）。
    ///
    /// 插入后若超出该类型的 `kind_limit` 或全局 `spare_pool_limit`，将自动淘汰对应范围内最旧的条目。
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

    /// 零拷贝获取指定页面的状态共享句柄。
    #[must_use]
    pub fn get(&self, content_id: ContentId) -> Option<Arc<T>> {
        self.entries
            .get(&content_id)
            .map(|entry| Arc::clone(&entry.state))
    }

    /// 获取指定页面的完整元数据条目引用。
    #[must_use]
    pub fn get_entry(&self, content_id: ContentId) -> Option<&PageStateEntry<T>> {
        self.entries.get(&content_id)
    }

    /// 刷新指定条目的最近访问时间戳（使其在 TTL 与最旧淘汰中保持活跃）。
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

    /// 以写时复制（COW）方式获取指定页面状态的可变引用，并刷新最近访问与更新时间。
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

    /// 从存储中取出并移除指定页面的状态记录。
    pub fn take(&mut self, content_id: ContentId) -> Option<PageStateEntry<T>> {
        self.entries.remove(&content_id)
    }

    /// 将指定页面状态交接至目标窗口，递增跨窗转移计数并刷新访问时间，返回零拷贝 `Arc<T>`。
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

    /// 查询指定页面状态的累计跨窗转移次数。
    #[must_use]
    pub fn transfer_count(&self, content_id: ContentId) -> Option<u64> {
        self.entries
            .get(&content_id)
            .map(|entry| entry.transfer_count)
    }

    /// 按显式逻辑时间戳与 TTL 淘汰全部过期条目，返回已淘汰的 `ContentId` 列表（按 ID 升序）。
    ///
    /// 当 `now_ms.saturating_sub(entry.last_accessed_ms) >= ttl_ms` 时视为过期；
    /// 若 `now_ms < entry.last_accessed_ms`（时钟回拨），饱和减法结果为 `0`，在 `ttl_ms > 0` 时不会误淘汰。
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

    /// 清空存储中的全部页面状态。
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

        // 读取返回同一份 Arc 指针（零拷贝复用）。
        let Some(fetched) = store.get(id) else {
            panic!("expected stored page state");
        };
        assert!(Arc::ptr_eq(&original, &fetched));

        // 存在外部共享引用时，make_mut 触发写时复制，不影响旧快照。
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

        // 刷新 id=1 的访问时间，使其免于在 t=5000 被回收。
        assert!(store.touch(ContentId::new(1), 4500));

        // ttl=3000，在 t=5000 时仅 id=2（5000 - 2000 >= 3000）过期。
        let evicted = store.evict_expired(5000, 3000);
        assert_eq!(evicted, vec![ContentId::new(2)]);
        assert!(store.contains(ContentId::new(1)));
        assert!(!store.contains(ContentId::new(2)));
        assert!(store.contains(ContentId::new(3)));

        // 时钟回拨（now_ms < last_accessed_ms）不应误淘汰有效条目。
        let evicted_rewind = store.evict_expired(100, 3000);
        assert!(evicted_rewind.is_empty());
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn enforces_global_and_per_kind_spare_pool_limits_by_oldest() {
        let mut store = PageStateStore::new(3).with_kind_limit("inspector", 2);

        store.insert_with_kind(ContentId::new(1), "inspector", Arc::new(1u32), None, 100);
        store.insert_with_kind(ContentId::new(2), "inspector", Arc::new(2u32), None, 200);
        // 触发同类型上限（2），淘汰最旧的 id=1。
        store.insert_with_kind(ContentId::new(3), "inspector", Arc::new(3u32), None, 300);
        assert!(!store.contains(ContentId::new(1)));
        assert!(store.contains(ContentId::new(2)));
        assert!(store.contains(ContentId::new(3)));

        // 插入另一类型达到全局上限 3。
        store.insert_with_kind(ContentId::new(4), "editor", Arc::new(4u32), None, 400);
        assert_eq!(store.len(), 3);

        // 再插入一条触发全局上限（3），淘汰全局最旧的 id=2。
        store.insert_with_kind(ContentId::new(5), "editor", Arc::new(5u32), None, 500);
        assert_eq!(store.len(), 3);
        assert!(!store.contains(ContentId::new(2)));
        assert!(store.contains(ContentId::new(3)));
        assert!(store.contains(ContentId::new(4)));
        assert!(store.contains(ContentId::new(5)));
    }
}
