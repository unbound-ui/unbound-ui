//! 零重依赖运行时桥接契约与纯内存状态模型（ADR-0135 / ADR-0062）。
//!
//! 本模块为四大条件内置设置模块（`Shortcuts`、`Diagnostics`、`Mcp`、`SystemAndPermissions`）
//! 及 `Storage` 数据根迁移冲突弹窗提供纯内存状态数据结构与零外部重依赖的 Bridge Trait。
//!
//! 严格遵循 ADR-0062 红线：本文件严禁任何 `std::fs`、进程派生或网络 I/O 调用，
//! 所有真实宿主副作用均由 Layer 2（`unbound-ui` 或宿主应用）实现对应 Bridge Trait 并异步回写。

use serde::{Deserialize, Serialize};
use unbound_settings_core::{DataRootMode, DiagnosticsSection, McpSection};

/// 快捷键条目的纯内存展示快照（供 `Shortcuts` 设置页渲染与搜索筛选）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutEntrySnapshot {
    /// 稳定动作命令标识（如 `"workspace.new_tab"`）。
    pub command_id: String,
    /// 面向用户的动作标题（英文）。
    pub title: String,
    /// 所属功能分类（如 `"Workspace"`、`"Navigation"`）。
    pub category: String,
    /// 生效作用域（如 `"Global"`、`"Workspace"`、`"Editor"`）。
    pub scope: String,
    /// 默认绑定键位组合列表。
    pub default_bindings: Vec<String>,
    /// 当前实际生效的多键位组合列表。
    pub effective_bindings: Vec<String>,
    /// 是否已被用户覆写。
    pub overridden: bool,
    /// 同作用域内冲突的其他命令标识列表。
    pub conflict_with: Vec<String>,
}

/// 待确认的快捷键冲突覆写请求（驱动不透明 `StandardAlertDialog`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingShortcutConflict {
    /// 正在录制或修改的目标命令标识。
    pub command_id: String,
    /// 新录制的键位组合文本（如 `"Ctrl+Shift+P"`）。
    pub chord: String,
    /// 当前占用该键位的冲突命令标识列表。
    pub conflicting_commands: Vec<String>,
}

/// 快捷键桥接快照（由 [`ShortcutsBridge`] 提供）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutsSnapshot {
    /// 当前可用快捷键预设方案列表（如 `["default", "compact"]`）。
    pub presets: Vec<String>,
    /// 当前激活预设方案。
    pub active_preset: String,
    /// 全部命令快捷键条目快照。
    pub entries: Vec<ShortcutEntrySnapshot>,
}

/// `Shortcuts` 条件内置模块纯内存视图运行态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShortcutsRuntimeState {
    /// 是否已激活（未激活时在侧栏投影与全局搜索中完全隐藏）。
    pub enabled: bool,
    /// 可用快捷键预设方案列表。
    pub presets: Vec<String>,
    /// 全部命令快捷键条目。
    pub entries: Vec<ShortcutEntrySnapshot>,
    /// 作用域筛选条件（`None` 表示全部作用域）。
    pub scope_filter: Option<String>,
    /// 是否仅显示存在冲突的快捷键条目。
    pub conflicts_only: bool,
    /// 页内关键词/拼音筛选词。
    pub search_query: String,
    /// 当前正在录制多键位的目标命令标识。
    pub recording_command_id: Option<String>,
    /// 录制输入缓冲（供无头与键位捕获回填）。
    pub recording_buffer: String,
    /// 待二次确认的冲突覆写请求。
    pub pending_conflict: Option<PendingShortcutConflict>,
    /// 最近一次导出生成的 Markdown 速查表内容。
    pub last_exported_markdown: Option<String>,
    /// 最近一次操作状态反馈文案。
    pub last_status_message: Option<String>,
}

impl ShortcutsRuntimeState {
    /// 应用来自 [`ShortcutsBridge`] 的最新快照并标记模块已激活。
    pub fn apply_snapshot(&mut self, snapshot: ShortcutsSnapshot) {
        self.enabled = true;
        self.presets = snapshot.presets;
        self.entries = snapshot.entries;
    }

    /// 统计当前存在冲突的条目数量。
    #[must_use]
    pub fn conflict_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| !entry.conflict_with.is_empty())
            .count()
    }

    /// 收集当前所有出现过的作用域列表（去重并排序）。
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

/// 快捷键运行时零重依赖桥接契约（Layer 2 / 宿主实现）。
pub trait ShortcutsBridge: Send + Sync {
    /// 读取当前快捷键全量快照。
    fn snapshot(&self) -> ShortcutsSnapshot;

    /// 切换快捷键预设方案并返回更新后的快照。
    fn apply_preset(&self, preset: &str) -> Result<ShortcutsSnapshot, String>;

    /// 为指定动作命令设置多键位绑定（`bindings` 允许为空以解绑）并返回更新后的快照。
    fn set_bindings(
        &self,
        command_id: &str,
        bindings: Vec<String>,
    ) -> Result<ShortcutsSnapshot, String>;

    /// 将全部快捷键恢复为当前预设默认值。
    fn reset_all(&self) -> Result<ShortcutsSnapshot, String>;

    /// 从 JSON 文本导入快捷键覆写配置并返回更新后的快照。
    fn import_json(&self, json: &str) -> Result<ShortcutsSnapshot, String>;

    /// 导出 Markdown 格式快捷键速查表文本。
    fn export_markdown(&self) -> Result<String, String>;

    /// 后台状态修订号（用于 Layer 2 轮询探测外部变更并通过 `WakeHandle::wake()` 唤醒 UI）。
    fn poll_revision(&self) -> u64 {
        0
    }
}

/// 性能门禁健康状态档位（供 `Diagnostics` 模块性能健康胶囊展示）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerformanceHealthStatus {
    /// 帧时间与内存均处于目标门禁内。
    #[default]
    Healthy,
    /// 存在轻微波动或接近预算上限。
    Degraded,
    /// 超出性能门禁预算。
    Critical,
}

impl PerformanceHealthStatus {
    /// 返回面向界面的中性英文标签。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Healthy => "Healthy",
            Self::Degraded => "Degraded",
            Self::Critical => "Critical",
        }
    }
}

/// 诊断桥接快照（由 [`DiagnosticsBridge`] 提供）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsSnapshot {
    /// 当前日志目录展示路径（纯文本，核心层不访问文件系统）。
    pub log_dir_display: String,
    /// 当前性能门禁健康状态。
    pub performance_health: PerformanceHealthStatus,
    /// P95 帧耗时的纯内存指标快照（毫秒）。
    pub frame_time_p95_ms: f32,
    /// 当前常驻内存快照（MiB）。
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

/// `Diagnostics` 条件内置模块纯内存视图运行态。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiagnosticsRuntimeState {
    /// 是否已激活（未激活时在侧栏投影与全局搜索中完全隐藏）。
    pub enabled: bool,
    /// 日志目录展示路径。
    pub log_dir_display: String,
    /// 性能门禁健康状态。
    pub performance_health: PerformanceHealthStatus,
    /// P95 帧耗时（毫秒）。
    pub frame_time_p95_ms: f32,
    /// 常驻内存占用（MiB）。
    pub memory_mb: u32,
    /// 是否正在后台打包离线脱敏诊断包。
    pub exporting_bundle: bool,
    /// 最近一次导出的离线脱敏诊断包路径或标识。
    pub last_bundle_path: Option<String>,
    /// 最近一次操作状态反馈文案。
    pub last_status_message: Option<String>,
}

impl DiagnosticsRuntimeState {
    /// 应用来自 [`DiagnosticsBridge`] 的最新快照并标记模块已激活。
    pub fn apply_snapshot(&mut self, snapshot: DiagnosticsSnapshot) {
        self.enabled = true;
        self.log_dir_display = snapshot.log_dir_display;
        self.performance_health = snapshot.performance_health;
        self.frame_time_p95_ms = snapshot.frame_time_p95_ms;
        self.memory_mb = snapshot.memory_mb;
    }
}

/// 诊断与性能运行时零重依赖桥接契约（Layer 2 / 宿主实现）。
pub trait DiagnosticsBridge: Send + Sync {
    /// 读取当前诊断与性能门禁快照。
    fn snapshot(&self) -> DiagnosticsSnapshot;

    /// 将最新 [`DiagnosticsSection`] 配置同步到宿主日志/遥测/性能门禁子系统。
    fn apply_config(&self, config: &DiagnosticsSection) -> Result<(), String>;

    /// 打开日志目录（返回实际打开的路径说明）。
    fn open_log_directory(&self) -> Result<String, String>;

    /// 打开应用内 DevTools 控制台。
    fn open_devtools_console(&self) -> Result<(), String>;

    /// 导出离线脱敏诊断包（返回生成的诊断包路径或句柄标识）。
    fn export_redacted_bundle(&self) -> Result<String, String>;

    /// 后台状态修订号（用于 Layer 2 轮询与唤醒）。
    fn poll_revision(&self) -> u64 {
        0
    }
}

/// MCP 桥接运行态快照（由 [`McpSettingsBridge`] 提供）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRuntimeSnapshot {
    /// MCP 服务当前是否正在运行。
    pub server_running: bool,
    /// 当前实际监听端点展示文本（如 `"http://127.0.0.1:18420/mcp"`）。
    pub endpoint_url: String,
    /// 脱敏后的 Bearer Token 预览文本（绝不展示明文完整令牌）。
    pub masked_token_preview: String,
    /// 当前活跃客户端会话计数。
    pub active_sessions: u32,
    /// 最近一次运行时错误信息（如有）。
    pub last_error: Option<String>,
}

/// `Mcp` 条件内置模块纯内存视图运行态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct McpRuntimeState {
    /// 是否已激活（未激活时在侧栏投影与全局搜索中完全隐藏）。
    pub enabled: bool,
    /// MCP 服务是否运行中。
    pub server_running: bool,
    /// 当前监听端点展示文本。
    pub endpoint_url: String,
    /// 脱敏后的 Token 预览。
    pub masked_token_preview: String,
    /// 活跃会话数。
    pub active_sessions: u32,
    /// 最近一次运行时错误。
    pub last_error: Option<String>,
    /// 最近一次操作状态反馈文案。
    pub last_status_message: Option<String>,
}

impl McpRuntimeState {
    /// 应用来自 [`McpSettingsBridge`] 的最新快照并标记模块已激活。
    pub fn apply_snapshot(&mut self, snapshot: McpRuntimeSnapshot) {
        self.enabled = true;
        self.server_running = snapshot.server_running;
        self.endpoint_url = snapshot.endpoint_url;
        self.masked_token_preview = snapshot.masked_token_preview;
        self.active_sessions = snapshot.active_sessions;
        self.last_error = snapshot.last_error;
    }
}

/// MCP 服务运行时零重依赖桥接契约（Layer 2 / 宿主实现）。
pub trait McpSettingsBridge: Send + Sync {
    /// 读取当前 MCP 服务运行态快照。
    fn snapshot(&self) -> McpRuntimeSnapshot;

    /// 将统一 [`McpSection`] 配置热更新到宿主 MCP 控制面并返回最新快照。
    fn apply_config(&self, config: &McpSection) -> Result<McpRuntimeSnapshot, String>;

    /// 轮换高熵 Bearer Token 并返回脱敏预览字符串。
    fn rotate_bearer_token(&self) -> Result<String, String>;

    /// 后台状态修订号（用于 Layer 2 轮询与唤醒）。
    fn poll_revision(&self) -> u64 {
        0
    }
}

/// 单项通用应用能力权限描述符（用于 `SystemAndPermissions` 权限管理子页）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppCapabilityPermission {
    /// 权限稳定唯一标识（如 `"clipboard.read"`、`"notifications.send"`）。
    pub id: String,
    /// 面向用户的权限名称（英文）。
    pub title: String,
    /// 权限用途说明（英文）。
    pub description: String,
    /// 当前是否已授权。
    pub granted: bool,
    /// 最近一次授权或撤销的时间戳展示文本。
    pub last_updated: Option<String>,
}

/// 权限变更审计日志条目。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionAuditEntry {
    /// 权限标识。
    pub permission_id: String,
    /// 变更动作（`"granted"` / `"revoked"`）。
    pub action: String,
    /// 记录时间戳文本。
    pub timestamp: String,
}

/// 系统集成与权限桥接快照（由 [`SystemIntegrationBridge`] 提供）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemIntegrationSnapshot {
    /// 当前平台是否支持开机自启。
    pub autostart_supported: bool,
    /// 当前平台是否支持静默托盘。
    pub tray_supported: bool,
    /// 通用应用能力权限列表。
    pub permissions: Vec<AppCapabilityPermission>,
    /// 最近权限审计记录。
    pub audit_log: Vec<PermissionAuditEntry>,
}

/// `SystemAndPermissions` 条件内置模块纯内存视图运行态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemIntegrationRuntimeState {
    /// 是否已激活（未激活时在侧栏投影与全局搜索中完全隐藏）。
    pub enabled: bool,
    /// 是否支持开机自启。
    pub autostart_supported: bool,
    /// 是否支持静默托盘。
    pub tray_supported: bool,
    /// 应用能力权限清单。
    pub permissions: Vec<AppCapabilityPermission>,
    /// 权限变更审计记录。
    pub audit_log: Vec<PermissionAuditEntry>,
    /// 最近一次操作状态反馈文案。
    pub last_status_message: Option<String>,
}

impl SystemIntegrationRuntimeState {
    /// 应用来自 [`SystemIntegrationBridge`] 的最新快照并标记模块已激活。
    pub fn apply_snapshot(&mut self, snapshot: SystemIntegrationSnapshot) {
        self.enabled = true;
        self.autostart_supported = snapshot.autostart_supported;
        self.tray_supported = snapshot.tray_supported;
        self.permissions = snapshot.permissions;
        self.audit_log = snapshot.audit_log;
    }
}

/// 系统集成与权限运行时零重依赖桥接契约（Layer 2 / 宿主实现）。
pub trait SystemIntegrationBridge: Send + Sync {
    /// 读取当前系统集成与能力权限快照。
    fn snapshot(&self) -> SystemIntegrationSnapshot;

    /// 同步开机自启与静默托盘启动选项。
    fn set_launch_at_login(&self, enabled: bool, start_minimized: bool) -> Result<(), String>;

    /// 请求宿主重新打开首启欢迎页。
    fn reopen_welcome_page(&self) -> Result<(), String>;

    /// 授权或撤销指定应用能力权限并返回最新快照（含审计记录）。
    fn set_permission(
        &self,
        permission_id: &str,
        granted: bool,
    ) -> Result<SystemIntegrationSnapshot, String>;

    /// 同步通用隐私保护开关。
    fn set_privacy_options(
        &self,
        hide_recent_in_taskbar: bool,
        redact_paths_in_reports: bool,
    ) -> Result<(), String>;

    /// 后台状态修订号（用于 Layer 2 轮询与唤醒）。
    fn poll_revision(&self) -> u64 {
        0
    }
}

/// 存储数据根切换迁移冲突上下文（驱动 `Storage` 数据根迁移二次确认弹窗）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageMigrationConflict {
    /// 用户拟切换的目标数据根模式。
    pub target_mode: DataRootMode,
    /// 目标数据根路径文本（自定义模式下有效）。
    pub target_path: String,
    /// 目标目录中检测到的已有数据条目数量（0 表示无现有文件但需确认迁移）。
    pub existing_entries: u32,
}

/// 存储数据根迁移冲突决策方式。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageMigrationStrategy {
    /// 切换并迁移当前数据至目标目录。
    MigrateCurrent,
    /// 直接切换并使用目标目录已有数据。
    UseExisting,
}
