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
    pub const EN: Self = Self::for_locale(Locale::EnUs);
    /// 简体中文（`zh-CN`）。
    pub const ZH_CN: Self = Self::for_locale(Locale::ZhCn);
    /// 繁体中文（`zh-TW`）。
    pub const ZH_TW: Self = Self::for_locale(Locale::ZhTw);
    /// 日语（`ja-JP`）。
    pub const JA_JP: Self = Self::for_locale(Locale::JaJp);
    /// 韩语（`ko-KR`）。
    pub const KO_KR: Self = Self::for_locale(Locale::KoKr);
    /// 德语（`de-DE`）。
    pub const DE_DE: Self = Self::for_locale(Locale::DeDe);
    /// 法语（`fr-FR`）。
    pub const FR_FR: Self = Self::for_locale(Locale::FrFr);

    /// 按当前 [`Locale`] 返回全部 7 语种原生静态文案表（单一真相源位于 `locales/*.toml`）。
    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        let s = crate::i18n::SettingsStrings::for_locale(locale);
        Self {
            module_title: s.install_artifacts_module_title,
            module_description: s.install_artifacts_module_description,
            search_overview_title: s.install_artifacts_search_overview_title,
            search_overview_description: s.install_artifacts_search_overview_description,
            category_shortcuts: s.install_artifacts_category_shortcuts,
            category_system_integration: s.install_artifacts_category_system_integration,
            category_maintenance: s.install_artifacts_category_maintenance,
            scope_per_user: s.install_artifacts_scope_per_user,
            scope_per_machine: s.install_artifacts_scope_per_machine,
            scope_per_user_subtitle: s.install_artifacts_scope_per_user_subtitle,
            scope_per_machine_subtitle: s.install_artifacts_scope_per_machine_subtitle,
            scope_per_machine_readonly_subtitle: s
                .install_artifacts_scope_per_machine_readonly_subtitle,
            btn_recheck: s.install_artifacts_btn_recheck,
            btn_repair: s.install_artifacts_btn_repair,
            btn_apply_changes: s.install_artifacts_btn_apply_changes,
            btn_discard_changes: s.install_artifacts_btn_discard_changes,
            per_machine_elevation_banner: s.install_artifacts_per_machine_elevation_banner,
            pending_changes_summary_prefix: s.install_artifacts_pending_changes_summary_prefix,
            elevation_cancelled_banner: s.install_artifacts_elevation_cancelled_banner,
            linux_readonly_banner: s.install_artifacts_linux_readonly_banner,
            linux_readonly_command_label: s.install_artifacts_linux_readonly_command_label,
            status_present: s.install_artifacts_status_present,
            status_missing: s.install_artifacts_status_missing,
            status_drifted: s.install_artifacts_status_drifted,
            status_unavailable: s.install_artifacts_status_unavailable,
            badge_required: s.install_artifacts_badge_required,
            badge_pending: s.install_artifacts_badge_pending,
            badge_applying: s.install_artifacts_badge_applying,
            phase_refreshing: s.install_artifacts_phase_refreshing,
            phase_applying: s.install_artifacts_phase_applying,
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
    let s = crate::i18n::SettingsStrings::for_locale(locale);
    match key {
        BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT => Some((
            s.install_artifacts_desktop_shortcut_label,
            s.install_artifacts_desktop_shortcut_description,
        )),
        BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT => Some((
            s.install_artifacts_start_menu_shortcut_label,
            s.install_artifacts_start_menu_shortcut_description,
        )),
        BUILTIN_ARTIFACT_KEY_PATH_ENTRY | "artifact.path_entry" | "artifact.path" => Some((
            s.install_artifacts_path_entry_label,
            s.install_artifacts_path_entry_description,
        )),
        BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS
        | "artifact.file_associations"
        | "artifact.file_association" => Some((
            s.install_artifacts_file_associations_label,
            s.install_artifacts_file_associations_description,
        )),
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
