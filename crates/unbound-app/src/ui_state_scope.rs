#![forbid(unsafe_op_in_unsafe_fn)]

use std::collections::BTreeMap;

use rustc_hash::FxHashMap;
use unbound_widgets::{PersistKey, PersistedReorderLayout, SanitizeConfig};

use crate::persistence::{
    AxisDesiredSize, PersistedPanelStackState, PersistedPopupSize,
    sanitize_persisted_panel_stack_state, sanitize_persisted_reorder_layout,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiStateScope {
    Ephemeral,
    Scoped { scope_id: u64, key: String },
    Session(String),
    Persistent(PersistKey),
}

impl UiStateScope {
    #[must_use]
    pub fn scoped(scope_id: u64, key: impl Into<String>) -> Self {
        Self::Scoped {
            scope_id,
            key: key.into(),
        }
    }

    #[must_use]
    pub fn session(key: impl Into<String>) -> Self {
        Self::Session(key.into())
    }

    #[must_use]
    pub fn persistent(key: impl Into<PersistKey>) -> Self {
        Self::Persistent(key.into())
    }

    #[must_use]
    pub const fn is_ephemeral(&self) -> bool {
        matches!(self, Self::Ephemeral)
    }

    #[must_use]
    pub const fn is_scoped(&self) -> bool {
        matches!(self, Self::Scoped { .. })
    }

    #[must_use]
    pub const fn is_session(&self) -> bool {
        matches!(self, Self::Session(_))
    }

    #[must_use]
    pub const fn is_persistent(&self) -> bool {
        matches!(self, Self::Persistent(_))
    }

    #[must_use]
    pub const fn scope_id(&self) -> Option<u64> {
        match self {
            Self::Scoped { scope_id, .. } => Some(*scope_id),
            Self::Ephemeral | Self::Session(_) | Self::Persistent(_) => None,
        }
    }

    #[must_use]
    pub const fn persist_key(&self) -> Option<&PersistKey> {
        match self {
            Self::Persistent(key) => Some(key),
            Self::Ephemeral | Self::Scoped { .. } | Self::Session(_) => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupSizeStore {
    ephemeral: FxHashMap<u64, AxisDesiredSize>,
    scoped: FxHashMap<u64, FxHashMap<String, AxisDesiredSize>>,
    session: FxHashMap<String, AxisDesiredSize>,
    persistent: BTreeMap<PersistKey, PersistedPopupSize>,
    persistent_dirty: bool,
    persistent_revision: u64,
}

impl PopupSizeStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn get(&self, popup_key: u64, scope: &UiStateScope) -> Option<AxisDesiredSize> {
        let candidate = match scope {
            UiStateScope::Ephemeral => self.ephemeral.get(&popup_key).copied(),
            UiStateScope::Scoped { scope_id, key } => self
                .scoped
                .get(scope_id)
                .and_then(|bucket| bucket.get(key))
                .copied(),
            UiStateScope::Session(key) => self.session.get(key).copied(),
            UiStateScope::Persistent(key) => self
                .persistent
                .get(key)
                .and_then(|entry| entry.to_axis_desired()),
        };
        candidate.and_then(AxisDesiredSize::validated)
    }

    pub fn set(&mut self, popup_key: u64, scope: &UiStateScope, size: AxisDesiredSize) -> bool {
        let Some(entry) = PersistedPopupSize::try_from_axis_desired(size) else {
            return false;
        };
        let sanitized = AxisDesiredSize::new(entry.width, entry.height);
        match scope {
            UiStateScope::Ephemeral => {
                self.ephemeral.insert(popup_key, sanitized);
            }
            UiStateScope::Scoped { scope_id, key } => {
                self.scoped
                    .entry(*scope_id)
                    .or_default()
                    .insert(key.clone(), sanitized);
            }
            UiStateScope::Session(key) => {
                self.session.insert(key.clone(), sanitized);
            }
            UiStateScope::Persistent(key) => {
                let changed = self.persistent.get(key).copied() != Some(entry);
                self.persistent.insert(key.clone(), entry);
                if changed {
                    self.persistent_dirty = true;
                    self.persistent_revision = self.persistent_revision.saturating_add(1);
                }
            }
        }
        true
    }

    pub fn remove(&mut self, popup_key: u64, scope: &UiStateScope) -> bool {
        match scope {
            UiStateScope::Ephemeral => self.ephemeral.remove(&popup_key).is_some(),
            UiStateScope::Scoped { scope_id, key } => {
                let removed = self
                    .scoped
                    .get_mut(scope_id)
                    .is_some_and(|bucket| bucket.remove(key).is_some());
                if self.scoped.get(scope_id).is_some_and(FxHashMap::is_empty) {
                    self.scoped.remove(scope_id);
                }
                removed
            }
            UiStateScope::Session(key) => self.session.remove(key).is_some(),
            UiStateScope::Persistent(key) => {
                let removed = self.persistent.remove(key).is_some();
                if removed {
                    self.persistent_dirty = true;
                    self.persistent_revision = self.persistent_revision.saturating_add(1);
                }
                removed
            }
        }
    }

    pub fn clear_ephemeral(&mut self, popup_key: u64) -> bool {
        self.ephemeral.remove(&popup_key).is_some()
    }

    pub fn release_scope(&mut self, scope_id: u64) -> usize {
        self.scoped
            .remove(&scope_id)
            .map_or(0, |bucket| bucket.len())
    }

    #[must_use]
    pub fn export_persisted(&self) -> BTreeMap<PersistKey, PersistedPopupSize> {
        self.persistent
            .iter()
            .filter(|(_, entry)| entry.is_valid())
            .map(|(k, v)| (k.clone(), *v))
            .collect()
    }

    pub fn hydrate_persisted(&mut self, entries: &BTreeMap<PersistKey, PersistedPopupSize>) {
        self.persistent.clear();
        for (key, &entry) in entries {
            if entry.is_valid() {
                self.persistent.insert(key.clone(), entry);
            }
        }
        self.persistent_dirty = false;
    }

    pub fn clear_all_persistent(&mut self) -> bool {
        if self.persistent.is_empty() {
            return false;
        }
        self.persistent.clear();
        self.persistent_dirty = true;
        self.persistent_revision = self.persistent_revision.saturating_add(1);
        true
    }

    #[must_use]
    pub const fn is_persistent_dirty(&self) -> bool {
        self.persistent_dirty
    }

    #[must_use]
    pub fn take_persistent_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.persistent_dirty, false)
    }

    pub fn clear_persistent_dirty(&mut self) {
        self.persistent_dirty = false;
    }

    #[must_use]
    pub const fn persistent_revision(&self) -> u64 {
        self.persistent_revision
    }

    #[must_use]
    pub fn scoped_entry_count(&self, scope_id: u64) -> usize {
        self.scoped.get(&scope_id).map_or(0, FxHashMap::len)
    }

    #[must_use]
    pub fn ephemeral_len(&self) -> usize {
        self.ephemeral.len()
    }

    #[must_use]
    pub fn session_len(&self) -> usize {
        self.session.len()
    }

    #[must_use]
    pub fn persistent_len(&self) -> usize {
        self.persistent.len()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReorderLayoutStore {
    ephemeral: FxHashMap<u64, PersistedReorderLayout>,
    scoped: FxHashMap<u64, FxHashMap<String, PersistedReorderLayout>>,
    session: FxHashMap<String, PersistedReorderLayout>,
    persistent: BTreeMap<PersistKey, PersistedReorderLayout>,
    previews: FxHashMap<u64, PersistedReorderLayout>,
    persistent_dirty: bool,
    persistent_revision: u64,
}

impl ReorderLayoutStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn get(&self, widget_key: u64, scope: &UiStateScope) -> Option<&PersistedReorderLayout> {
        match scope {
            UiStateScope::Ephemeral => self.ephemeral.get(&widget_key),
            UiStateScope::Scoped { scope_id, key } => {
                self.scoped.get(scope_id).and_then(|bucket| bucket.get(key))
            }
            UiStateScope::Session(key) => self.session.get(key),
            UiStateScope::Persistent(key) => self.persistent.get(key),
        }
    }

    #[must_use]
    pub fn resolve(
        &self,
        widget_key: u64,
        scope: &UiStateScope,
    ) -> Option<&PersistedReorderLayout> {
        self.previews
            .get(&widget_key)
            .or_else(|| self.get(widget_key, scope))
    }

    pub fn set_preview(&mut self, widget_key: u64, layout: PersistedReorderLayout) {
        self.previews.insert(widget_key, layout);
    }

    #[must_use]
    pub fn preview(&self, widget_key: u64) -> Option<&PersistedReorderLayout> {
        self.previews.get(&widget_key)
    }

    #[must_use]
    pub fn has_preview(&self, widget_key: u64) -> bool {
        self.previews.contains_key(&widget_key)
    }

    pub fn cancel_preview(&mut self, widget_key: u64) -> bool {
        self.previews.remove(&widget_key).is_some()
    }

    pub fn commit_preview(&mut self, widget_key: u64, scope: &UiStateScope) -> bool {
        self.commit_preview_with_config(widget_key, scope, &SanitizeConfig::default())
    }

    pub fn commit_preview_with_config(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        config: &SanitizeConfig,
    ) -> bool {
        let Some(preview) = self.previews.remove(&widget_key) else {
            return false;
        };
        self.set_with_config(widget_key, scope, preview, config)
    }

    pub fn set(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        layout: PersistedReorderLayout,
    ) -> bool {
        self.set_with_config(widget_key, scope, layout, &SanitizeConfig::default())
    }

    pub fn set_with_config(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        layout: PersistedReorderLayout,
        config: &SanitizeConfig,
    ) -> bool {
        let _ = self.previews.remove(&widget_key);
        let sanitized = sanitize_persisted_reorder_layout(&layout, config);
        match scope {
            UiStateScope::Ephemeral => {
                let changed = self.ephemeral.get(&widget_key) != Some(&sanitized);
                self.ephemeral.insert(widget_key, sanitized);
                changed
            }
            UiStateScope::Scoped { scope_id, key } => {
                let bucket = self.scoped.entry(*scope_id).or_default();
                let changed = bucket.get(key) != Some(&sanitized);
                bucket.insert(key.clone(), sanitized);
                changed
            }
            UiStateScope::Session(key) => {
                let changed = self.session.get(key) != Some(&sanitized);
                self.session.insert(key.clone(), sanitized);
                changed
            }
            UiStateScope::Persistent(key) => {
                let changed = self.persistent.get(key) != Some(&sanitized);
                self.persistent.insert(key.clone(), sanitized);
                if changed {
                    self.persistent_dirty = true;
                    self.persistent_revision = self.persistent_revision.saturating_add(1);
                }
                changed
            }
        }
    }

    pub fn remove(&mut self, widget_key: u64, scope: &UiStateScope) -> bool {
        let _ = self.previews.remove(&widget_key);
        match scope {
            UiStateScope::Ephemeral => self.ephemeral.remove(&widget_key).is_some(),
            UiStateScope::Scoped { scope_id, key } => {
                let removed = self
                    .scoped
                    .get_mut(scope_id)
                    .is_some_and(|bucket| bucket.remove(key).is_some());
                if self.scoped.get(scope_id).is_some_and(FxHashMap::is_empty) {
                    self.scoped.remove(scope_id);
                }
                removed
            }
            UiStateScope::Session(key) => self.session.remove(key).is_some(),
            UiStateScope::Persistent(key) => {
                let removed = self.persistent.remove(key).is_some();
                if removed {
                    self.persistent_dirty = true;
                    self.persistent_revision = self.persistent_revision.saturating_add(1);
                }
                removed
            }
        }
    }

    pub fn clear_ephemeral(&mut self, widget_key: u64) -> bool {
        let removed_ephemeral = self.ephemeral.remove(&widget_key).is_some();
        let removed_preview = self.previews.remove(&widget_key).is_some();
        removed_ephemeral || removed_preview
    }

    pub fn release_scope(&mut self, scope_id: u64) -> usize {
        self.scoped
            .remove(&scope_id)
            .map_or(0, |bucket| bucket.len())
    }

    #[must_use]
    pub fn export_persisted(&self) -> BTreeMap<PersistKey, PersistedReorderLayout> {
        self.persistent.clone()
    }

    pub fn hydrate_persisted(&mut self, entries: &BTreeMap<PersistKey, PersistedReorderLayout>) {
        self.hydrate_persisted_with(entries, &SanitizeConfig::default());
    }

    pub fn hydrate_persisted_with(
        &mut self,
        entries: &BTreeMap<PersistKey, PersistedReorderLayout>,
        config: &SanitizeConfig,
    ) {
        self.persistent.clear();
        for (key, layout) in entries {
            let sanitized = sanitize_persisted_reorder_layout(layout, config);
            self.persistent.insert(key.clone(), sanitized);
        }
        self.persistent_dirty = false;
    }

    pub fn clear_all_persistent(&mut self) -> bool {
        if self.persistent.is_empty() {
            return false;
        }
        self.persistent.clear();
        self.persistent_dirty = true;
        self.persistent_revision = self.persistent_revision.saturating_add(1);
        true
    }

    #[must_use]
    pub const fn is_persistent_dirty(&self) -> bool {
        self.persistent_dirty
    }

    #[must_use]
    pub fn take_persistent_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.persistent_dirty, false)
    }

    pub fn clear_persistent_dirty(&mut self) {
        self.persistent_dirty = false;
    }

    #[must_use]
    pub const fn persistent_revision(&self) -> u64 {
        self.persistent_revision
    }

    #[must_use]
    pub fn scoped_entry_count(&self, scope_id: u64) -> usize {
        self.scoped.get(&scope_id).map_or(0, FxHashMap::len)
    }

    #[must_use]
    pub fn ephemeral_len(&self) -> usize {
        self.ephemeral.len()
    }

    #[must_use]
    pub fn session_len(&self) -> usize {
        self.session.len()
    }

    #[must_use]
    pub fn persistent_len(&self) -> usize {
        self.persistent.len()
    }

    #[must_use]
    pub fn preview_len(&self) -> usize {
        self.previews.len()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelStackStore {
    ephemeral: FxHashMap<u64, PersistedPanelStackState>,
    scoped: FxHashMap<u64, FxHashMap<String, PersistedPanelStackState>>,
    session: FxHashMap<String, PersistedPanelStackState>,
    persistent: BTreeMap<PersistKey, PersistedPanelStackState>,
    persistent_dirty: bool,
    persistent_revision: u64,
    hydration_generation: u64,
}

impl PanelStackStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn get(&self, widget_key: u64, scope: &UiStateScope) -> Option<&PersistedPanelStackState> {
        match scope {
            UiStateScope::Ephemeral => self.ephemeral.get(&widget_key),
            UiStateScope::Scoped { scope_id, key } => {
                self.scoped.get(scope_id).and_then(|bucket| bucket.get(key))
            }
            UiStateScope::Session(key) => self.session.get(key),
            UiStateScope::Persistent(key) => self.persistent.get(key),
        }
    }

    pub fn set(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        state: PersistedPanelStackState,
    ) -> bool {
        let sanitized = sanitize_persisted_panel_stack_state(&state);
        match scope {
            UiStateScope::Ephemeral => {
                let changed = self.ephemeral.get(&widget_key) != Some(&sanitized);
                self.ephemeral.insert(widget_key, sanitized);
                changed
            }
            UiStateScope::Scoped { scope_id, key } => {
                let bucket = self.scoped.entry(*scope_id).or_default();
                let changed = bucket.get(key) != Some(&sanitized);
                bucket.insert(key.clone(), sanitized);
                changed
            }
            UiStateScope::Session(key) => {
                let changed = self.session.get(key) != Some(&sanitized);
                self.session.insert(key.clone(), sanitized);
                changed
            }
            UiStateScope::Persistent(key) => {
                let changed = self.persistent.get(key) != Some(&sanitized);
                self.persistent.insert(key.clone(), sanitized);
                if changed {
                    self.persistent_dirty = true;
                    self.persistent_revision = self.persistent_revision.saturating_add(1);
                }
                changed
            }
        }
    }

    pub fn remove(&mut self, widget_key: u64, scope: &UiStateScope) -> bool {
        match scope {
            UiStateScope::Ephemeral => self.ephemeral.remove(&widget_key).is_some(),
            UiStateScope::Scoped { scope_id, key } => {
                let removed = self
                    .scoped
                    .get_mut(scope_id)
                    .is_some_and(|bucket| bucket.remove(key).is_some());
                if self.scoped.get(scope_id).is_some_and(FxHashMap::is_empty) {
                    self.scoped.remove(scope_id);
                }
                removed
            }
            UiStateScope::Session(key) => self.session.remove(key).is_some(),
            UiStateScope::Persistent(key) => {
                let removed = self.persistent.remove(key).is_some();
                if removed {
                    self.persistent_dirty = true;
                    self.persistent_revision = self.persistent_revision.saturating_add(1);
                }
                removed
            }
        }
    }

    pub fn clear_ephemeral(&mut self, widget_key: u64) -> bool {
        self.ephemeral.remove(&widget_key).is_some()
    }

    pub fn release_scope(&mut self, scope_id: u64) -> usize {
        self.scoped
            .remove(&scope_id)
            .map_or(0, |bucket| bucket.len())
    }

    #[must_use]
    pub fn export_persisted(&self) -> BTreeMap<PersistKey, PersistedPanelStackState> {
        self.persistent.clone()
    }

    pub fn hydrate_persisted(&mut self, entries: &BTreeMap<PersistKey, PersistedPanelStackState>) {
        self.persistent.clear();
        for (key, state) in entries {
            self.persistent
                .insert(key.clone(), sanitize_persisted_panel_stack_state(state));
        }
        self.persistent_dirty = false;
        self.hydration_generation = self.hydration_generation.saturating_add(1);
    }

    pub fn clear_all_persistent(&mut self) -> bool {
        if self.persistent.is_empty() {
            return false;
        }
        self.persistent.clear();
        self.persistent_dirty = true;
        self.persistent_revision = self.persistent_revision.saturating_add(1);
        self.hydration_generation = self.hydration_generation.saturating_add(1);
        true
    }

    #[must_use]
    pub const fn is_persistent_dirty(&self) -> bool {
        self.persistent_dirty
    }

    #[must_use]
    pub fn take_persistent_dirty(&mut self) -> bool {
        core::mem::replace(&mut self.persistent_dirty, false)
    }

    pub fn clear_persistent_dirty(&mut self) {
        self.persistent_dirty = false;
    }

    #[must_use]
    pub const fn persistent_revision(&self) -> u64 {
        self.persistent_revision
    }

    #[must_use]
    pub const fn hydration_generation(&self) -> u64 {
        self.hydration_generation
    }

    #[must_use]
    pub fn scoped_entry_count(&self, scope_id: u64) -> usize {
        self.scoped.get(&scope_id).map_or(0, FxHashMap::len)
    }

    #[must_use]
    pub fn ephemeral_len(&self) -> usize {
        self.ephemeral.len()
    }

    #[must_use]
    pub fn session_len(&self) -> usize {
        self.session.len()
    }

    #[must_use]
    pub fn persistent_len(&self) -> usize {
        self.persistent.len()
    }
}
