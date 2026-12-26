#![forbid(unsafe_op_in_unsafe_fn)]

use std::any::{Any, TypeId};
use std::collections::VecDeque;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ui_state_scope::{PanelStackStore, PopupSizeStore, ReorderLayoutStore};

pub const WINDOW_OCCLUSION_FREEZE_SCOPE_ID: u64 = u64::MAX;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LifecycleEvent {
    Mounted(u64),
    Unmounted(u64),
    Focused(u64),
    Blurred(u64),
}

impl LifecycleEvent {
    #[must_use]
    pub const fn key(self) -> u64 {
        match self {
            Self::Mounted(key) | Self::Unmounted(key) | Self::Focused(key) | Self::Blurred(key) => {
                key
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LifecycleChanges {
    pub mounted: Vec<u64>,
    pub unmounted: Vec<u64>,
}

impl LifecycleChanges {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mounted.is_empty() && self.unmounted.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScopedFreeze {
    scope_id: u64,
    active: bool,
    frozen_keys: FxHashSet<u64>,
}

impl ScopedFreeze {
    #[must_use]
    fn new(scope_id: u64, active: bool) -> Self {
        Self {
            scope_id,
            active,
            frozen_keys: FxHashSet::default(),
        }
    }

    #[must_use]
    pub const fn scope_id(&self) -> u64 {
        self.scope_id
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.frozen_keys.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frozen_keys.is_empty()
    }

    #[must_use]
    pub fn contains(&self, key: u64) -> bool {
        self.active && self.frozen_keys.contains(&key)
    }

    pub fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.frozen_keys.iter().copied()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MountPolicy {
    Eager,
    LazyKeepAlive { max_cached: Option<usize> },
    LazyUnmount,
}

impl Default for MountPolicy {
    fn default() -> Self {
        Self::LazyKeepAlive { max_cached: None }
    }
}

impl MountPolicy {
    #[must_use]
    pub const fn lazy_keep_alive(max_cached: Option<usize>) -> Self {
        Self::LazyKeepAlive { max_cached }
    }

    #[must_use]
    pub const fn is_lazy(self) -> bool {
        !matches!(self, Self::Eager)
    }

    #[must_use]
    pub const fn keeps_alive(self) -> bool {
        matches!(self, Self::LazyKeepAlive { .. })
    }

    #[must_use]
    pub const fn max_cached(self) -> Option<usize> {
        match self {
            Self::LazyKeepAlive { max_cached } => max_cached,
            Self::Eager | Self::LazyUnmount => None,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MountPhase {
    #[default]
    Unmounted,
    Active,
    Frozen,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MountSyncOutcome {
    pub render_scopes: Vec<u64>,
    pub frozen_scopes: Vec<u64>,
    pub thawed_scopes: Vec<u64>,
    pub evicted_scopes: Vec<u64>,
}

impl MountSyncOutcome {
    #[must_use]
    pub fn is_steady(&self) -> bool {
        self.frozen_scopes.is_empty()
            && self.thawed_scopes.is_empty()
            && self.evicted_scopes.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MountPolicyController {
    default_policy: MountPolicy,
    overrides: FxHashMap<u64, MountPolicy>,
    mounted_scopes: FxHashSet<u64>,
    active_scopes: FxHashSet<u64>,
    lru_frozen: VecDeque<u64>,
}

impl MountPolicyController {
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

    #[must_use]
    pub const fn default_policy(&self) -> MountPolicy {
        self.default_policy
    }

    pub fn set_default_policy(&mut self, policy: MountPolicy) {
        self.default_policy = policy;
    }

    pub fn set_scope_policy(&mut self, scope_id: u64, policy: MountPolicy) {
        self.overrides.insert(scope_id, policy);
    }

    pub fn clear_scope_policy(&mut self, scope_id: u64) {
        self.overrides.remove(&scope_id);
    }

    #[must_use]
    pub fn effective_policy(&self, scope_id: u64) -> MountPolicy {
        self.overrides
            .get(&scope_id)
            .copied()
            .unwrap_or(self.default_policy)
    }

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

    #[must_use]
    pub fn is_mounted(&self, scope_id: u64) -> bool {
        self.mounted_scopes.contains(&scope_id)
    }

    #[must_use]
    pub fn is_frozen(&self, scope_id: u64) -> bool {
        self.lru_frozen.contains(&scope_id)
    }

    #[must_use]
    pub fn frozen_count(&self) -> usize {
        self.lru_frozen.len()
    }

    #[must_use]
    pub fn frozen_lru_order(&self) -> Vec<u64> {
        self.lru_frozen.iter().copied().collect()
    }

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
                        continue;
                    }
                    if max_cached == Some(0) {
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

    pub fn evict_scope(&mut self, scope_id: u64, store: &mut WidgetStateStore) -> bool {
        let was_mounted = self.mounted_scopes.remove(&scope_id);
        self.active_scopes.remove(&scope_id);
        Self::remove_from_lru(&mut self.lru_frozen, scope_id);
        store.release_scope(scope_id);
        was_mounted
    }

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

#[derive(Default)]
pub struct WidgetStateStore {
    entries: FxHashMap<(u64, TypeId), Box<dyn Any + Send + Sync>>,
    visited: FxHashSet<u64>,
    mounted_last_frame: FxHashSet<u64>,
    active_scope_stack: Vec<u64>,
    scope_visited: FxHashMap<u64, FxHashSet<u64>>,
    scope_keys: FxHashMap<u64, FxHashSet<u64>>,
    scoped_freezes: FxHashMap<u64, ScopedFreeze>,
    occluding_last_frame: bool,
    touch_log: Vec<u64>,
    touch_capture_depth: u32,
    popup_sizes: PopupSizeStore,
    reorder_layouts: ReorderLayoutStore,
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

    pub fn enter_scope(&mut self, scope_id: u64) {
        self.active_scope_stack.push(scope_id);
        self.scope_visited.entry(scope_id).or_default();
    }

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

    pub fn with_scope<R>(&mut self, scope_id: u64, f: impl FnOnce(&mut Self) -> R) -> R {
        self.enter_scope(scope_id);
        let result = f(self);
        self.exit_scope(scope_id);
        result
    }

    #[must_use]
    pub fn active_scope(&self) -> Option<u64> {
        self.active_scope_stack.last().copied()
    }

    pub fn register_scope_key(&mut self, scope_id: u64, key: u64) {
        self.scope_keys.entry(scope_id).or_default().insert(key);
    }

    #[must_use]
    pub fn scope_keys(&self, scope_id: u64) -> Option<&FxHashSet<u64>> {
        self.scope_keys.get(&scope_id)
    }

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

    pub fn thaw_scope(&mut self, scope_id: u64) -> bool {
        self.scoped_freezes
            .remove(&scope_id)
            .is_some_and(|freeze| freeze.active)
    }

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

    #[must_use]
    pub const fn popup_sizes(&self) -> &PopupSizeStore {
        &self.popup_sizes
    }

    pub const fn popup_sizes_mut(&mut self) -> &mut PopupSizeStore {
        &mut self.popup_sizes
    }

    #[must_use]
    pub const fn reorder_layouts(&self) -> &ReorderLayoutStore {
        &self.reorder_layouts
    }

    pub const fn reorder_layouts_mut(&mut self) -> &mut ReorderLayoutStore {
        &mut self.reorder_layouts
    }

    #[must_use]
    pub const fn is_persisted_reorder_dirty(&self) -> bool {
        self.reorder_layouts.is_persistent_dirty()
    }

    #[must_use]
    pub fn take_persisted_reorder_dirty(&mut self) -> bool {
        self.reorder_layouts.take_persistent_dirty()
    }

    #[must_use]
    pub const fn persisted_reorder_revision(&self) -> u64 {
        self.reorder_layouts.persistent_revision()
    }

    #[must_use]
    pub const fn panel_stacks(&self) -> &PanelStackStore {
        &self.panel_stacks
    }

    pub const fn panel_stacks_mut(&mut self) -> &mut PanelStackStore {
        &mut self.panel_stacks
    }

    #[must_use]
    pub const fn is_persisted_panel_stacks_dirty(&self) -> bool {
        self.panel_stacks.is_persistent_dirty()
    }

    #[must_use]
    pub fn take_persisted_panel_stacks_dirty(&mut self) -> bool {
        self.panel_stacks.take_persistent_dirty()
    }

    #[must_use]
    pub const fn persisted_panel_stacks_revision(&self) -> u64 {
        self.panel_stacks.persistent_revision()
    }

    #[must_use]
    pub fn is_scope_frozen(&self, scope_id: u64) -> bool {
        self.scoped_freezes
            .get(&scope_id)
            .is_some_and(ScopedFreeze::is_active)
    }

    #[must_use]
    pub fn scoped_freeze(&self, scope_id: u64) -> Option<&ScopedFreeze> {
        self.scoped_freezes.get(&scope_id)
    }

    #[must_use]
    pub fn frozen_scope_count(&self) -> usize {
        self.scoped_freezes
            .values()
            .filter(|freeze| freeze.is_active())
            .count()
    }

    #[must_use]
    pub fn is_key_frozen(&self, key: u64) -> bool {
        self.scoped_freezes
            .values()
            .any(|freeze| freeze.contains(key))
    }

    pub fn use_state<T: Default + Send + Sync + 'static>(&mut self, key: u64) -> &mut T {
        self.record_visited(key);
        self.entry(key)
    }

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

    pub fn retain_key(&mut self, key: u64) {
        self.record_visited(key);
    }

    pub fn begin_touch_capture(&mut self) -> usize {
        self.touch_capture_depth = self.touch_capture_depth.saturating_add(1);
        self.touch_log.len()
    }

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

    #[must_use]
    pub(crate) fn touch_capture_state(&self) -> (u32, usize) {
        (self.touch_capture_depth, self.touch_log.len())
    }

    pub(crate) fn restore_touch_capture_state(&mut self, state: (u32, usize)) {
        self.touch_capture_depth = state.0;
        if self.touch_capture_depth == 0 {
            self.touch_log.clear();
        } else {
            self.touch_log.truncate(state.1);
        }
    }

    #[must_use]
    pub fn get<T: 'static>(&self, key: u64) -> Option<&T> {
        self.entries
            .get(&(key, TypeId::of::<T>()))
            .and_then(|boxed| boxed.downcast_ref::<T>())
    }

    pub fn get_mut<T: 'static>(&mut self, key: u64) -> Option<&mut T> {
        self.entries
            .get_mut(&(key, TypeId::of::<T>()))
            .and_then(|boxed| boxed.downcast_mut::<T>())
    }

    pub fn insert_state<T: Send + Sync + 'static>(&mut self, key: u64, value: T) {
        self.record_visited(key);
        self.entries
            .insert((key, TypeId::of::<T>()), Box::new(value));
    }

    pub fn remove_state<T: 'static>(&mut self, key: u64) -> Option<T> {
        self.entries
            .remove(&(key, TypeId::of::<T>()))
            .and_then(|boxed| boxed.downcast::<T>().ok().map(|b| *b))
    }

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

    pub fn begin_frame(&mut self) {
        self.visited.clear();
        self.touch_log.clear();
        self.touch_capture_depth = 0;
        self.active_scope_stack.clear();
        self.scope_visited.clear();
    }

    pub fn end_frame(&mut self) -> LifecycleChanges {
        self.end_frame_with_occlusion(false)
    }

    pub fn end_frame_with_occlusion(&mut self, occluding_background: bool) -> LifecycleChanges {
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

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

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
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn scoped_freeze_preserves_independent_tabs_without_lifecycle_churn() {
        const TAB_A: u64 = 100;
        const TAB_B: u64 = 200;

        let mut store = WidgetStateStore::new();

        store.begin_frame();
        store.with_scope(TAB_A, |s| {
            s.use_state::<ScrollState>(1).offset = 420;
            s.use_state::<TextCursor>(2).column = 17;
        });
        let f1 = store.end_frame();
        assert_eq!(f1.mounted, vec![1, 2]);
        assert!(f1.unmounted.is_empty());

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

        store.begin_frame();
        store.with_scope(TAB_B, |s| {
            assert_eq!(s.use_state::<ScrollState>(3).offset, 88);
        });
        let f3 = store.end_frame();
        assert!(f3.is_empty());
        assert_eq!(store.get::<ScrollState>(1).map(|s| s.offset), Some(420));
        assert_eq!(store.get::<TextCursor>(2).map(|c| c.column), Some(17));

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

        store.begin_frame();
        store.with_scope(TAB_A, |s| {
            s.use_state::<ScrollState>(10).offset = 300;
        });
        let _ = store.end_frame();

        store.begin_frame();
        store.freeze_scope(TAB_A);
        store.with_scope(TAB_B, |s| {
            s.use_state::<ScrollState>(20).offset = 150;
        });
        let _ = store.end_frame();

        store.begin_frame();
        store.use_state::<ScrollState>(99).offset = 1;
        let c3 = store.end_frame_with_occlusion(true);
        assert_eq!(c3.mounted, vec![99]);
        assert!(c3.unmounted.is_empty());
        assert!(store.is_scope_frozen(WINDOW_OCCLUSION_FREEZE_SCOPE_ID));
        assert!(store.is_scope_frozen(TAB_A));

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

        store.begin_frame();
        let out6 = ctrl.sync(&scopes, Some(S_UNMOUNT), None, &mut store);
        assert_eq!(out6.render_scopes, vec![S_EAGER, S_UNMOUNT]);
        for &sid in &out6.render_scopes {
            store.with_scope(sid, |s| {
                s.use_state::<ScrollState>(sid * 10).offset = 600;
            });
        }
        let _ = store.end_frame();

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

        store.begin_frame();
        let out1 = ctrl.sync(&scopes, Some(PAGE_1), None, &mut store);
        assert_eq!(out1.render_scopes, vec![PAGE_1]);
        store.with_scope(PAGE_1, |s| {
            s.use_state::<ScrollState>(PERSISTED_SCROLL_KEY).offset = 960;
            s.use_state::<TextCursor>(EPHEMERAL_INPUT_KEY).column = 42;
        });
        let _ = store.end_frame();

        store.begin_frame();
        let out2 = ctrl.sync(&scopes, Some(PAGE_2), None, &mut store);
        assert_eq!(out2.evicted_scopes, vec![PAGE_1]);
        store.with_scope(PAGE_2, |s| {
            s.use_state::<ScrollState>(2001).offset = 10;
        });
        store.retain_key(PERSISTED_SCROLL_KEY);
        let lc2 = store.end_frame();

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
