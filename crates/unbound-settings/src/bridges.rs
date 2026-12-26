use serde::{Deserialize, Serialize};
use unbound_settings_core::{DataRootMode, DiagnosticsSection, McpSection};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutEntrySnapshot {
    pub command_id: String,
    pub title: String,
    pub category: String,
    pub scope: String,
    pub default_bindings: Vec<String>,
    pub effective_bindings: Vec<String>,
    pub overridden: bool,
    pub conflict_with: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingShortcutConflict {
    pub command_id: String,
    pub chord: String,
    pub conflicting_commands: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutsSnapshot {
    pub presets: Vec<String>,
    pub active_preset: String,
    pub entries: Vec<ShortcutEntrySnapshot>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShortcutsRuntimeState {
    pub enabled: bool,
    pub presets: Vec<String>,
    pub entries: Vec<ShortcutEntrySnapshot>,
    pub scope_filter: Option<String>,
    pub conflicts_only: bool,
    pub search_query: String,
    pub recording_command_id: Option<String>,
    pub recording_buffer: String,
    pub pending_conflict: Option<PendingShortcutConflict>,
    pub last_exported_markdown: Option<String>,
    pub last_status_message: Option<String>,
}

impl ShortcutsRuntimeState {
    pub fn apply_snapshot(&mut self, snapshot: ShortcutsSnapshot) {
        self.enabled = true;
        self.presets = snapshot.presets;
        self.entries = snapshot.entries;
    }

    #[must_use]
    pub fn conflict_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| !entry.conflict_with.is_empty())
            .count()
    }

    #[must_use]
    pub fn available_scopes(&self) -> Vec<String> {
        let mut scopes: Vec<String> = self
            .entries
            .iter()
            .map(|entry| entry.scope.clone())
            .collect();
        scopes.sort();
        scopes.dedup();
        scopes
    }
}

pub trait ShortcutsBridge: Send + Sync {
    fn snapshot(&self) -> ShortcutsSnapshot;

    fn apply_preset(&self, preset: &str) -> Result<ShortcutsSnapshot, String>;

    fn set_bindings(
        &self,
        command_id: &str,
        bindings: Vec<String>,
    ) -> Result<ShortcutsSnapshot, String>;

    fn reset_all(&self) -> Result<ShortcutsSnapshot, String>;

    fn import_json(&self, json: &str) -> Result<ShortcutsSnapshot, String>;

    fn export_markdown(&self) -> Result<String, String>;

    fn poll_revision(&self) -> u64 {
        0
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceHealthStatus {
    #[default]
    Healthy,
    Degraded,
    Critical,
}

impl PerformanceHealthStatus {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Healthy => "Healthy",
            Self::Degraded => "Degraded",
            Self::Critical => "Critical",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsSnapshot {
    pub log_dir_display: String,
    pub performance_health: PerformanceHealthStatus,
    pub frame_time_p95_ms: f32,
    pub memory_mb: u32,
}

impl Default for DiagnosticsSnapshot {
    fn default() -> Self {
        Self {
            log_dir_display: "logs/app.log".to_owned(),
            performance_health: PerformanceHealthStatus::Healthy,
            frame_time_p95_ms: 8.3,
            memory_mb: 128,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiagnosticsRuntimeState {
    pub enabled: bool,
    pub log_dir_display: String,
    pub performance_health: PerformanceHealthStatus,
    pub frame_time_p95_ms: f32,
    pub memory_mb: u32,
    pub exporting_bundle: bool,
    pub last_bundle_path: Option<String>,
    pub last_status_message: Option<String>,
}

impl DiagnosticsRuntimeState {
    pub fn apply_snapshot(&mut self, snapshot: DiagnosticsSnapshot) {
        self.enabled = true;
        self.log_dir_display = snapshot.log_dir_display;
        self.performance_health = snapshot.performance_health;
        self.frame_time_p95_ms = snapshot.frame_time_p95_ms;
        self.memory_mb = snapshot.memory_mb;
    }
}

pub trait DiagnosticsBridge: Send + Sync {
    fn snapshot(&self) -> DiagnosticsSnapshot;

    fn apply_config(&self, config: &DiagnosticsSection) -> Result<(), String>;

    fn open_log_directory(&self) -> Result<String, String>;

    fn open_devtools_console(&self) -> Result<(), String>;

    fn export_redacted_bundle(&self) -> Result<String, String>;

    fn poll_revision(&self) -> u64 {
        0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRuntimeSnapshot {
    pub server_running: bool,
    pub endpoint_url: String,
    pub masked_token_preview: String,
    pub active_sessions: u32,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct McpRuntimeState {
    pub enabled: bool,
    pub server_running: bool,
    pub endpoint_url: String,
    pub masked_token_preview: String,
    pub active_sessions: u32,
    pub last_error: Option<String>,
    pub last_status_message: Option<String>,
}

impl McpRuntimeState {
    pub fn apply_snapshot(&mut self, snapshot: McpRuntimeSnapshot) {
        self.enabled = true;
        self.server_running = snapshot.server_running;
        self.endpoint_url = snapshot.endpoint_url;
        self.masked_token_preview = snapshot.masked_token_preview;
        self.active_sessions = snapshot.active_sessions;
        self.last_error = snapshot.last_error;
    }
}

pub trait McpSettingsBridge: Send + Sync {
    fn snapshot(&self) -> McpRuntimeSnapshot;

    fn apply_config(&self, config: &McpSection) -> Result<McpRuntimeSnapshot, String>;

    fn rotate_bearer_token(&self) -> Result<String, String>;

    fn poll_revision(&self) -> u64 {
        0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppCapabilityPermission {
    pub id: String,
    pub title: String,
    pub description: String,
    pub granted: bool,
    pub last_updated: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionAuditEntry {
    pub permission_id: String,
    pub action: String,
    pub timestamp: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemIntegrationSnapshot {
    pub autostart_supported: bool,
    pub tray_supported: bool,
    pub permissions: Vec<AppCapabilityPermission>,
    pub audit_log: Vec<PermissionAuditEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemIntegrationRuntimeState {
    pub enabled: bool,
    pub autostart_supported: bool,
    pub tray_supported: bool,
    pub permissions: Vec<AppCapabilityPermission>,
    pub audit_log: Vec<PermissionAuditEntry>,
    pub last_status_message: Option<String>,
}

impl SystemIntegrationRuntimeState {
    pub fn apply_snapshot(&mut self, snapshot: SystemIntegrationSnapshot) {
        self.enabled = true;
        self.autostart_supported = snapshot.autostart_supported;
        self.tray_supported = snapshot.tray_supported;
        self.permissions = snapshot.permissions;
        self.audit_log = snapshot.audit_log;
    }
}

pub trait SystemIntegrationBridge: Send + Sync {
    fn snapshot(&self) -> SystemIntegrationSnapshot;

    fn set_launch_at_login(&self, enabled: bool, start_minimized: bool) -> Result<(), String>;

    fn reopen_welcome_page(&self) -> Result<(), String>;

    fn set_permission(
        &self,
        permission_id: &str,
        granted: bool,
    ) -> Result<SystemIntegrationSnapshot, String>;

    fn set_privacy_options(
        &self,
        hide_recent_in_taskbar: bool,
        redact_paths_in_reports: bool,
    ) -> Result<(), String>;

    fn poll_revision(&self) -> u64 {
        0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageMigrationConflict {
    pub target_mode: DataRootMode,
    pub target_path: String,
    pub existing_entries: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageMigrationStrategy {
    MigrateCurrent,
    UseExisting,
}
