use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResourceKey(String);

impl ResourceKey {
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self(normalize_resource_key(&key.into()))
    }

    #[must_use]
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        Self(normalize_resource_key(&path.as_ref().to_string_lossy()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn matches_scope(&self, scope: &Self) -> bool {
        if self.0 == scope.0 {
            return true;
        }
        if scope.0.is_empty() {
            return false;
        }
        if scope.0 == "/" {
            return self.0.starts_with('/');
        }
        self.0
            .strip_prefix(scope.0.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
    }
}

impl fmt::Display for ResourceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ResourceKey {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<&str> for ResourceKey {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for ResourceKey {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&Path> for ResourceKey {
    fn from(value: &Path) -> Self {
        Self::from_path(value)
    }
}

impl From<PathBuf> for ResourceKey {
    fn from(value: PathBuf) -> Self {
        Self::from_path(value)
    }
}

fn normalize_resource_key(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    let stripped = if let Some(rest) = replaced
        .strip_prefix("//?/UNC/")
        .or_else(|| replaced.strip_prefix("//?/unc/"))
    {
        format!("//{rest}")
    } else if let Some(rest) = replaced.strip_prefix("//?/") {
        rest.to_string()
    } else {
        replaced
    };

    let mut normalized = stripped;
    while normalized.len() > 1 && normalized.ends_with('/') {
        normalized.pop();
    }

    let bytes = normalized.as_bytes();
    if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'/')
    {
        let drive_lower = bytes[0].to_ascii_lowercase() as char;
        let mut out = String::with_capacity(normalized.len());
        out.push(drive_lower);
        out.push_str(normalized.get(1..).unwrap_or(""));
        return out;
    }

    normalized
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResourceOwnerPriority {
    #[default]
    BackgroundAutoRelease,
    ForegroundInteractive,
}

pub type InterruptCallback = Arc<dyn Fn(&[ResourceKey]) + Send + Sync>;

pub type IdleReclaimCallback = Arc<dyn Fn(Instant) + Send + Sync>;

#[derive(Clone)]
pub struct ResourceOwnerSpec {
    pub owner_id: String,
    pub priority: ResourceOwnerPriority,
    pub idle_ttl: Option<Duration>,
    pub on_interrupt: InterruptCallback,
    pub on_idle_reclaim: Option<IdleReclaimCallback>,
}

impl fmt::Debug for ResourceOwnerSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResourceOwnerSpec")
            .field("owner_id", &self.owner_id)
            .field("priority", &self.priority)
            .field("idle_ttl", &self.idle_ttl)
            .field("has_idle_reclaim", &self.on_idle_reclaim.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveLeaseInfo {
    pub lease_id: u64,
    pub owner_id: String,
    pub priority: ResourceOwnerPriority,
    pub key: ResourceKey,
    pub blocking: bool,
    pub acquired_at: Instant,
}

struct ActiveLeaseRecord {
    owner_id: String,
    key: ResourceKey,
    blocking: bool,
    acquired_at: Instant,
}

#[derive(Default)]
struct RegistryState {
    owners: HashMap<String, ResourceOwnerSpec>,
    leases: HashMap<u64, ActiveLeaseRecord>,
    silence_guards: HashMap<u64, Vec<ResourceKey>>,
}

struct ResourceRegistryInner {
    next_id: AtomicU64,
    state: Mutex<RegistryState>,
}

impl ResourceRegistryInner {
    fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            state: Mutex::new(RegistryState::default()),
        }
    }

    fn alloc_id(&self) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if id == 0 {
            self.next_id.fetch_add(1, Ordering::Relaxed)
        } else {
            id
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, RegistryState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub struct ResourceLease {
    lease_id: u64,
    owner_id: String,
    key: ResourceKey,
    blocking: bool,
    inner: Arc<ResourceRegistryInner>,
}

impl ResourceLease {
    #[must_use]
    pub const fn lease_id(&self) -> u64 {
        self.lease_id
    }

    #[must_use]
    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }

    #[must_use]
    pub const fn key(&self) -> &ResourceKey {
        &self.key
    }

    #[must_use]
    pub const fn is_blocking(&self) -> bool {
        self.blocking
    }
}

impl fmt::Debug for ResourceLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResourceLease")
            .field("lease_id", &self.lease_id)
            .field("owner_id", &self.owner_id)
            .field("key", &self.key)
            .field("blocking", &self.blocking)
            .finish()
    }
}

impl Drop for ResourceLease {
    fn drop(&mut self) {
        let mut state = self.inner.lock_state();
        state.leases.remove(&self.lease_id);
    }
}

pub struct OperationSilenceGuard {
    guard_id: u64,
    scopes: Vec<ResourceKey>,
    inner: Arc<ResourceRegistryInner>,
}

impl OperationSilenceGuard {
    #[must_use]
    pub const fn guard_id(&self) -> u64 {
        self.guard_id
    }

    #[must_use]
    pub fn scopes(&self) -> &[ResourceKey] {
        &self.scopes
    }
}

impl fmt::Debug for OperationSilenceGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationSilenceGuard")
            .field("guard_id", &self.guard_id)
            .field("scopes", &self.scopes)
            .finish()
    }
}

impl Drop for OperationSilenceGuard {
    fn drop(&mut self) {
        let mut state = self.inner.lock_state();
        state.silence_guards.remove(&self.guard_id);
    }
}

#[derive(Clone)]
pub struct ResourceRegistry {
    inner: Arc<ResourceRegistryInner>,
}

impl Default for ResourceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for ResourceRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.inner.lock_state();
        f.debug_struct("ResourceRegistry")
            .field("owners", &state.owners.len())
            .field("active_leases", &state.leases.len())
            .field("active_silence_guards", &state.silence_guards.len())
            .finish()
    }
}

impl ResourceRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(ResourceRegistryInner::new()),
        }
    }

    #[must_use]
    pub fn global() -> &'static Arc<Self> {
        static GLOBAL: OnceLock<Arc<ResourceRegistry>> = OnceLock::new();
        GLOBAL.get_or_init(|| Arc::new(Self::new()))
    }

    pub fn register_owner(&self, spec: ResourceOwnerSpec) {
        let mut state = self.inner.lock_state();
        state.owners.insert(spec.owner_id.clone(), spec);
    }

    pub fn unregister_owner(&self, owner_id: &str) -> bool {
        let mut state = self.inner.lock_state();
        state.owners.remove(owner_id).is_some()
    }

    #[must_use]
    pub fn has_idle_reclaim_owners(&self) -> bool {
        let state = self.inner.lock_state();
        state
            .owners
            .values()
            .any(|spec| spec.on_idle_reclaim.is_some())
    }

    #[must_use]
    pub fn acquire(
        &self,
        owner_id: &str,
        key: ResourceKey,
        blocking: bool,
    ) -> Option<ResourceLease> {
        let mut state = self.inner.lock_state();
        if is_key_silenced_locked(&state, &key) {
            return None;
        }
        let lease_id = self.inner.alloc_id();
        state.leases.insert(
            lease_id,
            ActiveLeaseRecord {
                owner_id: owner_id.to_string(),
                key: key.clone(),
                blocking,
                acquired_at: Instant::now(),
            },
        );
        Some(ResourceLease {
            lease_id,
            owner_id: owner_id.to_string(),
            key,
            blocking,
            inner: Arc::clone(&self.inner),
        })
    }

    #[must_use]
    pub fn is_silenced(&self, key: &ResourceKey) -> bool {
        let state = self.inner.lock_state();
        is_key_silenced_locked(&state, key)
    }

    #[must_use]
    pub fn active_leases_matching(&self, scopes: &[ResourceKey]) -> Vec<ActiveLeaseInfo> {
        let state = self.inner.lock_state();
        let mut result: Vec<ActiveLeaseInfo> = state
            .leases
            .iter()
            .filter(|(_, record)| {
                scopes.is_empty() || scopes.iter().any(|scope| record.key.matches_scope(scope))
            })
            .map(|(&lease_id, record)| {
                let priority = state
                    .owners
                    .get(&record.owner_id)
                    .map_or(ResourceOwnerPriority::BackgroundAutoRelease, |spec| {
                        spec.priority
                    });
                ActiveLeaseInfo {
                    lease_id,
                    owner_id: record.owner_id.clone(),
                    priority,
                    key: record.key.clone(),
                    blocking: record.blocking,
                    acquired_at: record.acquired_at,
                }
            })
            .collect();
        result.sort_by_key(|info| info.lease_id);
        result
    }

    pub fn interrupt_owner(&self, owner_id: &str, scopes: &[ResourceKey]) {
        let callback = {
            let state = self.inner.lock_state();
            state
                .owners
                .get(owner_id)
                .map(|spec| Arc::clone(&spec.on_interrupt))
        };
        if let Some(cb) = callback {
            cb(scopes);
        }
    }

    pub fn interrupt_scopes(&self, scopes: &[ResourceKey], include_foreground: bool) {
        let callbacks = self.collect_interrupt_callbacks(include_foreground);
        for cb in callbacks {
            cb(scopes);
        }
    }

    #[must_use]
    pub fn reclaim_and_guard(
        &self,
        scopes: Vec<ResourceKey>,
        include_foreground: bool,
    ) -> OperationSilenceGuard {
        let (guard, callbacks) = {
            let mut state = self.inner.lock_state();
            let guard_id = self.inner.alloc_id();
            state.silence_guards.insert(guard_id, scopes.clone());
            let callbacks = collect_interrupt_callbacks_locked(&state, include_foreground);
            let guard = OperationSilenceGuard {
                guard_id,
                scopes,
                inner: Arc::clone(&self.inner),
            };
            (guard, callbacks)
        };

        for cb in callbacks {
            cb(guard.scopes());
        }
        guard
    }

    pub fn tick_idle_reclaim(&self, now: Instant) {
        let callbacks: Vec<IdleReclaimCallback> = {
            let state = self.inner.lock_state();
            state
                .owners
                .values()
                .filter_map(|spec| spec.on_idle_reclaim.as_ref().map(Arc::clone))
                .collect()
        };
        for cb in callbacks {
            cb(now);
        }
    }

    fn collect_interrupt_callbacks(&self, include_foreground: bool) -> Vec<InterruptCallback> {
        let state = self.inner.lock_state();
        collect_interrupt_callbacks_locked(&state, include_foreground)
    }
}

fn is_key_silenced_locked(state: &RegistryState, key: &ResourceKey) -> bool {
    state
        .silence_guards
        .values()
        .any(|guard_scopes| guard_scopes.iter().any(|scope| key.matches_scope(scope)))
}

fn collect_interrupt_callbacks_locked(
    state: &RegistryState,
    include_foreground: bool,
) -> Vec<InterruptCallback> {
    state
        .owners
        .values()
        .filter(|spec| {
            include_foreground || spec.priority == ResourceOwnerPriority::BackgroundAutoRelease
        })
        .map(|spec| Arc::clone(&spec.on_interrupt))
        .collect()
}

#[derive(Debug)]
struct LruEntry<V> {
    value: V,
    bytes: usize,
    last_access: Instant,
    access_seq: u64,
}

#[derive(Debug)]
pub struct ByteBudgetLru<K, V> {
    max_bytes: usize,
    idle_ttl: Option<Duration>,
    current_bytes: usize,
    next_seq: u64,
    entries: HashMap<K, LruEntry<V>>,
    order: BTreeMap<u64, K>,
}

impl<K, V> ByteBudgetLru<K, V>
where
    K: Eq + Hash + Clone,
{
    #[must_use]
    pub fn new(max_bytes: usize, idle_ttl: Option<Duration>) -> Self {
        Self {
            max_bytes,
            idle_ttl,
            current_bytes: 0,
            next_seq: 1,
            entries: HashMap::new(),
            order: BTreeMap::new(),
        }
    }

    #[must_use]
    pub const fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    #[must_use]
    pub const fn idle_ttl(&self) -> Option<Duration> {
        self.idle_ttl
    }

    #[must_use]
    pub const fn current_bytes(&self) -> usize {
        self.current_bytes
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&mut self, key: &K) -> Option<&V> {
        self.get_at(key, Instant::now())
    }

    pub fn get_at(&mut self, key: &K, now: Instant) -> Option<&V> {
        let entry = self.entries.get_mut(key)?;
        self.order.remove(&entry.access_seq);
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        entry.access_seq = seq;
        entry.last_access = now;
        self.order.insert(seq, key.clone());
        Some(&entry.value)
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.get_mut_at(key, Instant::now())
    }

    pub fn get_mut_at(&mut self, key: &K, now: Instant) -> Option<&mut V> {
        let entry = self.entries.get_mut(key)?;
        self.order.remove(&entry.access_seq);
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        entry.access_seq = seq;
        entry.last_access = now;
        self.order.insert(seq, key.clone());
        Some(&mut entry.value)
    }

    pub fn insert(&mut self, key: K, value: V, bytes: usize) -> Option<V> {
        self.insert_at(key, value, bytes, Instant::now())
    }

    pub fn insert_at(&mut self, key: K, value: V, bytes: usize, now: Instant) -> Option<V> {
        let previous = self.remove(&key);
        if bytes > self.max_bytes {
            return previous;
        }

        while self.current_bytes.saturating_add(bytes) > self.max_bytes {
            let Some((_, oldest_key)) = self.order.pop_first() else {
                break;
            };
            if let Some(evicted) = self.entries.remove(&oldest_key) {
                self.current_bytes = self.current_bytes.saturating_sub(evicted.bytes);
            }
        }

        let seq = self.alloc_seq();
        self.order.insert(seq, key.clone());
        self.entries.insert(
            key,
            LruEntry {
                value,
                bytes,
                last_access: now,
                access_seq: seq,
            },
        );
        self.current_bytes = self.current_bytes.saturating_add(bytes);
        previous
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let entry = self.entries.remove(key)?;
        self.order.remove(&entry.access_seq);
        self.current_bytes = self.current_bytes.saturating_sub(entry.bytes);
        Some(entry.value)
    }

    pub fn retain<F>(&mut self, mut predicate: F)
    where
        F: FnMut(&K, &V) -> bool,
    {
        let mut removed_seqs = Vec::new();
        let mut freed_bytes = 0usize;
        self.entries.retain(|k, entry| {
            if predicate(k, &entry.value) {
                true
            } else {
                removed_seqs.push(entry.access_seq);
                freed_bytes = freed_bytes.saturating_add(entry.bytes);
                false
            }
        });
        for seq in removed_seqs {
            self.order.remove(&seq);
        }
        self.current_bytes = self.current_bytes.saturating_sub(freed_bytes);
    }

    pub fn trim_idle(&mut self, now: Instant) -> usize {
        let Some(ttl) = self.idle_ttl else {
            return 0;
        };
        let before = self.entries.len();
        let mut removed_seqs = Vec::new();
        let mut freed_bytes = 0usize;
        self.entries.retain(|_, entry| {
            if now.saturating_duration_since(entry.last_access) >= ttl {
                removed_seqs.push(entry.access_seq);
                freed_bytes = freed_bytes.saturating_add(entry.bytes);
                false
            } else {
                true
            }
        });
        for seq in removed_seqs {
            self.order.remove(&seq);
        }
        self.current_bytes = self.current_bytes.saturating_sub(freed_bytes);
        before.saturating_sub(self.entries.len())
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.current_bytes = 0;
    }

    fn alloc_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        seq
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::{
        ByteBudgetLru, ResourceKey, ResourceOwnerPriority, ResourceOwnerSpec, ResourceRegistry,
    };

    #[test]
    fn resource_key_normalizes_paths_and_matches_scopes_precisely() {
        let win_file = ResourceKey::from_path(Path::new(r"C:\Media\Clips\Intro.mp4"));
        assert_eq!(win_file.as_str(), "c:/Media/Clips/Intro.mp4");

        let win_dir = ResourceKey::new(r"C:\Media\Clips\");
        assert_eq!(win_dir.as_str(), "c:/Media/Clips");

        let verbatim = ResourceKey::new(r"\\?\D:\Assets\Textures\");
        assert_eq!(verbatim.as_str(), "d:/Assets/Textures");

        let drive_root = ResourceKey::new(r"C:\");
        assert_eq!(drive_root.as_str(), "c:");

        assert!(win_file.matches_scope(&win_file));
        assert!(win_file.matches_scope(&win_dir));
        assert!(win_file.matches_scope(&drive_root));

        let sibling_file = ResourceKey::new("c:/Media/Clips_Backup/Intro.mp4");
        assert!(!sibling_file.matches_scope(&win_dir));

        let unix_file = ResourceKey::new("/var/Cache/Item.bin");
        assert_eq!(unix_file.as_str(), "/var/Cache/Item.bin");
        assert!(unix_file.matches_scope(&ResourceKey::new("/")));
        assert!(unix_file.matches_scope(&ResourceKey::new("/var/Cache")));
        assert!(!unix_file.matches_scope(&ResourceKey::new("/var/cache")));
    }

    #[test]
    fn resource_registry_lease_raii_and_scope_query() {
        let registry = ResourceRegistry::new();
        registry.register_owner(ResourceOwnerSpec {
            owner_id: "thumb-worker".to_string(),
            priority: ResourceOwnerPriority::BackgroundAutoRelease,
            idle_ttl: Some(Duration::from_secs(30)),
            on_interrupt: Arc::new(|_| {}),
            on_idle_reclaim: None,
        });

        let lease_a = registry
            .acquire("thumb-worker", ResourceKey::new(r"C:\Work\a.png"), true)
            .expect("acquire lease_a");
        let lease_b = registry
            .acquire("thumb-worker", ResourceKey::new(r"C:\Other\b.png"), false)
            .expect("acquire lease_b");

        let work_matches = registry.active_leases_matching(&[ResourceKey::new(r"c:\Work")]);
        assert_eq!(work_matches.len(), 1);
        assert_eq!(work_matches[0].owner_id, "thumb-worker");
        assert_eq!(work_matches[0].key, ResourceKey::new("c:/Work/a.png"));
        assert!(work_matches[0].blocking);

        let all_matches = registry.active_leases_matching(&[]);
        assert_eq!(all_matches.len(), 2);

        drop(lease_a);
        assert!(
            registry
                .active_leases_matching(&[ResourceKey::new("c:/Work")])
                .is_empty()
        );
        assert_eq!(registry.active_leases_matching(&[]).len(), 1);

        drop(lease_b);
        assert!(registry.active_leases_matching(&[]).is_empty());
    }

    #[test]
    fn reclaim_and_guard_silences_before_interrupting_and_prevents_reentry() {
        let registry = ResourceRegistry::new();
        let bg_hits = Arc::new(AtomicUsize::new(0));
        let fg_hits = Arc::new(AtomicUsize::new(0));
        let reentry_blocked = Arc::new(AtomicBool::new(false));
        let held_lease = Arc::new(Mutex::new(None));

        let lease = registry
            .acquire("bg-decoder", ResourceKey::new("c:/Library/video.mp4"), true)
            .expect("initial lease");
        *held_lease.lock().expect("lock lease") = Some(lease);

        let reg_cb = registry.clone();
        let bg_hits_cb = Arc::clone(&bg_hits);
        let reentry_cb = Arc::clone(&reentry_blocked);
        let held_cb = Arc::clone(&held_lease);
        registry.register_owner(ResourceOwnerSpec {
            owner_id: "bg-decoder".to_string(),
            priority: ResourceOwnerPriority::BackgroundAutoRelease,
            idle_ttl: None,
            on_interrupt: Arc::new(move |scopes| {
                bg_hits_cb.fetch_add(1, Ordering::SeqCst);
                let _ = held_cb.lock().expect("lock lease").take();
                if !scopes.is_empty() {
                    let retry = reg_cb.acquire(
                        "bg-decoder",
                        ResourceKey::new("c:/Library/video.mp4"),
                        true,
                    );
                    reentry_cb.store(retry.is_none(), Ordering::SeqCst);
                }
            }),
            on_idle_reclaim: None,
        });

        let fg_hits_cb = Arc::clone(&fg_hits);
        registry.register_owner(ResourceOwnerSpec {
            owner_id: "fg-player".to_string(),
            priority: ResourceOwnerPriority::ForegroundInteractive,
            idle_ttl: None,
            on_interrupt: Arc::new(move |_| {
                fg_hits_cb.fetch_add(1, Ordering::SeqCst);
            }),
            on_idle_reclaim: None,
        });

        let guard = registry.reclaim_and_guard(vec![ResourceKey::new("c:/Library")], false);
        assert_eq!(bg_hits.load(Ordering::SeqCst), 1);
        assert_eq!(fg_hits.load(Ordering::SeqCst), 0);
        assert!(reentry_blocked.load(Ordering::SeqCst));
        assert!(registry.is_silenced(&ResourceKey::new("c:/Library/sub/clip.mp4")));
        assert!(!registry.is_silenced(&ResourceKey::new("c:/Other/clip.mp4")));
        assert!(
            registry
                .acquire("bg-decoder", ResourceKey::new("c:/Library/new.mp4"), false)
                .is_none()
        );
        assert!(
            registry
                .acquire("bg-decoder", ResourceKey::new("c:/Other/new.mp4"), false)
                .is_some()
        );

        drop(guard);
        assert!(!registry.is_silenced(&ResourceKey::new("c:/Library/sub/clip.mp4")));
        assert!(
            registry
                .acquire("bg-decoder", ResourceKey::new("c:/Library/new.mp4"), false)
                .is_some()
        );

        let guard_all = registry.reclaim_and_guard(vec![ResourceKey::new("c:/Library")], true);
        assert_eq!(bg_hits.load(Ordering::SeqCst), 2);
        assert_eq!(fg_hits.load(Ordering::SeqCst), 1);
        drop(guard_all);

        registry.interrupt_owner("fg-player", &[]);
        assert_eq!(fg_hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn cross_thread_interrupt_and_idle_reclaim_execute_synchronously() {
        let registry = ResourceRegistry::new();
        let interrupted_count = Arc::new(AtomicUsize::new(0));
        let idle_ticks = Arc::new(AtomicUsize::new(0));

        let int_cb = Arc::clone(&interrupted_count);
        let idle_cb = Arc::clone(&idle_ticks);
        registry.register_owner(ResourceOwnerSpec {
            owner_id: "cross-thread-worker".to_string(),
            priority: ResourceOwnerPriority::BackgroundAutoRelease,
            idle_ttl: Some(Duration::from_secs(5)),
            on_interrupt: Arc::new(move |_| {
                int_cb.fetch_add(1, Ordering::SeqCst);
            }),
            on_idle_reclaim: Some(Arc::new(move |_| {
                idle_cb.fetch_add(1, Ordering::SeqCst);
            })),
        });
        assert!(registry.has_idle_reclaim_owners());

        let reg_worker = registry.clone();
        let handle = thread::spawn(move || {
            reg_worker.interrupt_scopes(&[ResourceKey::new("/tmp/item")], false);
            reg_worker.tick_idle_reclaim(Instant::now());
        });
        handle.join().expect("join worker thread");

        assert_eq!(interrupted_count.load(Ordering::SeqCst), 1);
        assert_eq!(idle_ticks.load(Ordering::SeqCst), 1);

        assert!(registry.unregister_owner("cross-thread-worker"));
        assert!(!registry.has_idle_reclaim_owners());
    }

    #[test]
    fn byte_budget_lru_enforces_budget_recency_retain_and_idle_ttl() {
        let t0 = Instant::now();
        let mut cache = ByteBudgetLru::new(100, Some(Duration::from_secs(10)));
        assert!(cache.is_empty());
        assert_eq!(cache.max_bytes(), 100);
        assert_eq!(cache.idle_ttl(), Some(Duration::from_secs(10)));

        assert_eq!(cache.insert_at("a", 1, 40, t0), None);
        assert_eq!(
            cache.insert_at("b", 2, 40, t0 + Duration::from_secs(1)),
            None
        );
        assert_eq!(cache.current_bytes(), 80);
        assert_eq!(cache.len(), 2);

        assert_eq!(cache.get_at(&"a", t0 + Duration::from_secs(2)), Some(&1));

        assert_eq!(
            cache.insert_at("c", 3, 40, t0 + Duration::from_secs(3)),
            None
        );
        assert_eq!(cache.current_bytes(), 80);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get_at(&"b", t0 + Duration::from_secs(4)), None);
        assert_eq!(cache.get_at(&"a", t0 + Duration::from_secs(4)), Some(&1));

        assert_eq!(
            cache.insert_at("huge", 99, 120, t0 + Duration::from_secs(4)),
            None
        );
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.current_bytes(), 80);

        let evicted = cache.trim_idle(t0 + Duration::from_secs(13));
        assert_eq!(evicted, 1);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.current_bytes(), 40);
        assert_eq!(cache.get_at(&"a", t0 + Duration::from_secs(13)), Some(&1));

        assert_eq!(
            cache.insert_at("d", 4, 30, t0 + Duration::from_secs(14)),
            None
        );
        cache.retain(|k, _| *k == "d");
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.current_bytes(), 30);

        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.current_bytes(), 0);
    }
}
