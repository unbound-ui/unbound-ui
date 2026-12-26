use rustc_hash::{FxHashMap, FxHashSet};
use std::any::Any;

#[derive(Debug, Clone, PartialEq)]
pub enum WidgetValue {
    Text(String),
    Float(f32),
    Bool(bool),
    Index(usize),
}

impl WidgetValue {
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_float(&self) -> Option<f32> {
        match self {
            Self::Float(v) => Some(*v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_index(&self) -> Option<usize> {
        match self {
            Self::Index(i) => Some(*i),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoundSyncState {
    pub revision: u64,
    pub value: WidgetValue,
}

impl BoundSyncState {
    #[must_use]
    pub const fn new(revision: u64, value: WidgetValue) -> Self {
        Self { revision, value }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcome {
    SkippedUnmounted,
    Initialized,
    Updated,
    Unchanged,
}

impl SyncOutcome {
    #[must_use]
    pub const fn should_apply_to_widget(self) -> bool {
        matches!(self, Self::Initialized | Self::Updated)
    }
}

pub type FormMutator = Box<dyn FnMut(&mut dyn Any, &WidgetValue)>;

pub type SliderActionBinder = Box<dyn Fn(f32, &mut crate::WidgetStateStore)>;

#[derive(Default)]
pub struct FormBindingStore {
    bindings: FxHashMap<u64, FormMutator>,
    commit_bindings: FxHashMap<u64, FormMutator>,
    slider_action_bindings: FxHashMap<u64, SliderActionBinder>,
    sync_states: FxHashMap<u64, BoundSyncState>,
    mutation_seq: u64,
}

impl FormBindingStore {
    #[must_use]
    pub fn new() -> Self {
        Self {
            bindings: FxHashMap::default(),
            commit_bindings: FxHashMap::default(),
            slider_action_bindings: FxHashMap::default(),
            sync_states: FxHashMap::default(),
            mutation_seq: 0,
        }
    }

    #[must_use]
    pub(crate) const fn mutation_seq(&self) -> u64 {
        self.mutation_seq
    }

    pub fn clear(&mut self) {
        self.bindings.clear();
        self.commit_bindings.clear();
        self.slider_action_bindings.clear();
    }

    pub fn clear_sync_states(&mut self) {
        if !self.sync_states.is_empty() {
            self.sync_states.clear();
            self.mutation_seq = self.mutation_seq.wrapping_add(1);
        }
    }

    pub fn clear_all(&mut self) {
        self.clear();
        self.clear_sync_states();
    }

    #[must_use]
    pub fn sync_state(&self, key: u64) -> Option<&BoundSyncState> {
        self.sync_states.get(&key)
    }

    #[must_use]
    pub fn sync_state_count(&self) -> usize {
        self.sync_states.len()
    }

    pub fn remove_sync_state(&mut self, key: u64) -> Option<BoundSyncState> {
        let removed = self.sync_states.remove(&key);
        if removed.is_some() {
            self.mutation_seq = self.mutation_seq.wrapping_add(1);
        }
        removed
    }

    pub fn retain_mounted(&mut self, mut is_mounted: impl FnMut(u64) -> bool) -> usize {
        let before = self.sync_states.len();
        self.sync_states.retain(|key, _| is_mounted(*key));
        let removed = before.saturating_sub(self.sync_states.len());
        if removed > 0 {
            self.mutation_seq = self.mutation_seq.wrapping_add(1);
        }
        removed
    }

    pub fn retain_mounted_keys(&mut self, mounted_keys: &FxHashSet<u64>) -> usize {
        self.retain_mounted(|key| mounted_keys.contains(&key))
    }

    pub fn sync_bound_value(
        &mut self,
        key: u64,
        value: WidgetValue,
        revision: u64,
        is_mounted: bool,
    ) -> SyncOutcome {
        if !is_mounted {
            return SyncOutcome::SkippedUnmounted;
        }

        if let Some(baseline) = self.sync_states.get_mut(&key) {
            if revision <= baseline.revision {
                return SyncOutcome::Unchanged;
            }
            baseline.revision = revision;
            if baseline.value == value {
                SyncOutcome::Unchanged
            } else {
                baseline.value = value;
                self.mutation_seq = self.mutation_seq.wrapping_add(1);
                SyncOutcome::Updated
            }
        } else {
            self.sync_states
                .insert(key, BoundSyncState::new(revision, value));
            self.mutation_seq = self.mutation_seq.wrapping_add(1);
            SyncOutcome::Initialized
        }
    }

    pub fn sync_bound_text(
        &mut self,
        key: u64,
        value: &str,
        revision: u64,
        is_mounted: bool,
    ) -> SyncOutcome {
        if !is_mounted {
            return SyncOutcome::SkippedUnmounted;
        }
        self.sync_bound_value(key, WidgetValue::Text(value.to_owned()), revision, true)
    }

    pub fn sync_bound_slider(
        &mut self,
        key: u64,
        value: f32,
        revision: u64,
        is_mounted: bool,
    ) -> SyncOutcome {
        self.sync_bound_value(key, WidgetValue::Float(value), revision, is_mounted)
    }

    pub fn sync_bound_switch(
        &mut self,
        key: u64,
        value: bool,
        revision: u64,
        is_mounted: bool,
    ) -> SyncOutcome {
        self.sync_bound_value(key, WidgetValue::Bool(value), revision, is_mounted)
    }

    pub fn sync_bound_select(
        &mut self,
        key: u64,
        value: usize,
        revision: u64,
        is_mounted: bool,
    ) -> SyncOutcome {
        self.sync_bound_value(key, WidgetValue::Index(value), revision, is_mounted)
    }

    #[must_use]
    pub fn contains_commit(&self, key: u64) -> bool {
        self.commit_bindings.contains_key(&key)
    }

    pub fn insert_commit(&mut self, key: u64, mutator: FormMutator) {
        self.mutation_seq = self.mutation_seq.wrapping_add(1);
        self.commit_bindings.insert(key, mutator);
    }

    pub fn insert_text_commit<S: 'static>(
        &mut self,
        key: u64,
        mut setter: impl FnMut(&mut S, &str) + 'static,
    ) {
        self.insert_commit(
            key,
            Box::new(move |any_state: &mut dyn Any, val: &WidgetValue| {
                if let Some(state) = any_state.downcast_mut::<S>() {
                    if let Some(text) = val.as_text() {
                        setter(state, text);
                    }
                }
            }),
        );
    }

    #[must_use]
    pub fn contains(&self, key: u64) -> bool {
        self.bindings.contains_key(&key)
    }

    pub fn insert(&mut self, key: u64, mutator: FormMutator) {
        self.mutation_seq = self.mutation_seq.wrapping_add(1);
        self.bindings.insert(key, mutator);
    }

    pub fn insert_text<S: 'static>(
        &mut self,
        key: u64,
        mut setter: impl FnMut(&mut S, &str) + 'static,
    ) {
        self.insert(
            key,
            Box::new(move |any_state: &mut dyn Any, val: &WidgetValue| {
                if let Some(state) = any_state.downcast_mut::<S>() {
                    if let Some(text) = val.as_text() {
                        setter(state, text);
                    }
                }
            }),
        );
    }

    #[must_use]
    pub fn contains_slider_action(&self, key: u64) -> bool {
        self.slider_action_bindings.contains_key(&key)
    }

    pub fn insert_slider_action<A: Clone + Send + Sync + 'static>(
        &mut self,
        key: u64,
        action_fn: impl Fn(f32) -> A + 'static,
    ) {
        self.mutation_seq = self.mutation_seq.wrapping_add(1);
        self.slider_action_bindings.insert(
            key,
            Box::new(move |val: f32, store: &mut crate::WidgetStateStore| {
                store.insert_state(key, action_fn(val));
            }),
        );
    }

    pub fn apply_slider_action(
        &self,
        key: u64,
        val: f32,
        store: &mut crate::WidgetStateStore,
    ) -> bool {
        if let Some(binder) = self.slider_action_bindings.get(&key) {
            binder(val, store);
            true
        } else {
            false
        }
    }

    pub fn insert_slider<S: 'static>(
        &mut self,
        key: u64,
        mut setter: impl FnMut(&mut S, f32) + 'static,
    ) {
        self.insert(
            key,
            Box::new(move |any_state: &mut dyn Any, val: &WidgetValue| {
                if let Some(state) = any_state.downcast_mut::<S>() {
                    if let Some(v) = val.as_float() {
                        setter(state, v);
                    }
                }
            }),
        );
    }

    pub fn insert_switch<S: 'static>(
        &mut self,
        key: u64,
        mut setter: impl FnMut(&mut S, bool) + 'static,
    ) {
        self.insert(
            key,
            Box::new(move |any_state: &mut dyn Any, val: &WidgetValue| {
                if let Some(state) = any_state.downcast_mut::<S>() {
                    if let Some(b) = val.as_bool() {
                        setter(state, b);
                    }
                }
            }),
        );
    }

    pub fn insert_select<S: 'static>(
        &mut self,
        key: u64,
        mut setter: impl FnMut(&mut S, usize) + 'static,
    ) {
        self.insert(
            key,
            Box::new(move |any_state: &mut dyn Any, val: &WidgetValue| {
                if let Some(state) = any_state.downcast_mut::<S>() {
                    if let Some(idx) = val.as_index() {
                        setter(state, idx);
                    }
                }
            }),
        );
    }

    pub fn apply(&mut self, key: u64, state: &mut dyn Any, val: &WidgetValue) -> bool {
        if let Some(mutator) = self.bindings.get_mut(&key) {
            mutator(state, val);
            true
        } else {
            false
        }
    }

    pub fn apply_commit(&mut self, key: u64, state: &mut dyn Any, val: &WidgetValue) -> bool {
        if let Some(mutator) = self.commit_bindings.get_mut(&key) {
            mutator(state, val);
            true
        } else {
            false
        }
    }

    pub fn apply_user_interaction(
        &mut self,
        key: u64,
        state: &mut dyn Any,
        val: &WidgetValue,
    ) -> bool {
        if let Some(baseline) = self.sync_states.get_mut(&key) {
            baseline.value = val.clone();
        }
        self.apply(key, state, val)
    }

    pub fn apply_user_commit(&mut self, key: u64, state: &mut dyn Any, val: &WidgetValue) -> bool {
        if let Some(baseline) = self.sync_states.get_mut(&key) {
            baseline.value = val.clone();
        }
        self.apply_commit(key, state, val)
    }
}

impl core::fmt::Debug for FormBindingStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("FormBindingStore")
            .field("count", &self.bindings.len())
            .field("commit_count", &self.commit_bindings.len())
            .field("slider_action_count", &self.slider_action_bindings.len())
            .field("sync_count", &self.sync_states.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct TestModel {
        text: String,
        slider: f32,
        enabled: bool,
        selected: usize,
        change_events: usize,
        commit_events: usize,
    }

    #[test]
    fn unmounted_skips_baseline_and_unmount_clears_baseline() {
        let mut store = FormBindingStore::new();
        let key = 42_u64;

        let outcome = store.sync_bound_text(key, "hidden", 1, false);
        assert_eq!(outcome, SyncOutcome::SkippedUnmounted);
        assert!(!outcome.should_apply_to_widget());
        assert!(store.sync_state(key).is_none());
        assert_eq!(store.sync_state_count(), 0);

        let mounted = store.sync_bound_text(key, "visible", 2, true);
        assert_eq!(mounted, SyncOutcome::Initialized);
        assert!(mounted.should_apply_to_widget());
        assert_eq!(
            store.sync_state(key),
            Some(&BoundSyncState::new(
                2,
                WidgetValue::Text("visible".to_owned())
            ))
        );

        let mut mounted_keys = FxHashSet::default();
        let cleared = store.retain_mounted_keys(&mounted_keys);
        assert_eq!(cleared, 1);
        assert!(store.sync_state(key).is_none());
        assert_eq!(store.sync_state_count(), 0);

        mounted_keys.insert(key);
        let remounted = store.sync_bound_text(key, "reborn", 3, true);
        assert_eq!(remounted, SyncOutcome::Initialized);
        assert_eq!(
            store.sync_state(key),
            Some(&BoundSyncState::new(
                3,
                WidgetValue::Text("reborn".to_owned())
            ))
        );
        assert_eq!(store.retain_mounted_keys(&mounted_keys), 0);
    }

    #[test]
    fn initial_mount_emits_zero_reverse_events() {
        let mut store = FormBindingStore::new();
        let model = TestModel::default();
        let text_key = 10_u64;
        let slider_key = 11_u64;
        let switch_key = 12_u64;
        let select_key = 13_u64;

        store.insert_text::<TestModel>(text_key, |m, v| {
            m.text = v.to_owned();
            m.change_events += 1;
        });
        store.insert_text_commit::<TestModel>(text_key, |m, v| {
            m.text = v.to_owned();
            m.commit_events += 1;
        });
        store.insert_slider::<TestModel>(slider_key, |m, v| {
            m.slider = v;
            m.change_events += 1;
        });
        store.insert_switch::<TestModel>(switch_key, |m, v| {
            m.enabled = v;
            m.change_events += 1;
        });
        store.insert_select::<TestModel>(select_key, |m, v| {
            m.selected = v;
            m.change_events += 1;
        });

        assert_eq!(
            store.sync_bound_text(text_key, "init", 1, true),
            SyncOutcome::Initialized
        );
        assert_eq!(
            store.sync_bound_slider(slider_key, 0.5, 1, true),
            SyncOutcome::Initialized
        );
        assert_eq!(
            store.sync_bound_switch(switch_key, true, 1, true),
            SyncOutcome::Initialized
        );
        assert_eq!(
            store.sync_bound_select(select_key, 2, 1, true),
            SyncOutcome::Initialized
        );

        assert_eq!(model.change_events, 0);
        assert_eq!(model.commit_events, 0);
        assert!(model.text.is_empty());
        assert!(!model.enabled);
        assert_eq!(model.selected, 0);
    }

    #[test]
    fn revision_guards_against_same_or_stale_overwrite() {
        let mut store = FormBindingStore::new();
        let key = 99_u64;

        assert_eq!(
            store.sync_bound_text(key, "alpha", 5, true),
            SyncOutcome::Initialized
        );

        assert_eq!(
            store.sync_bound_text(key, "draft-collision", 5, true),
            SyncOutcome::Unchanged
        );
        assert_eq!(
            store.sync_state(key).map(|s| s.value.clone()),
            Some(WidgetValue::Text("alpha".to_owned()))
        );

        assert_eq!(
            store.sync_bound_text(key, "stale", 4, true),
            SyncOutcome::Unchanged
        );

        assert_eq!(
            store.sync_bound_text(key, "alpha", 6, true),
            SyncOutcome::Unchanged
        );
        assert_eq!(store.sync_state(key).map(|s| s.revision), Some(6));

        let updated = store.sync_bound_text(key, "beta", 7, true);
        assert_eq!(updated, SyncOutcome::Updated);
        assert!(updated.should_apply_to_widget());
        assert_eq!(
            store.sync_state(key),
            Some(&BoundSyncState::new(
                7,
                WidgetValue::Text("beta".to_owned())
            ))
        );

        store.clear();
        assert_eq!(
            store.sync_bound_text(key, "beta", 7, true),
            SyncOutcome::Unchanged
        );
        assert_eq!(store.sync_state(key).map(|s| s.revision), Some(7));
    }

    #[test]
    fn only_user_interaction_emits_reverse_mutator() {
        let mut store = FormBindingStore::new();
        let mut model = TestModel::default();
        let key = 77_u64;

        store.insert_text::<TestModel>(key, |m, v| {
            m.text = v.to_owned();
            m.change_events += 1;
        });
        store.insert_text_commit::<TestModel>(key, |m, v| {
            m.text = v.to_owned();
            m.commit_events += 1;
        });

        assert_eq!(
            store.sync_bound_text(key, "v1", 1, true),
            SyncOutcome::Initialized
        );
        assert_eq!(
            store.sync_bound_text(key, "v2", 2, true),
            SyncOutcome::Updated
        );
        assert_eq!(model.change_events, 0);
        assert_eq!(model.commit_events, 0);

        let user_val = WidgetValue::Text("typed".to_owned());
        assert!(store.apply_user_interaction(key, &mut model, &user_val));
        assert_eq!(model.text, "typed");
        assert_eq!(model.change_events, 1);
        assert_eq!(model.commit_events, 0);
        assert_eq!(
            store.sync_state(key),
            Some(&BoundSyncState::new(2, user_val.clone()))
        );

        assert_eq!(
            store.sync_bound_text(key, "typed", 2, true),
            SyncOutcome::Unchanged
        );
        assert_eq!(model.change_events, 1);

        let commit_val = WidgetValue::Text("committed".to_owned());
        assert!(store.apply_user_commit(key, &mut model, &commit_val));
        assert_eq!(model.text, "committed");
        assert_eq!(model.commit_events, 1);
        assert_eq!(
            store.sync_state(key),
            Some(&BoundSyncState::new(2, commit_val))
        );
    }
}
