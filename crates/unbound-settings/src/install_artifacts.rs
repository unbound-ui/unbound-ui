//! lang-allow: 内置七语种安装产物设置文案与纯内存数据模型
//! 安装产物设置模块（`BuiltinSettingsModule::Installation`）的纯内存数据模型与七语种本地化文案表。
//!
//! 严格遵循 ADR-0062 / ADR-0089 零磁盘 I/O 与零子进程调用红线：
//! - 所有状态均驻留纯内存，由 Layer 2（`unbound-installer-bridge`）在后台线程异步探测并回写；
//! - 已知 `builtin_i18n_key` 优先映射至内置 7 语种原生文案（`EnUs` / `ZhCn` / `ZhTw` / `JaJp` /
//!   `KoKr` / `DeDe` / `FrFr`），未来未知扩展产物自动回退消费协议携带的 [`LocalizedText`]（兜底 `en`）。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use unbound_app::i18n::Locale;

use super::i18n::LocalizedText;

/// 切页进入「安装」设置页时的自动刷新防抖时间窗口（毫秒）。
pub const INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS: u64 = 1500;

/// Linux `PerMachine` 只读态默认的终端管理员维护命令提示。
pub const DEFAULT_LINUX_READONLY_COMMAND_HINT: &str =
    "sudo ./uninstall artifacts apply --plan-file <plan.json> --result-file <result.json>";

/// 已知内置安装产物 i18n 键：桌面快捷方式。
pub const BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT: &str = "artifact.shortcut.desktop";

/// 已知内置安装产物 i18n 键：开始菜单快捷方式。
pub const BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT: &str = "artifact.shortcut.start_menu";

/// 已知内置安装产物 i18n 键：环境变量 PATH 条目。
pub const BUILTIN_ARTIFACT_KEY_PATH_ENTRY: &str = "artifact.integration.path";

/// 已知内置安装产物 i18n 键：文件关联。
pub const BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS: &str = "artifact.integration.file_associations";

/// 安装作用域（决定即点即用、Windows 单次 UAC 批量提交或 Linux 只读降级策略）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallScope {
    /// 每用户作用域（零提权，即点即用）。
    #[default]
    PerUser,
    /// 每机器作用域（Windows 暂存草稿单次 UAC 批量应用；Linux 无图形提权时只读提示）。
    PerMachine,
}

/// 安装产物展示分类（映射为设置页内的标准分节）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallArtifactCategory {
    /// 快捷方式（桌面、开始菜单等）。
    #[default]
    Shortcuts,
    /// 系统集成（PATH 环境变量、文件关联等）。
    SystemIntegration,
    /// 维护与修复项。
    Maintenance,
}

impl InstallArtifactCategory {
    /// 全部产物分类的权威展示顺序。
    pub const ALL: [Self; 3] = [Self::Shortcuts, Self::SystemIntegration, Self::Maintenance];
}

/// 安装产物交互控件形态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallArtifactKind {
    /// 开关型产物（可启用/禁用，若 `mandatory = true` 则不可关闭仅可修复）。
    #[default]
    Toggle,
    /// 动作型产物（仅执行一次性修复或维护动作）。
    Action,
}

/// 单个安装产物当前的实时探测状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallArtifactStatus {
    /// 产物存在且状态健康。
    Present,
    /// 产物当前不存在或已禁用。
    #[default]
    Missing,
    /// 产物存在但与收据声明发生漂移（如目标路径/AUMID 不一致）。
    Drifted,
    /// 当前平台或安装环境不可用。
    Unavailable,
}

impl InstallArtifactStatus {
    /// 判断该产物当前是否处于已启用/已存在状态。
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        matches!(self, Self::Present)
    }

    /// 判断该产物当前是否需要修复（缺失或漂移）。
    #[must_use]
    pub const fn needs_repair(self) -> bool {
        matches!(self, Self::Missing | Self::Drifted)
    }
}

/// 面向安装维护代理的单条产物操作意图。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallArtifactAction {
    /// 启用或创建产物。
    Enable,
    /// 禁用或移除产物。
    Disable,
    /// 修复缺失或漂移的产物。
    Repair,
}

/// 单条待提交的安装产物变更操作。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallArtifactOperation {
    /// 目标产物稳定唯一标识（如 `"shortcut.desktop"`）。
    pub id: String,
    /// 期望执行的维护动作。
    pub action: InstallArtifactAction,
}

impl InstallArtifactOperation {
    /// 构造单条产物维护操作。
    #[must_use]
    pub fn new(id: impl Into<String>, action: InstallArtifactAction) -> Self {
        Self {
            id: id.into(),
            action,
        }
    }
}

/// 单个安装产物的声明式描述符（支持已知内置键七语种优先 + 未知扩展协议 `LocalizedText` 兜底）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallArtifactDescriptor {
    /// 产物稳定唯一标识（例如 `"shortcut.desktop"`、`"ext.shell_context"`）。
    pub id: String,
    /// 所属分节分类。
    pub category: InstallArtifactCategory,
    /// 交互形态（开关或一次性动作）。
    pub kind: InstallArtifactKind,
    /// 当前实时探测状态。
    pub state: InstallArtifactStatus,
    /// 是否为强制必选产物（为 `true` 时严禁关闭，仅缺失或漂移时允许修复）。
    pub mandatory: bool,
    /// 修改该产物是否需要管理员提权。
    pub requires_elevation: bool,
    /// 可选已知内置多语言键（命中时优先使用内置 7 语种原生文案）。
    pub builtin_i18n_key: Option<String>,
    /// 协议下发的兜底多语种标题（未知扩展产物直接消费，兜底 `en`）。
    pub label: LocalizedText,
    /// 协议下发的兜底多语种说明（未知扩展产物直接消费，兜底 `en`）。
    pub description: LocalizedText,
}

impl InstallArtifactDescriptor {
    /// 按当前 [`Locale`] 解析展示标题（已知 `builtin_i18n_key` 优先，其次回退协议 `label`，最终兜底 `id`）。
    #[must_use]
    pub fn resolved_label(&self, locale: Locale) -> &str {
        if let Some(key) = self.builtin_i18n_key.as_deref()
            && let Some((label, _)) = resolve_builtin_artifact_i18n(key, locale)
        {
            return label;
        }
        let fallback = self.label.resolve(locale);
        if fallback.is_empty() {
            self.id.as_str()
        } else {
            fallback
        }
    }

    /// 按当前 [`Locale`] 解析展示说明（已知 `builtin_i18n_key` 优先，其次回退协议 `description`）。
    #[must_use]
    pub fn resolved_description(&self, locale: Locale) -> &str {
        if let Some(key) = self.builtin_i18n_key.as_deref()
            && let Some((_, desc)) = resolve_builtin_artifact_i18n(key, locale)
        {
            return desc;
        }
        self.description.resolve(locale)
    }

    /// 构造包含全部已注册语种标题的 [`LocalizedText`]（供跨语种全局搜索索引消费）。
    #[must_use]
    pub fn effective_localized_label(&self) -> LocalizedText {
        if let Some(key) = self.builtin_i18n_key.as_deref()
            && let Some(native) = builtin_artifact_localized_label(key)
        {
            return native;
        }
        if self.label.is_empty() {
            LocalizedText::new(self.id.clone())
        } else {
            self.label.clone()
        }
    }

    /// 构造包含全部已注册语种说明的 [`LocalizedText`]（供跨语种全局搜索索引消费）。
    #[must_use]
    pub fn effective_localized_description(&self) -> LocalizedText {
        if let Some(key) = self.builtin_i18n_key.as_deref()
            && let Some(native) = builtin_artifact_localized_description(key)
        {
            return native;
        }
        self.description.clone()
    }

    /// 判断该产物是否允许作为可切换开关交互（非强制、开关型且非 `Unavailable`）。
    #[must_use]
    pub const fn is_toggleable(&self) -> bool {
        matches!(self.kind, InstallArtifactKind::Toggle)
            && !self.mandatory
            && !matches!(self.state, InstallArtifactStatus::Unavailable)
    }

    /// 判断该产物当前是否支持触发「修复」动作。
    #[must_use]
    pub const fn can_repair(&self) -> bool {
        if matches!(self.state, InstallArtifactStatus::Unavailable) {
            return false;
        }
        match self.kind {
            InstallArtifactKind::Action => true,
            InstallArtifactKind::Toggle => {
                if self.mandatory {
                    self.state.needs_repair()
                } else {
                    matches!(self.state, InstallArtifactStatus::Drifted)
                }
            }
        }
    }
}

/// 安装产物管理页运行期状态机阶段。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum InstallArtifactsPhase {
    /// 不可用（便携版、开发态、无安装收据或旧版不兼容 Stub，默认隐藏模块）。
    #[default]
    Unavailable,
    /// 已就绪并展示最新产物快照。
    Ready,
    /// 后台正在执行 `artifacts query --json` 刷新。
    Refreshing,
    /// 后台正在执行 `artifacts apply` 应用变更。
    Applying,
    /// 用户取消了管理员 UAC 提权弹窗（保留已暂存草稿供继续调整或重试）。
    ElevationCancelled,
    /// 刷新或批量应用失败，携带面向用户的脱敏错误摘要。
    Failed(String),
}

impl InstallArtifactsPhase {
    /// 当前是否处于后台异步忙碌阶段（刷新或应用进行中）。
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        matches!(self, Self::Refreshing | Self::Applying)
    }
}

/// 安装产物管理纯内存状态（Layer 1 零磁盘 I/O，不参与用户配置序列化）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallArtifactsState {
    /// 维护代理是否可用（收据存在且协议探测成功）。
    pub available: bool,
    /// 安装收据上报的应用唯一标识。
    pub app_id: String,
    /// 当前安装作用域（`PerUser` / `PerMachine`）。
    pub scope: InstallScope,
    /// 变更操作是否需要管理员提权。
    pub elevation_required: bool,
    /// 当前平台是否支持图形化提权（Windows 为 `true`，Linux `PerMachine` 为 `false`）。
    pub elevation_supported: bool,
    /// 当前探测到的全部安装产物清单（按声明顺序排列）。
    pub artifacts: Vec<InstallArtifactDescriptor>,
    /// 当前运行阶段。
    pub phase: InstallArtifactsPhase,
    /// Windows `PerMachine` 模式下已暂存的待批量提交操作草稿（按产物 ID 索引）。
    pub pending_operations: BTreeMap<String, InstallArtifactAction>,
    /// `PerUser` 即点即用模式下正在后台执行变更的产物 ID 集合（用于卡片内加载态反馈）。
    pub busy_artifact_ids: BTreeSet<String>,
    /// 单条产物的最近一次执行错误摘要（用于卡片内联错误反馈）。
    pub artifact_errors: BTreeMap<String, String>,
    /// 页顶横幅附加提示信息（如部分失败详情或提权取消说明）。
    pub last_message: Option<String>,
    /// Linux `PerMachine` 只读态自定义终端维护命令提示（为空时回退默认命令）。
    pub readonly_command_hint: Option<String>,
}

impl InstallArtifactsState {
    /// 当前「安装」条件内置模块是否处于激活可见态（必须可用且至少包含一条有效产物）。
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.available && !self.artifacts.is_empty()
    }

    /// 是否采用 Windows `PerMachine` 暂存草稿 + 单次 UAC 批量提交模式。
    #[must_use]
    pub const fn uses_staged_batch_mode(&self) -> bool {
        matches!(self.scope, InstallScope::PerMachine) && self.elevation_supported
    }

    /// 是否处于 Linux `PerMachine` 只读降级模式（需要提权但不支持图形提权）。
    #[must_use]
    pub const fn is_read_only(&self) -> bool {
        matches!(self.scope, InstallScope::PerMachine)
            && self.elevation_required
            && !self.elevation_supported
    }

    /// 是否存在尚未提交的草稿变更。
    #[must_use]
    pub fn has_pending_changes(&self) -> bool {
        !self.pending_operations.is_empty()
    }

    /// 返回尚未提交的草稿变更条数。
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending_operations.len()
    }

    /// 判断指定产物当前是否正在后台执行操作。
    #[must_use]
    pub fn is_artifact_busy(&self, id: &str) -> bool {
        self.busy_artifact_ids.contains(id)
    }

    /// 按产物 ID 查找描述符。
    #[must_use]
    pub fn find_artifact(&self, id: &str) -> Option<&InstallArtifactDescriptor> {
        self.artifacts.iter().find(|a| a.id == id)
    }

    /// 计算开关型产物在当前界面上应展示的选中态（叠加暂存草稿）。
    #[must_use]
    pub fn effective_toggle_checked(&self, artifact: &InstallArtifactDescriptor) -> bool {
        match self.pending_operations.get(&artifact.id) {
            Some(InstallArtifactAction::Enable | InstallArtifactAction::Repair) => true,
            Some(InstallArtifactAction::Disable) => false,
            None => artifact.state.is_enabled(),
        }
    }

    /// 在 `PerMachine` 暂存模式下记录一条开关切换草稿；若切换回当前真实状态则自动撤销该条草稿。
    pub fn stage_toggle(&mut self, id: &str, enabled: bool) {
        if self.is_read_only() {
            return;
        }
        let Some(artifact) = self.find_artifact(id) else {
            return;
        };
        if !artifact.is_toggleable() {
            return;
        }
        let current_enabled = artifact.state.is_enabled();
        if enabled == current_enabled {
            self.pending_operations.remove(id);
        } else {
            let action = if enabled {
                InstallArtifactAction::Enable
            } else {
                InstallArtifactAction::Disable
            };
            self.pending_operations.insert(id.to_owned(), action);
        }
        self.artifact_errors.remove(id);
    }

    /// 在 `PerMachine` 暂存模式下记录一条修复草稿。
    pub fn stage_repair(&mut self, id: &str) {
        if self.is_read_only() {
            return;
        }
        let Some(artifact) = self.find_artifact(id) else {
            return;
        };
        if !artifact.can_repair() {
            return;
        }
        self.pending_operations
            .insert(id.to_owned(), InstallArtifactAction::Repair);
        self.artifact_errors.remove(id);
    }

    /// 放弃全部暂存草稿变更，并清理提权取消提示态。
    pub fn discard_pending(&mut self) {
        self.pending_operations.clear();
        if matches!(self.phase, InstallArtifactsPhase::ElevationCancelled) {
            self.phase = if self.is_available() {
                InstallArtifactsPhase::Ready
            } else {
                InstallArtifactsPhase::Unavailable
            };
            self.last_message = None;
        }
    }

    /// 按产物声明顺序导出待批量提交的操作列表。
    #[must_use]
    pub fn pending_operations_vec(&self) -> Vec<InstallArtifactOperation> {
        let mut out = Vec::with_capacity(self.pending_operations.len());
        for artifact in &self.artifacts {
            if let Some(&action) = self.pending_operations.get(&artifact.id) {
                out.push(InstallArtifactOperation {
                    id: artifact.id.clone(),
                    action,
                });
            }
        }
        out
    }

    /// 标记管理员提权被用户取消：优雅保留全部已暂存草稿并记录取消状态。
    pub fn mark_elevation_cancelled(&mut self, detail: Option<String>) {
        self.busy_artifact_ids.clear();
        self.phase = InstallArtifactsPhase::ElevationCancelled;
        self.last_message = detail;
    }

    /// 回写最新的探测快照并收敛状态（清理已完成项的忙碌态与过时草稿）。
    pub fn apply_snapshot(
        &mut self,
        app_id: impl Into<String>,
        scope: InstallScope,
        elevation_required: bool,
        elevation_supported: bool,
        artifacts: Vec<InstallArtifactDescriptor>,
    ) {
        self.app_id = app_id.into();
        self.scope = scope;
        self.elevation_required = elevation_required;
        self.elevation_supported = elevation_supported;
        self.artifacts = artifacts;
        self.available = !self.artifacts.is_empty();
        self.busy_artifact_ids.clear();
        self.phase = if self.available {
            InstallArtifactsPhase::Ready
        } else {
            InstallArtifactsPhase::Unavailable
        };
        // 清理已不存在于最新快照中的草稿与错误条目。
        let valid_ids: BTreeSet<&str> = self.artifacts.iter().map(|a| a.id.as_str()).collect();
        self.pending_operations
            .retain(|id, _| valid_ids.contains(id.as_str()));
        self.artifact_errors
            .retain(|id, _| valid_ids.contains(id.as_str()));
    }

    /// 静默重置为不可用隐藏态（用于无收据、便携态或旧版 Stub 降级）。
    pub fn clear_unavailable(&mut self) {
        *self = Self::default();
    }

    /// 返回当前生效的 Linux `PerMachine` 只读终端命令提示文本。
    #[must_use]
    pub fn effective_readonly_command_hint(&self) -> &str {
        self.readonly_command_hint
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(DEFAULT_LINUX_READONLY_COMMAND_HINT)
    }
}

// ── 七语种原生本地化文案（EnUs / ZhCn / ZhTw / JaJp / KoKr / DeDe / FrFr） ──

/// 「安装」设置模块七语种静态文案表。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct InstallArtifactsStrings {
    /// 模块主标题。
    pub module_title: &'static str,
    /// 模块副标题说明。
    pub module_description: &'static str,
    /// 通用搜索条目：安装产物管理标题。
    pub search_overview_title: &'static str,
    /// 通用搜索条目：安装产物管理说明。
    pub search_overview_description: &'static str,
    /// 分节标题：快捷方式。
    pub category_shortcuts: &'static str,
    /// 分节标题：系统集成。
    pub category_system_integration: &'static str,
    /// 分节标题：维护。
    pub category_maintenance: &'static str,
    /// 作用域标题：每用户安装。
    pub scope_per_user: &'static str,
    /// 作用域标题：每机器安装。
    pub scope_per_machine: &'static str,
    /// 作用域副标题：每用户即点即用。
    pub scope_per_user_subtitle: &'static str,
    /// 作用域副标题：Windows 每机器批量 UAC。
    pub scope_per_machine_subtitle: &'static str,
    /// 作用域副标题：Linux 每机器只读。
    pub scope_per_machine_readonly_subtitle: &'static str,
    /// 页顶按钮：重新检查。
    pub btn_recheck: &'static str,
    /// 按钮：修复。
    pub btn_repair: &'static str,
    /// 按钮：应用更改（带盾牌图标）。
    pub btn_apply_changes: &'static str,
    /// 按钮：放弃更改。
    pub btn_discard_changes: &'static str,
    /// Windows `PerMachine` 页顶管理员提权说明横幅。
    pub per_machine_elevation_banner: &'static str,
    /// Windows `PerMachine` 暂存草稿待应用条标题前缀（后接数量）。
    pub pending_changes_summary_prefix: &'static str,
    /// 用户取消 UAC 后的保留草稿提示。
    pub elevation_cancelled_banner: &'static str,
    /// Linux `PerMachine` 只读提示横幅。
    pub linux_readonly_banner: &'static str,
    /// Linux `PerMachine` 终端命令提示标签。
    pub linux_readonly_command_label: &'static str,
    /// 状态徽章：已启用 / 正常。
    pub status_present: &'static str,
    /// 状态徽章：缺失 / 未启用。
    pub status_missing: &'static str,
    /// 状态徽章：已漂移。
    pub status_drifted: &'static str,
    /// 状态徽章：不可用。
    pub status_unavailable: &'static str,
    /// 状态徽章：必选（不可关闭）。
    pub badge_required: &'static str,
    /// 状态徽章：待应用。
    pub badge_pending: &'static str,
    /// 状态徽章：正在应用。
    pub badge_applying: &'static str,
    /// 状态文案：正在检查安装产物。
    pub phase_refreshing: &'static str,
    /// 状态文案：正在应用更改。
    pub phase_applying: &'static str,
}

impl InstallArtifactsStrings {
    /// 英语（`en-US`）。
    pub const EN: Self = Self {
        module_title: "Installation",
        module_description: "Manage shortcuts, PATH entries, file associations, and installer artifacts",
        search_overview_title: "Installation artifacts",
        search_overview_description: "Manage desktop shortcuts, Start Menu entries, PATH, and file associations",
        category_shortcuts: "Shortcuts",
        category_system_integration: "System integration",
        category_maintenance: "Maintenance",
        scope_per_user: "Per-user installation",
        scope_per_machine: "Per-machine installation",
        scope_per_user_subtitle: "Changes apply immediately for your user account",
        scope_per_machine_subtitle: "Stage changes below and apply them in a single administrator prompt",
        scope_per_machine_readonly_subtitle: "Installed for all users — read-only in this session",
        btn_recheck: "Re-check",
        btn_repair: "Repair",
        btn_apply_changes: "Apply changes",
        btn_discard_changes: "Discard changes",
        per_machine_elevation_banner: "This app is installed for all users. Changes require administrator permission and will be applied together in one prompt.",
        pending_changes_summary_prefix: "Pending changes:",
        elevation_cancelled_banner: "Administrator approval was cancelled. Your staged changes have been kept.",
        linux_readonly_banner: "Per-machine installation cannot request graphical elevation on Linux. Run the maintenance command with sudo in a terminal to apply changes.",
        linux_readonly_command_label: "Terminal command",
        status_present: "Installed",
        status_missing: "Not installed",
        status_drifted: "Needs repair",
        status_unavailable: "Unavailable",
        badge_required: "Required",
        badge_pending: "Pending",
        badge_applying: "Applying...",
        phase_refreshing: "Checking installation artifacts...",
        phase_applying: "Applying installation changes...",
    };

    /// 简体中文（`zh-CN`）。
    pub const ZH_CN: Self = Self {
        module_title: "安装",
        module_description: "管理快捷方式、PATH 环境变量、文件关联及其他安装产物",
        search_overview_title: "安装产物",
        search_overview_description: "管理桌面快捷方式、开始菜单项、环境变量 PATH 与文件关联",
        category_shortcuts: "快捷方式",
        category_system_integration: "系统集成",
        category_maintenance: "维护",
        scope_per_user: "当前用户安装",
        scope_per_machine: "本机所有用户安装",
        scope_per_user_subtitle: "更改将立即对当前用户生效，无需管理员提权",
        scope_per_machine_subtitle: "可先暂存多项更改，再通过单次管理员提权统一应用",
        scope_per_machine_readonly_subtitle: "面向本机所有用户安装，当前会话以只读模式展示",
        btn_recheck: "重新检查",
        btn_repair: "修复",
        btn_apply_changes: "应用更改",
        btn_discard_changes: "放弃更改",
        per_machine_elevation_banner: "此应用已为所有用户安装。修改安装产物需要管理员权限，系统会将全部暂存更改合并为一次提权确认。",
        pending_changes_summary_prefix: "待应用更改：",
        elevation_cancelled_banner: "已取消管理员提权，您的暂存更改已保留。",
        linux_readonly_banner: "Linux 下每机器安装不支持图形界面提权，当前以只读状态展示。请在终端中使用 sudo 执行维护命令以应用变更。",
        linux_readonly_command_label: "终端维护命令",
        status_present: "已安装",
        status_missing: "未安装",
        status_drifted: "需修复",
        status_unavailable: "不可用",
        badge_required: "必选",
        badge_pending: "待应用",
        badge_applying: "应用中...",
        phase_refreshing: "正在检查安装产物...",
        phase_applying: "正在应用安装更改...",
    };

    /// 繁体中文（`zh-TW`）。
    pub const ZH_TW: Self = Self {
        module_title: "安裝",
        module_description: "管理捷徑、PATH 環境變數、檔案關聯及其他安裝產物",
        search_overview_title: "安裝產物",
        search_overview_description: "管理桌面捷徑、開始功能表項目、環境變數 PATH 與檔案關聯",
        category_shortcuts: "捷徑",
        category_system_integration: "系統整合",
        category_maintenance: "維護",
        scope_per_user: "目前使用者安裝",
        scope_per_machine: "本機所有使用者安裝",
        scope_per_user_subtitle: "變更將立即套用於目前使用者，無需系統管理員權限",
        scope_per_machine_subtitle: "可先暫存多項變更，再透過單次系統管理員提示統一套用",
        scope_per_machine_readonly_subtitle: "為本機所有使用者安裝，目前工作階段以唯讀模式顯示",
        btn_recheck: "重新檢查",
        btn_repair: "修復",
        btn_apply_changes: "套用變更",
        btn_discard_changes: "捨棄變更",
        per_machine_elevation_banner: "此應用程式已為所有使用者安裝。變更安裝產物需要系統管理員權限，系統會將所有暫存變更合併為一次確認。",
        pending_changes_summary_prefix: "待套用變更：",
        elevation_cancelled_banner: "已取消系統管理員授權，您暫存的變更已保留。",
        linux_readonly_banner: "Linux 下的每部機器安裝不支援圖形介面提權，目前為唯讀狀態。請在終端機使用 sudo 執行維護命令。",
        linux_readonly_command_label: "終端機維護命令",
        status_present: "已安裝",
        status_missing: "未安裝",
        status_drifted: "需修復",
        status_unavailable: "無法使用",
        badge_required: "必要",
        badge_pending: "待套用",
        badge_applying: "套用中...",
        phase_refreshing: "正在檢查安裝產物...",
        phase_applying: "正在套用安裝變更...",
    };

    /// 日语（`ja-JP`）。
    pub const JA_JP: Self = Self {
        module_title: "インストール",
        module_description: "ショートカット、PATH、ファイル関連付けなどのインストール項目を管理します",
        search_overview_title: "インストール項目",
        search_overview_description: "デスクトップやスタートメニューのショートカット、PATH、ファイル関連付けを管理",
        category_shortcuts: "ショートカット",
        category_system_integration: "システム統合",
        category_maintenance: "メンテナンス",
        scope_per_user: "ユーザーごとのインストール",
        scope_per_machine: "マシン全体のインストール",
        scope_per_user_subtitle: "変更は現在のユーザーアカウントに即座に適用されます",
        scope_per_machine_subtitle: "変更を下書きとしてまとめ、1 回の管理者確認で一括適用します",
        scope_per_machine_readonly_subtitle: "全ユーザー向けにインストール済み（このセッションでは読み取り専用）",
        btn_recheck: "再確認",
        btn_repair: "修復",
        btn_apply_changes: "変更を適用",
        btn_discard_changes: "変更を破棄",
        per_machine_elevation_banner: "このアプリは全ユーザー向けにインストールされています。変更には管理者権限が必要で、まとめて 1 回の確認で適用されます。",
        pending_changes_summary_prefix: "保留中の変更：",
        elevation_cancelled_banner: "管理者権限の確認がキャンセルされました。下書きの変更は保持されています。",
        linux_readonly_banner: "Linux のマシン全体インストールでは GUI からの権限昇格に対応していません。端末で sudo を付けてメンテナンスコマンドを実行してください。",
        linux_readonly_command_label: "端末コマンド",
        status_present: "インストール済み",
        status_missing: "未インストール",
        status_drifted: "修復が必要",
        status_unavailable: "利用不可",
        badge_required: "必須",
        badge_pending: "保留中",
        badge_applying: "適用中...",
        phase_refreshing: "インストール項目を確認中...",
        phase_applying: "変更を適用中...",
    };

    /// 韩语（`ko-KR`）。
    pub const KO_KR: Self = Self {
        module_title: "설치",
        module_description: "바로 가기, PATH 항목, 파일 연결 및 설치 구성 요소를 관리합니다",
        search_overview_title: "설치 구성 요소",
        search_overview_description: "바탕 화면 바로 가기, 시작 메뉴 항목, PATH 및 파일 연결 관리",
        category_shortcuts: "바로 가기",
        category_system_integration: "시스템 통합",
        category_maintenance: "유지 관리",
        scope_per_user: "사용자별 설치",
        scope_per_machine: "모든 사용자 설치",
        scope_per_user_subtitle: "변경 사항이 현재 사용자 계정에 즉시 적용됩니다",
        scope_per_machine_subtitle: "변경 사항을 임시 저장한 뒤 한 번의 관리자 권한 승인으로 일괄 적용합니다",
        scope_per_machine_readonly_subtitle: "모든 사용자용으로 설치됨 — 현재 세션에서는 읽기 전용",
        btn_recheck: "다시 확인",
        btn_repair: "복구",
        btn_apply_changes: "변경 사항 적용",
        btn_discard_changes: "변경 사항 취소",
        per_machine_elevation_banner: "이 앱은 모든 사용자용으로 설치되어 있습니다. 변경하려면 관리자 권한이 필요하며 한 번의 확인으로 함께 적용됩니다.",
        pending_changes_summary_prefix: "대기 중인 변경 사항:",
        elevation_cancelled_banner: "관리자 권한 승인이 취소되었습니다. 임시 저장된 변경 사항은 유지됩니다.",
        linux_readonly_banner: "Linux의 모든 사용자 설치에서는 그래픽 권한 상승을 지원하지 않습니다. 터미널에서 sudo로 유지 관리 명령을 실행하세요.",
        linux_readonly_command_label: "터미널 명령",
        status_present: "설치됨",
        status_missing: "설치되지 않음",
        status_drifted: "복구 필요",
        status_unavailable: "사용 불가",
        badge_required: "필수",
        badge_pending: "대기 중",
        badge_applying: "적용 중...",
        phase_refreshing: "설치 구성 요소 확인 중...",
        phase_applying: "설치 변경 사항 적용 중...",
    };

    /// 德语（`de-DE`）。
    pub const DE_DE: Self = Self {
        module_title: "Installation",
        module_description: "Verknüpfungen, PATH-Einträge, Dateizuordnungen und Installationsartefakte verwalten",
        search_overview_title: "Installationsartefakte",
        search_overview_description: "Desktop-Verknüpfungen, Startmenüeinträge, PATH und Dateizuordnungen verwalten",
        category_shortcuts: "Verknüpfungen",
        category_system_integration: "Systemintegration",
        category_maintenance: "Wartung",
        scope_per_user: "Benutzerinstallation",
        scope_per_machine: "Systemweite Installation",
        scope_per_user_subtitle: "Änderungen werden sofort für Ihr Benutzerkonto übernommen",
        scope_per_machine_subtitle: "Änderungen vormerken und in einer einzigen Administratorabfrage anwenden",
        scope_per_machine_readonly_subtitle: "Für alle Benutzer installiert — in dieser Sitzung schreibgeschützt",
        btn_recheck: "Erneut prüfen",
        btn_repair: "Reparieren",
        btn_apply_changes: "Änderungen anwenden",
        btn_discard_changes: "Änderungen verwerfen",
        per_machine_elevation_banner: "Diese App ist für alle Benutzer installiert. Änderungen erfordern Administratorrechte und werden gemeinsam in einer Abfrage angewendet.",
        pending_changes_summary_prefix: "Ausstehende Änderungen:",
        elevation_cancelled_banner: "Die Administratorfreigabe wurde abgebrochen. Ihre vorgemerkten Änderungen bleiben erhalten.",
        linux_readonly_banner: "Unter Linux unterstützt eine systemweite Installation keine grafische Rechteerhöhung. Führen Sie den Wartungsbefehl mit sudo im Terminal aus.",
        linux_readonly_command_label: "Terminalbefehl",
        status_present: "Installiert",
        status_missing: "Nicht installiert",
        status_drifted: "Reparatur nötig",
        status_unavailable: "Nicht verfügbar",
        badge_required: "Erforderlich",
        badge_pending: "Ausstehend",
        badge_applying: "Wird angewendet...",
        phase_refreshing: "Installationsartefakte werden geprüft...",
        phase_applying: "Installationsänderungen werden angewendet...",
    };

    /// 法语（`fr-FR`）。
    pub const FR_FR: Self = Self {
        module_title: "Installation",
        module_description: "Gérer les raccourcis, les entrées PATH, les associations de fichiers et les artefacts d'installation",
        search_overview_title: "Artefacts d'installation",
        search_overview_description: "Gérer les raccourcis du bureau, du menu Démarrer, le PATH et les associations de fichiers",
        category_shortcuts: "Raccourcis",
        category_system_integration: "Intégration système",
        category_maintenance: "Maintenance",
        scope_per_user: "Installation par utilisateur",
        scope_per_machine: "Installation pour tous les utilisateurs",
        scope_per_user_subtitle: "Les modifications s'appliquent immédiatement à votre compte utilisateur",
        scope_per_machine_subtitle: "Préparez vos modifications et appliquez-les en une seule demande administrateur",
        scope_per_machine_readonly_subtitle: "Installée pour tous les utilisateurs — lecture seule dans cette session",
        btn_recheck: "Vérifier à nouveau",
        btn_repair: "Réparer",
        btn_apply_changes: "Appliquer les modifications",
        btn_discard_changes: "Annuler les modifications",
        per_machine_elevation_banner: "Cette application est installée pour tous les utilisateurs. Les modifications nécessitent des droits administrateur et seront appliquées en une seule confirmation.",
        pending_changes_summary_prefix: "Modifications en attente :",
        elevation_cancelled_banner: "L'autorisation administrateur a été annulée. Vos modifications préparées ont été conservées.",
        linux_readonly_banner: "Sous Linux, l'élévation graphique n'est pas prise en charge pour une installation système. Exécutez la commande de maintenance avec sudo dans un terminal.",
        linux_readonly_command_label: "Commande terminal",
        status_present: "Installé",
        status_missing: "Non installé",
        status_drifted: "Réparation requise",
        status_unavailable: "Indisponible",
        badge_required: "Obligatoire",
        badge_pending: "En attente",
        badge_applying: "Application...",
        phase_refreshing: "Vérification des artefacts d'installation...",
        phase_applying: "Application des modifications d'installation...",
    };

    /// 按当前 [`Locale`] 返回全部 7 语种原生静态文案表。
    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::EN,
            Locale::ZhCn => Self::ZH_CN,
            Locale::ZhTw => Self::ZH_TW,
            Locale::JaJp => Self::JA_JP,
            Locale::KoKr => Self::KO_KR,
            Locale::DeDe => Self::DE_DE,
            Locale::FrFr => Self::FR_FR,
        }
    }

    /// 返回指定产物分类的本地化分节标题。
    #[must_use]
    pub const fn category_title(&self, category: InstallArtifactCategory) -> &'static str {
        match category {
            InstallArtifactCategory::Shortcuts => self.category_shortcuts,
            InstallArtifactCategory::SystemIntegration => self.category_system_integration,
            InstallArtifactCategory::Maintenance => self.category_maintenance,
        }
    }
}

/// 为已知内置安装产物 `builtin_i18n_key` 解析 7 语种原生 `(label, description)`。
///
/// 未知扩展产物键返回 `None`，由调用方自动回退至协议下发的 `LocalizedText`。
#[must_use]
pub fn resolve_builtin_artifact_i18n(
    key: &str,
    locale: Locale,
) -> Option<(&'static str, &'static str)> {
    match key {
        BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT => Some(match locale {
            Locale::EnUs => ("Desktop shortcut", "Create a shortcut on the desktop"),
            Locale::ZhCn => ("桌面快捷方式", "在桌面创建应用快捷方式"),
            Locale::ZhTw => ("桌面捷徑", "在桌面建立應用程式捷徑"),
            Locale::JaJp => (
                "デスクトップショートカット",
                "デスクトップにアプリのショートカットを作成します",
            ),
            Locale::KoKr => ("바탕 화면 바로 가기", "바탕 화면에 앱 바로 가기를 만듭니다"),
            Locale::DeDe => (
                "Desktop-Verknüpfung",
                "Eine Verknüpfung auf dem Desktop erstellen",
            ),
            Locale::FrFr => ("Raccourci Bureau", "Créer un raccourci sur le bureau"),
        }),
        BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT => Some(match locale {
            Locale::EnUs => (
                "Start Menu shortcut",
                "Create an entry in the Start Menu or app launcher",
            ),
            Locale::ZhCn => ("开始菜单快捷方式", "在开始菜单或应用启动器中创建入口"),
            Locale::ZhTw => ("開始功能表捷徑", "在開始功能表或應用程式啟動器中建立項目"),
            Locale::JaJp => (
                "スタートメニューショートカット",
                "スタートメニューまたはアプリランチャーに項目を作成します",
            ),
            Locale::KoKr => (
                "시작 메뉴 바로 가기",
                "시작 메뉴 또는 앱 런처에 항목을 만듭니다",
            ),
            Locale::DeDe => (
                "Startmenü-Verknüpfung",
                "Einen Eintrag im Startmenü oder App-Starter erstellen",
            ),
            Locale::FrFr => (
                "Raccourci du menu Démarrer",
                "Créer une entrée dans le menu Démarrer ou le lanceur",
            ),
        }),
        BUILTIN_ARTIFACT_KEY_PATH_ENTRY | "artifact.path_entry" | "artifact.path" => {
            Some(match locale {
                Locale::EnUs => (
                    "Add to PATH",
                    "Make command-line tools available from any terminal",
                ),
                Locale::ZhCn => ("添加到环境变量 PATH", "允许在任意终端中直接调用命令行工具"),
                Locale::ZhTw => ("加入環境變數 PATH", "允許在任意終端機中直接呼叫命令列工具"),
                Locale::JaJp => (
                    "PATH に追加",
                    "任意の端末からコマンドラインツールを利用できるようにします",
                ),
                Locale::KoKr => (
                    "PATH에 추가",
                    "어느 터미널에서나 명령줄 도구를 사용할 수 있도록 합니다",
                ),
                Locale::DeDe => (
                    "Zu PATH hinzufügen",
                    "Befehlszeilenwerkzeuge in jedem Terminal verfügbar machen",
                ),
                Locale::FrFr => (
                    "Ajouter au PATH",
                    "Rendre les outils en ligne de commande accessibles depuis tout terminal",
                ),
            })
        }
        BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS
        | "artifact.file_associations"
        | "artifact.file_association" => Some(match locale {
            Locale::EnUs => (
                "File associations",
                "Register supported file types to open with this app",
            ),
            Locale::ZhCn => ("文件关联", "注册支持的文件类型以使用此应用打开"),
            Locale::ZhTw => ("檔案關聯", "註冊支援的檔案類型以使用此應用程式開啟"),
            Locale::JaJp => (
                "ファイル関連付け",
                "対応するファイル形式をこのアプリで開くよう登録します",
            ),
            Locale::KoKr => (
                "파일 연결",
                "지원되는 파일 형식을 이 앱으로 열도록 등록합니다",
            ),
            Locale::DeDe => (
                "Dateizuordnungen",
                "Unterstützte Dateitypen zum Öffnen mit dieser App registrieren",
            ),
            Locale::FrFr => (
                "Associations de fichiers",
                "Associer les types de fichiers pris en charge à cette application",
            ),
        }),
        _ => None,
    }
}

/// 构造包含全部 7 语种原生标题的 [`LocalizedText`]（供搜索索引与元数据复用）。
#[must_use]
pub fn builtin_artifact_localized_label(key: &str) -> Option<LocalizedText> {
    let (en, _) = resolve_builtin_artifact_i18n(key, Locale::EnUs)?;
    let mut text = LocalizedText::new(en);
    for locale in Locale::ALL {
        if locale != Locale::EnUs
            && let Some((label, _)) = resolve_builtin_artifact_i18n(key, locale)
        {
            text = text.with_translation(locale.tag(), label);
        }
    }
    Some(text)
}

/// 构造包含全部 7 语种原生说明的 [`LocalizedText`]（供搜索索引与元数据复用）。
#[must_use]
pub fn builtin_artifact_localized_description(key: &str) -> Option<LocalizedText> {
    let (_, en) = resolve_builtin_artifact_i18n(key, Locale::EnUs)?;
    let mut text = LocalizedText::new(en);
    for locale in Locale::ALL {
        if locale != Locale::EnUs
            && let Some((_, desc)) = resolve_builtin_artifact_i18n(key, locale)
        {
            text = text.with_translation(locale.tag(), desc);
        }
    }
    Some(text)
}

/// 构造「安装」内置模块的完整 7 语种标题。
#[must_use]
pub fn installation_module_title() -> LocalizedText {
    let mut text = LocalizedText::new(InstallArtifactsStrings::EN.module_title);
    for locale in Locale::ALL {
        if locale != Locale::EnUs {
            text = text.with_translation(
                locale.tag(),
                InstallArtifactsStrings::for_locale(locale).module_title,
            );
        }
    }
    text
}

/// 构造「安装」内置模块的完整 7 语种简介。
#[must_use]
pub fn installation_module_description() -> LocalizedText {
    let mut text = LocalizedText::new(InstallArtifactsStrings::EN.module_description);
    for locale in Locale::ALL {
        if locale != Locale::EnUs {
            text = text.with_translation(
                locale.tag(),
                InstallArtifactsStrings::for_locale(locale).module_description,
            );
        }
    }
    text
}

/// 构造「安装产物」通用搜索条目的完整 7 语种标题。
#[must_use]
pub fn installation_overview_title() -> LocalizedText {
    let mut text = LocalizedText::new(InstallArtifactsStrings::EN.search_overview_title);
    for locale in Locale::ALL {
        if locale != Locale::EnUs {
            text = text.with_translation(
                locale.tag(),
                InstallArtifactsStrings::for_locale(locale).search_overview_title,
            );
        }
    }
    text
}

/// 构造「安装产物」通用搜索条目的完整 7 语种说明。
#[must_use]
pub fn installation_overview_description() -> LocalizedText {
    let mut text = LocalizedText::new(InstallArtifactsStrings::EN.search_overview_description);
    for locale in Locale::ALL {
        if locale != Locale::EnUs {
            text = text.with_translation(
                locale.tag(),
                InstallArtifactsStrings::for_locale(locale).search_overview_description,
            );
        }
    }
    text
}
