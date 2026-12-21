//! 四大零重依赖运行时 Bridge 的确定性纯内存伪后端（InMemory Fake Backends）。
//!
//! 供无头单元测试、CI 回归验证与未来展厅沙箱（Showcase Sandbox）直接使用，
//! 零磁盘 I/O、零子进程、零网络端口占用，且支持单调递增 `poll_revision()` 模拟后台异步变更。

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use unbound_settings::{
    AppCapabilityPermission, DiagnosticsBridge, DiagnosticsSnapshot, McpRuntimeSnapshot,
    McpSettingsBridge, PerformanceHealthStatus, PermissionAuditEntry, ShortcutEntrySnapshot,
    ShortcutsBridge, ShortcutsSnapshot, SystemIntegrationBridge, SystemIntegrationSnapshot,
};
use unbound_settings_core::{DiagnosticsSection, McpSection, McpTransportMode};

/// 快捷键 Bridge 纯内存确定性伪后端。
#[derive(Debug)]
pub struct InMemoryShortcutsBridge {
    inner: Mutex<InMemoryShortcutsInner>,
    revision: AtomicU64,
}

#[derive(Debug)]
struct InMemoryShortcutsInner {
    presets: Vec<String>,
    active_preset: String,
    entries: Vec<ShortcutEntrySnapshot>,
}

impl Default for InMemoryShortcutsBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryShortcutsBridge {
    /// 创建带标准桌面默认命令与键位集合的内存伪后端。
    #[must_use]
    pub fn new() -> Self {
        let entries = vec![
            ShortcutEntrySnapshot {
                command_id: "workspace.new_tab".to_owned(),
                title: "New Tab".to_owned(),
                category: "Workspace".to_owned(),
                scope: "Workspace".to_owned(),
                default_bindings: vec!["Ctrl+T".to_owned()],
                effective_bindings: vec!["Ctrl+T".to_owned()],
                overridden: false,
                conflict_with: Vec::new(),
            },
            ShortcutEntrySnapshot {
                command_id: "workspace.close_tab".to_owned(),
                title: "Close Tab".to_owned(),
                category: "Workspace".to_owned(),
                scope: "Workspace".to_owned(),
                default_bindings: vec!["Ctrl+W".to_owned()],
                effective_bindings: vec!["Ctrl+W".to_owned()],
                overridden: false,
                conflict_with: Vec::new(),
            },
            ShortcutEntrySnapshot {
                command_id: "app.command_palette".to_owned(),
                title: "Command Palette".to_owned(),
                category: "Navigation".to_owned(),
                scope: "Global".to_owned(),
                default_bindings: vec!["Ctrl+Shift+P".to_owned(), "F1".to_owned()],
                effective_bindings: vec!["Ctrl+Shift+P".to_owned(), "F1".to_owned()],
                overridden: false,
                conflict_with: Vec::new(),
            },
            ShortcutEntrySnapshot {
                command_id: "app.open_settings".to_owned(),
                title: "Open Settings".to_owned(),
                category: "Navigation".to_owned(),
                scope: "Global".to_owned(),
                default_bindings: vec!["Ctrl+,".to_owned()],
                effective_bindings: vec!["Ctrl+,".to_owned()],
                overridden: false,
                conflict_with: Vec::new(),
            },
        ];
        Self {
            inner: Mutex::new(InMemoryShortcutsInner {
                presets: vec!["default".to_owned(), "compact".to_owned()],
                active_preset: "default".to_owned(),
                entries,
            }),
            revision: AtomicU64::new(1),
        }
    }

    /// 主动触发一次外部修订号自增（用于测试后台轮询与 `WakeHandle::wake()` 闭环）。
    pub fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn recompute_conflicts(entries: &mut [ShortcutEntrySnapshot]) {
        for entry in entries.iter_mut() {
            entry.conflict_with.clear();
        }
        let len = entries.len();
        for i in 0..len {
            for j in (i + 1)..len {
                let scopes_overlap = entries[i].scope == entries[j].scope
                    || entries[i].scope == "Global"
                    || entries[j].scope == "Global";
                if !scopes_overlap {
                    continue;
                }
                let shared = entries[i].effective_bindings.iter().any(|a| {
                    entries[j]
                        .effective_bindings
                        .iter()
                        .any(|b| a.eq_ignore_ascii_case(b))
                });
                if shared {
                    let id_j = entries[j].command_id.clone();
                    let id_i = entries[i].command_id.clone();
                    entries[i].conflict_with.push(id_j);
                    entries[j].conflict_with.push(id_i);
                }
            }
        }
    }
}

impl ShortcutsBridge for InMemoryShortcutsBridge {
    fn snapshot(&self) -> ShortcutsSnapshot {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ShortcutsSnapshot {
            presets: guard.presets.clone(),
            active_preset: guard.active_preset.clone(),
            entries: guard.entries.clone(),
        }
    }

    fn apply_preset(&self, preset: &str) -> Result<ShortcutsSnapshot, String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !guard.presets.iter().any(|p| p == preset) {
            return Err(format!("Unknown shortcut preset `{preset}`"));
        }
        guard.active_preset = preset.to_owned();
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(ShortcutsSnapshot {
            presets: guard.presets.clone(),
            active_preset: guard.active_preset.clone(),
            entries: guard.entries.clone(),
        })
    }

    fn set_bindings(
        &self,
        command_id: &str,
        bindings: Vec<String>,
    ) -> Result<ShortcutsSnapshot, String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(entry) = guard
            .entries
            .iter_mut()
            .find(|e| e.command_id == command_id)
        else {
            return Err(format!("Unknown command `{command_id}`"));
        };
        entry.overridden = bindings != entry.default_bindings;
        entry.effective_bindings = bindings;
        Self::recompute_conflicts(&mut guard.entries);
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(ShortcutsSnapshot {
            presets: guard.presets.clone(),
            active_preset: guard.active_preset.clone(),
            entries: guard.entries.clone(),
        })
    }

    fn reset_all(&self) -> Result<ShortcutsSnapshot, String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for entry in &mut guard.entries {
            entry.effective_bindings = entry.default_bindings.clone();
            entry.overridden = false;
            entry.conflict_with.clear();
        }
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(ShortcutsSnapshot {
            presets: guard.presets.clone(),
            active_preset: guard.active_preset.clone(),
            entries: guard.entries.clone(),
        })
    }

    fn import_json(&self, json: &str) -> Result<ShortcutsSnapshot, String> {
        let map: BTreeMap<String, Vec<String>> =
            serde_json::from_str(json).map_err(|err| format!("Invalid shortcuts JSON: {err}"))?;
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (cmd_id, bindings) in map {
            if let Some(entry) = guard.entries.iter_mut().find(|e| e.command_id == cmd_id) {
                entry.overridden = bindings != entry.default_bindings;
                entry.effective_bindings = bindings;
            }
        }
        Self::recompute_conflicts(&mut guard.entries);
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(ShortcutsSnapshot {
            presets: guard.presets.clone(),
            active_preset: guard.active_preset.clone(),
            entries: guard.entries.clone(),
        })
    }

    fn export_markdown(&self) -> Result<String, String> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out = String::from("| Command | Scope | Bindings |\n| --- | --- | --- |\n");
        for entry in &guard.entries {
            let joined = if entry.effective_bindings.is_empty() {
                "Unbound".to_owned()
            } else {
                entry.effective_bindings.join(", ")
            };
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                entry.title, entry.scope, joined
            ));
        }
        Ok(out)
    }

    fn poll_revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
}

/// 诊断与性能 Bridge 纯内存确定性伪后端。
#[derive(Debug)]
pub struct InMemoryDiagnosticsBridge {
    inner: Mutex<InMemoryDiagnosticsInner>,
    revision: AtomicU64,
}

#[derive(Debug)]
struct InMemoryDiagnosticsInner {
    snapshot: DiagnosticsSnapshot,
    last_config: DiagnosticsSection,
    open_log_dir_calls: u32,
    open_devtools_calls: u32,
    export_bundle_calls: u32,
}

impl Default for InMemoryDiagnosticsBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryDiagnosticsBridge {
    /// 创建默认健康的内存诊断伪后端。
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(InMemoryDiagnosticsInner {
                snapshot: DiagnosticsSnapshot::default(),
                last_config: DiagnosticsSection::default(),
                open_log_dir_calls: 0,
                open_devtools_calls: 0,
                export_bundle_calls: 0,
            }),
            revision: AtomicU64::new(1),
        }
    }

    /// 主动触发一次外部修订号自增（用于测试后台轮询与 `WakeHandle::wake()` 闭环）。
    pub fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// 模拟后台性能门禁指标更新并递增修订号（用于测试轮询唤醒）。
    pub fn set_performance_health(
        &self,
        health: PerformanceHealthStatus,
        frame_time_p95_ms: f32,
        memory_mb: u32,
    ) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.snapshot.performance_health = health;
        guard.snapshot.frame_time_p95_ms = frame_time_p95_ms;
        guard.snapshot.memory_mb = memory_mb;
        self.revision.fetch_add(1, Ordering::AcqRel);
    }

    /// 查询最近一次应用的诊断配置。
    #[must_use]
    pub fn last_config(&self) -> DiagnosticsSection {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_config
            .clone()
    }

    /// 查询打开日志目录、打开 DevTools 与导出诊断包的调用计数。
    #[must_use]
    pub fn action_counts(&self) -> (u32, u32, u32) {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            guard.open_log_dir_calls,
            guard.open_devtools_calls,
            guard.export_bundle_calls,
        )
    }
}

impl DiagnosticsBridge for InMemoryDiagnosticsBridge {
    fn snapshot(&self) -> DiagnosticsSnapshot {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .snapshot
            .clone()
    }

    fn apply_config(&self, config: &DiagnosticsSection) -> Result<(), String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.last_config = config.clone();
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    fn open_log_directory(&self) -> Result<String, String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.open_log_dir_calls += 1;
        Ok(guard.snapshot.log_dir_display.clone())
    }

    fn open_devtools_console(&self) -> Result<(), String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.open_devtools_calls += 1;
        Ok(())
    }

    fn export_redacted_bundle(&self) -> Result<String, String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.export_bundle_calls += 1;
        let idx = guard.export_bundle_calls;
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(format!("memory://diagnostic-bundle-{idx}.tar.gz"))
    }

    fn poll_revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
}

/// MCP 服务 Bridge 纯内存确定性伪后端。
#[derive(Debug)]
pub struct InMemoryMcpSettingsBridge {
    inner: Mutex<InMemoryMcpInner>,
    revision: AtomicU64,
}

#[derive(Debug)]
struct InMemoryMcpInner {
    snapshot: McpRuntimeSnapshot,
    last_config: McpSection,
    token_generation: u32,
}

impl Default for InMemoryMcpSettingsBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryMcpSettingsBridge {
    /// 创建默认停止态的 MCP 内存伪后端。
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(InMemoryMcpInner {
                snapshot: McpRuntimeSnapshot {
                    server_running: false,
                    endpoint_url: "http://127.0.0.1:18420/mcp".to_owned(),
                    masked_token_preview: "tok_****0001".to_owned(),
                    active_sessions: 0,
                    last_error: None,
                },
                last_config: McpSection::default(),
                token_generation: 1,
            }),
            revision: AtomicU64::new(1),
        }
    }

    /// 主动触发一次外部修订号自增（用于测试后台轮询与 `WakeHandle::wake()` 闭环）。
    pub fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// 模拟活跃 MCP 客户端会话数变化并递增修订号（用于测试轮询唤醒）。
    pub fn set_active_sessions(&self, count: u32) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.snapshot.active_sessions = count;
        self.revision.fetch_add(1, Ordering::AcqRel);
    }

    /// 查询最近一次热更新的 [`McpSection`]。
    #[must_use]
    pub fn last_config(&self) -> McpSection {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_config
            .clone()
    }
}

impl McpSettingsBridge for InMemoryMcpSettingsBridge {
    fn snapshot(&self) -> McpRuntimeSnapshot {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .snapshot
            .clone()
    }

    fn apply_config(&self, config: &McpSection) -> Result<McpRuntimeSnapshot, String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.last_config = config.clone();
        guard.snapshot.server_running =
            config.enabled && config.transport != McpTransportMode::Disabled;
        guard.snapshot.endpoint_url = match config.transport {
            McpTransportMode::Disabled => "disabled".to_owned(),
            McpTransportMode::StdioOnly => "stdio://local".to_owned(),
            McpTransportMode::LoopbackHttp => format!("http://127.0.0.1:{}/mcp", config.port),
            McpTransportMode::CrossDeviceHttp => {
                format!("http://{}:{}/mcp", config.bind_host, config.port)
            }
        };
        guard.snapshot.last_error = None;
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(guard.snapshot.clone())
    }

    fn rotate_bearer_token(&self) -> Result<String, String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.token_generation += 1;
        let preview = format!("tok_****{:04}", guard.token_generation);
        guard.snapshot.masked_token_preview = preview.clone();
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(preview)
    }

    fn poll_revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
}

/// 系统集成与权限 Bridge 纯内存确定性伪后端。
#[derive(Debug)]
pub struct InMemorySystemIntegrationBridge {
    inner: Mutex<InMemorySystemIntegrationInner>,
    revision: AtomicU64,
}

#[derive(Debug)]
struct InMemorySystemIntegrationInner {
    snapshot: SystemIntegrationSnapshot,
    launch_at_login: bool,
    start_minimized: bool,
    hide_recent_in_taskbar: bool,
    redact_paths_in_reports: bool,
    welcome_reopened_calls: u32,
}

impl Default for InMemorySystemIntegrationBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemorySystemIntegrationBridge {
    /// 创建带标准通用应用能力权限列表的内存伪后端。
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(InMemorySystemIntegrationInner {
                snapshot: SystemIntegrationSnapshot {
                    autostart_supported: true,
                    tray_supported: true,
                    permissions: vec![
                        AppCapabilityPermission {
                            id: "notifications.send".to_owned(),
                            title: "System Notifications".to_owned(),
                            description: "Allow desktop notifications for background tasks"
                                .to_owned(),
                            granted: true,
                            last_updated: None,
                        },
                        AppCapabilityPermission {
                            id: "clipboard.read".to_owned(),
                            title: "Clipboard Read Access".to_owned(),
                            description: "Allow pasting structured content from the OS clipboard"
                                .to_owned(),
                            granted: false,
                            last_updated: None,
                        },
                    ],
                    audit_log: Vec::new(),
                },
                launch_at_login: false,
                start_minimized: false,
                hide_recent_in_taskbar: false,
                redact_paths_in_reports: true,
                welcome_reopened_calls: 0,
            }),
            revision: AtomicU64::new(1),
        }
    }

    /// 主动触发一次外部修订号自增（用于测试后台轮询与唤醒闭环）。
    pub fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// 查询重开欢迎页触发次数。
    #[must_use]
    pub fn welcome_reopened_calls(&self) -> u32 {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .welcome_reopened_calls
    }

    /// 查询最近同步的开机自启与静默托盘状态。
    #[must_use]
    pub fn startup_flags(&self) -> (bool, bool) {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (guard.launch_at_login, guard.start_minimized)
    }

    /// 查询最近同步的通用隐私开关状态。
    #[must_use]
    pub fn privacy_flags(&self) -> (bool, bool) {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (guard.hide_recent_in_taskbar, guard.redact_paths_in_reports)
    }
}

impl SystemIntegrationBridge for InMemorySystemIntegrationBridge {
    fn snapshot(&self) -> SystemIntegrationSnapshot {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .snapshot
            .clone()
    }

    fn set_launch_at_login(&self, enabled: bool, start_minimized: bool) -> Result<(), String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.launch_at_login = enabled;
        guard.start_minimized = start_minimized;
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    fn reopen_welcome_page(&self) -> Result<(), String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.welcome_reopened_calls += 1;
        Ok(())
    }

    fn set_permission(
        &self,
        permission_id: &str,
        granted: bool,
    ) -> Result<SystemIntegrationSnapshot, String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let seq = guard.snapshot.audit_log.len() + 1;
        let ts = format!("audit-{seq}");
        let Some(perm) = guard
            .snapshot
            .permissions
            .iter_mut()
            .find(|p| p.id == permission_id)
        else {
            return Err(format!("Unknown permission `{permission_id}`"));
        };
        perm.granted = granted;
        perm.last_updated = Some(ts.clone());
        guard.snapshot.audit_log.push(PermissionAuditEntry {
            permission_id: permission_id.to_owned(),
            action: if granted { "granted" } else { "revoked" }.to_owned(),
            timestamp: ts,
        });
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(guard.snapshot.clone())
    }

    fn set_privacy_options(
        &self,
        hide_recent_in_taskbar: bool,
        redact_paths_in_reports: bool,
    ) -> Result<(), String> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.hide_recent_in_taskbar = hide_recent_in_taskbar;
        guard.redact_paths_in_reports = redact_paths_in_reports;
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    fn poll_revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use unbound_math::Vec2;
    use unbound_settings::{
        BuiltinSettingsModule, SettingsEvent, SettingsModuleId, encode_action_key,
    };
    use unbound_settings_core::{McpTransportMode, SettingsStore};
    use unbound_theme::ThemePreference;

    use super::{
        InMemoryDiagnosticsBridge, InMemoryMcpSettingsBridge, InMemoryShortcutsBridge,
        InMemorySystemIntegrationBridge,
    };
    use crate::desktop::WakeHandle;
    use crate::settings::{InMemorySettingsPersistence, SettingsController, WriteUrgency};

    #[test]
    fn settings_controller_wires_all_four_in_memory_bridges_hot_links_and_polls_wake() {
        let shortcuts = Arc::new(InMemoryShortcutsBridge::new());
        let diagnostics = Arc::new(InMemoryDiagnosticsBridge::new());
        let mcp = Arc::new(InMemoryMcpSettingsBridge::new());
        let sys_int = Arc::new(InMemorySystemIntegrationBridge::new());

        let wake_hits = Arc::new(AtomicUsize::new(0));
        let wake_hits_clone = Arc::clone(&wake_hits);
        let wake = WakeHandle::new();
        wake.set(Arc::new(move || {
            wake_hits_clone.fetch_add(1, Ordering::SeqCst);
        }));

        let backend = Arc::new(InMemorySettingsPersistence::new());
        let mut controller = SettingsController::new(SettingsStore::new(), backend)
            .with_wake_handle(wake)
            .with_shortcuts_bridge(
                Arc::clone(&shortcuts) as Arc<dyn unbound_settings::ShortcutsBridge>
            )
            .with_diagnostics_bridge(
                Arc::clone(&diagnostics) as Arc<dyn unbound_settings::DiagnosticsBridge>
            )
            .with_mcp_bridge(Arc::clone(&mcp) as Arc<dyn unbound_settings::McpSettingsBridge>)
            .with_system_integration_bridge(
                Arc::clone(&sys_int) as Arc<dyn unbound_settings::SystemIntegrationBridge>
            );

        // 四个条件模块注入 Bridge 后均已激活且载入快照。
        assert!(controller.view_state().shortcuts_runtime.enabled);
        assert!(!controller.view_state().shortcuts_runtime.entries.is_empty());
        assert!(controller.view_state().diagnostics_runtime.enabled);
        assert!(controller.view_state().mcp_runtime.enabled);
        assert!(controller.view_state().system_integration_runtime.enabled);
        assert!(
            !controller
                .view_state()
                .system_integration_runtime
                .permissions
                .is_empty()
        );

        // 1. 事件解码与路由闭环：KIND_NAV_MODULE 点击解码并切换 active_module。
        let mcp_idx = controller
            .registry()
            .modules()
            .iter()
            .position(|m| m.id == SettingsModuleId::Builtin(BuiltinSettingsModule::Mcp))
            .expect("Mcp module index");
        let nav_key = encode_action_key(0x0001, mcp_idx as u32);
        let mut nav_ctx = unbound_app::AppContext::new(Vec2::new(1280.0, 800.0));
        let decoded = controller.decode_and_handle_action(nav_key, &mut nav_ctx, false, None);
        assert_eq!(
            decoded,
            Some(SettingsEvent::ModuleNavigated {
                module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Mcp),
                subpage_id: None,
            })
        );
        assert_eq!(
            controller.view_state().active_module,
            SettingsModuleId::Builtin(BuiltinSettingsModule::Mcp)
        );

        // 2. 四大 Bridge 业务动作贯通。
        controller.handle_settings_event(
            &SettingsEvent::ShortcutsExportMarkdownRequested,
            WriteUrgency::Discrete,
        );
        assert!(
            controller
                .view_state()
                .shortcuts_runtime
                .last_exported_markdown
                .as_deref()
                .is_some_and(|s| s.contains("Ctrl+T"))
        );

        controller.handle_settings_event(
            &SettingsEvent::DiagnosticsExportBundleRequested,
            WriteUrgency::Discrete,
        );
        assert!(
            controller
                .view_state()
                .diagnostics_runtime
                .last_bundle_path
                .is_some()
        );

        let token_before = controller
            .view_state()
            .mcp_runtime
            .masked_token_preview
            .clone();
        controller.handle_settings_event(
            &SettingsEvent::McpRotateTokenRequested,
            WriteUrgency::Discrete,
        );
        assert_ne!(
            controller.view_state().mcp_runtime.masked_token_preview,
            token_before
        );

        // MCP 远程暴露需经二次确认，确认后同步至 McpSettingsBridge。
        controller.handle_settings_event(
            &SettingsEvent::McpEnableRemoteExposureRequested,
            WriteUrgency::Discrete,
        );
        assert!(
            controller
                .view_state()
                .is_mcp_remote_exposure_confirm_open()
        );
        controller.handle_settings_event(
            &SettingsEvent::McpEnableRemoteExposureConfirmed,
            WriteUrgency::Discrete,
        );
        assert_eq!(
            controller.store().builtin().mcp.transport,
            McpTransportMode::CrossDeviceHttp
        );

        controller.handle_settings_event(
            &SettingsEvent::SystemPermissionToggled {
                permission_id: "notifications.send".to_owned(),
                granted: false,
            },
            WriteUrgency::Discrete,
        );
        assert!(
            controller
                .view_state()
                .system_integration_runtime
                .permissions
                .iter()
                .any(|p| p.id == "notifications.send" && !p.granted)
        );

        // 3. AppContext 热联动（主题 + 单击防误触冷却）。
        controller.handle_settings_event(
            &SettingsEvent::ThemeChanged(ThemePreference::Dark),
            WriteUrgency::Discrete,
        );
        let input_sec = unbound_settings_core::InputAndSearchSection {
            single_click_cooldown_ms: 85,
            ..controller.store().builtin().input_and_search.clone()
        };
        controller.handle_settings_event(
            &SettingsEvent::InputAndSearchChanged(input_sec),
            WriteUrgency::Discrete,
        );
        let mut app_ctx = unbound_app::AppContext::new(Vec2::new(1280.0, 800.0));
        controller.apply_to_context(&mut app_ctx, false, None);
        assert_eq!(app_ctx.single_click_cooldown_ms(), 85);

        // 4. Bridge 外部修订号变化 -> poll_bridges() 刷新快照并触发 WakeHandle::wake()。
        assert!(!controller.poll_bridges());
        let wakes_before = wake_hits.load(Ordering::SeqCst);
        shortcuts.bump_revision();
        diagnostics.bump_revision();
        mcp.bump_revision();
        sys_int.bump_revision();
        assert!(controller.poll_bridges());
        assert!(wake_hits.load(Ordering::SeqCst) > wakes_before);
        assert!(!controller.poll_bridges());

        // 5. 立即冲刷落盘验证。
        assert!(controller.flush().is_ok());
    }
}
