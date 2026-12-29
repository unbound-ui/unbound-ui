use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use unbound_installer_bridge::WakeCallback;
use unbound_settings_core::{
    BuiltinModuleId, MigrationPipeline, ResetLevel, ResetOutcome, SettingsPatch, SettingsStore,
    StoreError, SubscriptionFilter, SubscriptionId,
};

use unbound_app::theme_editor_window::{
    ThemeEditorBridge, ThemeEditorHostUpdate, apply_resolved_theme_to_context,
};
use unbound_app::{
    AppContext, ThemeLoadOutcome, ThemeLoadStatus, ThemePersistenceBridge, ThemePersistenceError,
};
use unbound_math::Color;
use unbound_settings::{
    BuiltinSettingsModule, DiagnosticsBridge, McpSettingsBridge, SettingsActionDecoder,
    SettingsEvent, SettingsModuleId, SettingsRegistry, SettingsViewState, ShortcutsBridge,
    SystemIntegrationBridge, apply_event, apply_settings_to_context,
};
use unbound_theme::{
    AccessibilityContext, FloatingTintPreset, ThemeDirtyFlags, ThemeFile, ThemeKind, ThemeMeta,
    ThemeResolveContext, ThemeSet, ThemeStore, resolve_theme_file,
};

use crate::desktop::WakeHandle;
use crate::settings::persistence::{
    FileSettingsPersistence, PersistenceError, PersistenceLoadResult, PersistenceWriteReport,
    SettingsPersistenceBackend, SettingsSnapshot,
};

pub const DEFAULT_DISCRETE_DEBOUNCE_MS: u64 = 150;

pub const DEFAULT_CONTINUOUS_DEBOUNCE_MS: u64 = 600;

pub type SoftRestartHandler = Arc<dyn Fn() + Send + Sync + 'static>;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WriteUrgency {
    Discrete,
    Continuous,
    Immediate,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DebounceConfig {
    pub discrete_delay: Duration,
    pub continuous_delay: Duration,
}

impl Default for DebounceConfig {
    fn default() -> Self {
        Self {
            discrete_delay: Duration::from_millis(DEFAULT_DISCRETE_DEBOUNCE_MS),
            continuous_delay: Duration::from_millis(DEFAULT_CONTINUOUS_DEBOUNCE_MS),
        }
    }
}

impl DebounceConfig {
    #[must_use]
    pub const fn from_millis(discrete_ms: u64, continuous_ms: u64) -> Self {
        Self {
            discrete_delay: Duration::from_millis(discrete_ms),
            continuous_delay: Duration::from_millis(continuous_ms),
        }
    }

    #[must_use]
    fn delay_for(self, urgency: WriteUrgency) -> Duration {
        match urgency {
            WriteUrgency::Discrete => self.discrete_delay,
            WriteUrgency::Continuous => self.continuous_delay,
            WriteUrgency::Immediate => Duration::ZERO,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PersistenceEvent {
    Saved {
        revision: u64,
        bytes_written: usize,
    },
    WriteRejectedFutureVersion {
        revision: u64,
        found: u32,
        current: u32,
    },
    SaveFailed {
        revision: u64,
        message: String,
    },
}

struct PendingWrite {
    snapshot: SettingsSnapshot,
    deadline: Instant,
}

struct WorkerState {
    pending: Option<PendingWrite>,
    in_flight: bool,
    flush_requested: bool,
    shutdown: bool,
    last_saved_revision: u64,
    write_protected: bool,
    last_error: Option<String>,
    events: VecDeque<PersistenceEvent>,
}

struct WorkerShared {
    state: Mutex<WorkerState>,
    wake_worker: Condvar,
    flush_done: Condvar,
    wake_callback: Mutex<Option<WakeCallback>>,
}

impl WorkerShared {
    fn invoke_wake(&self) {
        let cb = self
            .wake_callback
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        if let Some(wake) = cb {
            wake();
        }
    }
}

pub struct SettingsController {
    store: SettingsStore,
    registry: SettingsRegistry,
    view_state: SettingsViewState,
    shortcuts_bridge: Option<Arc<dyn ShortcutsBridge>>,
    diagnostics_bridge: Option<Arc<dyn DiagnosticsBridge>>,
    mcp_bridge: Option<Arc<dyn McpSettingsBridge>>,
    system_integration_bridge: Option<Arc<dyn SystemIntegrationBridge>>,
    theme_editor_bridge: Option<ThemeEditorBridge>,
    theme_store: ThemeStore,
    theme_persistence: Option<Arc<Mutex<ThemePersistenceBridge>>>,
    committed_floating_theme: ThemeFile,
    bridge_revisions: [u64; 4],
    on_soft_restart: Option<SoftRestartHandler>,
    config: DebounceConfig,
    persistence: Arc<dyn SettingsPersistenceBackend>,
    shared: Arc<WorkerShared>,
    worker: Option<JoinHandle<()>>,
}

impl fmt::Debug for SettingsController {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SettingsController")
            .field("store", &self.store)
            .field("config", &self.config)
            .field("last_saved_revision", &self.last_saved_revision())
            .field("has_pending_write", &self.has_pending_write())
            .field("write_protected", &self.is_write_protected())
            .field("has_soft_restart_handler", &self.on_soft_restart.is_some())
            .finish()
    }
}

impl SettingsController {
    #[must_use]
    pub fn new(store: SettingsStore, backend: Arc<dyn SettingsPersistenceBackend>) -> Self {
        Self::with_config(store, backend, DebounceConfig::default())
    }

    #[must_use]
    pub fn with_config(
        mut store: SettingsStore,
        backend: Arc<dyn SettingsPersistenceBackend>,
        config: DebounceConfig,
    ) -> Self {
        store.capture_soft_restart_baseline();
        let initial_write_protected = backend.is_write_protected();
        let shared = Arc::new(WorkerShared {
            state: Mutex::new(WorkerState {
                pending: None,
                in_flight: false,
                flush_requested: false,
                shutdown: false,
                last_saved_revision: 0,
                write_protected: initial_write_protected,
                last_error: None,
                events: VecDeque::new(),
            }),
            wake_worker: Condvar::new(),
            flush_done: Condvar::new(),
            wake_callback: Mutex::new(None),
        });

        let worker_shared = Arc::clone(&shared);
        let worker_backend = Arc::clone(&backend);
        let worker = thread::Builder::new()
            .name("unbound-settings-writer".to_owned())
            .spawn(move || run_writer_loop(worker_shared, worker_backend))
            .ok();

        Self {
            store,
            registry: SettingsRegistry::with_default_modules(),
            view_state: SettingsViewState::default(),
            shortcuts_bridge: None,
            diagnostics_bridge: None,
            mcp_bridge: None,
            system_integration_bridge: None,
            theme_editor_bridge: None,
            theme_store: ThemeStore::safe_default(ThemeKind::Dark),
            theme_persistence: None,
            committed_floating_theme: ThemeFile::new(ThemeMeta::new("default", "Default")),
            bridge_revisions: [0; 4],
            on_soft_restart: None,
            config,
            persistence: backend,
            shared,
            worker,
        }
    }

    pub fn load_from_file(
        persistence: FileSettingsPersistence,
        pipeline: &MigrationPipeline,
        config: DebounceConfig,
    ) -> Result<(Self, PersistenceLoadResult), PersistenceError> {
        let mut load_result = persistence.load(pipeline)?;
        let store = std::mem::take(&mut load_result.store);
        let backend: Arc<dyn SettingsPersistenceBackend> = Arc::new(persistence);
        let mut controller = Self::with_config(store, backend, config);
        if controller.store.is_dirty() {
            let _ = controller.schedule_save_if_dirty(WriteUrgency::Discrete);
        }
        Ok((controller, load_result))
    }

    #[must_use]
    pub fn with_wake_handle(self, wake: WakeHandle) -> Self {
        self.set_wake_handle(Some(wake));
        self
    }

    pub fn set_wake_handle(&self, wake: Option<WakeHandle>) {
        let callback = wake.map(|handle| {
            Arc::new(move || {
                handle.wake();
            }) as WakeCallback
        });
        self.set_wake_callback(callback);
    }

    pub fn set_wake_callback(&self, callback: Option<WakeCallback>) {
        if let Ok(mut guard) = self.shared.wake_callback.lock() {
            *guard = callback;
        }
    }

    #[must_use]
    pub fn with_soft_restart_handler<F>(mut self, handler: F) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.set_soft_restart_handler(Some(Arc::new(handler)));
        self
    }

    pub fn set_soft_restart_handler(&mut self, handler: Option<SoftRestartHandler>) {
        self.on_soft_restart = handler;
    }

    #[must_use]
    pub const fn debounce_config(&self) -> DebounceConfig {
        self.config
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

    pub fn open_shortcuts_page(&mut self) {
        self.view_state.navigate_to(
            SettingsModuleId::Builtin(BuiltinSettingsModule::Shortcuts),
            None,
        );
    }

    pub fn parts_mut(
        &mut self,
    ) -> (
        &mut SettingsStore,
        &mut SettingsViewState,
        &SettingsRegistry,
    ) {
        (&mut self.store, &mut self.view_state, &self.registry)
    }

    #[must_use]
    pub fn with_shortcuts_bridge(mut self, bridge: Arc<dyn ShortcutsBridge>) -> Self {
        self.set_shortcuts_bridge(Some(bridge));
        self
    }

    pub fn set_shortcuts_bridge(&mut self, bridge: Option<Arc<dyn ShortcutsBridge>>) {
        match bridge {
            Some(b) => {
                self.view_state
                    .shortcuts_runtime
                    .apply_snapshot(b.snapshot());
                self.bridge_revisions[0] = b.poll_revision();
                self.shortcuts_bridge = Some(b);
            }
            None => {
                self.shortcuts_bridge = None;
                self.view_state.shortcuts_runtime.enabled = false;
                self.bridge_revisions[0] = 0;
            }
        }
    }

    #[must_use]
    pub fn with_diagnostics_bridge(mut self, bridge: Arc<dyn DiagnosticsBridge>) -> Self {
        self.set_diagnostics_bridge(Some(bridge));
        self
    }

    pub fn set_diagnostics_bridge(&mut self, bridge: Option<Arc<dyn DiagnosticsBridge>>) {
        match bridge {
            Some(b) => {
                self.view_state
                    .diagnostics_runtime
                    .apply_snapshot(b.snapshot());
                self.bridge_revisions[1] = b.poll_revision();
                self.diagnostics_bridge = Some(b);
            }
            None => {
                self.diagnostics_bridge = None;
                self.view_state.diagnostics_runtime.enabled = false;
                self.bridge_revisions[1] = 0;
            }
        }
    }

    #[must_use]
    pub fn with_mcp_bridge(mut self, bridge: Arc<dyn McpSettingsBridge>) -> Self {
        self.set_mcp_bridge(Some(bridge));
        self
    }

    pub fn set_mcp_bridge(&mut self, bridge: Option<Arc<dyn McpSettingsBridge>>) {
        match bridge {
            Some(b) => {
                self.view_state.mcp_runtime.apply_snapshot(b.snapshot());
                self.bridge_revisions[2] = b.poll_revision();
                self.mcp_bridge = Some(b);
            }
            None => {
                self.mcp_bridge = None;
                self.view_state.mcp_runtime.enabled = false;
                self.bridge_revisions[2] = 0;
            }
        }
    }

    #[must_use]
    pub fn with_system_integration_bridge(
        mut self,
        bridge: Arc<dyn SystemIntegrationBridge>,
    ) -> Self {
        self.set_system_integration_bridge(Some(bridge));
        self
    }

    pub fn set_system_integration_bridge(
        &mut self,
        bridge: Option<Arc<dyn SystemIntegrationBridge>>,
    ) {
        match bridge {
            Some(b) => {
                self.view_state
                    .system_integration_runtime
                    .apply_snapshot(b.snapshot());
                self.bridge_revisions[3] = b.poll_revision();
                self.system_integration_bridge = Some(b);
            }
            None => {
                self.system_integration_bridge = None;
                self.view_state.system_integration_runtime.enabled = false;
                self.bridge_revisions[3] = 0;
            }
        }
    }

    #[must_use]
    pub fn theme_store(&self) -> &ThemeStore {
        &self.theme_store
    }

    #[must_use]
    pub fn with_theme_persistence(
        mut self,
        persistence: Arc<Mutex<ThemePersistenceBridge>>,
    ) -> Self {
        self.set_theme_persistence(Some(persistence));
        self
    }

    pub fn set_theme_persistence(
        &mut self,
        persistence: Option<Arc<Mutex<ThemePersistenceBridge>>>,
    ) {
        self.theme_persistence = persistence;
    }

    pub fn with_theme_editor_bridge(mut self, bridge: ThemeEditorBridge) -> Self {
        self.set_theme_editor_bridge(Some(bridge));
        self
    }

    pub fn set_theme_editor_bridge(&mut self, bridge: Option<ThemeEditorBridge>) {
        self.theme_editor_bridge = bridge;
    }

    #[must_use]
    pub fn theme_editor_bridge(&self) -> Option<&ThemeEditorBridge> {
        self.theme_editor_bridge.as_ref()
    }

    #[must_use]
    pub fn committed_floating_theme(&self) -> &ThemeFile {
        &self.committed_floating_theme
    }

    #[must_use]
    pub fn has_custom_floating_theme(&self) -> bool {
        !self.committed_floating_theme.intents.is_empty()
            || !self.committed_floating_theme.overlays.is_empty()
            || !self.committed_floating_theme.metrics.is_empty()
            || !self.committed_floating_theme.palette_overrides.is_empty()
    }

    pub fn load_theme_from_persistence(
        &mut self,
        base: &ThemeSet,
        resolve_ctx: ThemeResolveContext,
    ) -> Result<ThemeLoadOutcome, ThemePersistenceError> {
        let Some(persistence) = self.theme_persistence.as_ref() else {
            return Err(ThemePersistenceError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                "theme_persistence_unavailable",
            )));
        };
        let _ = self.theme_store.set_resolve_context(resolve_ctx);
        let outcome = {
            let mut guard = persistence
                .lock()
                .map_err(|_| io::Error::other("theme_persistence_lock_poisoned"))?;
            guard.load_into_store(&self.theme_store)
        };
        let loaded_file = if outcome.status == ThemeLoadStatus::Loaded {
            self.theme_store
                .current_file()
                .unwrap_or_else(|_| ThemeFile::new(ThemeMeta::new("default", "Default")))
        } else {
            ThemeFile::new(ThemeMeta::new("default", "Default"))
        };
        self.committed_floating_theme = loaded_file.clone();
        self.view_state.floating_theme_preset = loaded_file
            .overlays
            .tint_preset
            .or(loaded_file.intents.tint_preset)
            .unwrap_or_default();
        if let Some(bridge) = self.theme_editor_bridge.as_ref() {
            let (resolved, _) = resolve_theme_file(&loaded_file, base, resolve_ctx);
            bridge.publish_host_update(ThemeEditorHostUpdate {
                resolved,
                dirty_flags: ThemeDirtyFlags::ALL,
                committed_file: Some(loaded_file),
            });
        }
        Ok(outcome)
    }

    pub fn apply_committed_floating_theme_to_context(&self, ctx: &mut AppContext) -> bool {
        if !self.has_custom_floating_theme() {
            return false;
        }
        if self
            .theme_editor_bridge
            .as_ref()
            .is_some_and(ThemeEditorBridge::is_editor_open)
        {
            return false;
        }
        let resolve_ctx = ThemeResolveContext::new(
            AccessibilityContext::new(ctx.theme, ctx.transparency_enabled()),
            ctx.corner_context(),
            ctx.ui_scale(),
        );
        let (resolved, _) = resolve_theme_file(
            &self.committed_floating_theme,
            &ThemeSet::default_set(),
            resolve_ctx,
        );
        let _ = apply_resolved_theme_to_context(ctx, &resolved, ThemeDirtyFlags::ALL);
        true
    }

    pub fn sync_theme_editor_bridge(&mut self, ctx: &mut AppContext) -> bool {
        let Some(bridge) = self.theme_editor_bridge.clone() else {
            return false;
        };
        let bridge_committed = bridge.initial_file();
        if bridge_committed == self.committed_floating_theme {
            return false;
        }
        self.handle_settings_event(
            &SettingsEvent::FloatingThemeCommitted(Box::new(bridge_committed)),
            WriteUrgency::Discrete,
        );
        let _ = self.apply_committed_floating_theme_to_context(ctx);
        true
    }

    pub fn apply_to_context(
        &self,
        ctx: &mut AppContext,
        system_dark: bool,
        system_accent: Option<Color>,
    ) {
        apply_settings_to_context(&self.store, ctx, system_dark, system_accent);
        let _ = self.apply_committed_floating_theme_to_context(ctx);
    }

    pub fn handle_settings_event(&mut self, event: &SettingsEvent, urgency: WriteUrgency) {
        apply_event(&mut self.store, &mut self.view_state, event);

        match event {
            SettingsEvent::ShortcutsPresetSelected(preset) => {
                if let Some(bridge) = &self.shortcuts_bridge {
                    match bridge.apply_preset(preset) {
                        Ok(snap) => {
                            self.view_state.shortcuts_runtime.apply_snapshot(snap);
                            self.bridge_revisions[0] = bridge.poll_revision();
                        }
                        Err(err) => {
                            self.view_state.shortcuts_runtime.last_status_message = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::ShortcutsBindingSubmitted { command_id, .. }
                if !self.view_state.is_shortcuts_conflict_confirm_open() =>
            {
                if let Some(bridge) = &self.shortcuts_bridge {
                    let bindings = self
                        .store
                        .builtin()
                        .shortcuts
                        .custom_bindings
                        .get(command_id)
                        .cloned()
                        .unwrap_or_default();
                    if let Ok(snap) = bridge.set_bindings(command_id, bindings) {
                        self.view_state.shortcuts_runtime.apply_snapshot(snap);
                        self.bridge_revisions[0] = bridge.poll_revision();
                    }
                }
            }
            SettingsEvent::ShortcutsConflictOverrideConfirmed => {
                if let Some(bridge) = &self.shortcuts_bridge {
                    for (cmd_id, bindings) in &self.store.builtin().shortcuts.custom_bindings {
                        let _ = bridge.set_bindings(cmd_id, bindings.clone());
                    }
                    self.view_state
                        .shortcuts_runtime
                        .apply_snapshot(bridge.snapshot());
                    self.bridge_revisions[0] = bridge.poll_revision();
                }
            }
            SettingsEvent::ShortcutsResetDefaultConfirmed => {
                if let Some(bridge) = &self.shortcuts_bridge {
                    match bridge.reset_all() {
                        Ok(snap) => {
                            self.view_state.shortcuts_runtime.apply_snapshot(snap);
                            self.bridge_revisions[0] = bridge.poll_revision();
                        }
                        Err(err) => {
                            self.view_state.shortcuts_runtime.last_status_message = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::ShortcutsImportJsonRequested(json) => {
                if let Err(err) = serde_json::from_str::<serde_json::Value>(json) {
                    let msg = err.to_string();
                    self.view_state.shortcuts_import_error = Some(msg.clone());
                    self.view_state.shortcuts_runtime.last_status_message = Some(msg);
                    return;
                }
                if let Some(bridge) = &self.shortcuts_bridge {
                    match bridge.import_json(json) {
                        Ok(snap) => {
                            self.view_state.shortcuts_runtime.apply_snapshot(snap);
                            self.view_state.shortcuts_runtime.last_status_message = None;
                            self.view_state.shortcuts_import_error = None;
                            self.view_state.active_modal = None;
                            self.bridge_revisions[0] = bridge.poll_revision();
                        }
                        Err(err) => {
                            self.view_state.shortcuts_import_error = Some(err.clone());
                            self.view_state.shortcuts_runtime.last_status_message = Some(err);
                        }
                    }
                } else {
                    self.view_state.shortcuts_import_error =
                        Some("shortcuts_bridge_unavailable".to_owned());
                }
            }
            SettingsEvent::ShortcutsExportMarkdownRequested => {
                if let Some(bridge) = &self.shortcuts_bridge {
                    match bridge.export_markdown() {
                        Ok(md) => {
                            self.view_state.shortcuts_runtime.last_exported_markdown = Some(md);
                            self.view_state.shortcuts_runtime.last_status_message = None;
                        }
                        Err(err) => {
                            self.view_state.shortcuts_runtime.last_status_message = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::DiagnosticsChanged(_) => {
                if let Some(bridge) = &self.diagnostics_bridge {
                    match bridge.apply_config(&self.store.builtin().diagnostics) {
                        Ok(()) => {
                            self.bridge_revisions[1] = bridge.poll_revision();
                        }
                        Err(err) => {
                            self.view_state.diagnostics_runtime.last_status_message = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::DiagnosticsOpenLogDirRequested => {
                if let Some(bridge) = &self.diagnostics_bridge {
                    match bridge.open_log_directory() {
                        Ok(path) => {
                            self.view_state.diagnostics_runtime.last_status_message =
                                Some(format!("Opened log directory: {path}"));
                        }
                        Err(err) => {
                            self.view_state.diagnostics_runtime.last_status_message = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::DiagnosticsOpenDevToolsRequested => {
                if let Some(bridge) = &self.diagnostics_bridge {
                    match bridge.open_devtools_console() {
                        Ok(()) => {
                            self.view_state.diagnostics_runtime.last_status_message =
                                Some("DevTools console opened".to_owned());
                        }
                        Err(err) => {
                            self.view_state.diagnostics_runtime.last_status_message = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::DiagnosticsExportBundleRequested => {
                if let Some(bridge) = &self.diagnostics_bridge {
                    match bridge.export_redacted_bundle() {
                        Ok(bundle_path) => {
                            self.view_state.diagnostics_runtime.last_bundle_path =
                                Some(bundle_path.clone());
                            self.view_state.diagnostics_runtime.last_status_message =
                                Some(format!("Diagnostic bundle saved: {bundle_path}"));
                            self.bridge_revisions[1] = bridge.poll_revision();
                        }
                        Err(err) => {
                            self.view_state.diagnostics_runtime.last_status_message = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::McpChanged(_)
            | SettingsEvent::McpEnableUiControlConfirmed
            | SettingsEvent::McpEnableAdminConfirmed
            | SettingsEvent::McpEnableRemoteExposureConfirmed => {
                if let Some(bridge) = &self.mcp_bridge {
                    match bridge.apply_config(&self.store.builtin().mcp) {
                        Ok(snap) => {
                            self.view_state.mcp_runtime.apply_snapshot(snap);
                            self.bridge_revisions[2] = bridge.poll_revision();
                        }
                        Err(err) => {
                            self.view_state.mcp_runtime.last_error = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::McpRotateTokenRequested => {
                if let Some(bridge) = &self.mcp_bridge {
                    match bridge.rotate_bearer_token() {
                        Ok(preview) => {
                            self.view_state.mcp_runtime.masked_token_preview = preview;
                            self.view_state.mcp_runtime.last_status_message =
                                Some("Bearer token rotated".to_owned());
                            self.bridge_revisions[2] = bridge.poll_revision();
                        }
                        Err(err) => {
                            self.view_state.mcp_runtime.last_error = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::SystemAndPermissionsChanged(_) => {
                if let Some(bridge) = &self.system_integration_bridge {
                    let sys = &self.store.builtin().system_and_permissions;
                    if let Err(err) =
                        bridge.set_launch_at_login(sys.launch_at_login, sys.start_minimized_to_tray)
                    {
                        self.view_state
                            .system_integration_runtime
                            .last_status_message = Some(err);
                    }
                    if let Err(err) = bridge.set_privacy_options(
                        sys.hide_recent_in_taskbar,
                        sys.redact_paths_in_reports,
                    ) {
                        self.view_state
                            .system_integration_runtime
                            .last_status_message = Some(err);
                    }
                    self.bridge_revisions[3] = bridge.poll_revision();
                }
            }
            SettingsEvent::SystemReopenWelcomeRequested => {
                if let Some(bridge) = &self.system_integration_bridge {
                    match bridge.reopen_welcome_page() {
                        Ok(()) => {
                            self.view_state
                                .system_integration_runtime
                                .last_status_message = Some("Welcome page reopened".to_owned());
                        }
                        Err(err) => {
                            self.view_state
                                .system_integration_runtime
                                .last_status_message = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::SystemPermissionToggled {
                permission_id,
                granted,
            } => {
                if let Some(bridge) = &self.system_integration_bridge {
                    match bridge.set_permission(permission_id, *granted) {
                        Ok(snap) => {
                            self.view_state
                                .system_integration_runtime
                                .apply_snapshot(snap);
                            self.bridge_revisions[3] = bridge.poll_revision();
                        }
                        Err(err) => {
                            self.view_state
                                .system_integration_runtime
                                .last_status_message = Some(err);
                        }
                    }
                }
            }
            SettingsEvent::ThemeEditorOpenRequested => {
                if let Some(bridge) = &self.theme_editor_bridge {
                    bridge.request_open();
                }
            }
            SettingsEvent::FloatingThemePresetSelected(preset) => {
                let mut next_file = self.committed_floating_theme.clone();
                next_file.intents.tint_preset = Some(*preset);
                next_file.overlays.tint_preset = Some(*preset);
                self.committed_floating_theme = next_file.clone();
                let _ = self.theme_store.replace_file(next_file.clone(), None);
                if let Some(persistence) = &self.theme_persistence
                    && let Ok(mut guard) = persistence.lock()
                {
                    let _ = guard.save_now(&self.theme_store);
                }
                if let Some(bridge) = &self.theme_editor_bridge {
                    let env = bridge.host_env();
                    let resolve_ctx =
                        ThemeResolveContext::new(env.a11y, env.corner_ctx, env.dpi_scale);
                    let (resolved, _) =
                        resolve_theme_file(&next_file, &ThemeSet::default_set(), resolve_ctx);
                    bridge.publish_host_update(ThemeEditorHostUpdate {
                        resolved,
                        dirty_flags: ThemeDirtyFlags::ALL,
                        committed_file: Some(next_file),
                    });
                }
            }
            SettingsEvent::FloatingThemeCommitted(file) => {
                self.committed_floating_theme = (**file).clone();
                let _ = self.theme_store.replace_file((**file).clone(), None);
                if let Some(persistence) = &self.theme_persistence
                    && let Ok(mut guard) = persistence.lock()
                {
                    let _ = guard.save_now(&self.theme_store);
                }
            }
            SettingsEvent::ResetRequested(None | Some(BuiltinSettingsModule::Appearance)) => {
                self.view_state.floating_theme_preset = FloatingTintPreset::default();
                self.committed_floating_theme =
                    ThemeFile::new(ThemeMeta::new("default", "Default"));
                let _ = self
                    .theme_store
                    .replace_file(self.committed_floating_theme.clone(), None);
                if let Some(persistence) = &self.theme_persistence
                    && let Ok(mut guard) = persistence.lock()
                {
                    let _ = guard.save_now(&self.theme_store);
                }
            }
            SettingsEvent::SoftRestartRequested => {
                let _ = self.flush();
                if let Some(handler) = self.on_soft_restart.clone() {
                    handler();
                }
            }
            _ => {}
        }

        let _ = self.schedule_save_if_dirty(urgency);
    }

    pub fn decode_and_handle_action(
        &mut self,
        action_key: u64,
        ctx: &mut AppContext,
        system_dark: bool,
        system_accent: Option<Color>,
    ) -> Option<SettingsEvent> {
        let view_config = unbound_settings::SettingsViewConfig::new(ctx.locale())
            .with_system_dark(system_dark)
            .with_system_accent(system_accent)
            .with_system_transparency(ctx.transparency_enabled());
        SettingsActionDecoder::sync_text_inputs(
            ctx,
            &mut self.view_state,
            &self.registry,
            &view_config,
        );
        let decoded = SettingsActionDecoder::decode_with_locale(
            action_key,
            &self.store,
            &mut self.view_state,
            &self.registry,
            ctx.locale(),
        )
        .or_else(|| ctx.take_action::<SettingsEvent>(action_key))?;
        let urgency = if SettingsActionDecoder::is_draggable_control_key(action_key) {
            WriteUrgency::Continuous
        } else {
            WriteUrgency::Discrete
        };
        self.handle_settings_event(&decoded, urgency);
        self.apply_to_context(ctx, system_dark, system_accent);
        Some(decoded)
    }

    pub fn poll_bridges(&mut self) -> bool {
        let mut changed = false;
        if let Some(bridge) = &self.shortcuts_bridge {
            let rev = bridge.poll_revision();
            if rev != self.bridge_revisions[0] {
                self.bridge_revisions[0] = rev;
                self.view_state
                    .shortcuts_runtime
                    .apply_snapshot(bridge.snapshot());
                changed = true;
            }
        }
        if let Some(bridge) = &self.diagnostics_bridge {
            let rev = bridge.poll_revision();
            if rev != self.bridge_revisions[1] {
                self.bridge_revisions[1] = rev;
                self.view_state
                    .diagnostics_runtime
                    .apply_snapshot(bridge.snapshot());
                changed = true;
            }
        }
        if let Some(bridge) = &self.mcp_bridge {
            let rev = bridge.poll_revision();
            if rev != self.bridge_revisions[2] {
                self.bridge_revisions[2] = rev;
                self.view_state
                    .mcp_runtime
                    .apply_snapshot(bridge.snapshot());
                changed = true;
            }
        }
        if let Some(bridge) = &self.system_integration_bridge {
            let rev = bridge.poll_revision();
            if rev != self.bridge_revisions[3] {
                self.bridge_revisions[3] = rev;
                self.view_state
                    .system_integration_runtime
                    .apply_snapshot(bridge.snapshot());
                changed = true;
            }
        }
        if changed {
            self.shared.invoke_wake();
        }
        changed
    }

    pub fn on_change<F>(&mut self, filter: SubscriptionFilter, callback: F) -> SubscriptionId
    where
        F: Fn(&SettingsPatch) + Send + Sync + 'static,
    {
        self.store.on_change(filter, callback)
    }

    pub fn unsubscribe(&mut self, id: SubscriptionId) -> bool {
        self.store.unsubscribe(id)
    }

    pub fn set_value(
        &mut self,
        key: &str,
        raw_value: Value,
        urgency: WriteUrgency,
    ) -> Result<SettingsPatch, StoreError> {
        let patch = self.store.set_value(key, raw_value)?;
        if !patch.is_empty() {
            let _ = self.schedule_save_if_dirty(urgency)?;
        }
        Ok(patch)
    }

    pub fn update_builtin<F>(
        &mut self,
        module: BuiltinModuleId,
        urgency: WriteUrgency,
        mutate: F,
    ) -> SettingsPatch
    where
        F: FnOnce(&mut unbound_settings_core::BuiltinSettingsData),
    {
        let patch = self.store.update_builtin(module, mutate);
        if !patch.is_empty() {
            let _ = self.schedule_save_if_dirty(urgency);
        }
        patch
    }

    pub fn set_namespace<T: Serialize>(
        &mut self,
        namespace: &str,
        value: &T,
        urgency: WriteUrgency,
    ) -> Result<SettingsPatch, StoreError> {
        let patch = self.store.set_namespace(namespace, value)?;
        if !patch.is_empty() {
            let _ = self.schedule_save_if_dirty(urgency)?;
        }
        Ok(patch)
    }

    pub fn reset(
        &mut self,
        level: &ResetLevel,
        urgency: WriteUrgency,
    ) -> Result<(ResetOutcome, SettingsPatch), StoreError> {
        let (outcome, patch) = self.store.reset(level)?;
        if !patch.is_empty() {
            let _ = self.schedule_save_if_dirty(urgency)?;
        }
        Ok((outcome, patch))
    }

    pub fn schedule_save_if_dirty(&mut self, urgency: WriteUrgency) -> Result<bool, StoreError> {
        if !self.store.is_dirty() {
            return Ok(false);
        }
        let snapshot = SettingsSnapshot::from_store(&self.store)?;
        let _ = self.store.take_dirty();
        self.enqueue_snapshot(snapshot, urgency);
        Ok(true)
    }

    pub fn flush(&mut self) -> Result<(), StoreError> {
        if self.store.is_dirty() {
            let snapshot = SettingsSnapshot::from_store(&self.store)?;
            let _ = self.store.take_dirty();
            self.enqueue_snapshot(snapshot, WriteUrgency::Immediate);
        }

        if self.worker.is_none() {
            let pending_snapshot = self.shared.state.lock().ok().and_then(|mut guard| {
                guard.flush_requested = false;
                guard.pending.take().map(|pw| pw.snapshot)
            });
            if let Some(snapshot) = pending_snapshot {
                let result = self.persistence.save_snapshot(&snapshot);
                record_write_result(&self.shared, snapshot.revision, result);
                self.shared.invoke_wake();
            }
            return Ok(());
        }

        if let Ok(mut guard) = self.shared.state.lock()
            && (guard.pending.is_some() || guard.in_flight)
        {
            guard.flush_requested = true;
            self.shared.wake_worker.notify_one();
            while guard.pending.is_some() || guard.in_flight {
                guard = match self.shared.flush_done.wait(guard) {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
            }
        }
        Ok(())
    }

    pub fn poll_persistence_events(&mut self) -> Vec<PersistenceEvent> {
        self.shared
            .state
            .lock()
            .map_or_else(|_| Vec::new(), |mut state| state.events.drain(..).collect())
    }

    #[must_use]
    pub fn last_saved_revision(&self) -> u64 {
        self.shared
            .state
            .lock()
            .map_or(0, |state| state.last_saved_revision)
    }

    #[must_use]
    pub fn has_pending_write(&self) -> bool {
        self.store.is_dirty()
            || self
                .shared
                .state
                .lock()
                .is_ok_and(|state| state.pending.is_some() || state.in_flight)
    }

    #[must_use]
    pub fn is_write_protected(&self) -> bool {
        self.shared
            .state
            .lock()
            .is_ok_and(|state| state.write_protected)
    }

    #[must_use]
    pub fn last_error(&self) -> Option<String> {
        self.shared
            .state
            .lock()
            .ok()
            .and_then(|state| state.last_error.clone())
    }

    fn enqueue_snapshot(&self, snapshot: SettingsSnapshot, urgency: WriteUrgency) {
        let deadline = Instant::now() + self.config.delay_for(urgency);
        if let Ok(mut guard) = self.shared.state.lock() {
            guard.pending = Some(PendingWrite { snapshot, deadline });
            if urgency == WriteUrgency::Immediate {
                guard.flush_requested = true;
            }
            self.shared.wake_worker.notify_one();
        }
    }
}

impl Drop for SettingsController {
    fn drop(&mut self) {
        if self.worker.is_none() {
            let _ = self.flush();
            return;
        }
        if self.store.is_dirty()
            && let Ok(snapshot) = SettingsSnapshot::from_store(&self.store)
        {
            let _ = self.store.take_dirty();
            self.enqueue_snapshot(snapshot, WriteUrgency::Immediate);
        }
        if let Ok(mut guard) = self.shared.state.lock() {
            guard.shutdown = true;
            guard.flush_requested = true;
            self.shared.wake_worker.notify_one();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn run_writer_loop(shared: Arc<WorkerShared>, backend: Arc<dyn SettingsPersistenceBackend>) {
    loop {
        let snapshot_to_write = {
            let mut guard = match shared.state.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            loop {
                if let Some(pending) = &guard.pending {
                    let now = Instant::now();
                    if guard.shutdown || guard.flush_requested || now >= pending.deadline {
                        let pw = guard.pending.take();
                        guard.in_flight = pw.is_some();
                        break pw.map(|item| item.snapshot);
                    }
                    let wait_for = pending.deadline.saturating_duration_since(now);
                    guard = match shared.wake_worker.wait_timeout(guard, wait_for) {
                        Ok((g, _)) => g,
                        Err(poisoned) => poisoned.into_inner().0,
                    };
                } else {
                    if guard.flush_requested {
                        guard.flush_requested = false;
                        shared.flush_done.notify_all();
                    }
                    if guard.shutdown {
                        return;
                    }
                    guard = match shared.wake_worker.wait(guard) {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                }
            }
        };

        let Some(snapshot) = snapshot_to_write else {
            continue;
        };

        let result = backend.save_snapshot(&snapshot);
        record_write_result(&shared, snapshot.revision, result);
        shared.invoke_wake();
        finish_in_flight_write(&shared);
    }
}

fn record_write_result(
    shared: &WorkerShared,
    revision: u64,
    result: Result<PersistenceWriteReport, PersistenceError>,
) {
    let mut guard = match shared.state.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    match result {
        Ok(report) => {
            guard.last_saved_revision = report.revision;
            guard.last_error = None;
            guard.events.push_back(PersistenceEvent::Saved {
                revision: report.revision,
                bytes_written: report.bytes_written,
            });
        }
        Err(PersistenceError::FutureSchemaVersion { found, current }) => {
            guard.write_protected = true;
            guard.last_error = Some(format!(
                "future schema version {found} exceeds supported version {current}"
            ));
            guard
                .events
                .push_back(PersistenceEvent::WriteRejectedFutureVersion {
                    revision,
                    found,
                    current,
                });
        }
        Err(err) => {
            let message = err.to_string();
            guard.last_error = Some(message.clone());
            guard
                .events
                .push_back(PersistenceEvent::SaveFailed { revision, message });
        }
    }
}

fn finish_in_flight_write(shared: &WorkerShared) {
    let mut guard = match shared.state.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.in_flight = false;
    if guard.pending.is_none() {
        guard.flush_requested = false;
        shared.flush_done.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use unbound_settings::{BuiltinSettingsModule, SettingsModuleId};
    use unbound_settings_core::SettingsStore;

    use super::SettingsController;
    use crate::settings::persistence::InMemorySettingsPersistence;

    #[test]
    fn open_shortcuts_page_navigates_to_shortcuts_and_clears_subpage() {
        let mut controller = SettingsController::new(
            SettingsStore::new(),
            Arc::new(InMemorySettingsPersistence::new()),
        );
        controller.view_state_mut().navigate_to(
            SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            Some("theme-detail".to_owned()),
        );
        controller.view_state_mut().nav_drawer_open = true;

        controller.open_shortcuts_page();

        assert_eq!(
            controller.view_state().active_module,
            SettingsModuleId::Builtin(BuiltinSettingsModule::Shortcuts)
        );
        assert!(controller.view_state().current_subpage().is_none());
        assert!(!controller.view_state().nav_drawer_open);
    }

    #[test]
    fn floating_theme_preset_and_editor_bridge_persist_and_reload() {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicU64, Ordering};

        use unbound_app::theme_editor_window::{
            ThemeEditorBridge, ThemeEditorHostEnv, ThemeEditorHostUpdate,
        };
        use unbound_app::{AppContext, ThemeLoadStatus, ThemePersistenceBridge};
        use unbound_math::Vec2;
        use unbound_settings::SettingsEvent;
        use unbound_theme::{
            AccessibilityContext, CornerContext, FloatingTintPreset, ThemeDirtyFlags, ThemeFile,
            ThemeKind, ThemeMeta, ThemeResolveContext, ThemeSet, resolve_theme_file,
        };

        use crate::settings::controller::WriteUrgency;

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "unbound_ui_controller_floating_theme_{}_{id}",
            std::process::id()
        ));
        let path = dir.join("floating_theme.json");
        let persistence = Arc::new(Mutex::new(ThemePersistenceBridge::with_default_debounce(
            &path,
        )));
        let bridge = ThemeEditorBridge::new(
            ThemeFile::new(ThemeMeta::new("default", "Default")),
            ThemeEditorHostEnv {
                host_theme: ThemeKind::Dark,
                host_title: "Test Host".to_owned(),
                ..ThemeEditorHostEnv::default()
            },
        );

        let mut controller = SettingsController::new(
            SettingsStore::new(),
            Arc::new(InMemorySettingsPersistence::new()),
        )
        .with_theme_persistence(Arc::clone(&persistence))
        .with_theme_editor_bridge(bridge.clone());

        controller.handle_settings_event(
            &SettingsEvent::ThemeEditorOpenRequested,
            WriteUrgency::Discrete,
        );
        assert!(bridge.take_open_request());

        controller.handle_settings_event(
            &SettingsEvent::FloatingThemePresetSelected(FloatingTintPreset::DeepClear),
            WriteUrgency::Discrete,
        );
        assert_eq!(
            controller.view_state().floating_theme_preset,
            FloatingTintPreset::DeepClear
        );
        assert_eq!(
            controller.committed_floating_theme().overlays.tint_preset,
            Some(FloatingTintPreset::DeepClear)
        );
        assert!(bridge.take_host_update().is_some());

        let mut edited = controller.committed_floating_theme().clone();
        edited.overlays.tint_preset = Some(FloatingTintPreset::WarmPaper);
        edited.overlays.surface_opacity = Some(0.84);
        let resolve_ctx = ThemeResolveContext::new(
            AccessibilityContext::new(ThemeKind::Dark, true),
            CornerContext::default(),
            1.0,
        );
        let (resolved, _) = resolve_theme_file(&edited, &ThemeSet::default_set(), resolve_ctx);
        bridge.publish_host_update(ThemeEditorHostUpdate {
            resolved,
            dirty_flags: ThemeDirtyFlags::ALL,
            committed_file: Some(edited),
        });

        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        ctx.theme = ThemeKind::Dark;
        assert!(controller.sync_theme_editor_bridge(&mut ctx));
        assert_eq!(
            controller.view_state().floating_theme_preset,
            FloatingTintPreset::WarmPaper
        );

        let mut restarted = SettingsController::new(
            SettingsStore::new(),
            Arc::new(InMemorySettingsPersistence::new()),
        )
        .with_theme_persistence(persistence);
        let loaded = restarted
            .load_theme_from_persistence(&ThemeSet::default_set(), resolve_ctx)
            .expect("reload committed theme after restart");
        assert_eq!(loaded.status, ThemeLoadStatus::Loaded);
        assert_eq!(
            restarted.view_state().floating_theme_preset,
            FloatingTintPreset::WarmPaper
        );
        assert_eq!(
            restarted
                .committed_floating_theme()
                .overlays
                .surface_opacity,
            Some(0.84)
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
