//! 按稳定节点键索引的逐节点控件状态、作用域级冻结（[`ScopedFreeze`]）与挂载保活策略（[`MountPolicy`]）。
//!
//! 拥有局部状态的控件——文本光标、滚动偏移、菜单展开标志——过去不得不
//! 存放在应用自身状态中并按节点 ID 手动分发。[`WidgetStateStore`] 为运行时
//! 提供了统一的状态池：视图只需调用 `use_state::<T>(key)` 即可每帧取回同一值，
//! 而从视图中消失的键会在帧末被*卸载*并释放。
//!
//! 为支持多标签、多页面切换与全窗不透明覆盖层遮蔽期间的无损状态保活，
//! 存储提供按 `scope_id` 索引的作用域级冻结（[`ScopedFreeze`]）与声明式挂载保活
//! 控制器（[`MountPolicyController`]）：
//! - 被冻结作用域内的节点键在休眠期间免于帧末回收，不触发 [`LifecycleEvent::Unmounted`]；
//! - 全窗不透明覆盖层遮蔽复用专用作用域 [`WINDOW_OCCLUSION_FREEZE_SCOPE_ID`]，
//!   关闭覆盖层时仅解冻该作用域，不会误清后台休眠标签页的冻结状态；
//! - 卸载回收遵循 ADR-0062，配合 [`WidgetStateStore::retain_key`] 无损保留
//!   `ScrollPersistence::Persist` 滚动区状态，框架层严禁引入任何磁盘 I/O。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::any::{Any, TypeId};
use std::collections::VecDeque;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ui_state_scope::{PanelStackStore, PopupSizeStore, ReorderLayoutStore};

/// 窗口级不透明覆盖层（`WindowContentOverlay`）遮蔽底层工作区时使用的保留冻结作用域 ID。
pub const WINDOW_OCCLUSION_FREEZE_SCOPE_ID: u64 = u64::MAX;

/// 针对单个节点键报告的生命周期转换。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LifecycleEvent {
    /// 该键本帧被渲染且上一帧未渲染。
    Mounted(u64),
    /// 该键上一帧被渲染而本帧已消失。其状态已被回收。
    Unmounted(u64),
    /// 键盘焦点移至该键。
    Focused(u64),
    /// 键盘焦点离开该键。
    Blurred(u64),
}

impl LifecycleEvent {
    /// 该事件关联的节点键。
    #[must_use]
    pub const fn key(self) -> u64 {
        match self {
            Self::Mounted(key) | Self::Unmounted(key) | Self::Focused(key) | Self::Blurred(key) => {
                key
            }
        }
    }
}

/// 帧末计算出的挂载 / 卸载集合。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LifecycleChanges {
    /// 本帧新出现的键（已排序）。
    pub mounted: Vec<u64>,
    /// 本帧消失并已回收的键（已排序）。
    pub unmounted: Vec<u64>,
}

impl LifecycleChanges {
    /// 本帧是否未产生任何生命周期转换。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mounted.is_empty() && self.unmounted.is_empty()
    }
}

/// 单个作用域的冻结状态与受保护节点键集合。
///
/// 在多标签 / 多页面切离休眠或全窗不透明覆盖层遮蔽期间，按 `scope_id` 独立保护
/// 子树状态不被帧末生命周期回收，且不触发 [`LifecycleEvent::Unmounted`]。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScopedFreeze {
    scope_id: u64,
    active: bool,
    frozen_keys: FxHashSet<u64>,
}

impl ScopedFreeze {
    /// 构造一个新的作用域冻结记录。
    #[must_use]
    fn new(scope_id: u64, active: bool) -> Self {
        Self {
            scope_id,
            active,
            frozen_keys: FxHashSet::default(),
        }
    }

    /// 返回该冻结记录所属的作用域 ID。
    #[must_use]
    pub const fn scope_id(&self) -> u64 {
        self.scope_id
    }

    /// 当前冻结记录是否处于激活态。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// 受该作用域保护的节点键数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.frozen_keys.len()
    }

    /// 受该作用域保护的节点键集合是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frozen_keys.is_empty()
    }

    /// 指定节点键是否受该冻结作用域保护。
    #[must_use]
    pub fn contains(&self, key: u64) -> bool {
        self.active && self.frozen_keys.contains(&key)
    }

    /// 遍历该作用域当前冻结保护的所有节点键。
    pub fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.frozen_keys.iter().copied()
    }
}

/// 页面或标签页内容的挂载与保活生命周期策略。
///
/// 支持作为容器级默认策略，也支持针对单个页面作用域进行覆写。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MountPolicy {
    /// 首屏即挂载，切离后仍保持挂载（适合极轻量表单或需持续响应的视图）。
    Eager,
    /// 首次激活时按需挂载；切离后冻结该页作用域内全部状态（输入光标、折叠态、滚动偏移），
    /// 超出 `max_cached` 上限时按 LRU 淘汰最久未用的休眠页。
    LazyKeepAlive {
        /// 允许保留的最大休眠保活页数量（`None` 表示不设上限，`Some(0)` 表示切离即淘汰）。
        max_cached: Option<usize>,
    },
    /// 首次激活时按需挂载；切离（且退场动画结束）后立即卸载回收非持久化状态，
    /// 仅 `ScrollPersistence::Persist` 键按 ADR-0062 保留。
    LazyUnmount,
}

impl Default for MountPolicy {
    fn default() -> Self {
        Self::LazyKeepAlive { max_cached: None }
    }
}

impl MountPolicy {
    /// 构造 `LazyKeepAlive` 策略。
    #[must_use]
    pub const fn lazy_keep_alive(max_cached: Option<usize>) -> Self {
        Self::LazyKeepAlive { max_cached }
    }

    /// 是否采用首次激活才挂载的懒加载策略。
    #[must_use]
    pub const fn is_lazy(self) -> bool {
        !matches!(self, Self::Eager)
    }

    /// 切离后是否通过作用域冻结保留休眠页状态。
    #[must_use]
    pub const fn keeps_alive(self) -> bool {
        matches!(self, Self::LazyKeepAlive { .. })
    }

    /// 返回 `LazyKeepAlive` 配置的最大休眠缓存上限（其他策略返回 `None`）。
    #[must_use]
    pub const fn max_cached(self) -> Option<usize> {
        match self {
            Self::LazyKeepAlive { max_cached } => max_cached,
            Self::Eager | Self::LazyUnmount => None,
        }
    }
}

/// 单个页面作用域当前的挂载生命周期阶段。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MountPhase {
    /// 尚未首次激活或已被淘汰卸载（不构建视图子树）。
    #[default]
    Unmounted,
    /// 当前处于活跃渲染状态（含 `Eager` 常驻页与退场过渡保护页）。
    Active,
    /// 处于休眠冻结保活状态（跳过布局与绘制，作用域状态在 [`WidgetStateStore`] 中无损保留）。
    Frozen,
}

/// 单次 [`MountPolicyController::sync`] 执行后产生的渲染与生命周期决策结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MountSyncOutcome {
    /// 本帧应参与视图构建的作用域列表（按输入顺序排列，包含活跃页、`Eager` 页与退场过渡页）。
    pub render_scopes: Vec<u64>,
    /// 本次新进入休眠冻结状态的作用域列表。
    pub frozen_scopes: Vec<u64>,
    /// 本次从休眠冻结状态恢复为活跃的作用域列表。
    pub thawed_scopes: Vec<u64>,
    /// 本次因 `LazyUnmount`、页面移除或超出 `max_cached` LRU 上限而被淘汰卸载的作用域列表。
    pub evicted_scopes: Vec<u64>,
}

impl MountSyncOutcome {
    /// 本次同步是否未产生任何冻结、恢复或淘汰变更。
    #[must_use]
    pub fn is_steady(&self) -> bool {
        self.frozen_scopes.is_empty()
            && self.thawed_scopes.is_empty()
            && self.evicted_scopes.is_empty()
    }
}

/// 基于 [`MountPolicy`] 与 LRU 淘汰策略的作用域挂载生命周期控制器。
///
/// 与 [`WidgetStateStore`] 的 [`ScopedFreeze`] 能力协同工作，用于驱动多标签页与
/// 导航视图内容切换宿主的按需挂载、休眠冻结、无损恢复与有界缓存淘汰。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MountPolicyController {
    default_policy: MountPolicy,
    overrides: FxHashMap<u64, MountPolicy>,
    mounted_scopes: FxHashSet<u64>,
    active_scopes: FxHashSet<u64>,
    /// 休眠冻结作用域的 LRU 队列（队首为最久未用，队尾为最近切离）。
    lru_frozen: VecDeque<u64>,
}

impl MountPolicyController {
    /// 以指定的容器级默认策略创建控制器。
    #[must_use]
    pub fn new(default_policy: MountPolicy) -> Self {
        Self {
            default_policy,
            overrides: FxHashMap::default(),
            mounted_scopes: FxHashSet::default(),
            active_scopes: FxHashSet::default(),
            lru_frozen: VecDeque::new(),
        }
    }

    /// 返回当前容器级默认挂载策略。
    #[must_use]
    pub const fn default_policy(&self) -> MountPolicy {
        self.default_policy
    }

    /// 更新容器级默认挂载策略（将在下次 [`Self::sync`] 时生效）。
    pub fn set_default_policy(&mut self, policy: MountPolicy) {
        self.default_policy = policy;
    }

    /// 为指定作用域设置单页覆写策略。
    pub fn set_scope_policy(&mut self, scope_id: u64, policy: MountPolicy) {
        self.overrides.insert(scope_id, policy);
    }

    /// 清除指定作用域的单页覆写策略，恢复继承容器默认策略。
    pub fn clear_scope_policy(&mut self, scope_id: u64) {
        self.overrides.remove(&scope_id);
    }

    /// 解析指定作用域当前生效的 [`MountPolicy`]。
    #[must_use]
    pub fn effective_policy(&self, scope_id: u64) -> MountPolicy {
        self.overrides
            .get(&scope_id)
            .copied()
            .unwrap_or(self.default_policy)
    }

    /// 查询指定作用域当前的挂载生命周期阶段。
    #[must_use]
    pub fn phase(&self, scope_id: u64) -> MountPhase {
        if self.active_scopes.contains(&scope_id) {
            MountPhase::Active
        } else if self.lru_frozen.contains(&scope_id) {
            MountPhase::Frozen
        } else {
            MountPhase::Unmounted
        }
    }

    /// 指定作用域当前是否处于已挂载状态（包含活跃态与休眠冻结态）。
    #[must_use]
    pub fn is_mounted(&self, scope_id: u64) -> bool {
        self.mounted_scopes.contains(&scope_id)
    }

    /// 指定作用域当前是否处于休眠冻结保活状态。
    #[must_use]
    pub fn is_frozen(&self, scope_id: u64) -> bool {
        self.lru_frozen.contains(&scope_id)
    }

    /// 当前处于休眠冻结保活状态的作用域数量。
    #[must_use]
    pub fn frozen_count(&self) -> usize {
        self.lru_frozen.len()
    }

    /// 按从最久未用（LRU）到最近使用（MRU）的顺序返回当前休眠冻结的作用域列表。
    #[must_use]
    pub fn frozen_lru_order(&self) -> Vec<u64> {
        self.lru_frozen.iter().copied().collect()
    }

    /// 按当前可用作用域列表、激活作用域与可选退场过渡作用域，同步冻结状态并执行 LRU 淘汰。
    ///
    /// - `all_scopes`：当前容器内所有合法页面作用域 ID；
    /// - `active_scope`：当前激活页作用域 ID；
    /// - `exiting_scope`：正在执行 `DualSlide` / `CrossFade` 退场动画的旧页作用域 ID（动画结束前免于冻结或卸载）；
    /// - `store`：关联的 [`WidgetStateStore`]，用于执行作用域冻结、解冻与释放。
    pub fn sync(
        &mut self,
        all_scopes: &[u64],
        active_scope: Option<u64>,
        exiting_scope: Option<u64>,
        store: &mut WidgetStateStore,
    ) -> MountSyncOutcome {
        let mut outcome = MountSyncOutcome::default();
        let mut present_scopes = FxHashSet::default();
        for &scope_id in all_scopes {
            present_scopes.insert(scope_id);
        }

        // 先回收已从容器移除的作用域（例如关闭的标签页）。
        let removed_scopes: Vec<u64> = self
            .mounted_scopes
            .iter()
            .copied()
            .filter(|id| !present_scopes.contains(id))
            .collect();
        for scope_id in removed_scopes {
            self.mounted_scopes.remove(&scope_id);
            self.active_scopes.remove(&scope_id);
            self.overrides.remove(&scope_id);
            Self::remove_from_lru(&mut self.lru_frozen, scope_id);
            store.release_scope(scope_id);
            outcome.evicted_scopes.push(scope_id);
        }

        self.active_scopes.clear();
        let mut seen = FxHashSet::default();

        for &scope_id in all_scopes {
            if !seen.insert(scope_id) {
                continue;
            }
            let policy = self.effective_policy(scope_id);
            let is_active = active_scope == Some(scope_id);
            let is_exiting = exiting_scope == Some(scope_id) && !is_active;

            if is_active {
                self.mounted_scopes.insert(scope_id);
                self.active_scopes.insert(scope_id);
                if Self::remove_from_lru(&mut self.lru_frozen, scope_id)
                    || store.is_scope_frozen(scope_id)
                {
                    store.thaw_scope(scope_id);
                    outcome.thawed_scopes.push(scope_id);
                }
                outcome.render_scopes.push(scope_id);
                continue;
            }

            if is_exiting {
                // 退场动画期间仅对已挂载页面保持渲染保护，未挂载的页面不因退场而被强行挂载。
                if self.mounted_scopes.contains(&scope_id) {
                    self.active_scopes.insert(scope_id);
                    if Self::remove_from_lru(&mut self.lru_frozen, scope_id) {
                        store.thaw_scope(scope_id);
                        outcome.thawed_scopes.push(scope_id);
                    }
                    outcome.render_scopes.push(scope_id);
                }
                continue;
            }

            match policy {
                MountPolicy::Eager => {
                    self.mounted_scopes.insert(scope_id);
                    self.active_scopes.insert(scope_id);
                    if Self::remove_from_lru(&mut self.lru_frozen, scope_id) {
                        store.thaw_scope(scope_id);
                        outcome.thawed_scopes.push(scope_id);
                    }
                    outcome.render_scopes.push(scope_id);
                }
                MountPolicy::LazyKeepAlive { max_cached } => {
                    if !self.mounted_scopes.contains(&scope_id) {
                        // 首次激活前保持未挂载，不触发任何视图构建或状态分配。
                        continue;
                    }
                    if max_cached == Some(0) {
                        // 显式指定零缓存上限时，切离后直接淘汰回收。
                        self.mounted_scopes.remove(&scope_id);
                        Self::remove_from_lru(&mut self.lru_frozen, scope_id);
                        store.release_scope(scope_id);
                        outcome.evicted_scopes.push(scope_id);
                    } else if !self.lru_frozen.contains(&scope_id) {
                        store.freeze_scope(scope_id);
                        self.lru_frozen.push_back(scope_id);
                        outcome.frozen_scopes.push(scope_id);
                    }
                }
                MountPolicy::LazyUnmount => {
                    if self.mounted_scopes.remove(&scope_id) {
                        Self::remove_from_lru(&mut self.lru_frozen, scope_id);
                        store.release_scope(scope_id);
                        outcome.evicted_scopes.push(scope_id);
                    }
                }
            }
        }

        // 执行休眠保活池的 LRU 上限淘汰。
        if let Some(limit) = self.resolve_cache_limit() {
            while self.lru_frozen.len() > limit {
                if let Some(evicted_id) = self.lru_frozen.pop_front() {
                    self.mounted_scopes.remove(&evicted_id);
                    store.release_scope(evicted_id);
                    outcome.frozen_scopes.retain(|&id| id != evicted_id);
                    outcome.evicted_scopes.push(evicted_id);
                }
            }
        }

        outcome
    }

    /// 手动淘汰并卸载指定作用域（如用户关闭标签页或内存紧张释放休眠缓存）。
    ///
    /// 返回该作用域此前是否处于已挂载状态。
    pub fn evict_scope(&mut self, scope_id: u64, store: &mut WidgetStateStore) -> bool {
        let was_mounted = self.mounted_scopes.remove(&scope_id);
        self.active_scopes.remove(&scope_id);
        Self::remove_from_lru(&mut self.lru_frozen, scope_id);
        store.release_scope(scope_id);
        was_mounted
    }

    /// 清空全部休眠冻结中的作用域，返回被淘汰的作用域 ID 列表（按 LRU 顺序）。
    pub fn clear_frozen(&mut self, store: &mut WidgetStateStore) -> Vec<u64> {
        let mut evicted = Vec::with_capacity(self.lru_frozen.len());
        while let Some(scope_id) = self.lru_frozen.pop_front() {
            self.mounted_scopes.remove(&scope_id);
            store.release_scope(scope_id);
            evicted.push(scope_id);
        }
        evicted
    }

    fn resolve_cache_limit(&self) -> Option<usize> {
        if let MountPolicy::LazyKeepAlive {
            max_cached: Some(limit),
        } = self.default_policy
        {
            return Some(limit);
        }
        let mut min_override: Option<usize> = None;
        for &scope_id in &self.lru_frozen {
            if let MountPolicy::LazyKeepAlive {
                max_cached: Some(limit),
            } = self.effective_policy(scope_id)
            {
                min_override = Some(match min_override {
                    Some(current) => current.min(limit),
                    None => limit,
                });
            }
        }
        min_override
    }

    fn remove_from_lru(queue: &mut VecDeque<u64>, scope_id: u64) -> bool {
        if let Some(pos) = queue.iter().position(|&id| id == scope_id) {
            let _ = queue.remove(pos);
            true
        } else {
            false
        }
    }
}

/// 运行时持有的局部控件状态池。
///
/// 每个 `(node key, type)` 对对应一个值：同一节点可同时保存 `ScrollState` 与
/// `Spring` 而互不覆盖；同时支持按 `scope_id` 独立冻结与无损恢复子树状态。
#[derive(Default)]
pub struct WidgetStateStore {
    entries: FxHashMap<(u64, TypeId), Box<dyn Any + Send + Sync>>,
    visited: FxHashSet<u64>,
    mounted_last_frame: FxHashSet<u64>,
    /// 本帧正在构建中的嵌套作用域栈。
    active_scope_stack: Vec<u64>,
    /// 本帧内各活跃作用域实际访问到的节点键集合。
    scope_visited: FxHashMap<u64, FxHashSet<u64>>,
    /// 各作用域最近一次活跃帧记录的节点键归属快照。
    scope_keys: FxHashMap<u64, FxHashSet<u64>>,
    /// 按 `scope_id` 索引的作用域级冻结映射（含全窗遮蔽专用作用域 [`WINDOW_OCCLUSION_FREEZE_SCOPE_ID`]）。
    scoped_freezes: FxHashMap<u64, ScopedFreeze>,
    occluding_last_frame: bool,
    /// 子树记忆化捕获期间记录的状态访问键日志（支持嵌套共享缓冲）。
    touch_log: Vec<u64>,
    /// 当前活跃的子树记忆化捕获深度（大于 0 时向 `touch_log` 追加键）。
    touch_capture_depth: u32,
    /// 按四级 `UiStateScope` 分层托管的弹窗期望尺寸存储（ADR-0118，与 `release_scope` 级联联动）。
    popup_sizes: PopupSizeStore,
    /// 按四级 `UiStateScope` 分层托管的控件排序布局覆盖层存储（ADR-0125，与 `release_scope` 级联联动）。
    reorder_layouts: ReorderLayoutStore,
    /// 按四级 `UiStateScope` 分层托管的垂直面板栈强类型状态存储（ADR-0138，与 `release_scope` 级联联动）。
    panel_stacks: PanelStackStore,
}

impl core::fmt::Debug for WidgetStateStore {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("WidgetStateStore")
            .field("entries", &self.entries.len())
            .field("visited", &self.visited.len())
            .field("mounted_last_frame", &self.mounted_last_frame.len())
            .field("active_scope_depth", &self.active_scope_stack.len())
            .field("tracked_scopes", &self.scope_keys.len())
            .field("scoped_freezes", &self.scoped_freezes.len())
            .field("occluding_last_frame", &self.occluding_last_frame)
            .field("popup_sizes_persistent", &self.popup_sizes.persistent_len())
            .field("popup_sizes_session", &self.popup_sizes.session_len())
            .field(
                "reorder_layouts_persistent",
                &self.reorder_layouts.persistent_len(),
            )
            .field(
                "reorder_layouts_session",
                &self.reorder_layouts.session_len(),
            )
            .field(
                "panel_stacks_persistent",
                &self.panel_stacks.persistent_len(),
            )
            .field("panel_stacks_session", &self.panel_stacks.session_len())
            .finish()
    }
}

impl WidgetStateStore {
    /// 创建空存储。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    fn record_visited(&mut self, key: u64) {
        self.visited.insert(key);
        if self.touch_capture_depth > 0 {
            self.touch_log.push(key);
        }
        for &scope_id in &self.active_scope_stack {
            self.scope_visited.entry(scope_id).or_default().insert(key);
        }
    }

    /// 进入指定作用域，后续本帧内访问的节点键将自动归属于该作用域（支持嵌套）。
    pub fn enter_scope(&mut self, scope_id: u64) {
        self.active_scope_stack.push(scope_id);
        self.scope_visited.entry(scope_id).or_default();
    }

    /// 退出指定作用域。
    pub fn exit_scope(&mut self, scope_id: u64) {
        if self.active_scope_stack.last().copied() == Some(scope_id) {
            let _ = self.active_scope_stack.pop();
        } else if let Some(pos) = self
            .active_scope_stack
            .iter()
            .rposition(|&id| id == scope_id)
        {
            let _ = self.active_scope_stack.remove(pos);
        }
    }

    /// 在指定作用域上下文中执行闭包，并在结束时自动退出该作用域。
    pub fn with_scope<R>(&mut self, scope_id: u64, f: impl FnOnce(&mut Self) -> R) -> R {
        self.enter_scope(scope_id);
        let result = f(self);
        self.exit_scope(scope_id);
        result
    }

    /// 返回当前作用域栈顶 ID（若不在任何作用域内则为 `None`）。
    #[must_use]
    pub fn active_scope(&self) -> Option<u64> {
        self.active_scope_stack.last().copied()
    }

    /// 显式将某个节点键登记到指定作用域，供后续 [`Self::freeze_scope`] 使用。
    pub fn register_scope_key(&mut self, scope_id: u64, key: u64) {
        self.scope_keys.entry(scope_id).or_default().insert(key);
    }

    /// 只读查看指定作用域当前记录的归属节点键集合。
    #[must_use]
    pub fn scope_keys(&self, scope_id: u64) -> Option<&FxHashSet<u64>> {
        self.scope_keys.get(&scope_id)
    }

    /// 冻结指定作用域内所有当前活跃或已挂载的节点键，使其在后续帧免于回收且不触发
    /// [`LifecycleEvent::Unmounted`]。
    ///
    /// 对已处于激活冻结态的同一作用域重复调用是幂等的，不会丢失已冻结键。
    /// 返回该作用域当前冻结保护的键数量。
    pub fn freeze_scope(&mut self, scope_id: u64) -> usize {
        let mut candidate_keys: Vec<u64> = Vec::new();
        if let Some(keys) = self.scope_visited.get(&scope_id) {
            candidate_keys.extend(keys.iter().copied());
        }
        if let Some(keys) = self.scope_keys.get(&scope_id) {
            candidate_keys.extend(keys.iter().copied());
        }

        let freeze = self
            .scoped_freezes
            .entry(scope_id)
            .or_insert_with(|| ScopedFreeze::new(scope_id, true));
        freeze.active = true;
        let mut newly_frozen = Vec::new();
        for key in candidate_keys {
            if (self.mounted_last_frame.contains(&key) || self.visited.contains(&key))
                && freeze.frozen_keys.insert(key)
            {
                newly_frozen.push(key);
            }
        }
        let frozen_count = freeze.len();
        for key in newly_frozen {
            self.snap_frozen_pane_animations(key);
        }
        frozen_count
    }

    /// 显式将一组节点键冻结到指定作用域中，返回该作用域当前冻结保护的键数量。
    pub fn freeze_scope_keys<I>(&mut self, scope_id: u64, keys: I) -> usize
    where
        I: IntoIterator<Item = u64>,
    {
        let scope_entry = self.scope_keys.entry(scope_id).or_default();
        let freeze = self
            .scoped_freezes
            .entry(scope_id)
            .or_insert_with(|| ScopedFreeze::new(scope_id, true));
        freeze.active = true;
        let mut newly_frozen = Vec::new();
        for key in keys {
            scope_entry.insert(key);
            if (self.mounted_last_frame.contains(&key) || self.visited.contains(&key))
                && freeze.frozen_keys.insert(key)
            {
                newly_frozen.push(key);
            }
        }
        let frozen_count = freeze.len();
        for key in newly_frozen {
            self.snap_frozen_pane_animations(key);
        }
        frozen_count
    }

    /// 将刚切入后台冻结态的面板/抽屉动画立即吸附至终态，防止后台页空转（ADR-0107 / ADR-0110）。
    fn snap_frozen_pane_animations(&mut self, key: u64) {
        if let Some(st) =
            self.get_mut::<crate::collapsible_split_pane::CollapsiblePaneRuntimeState>(key)
        {
            st.snap_to_target();
        }
        if let Some(drawer) = self.get_mut::<unbound_widgets::DrawerState>(key) {
            if drawer.is_animating() {
                drawer.snap_to(drawer.target() >= 0.5);
            }
        }
    }

    /// 解除指定作用域的冻结保护（保留其归属键快照以便恢复渲染）。
    ///
    /// 返回该作用域此前是否处于激活冻结态。
    pub fn thaw_scope(&mut self, scope_id: u64) -> bool {
        self.scoped_freezes
            .remove(&scope_id)
            .is_some_and(|freeze| freeze.active)
    }

    /// 释放指定作用域的冻结保护、清除其归属快照，并同步级联回收该作用域下全部
    /// [`crate::ui_state_scope::UiStateScope::Scoped`] 弹窗期望尺寸记录。
    ///
    /// 返回值**仅统计** `scoped_freezes` 中此前处于冻结保护的键数量（不包含 `popup_sizes`
    /// 回收的弹窗条目数，即使返回 `0` 也同样完成了 `Scoped` 弹窗尺寸的级联清理）。
    /// 其余控件状态条目留待帧末 [`Self::end_frame`] 按常规生命周期结算：
    /// 非持久化键将触发 [`LifecycleEvent::Unmounted`] 并被回收，而经 [`Self::retain_key`]
    /// 保留的 ADR-0062 `ScrollPersistence::Persist` 滚动区状态仍可无损保留。
    pub fn release_scope(&mut self, scope_id: u64) -> usize {
        self.scope_keys.remove(&scope_id);
        self.scope_visited.remove(&scope_id);
        let _ = self.popup_sizes.release_scope(scope_id);
        let _ = self.reorder_layouts.release_scope(scope_id);
        let _ = self.panel_stacks.release_scope(scope_id);
        self.scoped_freezes
            .remove(&scope_id)
            .map_or(0, |freeze| freeze.len())
    }

    /// 只读访问按四级 [`crate::ui_state_scope::UiStateScope`] 托管的弹窗期望尺寸存储。
    #[must_use]
    pub const fn popup_sizes(&self) -> &PopupSizeStore {
        &self.popup_sizes
    }

    /// 可变访问按四级 [`crate::ui_state_scope::UiStateScope`] 托管的弹窗期望尺寸存储。
    pub const fn popup_sizes_mut(&mut self) -> &mut PopupSizeStore {
        &mut self.popup_sizes
    }

    /// 只读访问按四级 [`crate::ui_state_scope::UiStateScope`] 托管的排序布局存储（ADR-0125）。
    #[must_use]
    pub const fn reorder_layouts(&self) -> &ReorderLayoutStore {
        &self.reorder_layouts
    }

    /// 可变访问按四级 [`crate::ui_state_scope::UiStateScope`] 托管的排序布局存储（ADR-0125）。
    pub const fn reorder_layouts_mut(&mut self) -> &mut ReorderLayoutStore {
        &mut self.reorder_layouts
    }

    /// 查询持久化排序布局是否存在尚未消费的变更脏标（ADR-0125）。
    #[must_use]
    pub const fn is_persisted_reorder_dirty(&self) -> bool {
        self.reorder_layouts.is_persistent_dirty()
    }

    /// 消费并返回持久化排序布局脏标（读取后重置为 `false`，ADR-0125）。
    #[must_use]
    pub fn take_persisted_reorder_dirty(&mut self) -> bool {
        self.reorder_layouts.take_persistent_dirty()
    }

    /// 返回持久化排序布局单调递增版本号（ADR-0125）。
    #[must_use]
    pub const fn persisted_reorder_revision(&self) -> u64 {
        self.reorder_layouts.persistent_revision()
    }

    /// 只读访问按四级 [`crate::ui_state_scope::UiStateScope`] 托管的面板栈状态存储（ADR-0138）。
    #[must_use]
    pub const fn panel_stacks(&self) -> &PanelStackStore {
        &self.panel_stacks
    }

    /// 可变访问按四级 [`crate::ui_state_scope::UiStateScope`] 托管的面板栈状态存储（ADR-0138）。
    pub const fn panel_stacks_mut(&mut self) -> &mut PanelStackStore {
        &mut self.panel_stacks
    }

    /// 查询持久化面板栈状态是否存在尚未消费的变更脏标（ADR-0138）。
    #[must_use]
    pub const fn is_persisted_panel_stacks_dirty(&self) -> bool {
        self.panel_stacks.is_persistent_dirty()
    }

    /// 消费并返回持久化面板栈状态脏标（读取后重置为 `false`，ADR-0138）。
    #[must_use]
    pub fn take_persisted_panel_stacks_dirty(&mut self) -> bool {
        self.panel_stacks.take_persistent_dirty()
    }

    /// 返回持久化面板栈状态单调递增版本号（ADR-0138）。
    #[must_use]
    pub const fn persisted_panel_stacks_revision(&self) -> u64 {
        self.panel_stacks.persistent_revision()
    }

    /// 判断指定作用域当前是否处于激活冻结态。
    #[must_use]
    pub fn is_scope_frozen(&self, scope_id: u64) -> bool {
        self.scoped_freezes
            .get(&scope_id)
            .is_some_and(ScopedFreeze::is_active)
    }

    /// 只读访问指定作用域的冻结记录。
    #[must_use]
    pub fn scoped_freeze(&self, scope_id: u64) -> Option<&ScopedFreeze> {
        self.scoped_freezes.get(&scope_id)
    }

    /// 当前处于激活态的作用域级冻结数量。
    #[must_use]
    pub fn frozen_scope_count(&self) -> usize {
        self.scoped_freezes
            .values()
            .filter(|freeze| freeze.is_active())
            .count()
    }

    /// 判断指定节点键当前是否受任意一个激活的作用域冻结保护。
    #[must_use]
    pub fn is_key_frozen(&self, key: u64) -> bool {
        self.scoped_freezes
            .values()
            .any(|freeze| freeze.contains(key))
    }

    /// 获取 `key` 的状态，首次使用时通过 `T::default()` 创建并标记为已访问，
    /// 以保持本帧挂载状态。
    pub fn use_state<T: Default + Send + Sync + 'static>(&mut self, key: u64) -> &mut T {
        self.record_visited(key);
        self.entry(key)
    }

    /// 获取 `key` 的状态，首次使用时通过 `init()` 创建并标记为已访问，
    /// 以保持本帧挂载状态。
    pub fn use_state_or_init<T: Send + Sync + 'static>(
        &mut self,
        key: u64,
        init: impl FnOnce() -> T,
    ) -> &mut T {
        self.record_visited(key);
        let boxed = self
            .entries
            .entry((key, TypeId::of::<T>()))
            .or_insert_with(|| Box::new(init()));
        let Some(value) = boxed.downcast_mut::<T>() else {
            unreachable!("state entry is always stored under its own TypeId");
        };
        value
    }

    /// 显式保留指定键在本帧的活跃状态，防止帧末生命周期回收将其移除（如切离标签页的持久化滚动区）。
    pub fn retain_key(&mut self, key: u64) {
        self.record_visited(key);
    }

    /// 开始一次子树记忆化状态触及捕获，返回当前日志起点偏移。
    pub fn begin_touch_capture(&mut self) -> usize {
        self.touch_capture_depth = self.touch_capture_depth.saturating_add(1);
        self.touch_log.len()
    }

    /// 结束一次子树记忆化状态触及捕获，返回 `[start..]` 期间触及的去重键列表。
    pub fn end_touch_capture(&mut self, start: usize) -> Vec<u64> {
        let mut keys = Vec::new();
        if start < self.touch_log.len() {
            keys.extend_from_slice(&self.touch_log[start..]);
            keys.sort_unstable();
            keys.dedup();
        }
        self.touch_capture_depth = self.touch_capture_depth.saturating_sub(1);
        if self.touch_capture_depth == 0 {
            self.touch_log.clear();
        }
        keys
    }

    /// 读取当前捕获栈深度与日志长度（供错误边界 panic 回滚恢复）。
    #[must_use]
    pub(crate) fn touch_capture_state(&self) -> (u32, usize) {
        (self.touch_capture_depth, self.touch_log.len())
    }

    /// 恢复错误边界捕获的状态触及日志位置。
    pub(crate) fn restore_touch_capture_state(&mut self, state: (u32, usize)) {
        self.touch_capture_depth = state.0;
        if self.touch_capture_depth == 0 {
            self.touch_log.clear();
        } else {
            self.touch_log.truncate(state.1);
        }
    }

    /// 若存在，则读取 `(key, T)` 的状态。
    #[must_use]
    pub fn get<T: 'static>(&self, key: u64) -> Option<&T> {
        self.entries
            .get(&(key, TypeId::of::<T>()))
            .and_then(|boxed| boxed.downcast_ref::<T>())
    }

    /// 若存在，则可变访问 `(key, T)` 的状态。
    pub fn get_mut<T: 'static>(&mut self, key: u64) -> Option<&mut T> {
        self.entries
            .get_mut(&(key, TypeId::of::<T>()))
            .and_then(|boxed| boxed.downcast_mut::<T>())
    }

    /// 插入或替换 `(key, T)` 的状态。
    pub fn insert_state<T: Send + Sync + 'static>(&mut self, key: u64, value: T) {
        self.record_visited(key);
        self.entries
            .insert((key, TypeId::of::<T>()), Box::new(value));
    }

    /// 移除并返回 `(key, T)` 的状态。
    pub fn remove_state<T: 'static>(&mut self, key: u64) -> Option<T> {
        self.entries
            .remove(&(key, TypeId::of::<T>()))
            .and_then(|boxed| boxed.downcast::<T>().ok().map(|b| *b))
    }

    /// 获取 `key` 的状态但不将其标记为已访问。
    ///
    /// 事件归约在帧间运行；此处触及的键不应计为已渲染，
    /// 否则已移除的控件将永远不会被卸载。
    pub fn entry<T: Default + Send + Sync + 'static>(&mut self, key: u64) -> &mut T {
        let boxed = self
            .entries
            .entry((key, TypeId::of::<T>()))
            .or_insert_with(|| Box::<T>::default());
        let Some(value) = boxed.downcast_mut::<T>() else {
            unreachable!("state entry is always stored under its own TypeId");
        };
        value
    }

    /// 开始记录本帧触及的键。
    pub fn begin_frame(&mut self) {
        self.visited.clear();
        self.touch_log.clear();
        self.touch_capture_depth = 0;
        self.active_scope_stack.clear();
        self.scope_visited.clear();
    }

    /// 结束本帧：报告挂载 / 卸载差集并回收已消失键的状态。
    pub fn end_frame(&mut self) -> LifecycleChanges {
        self.end_frame_with_occlusion(false)
    }

    /// 结束本帧，支持在不透明窗口内容覆盖层遮蔽底层工作区期间执行遮蔽态状态冻结（Occlusion State Freeze），
    /// 并同时尊重所有独立注册的 [`ScopedFreeze`] 作用域级冻结保护。
    pub fn end_frame_with_occlusion(&mut self, occluding_background: bool) -> LifecycleChanges {
        // 将本帧实际进入过的作用域访问集刷新为最新归属快照。
        for (scope_id, keys) in self.scope_visited.drain() {
            self.scope_keys.insert(scope_id, keys);
        }

        if occluding_background {
            if !self.occluding_last_frame {
                let occlusion_freeze = self
                    .scoped_freezes
                    .entry(WINDOW_OCCLUSION_FREEZE_SCOPE_ID)
                    .or_insert_with(|| ScopedFreeze::new(WINDOW_OCCLUSION_FREEZE_SCOPE_ID, true));
                occlusion_freeze.active = true;
                for &key in self.mounted_last_frame.difference(&self.visited) {
                    occlusion_freeze.frozen_keys.insert(key);
                }
            }
            if let Some(occlusion_freeze) = self
                .scoped_freezes
                .get_mut(&WINDOW_OCCLUSION_FREEZE_SCOPE_ID)
            {
                for &key in &self.visited {
                    occlusion_freeze.frozen_keys.remove(&key);
                }
            }
            self.occluding_last_frame = true;
        } else {
            // 仅解冻全窗遮蔽专用作用域，绝不影响其他后台保活页面的 ScopedFreeze。
            self.scoped_freezes
                .remove(&WINDOW_OCCLUSION_FREEZE_SCOPE_ID);
            self.occluding_last_frame = false;
        }

        let mut mounted: Vec<u64> = self
            .visited
            .difference(&self.mounted_last_frame)
            .copied()
            .collect();
        let mut unmounted: Vec<u64> = self
            .mounted_last_frame
            .difference(&self.visited)
            .filter(|&&key| !self.is_key_frozen(key))
            .copied()
            .collect();
        mounted.sort_unstable();
        unmounted.sort_unstable();

        if !unmounted.is_empty() {
            self.entries
                .retain(|(key, _), _| unmounted.binary_search(key).is_err());
            for &key in &unmounted {
                let _ = self.popup_sizes.clear_ephemeral(key);
                let _ = self.reorder_layouts.clear_ephemeral(key);
                let _ = self.panel_stacks.clear_ephemeral(key);
            }
        }

        self.mounted_last_frame.clone_from(&self.visited);
        for freeze in self.scoped_freezes.values() {
            if freeze.is_active() {
                self.mounted_last_frame
                    .extend(freeze.frozen_keys.iter().copied());
            }
        }

        LifecycleChanges { mounted, unmounted }
    }

    /// 丢弃为 `key` 存储的所有值。
    pub fn remove(&mut self, key: u64) {
        self.entries.retain(|(entry_key, _), _| *entry_key != key);
        let _ = self.popup_sizes.clear_ephemeral(key);
        let _ = self.reorder_layouts.clear_ephemeral(key);
        let _ = self.panel_stacks.clear_ephemeral(key);
        self.visited.remove(&key);
        self.mounted_last_frame.remove(&key);
        for keys in self.scope_visited.values_mut() {
            keys.remove(&key);
        }
        for keys in self.scope_keys.values_mut() {
            keys.remove(&key);
        }
        for freeze in self.scoped_freezes.values_mut() {
            freeze.frozen_keys.remove(&key);
        }
    }

    /// 当前持有的 `(key, type)` 值数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 存储是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MountPhase, MountPolicy, MountPolicyController, WINDOW_OCCLUSION_FREEZE_SCOPE_ID,
        WidgetStateStore,
    };

    #[derive(Debug, Default, PartialEq, Eq)]
    struct ScrollState {
        offset: i32,
    }

    #[derive(Debug, Default, PartialEq, Eq)]
    struct Spring {
        value: i32,
    }

    #[derive(Debug, Default, PartialEq, Eq)]
    struct TextCursor {
        column: usize,
    }

    #[test]
    fn state_survives_across_frames_for_the_same_key() {
        let mut store = WidgetStateStore::new();
        store.begin_frame();
        store.use_state::<ScrollState>(7).offset = 40;
        assert_eq!(store.end_frame().mounted, vec![7]);

        store.begin_frame();
        assert_eq!(store.use_state::<ScrollState>(7).offset, 40);
        let changes = store.end_frame();
        assert!(changes.is_empty(), "the key stayed mounted");
    }

    #[test]
    fn a_key_may_hold_two_different_types() {
        let mut store = WidgetStateStore::new();
        store.use_state::<ScrollState>(1).offset = 3;
        store.use_state::<Spring>(1).value = 9;
        assert_eq!(store.len(), 2);
        assert_eq!(store.use_state::<ScrollState>(1).offset, 3);
        assert_eq!(store.use_state::<Spring>(1).value, 9);
    }

    #[test]
    fn mounting_and_unmounting_are_reported_once() {
        let mut store = WidgetStateStore::new();
        store.begin_frame();
        store.use_state::<ScrollState>(1);
        store.use_state::<ScrollState>(2);
        let changes = store.end_frame();
        assert_eq!(changes.mounted, vec![1, 2]);
        assert!(changes.unmounted.is_empty());

        store.begin_frame();
        store.use_state::<ScrollState>(1);
        let changes = store.end_frame();
        assert!(changes.mounted.is_empty());
        assert_eq!(changes.unmounted, vec![2]);
        assert_eq!(store.len(), 1, "the unmounted state was reclaimed");
    }

    #[test]
    fn entry_does_not_mark_the_key_as_visited() {
        let mut store = WidgetStateStore::new();
        store.begin_frame();
        store.entry::<ScrollState>(5);
        let changes = store.end_frame();
        assert!(
            changes.mounted.is_empty(),
            "an unvisited key is not mounted"
        );
    }

    #[test]
    fn occlusion_freezes_workspace_state_while_overlay_keys_lifecycle_normally() {
        let mut store = WidgetStateStore::new();

        store.begin_frame();
        store.use_state::<ScrollState>(10).offset = 640;
        store.use_state::<ScrollState>(20).offset = 12;
        let c1 = store.end_frame_with_occlusion(false);
        assert_eq!(c1.mounted, vec![10, 20]);
        assert!(c1.unmounted.is_empty());

        store.begin_frame();
        let _ = store.use_state::<ScrollState>(20);
        store.use_state::<ScrollState>(30).offset = 99;
        let c2 = store.end_frame_with_occlusion(true);
        assert_eq!(c2.mounted, vec![30]);
        assert!(c2.unmounted.is_empty());
        assert!(store.is_scope_frozen(WINDOW_OCCLUSION_FREEZE_SCOPE_ID));
        assert_eq!(store.get::<ScrollState>(10).map(|s| s.offset), Some(640));

        store.begin_frame();
        let _ = store.use_state::<ScrollState>(20);
        let c3 = store.end_frame_with_occlusion(true);
        assert!(c3.mounted.is_empty());
        assert_eq!(c3.unmounted, vec![30]);
        assert_eq!(store.get::<ScrollState>(10).map(|s| s.offset), Some(640));
        assert!(store.get::<ScrollState>(30).is_none());

        store.begin_frame();
        let restored = store.use_state::<ScrollState>(10).offset;
        let _ = store.use_state::<ScrollState>(20);
        let c4 = store.end_frame_with_occlusion(false);
        assert_eq!(restored, 640);
        assert!(!store.is_scope_frozen(WINDOW_OCCLUSION_FREEZE_SCOPE_ID));
        assert!(c4.mounted.is_empty());
        assert!(c4.unmounted.is_empty());
    }

    #[test]
    fn a_frame_with_no_view_unmounts_nothing_when_skipped() {
        let mut store = WidgetStateStore::new();
        store.begin_frame();
        store.use_state::<ScrollState>(3);
        store.end_frame();
        // 被跳过的帧根本不会调用 begin/end，因此该键得以保留。
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn scoped_freeze_preserves_independent_tabs_without_lifecycle_churn() {
        const TAB_A: u64 = 100;
        const TAB_B: u64 = 200;

        let mut store = WidgetStateStore::new();

        // 第 1 帧：渲染标签页 A。
        store.begin_frame();
        store.with_scope(TAB_A, |s| {
            s.use_state::<ScrollState>(1).offset = 420;
            s.use_state::<TextCursor>(2).column = 17;
        });
        let f1 = store.end_frame();
        assert_eq!(f1.mounted, vec![1, 2]);
        assert!(f1.unmounted.is_empty());

        // 第 2 帧：切至标签页 B，冻结标签页 A，不触发 Unmounted。
        store.begin_frame();
        assert_eq!(store.freeze_scope(TAB_A), 2);
        store.with_scope(TAB_B, |s| {
            s.use_state::<ScrollState>(3).offset = 88;
        });
        let f2 = store.end_frame();
        assert_eq!(f2.mounted, vec![3]);
        assert!(f2.unmounted.is_empty());
        assert!(store.is_scope_frozen(TAB_A));
        assert!(store.is_key_frozen(1));
        assert!(store.is_key_frozen(2));

        // 第 3 帧：继续停留在标签页 B，休眠中的标签页 A 零生命周期抖动。
        store.begin_frame();
        store.with_scope(TAB_B, |s| {
            assert_eq!(s.use_state::<ScrollState>(3).offset, 88);
        });
        let f3 = store.end_frame();
        assert!(f3.is_empty());
        assert_eq!(store.get::<ScrollState>(1).map(|s| s.offset), Some(420));
        assert_eq!(store.get::<TextCursor>(2).map(|c| c.column), Some(17));

        // 第 4 帧：切回标签页 A，解冻 A 并冻结 B，状态无损恢复且不重复触发 Mounted。
        store.begin_frame();
        assert!(store.thaw_scope(TAB_A));
        assert_eq!(store.freeze_scope(TAB_B), 1);
        store.with_scope(TAB_A, |s| {
            assert_eq!(s.use_state::<ScrollState>(1).offset, 420);
            assert_eq!(s.use_state::<TextCursor>(2).column, 17);
        });
        let f4 = store.end_frame();
        assert!(f4.is_empty());
        assert!(!store.is_scope_frozen(TAB_A));
        assert!(store.is_scope_frozen(TAB_B));
        assert_eq!(store.get::<ScrollState>(3).map(|s| s.offset), Some(88));
    }

    #[test]
    fn closing_window_occlusion_preserves_other_frozen_tab_scopes() {
        const TAB_A: u64 = 101;
        const TAB_B: u64 = 102;

        let mut store = WidgetStateStore::new();

        // 第 1 帧：渲染标签页 A。
        store.begin_frame();
        store.with_scope(TAB_A, |s| {
            s.use_state::<ScrollState>(10).offset = 300;
        });
        let _ = store.end_frame();

        // 第 2 帧：切至标签页 B 并冻结 A。
        store.begin_frame();
        store.freeze_scope(TAB_A);
        store.with_scope(TAB_B, |s| {
            s.use_state::<ScrollState>(20).offset = 150;
        });
        let _ = store.end_frame();

        // 第 3 帧：激活全窗不透明覆盖层，同时遮蔽当前工作区（标签页 B）。
        store.begin_frame();
        store.use_state::<ScrollState>(99).offset = 1;
        let c3 = store.end_frame_with_occlusion(true);
        assert_eq!(c3.mounted, vec![99]);
        assert!(c3.unmounted.is_empty());
        assert!(store.is_scope_frozen(WINDOW_OCCLUSION_FREEZE_SCOPE_ID));
        assert!(store.is_scope_frozen(TAB_A));

        // 第 4 帧：关闭全窗覆盖层并恢复标签页 B，后台冻结的标签页 A 必须完好保留且不触发 Unmounted。
        store.begin_frame();
        store.with_scope(TAB_B, |s| {
            assert_eq!(s.use_state::<ScrollState>(20).offset, 150);
        });
        let c4 = store.end_frame_with_occlusion(false);
        assert!(c4.mounted.is_empty());
        assert_eq!(c4.unmounted, vec![99]);
        assert!(!store.is_scope_frozen(WINDOW_OCCLUSION_FREEZE_SCOPE_ID));
        assert!(store.is_scope_frozen(TAB_A));
        assert_eq!(store.get::<ScrollState>(10).map(|s| s.offset), Some(300));
    }

    #[test]
    fn mount_policy_eager_lazy_keep_alive_lru_and_lazy_unmount() {
        const S_A: u64 = 1;
        const S_B: u64 = 2;
        const S_C: u64 = 3;
        const S_D: u64 = 4;
        const S_EAGER: u64 = 5;
        const S_UNMOUNT: u64 = 6;
        let scopes = [S_A, S_B, S_C, S_D, S_EAGER, S_UNMOUNT];

        let mut store = WidgetStateStore::new();
        let mut ctrl = MountPolicyController::new(MountPolicy::lazy_keep_alive(Some(2)));
        ctrl.set_scope_policy(S_EAGER, MountPolicy::Eager);
        ctrl.set_scope_policy(S_UNMOUNT, MountPolicy::LazyUnmount);

        // 第 1 帧：仅激活 A，Eager 立即挂载，其余 Lazy 页保持 Unmounted。
        store.begin_frame();
        let out1 = ctrl.sync(&scopes, Some(S_A), None, &mut store);
        assert_eq!(out1.render_scopes, vec![S_A, S_EAGER]);
        assert_eq!(ctrl.phase(S_A), MountPhase::Active);
        assert_eq!(ctrl.phase(S_EAGER), MountPhase::Active);
        assert_eq!(ctrl.phase(S_B), MountPhase::Unmounted);
        assert_eq!(ctrl.phase(S_UNMOUNT), MountPhase::Unmounted);
        for &sid in &out1.render_scopes {
            store.with_scope(sid, |s| {
                s.use_state::<ScrollState>(sid * 10).offset = (sid as i32) * 100;
            });
        }
        let _ = store.end_frame();

        // 第 2 帧：切至 B，A 进入休眠冻结（LRU: [A]）。
        store.begin_frame();
        let out2 = ctrl.sync(&scopes, Some(S_B), None, &mut store);
        assert_eq!(out2.render_scopes, vec![S_B, S_EAGER]);
        assert_eq!(out2.frozen_scopes, vec![S_A]);
        assert_eq!(ctrl.frozen_lru_order(), vec![S_A]);
        for &sid in &out2.render_scopes {
            store.with_scope(sid, |s| {
                s.use_state::<ScrollState>(sid * 10).offset = (sid as i32) * 100;
            });
        }
        let lc2 = store.end_frame();
        assert!(lc2.unmounted.is_empty());

        // 第 3 帧：切至 C，B 进入休眠冻结（LRU: [A, B]，正好达到上限 2）。
        store.begin_frame();
        let out3 = ctrl.sync(&scopes, Some(S_C), None, &mut store);
        assert_eq!(out3.frozen_scopes, vec![S_B]);
        assert!(out3.evicted_scopes.is_empty());
        assert_eq!(ctrl.frozen_lru_order(), vec![S_A, S_B]);
        for &sid in &out3.render_scopes {
            store.with_scope(sid, |s| {
                s.use_state::<ScrollState>(sid * 10).offset = (sid as i32) * 100;
            });
        }
        let lc3 = store.end_frame();
        assert!(lc3.unmounted.is_empty());

        // 第 4 帧：切回 A，A 解冻并刷新活跃度，C 进入休眠（LRU: [B, C]）。
        store.begin_frame();
        let out4 = ctrl.sync(&scopes, Some(S_A), None, &mut store);
        assert_eq!(out4.thawed_scopes, vec![S_A]);
        assert_eq!(out4.frozen_scopes, vec![S_C]);
        assert!(out4.evicted_scopes.is_empty());
        assert_eq!(ctrl.frozen_lru_order(), vec![S_B, S_C]);
        for &sid in &out4.render_scopes {
            store.with_scope(sid, |s| {
                let _ = s.use_state::<ScrollState>(sid * 10);
            });
        }
        let lc4 = store.end_frame();
        assert!(lc4.is_empty());
        assert_eq!(
            store.get::<ScrollState>(S_A * 10).map(|s| s.offset),
            Some(100)
        );

        // 第 5 帧：切至 D，A 压入 LRU -> [B, C, A]，超出上限 2 淘汰最久未用的 B！
        store.begin_frame();
        let out5 = ctrl.sync(&scopes, Some(S_D), None, &mut store);
        assert_eq!(out5.frozen_scopes, vec![S_A]);
        assert_eq!(out5.evicted_scopes, vec![S_B]);
        assert_eq!(ctrl.phase(S_B), MountPhase::Unmounted);
        assert_eq!(ctrl.frozen_lru_order(), vec![S_C, S_A]);
        for &sid in &out5.render_scopes {
            store.with_scope(sid, |s| {
                s.use_state::<ScrollState>(sid * 10).offset = (sid as i32) * 100;
            });
        }
        let lc5 = store.end_frame();
        assert_eq!(lc5.unmounted, vec![S_B * 10]);
        assert!(store.get::<ScrollState>(S_B * 10).is_none());

        // 第 6 帧：激活 LazyUnmount 页。
        store.begin_frame();
        let out6 = ctrl.sync(&scopes, Some(S_UNMOUNT), None, &mut store);
        assert_eq!(out6.render_scopes, vec![S_EAGER, S_UNMOUNT]);
        for &sid in &out6.render_scopes {
            store.with_scope(sid, |s| {
                s.use_state::<ScrollState>(sid * 10).offset = 600;
            });
        }
        let _ = store.end_frame();

        // 第 7 帧：从 LazyUnmount 页切走，且退场动画进行中（exiting_scope = Some(S_UNMOUNT)），应保持渲染不卸载。
        store.begin_frame();
        let out7 = ctrl.sync(&scopes, Some(S_D), Some(S_UNMOUNT), &mut store);
        assert!(out7.render_scopes.contains(&S_UNMOUNT));
        assert!(out7.evicted_scopes.is_empty());
        for &sid in &out7.render_scopes {
            store.with_scope(sid, |s| {
                let _ = s.use_state::<ScrollState>(sid * 10);
            });
        }
        let lc7 = store.end_frame();
        assert!(lc7.unmounted.is_empty());

        // 第 8 帧：退场动画结束（exiting_scope = None），LazyUnmount 页立即淘汰并回收状态。
        store.begin_frame();
        let out8 = ctrl.sync(&scopes, Some(S_D), None, &mut store);
        assert_eq!(out8.evicted_scopes, vec![S_UNMOUNT]);
        assert_eq!(ctrl.phase(S_UNMOUNT), MountPhase::Unmounted);
        for &sid in &out8.render_scopes {
            store.with_scope(sid, |s| {
                let _ = s.use_state::<ScrollState>(sid * 10);
            });
        }
        let lc8 = store.end_frame();
        assert_eq!(lc8.unmounted, vec![S_UNMOUNT * 10]);
        assert!(store.get::<ScrollState>(S_UNMOUNT * 10).is_none());
    }

    #[test]
    fn lazy_unmount_preserves_adr0062_persisted_scroll_keys_via_retain_key() {
        const PAGE_1: u64 = 10;
        const PAGE_2: u64 = 20;
        const PERSISTED_SCROLL_KEY: u64 = 1001;
        const EPHEMERAL_INPUT_KEY: u64 = 1002;
        let scopes = [PAGE_1, PAGE_2];

        let mut store = WidgetStateStore::new();
        let mut ctrl = MountPolicyController::new(MountPolicy::LazyUnmount);

        // 第 1 帧：渲染 PAGE_1，包含一个 ADR-0062 持久化滚动键与一个临时输入光标键。
        store.begin_frame();
        let out1 = ctrl.sync(&scopes, Some(PAGE_1), None, &mut store);
        assert_eq!(out1.render_scopes, vec![PAGE_1]);
        store.with_scope(PAGE_1, |s| {
            s.use_state::<ScrollState>(PERSISTED_SCROLL_KEY).offset = 960;
            s.use_state::<TextCursor>(EPHEMERAL_INPUT_KEY).column = 42;
        });
        let _ = store.end_frame();

        // 第 2 帧：切至 PAGE_2，PAGE_1 被 LazyUnmount 淘汰，但运行时按 ADR-0062 对持久化滚动键调用 retain_key。
        store.begin_frame();
        let out2 = ctrl.sync(&scopes, Some(PAGE_2), None, &mut store);
        assert_eq!(out2.evicted_scopes, vec![PAGE_1]);
        store.with_scope(PAGE_2, |s| {
            s.use_state::<ScrollState>(2001).offset = 10;
        });
        // 模拟 AppRuntime::dispatch_lifecycle 对 ScrollPersistence::Persist 键调用 retain_key。
        store.retain_key(PERSISTED_SCROLL_KEY);
        let lc2 = store.end_frame();

        // 非持久化状态被准确回收，ADR-0062 持久化滚动偏移无损保留。
        assert_eq!(lc2.unmounted, vec![EPHEMERAL_INPUT_KEY]);
        assert!(store.get::<TextCursor>(EPHEMERAL_INPUT_KEY).is_none());
        assert_eq!(
            store
                .get::<ScrollState>(PERSISTED_SCROLL_KEY)
                .map(|s| s.offset),
            Some(960)
        );
    }

    #[test]
    fn nested_scopes_keep_child_keys_protected_when_outer_scope_freezes() {
        const OUTER_TAB: u64 = 1000;
        const INNER_SUBTAB: u64 = 1001;
        const CHILD_KEY: u64 = 55;

        let mut store = WidgetStateStore::new();
        store.begin_frame();
        store.with_scope(OUTER_TAB, |s| {
            s.with_scope(INNER_SUBTAB, |inner| {
                inner.use_state::<TextCursor>(CHILD_KEY).column = 9;
            });
        });
        let f1 = store.end_frame();
        assert_eq!(f1.mounted, vec![CHILD_KEY]);

        // 仅冻结外层作用域即可保护嵌套子作用域内的全部键。
        store.begin_frame();
        assert_eq!(store.freeze_scope(OUTER_TAB), 1);
        let f2 = store.end_frame();
        assert!(f2.is_empty());
        assert_eq!(
            store.get::<TextCursor>(CHILD_KEY).map(|c| c.column),
            Some(9)
        );
    }
}
