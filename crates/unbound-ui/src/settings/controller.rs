//! Layer 2 统一运行时设置协调器底座（[`SettingsController`]）。
//!
//! 严格遵循 ADR-0062 分层边界，仅依赖纯内存核心 [`SettingsStore`] 与 Layer 2 持久化契约
//! [`SettingsPersistenceBackend`]（零触碰 `unbound-settings` 视图文件）：
//! - 托管 [`SettingsStore`] 变更写入、订阅分发（`on_change`）与 `dirty`/`revision` 状态同步；
//! - 内置后台线程双档防抖写盘协调器（[`WriteUrgency::Discrete`] 短防抖 vs
//!   [`WriteUrgency::Continuous`] 长防抖，防止滑块拖拽引发磁盘 I/O 风暴）；
//! - 每次后台落盘完成（成功、失败或高版本拒写）均记录 [`PersistenceEvent`] 并通过
//!   [`WakeHandle::wake`] / [`WakeCallback`] 唤醒静止帧循环；
//! - 析构（`Drop`）时自动冲刷未落盘脏快照并优雅回收后台写盘线程。

use std::collections::VecDeque;
use std::fmt;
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

use unbound_app::AppContext;
use unbound_math::Color;
use unbound_settings::{
    BuiltinSettingsModule, DiagnosticsBridge, McpSettingsBridge, SettingsActionDecoder,
    SettingsEvent, SettingsModuleId, SettingsRegistry, SettingsViewState, ShortcutsBridge,
    SystemIntegrationBridge, apply_event, apply_settings_to_context,
};

use crate::desktop::WakeHandle;
use crate::settings::persistence::{
    FileSettingsPersistence, PersistenceError, PersistenceLoadResult, PersistenceWriteReport,
    SettingsPersistenceBackend, SettingsSnapshot,
};

/// 离散设置变更默认防抖延迟（毫秒）。
pub const DEFAULT_DISCRETE_DEBOUNCE_MS: u64 = 150;

/// 连续高频变更（如滑块拖拽）默认防抖延迟（毫秒）。
pub const DEFAULT_CONTINUOUS_DEBOUNCE_MS: u64 = 600;

/// 软重启请求触发时的可选宿主回调类型。
pub type SoftRestartHandler = Arc<dyn Fn() + Send + Sync + 'static>;

/// 写盘紧急度 / 双档防抖策略。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WriteUrgency {
    /// 离散设置项变更（开关、下拉、单选等）：使用短防抖窗口。
    Discrete,
    /// 连续高频变更（滑块拖拽、取色器连续拖动等）：使用长防抖窗口合并写盘。
    Continuous,
    /// 立即落盘（跳过防抖窗口，如显式提交或退出冲刷）。
    Immediate,
}

/// 双档防抖配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DebounceConfig {
    /// 离散变更短防抖窗口。
    pub discrete_delay: Duration,
    /// 连续拖动长防抖窗口。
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
    /// 以毫秒数构造自定义双档防抖配置。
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

/// 后台持久化线程向主线程回报的事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PersistenceEvent {
    /// 快照已成功原子落盘。
    Saved {
        /// 成功落盘的版本号。
        revision: u64,
        /// 写入字节数。
        bytes_written: usize,
    },
    /// 磁盘文件存在更高 `schema_version`，写盘被明确拒绝以保护用户配置。
    WriteRejectedFutureVersion {
        /// 被拒绝写入的快照版本号。
        revision: u64,
        /// 磁盘发现的更高版本号。
        found: u32,
        /// 当前引擎支持的最高版本号。
        current: u32,
    },
    /// 持久化写入发生编解码或 I/O 错误。
    SaveFailed {
        /// 失败的快照版本号。
        revision: u64,
        /// 错误详情。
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

/// 统一设置运行时协调器底座（托管 [`SettingsStore`]、订阅通知、后台双档防抖持久化与
/// [`WakeHandle`] 唤醒）。
pub struct SettingsController {
    store: SettingsStore,
    registry: SettingsRegistry,
    view_state: SettingsViewState,
    shortcuts_bridge: Option<Arc<dyn ShortcutsBridge>>,
    diagnostics_bridge: Option<Arc<dyn DiagnosticsBridge>>,
    mcp_bridge: Option<Arc<dyn McpSettingsBridge>>,
    system_integration_bridge: Option<Arc<dyn SystemIntegrationBridge>>,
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
    /// 使用默认双档防抖配置（150ms / 600ms）创建 [`SettingsController`]。
    #[must_use]
    pub fn new(store: SettingsStore, backend: Arc<dyn SettingsPersistenceBackend>) -> Self {
        Self::with_config(store, backend, DebounceConfig::default())
    }

    /// 使用自定义 [`DebounceConfig`] 创建 [`SettingsController`] 并启动后台写盘线程。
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
            bridge_revisions: [0; 4],
            on_soft_restart: None,
            config,
            persistence: backend,
            shared,
            worker,
        }
    }

    /// 从 [`FileSettingsPersistence`] 加载配置并直接构造 [`SettingsController`]。
    ///
    /// 若加载过程中发生了版本迁移（`store.is_dirty()` 为真），自动按 [`WriteUrgency::Discrete`]
    /// 调度一次后台落盘以持久化新版本文档。
    ///
    /// # Errors
    /// 磁盘文件存在更高 `schema_version`、迁移管线报错或底层 I/O 失败时返回 [`PersistenceError`]。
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

    /// 链式绑定窗口 [`WakeHandle`]，每次后台落盘结束后自动唤醒静止帧循环。
    #[must_use]
    pub fn with_wake_handle(self, wake: WakeHandle) -> Self {
        self.set_wake_handle(Some(wake));
        self
    }

    /// 绑定或解绑窗口 [`WakeHandle`]。
    pub fn set_wake_handle(&self, wake: Option<WakeHandle>) {
        let callback = wake.map(|handle| {
            Arc::new(move || {
                handle.wake();
            }) as WakeCallback
        });
        self.set_wake_callback(callback);
    }

    /// 绑定或解绑通用 [`WakeCallback`]（便于无窗口环境或测试直接观察唤醒信号）。
    pub fn set_wake_callback(&self, callback: Option<WakeCallback>) {
        if let Ok(mut guard) = self.shared.wake_callback.lock() {
            *guard = callback;
        }
    }

    /// 链式注册软重启宿主回调；收到 [`SettingsEvent::SoftRestartRequested`] 时先自动 `flush()`
    /// 落盘防抖脏数据，再调用该回调。
    #[must_use]
    pub fn with_soft_restart_handler<F>(mut self, handler: F) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.set_soft_restart_handler(Some(Arc::new(handler)));
        self
    }

    /// 注册或解绑软重启宿主回调。
    pub fn set_soft_restart_handler(&mut self, handler: Option<SoftRestartHandler>) {
        self.on_soft_restart = handler;
    }

    /// 返回当前生效的双档防抖配置。
    #[must_use]
    pub const fn debounce_config(&self) -> DebounceConfig {
        self.config
    }

    /// 返回托管的 [`SettingsStore`] 只读引用。
    #[must_use]
    pub const fn store(&self) -> &SettingsStore {
        &self.store
    }

    /// 返回托管的 [`SettingsStore`] 可变引用。
    ///
    /// 若通过该入口直接修改了设置值，请随后调用 [`Self::schedule_save_if_dirty`] 以触发防抖落盘。
    pub fn store_mut(&mut self) -> &mut SettingsStore {
        &mut self.store
    }

    /// 返回托管的 [`SettingsRegistry`] 只读引用。
    #[must_use]
    pub const fn registry(&self) -> &SettingsRegistry {
        &self.registry
    }

    /// 返回托管的 [`SettingsRegistry`] 可变引用。
    pub fn registry_mut(&mut self) -> &mut SettingsRegistry {
        &mut self.registry
    }

    /// 返回托管的 [`SettingsViewState`] 只读引用。
    #[must_use]
    pub const fn view_state(&self) -> &SettingsViewState {
        &self.view_state
    }

    /// 返回托管的 [`SettingsViewState`] 可变引用。
    pub fn view_state_mut(&mut self) -> &mut SettingsViewState {
        &mut self.view_state
    }

    /// 直接导航至内置快捷键管理页（复用 [`SettingsViewState::navigate_to`]）。
    pub fn open_shortcuts_page(&mut self) {
        self.view_state.navigate_to(
            SettingsModuleId::Builtin(BuiltinSettingsModule::Shortcuts),
            None,
        );
    }

    /// 拆分借用托管的 [`SettingsStore`]、[`SettingsViewState`] 与 [`SettingsRegistry`]，
    /// 供设置视图渲染、声明式输入同步与外部桥接器在单次调用中无冲突地同时访问。
    pub fn parts_mut(
        &mut self,
    ) -> (
        &mut SettingsStore,
        &mut SettingsViewState,
        &SettingsRegistry,
    ) {
        (&mut self.store, &mut self.view_state, &self.registry)
    }

    /// 链式注册快捷键零重依赖 Bridge（自动拉取初始快照并激活 `Shortcuts` 条件内置模块）。
    #[must_use]
    pub fn with_shortcuts_bridge(mut self, bridge: Arc<dyn ShortcutsBridge>) -> Self {
        self.set_shortcuts_bridge(Some(bridge));
        self
    }

    /// 注册或解绑快捷键 Bridge。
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

    /// 链式注册诊断与性能零重依赖 Bridge（自动激活 `Diagnostics` 条件内置模块）。
    #[must_use]
    pub fn with_diagnostics_bridge(mut self, bridge: Arc<dyn DiagnosticsBridge>) -> Self {
        self.set_diagnostics_bridge(Some(bridge));
        self
    }

    /// 注册或解绑诊断与性能 Bridge。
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

    /// 链式注册 MCP 服务零重依赖 Bridge（自动激活 `Mcp` 条件内置模块）。
    #[must_use]
    pub fn with_mcp_bridge(mut self, bridge: Arc<dyn McpSettingsBridge>) -> Self {
        self.set_mcp_bridge(Some(bridge));
        self
    }

    /// 注册或解绑 MCP 服务 Bridge。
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

    /// 链式注册系统集成与权限零重依赖 Bridge（自动激活 `SystemAndPermissions` 条件内置模块）。
    #[must_use]
    pub fn with_system_integration_bridge(
        mut self,
        bridge: Arc<dyn SystemIntegrationBridge>,
    ) -> Self {
        self.set_system_integration_bridge(Some(bridge));
        self
    }

    /// 注册或解绑系统集成与权限 Bridge。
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

    /// 同步当前 [`SettingsStore`] 配置热联动至 [`AppContext`]。
    pub fn apply_to_context(
        &self,
        ctx: &mut AppContext,
        system_dark: bool,
        system_accent: Option<Color>,
    ) {
        apply_settings_to_context(&self.store, ctx, system_dark, system_accent);
    }

    /// 归约强类型 [`SettingsEvent`]、驱动四大 Bridge 副作用并调度防抖落盘。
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

    /// 完整事件解码 + 状态归约 + Bridge 路由 + `AppContext` 热联动 + 防抖落盘一站式入口。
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
        )?;
        let urgency = if SettingsActionDecoder::is_draggable_control_key(action_key) {
            WriteUrgency::Continuous
        } else {
            WriteUrgency::Discrete
        };
        self.handle_settings_event(&decoded, urgency);
        self.apply_to_context(ctx, system_dark, system_accent);
        Some(decoded)
    }

    /// 轮询全部已注册 Bridge 的后台状态修订号；发现变更时同步最新快照并通过 `WakeHandle::wake()` 唤醒 UI。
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

    /// 订阅设置变更通知（透传至 [`SettingsStore::on_change`]）。
    pub fn on_change<F>(&mut self, filter: SubscriptionFilter, callback: F) -> SubscriptionId
    where
        F: Fn(&SettingsPatch) + Send + Sync + 'static,
    {
        self.store.on_change(filter, callback)
    }

    /// 取消指定变更订阅。
    pub fn unsubscribe(&mut self, id: SubscriptionId) -> bool {
        self.store.unsubscribe(id)
    }

    /// 按点分键名写入单个设置值，并在产生实质变更时按 `urgency` 调度防抖写盘。
    ///
    /// # Errors
    /// Schema 校验失败、键不存在或序列化失败时返回 [`StoreError`]。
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

    /// 通过强类型闭包更新内置设置段，并在产生实质变更时按 `urgency` 调度防抖写盘。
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

    /// 写入强类型扩展命名空间并在产生实质变更时按 `urgency` 调度防抖写盘。
    ///
    /// # Errors
    /// 扩展命名空间序列化失败时返回 [`StoreError`]。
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

    /// 执行三档重置并在产生实质变更时按 `urgency` 调度防抖写盘。
    ///
    /// # Errors
    /// 内部序列化失败时返回 [`StoreError`]。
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

    /// 若 [`SettingsStore`] 处于脏状态，捕获快照、清除脏标并按 `urgency` 投递给后台防抖线程。
    ///
    /// 返回 `true` 表示已投递新快照，`false` 表示当前无脏变更。
    ///
    /// # Errors
    /// 快照序列化失败时返回 [`StoreError`]。
    pub fn schedule_save_if_dirty(&mut self, urgency: WriteUrgency) -> Result<bool, StoreError> {
        if !self.store.is_dirty() {
            return Ok(false);
        }
        let snapshot = SettingsSnapshot::from_store(&self.store)?;
        let _ = self.store.take_dirty();
        self.enqueue_snapshot(snapshot, urgency);
        Ok(true)
    }

    /// 立即冲刷全部未落盘的脏变更与排队快照，阻塞直至后台线程完成本轮写入。
    ///
    /// # Errors
    /// 捕获脏快照序列化失败时返回 [`StoreError`]。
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

    /// 排空后台写盘线程回报的全部 [`PersistenceEvent`]。
    pub fn poll_persistence_events(&mut self) -> Vec<PersistenceEvent> {
        self.shared
            .state
            .lock()
            .map_or_else(|_| Vec::new(), |mut state| state.events.drain(..).collect())
    }

    /// 返回最近一次成功落盘的快照 `revision`。
    #[must_use]
    pub fn last_saved_revision(&self) -> u64 {
        self.shared
            .state
            .lock()
            .map_or(0, |state| state.last_saved_revision)
    }

    /// 当前是否存在尚未完成落盘的排队或写入中快照。
    #[must_use]
    pub fn has_pending_write(&self) -> bool {
        self.store.is_dirty()
            || self
                .shared
                .state
                .lock()
                .is_ok_and(|state| state.pending.is_some() || state.in_flight)
    }

    /// 当前持久化后端是否处于高版本拒写保护状态。
    #[must_use]
    pub fn is_write_protected(&self) -> bool {
        self.shared
            .state
            .lock()
            .is_ok_and(|state| state.write_protected)
    }

    /// 返回最近一次持久化失败的错误摘要（若最近一次写入成功则为 `None`）。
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
        // 先于通知 flush 完成调用宿主唤醒回调，避免主线程 flush 返回时观测到尚未触发唤醒。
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
}
