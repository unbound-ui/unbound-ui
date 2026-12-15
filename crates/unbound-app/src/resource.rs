//! 全局资源生命周期与驱逐协调器。
//!
//! 为桌面应用内各子系统（媒体解码、缩略图缓存、后台索引、前台预览等）提供轻量、
//! 零业务耦合、线程安全的进程级资源协调能力：
//! - [`ResourceKey`]：跨平台统一标准化资源键，支持精确匹配与目录前缀包含匹配；
//! - [`ResourceRegistry`]：集中登记资源占用者、签发 RAII [`ResourceLease`]、按作用域同步打断、
//!   通过 [`OperationSilenceGuard`] 阻断文件变更或切换期间的竞态重入，并支持事件循环低频空闲回收；
//! - [`ByteBudgetLru`]：受字节预算与空闲 TTL 双重约束的通用 LRU 缓存容器。

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 跨平台标准化资源键。
///
/// 构造时自动将反斜杠 `\` 规范为 `/`，剥离 Windows 长路径前缀 `\\?\`，
/// 去除末尾多余的 `/`，并对 Windows 盘符前缀（如 `C:/...` -> `c:/...`）执行小写归一化，
/// 以确保路径比较与作用域前缀匹配在不同来源之间完全一致。
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResourceKey(String);

impl ResourceKey {
    /// 从任意字符串构造标准化资源键。
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self(normalize_resource_key(&key.into()))
    }

    /// 从文件系统路径构造标准化资源键。
    #[must_use]
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        Self(normalize_resource_key(&path.as_ref().to_string_lossy()))
    }

    /// 返回标准化后的内部字符串切片。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 判断当前资源键是否命中 `scope`（支持精确相等或目录层级前缀包含）。
    ///
    /// 目录前缀匹配强制要求边界分隔符 `/`：例如 `c:/dir_other/a.png` 不会误命中 `c:/dir`。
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

/// 标准化资源键字符串：统一分隔符、去除尾部 `/` 并对 Windows 盘符前缀小写归一化。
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

    // 去除末尾多余的 `/`，但保留单独根路径 `"/"`。
    let mut normalized = stripped;
    while normalized.len() > 1 && normalized.ends_with('/') {
        normalized.pop();
    }

    // Windows 盘符前缀（如 `C:` 或 `C:/...`）执行 ASCII 小写归一化，保留后续路径大小写。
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

/// 资源占用者的优先级分类。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResourceOwnerPriority {
    /// 后台可自动静默释放（如缩略图解码、预取缓冲、后台索引）。
    #[default]
    BackgroundAutoRelease,
    /// 用户可见的前台交互占用（如当前正在展示或播放的主视口资源）。
    ForegroundInteractive,
}

/// 同步中断回调类型别名：传入触发中断的作用域切片（空切片表示全量中断）。
pub type InterruptCallback = Arc<dyn Fn(&[ResourceKey]) + Send + Sync>;

/// 空闲回收回调类型别名：由宿主事件循环低频传入当前单调时钟时刻。
pub type IdleReclaimCallback = Arc<dyn Fn(Instant) + Send + Sync>;

/// 注册到 [`ResourceRegistry`] 的资源占用者规格。
#[derive(Clone)]
pub struct ResourceOwnerSpec {
    /// 占用者唯一标识（重复注册同一标识会覆盖旧规格）。
    pub owner_id: String,
    /// 占用者优先级。
    pub priority: ResourceOwnerPriority,
    /// 可选空闲存活时间提示（具体回收动作由 `on_idle_reclaim` 执行）。
    pub idle_ttl: Option<Duration>,
    /// 同步中断回调：必须在调用线程内立即执行，不得依赖窗口重绘周期。
    pub on_interrupt: InterruptCallback,
    /// 可选空闲回收回调：由 [`ResourceRegistry::tick_idle_reclaim`] 低频触发。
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

/// 当前活跃资源租约的只读诊断快照。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveLeaseInfo {
    /// 租约单调递增唯一标识。
    pub lease_id: u64,
    /// 持有租约的占用者标识。
    pub owner_id: String,
    /// 占用者优先级（未注册时默认为 [`ResourceOwnerPriority::BackgroundAutoRelease`]）。
    pub priority: ResourceOwnerPriority,
    /// 租约绑定的标准化资源键。
    pub key: ResourceKey,
    /// 是否为阻塞性占用（例如持有操作系统文件锁句柄）。
    pub blocking: bool,
    /// 获取租约时的单调时钟时刻。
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

/// RAII 资源占用租约；`Drop` 时自动从所属 [`ResourceRegistry`] 释放登记。
pub struct ResourceLease {
    lease_id: u64,
    owner_id: String,
    key: ResourceKey,
    blocking: bool,
    inner: Arc<ResourceRegistryInner>,
}

impl ResourceLease {
    /// 返回租约唯一标识。
    #[must_use]
    pub const fn lease_id(&self) -> u64 {
        self.lease_id
    }

    /// 返回占用者标识。
    #[must_use]
    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }

    /// 返回租约绑定的标准化资源键。
    #[must_use]
    pub const fn key(&self) -> &ResourceKey {
        &self.key
    }

    /// 返回该租约是否声明为阻塞性占用。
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

/// RAII 操作静默闸；存活期间阻止任意命中其作用域的 [`ResourceRegistry::acquire`] 重入，
/// `Drop` 时自动解除静默。
pub struct OperationSilenceGuard {
    guard_id: u64,
    scopes: Vec<ResourceKey>,
    inner: Arc<ResourceRegistryInner>,
}

impl OperationSilenceGuard {
    /// 返回静默闸唯一标识。
    #[must_use]
    pub const fn guard_id(&self) -> u64 {
        self.guard_id
    }

    /// 返回静默闸保护的资源作用域列表。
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

/// 进程级或独立实例的线程安全资源生命周期与驱逐协调器。
///
/// 所有回调（`on_interrupt` / `on_idle_reclaim`）均在释放内部互斥锁后同步执行，
/// 避免回调内释放 [`ResourceLease`] 或查询 [`Self::is_silenced`] 发生自死锁。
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
    /// 创建一个独立的资源协调器实例（适合单元测试或局部隔离场景）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(ResourceRegistryInner::new()),
        }
    }

    /// 获取进程级全局单例资源协调器。
    #[must_use]
    pub fn global() -> &'static Arc<Self> {
        static GLOBAL: OnceLock<Arc<ResourceRegistry>> = OnceLock::new();
        GLOBAL.get_or_init(|| Arc::new(Self::new()))
    }

    /// 注册资源占用者规格；若 `owner_id` 已存在则以新规格覆盖。
    pub fn register_owner(&self, spec: ResourceOwnerSpec) {
        let mut state = self.inner.lock_state();
        state.owners.insert(spec.owner_id.clone(), spec);
    }

    /// 注销指定 `owner_id` 的占用者规格；若此前存在则返回 `true`。
    pub fn unregister_owner(&self, owner_id: &str) -> bool {
        let mut state = self.inner.lock_state();
        state.owners.remove(owner_id).is_some()
    }

    /// 返回当前是否存在注册了空闲回收回调（`on_idle_reclaim`）的占用者。
    #[must_use]
    pub fn has_idle_reclaim_owners(&self) -> bool {
        let state = self.inner.lock_state();
        state
            .owners
            .values()
            .any(|spec| spec.on_idle_reclaim.is_some())
    }

    /// 申请资源占用租约；若 `key` 命中当前任何活跃 [`OperationSilenceGuard`] 则返回 `None` 拒绝重入。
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

    /// 查询指定 `key` 当前是否处于任意活跃 [`OperationSilenceGuard`] 的静默保护范围内。
    #[must_use]
    pub fn is_silenced(&self, key: &ResourceKey) -> bool {
        let state = self.inner.lock_state();
        is_key_silenced_locked(&state, key)
    }

    /// 列出所有命中 `scopes` 的活跃资源租约；若 `scopes` 为空则返回全部活跃租约。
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

    /// 立即同步打断指定 `owner_id` 的占用者（`scopes` 为空表示全量中断）。
    ///
    /// 回调在释放内部锁后于当前线程立即执行，不依赖窗口重绘或事件泵。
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

    /// 立即同步打断所有匹配优先级策略的已注册占用者。
    ///
    /// 当 `include_foreground == false` 时，仅打断 [`ResourceOwnerPriority::BackgroundAutoRelease`]；
    /// 当 `include_foreground == true` 时，同时打断 [`ResourceOwnerPriority::ForegroundInteractive`]。
    pub fn interrupt_scopes(&self, scopes: &[ResourceKey], include_foreground: bool) {
        let callbacks = self.collect_interrupt_callbacks(include_foreground);
        for cb in callbacks {
            cb(scopes);
        }
    }

    /// 原子化执行「先挂静默闸防竞态重入 → 再同步打断所有匹配注册者 → 返回 RAII 闸门」。
    ///
    /// 静默闸在调用中断回调之前即已生效，且构造为 RAII 守卫对象，即使回调发生 panic
    /// 也会随栈展开自动解除静默，杜绝静默闸永久泄漏。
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

    /// 触发所有已注册占用者的空闲回收钩子（传入统一单调时钟时刻 `now`）。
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

/// 受字节预算（`max_bytes`）与空闲存活期（`idle_ttl`）双重管控的通用 LRU 缓存。
///
/// 方便各子系统零样板接入受内存上限与空闲回收约束的解码/纹理/对象缓存。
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
    /// 创建受字节上限与可选空闲 TTL 约束的 LRU 缓存。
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

    /// 返回允许占用的最大字节预算。
    #[must_use]
    pub const fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// 返回可选空闲过期时长。
    #[must_use]
    pub const fn idle_ttl(&self) -> Option<Duration> {
        self.idle_ttl
    }

    /// 返回当前已占用的总字节数。
    #[must_use]
    pub const fn current_bytes(&self) -> usize {
        self.current_bytes
    }

    /// 返回当前缓存条目数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 返回缓存是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 查询条目并刷新其 LRU 访问顺序与最近访问时间戳（使用当前时刻）。
    pub fn get(&mut self, key: &K) -> Option<&V> {
        self.get_at(key, Instant::now())
    }

    /// 使用显式单调时钟 `now` 查询条目并刷新其 LRU 顺序与访问时间戳。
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

    /// 可变查询条目并刷新其 LRU 访问顺序与最近访问时间戳（使用当前时刻）。
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.get_mut_at(key, Instant::now())
    }

    /// 使用显式单调时钟 `now` 可变查询条目并刷新其 LRU 顺序与访问时间戳。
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

    /// 插入或覆盖条目，并在超出 `max_bytes` 时按最久未使用顺序淘汰旧条目。
    ///
    /// 若单条目的 `bytes` 本身超过 `max_bytes`，则不会写入缓存以维持 `current_bytes <= max_bytes`
    /// 不变量，但仍会返回被替换的旧值（若该 `key` 原本存在）。
    pub fn insert(&mut self, key: K, value: V, bytes: usize) -> Option<V> {
        self.insert_at(key, value, bytes, Instant::now())
    }

    /// 使用显式单调时钟 `now` 插入或覆盖条目并执行字节预算淘汰。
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

    /// 移除指定 `key` 的缓存条目并回收其字节计数。
    pub fn remove(&mut self, key: &K) -> Option<V> {
        let entry = self.entries.remove(key)?;
        self.order.remove(&entry.access_seq);
        self.current_bytes = self.current_bytes.saturating_sub(entry.bytes);
        Some(entry.value)
    }

    /// 仅保留满足谓词 `predicate(key, value)` 的条目，其余条目同步释放并扣减字节计数。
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

    /// 按 `idle_ttl` 清理所有在 `now` 时刻已过期的空闲条目，返回实际淘汰条目数。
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

    /// 清空全部缓存条目并将占用字节归零。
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

        // 精确与目录包含匹配
        assert!(win_file.matches_scope(&win_file));
        assert!(win_file.matches_scope(&win_dir));
        assert!(win_file.matches_scope(&drive_root));

        // 兄弟目录不得发生前缀误匹配
        let sibling_file = ResourceKey::new("c:/Media/Clips_Backup/Intro.mp4");
        assert!(!sibling_file.matches_scope(&win_dir));

        // Unix 根路径匹配与大小写保留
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
                // 回调内释放租约绝不能死锁。
                let _ = held_cb.lock().expect("lock lease").take();
                // 静默闸已先于回调生效，尝试重入同一路径必须被拒绝。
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

        // 仅打断后台注册者，前台不受影响。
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

        // 释放静默闸后恢复正常租约申请。
        drop(guard);
        assert!(!registry.is_silenced(&ResourceKey::new("c:/Library/sub/clip.mp4")));
        assert!(
            registry
                .acquire("bg-decoder", ResourceKey::new("c:/Library/new.mp4"), false)
                .is_some()
        );

        // include_foreground = true 时同步打断前台占用者。
        let guard_all = registry.reclaim_and_guard(vec![ResourceKey::new("c:/Library")], true);
        assert_eq!(bg_hits.load(Ordering::SeqCst), 2);
        assert_eq!(fg_hits.load(Ordering::SeqCst), 1);
        drop(guard_all);

        // interrupt_owner 空切片表示全量中断该指定 owner。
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

        // 访问 "a" 刷新最近使用顺序，使 "b" 成为最久未使用项。
        assert_eq!(cache.get_at(&"a", t0 + Duration::from_secs(2)), Some(&1));

        // 插入 40 字节的 "c" 触发预算淘汰，优先驱逐 "b"。
        assert_eq!(
            cache.insert_at("c", 3, 40, t0 + Duration::from_secs(3)),
            None
        );
        assert_eq!(cache.current_bytes(), 80);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get_at(&"b", t0 + Duration::from_secs(4)), None);
        assert_eq!(cache.get_at(&"a", t0 + Duration::from_secs(4)), Some(&1));

        // 超过总预算的单条目拒绝写入，不破坏既有预算不变量。
        assert_eq!(
            cache.insert_at("huge", 99, 120, t0 + Duration::from_secs(4)),
            None
        );
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.current_bytes(), 80);

        // t0 + 13s 时，"c"（最后访问 t0 + 3s）刚好满 10s TTL 被回收，"a"（最后访问 t0 + 4s）保留。
        let evicted = cache.trim_idle(t0 + Duration::from_secs(13));
        assert_eq!(evicted, 1);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.current_bytes(), 40);
        assert_eq!(cache.get_at(&"a", t0 + Duration::from_secs(13)), Some(&1));

        // retain 与 clear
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
