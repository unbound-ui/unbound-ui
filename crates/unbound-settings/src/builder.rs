use serde::Serialize;
use unbound_app::i18n::Locale;
use unbound_app::{AppContext, ViewBuilder};
use unbound_math::Color;
use unbound_settings_core::{
    Namespace, SettingDefinition, SettingsPatch, SettingsStore, ShuangpinScheme, SubscriptionFilter,
};
use unbound_world::NodeId;

use super::bridges::{
    DiagnosticsRuntimeState, DiagnosticsSnapshot, McpRuntimeSnapshot, McpRuntimeState,
    ShortcutsRuntimeState, ShortcutsSnapshot, SystemIntegrationRuntimeState,
    SystemIntegrationSnapshot,
};
use super::event::{SettingsEvent, SettingsViewState, apply_event, apply_settings_to_context};
use super::install_artifacts::InstallArtifactsState;
use super::module::{
    LocaleOption, SettingsModuleDescriptor, SettingsModuleId, SettingsRegistry,
    StandardDesktopCapabilities,
};
use super::search::{SettingsSearchHit, SettingsSearchIndex};
use super::view::{
    SettingsActionDecoder, SettingsRenderHooks, SettingsViewConfig, render_settings_view,
};

#[derive(Debug)]
pub struct SettingsSystem {
    store: SettingsStore,
    registry: SettingsRegistry,
    view_state: SettingsViewState,
}

impl Default for SettingsSystem {
    fn default() -> Self {
        SettingsSystemBuilder::new().build()
    }
}

impl SettingsSystem {
    #[must_use]
    pub fn builder() -> SettingsSystemBuilder {
        SettingsSystemBuilder::new()
    }

    #[must_use]
    pub const fn store(&self) -> &SettingsStore {
        &self.store
    }

    pub fn store_mut(&mut self) -> &mut SettingsStore {
        &mut self.store
    }

    #[must_use]
    pub const fn registry(&self) -> &SettingsRegistry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut SettingsRegistry {
        &mut self.registry
    }

    #[must_use]
    pub const fn view_state(&self) -> &SettingsViewState {
        &self.view_state
    }

    pub fn view_state_mut(&mut self) -> &mut SettingsViewState {
        &mut self.view_state
    }

    #[must_use]
    pub fn resolved_locale(&self) -> Locale {
        super::state::store_resolved_locale(&self.store)
    }

    #[must_use]
    pub fn resolved_locale_with_system(&self, system_locale: Locale) -> Locale {
        super::state::store_resolved_locale_with_system(&self.store, system_locale)
    }

    pub fn apply_event(&mut self, event: &SettingsEvent) {
        apply_event(&mut self.store, &mut self.view_state, event);
    }

    pub fn apply_to_context(
        &self,
        ctx: &mut AppContext,
        system_dark: bool,
        system_accent: Option<Color>,
    ) {
        apply_settings_to_context(&self.store, ctx, system_dark, system_accent);
    }

    #[must_use]
    pub fn search(
        &self,
        query: &str,
        locale: Locale,
        max_results: usize,
    ) -> Vec<SettingsSearchHit> {
        SettingsSearchIndex::search_with_store(
            &self.registry,
            &self.store,
            Some(&self.view_state),
            query,
            locale,
            max_results,
        )
    }

    #[must_use]
    pub fn search_with_shuangpin_scheme(
        &self,
        query: &str,
        locale: Locale,
        scheme: ShuangpinScheme,
        max_results: usize,
    ) -> Vec<SettingsSearchHit> {
        SettingsSearchIndex::search_with_shuangpin_scheme(
            &self.registry,
            &self.store,
            Some(&self.view_state),
            query,
            locale,
            max_results,
            scheme,
        )
    }

    pub fn sync_declarative(&mut self, ctx: &AppContext) -> Vec<SettingsEvent> {
        SettingsActionDecoder::sync_declarative_store(ctx, &mut self.store, &mut self.view_state)
    }

    pub fn render(
        &mut self,
        view: &mut ViewBuilder<'_>,
        key: u64,
        config: &SettingsViewConfig<'_>,
        hooks: &mut dyn SettingsRenderHooks,
    ) -> NodeId {
        render_settings_view(
            view,
            key,
            config,
            &self.store,
            &mut self.view_state,
            &self.registry,
            hooks,
        )
    }

    #[must_use]
    pub fn into_parts(self) -> (SettingsStore, SettingsRegistry, SettingsViewState) {
        (self.store, self.registry, self.view_state)
    }
}

#[derive(Debug)]
pub struct SettingsSystemBuilder {
    store: SettingsStore,
    registry: SettingsRegistry,
    view_state: SettingsViewState,
}

impl Default for SettingsSystemBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsSystemBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            store: SettingsStore::new(),
            registry: SettingsRegistry::with_default_modules(),
            view_state: SettingsViewState::default(),
        }
    }

    #[must_use]
    pub fn standard_desktop(caps: StandardDesktopCapabilities) -> Self {
        let registry = SettingsRegistry::with_standard_desktop_preset(&caps);
        let mut view_state = SettingsViewState::default();
        if let Some(first) = registry.modules().first() {
            view_state.active_module = first.id.clone();
        }
        Self {
            store: SettingsStore::new(),
            registry,
            view_state,
        }
    }

    #[must_use]
    pub fn with_store(mut self, store: SettingsStore) -> Self {
        self.store = store;
        self
    }

    #[must_use]
    pub fn with_registry(mut self, registry: SettingsRegistry) -> Self {
        self.registry = registry;
        self
    }

    #[must_use]
    pub fn with_view_state(mut self, view_state: SettingsViewState) -> Self {
        self.view_state = view_state;
        self
    }

    #[must_use]
    pub fn register_module(mut self, descriptor: SettingsModuleDescriptor) -> Self {
        self.registry.register_module(descriptor);
        self
    }

    #[must_use]
    pub fn register_definition(mut self, definition: SettingDefinition) -> Self {
        self.store.register_definition(definition);
        self
    }

    #[must_use]
    pub fn register_namespace_default<T: Default + Serialize>(
        mut self,
        namespace: &Namespace<T>,
    ) -> Self {
        if !self.store.has_namespace(namespace.name()) {
            let _ = self.store.set_namespace(namespace.name(), &T::default());
            self.store.mark_clean();
            self.store.capture_soft_restart_baseline();
        }
        self
    }

    #[must_use]
    pub fn with_locale_options(mut self, locales: impl IntoIterator<Item = LocaleOption>) -> Self {
        let mut merged = self.registry.locales().to_vec();
        merged.extend(locales);
        self.registry.set_locales(merged);
        self
    }

    #[must_use]
    pub fn with_initial_module(mut self, module_id: impl Into<SettingsModuleId>) -> Self {
        self.view_state.navigate_to(module_id, None);
        self
    }

    #[must_use]
    pub fn with_install_artifacts(mut self, artifacts: InstallArtifactsState) -> Self {
        self.view_state.install_artifacts = artifacts;
        self
    }

    #[must_use]
    pub fn with_shortcuts_snapshot(mut self, snapshot: ShortcutsSnapshot) -> Self {
        self.view_state.shortcuts_runtime.apply_snapshot(snapshot);
        self
    }

    #[must_use]
    pub fn with_shortcuts_runtime(mut self, runtime: ShortcutsRuntimeState) -> Self {
        self.view_state.shortcuts_runtime = runtime;
        self
    }

    #[must_use]
    pub fn enable_shortcuts(mut self) -> Self {
        self.view_state.shortcuts_runtime.enabled = true;
        self
    }

    #[must_use]
    pub fn with_diagnostics_snapshot(mut self, snapshot: DiagnosticsSnapshot) -> Self {
        self.view_state.diagnostics_runtime.apply_snapshot(snapshot);
        self
    }

    #[must_use]
    pub fn with_diagnostics_runtime(mut self, runtime: DiagnosticsRuntimeState) -> Self {
        self.view_state.diagnostics_runtime = runtime;
        self
    }

    #[must_use]
    pub fn enable_diagnostics(mut self) -> Self {
        self.view_state.diagnostics_runtime.enabled = true;
        self
    }

    #[must_use]
    pub fn with_mcp_snapshot(mut self, snapshot: McpRuntimeSnapshot) -> Self {
        self.view_state.mcp_runtime.apply_snapshot(snapshot);
        self
    }

    #[must_use]
    pub fn with_mcp_runtime(mut self, runtime: McpRuntimeState) -> Self {
        self.view_state.mcp_runtime = runtime;
        self
    }

    #[must_use]
    pub fn enable_mcp(mut self) -> Self {
        self.view_state.mcp_runtime.enabled = true;
        self
    }

    #[must_use]
    pub fn with_system_integration_snapshot(mut self, snapshot: SystemIntegrationSnapshot) -> Self {
        self.view_state
            .system_integration_runtime
            .apply_snapshot(snapshot);
        self
    }

    #[must_use]
    pub fn with_system_integration_runtime(
        mut self,
        runtime: SystemIntegrationRuntimeState,
    ) -> Self {
        self.view_state.system_integration_runtime = runtime;
        self
    }

    #[must_use]
    pub fn enable_system_and_permissions(mut self) -> Self {
        self.view_state.system_integration_runtime.enabled = true;
        self
    }

    #[must_use]
    pub fn on_change<F>(mut self, filter: SubscriptionFilter, callback: F) -> Self
    where
        F: Fn(&SettingsPatch) + Send + Sync + 'static,
    {
        let _ = self.store.on_change(filter, callback);
        self
    }

    #[must_use]
    pub fn build(mut self) -> SettingsSystem {
        let resolved = self
            .registry
            .resolve_visible_active_module(&self.view_state.active_module, Some(&self.view_state));
        if resolved != self.view_state.active_module {
            self.view_state.navigate_to(resolved, None);
        }
        SettingsSystem {
            store: self.store,
            registry: self.registry,
            view_state: self.view_state,
        }
    }
}
