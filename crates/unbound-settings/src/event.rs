//! 设置系统强类型事件流、视图状态与纯函数状态归约器。
//!
//! 严格遵循 ADR-0062 状态持久化红线：
//! - 所有 [`ScrollableArea`] 均显式声明 [`ScrollPersistence`]（导航栏 `Persist`，内容区与全页搜索 `Ephemeral`）；
//! - 所有文件选择、网络探针与更新下载/重启操作仅发射意图事件，框架核心零磁盘 I/O 与零阻塞对话框。

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use unbound_anim::MotionPolicy;
use unbound_input::FocusVisualPolicy;
use unbound_math::corner::CORNER_N_ROUND;
use unbound_math::{Rect, Vec2};
use unbound_settings_core::maintenance::{PendingResetPlan, ResetExecutionReport, ResetPreset};
use unbound_settings_core::{
    BuiltinModuleId, DataRootMode, DiagnosticsSection, InputAndSearchSection, McpSection,
    McpTransportMode, ResetLevel, SettingSurface, SettingsStore, StorageSection,
    SystemAndPermissionsSection, WindowClosePolicy, WorkspaceSection,
};
use unbound_theme::{
    BackgroundSettings, CornerPreset, CornerRadiusScale, DEFAULT_LOADING_FEEDBACK_DELAY_MS,
    DEFAULT_OUTLINE_OUTSET_GAP, DEFAULT_OUTLINE_PRIMARY_WIDTH, DEFAULT_TAB_FIXED_WIDTH,
    DateTimeFormatSettings, FontSettings, LoadingFeedbackSettings, MotionSettings, SurfaceStyle,
    TabSizingSettings, TabWidthModePreference, ThemePreference,
};
use unbound_widgets::{
    ContextClose, ContextMenuState, FocusPulseConfig, FocusPulseState, PageTransitionState,
    PageTransitionTransform, PersistKey, ReorderableListController, ScrollPersistence,
    ScrollableArea, TransitionMode,
};

use unbound_app::prompt_decisions::{
    PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
    PROMPT_ID_WINDOW_CLOSE, PromptDecisionStore, PromptSuppressionScope,
};
use unbound_app::{DevToolsPolicy, const_fnv1a_hash};
use unbound_platform::FramePacingConfig;

use super::bridges::{
    DiagnosticsRuntimeState, McpRuntimeState, PendingShortcutConflict, ShortcutsRuntimeState,
    StorageMigrationConflict, StorageMigrationStrategy, SystemIntegrationRuntimeState,
};
use super::install_artifacts::InstallArtifactsState;
use super::module::{BuiltinSettingsModule, SettingsModuleId, SettingsRegistry};
use super::reorder::SettingsSidebarReorderState;
use super::reset::{PendingResetConfirmation, ResetRuntimeState};
use super::search::SettingsSearchHit;
use super::state::{
    AccentMode, BackdropPreference, DEFAULT_BACKDROP_STRENGTH,
    INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS, InstallArtifactOperation, InstallArtifactsPhase,
    MirrorRuleView, NetworkProfileMode, NetworkSettingsState, PageBackgroundMode,
    UI_APPEARANCE_EXT_NAMESPACE, UI_BACKGROUND_EXT_NAMESPACE, UI_PROMPTS_EXT_NAMESPACE,
    UiAppearanceExtras, UiBackgroundExtras, UiPromptsExtras, UpdateChannel, UpdateSettingsState,
    sanitize_frame_pacing_config, store_accent_mode, store_clamped_ui_scale,
    store_clear_recent_accent_colors, store_clear_recent_pictures, store_corner_settings,
    store_date_time_format_settings, store_devtools_policy, store_effective_backdrop_strength,
    store_effective_theme_kind, store_effective_window_backdrop, store_font_settings,
    store_frame_pacing_config, store_loading_feedback, store_motion_settings,
    store_outline_focus_settings, store_remove_recent_accent_color, store_remove_recent_picture,
    store_restore_recent_accent_colors, store_restore_recent_pictures, store_set_accent_mode,
    store_set_backdrop_preference, store_set_backdrop_strength, store_set_background_settings,
    store_set_corner_custom_n, store_set_corner_preset, store_set_corner_radius_scale,
    store_set_date_time_format_settings, store_set_devtools_policy, store_set_font_settings,
    store_set_frame_pacing_config, store_set_loading_feedback, store_set_locale_tag,
    store_set_motion_settings, store_set_outline_focus_settings, store_set_page_background_mode,
    store_set_surface_style, store_set_tab_sizing, store_set_theme_preference,
    store_set_title_bar_accent, store_set_ui_scale, store_set_update_settings,
    store_set_window_close_policy, store_surface_style, store_tab_sizing, store_theme_preference,
};

/// 侧边导航栏滚动区的稳定持久化语义键（ADR-0062）。
pub const NAV_SCROLL_PERSIST_KEY: &str = "settings_system.nav_scroll";

/// 设置主内容区滚动区的节点哈希基键（ADR-0062 / ADR-0151：当前策略为 `Ephemeral`，保留常量供兼容导出与路由哈希派生）。
pub const CONTENT_SCROLL_PERSIST_KEY: &str = "settings_system.content_scroll";

/// 全页搜索结果滚动区的节点哈希基键（ADR-0062 / ADR-0151：当前策略为 `Ephemeral`，保留常量供兼容导出与查询词哈希派生）。
pub const FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY: &str = "settings_system.search_results_scroll";

/// 全局全部重置二次确认模态弹窗标识。
pub const MODAL_ID_CONFIRM_RESET_ALL: &str = "settings.confirm_reset_all";

/// 按页/按域重置二次确认模态弹窗标识前缀（后接目标域 ID）。
pub const MODAL_ID_CONFIRM_RESET_DOMAIN_PREFIX: &str = "settings.confirm_reset_domain:";

/// 破坏性重置与清理目标二次确认模态弹窗标识。
pub const MODAL_ID_CONFIRM_RESET_TARGETS: &str = "settings.confirm_reset_targets";

/// MCP 管理员高危权限二次确认模态弹窗标识（G2 BG-03）。
pub const MODAL_ID_CONFIRM_MCP_ADMIN: &str = "settings.confirm_mcp_admin";

/// 已记忆弹窗决策「全部清除」二次确认模态弹窗标识（G2 BG-05）。
pub const MODAL_ID_CONFIRM_PROMPT_CLEAR_ALL: &str = "settings.confirm_prompt_clear_all";

/// 脏草稿 / 待提交队列离开守卫三钮模态弹窗标识（G2 BG-16）。
pub const MODAL_ID_LEAVE_GUARD: &str = "settings.leave_guard";

/// 更新下载取消确认模态弹窗标识（G2 BG-12）。
pub const MODAL_ID_CONFIRM_UPDATE_CANCEL: &str = "settings.confirm_update_cancel";

/// 快捷键 JSON 导入模态弹窗标识（G1 BG-02）。
pub const MODAL_ID_SHORTCUTS_IMPORT_JSON: &str = "settings.shortcuts_import_json";

/// 脏草稿 / 待提交队列离开守卫挂起目标上下文（G2 BG-16）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingNavigationGuard {
    /// 用户试图前往的目标模块标识。
    pub target_module: SettingsModuleId,
    /// 可选目标子页面标识。
    pub target_subpage: Option<String>,
    /// 离开前是否存在未保存的网络设置草稿。
    pub has_network_draft: bool,
    /// 离开前是否存在未提交的安装产物变更队列。
    pub has_install_pending: bool,
}

/// 统一搜索命中或跨表面跳转产出的导航意图。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsNavigationIntent {
    /// 位于主设置中心页内：自动切换模块/子页、展开父折叠卡并滚动定位高亮目标项。
    NavigateSettingsPage {
        /// 目标模块标识。
        module_id: SettingsModuleId,
        /// 可选子页面标识。
        subpage_id: Option<String>,
        /// 可选所属折叠卡/分节标识（用于自动展开父 `SettingsExpander`）。
        section_id: Option<String>,
        /// 目标设置项稳定 ID（用于滚动定位与短暂高亮）。
        item_id: String,
    },
    /// 位于外部独立弹窗或工具栏内：交由宿主拉起目标弹窗并高亮目标项。
    OpenExternalPopup {
        /// 外部弹窗表面唯一标识。
        surface_id: String,
        /// 目标设置项稳定 ID。
        item_id: String,
    },
}

/// `SoftRestart` 设置项变更后的三态提交栏状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SoftRestartBannerState {
    /// 当前无待软重启变更且无需提示。
    #[default]
    Hidden,
    /// 存在尚未生效的 `SoftRestart` 更改，展示完整操作栏（立即重启 / 稍后 / 撤销更改）。
    PendingChanges {
        /// 待重启生效的设置项数量。
        count: usize,
    },
    /// 用户已选择稍后重启，收敛为轻量提醒态并保留立即重启入口。
    RestartDeferred {
        /// 待重启生效的设置项数量。
        count: usize,
    },
    /// 软重启已确认应用完成，展示简洁已应用反馈态。
    Applied,
}

/// 默认展开的核心设置折叠卡标识列表。
pub const DEFAULT_EXPANDED_SECTIONS: [&str; 8] = [
    "appearance.theme",
    "appearance.accent",
    "appearance.corner_system",
    "background.mode",
    "background.personalize",
    "display.scale",
    "display.frame_pacing",
    "motion.effects",
];

/// 设置系统对外发射的强类型事件流。
///
/// 严格区分两类变体：
/// 1. **纯内存状态归约变体**：宿主可直接调用 [`apply_event`] 确定性更新 [`SettingsStore`] 与 [`SettingsViewState`]；
/// 2. **异步操作意图变体**：`apply_event` 中为空操作，由宿主或 Layer 2 更新/网络协调器异步承接。
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsEvent {
    /// 切换主题模式（跟随系统 / 浅色 / 深色 / 高对比度）。
    ThemeChanged(ThemePreference),
    /// 独立切换应用内部表面材质风格（Acrylic / Solid / Translucent / Flat，ADR-0085）。
    SurfaceStyleChanged(SurfaceStyle),
    /// 切换全局圆角曲率预设（Sharp / CssRound / XiaomiAlive / IosSquircle / Custom）。
    CornerPresetChanged(CornerPreset),
    /// 切换全局圆角半径缩放尺度（None / Compact / Standard / Generous）。
    CornerRadiusScaleChanged(CornerRadiusScale),
    /// 拖动连续曲率滑块调整自定义超椭圆指数（自动切换至 `CornerPreset::Custom` 并钳制到 `[1.0, 10.0]`）。
    CornerCustomNChanged(f32),
    /// 调节选中外框与焦点外框主宽度（逻辑像素，自动钳制到 `1.0..=4.0`，非有限值回退默认 `2.0`）。
    OutlinePrimaryWidthChanged(f32),
    /// 调节外框相对内层控件边界的外扩贴合间距（逻辑像素，自动钳制到 `0.0..=4.0`，非有限值回退默认 `0.0`）。
    OutlineOutsetGapChanged(f32),
    /// 切换焦点环视觉显示策略（`Auto` 仅键盘触发 / `Always` 始终显示，不隐藏选中外框）。
    FocusVisualPolicyChanged(FocusVisualPolicy),
    /// 切换强调色来源（系统 / 品牌预设 / 自定义十六进制色）。
    AccentModeChanged(AccentMode),
    /// 切换窗口后景材质偏好（Mica / Tabbed / Acrylic / None）。
    BackdropChanged(BackdropPreference),
    /// 拖动连续滑块调整窗口后景效果强度（自动规范化到 `0.0..=1.0`，非有限值回退 `1.0`）。
    BackdropStrengthChanged(f32),
    /// 切换内容页面背景渲染模式（跟随窗口 / 纯色）。
    PageBackgroundModeChanged(PageBackgroundMode),
    /// 切换是否在标题栏与窗口边框上显示强调色。
    ShowAccentOnTitleBarChanged(bool),
    /// 切换工作区标签宽度排布模式（自适应 `Adaptive` / 固定宽度 `Fixed`）。
    TabWidthModeChanged(TabWidthModePreference),
    /// 调整固定宽度模式下的目标标签宽度（逻辑像素，自动钳制到 `100.0..=280.0`，非有限值回退 `140.0`）。
    TabFixedWidthChanged(f32),
    /// 整体更新工作区标签宽度与尺寸约束配置（自动执行 `sanitize()` 规范化）。
    TabSizingChanged(TabSizingSettings),
    /// 更新窗口背景个性化配置。
    BackgroundChanged(BackgroundSettings),
    /// 请求宿主弹出系统文件对话框以选择背景图片（零阻塞 I/O 契约）。
    BrowsePictureRequested,
    /// 请求宿主弹出系统目录对话框以选择幻灯片图片目录（零阻塞 I/O 契约）。
    BrowseSlideshowFolderRequested,
    /// 请求切换到幻灯片下一张图片（由视图状态推进计数器并供宿主消费）。
    SlideshowNextRequested,
    /// 请求宿主弹出系统文件对话框以选择动态背景视频（零阻塞 I/O 契约）。
    BrowseVideoRequested,
    /// 变更应用 UI 缩放比例。
    UiScaleChanged(f32),
    /// 变更字体族与字号缩放配置。
    FontChanged(FontSettings),
    /// 变更帧率节拍、主动交互低延迟、呈现同步模式与后台失焦降帧配置（ADR-0136）。
    FramePacingChanged(FramePacingConfig),
    /// 变更当前显示语言的 BCP-47 标签。
    LocaleChanged(String),
    /// 变更日期与时间显示格式配置（四维正交设置整体归约）。
    DateTimeFormatChanged(DateTimeFormatSettings),
    /// 变更动效速度、减弱动态效果与平滑滚动配置。
    MotionChanged(MotionSettings),
    /// 变更全局加载占位防闪烁延迟策略配置（规范化钳制至 `0..=2000ms`）。
    LoadingFeedbackChanged(LoadingFeedbackSettings),

    // ── 更新模块：纯内存归约变体 ──
    /// 变更更新偏好配置（发布通道、自动检查开关、后台自动下载开关、退出时自动应用）。
    UpdateSettingsChanged {
        /// 目标发布通道。
        channel: UpdateChannel,
        /// 是否自动检查更新。
        auto_check: bool,
        /// 发现新版本后是否在后台静默自动下载更新包。
        auto_download: bool,
        /// 暂存就绪后是否在退出时自动交接更新。
        apply_on_exit: bool,
    },
    /// 切换变更日志折叠卡展开态。
    UpdateReleaseNotesToggled(bool),
    /// 切换手动下载引导折叠卡展开态。
    UpdateManualDownloadToggled(bool),
    /// 切换「从本地安装包更新」折叠卡展开态。
    UpdateLocalPackageToggled(bool),
    /// 更新本地离线安装包路径文本。
    UpdateLocalPackagePathChanged(String),
    /// 更新本地离线安装包可选 SHA-256 校验和文本。
    UpdateLocalPackageSha256Changed(String),

    // ── 更新模块：异步操作意图变体 ──
    /// 请求检查新版本更新。
    UpdateCheckRequested,
    /// 请求下载并暂存当前可用更新。
    UpdateDownloadRequested,
    /// 请求暂停当前下载任务（保留磁盘断点与上下文）。
    UpdatePauseRequested,
    /// 请求从磁盘断点恢复或重试下载任务。
    UpdateResumeRequested,
    /// 请求取消当前在途更新检查或下载任务。
    UpdateCancelRequested,
    /// 请求立即重启并交接外部更新器应用已暂存更新。
    UpdateRestartNowRequested,
    /// 请求将指定手动下载链接复制到系统剪贴板。
    UpdateCopyDownloadLinkRequested(String),
    /// 请求使用系统默认浏览器打开指定手动下载链接。
    UpdateOpenDownloadLinkRequested(String),
    /// 请求宿主异步弹出系统文件选择框以选择本地离线安装包（零阻塞 I/O 契约）。
    UpdateBrowseLocalPackageRequested,
    /// 请求宿主在后台线程校验并暂存指定本地离线安装包（零阻塞 I/O 契约）。
    UpdateInstallLocalPackageRequested {
        /// 本地归档包路径（`.zip` / `.tar.gz` / `.tgz`）。
        path: String,
        /// 可选参考 SHA-256 校验和（空字符串归一化为 `None`）。
        expected_sha256: Option<String>,
    },

    // ── 网络模块：纯内存归约变体 ──
    /// 切换网络档案来源模式（共享档案 / 本应用独立覆盖）。
    NetworkProfileModeChanged(NetworkProfileMode),
    /// 更新网络设置表单草稿（进入脏状态，等待用户保存生效）。
    NetworkSettingsDraftChanged(NetworkSettingsState),
    /// 调整 URL 镜像重写规则优先级顺序。
    MirrorRuleReordered {
        /// 原索引。
        from: usize,
        /// 目标索引。
        to: usize,
    },
    /// 按最近一次测速延迟升序自动重排镜像规则。
    MirrorRulesSortedByLatency,

    // ── 网络模块：异步操作意图变体 ──
    /// 请求保存当前网络配置草稿并热重载生效。
    NetworkSaveRequested,
    /// 请求放弃未保存的网络草稿并回退至已持久化快照。
    NetworkDiscardDraftRequested,
    /// 请求重新探测操作系统代理配置。
    NetworkDetectSystemProxyRequested,
    /// 请求使用当前配置快照执行网络连通性自检。
    NetworkTestConnectivityRequested,
    /// 请求手动探针测速全部已启用镜像规则。
    NetworkProbeMirrorsRequested,
    /// 请求手动探针测速指定 ID 的单条镜像规则。
    NetworkProbeSingleMirrorRequested(String),
    /// 请求导入外部网络档案（`.toml` / `.json`）。
    NetworkImportProfileRequested,
    /// 请求导出当前网络档案（默认剥离代理密码）。
    NetworkExportProfileRequested,
    /// 请求从用户自填 URL 导入镜像规则集。
    NetworkImportRulesFromUrlRequested(String),
    /// 请求恢复内置公开 HTTPS GitHub 镜像预设。
    NetworkRestoreBuiltinMirrorsRequested,

    // ── 提示与行为模块：纯内存归约变体 ──
    /// 记住或修改单条弹窗决策（`NeverSuppress` 写入将被存储层静默拒绝）。
    PromptDecisionChanged {
        /// 目标弹窗决策键。
        prompt_id: String,
        /// 目标合法动作标识。
        action_id: String,
        /// 生效的抑制作用域（`Persistent` 或 `SessionOnly`）。
        scope: PromptSuppressionScope,
    },
    /// 移除单条已记忆弹窗决策（恢复为“每次询问”或清除未注册残留旧键）。
    PromptDecisionForgotten(String),
    /// 清空通用列表中可见的已记忆弹窗决策（所见即所清：仅包含 `GenericList` 与未注册残留旧键，不含 `DedicatedControl`）。
    PromptDecisionsCleared {
        /// 待清除的通用列表决策键集合。
        prompt_ids: Vec<String>,
    },
    /// 更新主窗口关闭行为单一真相源（`None` 表示每次询问，`Some("minimize_to_tray" | "exit")` 表示记住动作）。
    WindowCloseBehaviorChanged(Option<String>),
    /// 切换 UI 调试工具（DevTools）启用策略。
    DevToolsPolicyChanged(DevToolsPolicy),

    // ── 提示与行为模块：运行时操作意图变体 ──
    /// 请求立即打开或切换 UI 调试工具面板（对应「打开 (F12)」按钮）。
    DevToolsOpenRequested,

    // ── 安装产物模块：纯内存草稿与异步维护意图变体 ──
    /// 请求后台重新探测安装产物状态（`artifacts query --json`）。
    InstallArtifactRefresh,
    /// 请求启用或禁用指定安装产物（`PerUser` 立即异步应用；Windows `PerMachine` 暂存草稿）。
    InstallArtifactSetEnabled {
        /// 目标产物稳定唯一标识。
        id: String,
        /// 目标启用态（`true` 启用，`false` 禁用）。
        enabled: bool,
    },
    /// 请求修复缺失或漂移的安装产物（`PerUser` 立即异步修复；Windows `PerMachine` 暂存草稿）。
    InstallArtifactRepair {
        /// 目标产物稳定唯一标识。
        id: String,
    },
    /// 请求以单次管理员提权（UAC）批量提交暂存的安装产物变更计划。
    InstallArtifactApplyBatch {
        /// 待执行的有序产物变更操作列表。
        operations: Vec<InstallArtifactOperation>,
    },
    /// 放弃全部尚未提交的安装产物暂存草稿变更（纯内存归约）。
    InstallArtifactDiscardPending,

    /// 导航切换至指定模块与可选子页面。
    ModuleNavigated {
        /// 目标模块标识。
        module_id: SettingsModuleId,
        /// 可选目标子页面标识。
        subpage_id: Option<String>,
    },
    /// 请求重置设置（`None` 重置全部内置模块，`Some(m)` 仅重置单个模块）。
    ResetRequested(Option<BuiltinSettingsModule>),

    // ── 声明式 Schema 表单、统一导航意图、三档重置与反馈闭环变体 ──
    /// 声明式表单控件发生值变更（经 `SettingsStore::set_value` 校验钳制并递增 `revision`）。
    DeclarativeValueChanged {
        /// 目标设置项点分键名。
        key: String,
        /// 新值（JSON 值表示）。
        value: Value,
    },
    /// 请求对单个声明式设置项执行单项重置（经 `ResetLevel::Item` 恢复默认值）。
    DeclarativeItemResetRequested(String),
    /// 声明式交互型设置项动作触发（如快捷键录制器或宿主自定义控件动作）。
    DeclarativeActionTriggered {
        /// 目标设置项点分键名。
        key: String,
    },
    /// 统一导航意图（覆盖页内定位与外部弹窗表面 `OpenExternalPopup`）。
    NavigationIntent(SettingsNavigationIntent),
    /// 请求打开指定域/页面的二次确认重置弹窗。
    ResetDomainRequested(String),
    /// 请求打开全局全部重置的二次确认弹窗。
    ResetAllRequested,
    /// 已在二次确认弹窗中确认重置指定域（经 `ResetLevel::Domain` 执行）。
    ResetDomainConfirmed(String),
    /// 已在二次确认弹窗中确认全局全部重置（经 `ResetLevel::All` 执行）。
    ResetAllConfirmed,
    /// 请求脱敏导出当前设置快照（异步意图，交由 Layer 2 或宿主落盘/剪贴板）。
    ExportSettingsRequested,
    /// 请求导入外部设置快照（异步意图，交由 Layer 2 或宿主选文件并调用 `import_redacted`）。
    ImportSettingsRequested,
    /// 请求立即软重启以应用挂起的 `SoftRestart` 更改（异步意图，交由宿主执行）。
    SoftRestartRequested,
    /// 用户选择稍后重启（三态提交栏收敛至 `RestartDeferred` 态）。
    SoftRestartDeferred,
    /// 请求撤销所有挂起的 `SoftRestart` 更改并精确恢复至启动基线值（纯内存归约）。
    SoftRestartRevertRequested,
    /// 标记挂起的 `SoftRestart` 更改已应用生效（清空挂起集并切换至 `Applied` 态）。
    SoftRestartApplied,
    /// 切换 `SoftRestart` 提示条多项变更详情列表的展开/收起状态（纯内存归约）。
    SoftRestartDetailsToggled,
    /// 切换纯色背景自定义拾色面板的展开/收起状态（纯内存归约）。
    BackgroundSolidPickerToggled,
    /// 切换实时动效自定义主色拾色面板的展开/收起状态（纯内存归约）。
    BackgroundLiveMotionPickerToggled,
    /// 用户已在首次未知字段告警弹窗中确认“保留并继续”（置位不再重复弹出）。
    UnknownFieldsAcknowledged,
    /// 用户取消或关闭当前设置确认弹窗。
    ModalClosed,
    /// 工作区与标签页配置变更。
    WorkspaceChanged(WorkspaceSection),
    /// 输入与搜索配置变更（滚轮倍率、防抖、冷却、右键菜单与拼音/双拼检索）。
    InputAndSearchChanged(InputAndSearchSection),
    /// 存储与缓存常规配置变更（缓存目录、容量上限与自动清理）。
    StorageChanged(StorageSection),
    /// 请求切换数据根目录模式（触发迁移冲突二次确认弹窗）。
    StorageDataRootSwitchRequested {
        /// 目标数据根模式。
        mode: DataRootMode,
        /// 自定义数据根路径（仅 `Custom` 模式有效）。
        custom_path: String,
        /// 目标目录已有文件条目数量估算（用于弹窗文案）。
        existing_entries: u32,
    },
    /// 用户已在二次确认弹窗中确认存储数据根迁移策略。
    StorageMigrationConfirmed(StorageMigrationStrategy),
    /// 切换快捷键预设方案。
    ShortcutsPresetSelected(String),
    /// 切换快捷键作用域筛选（`None` 表示全部）。
    ShortcutsScopeFilterChanged(Option<String>),
    /// 切换仅显示冲突快捷键筛选。
    ShortcutsConflictsOnlyToggled(bool),
    /// 快捷键页内关键词/拼音搜索词变更。
    ShortcutsSearchQueryChanged(String),
    /// 开始录制指定命令的新键位组合。
    ShortcutsRecordStarted(String),
    /// 取消当前快捷键录制态。
    ShortcutsRecordCancelled,
    /// 提交为指定命令录制的新键位组合（存在同域冲突且开启确认时进入冲突确认弹窗）。
    ShortcutsBindingSubmitted {
        /// 目标命令标识。
        command_id: String,
        /// 新键位组合文本。
        chord: String,
    },
    /// 用户已在二次确认弹窗中确认覆盖冲突快捷键。
    ShortcutsConflictOverrideConfirmed,
    /// 请求弹出恢复默认快捷键二次确认弹窗。
    ShortcutsResetDefaultRequested,
    /// 用户已在二次确认弹窗中确认恢复全部默认快捷键。
    ShortcutsResetDefaultConfirmed,
    /// 请求从 JSON 文本导入快捷键配置。
    ShortcutsImportJsonRequested(String),
    /// 请求导出 Markdown 快捷键速查表。
    ShortcutsExportMarkdownRequested,
    /// 诊断与性能配置变更。
    DiagnosticsChanged(DiagnosticsSection),
    /// 请求打开运行日志目录（由 `DiagnosticsBridge` 执行）。
    DiagnosticsOpenLogDirRequested,
    /// 请求打开应用内 DevTools 控制台（由 `DiagnosticsBridge` 执行）。
    DiagnosticsOpenDevToolsRequested,
    /// 请求导出离线脱敏诊断包（由 `DiagnosticsBridge` 执行）。
    DiagnosticsExportBundleRequested,
    /// MCP 常规配置变更（安全字段及关闭高危能力）。
    McpChanged(McpSection),
    /// 请求开启 MCP 高危 UI 操控能力（触发二次确认弹窗）。
    McpEnableUiControlRequested,
    /// 用户已在二次确认弹窗中确认开启 MCP 高危 UI 操控能力。
    McpEnableUiControlConfirmed,
    /// 请求开启 MCP 跨设备远程 HTTP 暴露（触发二次确认弹窗）。
    McpEnableRemoteExposureRequested,
    /// 用户已在二次确认弹窗中确认开启 MCP 跨设备远程 HTTP 暴露。
    McpEnableRemoteExposureConfirmed,
    /// 请求轮换 MCP Bearer Token（由 `McpSettingsBridge` 执行）。
    McpRotateTokenRequested,
    /// 系统集成与权限常规配置变更（开机自启、托盘与隐私开关）。
    SystemAndPermissionsChanged(SystemAndPermissionsSection),
    /// 请求重新打开首启欢迎页（由 `SystemIntegrationBridge` 执行）。
    SystemReopenWelcomeRequested,
    /// 授权或撤销指定通用应用能力权限。
    SystemPermissionToggled {
        /// 目标权限标识。
        permission_id: String,
        /// 目标授权状态。
        granted: bool,
    },
    /// 切换 `Storage` 页「重置与清理」区块中单个目标的勾选状态。
    ResetTargetSelectionToggled {
        /// 目标 ID。
        target_id: String,
        /// 是否勾选。
        selected: bool,
    },
    /// 请求执行统一重置预设（`Safe` / `SoftReset` / `HardReset`）。
    ///
    /// 若预设展开结果包含 `DestructiveData` 或 `requires_irreversible_ack` 目标，
    /// 归约器将自动拉起二次确认弹窗并等待用户显式确认。
    ResetPresetRequested(ResetPreset),
    /// 请求执行一组显式勾选的重置/清理目标 ID。
    ///
    /// 若包含 `DestructiveData` 或 `requires_irreversible_ack` 目标，
    /// 归约器将自动拉起二次确认弹窗并等待用户显式确认。
    ResetTargetsRequested(Vec<String>),
    /// 切换破坏性确认弹窗中「我已知晓此操作不可恢复」勾选框状态。
    ResetIrreversibleAckToggled(bool),
    /// 用户在破坏性确认弹窗中确认执行目标集合。
    ResetTargetsConfirmed(Vec<String>),
    /// 宿主通过 `ResetBridge` 完成执行后回传结果报告与可选冷清理计划。
    ResetTargetsExecuted {
        /// 各目标执行结果汇总报告。
        report: ResetExecutionReport,
        /// 若包含 `OnRestartCold` 目标，则返回待交接的重启冷清理计划。
        pending_plan: Option<PendingResetPlan>,
    },
    /// 按索引移除单条最近使用强调色（G1 BG-06）。
    RecentAccentColorRemoved {
        /// 目标索引。
        index: usize,
    },
    /// 清空全部最近使用强调色（G1 BG-06）。
    RecentAccentColorsCleared,
    /// 从撤销快照恢复最近使用强调色列表（G1 BG-06）。
    RecentAccentColorsRestored(Vec<u32>),
    /// 按索引移除单条最近使用背景图片（G1 BG-07）。
    RecentPictureRemoved {
        /// 目标索引。
        index: usize,
    },
    /// 清空全部最近使用背景图片（G1 BG-07）。
    RecentPicturesCleared,
    /// 从撤销快照恢复最近使用背景图片列表（G1 BG-07）。
    RecentPicturesRestored(Vec<String>),
    /// 解绑单个命令的指定快捷键组合（G1 BG-03）。
    ShortcutsBindingRemoved {
        /// 目标命令标识。
        command_id: String,
        /// 待解绑的键位组合文本。
        chord: String,
    },
    /// 将单个命令的快捷键恢复为默认绑定（G1 BG-03）。
    ShortcutsCommandResetDefault(String),
    /// 打开快捷键 JSON 导入弹窗（G1 BG-02）。
    ShortcutsImportModalOpened,
    /// 更新快捷键 JSON 导入弹窗中的输入缓冲文本（G1 BG-02）。
    ShortcutsImportJsonDraftChanged(String),
    /// 未知字段告警弹窗被「取消 / Esc」关闭（仅本会话延后提示，不写入永久抑制，G2 BG-04）。
    UnknownFieldsDismissed,
    /// 请求打开已记忆弹窗决策「全部清除」破坏性二次确认弹窗（G2 BG-05）。
    PromptClearAllRequested {
        /// 待清除的通用列表决策键集合。
        prompt_ids: Vec<String>,
    },
    /// 用户已在二次确认弹窗中确认清空已记忆弹窗决策（G2 BG-05）。
    PromptClearAllConfirmed,
    /// 撤销最近一次「全部清除」已记忆弹窗决策操作（G2 BG-05）。
    PromptClearAllUndoRequested,
    /// 请求开启 MCP 管理员高危权限（触发二次确认弹窗，G2 BG-03）。
    McpEnableAdminRequested,
    /// 用户已在二次确认弹窗中确认开启 MCP 管理员高危权限（G2 BG-03）。
    McpEnableAdminConfirmed,
    /// 请求打开更新下载取消确认弹窗（含断点续传提示，G2 BG-12）。
    UpdateCancelConfirmRequested,
    /// 用户已在更新下载取消确认弹窗中确认取消下载（G2 BG-12）。
    UpdateCancelConfirmed,
    /// 在脏草稿离开守卫弹窗中选择「留在当前页」（G2 BG-16）。
    NavigationGuardStay,
    /// 在脏草稿离开守卫弹窗中选择「放弃并离开」（G2 BG-16）。
    NavigationGuardDiscardAndLeave,
    /// 在脏草稿离开守卫弹窗中选择「保存并离开」（G2 BG-16）。
    NavigationGuardSaveAndLeave,
    /// 用户在存储数据根迁移弹窗中切换迁移策略单选选项（G2 BG-02）。
    StorageMigrationStrategySelected(StorageMigrationStrategy),
}

/// 基于模块 ID 与子页面栈计算确定性路由哈希，驱动内置页面转场状态机。
fn compute_settings_route_id(module_id: &SettingsModuleId, subpage_stack: &[String]) -> u64 {
    let mut hash = const_fnv1a_hash("settings_route", 0, 0);
    for b in module_id.id_str().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    for seg in subpage_stack {
        hash ^= 0xFF;
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        for b in seg.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    hash
}

/// 设置页面交互与视图瞬态状态（纯内存 UI 瞬态 + 运行期投影状态，绝不作为配置真相源）。
#[derive(Clone, Debug)]
pub struct SettingsViewState {
    /// 当前激活的设置模块。
    pub active_module: SettingsModuleId,
    /// 当前模块下的面包屑钻入子页面栈（栈顶为当前子页面）。
    pub subpage_stack: Vec<String>,
    /// 与 `subpage_stack` 同步维护的来源钻入卡焦点键栈（返回父页时自动恢复焦点）。
    pub subpage_return_focus_stack: Vec<Option<u64>>,
    /// 二级钻入子页返回父页后待恢复焦点的来源钻入卡节点键。
    pub pending_subpage_return_focus_key: Option<u64>,
    /// 全局搜索框当前输入文本。
    pub search_query: String,
    /// 搜索联想结果浮层是否展开。
    pub search_dropdown_open: bool,
    /// 搜索下拉浮层当前键盘高亮行索引（`ArrowDown` / `ArrowUp` 切换，`Enter` 激活）。
    pub search_highlighted_index: Option<usize>,
    /// 搜索跳转后的高亮定位目标设置项 ID。
    pub highlighted_item_id: Option<String>,
    /// 待消费的页内滚动定位目标设置项 ID（scroll-into-view 请求）。
    pub pending_scroll_target: Option<String>,
    /// 待消费的自动展开父折叠卡（`SettingsExpander`）分节标识。
    pub pending_expand_section: Option<String>,
    /// 搜索/深链跳转触发的轻量聚焦脉冲高亮状态（无全屏遮罩、自动消退）。
    pub focus_pulse: FocusPulseState,
    /// 待消费的统一导航意图（例如 `OpenExternalPopup` 供宿主专用输出通道轮询）。
    pub pending_navigation_intent: Option<SettingsNavigationIntent>,
    /// `SoftRestart` 三态提交栏是否已由用户选择“稍后重启”。
    pub soft_restart_deferred: bool,
    /// `SoftRestart` 三态提交栏是否刚完成软重启应用反馈。
    pub soft_restart_applied: bool,
    /// `Applied` 绿色回执栏的可选自定义摘要文本（为空时回退至五语种标准文案）。
    pub soft_restart_applied_summary: Option<String>,
    /// `SoftRestart` 提示条多项变更明细列表是否处于展开状态。
    pub soft_restart_details_expanded: bool,
    /// 未知字段首次告警弹窗是否已在本视图会话中被用户确认。
    pub unknown_fields_acknowledged: bool,
    /// 当前打开的设置中心模态弹窗标识（如确认弹窗、未知字段告警弹窗）。
    pub active_modal: Option<String>,
    /// 最近一次同步到控件状态的 [`SettingsStore::revision`] 版本号。
    pub last_synced_store_revision: Option<u64>,
    /// 当前处于展开状态的折叠分组卡片标识集合。
    pub expanded_sections: BTreeSet<String>,
    /// 自定义强调色十六进制输入框缓冲文本。
    pub hex_input: String,
    /// 自定义背景纯色十六进制输入框缓冲文本。
    pub bg_hex_input: String,
    /// 实时动效自定义主色十六进制输入框缓冲文本。
    pub bg_lm_hex_input: String,
    /// 纯色背景拾色面板是否处于展开状态。
    pub bg_solid_picker_open: bool,
    /// 实时动效自定义主色拾色面板是否处于展开状态。
    pub bg_lm_picker_open: bool,
    /// 跟随桌面壁纸只读解析缓存（`None` 未查询、`Some(None)` 未检测到、`Some(Some(path))` 已解析路径）。
    pub resolved_desktop_wallpaper_path: Option<Option<String>>,
    /// 实时动效画面密度滑块的最新瞬态值缓冲（`0.4..=3.0`）。
    pub bg_lm_density_input: f32,
    /// 实时动效速率滑块的最新瞬态值缓冲（`0.25..=2.5`）。
    pub bg_lm_speed_input: f32,
    /// 上层背景内容不透明度滑块的最新瞬态值缓冲（`0.0..=1.0`）。
    pub bg_opacity_input: f32,
    /// 自定义媒体背景模糊强度滑块的最新瞬态值缓冲（`0.0..=1.0`）。
    pub bg_blur_input: f32,
    /// 前景可读性薄纱强度滑块的最新瞬态值缓冲（`0.0..=1.0`）。
    pub bg_scrim_input: f32,
    /// 手动代理主机输入框缓冲文本。
    pub proxy_host_input: String,
    /// 手动代理端口输入框缓冲文本。
    pub proxy_port_input: String,
    /// 代理绕过列表输入框缓冲文本（逗号分隔）。
    pub proxy_bypass_input: String,
    /// 本地离线安装包路径输入框缓冲文本。
    pub local_package_path_input: String,
    /// 本地离线安装包可选 SHA-256 输入框缓冲文本。
    pub local_package_sha256_input: String,
    /// 自定义单图背景路径输入框缓冲文本。
    pub background_picture_path_input: String,
    /// 自定义幻灯片背景文件夹路径输入框缓冲文本。
    pub background_slideshow_folder_input: String,
    /// 自定义动态视频背景路径输入框缓冲文本。
    pub background_video_path_input: String,
    /// 左侧模块导航列表滚动区（显式声明 ADR-0062 持久化键）。
    pub nav_scroll: ScrollableArea,
    /// 右侧设置内容面板滚动区（显式声明 ADR-0062 `Ephemeral`，渲染时按路由派生独立节点 ID）。
    pub content_scroll: ScrollableArea,
    /// 全页搜索结果面板滚动区（显式声明 ADR-0062 `Ephemeral`，渲染时按查询词派生独立节点 ID）。
    pub search_results_scroll: ScrollableArea,
    /// 历史页面转场状态机字段（内容区转场由 `content_transition_host` 统一自动托管）。
    pub page_transition: PageTransitionState,
    /// 标记已请求清空搜索框文本，待下一帧 `sync_text_inputs` 同步回写 `WidgetStateStore`。
    pub(crate) search_clear_pending: bool,
    /// 窄窗口折叠导航抽屉当前是否展开。
    pub nav_drawer_open: bool,
    /// 圆角系统自定义超椭圆曲率滑块的最新瞬态值缓冲。
    pub corner_custom_n_input: f32,
    /// 外框主宽度滑块的最新瞬态值缓冲。
    pub outline_primary_width_input: f32,
    /// 外扩贴合间距滑块的最新瞬态值缓冲。
    pub outline_outset_gap_input: f32,
    /// 外框主宽度「自定义」下拉模式的非持久化粘性标志（选中自定义后即使数值等于预设或拖过预设也不收起）。
    pub outline_primary_width_custom_active: bool,
    /// 外扩贴合间距「自定义」下拉模式的非持久化粘性标志（选中自定义后即使数值等于预设或拖过预设也不收起）。
    pub outline_outset_gap_custom_active: bool,
    /// 窗口后景效果强度滑块的最新瞬态值缓冲。
    pub backdrop_strength_input: f32,
    /// 全局加载占位延迟滑块的最新瞬态值缓冲（毫秒，`0..=1000`）。
    pub loading_delay_ms_input: u32,
    /// 固定标签宽度滑块的最新瞬态值缓冲（逻辑像素，`100.0..=280.0`）。
    pub tab_fixed_width_input: f32,
    /// URL 镜像重写规则列表的正交可重排控制器（ADR-0122）。
    pub mirror_reorder: ReorderableListController,
    /// 各镜像规则匹配域名输入框的原始文本缓冲（按 `rule.id` 索引，避免输入逗号时被提前标准化覆盖）。
    pub mirror_hosts_inputs: BTreeMap<String, String>,
    /// 最近一次删除的镜像规则快照（原始索引 + 规则本体），用于单步撤销恢复。
    pub last_deleted_mirror_rule: Option<(usize, MirrorRuleView)>,
    /// 新建镜像规则后待下一帧自动聚焦的目标输入框节点键。
    pub pending_mirror_focus_key: Option<u64>,
    /// 保存拦截或表单校验失败时的最近一次错误摘要（纯内存瞬态）。
    pub network_save_error: Option<String>,
    /// 设置侧边栏与镜像规则列表的瞬态排序交互状态（拖拽预览、右键菜单、内联重命名）。
    pub sidebar_reorder: SettingsSidebarReorderState,
    /// 上次切页进入「安装」模块触发自动防抖刷新的单调毫秒时间戳（纯内存）。
    pub last_install_artifacts_refresh_ms: Option<u64>,
    /// 记录上一轮轮询时活跃模块是否包含「安装」模块（用于识别进页边沿）。
    pub(crate) was_on_installation_module: bool,
    /// 用户主动触发「下一张幻灯片」的递增序号（纯内存，供宿主检测并推进当前图片）。
    pub slideshow_advance_count: u64,
    /// 网络模块运行期探测、测速与未保存编辑草稿（持久化配置真相源位于 [`SettingsStore`]）。
    pub network_draft: NetworkSettingsState,
    /// 应用更新模块运行期进度、版本信息、变更日志与离线包输入态（持久化通道/开关位于 [`SettingsStore`]）。
    pub updates_runtime: UpdateSettingsState,
    /// 安装产物管理纯内存运行态（由运行期安装目录探测填充，零磁盘 I/O 且不序列化落盘）。
    pub install_artifacts: InstallArtifactsState,
    /// 会话级（`SessionOnly`）弹窗抑制决策（持久化决策位于 [`SettingsStore`]）。
    pub session_prompt_decisions: PromptDecisionStore,
    /// 快捷键条件模块纯内存运行态（未激活时侧栏与搜索隐藏）。
    pub shortcuts_runtime: ShortcutsRuntimeState,
    /// 诊断与性能条件模块纯内存运行态（未激活时侧栏与搜索隐藏）。
    pub diagnostics_runtime: DiagnosticsRuntimeState,
    /// MCP 服务条件模块纯内存运行态（未激活时侧栏与搜索隐藏）。
    pub mcp_runtime: McpRuntimeState,
    /// 系统集成与权限条件模块纯内存运行态（未激活时侧栏与搜索隐藏）。
    pub system_integration_runtime: SystemIntegrationRuntimeState,
    /// 统一重置与清理纯内存运行态（默认预注册框架内置目标）。
    pub reset_runtime: ResetRuntimeState,
    /// 待确认的存储数据根迁移冲突上下文。
    pub pending_storage_migration: Option<StorageMigrationConflict>,
    /// 存储缓存目录输入框缓冲文本。
    pub storage_cache_dir_input: String,
    /// 存储自定义数据根路径输入框缓冲文本。
    pub storage_custom_root_input: String,
    /// 快捷键页内搜索输入框缓冲文本。
    pub shortcuts_search_input: String,
    /// 显示与排版模块的系统字体搜索过滤输入框缓冲文本。
    pub font_search_input: String,
    /// MCP 监听地址输入框缓冲文本。
    pub mcp_bind_host_input: String,
    /// MCP 监听端口输入框缓冲文本。
    pub mcp_port_input: String,
    /// MCP 允许的 Host 白名单输入框缓冲文本（逗号分隔）。
    pub mcp_allowed_hosts_input: String,
    /// MCP 允许的 Origin 白名单输入框缓冲文本（逗号分隔）。
    pub mcp_allowed_origins_input: String,
    /// 删除镜像规则的多槽 LIFO 撤销栈（G2 BG-13a；栈顶镜像同步至 `last_deleted_mirror_rule`）。
    pub deleted_mirror_rules_stack: Vec<(usize, MirrorRuleView)>,
    /// 最近一次删除/清空前的最近使用强调色快照（G1 BG-06 撤销缓冲）。
    pub last_deleted_recent_accent_colors: Option<Vec<u32>>,
    /// 最近一次删除/清空前的最近使用背景图片快照（G1 BG-07 撤销缓冲）。
    pub last_deleted_recent_pictures: Option<Vec<String>>,
    /// 最近一次「全部清除」已记忆弹窗决策的撤销快照（G2 BG-05）。
    pub last_cleared_prompt_decisions: Vec<(String, String, PromptSuppressionScope)>,
    /// 待二次确认清除的通用弹窗决策 ID 列表（G2 BG-05）。
    pub pending_prompt_clear_ids: Vec<String>,
    /// 脏草稿 / 待提交队列离开守卫挂起上下文（G2 BG-16）。
    pub pending_navigation_guard: Option<PendingNavigationGuard>,
    /// 存储数据根迁移弹窗当前选中的策略（G2 BG-02）。
    pub selected_storage_migration_strategy: StorageMigrationStrategy,
    /// 最近一次确认执行的存储数据根迁移策略（G2 BG-02，供宿主消费）。
    pub last_storage_migration_strategy: Option<StorageMigrationStrategy>,
    /// 快捷键 JSON 导入弹窗中的输入缓冲文本（G1 BG-02）。
    pub shortcuts_import_json_input: String,
    /// 快捷键 JSON 导入弹窗中的行内解析错误摘要（G1 BG-02）。
    pub shortcuts_import_error: Option<String>,
    /// 最近使用自定义强调色色块右键菜单的实时状态（纯内存 UI 瞬态）。
    pub accent_recent_context_menu: ContextMenuState,
    /// 打开最近使用强调色右键菜单时锁定的目标 `(index, rgb)`（防止菜单打开期间列表变动删错色块）。
    pub accent_recent_context_target: Option<(usize, u32)>,
    /// 最近使用背景图片缩略图卡片右键菜单的实时状态（纯内存 UI 瞬态）。
    pub bg_recent_picture_context_menu: ContextMenuState,
    /// 打开最近使用背景图片右键菜单时锁定的目标 `(index, path)`（防止菜单打开期间列表变动删错图片）。
    pub bg_recent_picture_context_target: Option<(usize, String)>,
    /// 最近使用背景图片的异步缩略图缓存（仅内存缓存，绝不阻塞 UI 线程）。
    pub recent_picture_thumbnails: crate::recent_picture_thumbs::RecentPictureThumbnailCache,
}

impl Default for SettingsViewState {
    fn default() -> Self {
        let expanded_sections = DEFAULT_EXPANDED_SECTIONS
            .into_iter()
            .map(str::to_owned)
            .collect();
        let nav_scroll = ScrollableArea::vertical(
            const_fnv1a_hash(NAV_SCROLL_PERSIST_KEY, 0, 0),
            Rect::ZERO,
            0.0,
            ScrollPersistence::Persist(PersistKey::new(NAV_SCROLL_PERSIST_KEY)),
        );
        let content_scroll = ScrollableArea::vertical(
            const_fnv1a_hash(CONTENT_SCROLL_PERSIST_KEY, 0, 0),
            Rect::ZERO,
            0.0,
            ScrollPersistence::Ephemeral,
        );
        let search_results_scroll = ScrollableArea::vertical(
            const_fnv1a_hash(FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY, 0, 0),
            Rect::ZERO,
            0.0,
            ScrollPersistence::Ephemeral,
        );
        let initial_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
        let initial_route_id = compute_settings_route_id(&initial_module, &[]);
        let page_transition =
            PageTransitionState::new(initial_route_id).with_mode(TransitionMode::SingleEnter);
        Self {
            active_module: initial_module,
            subpage_stack: Vec::new(),
            subpage_return_focus_stack: Vec::new(),
            pending_subpage_return_focus_key: None,
            search_query: String::new(),
            search_dropdown_open: false,
            search_highlighted_index: None,
            highlighted_item_id: None,
            pending_scroll_target: None,
            pending_expand_section: None,
            focus_pulse: FocusPulseState::new(),
            pending_navigation_intent: None,
            soft_restart_deferred: false,
            soft_restart_applied: false,
            soft_restart_applied_summary: None,
            soft_restart_details_expanded: false,
            unknown_fields_acknowledged: false,
            active_modal: None,
            last_synced_store_revision: None,
            expanded_sections,
            hex_input: String::new(),
            bg_hex_input: String::new(),
            bg_lm_hex_input: String::new(),
            bg_solid_picker_open: false,
            bg_lm_picker_open: false,
            resolved_desktop_wallpaper_path: None,
            bg_lm_density_input: unbound_theme::DEFAULT_LIVE_MOTION_DENSITY,
            bg_lm_speed_input: 1.0,
            bg_opacity_input: 1.0,
            bg_blur_input: 0.0,
            bg_scrim_input: 0.55,
            proxy_host_input: String::new(),
            proxy_port_input: String::new(),
            proxy_bypass_input: String::new(),
            local_package_path_input: String::new(),
            local_package_sha256_input: String::new(),
            background_picture_path_input: String::new(),
            background_slideshow_folder_input: String::new(),
            background_video_path_input: String::new(),
            nav_scroll,
            content_scroll,
            search_results_scroll,
            page_transition,
            search_clear_pending: false,
            nav_drawer_open: false,
            corner_custom_n_input: CORNER_N_ROUND,
            outline_primary_width_input: DEFAULT_OUTLINE_PRIMARY_WIDTH,
            outline_outset_gap_input: DEFAULT_OUTLINE_OUTSET_GAP,
            outline_primary_width_custom_active: false,
            outline_outset_gap_custom_active: false,
            backdrop_strength_input: DEFAULT_BACKDROP_STRENGTH,
            loading_delay_ms_input: DEFAULT_LOADING_FEEDBACK_DELAY_MS,
            tab_fixed_width_input: DEFAULT_TAB_FIXED_WIDTH,
            mirror_reorder: ReorderableListController::new(),
            mirror_hosts_inputs: BTreeMap::new(),
            last_deleted_mirror_rule: None,
            pending_mirror_focus_key: None,
            network_save_error: None,
            sidebar_reorder: SettingsSidebarReorderState::default(),
            last_install_artifacts_refresh_ms: None,
            was_on_installation_module: false,
            slideshow_advance_count: 0,
            network_draft: NetworkSettingsState::default(),
            updates_runtime: UpdateSettingsState::default(),
            install_artifacts: InstallArtifactsState::default(),
            session_prompt_decisions: PromptDecisionStore::default(),
            shortcuts_runtime: ShortcutsRuntimeState::default(),
            diagnostics_runtime: DiagnosticsRuntimeState::default(),
            mcp_runtime: McpRuntimeState::default(),
            system_integration_runtime: SystemIntegrationRuntimeState::default(),
            reset_runtime: ResetRuntimeState::default(),
            pending_storage_migration: None,
            storage_cache_dir_input: String::new(),
            storage_custom_root_input: String::new(),
            shortcuts_search_input: String::new(),
            font_search_input: String::new(),
            mcp_bind_host_input: String::new(),
            mcp_port_input: String::new(),
            mcp_allowed_hosts_input: String::new(),
            mcp_allowed_origins_input: String::new(),
            deleted_mirror_rules_stack: Vec::new(),
            last_deleted_recent_accent_colors: None,
            last_deleted_recent_pictures: None,
            last_cleared_prompt_decisions: Vec::new(),
            pending_prompt_clear_ids: Vec::new(),
            pending_navigation_guard: None,
            selected_storage_migration_strategy: StorageMigrationStrategy::MigrateCurrent,
            last_storage_migration_strategy: None,
            shortcuts_import_json_input: String::new(),
            shortcuts_import_error: None,
            accent_recent_context_menu: ContextMenuState::new(),
            accent_recent_context_target: None,
            bg_recent_picture_context_menu: ContextMenuState::new(),
            bg_recent_picture_context_target: None,
            recent_picture_thumbnails:
                crate::recent_picture_thumbs::RecentPictureThumbnailCache::new(),
        }
    }
}

impl PartialEq for SettingsViewState {
    fn eq(&self, other: &Self) -> bool {
        self.active_module == other.active_module
            && self.subpage_stack == other.subpage_stack
            && self.subpage_return_focus_stack == other.subpage_return_focus_stack
            && self.pending_subpage_return_focus_key == other.pending_subpage_return_focus_key
            && self.search_query == other.search_query
            && self.search_dropdown_open == other.search_dropdown_open
            && self.search_highlighted_index == other.search_highlighted_index
            && self.highlighted_item_id == other.highlighted_item_id
            && self.pending_scroll_target == other.pending_scroll_target
            && self.pending_expand_section == other.pending_expand_section
            && self.focus_pulse == other.focus_pulse
            && self.pending_navigation_intent == other.pending_navigation_intent
            && self.soft_restart_deferred == other.soft_restart_deferred
            && self.soft_restart_applied == other.soft_restart_applied
            && self.soft_restart_applied_summary == other.soft_restart_applied_summary
            && self.soft_restart_details_expanded == other.soft_restart_details_expanded
            && self.unknown_fields_acknowledged == other.unknown_fields_acknowledged
            && self.active_modal == other.active_modal
            && self.last_synced_store_revision == other.last_synced_store_revision
            && self.expanded_sections == other.expanded_sections
            && self.hex_input == other.hex_input
            && self.bg_hex_input == other.bg_hex_input
            && self.bg_lm_hex_input == other.bg_lm_hex_input
            && self.bg_solid_picker_open == other.bg_solid_picker_open
            && self.bg_lm_picker_open == other.bg_lm_picker_open
            && self.resolved_desktop_wallpaper_path == other.resolved_desktop_wallpaper_path
            && self.bg_lm_density_input == other.bg_lm_density_input
            && self.bg_lm_speed_input == other.bg_lm_speed_input
            && self.bg_opacity_input == other.bg_opacity_input
            && self.bg_blur_input == other.bg_blur_input
            && self.bg_scrim_input == other.bg_scrim_input
            && self.proxy_host_input == other.proxy_host_input
            && self.proxy_port_input == other.proxy_port_input
            && self.proxy_bypass_input == other.proxy_bypass_input
            && self.local_package_path_input == other.local_package_path_input
            && self.local_package_sha256_input == other.local_package_sha256_input
            && self.background_picture_path_input == other.background_picture_path_input
            && self.background_slideshow_folder_input == other.background_slideshow_folder_input
            && self.background_video_path_input == other.background_video_path_input
            && self.nav_scroll == other.nav_scroll
            && self.content_scroll == other.content_scroll
            && self.search_results_scroll == other.search_results_scroll
            && self.page_transition == other.page_transition
            && self.search_clear_pending == other.search_clear_pending
            && self.nav_drawer_open == other.nav_drawer_open
            && self.corner_custom_n_input == other.corner_custom_n_input
            && self.outline_primary_width_input == other.outline_primary_width_input
            && self.outline_outset_gap_input == other.outline_outset_gap_input
            && self.outline_primary_width_custom_active == other.outline_primary_width_custom_active
            && self.outline_outset_gap_custom_active == other.outline_outset_gap_custom_active
            && self.backdrop_strength_input == other.backdrop_strength_input
            && self.loading_delay_ms_input == other.loading_delay_ms_input
            && self.tab_fixed_width_input == other.tab_fixed_width_input
            && self.mirror_reorder == other.mirror_reorder
            && self.mirror_hosts_inputs == other.mirror_hosts_inputs
            && self.last_deleted_mirror_rule == other.last_deleted_mirror_rule
            && self.pending_mirror_focus_key == other.pending_mirror_focus_key
            && self.network_save_error == other.network_save_error
            && self.sidebar_reorder == other.sidebar_reorder
            && self.last_install_artifacts_refresh_ms == other.last_install_artifacts_refresh_ms
            && self.was_on_installation_module == other.was_on_installation_module
            && self.slideshow_advance_count == other.slideshow_advance_count
            && self.network_draft == other.network_draft
            && self.updates_runtime == other.updates_runtime
            && self.install_artifacts == other.install_artifacts
            && self.session_prompt_decisions == other.session_prompt_decisions
            && self.shortcuts_runtime == other.shortcuts_runtime
            && self.diagnostics_runtime == other.diagnostics_runtime
            && self.mcp_runtime == other.mcp_runtime
            && self.system_integration_runtime == other.system_integration_runtime
            && self.reset_runtime == other.reset_runtime
            && self.pending_storage_migration == other.pending_storage_migration
            && self.storage_cache_dir_input == other.storage_cache_dir_input
            && self.storage_custom_root_input == other.storage_custom_root_input
            && self.shortcuts_search_input == other.shortcuts_search_input
            && self.mcp_bind_host_input == other.mcp_bind_host_input
            && self.mcp_port_input == other.mcp_port_input
            && self.mcp_allowed_hosts_input == other.mcp_allowed_hosts_input
            && self.mcp_allowed_origins_input == other.mcp_allowed_origins_input
            && self.deleted_mirror_rules_stack == other.deleted_mirror_rules_stack
            && self.last_deleted_recent_accent_colors == other.last_deleted_recent_accent_colors
            && self.last_deleted_recent_pictures == other.last_deleted_recent_pictures
            && self.last_cleared_prompt_decisions == other.last_cleared_prompt_decisions
            && self.pending_prompt_clear_ids == other.pending_prompt_clear_ids
            && self.pending_navigation_guard == other.pending_navigation_guard
            && self.selected_storage_migration_strategy == other.selected_storage_migration_strategy
            && self.last_storage_migration_strategy == other.last_storage_migration_strategy
            && self.shortcuts_import_json_input == other.shortcuts_import_json_input
            && self.shortcuts_import_error == other.shortcuts_import_error
            && self.accent_recent_context_menu.is_open()
                == other.accent_recent_context_menu.is_open()
            && self.accent_recent_context_target == other.accent_recent_context_target
            && self.bg_recent_picture_context_menu.is_open()
                == other.bg_recent_picture_context_menu.is_open()
            && self.bg_recent_picture_context_target == other.bg_recent_picture_context_target
    }
}

/// 将节点键解析为最近使用自定义强调色右键菜单目标 `(index, rgb)`。
#[must_use]
pub fn resolve_recent_accent_context_target(
    node_key: u64,
    store: &SettingsStore,
) -> Option<(usize, u32)> {
    let (kind, payload) = crate::view::keys::decode_action_key(node_key)?;
    if kind != crate::view::keys::KIND_ACCENT_RECENT {
        return None;
    }
    let index = payload as usize;
    let rgb = *store.builtin().appearance.recent_accent_colors.get(index)?;
    Some((index, rgb))
}

/// 打开最近使用自定义强调色右键菜单，并与侧栏右键菜单保持互斥。
pub fn open_recent_accent_context_menu(
    view_state: &mut SettingsViewState,
    target: (usize, u32),
    anchor: Vec2,
    target_node_key: Option<u64>,
) {
    // 与侧边栏及最近背景图右键菜单保持互斥，打开前先关闭其它菜单。
    view_state.sidebar_reorder.close_context_menu();
    dismiss_recent_picture_context_menu(view_state);
    view_state.accent_recent_context_target = Some(target);
    view_state
        .accent_recent_context_menu
        .open_at(anchor, target_node_key.unwrap_or(0), None);
}

/// 关闭最近使用自定义强调色右键菜单并清空目标上下文。
pub fn dismiss_recent_accent_context_menu(view_state: &mut SettingsViewState) -> bool {
    let was_open = view_state.accent_recent_context_menu.is_open()
        || view_state.accent_recent_context_target.is_some();
    if view_state.accent_recent_context_menu.is_open() {
        view_state
            .accent_recent_context_menu
            .close(ContextClose::Escape);
    }
    view_state.accent_recent_context_target = None;
    was_open
}

/// 激活最近使用自定义强调色右键菜单项：校验 `(index, rgb)` 防漂移后关闭菜单并返回删除事件。
pub fn activate_recent_accent_context_menu_action(
    view_state: &mut SettingsViewState,
    store: &SettingsStore,
    item_index: usize,
) -> Option<SettingsEvent> {
    let target = view_state.accent_recent_context_target;
    dismiss_recent_accent_context_menu(view_state);
    if item_index != 0 {
        return None;
    }
    let (index, expected_rgb) = target?;
    let current_rgb = store
        .builtin()
        .appearance
        .recent_accent_colors
        .get(index)
        .copied()?;
    if current_rgb != expected_rgb {
        return None;
    }
    Some(SettingsEvent::RecentAccentColorRemoved { index })
}

/// 将节点键解析为最近使用背景图片缩略图卡片右键菜单目标 `(index, path)`。
#[must_use]
pub fn resolve_recent_picture_context_target(
    node_key: u64,
    store: &SettingsStore,
) -> Option<(usize, String)> {
    let (kind, payload) = crate::view::keys::decode_action_key(node_key)?;
    if kind != crate::view::keys::KIND_BG_RECENT_PICTURE {
        return None;
    }
    let index = payload as usize;
    let bg = crate::state::store_background_settings(store);
    let path = bg.recent_pictures.get(index)?.clone();
    Some((index, path))
}

/// 打开最近使用背景图片卡片右键菜单，并与侧栏/强调色右键菜单保持互斥。
pub fn open_recent_picture_context_menu(
    view_state: &mut SettingsViewState,
    target: (usize, String),
    anchor: Vec2,
    target_node_key: Option<u64>,
) {
    view_state.sidebar_reorder.close_context_menu();
    dismiss_recent_accent_context_menu(view_state);
    view_state.bg_recent_picture_context_target = Some(target);
    view_state
        .bg_recent_picture_context_menu
        .open_at(anchor, target_node_key.unwrap_or(0), None);
}

/// 关闭最近使用背景图片卡片右键菜单并清空目标上下文。
pub fn dismiss_recent_picture_context_menu(view_state: &mut SettingsViewState) -> bool {
    let was_open = view_state.bg_recent_picture_context_menu.is_open()
        || view_state.bg_recent_picture_context_target.is_some();
    if view_state.bg_recent_picture_context_menu.is_open() {
        view_state
            .bg_recent_picture_context_menu
            .close(ContextClose::Escape);
    }
    view_state.bg_recent_picture_context_target = None;
    was_open
}

/// 激活最近使用背景图片卡片右键菜单项：校验 `(index, path)` 防漂移后关闭菜单并返回移除事件。
pub fn activate_recent_picture_context_menu_action(
    view_state: &mut SettingsViewState,
    store: &SettingsStore,
    item_index: usize,
) -> Option<SettingsEvent> {
    let target = view_state.bg_recent_picture_context_target.clone();
    dismiss_recent_picture_context_menu(view_state);
    if item_index != 0 {
        return None;
    }
    let (index, expected_path) = target?;
    let bg = crate::state::store_background_settings(store);
    let current_path = bg.recent_pictures.get(index)?;
    if current_path != &expected_path {
        return None;
    }
    Some(SettingsEvent::RecentPictureRemoved { index })
}

impl SettingsViewState {
    /// 创建默认视图状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 计算当前激活模块与面包屑子页栈对应的确定性路由哈希键。
    #[must_use]
    pub fn current_route_id(&self) -> u64 {
        compute_settings_route_id(&self.active_module, &self.subpage_stack)
    }

    /// 请求在渲染后将内容区滚动定位至指定设置项。
    pub fn request_scroll_to(&mut self, item_id: impl Into<String>) {
        self.pending_scroll_target = Some(item_id.into());
    }

    /// 消费并取出待执行的页内滚动定位请求。
    pub fn take_pending_scroll_target(&mut self) -> Option<String> {
        self.pending_scroll_target.take()
    }

    /// 打开指定标识的模态弹窗。
    pub fn open_modal(&mut self, modal_id: impl Into<String>) {
        self.active_modal = Some(modal_id.into());
    }

    /// 关闭当前激活的模态弹窗。
    pub fn close_modal(&mut self) {
        self.active_modal = None;
        self.reset_runtime.pending_confirmation = None;
    }

    /// 消费并取出待展开的父 `SettingsExpander` 分节标识。
    pub fn take_pending_expand_section(&mut self) -> Option<String> {
        self.pending_expand_section.take()
    }

    /// 消费并取出待处理的统一导航意图（如外部弹窗跳转意图）。
    pub fn take_pending_navigation_intent(&mut self) -> Option<SettingsNavigationIntent> {
        self.pending_navigation_intent.take()
    }

    /// 打开按域/按页重置二次确认弹窗。
    pub fn open_reset_domain_confirm(&mut self, domain: impl Into<String>) {
        self.active_modal = Some(format!(
            "{MODAL_ID_CONFIRM_RESET_DOMAIN_PREFIX}{}",
            domain.into()
        ));
    }

    /// 打开全局全部重置二次确认弹窗。
    pub fn open_reset_all_confirm(&mut self) {
        self.active_modal = Some(MODAL_ID_CONFIRM_RESET_ALL.to_owned());
    }

    /// 打开破坏性重置与清理目标二次确认弹窗（初始未勾选不可恢复确认框）。
    pub fn open_reset_targets_confirm(
        &mut self,
        target_ids: Vec<String>,
        requires_irreversible_ack: bool,
        label: Option<String>,
    ) {
        self.reset_runtime.pending_confirmation = Some(PendingResetConfirmation {
            target_ids,
            requires_irreversible_ack,
            irreversible_acked: false,
            label,
        });
        self.active_modal = Some(MODAL_ID_CONFIRM_RESET_TARGETS.to_owned());
    }

    /// 若当前激活模态弹窗为按域重置确认弹窗，返回目标域标识。
    #[must_use]
    pub fn reset_confirm_domain(&self) -> Option<&str> {
        self.active_modal
            .as_deref()
            .and_then(|id| id.strip_prefix(MODAL_ID_CONFIRM_RESET_DOMAIN_PREFIX))
    }

    /// 当前激活模态弹窗是否为全局全部重置二次确认弹窗。
    #[must_use]
    pub fn is_reset_all_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_CONFIRM_RESET_ALL)
    }

    /// 当前激活模态弹窗是否为破坏性重置目标二次确认弹窗。
    #[must_use]
    pub fn is_reset_targets_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_CONFIRM_RESET_TARGETS)
    }

    /// 打开 MCP 管理员高危权限二次确认弹窗（G2 BG-03）。
    pub fn open_mcp_admin_confirm(&mut self) {
        self.active_modal = Some(MODAL_ID_CONFIRM_MCP_ADMIN.to_owned());
    }

    /// 当前激活模态弹窗是否为 MCP 管理员高危权限二次确认弹窗。
    #[must_use]
    pub fn is_mcp_admin_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_CONFIRM_MCP_ADMIN)
    }

    /// 打开已记忆弹窗决策「全部清除」破坏性二次确认弹窗（G2 BG-05）。
    pub fn open_prompt_clear_all_confirm(&mut self, prompt_ids: Vec<String>) {
        self.pending_prompt_clear_ids = prompt_ids;
        self.active_modal = Some(MODAL_ID_CONFIRM_PROMPT_CLEAR_ALL.to_owned());
    }

    /// 当前激活模态弹窗是否为已记忆弹窗决策「全部清除」确认弹窗。
    #[must_use]
    pub fn is_prompt_clear_all_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_CONFIRM_PROMPT_CLEAR_ALL)
    }

    /// 打开更新下载取消确认弹窗（G2 BG-12）。
    pub fn open_update_cancel_confirm(&mut self) {
        self.active_modal = Some(MODAL_ID_CONFIRM_UPDATE_CANCEL.to_owned());
    }

    /// 当前激活模态弹窗是否为更新下载取消确认弹窗。
    #[must_use]
    pub fn is_update_cancel_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_CONFIRM_UPDATE_CANCEL)
    }

    /// 打开快捷键 JSON 导入弹窗（G1 BG-02）。
    pub fn open_shortcuts_import_modal(&mut self) {
        self.shortcuts_import_error = None;
        self.active_modal = Some(MODAL_ID_SHORTCUTS_IMPORT_JSON.to_owned());
    }

    /// 当前激活模态弹窗是否为快捷键 JSON 导入弹窗。
    #[must_use]
    pub fn is_shortcuts_import_modal_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_SHORTCUTS_IMPORT_JSON)
    }

    /// 当前激活模态弹窗是否为脏草稿 / 待提交队列离开守卫弹窗（G2 BG-16）。
    #[must_use]
    pub fn is_leave_guard_open(&self) -> bool {
        self.active_modal.as_deref() == Some(MODAL_ID_LEAVE_GUARD)
    }

    /// 将删除的镜像规则压入多槽 LIFO 撤销栈，并同步更新栈顶兼容字段 `last_deleted_mirror_rule`（G2 BG-13a）。
    pub fn push_deleted_mirror_rule(&mut self, index: usize, rule: MirrorRuleView) {
        self.deleted_mirror_rules_stack.push((index, rule));
        self.last_deleted_mirror_rule = self.deleted_mirror_rules_stack.last().cloned();
    }

    /// 从多槽 LIFO 撤销栈弹出最近删除的镜像规则，并同步更新栈顶兼容字段（G2 BG-13a）。
    pub fn pop_deleted_mirror_rule(&mut self) -> Option<(usize, MirrorRuleView)> {
        let popped = self.deleted_mirror_rules_stack.pop();
        self.last_deleted_mirror_rule = self.deleted_mirror_rules_stack.last().cloned();
        popped
    }

    /// 清空全部镜像规则删除撤销槽位，并同步清空栈顶兼容字段（G2 BG-13a）。
    pub fn clear_deleted_mirror_rules(&mut self) {
        self.deleted_mirror_rules_stack.clear();
        self.last_deleted_mirror_rule = None;
    }

    /// 返回当前是否存在未保存的网络草稿或未提交的安装产物变更队列（G2 BG-16）。
    #[must_use]
    pub fn has_unsaved_navigation_state(&self) -> (bool, bool) {
        let network_dirty = self.active_module
            == SettingsModuleId::Builtin(BuiltinSettingsModule::Network)
            && self.network_draft.is_dirty;
        let install_pending = self.active_module
            == SettingsModuleId::Builtin(BuiltinSettingsModule::Installation)
            && self.install_artifacts.has_pending_changes();
        (network_dirty, install_pending)
    }

    /// 带脏草稿 / 待提交队列离开守卫的导航入口（G2 BG-16）。
    ///
    /// - 若无未保存草稿或目标即为当前模块，立即执行 [`Self::navigate_to`] 并返回 `true`；
    /// - 若存在脏网络草稿或待提交安装产物队列，挂起目标并打开离开守卫弹窗，返回 `false`。
    pub fn navigate_to_guarded(
        &mut self,
        module_id: impl Into<SettingsModuleId>,
        subpage_id: Option<String>,
    ) -> bool {
        let target_module = module_id.into();
        let (has_network_draft, has_install_pending) = self.has_unsaved_navigation_state();
        if target_module != self.active_module && (has_network_draft || has_install_pending) {
            self.pending_navigation_guard = Some(PendingNavigationGuard {
                target_module,
                target_subpage: subpage_id,
                has_network_draft,
                has_install_pending,
            });
            self.active_modal = Some(MODAL_ID_LEAVE_GUARD.to_owned());
            return false;
        }
        self.navigate_to(target_module, subpage_id);
        true
    }

    /// 计算当前 `SoftRestart` 三态提交栏应呈现的状态。
    #[must_use]
    pub fn soft_restart_banner_state(&self, store: &SettingsStore) -> SoftRestartBannerState {
        let count = store.pending_soft_restart_keys().len();
        if count > 0 {
            if self.soft_restart_deferred {
                SoftRestartBannerState::RestartDeferred { count }
            } else {
                SoftRestartBannerState::PendingChanges { count }
            }
        } else if self.soft_restart_applied {
            SoftRestartBannerState::Applied
        } else {
            SoftRestartBannerState::Hidden
        }
    }

    /// 为指定设置项挂起轻量聚焦脉冲高亮（绑定当前路由，等待目标矩形就绪后启动）。
    pub fn arm_focus_pulse(&mut self, item_id: impl Into<String>) {
        let route_id = self.current_route_id();
        self.focus_pulse
            .arm(item_id, Some(route_id), &FocusPulseConfig::default());
    }

    /// 推进聚焦脉冲动画时钟；若脉冲自然结束且对应当前高亮项，一并清除 `highlighted_item_id`。
    pub fn tick_focus_pulse(&mut self, dt_secs: f32) -> bool {
        if !dt_secs.is_finite() || dt_secs < 0.0 {
            return self.focus_pulse.is_active();
        }
        let target_matches_highlight = self
            .focus_pulse
            .target_id()
            .is_some_and(|target| self.highlighted_item_id.as_deref() == Some(target));
        let still_active = self.focus_pulse.tick(dt_secs);
        if !still_active && !self.focus_pulse.is_armed() && target_matches_highlight {
            self.highlighted_item_id = None;
        }
        still_active
    }

    /// 通知用户已交互目标控件；若与当前脉冲目标匹配则立即消退高亮。
    pub fn notify_target_interacted(&mut self, item_id: &str) -> bool {
        let dismissed = self.focus_pulse.on_target_interaction(item_id);
        if dismissed && self.highlighted_item_id.as_deref() == Some(item_id) {
            self.highlighted_item_id = None;
        }
        dismissed
    }

    /// 显式清除当前聚焦脉冲状态。
    pub fn clear_focus_pulse(&mut self) {
        self.focus_pulse.clear();
    }

    fn dismiss_pulse_if_route_changed(&mut self, new_route_id: u64) {
        if self.focus_pulse.on_route_changed(new_route_id) {
            self.highlighted_item_id = None;
        }
    }

    /// 向当前模块的面包屑栈压入子页面（忽略空白字符串，且不重复压入相同栈顶）；
    /// 页面转场由 `content_transition_host` 基于路由 `active_page_id` 自动托管。
    pub fn push_subpage(&mut self, subpage_id: impl Into<String>) {
        self.push_subpage_with_focus(subpage_id, None);
    }

    /// 向当前模块的面包屑栈压入子页面，并记录来源钻入卡节点键以便返回父页时自动恢复键盘焦点。
    pub fn push_subpage_with_focus(
        &mut self,
        subpage_id: impl Into<String>,
        origin_focus_key: Option<u64>,
    ) {
        let id = subpage_id.into();
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.subpage_stack.last().map(String::as_str) == Some(trimmed) {
            return;
        }
        self.subpage_stack.push(trimmed.to_owned());
        self.subpage_return_focus_stack.push(origin_focus_key);
        self.pending_subpage_return_focus_key = None;
        let new_route = self.current_route_id();
        self.dismiss_pulse_if_route_changed(new_route);
    }

    /// 弹出当前最深层子页面并返回其标识；若已处于模块顶层则返回 `None`。
    /// 若该层记录了来源钻入卡节点键，自动写入 `pending_subpage_return_focus_key` 供父页恢复焦点。
    pub fn pop_subpage(&mut self) -> Option<String> {
        let popped = self.subpage_stack.pop()?;
        let return_focus = self.subpage_return_focus_stack.pop().flatten();
        if return_focus.is_some() {
            self.pending_subpage_return_focus_key = return_focus;
        }
        let new_route = self.current_route_id();
        self.dismiss_pulse_if_route_changed(new_route);
        Some(popped)
    }

    /// 返回当前所处的最深层子页面标识（若位于模块根页则返回 `None`）。
    #[must_use]
    pub fn current_subpage(&self) -> Option<&str> {
        self.subpage_stack.last().map(String::as_str)
    }

    /// 沿面包屑段索引回退至目标层级：`0` 表示返回当前模块根页，`k` 表示保留前 `k` 层子页。
    ///
    /// 若层级确实发生回退则返回 `true`；否则返回 `false`。
    pub fn navigate_to_breadcrumb(&mut self, segment_index: usize) -> bool {
        if segment_index >= self.subpage_stack.len() {
            return false;
        }
        let return_focus = self
            .subpage_return_focus_stack
            .get(segment_index)
            .copied()
            .flatten();
        self.subpage_stack.truncate(segment_index);
        self.subpage_return_focus_stack.truncate(segment_index);
        if return_focus.is_some() {
            self.pending_subpage_return_focus_key = return_focus;
        }
        let new_route = self.current_route_id();
        self.dismiss_pulse_if_route_changed(new_route);
        true
    }

    /// 导航至指定模块及可选子页面，自动重置原有面包屑栈。
    pub fn navigate_to(
        &mut self,
        module_id: impl Into<SettingsModuleId>,
        subpage_id: Option<String>,
    ) {
        let prev_route = self.current_route_id();
        let target_module = module_id.into();
        let target_subpage = subpage_id
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        self.active_module = target_module;
        self.subpage_stack.clear();
        self.subpage_return_focus_stack.clear();
        self.pending_subpage_return_focus_key = None;
        self.nav_drawer_open = false;
        if let Some(subpage) = target_subpage {
            self.subpage_stack.push(subpage);
            self.subpage_return_focus_stack.push(None);
        }
        let new_route = self.current_route_id();
        if new_route != prev_route {
            self.dismiss_pulse_if_route_changed(new_route);
        }
    }

    /// 清空全局搜索查询、重置键盘高亮索引并收起搜索浮层，同时标记同步清空输入框缓冲。
    pub fn clear_search(&mut self) {
        self.search_query.clear();
        self.search_dropdown_open = false;
        self.search_highlighted_index = None;
        self.search_clear_pending = true;
    }

    /// 根据搜索命中项执行多入口定位，并返回对应 [`SettingsNavigationIntent`]。
    ///
    /// - 命中 `SettingSurface::SettingsPage`：自动切换目标页面/子页、展开父 `SettingsExpander`、
    ///   设置高亮与 `pending_scroll_target` 滚动定位目标，并挂起轻量聚焦脉冲；
    /// - 命中 `SettingSurface::ExternalPopup`：记录 `OpenExternalPopup` 导航意图交由宿主拉起目标弹窗。
    pub fn navigate_to_hit(&mut self, hit: &SettingsSearchHit) -> SettingsNavigationIntent {
        let intent = match &hit.surface {
            SettingSurface::ExternalPopup { surface_id, .. } => {
                SettingsNavigationIntent::OpenExternalPopup {
                    surface_id: surface_id.clone(),
                    item_id: hit.item_id.clone(),
                }
            }
            SettingSurface::SettingsPage { section_id, .. } => {
                let resolved_section = section_id.clone().or_else(|| hit.section_id.clone());
                self.navigate_to(hit.module_id.clone(), hit.subpage_id.clone());
                if let Some(sec) = &resolved_section {
                    self.expanded_sections.insert(sec.clone());
                    self.pending_expand_section = Some(sec.clone());
                }
                self.highlighted_item_id = Some(hit.item_id.clone());
                self.pending_scroll_target = Some(hit.item_id.clone());
                self.arm_focus_pulse(hit.item_id.clone());
                SettingsNavigationIntent::NavigateSettingsPage {
                    module_id: hit.module_id.clone(),
                    subpage_id: hit.subpage_id.clone(),
                    section_id: resolved_section,
                    item_id: hit.item_id.clone(),
                }
            }
        };
        self.pending_navigation_intent = Some(intent.clone());
        self.clear_search();
        intent
    }

    /// 兼容存根：设置内容区转场现已由 `content_transition_host` 统一自动托管，无需宿主手动推进时钟，恒返回 `false`。
    pub fn tick_page_transition(&mut self, _dt_s: f32) -> bool {
        false
    }

    /// 兼容存根：设置内容区转场现已由 `content_transition_host` 统一自动托管，无需宿主手动推进时钟，恒返回 `false`。
    pub fn tick_page_transition_with_policy(&mut self, _dt_s: f32, _policy: MotionPolicy) -> bool {
        false
    }

    /// 兼容存根：恒返回静止恒等变换（内容区转场由 `content_transition_host` 统一托管）。
    #[must_use]
    pub fn page_transition_transform(&self) -> PageTransitionTransform {
        self.page_transition.current_transform()
    }

    /// 切换指定折叠卡片的展开状态，返回切换后是否处于展开态。
    pub fn toggle_section(&mut self, section_id: impl Into<String>) -> bool {
        let id = section_id.into();
        if self.expanded_sections.contains(&id) {
            self.expanded_sections.remove(&id);
            false
        } else {
            self.expanded_sections.insert(id);
            true
        }
    }

    /// 查询指定折叠卡片当前是否展开。
    #[must_use]
    pub fn is_section_expanded(&self, section_id: &str) -> bool {
        self.expanded_sections.contains(section_id)
    }

    /// 判定在给定单调毫秒时钟下，是否满足安装产物进页防抖刷新窗口；满足时更新时间戳并返回 `true`。
    pub fn try_trigger_install_artifacts_refresh(&mut self, now_ms: u64, debounce_ms: u64) -> bool {
        if !self.install_artifacts.is_available() || self.install_artifacts.phase.is_busy() {
            return false;
        }
        if let Some(last_ms) = self.last_install_artifacts_refresh_ms
            && now_ms.saturating_sub(last_ms) < debounce_ms
        {
            return false;
        }
        self.last_install_artifacts_refresh_ms = Some(now_ms);
        true
    }

    /// 轮询“切页进入「安装」模块”边沿并在防抖窗口外自动发射 [`SettingsEvent::InstallArtifactRefresh`]。
    ///
    /// 停留在同一页面期间不会重复发射；离开并重新切入时受 [`INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS`] 防抖保护。
    #[must_use]
    pub fn poll_install_artifacts_enter_refresh(
        &mut self,
        registry: &SettingsRegistry,
        now_ms: u64,
    ) -> Option<SettingsEvent> {
        let on_installation = registry
            .module_contains_builtin(&self.active_module, BuiltinSettingsModule::Installation)
            && self.install_artifacts.is_available();
        let entered = on_installation && !self.was_on_installation_module;
        self.was_on_installation_module = on_installation;
        if entered
            && self.try_trigger_install_artifacts_refresh(
                now_ms,
                INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS,
            )
        {
            Some(SettingsEvent::InstallArtifactRefresh)
        } else {
            None
        }
    }

    /// 判断指定条件内置模块在当前视图运行态下是否已激活（未激活时侧栏投影与全局搜索完全隐藏）。
    #[must_use]
    pub fn is_builtin_conditional_active(&self, builtin: BuiltinSettingsModule) -> bool {
        match builtin {
            BuiltinSettingsModule::Installation => self.install_artifacts.is_available(),
            BuiltinSettingsModule::Shortcuts => self.shortcuts_runtime.enabled,
            BuiltinSettingsModule::Diagnostics => self.diagnostics_runtime.enabled,
            BuiltinSettingsModule::Mcp => self.mcp_runtime.enabled,
            BuiltinSettingsModule::SystemAndPermissions => self.system_integration_runtime.enabled,
            _ => true,
        }
    }

    /// 查询 MCP 高危 UI 操控二次确认弹窗是否打开。
    #[must_use]
    pub fn is_mcp_ui_control_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some("mcp_enable_ui_control")
    }

    /// 查询 MCP 跨设备远程暴露二次确认弹窗是否打开。
    #[must_use]
    pub fn is_mcp_remote_exposure_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some("mcp_enable_remote_exposure")
    }

    /// 查询快捷键冲突覆盖二次确认弹窗是否打开。
    #[must_use]
    pub fn is_shortcuts_conflict_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some("shortcuts_conflict_override")
            && self.shortcuts_runtime.pending_conflict.is_some()
    }

    /// 查询快捷键恢复默认二次确认弹窗是否打开。
    #[must_use]
    pub fn is_shortcuts_reset_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some("shortcuts_reset_default")
    }

    /// 查询存储数据根迁移冲突二次确认弹窗是否打开。
    #[must_use]
    pub fn is_storage_migration_confirm_open(&self) -> bool {
        self.active_modal.as_deref() == Some("storage_migration_conflict")
            && self.pending_storage_migration.is_some()
    }
}

/// 将指定内置模块重置为出厂默认值（同步更新 [`SettingsStore`] 与 [`SettingsViewState`]）。
pub fn reset_builtin_module(
    store: &mut SettingsStore,
    view_state: &mut SettingsViewState,
    module: BuiltinSettingsModule,
) {
    match module {
        BuiltinSettingsModule::Appearance => {
            let _ = store.update_builtin(BuiltinModuleId::Appearance, |b| {
                b.reset_module(BuiltinModuleId::Appearance);
            });
            let _ =
                store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &UiAppearanceExtras::default());
            view_state.outline_primary_width_custom_active = false;
            view_state.outline_outset_gap_custom_active = false;
        }
        BuiltinSettingsModule::Background => {
            let _ = store.update_builtin(BuiltinModuleId::Background, |b| {
                b.reset_module(BuiltinModuleId::Background);
            });
            let _ =
                store.set_namespace(UI_BACKGROUND_EXT_NAMESPACE, &UiBackgroundExtras::default());
        }
        BuiltinSettingsModule::Display => {
            let _ = store.update_builtin(BuiltinModuleId::Display, |b| {
                b.reset_module(BuiltinModuleId::Display);
            });
        }
        BuiltinSettingsModule::Language => {
            let _ = store.update_builtin(BuiltinModuleId::Language, |b| {
                b.reset_module(BuiltinModuleId::Language);
            });
        }
        BuiltinSettingsModule::Network => {
            let _ = store.update_builtin(BuiltinModuleId::Network, |b| {
                b.reset_module(BuiltinModuleId::Network);
            });
            view_state.network_draft = NetworkSettingsState::default();
            view_state.network_save_error = None;
        }
        BuiltinSettingsModule::Updates => {
            let _ = store.update_builtin(BuiltinModuleId::Updates, |b| {
                b.reset_module(BuiltinModuleId::Updates);
            });
            view_state.updates_runtime = UpdateSettingsState::default();
        }
        BuiltinSettingsModule::PromptsAndBehavior => {
            let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                b.reset_module(BuiltinModuleId::PromptsAndBehavior);
            });
            let _ = store.set_namespace(UI_PROMPTS_EXT_NAMESPACE, &UiPromptsExtras::default());
            view_state.session_prompt_decisions = PromptDecisionStore::default();
        }
        BuiltinSettingsModule::Workspace => {
            let _ = store.update_builtin(BuiltinModuleId::Workspace, |b| {
                b.reset_module(BuiltinModuleId::Workspace);
            });
        }
        BuiltinSettingsModule::InputAndSearch => {
            let _ = store.update_builtin(BuiltinModuleId::InputAndSearch, |b| {
                b.reset_module(BuiltinModuleId::InputAndSearch);
            });
        }
        BuiltinSettingsModule::Shortcuts => {
            let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                b.reset_module(BuiltinModuleId::Shortcuts);
            });
            view_state.shortcuts_runtime.pending_conflict = None;
            view_state.shortcuts_runtime.recording_command_id = None;
            view_state.shortcuts_runtime.recording_buffer.clear();
        }
        BuiltinSettingsModule::Storage => {
            let _ = store.update_builtin(BuiltinModuleId::Storage, |b| {
                b.reset_module(BuiltinModuleId::Storage);
            });
            view_state.pending_storage_migration = None;
            view_state.storage_cache_dir_input.clear();
            view_state.storage_custom_root_input.clear();
        }
        BuiltinSettingsModule::Diagnostics => {
            let _ = store.update_builtin(BuiltinModuleId::Diagnostics, |b| {
                b.reset_module(BuiltinModuleId::Diagnostics);
            });
            view_state.diagnostics_runtime.last_status_message = None;
        }
        BuiltinSettingsModule::Mcp => {
            let _ = store.update_builtin(BuiltinModuleId::Mcp, |b| {
                b.reset_module(BuiltinModuleId::Mcp);
            });
            view_state.mcp_runtime.last_status_message = None;
        }
        BuiltinSettingsModule::SystemAndPermissions => {
            let _ = store.update_builtin(BuiltinModuleId::SystemAndPermissions, |b| {
                b.reset_module(BuiltinModuleId::SystemAndPermissions);
            });
            view_state.system_integration_runtime.last_status_message = None;
        }
        BuiltinSettingsModule::Installation => {
            let _ = store.update_builtin(BuiltinModuleId::Installation, |b| {
                b.reset_module(BuiltinModuleId::Installation);
            });
            view_state.install_artifacts.discard_pending();
        }
    }
}

/// 将全部内置设置重置为出厂默认值（保留运行期探测到的安装产物快照并清空未提交草稿）。
pub fn reset_all_settings(store: &mut SettingsStore, view_state: &mut SettingsViewState) {
    let _ = store.reset(&ResetLevel::All);
    for m in BuiltinModuleId::ALL {
        let _ = store.update_builtin(m, |b| b.reset_module(m));
    }
    let _ = store.set_namespace(UI_APPEARANCE_EXT_NAMESPACE, &UiAppearanceExtras::default());
    let _ = store.set_namespace(UI_BACKGROUND_EXT_NAMESPACE, &UiBackgroundExtras::default());
    let _ = store.set_namespace(UI_PROMPTS_EXT_NAMESPACE, &UiPromptsExtras::default());
    view_state.network_draft = NetworkSettingsState::default();
    view_state.network_save_error = None;
    view_state.updates_runtime = UpdateSettingsState::default();
    view_state.session_prompt_decisions = PromptDecisionStore::default();
    view_state.outline_primary_width_custom_active = false;
    view_state.outline_outset_gap_custom_active = false;
    view_state.install_artifacts.discard_pending();
}

pub(crate) fn probe_existing_entries(path: &str) -> usize {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return 0;
    }
    match std::fs::read_dir(trimmed) {
        Ok(entries) => entries.filter_map(Result::ok).take(1024).count(),
        Err(_) => 0,
    }
}

/// 纯函数状态归约器：将 [`SettingsEvent`] 确定性地应用到 [`SettingsStore`] 与 [`SettingsViewState`]。
pub fn apply_event(
    store: &mut SettingsStore,
    view_state: &mut SettingsViewState,
    event: &SettingsEvent,
) {
    match event {
        SettingsEvent::ThemeChanged(theme) => {
            store_set_theme_preference(store, *theme);
        }
        SettingsEvent::SurfaceStyleChanged(style) => {
            store_set_surface_style(store, *style);
        }
        SettingsEvent::CornerPresetChanged(preset) => {
            store_set_corner_preset(store, *preset);
        }
        SettingsEvent::CornerRadiusScaleChanged(scale) => {
            store_set_corner_radius_scale(store, *scale);
        }
        SettingsEvent::CornerCustomNChanged(n) => {
            store_set_corner_custom_n(store, *n);
        }
        SettingsEvent::OutlinePrimaryWidthChanged(width) => {
            let mut next = store_outline_focus_settings(store);
            next.primary_width = *width;
            store_set_outline_focus_settings(store, next);
        }
        SettingsEvent::OutlineOutsetGapChanged(gap) => {
            let mut next = store_outline_focus_settings(store);
            next.outset_gap = *gap;
            store_set_outline_focus_settings(store, next);
        }
        SettingsEvent::FocusVisualPolicyChanged(policy) => {
            let mut next = store_outline_focus_settings(store);
            next.focus_visual_policy = *policy;
            store_set_outline_focus_settings(store, next);
        }
        SettingsEvent::AccentModeChanged(mode) => {
            store_set_accent_mode(store, *mode);
        }
        SettingsEvent::BackdropChanged(backdrop) => {
            store_set_backdrop_preference(store, *backdrop);
        }
        SettingsEvent::BackdropStrengthChanged(strength) => {
            store_set_backdrop_strength(store, *strength);
        }
        SettingsEvent::PageBackgroundModeChanged(mode) => {
            store_set_page_background_mode(store, *mode);
        }
        SettingsEvent::ShowAccentOnTitleBarChanged(show) => {
            store_set_title_bar_accent(store, *show);
        }
        SettingsEvent::TabWidthModeChanged(mode) => {
            let mut sizing = store_tab_sizing(store);
            sizing.mode = *mode;
            store_set_tab_sizing(store, sizing);
        }
        SettingsEvent::TabFixedWidthChanged(width) => {
            let mut sizing = store_tab_sizing(store);
            sizing.fixed_width = *width;
            store_set_tab_sizing(store, sizing);
        }
        SettingsEvent::TabSizingChanged(sizing) => {
            store_set_tab_sizing(store, *sizing);
        }
        SettingsEvent::BackgroundChanged(background) => {
            let prev = crate::state::store_background_settings(store);
            store_set_background_settings(store, background);
            if prev.picture_path != background.picture_path {
                view_state.background_picture_path_input.clear();
            }
            if prev.slideshow_folder != background.slideshow_folder {
                view_state.background_slideshow_folder_input.clear();
            }
            if prev.video_path != background.video_path {
                view_state.background_video_path_input.clear();
            }
        }
        SettingsEvent::SlideshowNextRequested => {
            view_state.slideshow_advance_count =
                view_state.slideshow_advance_count.saturating_add(1);
        }
        SettingsEvent::BrowsePictureRequested
        | SettingsEvent::BrowseSlideshowFolderRequested
        | SettingsEvent::BrowseVideoRequested
        | SettingsEvent::UpdateCheckRequested
        | SettingsEvent::UpdateDownloadRequested
        | SettingsEvent::UpdatePauseRequested
        | SettingsEvent::UpdateResumeRequested
        | SettingsEvent::UpdateCancelRequested
        | SettingsEvent::UpdateRestartNowRequested
        | SettingsEvent::UpdateCopyDownloadLinkRequested(_)
        | SettingsEvent::UpdateOpenDownloadLinkRequested(_)
        | SettingsEvent::UpdateBrowseLocalPackageRequested
        | SettingsEvent::UpdateInstallLocalPackageRequested { .. }
        | SettingsEvent::NetworkSaveRequested
        | SettingsEvent::NetworkDiscardDraftRequested
        | SettingsEvent::NetworkDetectSystemProxyRequested
        | SettingsEvent::NetworkTestConnectivityRequested
        | SettingsEvent::NetworkProbeMirrorsRequested
        | SettingsEvent::NetworkProbeSingleMirrorRequested(_)
        | SettingsEvent::NetworkImportProfileRequested
        | SettingsEvent::NetworkExportProfileRequested
        | SettingsEvent::NetworkImportRulesFromUrlRequested(_)
        | SettingsEvent::NetworkRestoreBuiltinMirrorsRequested
        | SettingsEvent::DevToolsOpenRequested => {}
        SettingsEvent::ModuleNavigated {
            module_id,
            subpage_id,
        } => {
            view_state.navigate_to(module_id.clone(), subpage_id.clone());
        }
        SettingsEvent::PromptDecisionChanged {
            prompt_id,
            action_id,
            scope,
        } => {
            if prompt_id.trim().is_empty() || action_id.trim().is_empty() {
                return;
            }
            match scope {
                PromptSuppressionScope::NeverSuppress => {}
                PromptSuppressionScope::SessionOnly => {
                    let _ = view_state.session_prompt_decisions.remember_with_scope(
                        prompt_id.clone(),
                        action_id.clone(),
                        PromptSuppressionScope::SessionOnly,
                    );
                }
                PromptSuppressionScope::Persistent => {
                    view_state.session_prompt_decisions.forget(prompt_id);
                    let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                        if prompt_id == PROMPT_ID_WINDOW_CLOSE {
                            b.prompts_and_behavior.window_close_policy = match action_id.as_str() {
                                PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY => {
                                    WindowClosePolicy::MinimizeToTray
                                }
                                PROMPT_ACTION_WINDOW_CLOSE_EXIT => WindowClosePolicy::Exit,
                                _ => WindowClosePolicy::Ask,
                            };
                        }
                        b.prompts_and_behavior
                            .remembered_decisions
                            .insert(prompt_id.clone(), action_id.clone());
                    });
                }
            }
        }
        SettingsEvent::PromptDecisionForgotten(prompt_id) => {
            view_state.session_prompt_decisions.forget(prompt_id);
            let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                b.prompts_and_behavior
                    .remembered_decisions
                    .remove(prompt_id);
                if prompt_id == PROMPT_ID_WINDOW_CLOSE {
                    b.prompts_and_behavior.window_close_policy = WindowClosePolicy::Ask;
                }
            });
        }
        SettingsEvent::PromptDecisionsCleared { prompt_ids } => {
            for prompt_id in prompt_ids {
                view_state.session_prompt_decisions.forget(prompt_id);
            }
            let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                for prompt_id in prompt_ids {
                    b.prompts_and_behavior
                        .remembered_decisions
                        .remove(prompt_id);
                    if prompt_id == PROMPT_ID_WINDOW_CLOSE {
                        b.prompts_and_behavior.window_close_policy = WindowClosePolicy::Ask;
                    }
                }
            });
        }
        SettingsEvent::WindowCloseBehaviorChanged(action) => {
            view_state
                .session_prompt_decisions
                .forget(PROMPT_ID_WINDOW_CLOSE);
            store_set_window_close_policy(store, action.as_deref());
        }
        SettingsEvent::DevToolsPolicyChanged(policy) => {
            store_set_devtools_policy(store, *policy);
        }
        SettingsEvent::UiScaleChanged(scale) => {
            store_set_ui_scale(store, *scale);
        }
        SettingsEvent::FontChanged(font) => {
            store_set_font_settings(store, font);
        }
        SettingsEvent::FramePacingChanged(config) => {
            store_set_frame_pacing_config(store, sanitize_frame_pacing_config(*config));
        }
        SettingsEvent::LocaleChanged(tag) => {
            store_set_locale_tag(store, tag);
        }
        SettingsEvent::DateTimeFormatChanged(date_time) => {
            store_set_date_time_format_settings(store, *date_time);
        }
        SettingsEvent::MotionChanged(motion) => {
            store_set_motion_settings(store, motion);
        }
        SettingsEvent::LoadingFeedbackChanged(loading_feedback) => {
            store_set_loading_feedback(store, loading_feedback.clone());
        }
        SettingsEvent::UpdateSettingsChanged {
            channel,
            auto_check,
            auto_download,
            apply_on_exit,
        } => {
            store_set_update_settings(store, channel, *auto_check, *auto_download, *apply_on_exit);
            view_state.updates_runtime.channel = channel.clone();
            view_state.updates_runtime.auto_check = *auto_check;
            view_state.updates_runtime.auto_download = *auto_download;
            view_state.updates_runtime.apply_on_exit = *apply_on_exit;
        }
        SettingsEvent::UpdateReleaseNotesToggled(expanded) => {
            view_state.updates_runtime.release_notes_expanded = *expanded;
        }
        SettingsEvent::UpdateManualDownloadToggled(expanded) => {
            view_state.updates_runtime.manual_download_expanded = Some(*expanded);
        }
        SettingsEvent::UpdateLocalPackageToggled(expanded) => {
            view_state.updates_runtime.local_package_expanded = *expanded;
        }
        SettingsEvent::UpdateLocalPackagePathChanged(path) => {
            view_state.updates_runtime.local_package_path = path.clone();
        }
        SettingsEvent::UpdateLocalPackageSha256Changed(sha256) => {
            view_state.updates_runtime.local_package_sha256 = sha256.clone();
        }
        SettingsEvent::NetworkProfileModeChanged(mode) => {
            view_state.network_draft.profile_mode = *mode;
            view_state.network_draft.is_dirty = true;
        }
        SettingsEvent::NetworkSettingsDraftChanged(draft) => {
            view_state.network_draft = draft.clone();
            view_state.network_draft.proxy.timeout_secs =
                view_state.network_draft.proxy.clamped_timeout_secs();
            view_state.network_draft.is_dirty = true;
        }
        SettingsEvent::MirrorRuleReordered { from, to } => {
            view_state.network_draft.reorder_mirror_rule(*from, *to);
            view_state.network_draft.is_dirty = true;
        }
        SettingsEvent::MirrorRulesSortedByLatency => {
            view_state.network_draft.sort_mirrors_by_latency();
            view_state.network_draft.is_dirty = true;
        }
        SettingsEvent::InstallArtifactRefresh => {
            if view_state.install_artifacts.is_available() {
                view_state.install_artifacts.phase = InstallArtifactsPhase::Refreshing;
                view_state.install_artifacts.last_message = None;
            }
        }
        SettingsEvent::InstallArtifactSetEnabled { id, enabled } => {
            if view_state.install_artifacts.is_read_only() {
                return;
            }
            let Some(artifact) = view_state.install_artifacts.find_artifact(id) else {
                return;
            };
            if !artifact.is_toggleable() {
                return;
            }
            if view_state.install_artifacts.uses_staged_batch_mode() {
                view_state.install_artifacts.stage_toggle(id, *enabled);
                if matches!(
                    view_state.install_artifacts.phase,
                    InstallArtifactsPhase::ElevationCancelled
                ) {
                    view_state.install_artifacts.phase = InstallArtifactsPhase::Ready;
                }
            } else {
                view_state.install_artifacts.artifact_errors.remove(id);
                view_state
                    .install_artifacts
                    .busy_artifact_ids
                    .insert(id.clone());
                view_state.install_artifacts.phase = InstallArtifactsPhase::Applying;
                view_state.install_artifacts.last_message = None;
            }
        }
        SettingsEvent::InstallArtifactRepair { id } => {
            if view_state.install_artifacts.is_read_only() {
                return;
            }
            let Some(artifact) = view_state.install_artifacts.find_artifact(id) else {
                return;
            };
            if !artifact.can_repair() {
                return;
            }
            if view_state.install_artifacts.uses_staged_batch_mode() {
                view_state.install_artifacts.stage_repair(id);
                if matches!(
                    view_state.install_artifacts.phase,
                    InstallArtifactsPhase::ElevationCancelled
                ) {
                    view_state.install_artifacts.phase = InstallArtifactsPhase::Ready;
                }
            } else {
                view_state.install_artifacts.artifact_errors.remove(id);
                view_state
                    .install_artifacts
                    .busy_artifact_ids
                    .insert(id.clone());
                view_state.install_artifacts.phase = InstallArtifactsPhase::Applying;
                view_state.install_artifacts.last_message = None;
            }
        }
        SettingsEvent::InstallArtifactApplyBatch { operations } => {
            if view_state.install_artifacts.is_read_only() || operations.is_empty() {
                return;
            }
            view_state.install_artifacts.phase = InstallArtifactsPhase::Applying;
            view_state.install_artifacts.last_message = None;
        }
        SettingsEvent::InstallArtifactDiscardPending => {
            view_state.install_artifacts.discard_pending();
        }
        SettingsEvent::ResetRequested(None) => {
            reset_all_settings(store, view_state);
        }
        SettingsEvent::ResetRequested(Some(module)) => {
            reset_builtin_module(store, view_state, *module);
        }
        SettingsEvent::DeclarativeValueChanged { key, value } => {
            if let Ok(patch) = store.set_value(key, value.clone()) {
                if patch.requires_soft_restart {
                    view_state.soft_restart_deferred = false;
                    view_state.soft_restart_applied = false;
                    view_state.soft_restart_applied_summary = None;
                } else if !store.requires_soft_restart() {
                    view_state.soft_restart_deferred = false;
                }
            }
        }
        SettingsEvent::DeclarativeItemResetRequested(key) => {
            let _ = store.reset(&ResetLevel::Item { key: key.clone() });
            if !store.requires_soft_restart() {
                view_state.soft_restart_deferred = false;
                view_state.soft_restart_details_expanded = false;
            }
        }
        SettingsEvent::DeclarativeActionTriggered { .. }
        | SettingsEvent::ExportSettingsRequested
        | SettingsEvent::ImportSettingsRequested
        | SettingsEvent::SoftRestartRequested => {}
        SettingsEvent::NavigationIntent(intent) => {
            view_state.pending_navigation_intent = Some(intent.clone());
            if let SettingsNavigationIntent::NavigateSettingsPage {
                module_id,
                subpage_id,
                section_id,
                item_id,
            } = intent
            {
                view_state.navigate_to(module_id.clone(), subpage_id.clone());
                if let Some(sec) = section_id {
                    view_state.expanded_sections.insert(sec.clone());
                    view_state.pending_expand_section = Some(sec.clone());
                }
                view_state.highlighted_item_id = Some(item_id.clone());
                view_state.pending_scroll_target = Some(item_id.clone());
                view_state.arm_focus_pulse(item_id.clone());
            }
        }
        SettingsEvent::ResetDomainRequested(domain) => {
            view_state.open_reset_domain_confirm(domain.clone());
        }
        SettingsEvent::ResetAllRequested => {
            view_state.open_reset_all_confirm();
        }
        SettingsEvent::ResetDomainConfirmed(domain) => {
            let _ = store.reset(&ResetLevel::Domain {
                domain: domain.clone(),
            });
            if let Some(builtin) = BuiltinSettingsModule::ALL
                .into_iter()
                .find(|m| m.id() == domain)
            {
                reset_builtin_module(store, view_state, builtin);
            }
            view_state.close_modal();
        }
        SettingsEvent::ResetAllConfirmed => {
            reset_all_settings(store, view_state);
            view_state.close_modal();
        }
        SettingsEvent::SoftRestartDeferred => {
            if store.requires_soft_restart() {
                view_state.soft_restart_deferred = true;
            }
        }
        SettingsEvent::SoftRestartRevertRequested => {
            let _ = store.revert_pending_soft_restart();
            view_state.soft_restart_deferred = false;
            view_state.soft_restart_applied = false;
            view_state.soft_restart_applied_summary = None;
            view_state.soft_restart_details_expanded = false;
        }
        SettingsEvent::SoftRestartApplied => {
            if store.requires_soft_restart() {
                store.clear_pending_soft_restart();
                view_state.soft_restart_deferred = false;
                view_state.soft_restart_applied = true;
                view_state.soft_restart_details_expanded = false;
            } else {
                view_state.soft_restart_applied = false;
                view_state.soft_restart_applied_summary = None;
            }
        }
        SettingsEvent::SoftRestartDetailsToggled => {
            view_state.soft_restart_details_expanded = !view_state.soft_restart_details_expanded;
        }
        SettingsEvent::BackgroundSolidPickerToggled => {
            view_state.bg_solid_picker_open = !view_state.bg_solid_picker_open;
        }
        SettingsEvent::BackgroundLiveMotionPickerToggled => {
            view_state.bg_lm_picker_open = !view_state.bg_lm_picker_open;
        }
        SettingsEvent::UnknownFieldsAcknowledged => {
            store.unknown_fields_mut().acknowledge_warning();
            view_state.unknown_fields_acknowledged = true;
        }
        SettingsEvent::ModalClosed => {
            view_state.active_modal = None;
            view_state.shortcuts_runtime.pending_conflict = None;
            view_state.pending_storage_migration = None;
            view_state.reset_runtime.pending_confirmation = None;
            view_state.pending_prompt_clear_ids.clear();
            view_state.pending_navigation_guard = None;
            view_state.shortcuts_import_error = None;
        }
        SettingsEvent::WorkspaceChanged(section) => {
            let mut sanitized = section.clone();
            sanitized.max_recent_tabs = sanitized.max_recent_tabs.clamp(5, 200);
            sanitized.tab_min_width = sanitized.tab_min_width.clamp(60, 400);
            sanitized.tab_max_width = sanitized
                .tab_max_width
                .clamp(sanitized.tab_min_width.max(120), 600);
            sanitized.vertical_tabs_width = sanitized.vertical_tabs_width.clamp(160, 480);
            let _ = store.update_builtin(BuiltinModuleId::Workspace, |b| {
                b.workspace = sanitized;
            });
        }
        SettingsEvent::InputAndSearchChanged(section) => {
            let mut sanitized = section.clone();
            sanitized.wheel_scroll_multiplier = if sanitized.wheel_scroll_multiplier.is_finite() {
                sanitized.wheel_scroll_multiplier.clamp(0.25, 5.0)
            } else {
                1.0
            };
            sanitized.mouse_drag_threshold_px = sanitized.mouse_drag_threshold_px.clamp(1, 32);
            sanitized.drag_guard = sanitized.drag_guard.sanitized();
            sanitized.single_click_cooldown_ms = sanitized.single_click_cooldown_ms.min(1000);
            let cooldown = sanitized.single_click_cooldown_ms;
            let _ = store.update_builtin(BuiltinModuleId::InputAndSearch, |b| {
                b.input_and_search = sanitized;
                b.prompts_and_behavior.single_click_cooldown_ms = cooldown;
            });
        }
        SettingsEvent::StorageChanged(section) => {
            let mut sanitized = section.clone();
            sanitized.max_cache_mb = sanitized.max_cache_mb.clamp(64, 1_048_576);
            let _ = store.update_builtin(BuiltinModuleId::Storage, |b| {
                b.storage.cache_dir = sanitized.cache_dir;
                b.storage.max_cache_mb = sanitized.max_cache_mb;
                b.storage.auto_clean_missing_assets = sanitized.auto_clean_missing_assets;
            });
        }
        SettingsEvent::StorageDataRootSwitchRequested {
            mode,
            custom_path,
            existing_entries,
        } => {
            let resolved_entries = if *mode == DataRootMode::Custom && *existing_entries == 0 {
                u32::try_from(probe_existing_entries(custom_path)).unwrap_or(u32::MAX)
            } else {
                *existing_entries
            };
            view_state.pending_storage_migration = Some(StorageMigrationConflict {
                target_mode: *mode,
                target_path: custom_path.clone(),
                existing_entries: resolved_entries,
            });
            view_state.active_modal = Some("storage_migration_conflict".to_owned());
        }
        SettingsEvent::StorageMigrationConfirmed(strategy) => {
            if let Some(conflict) = view_state.pending_storage_migration.take() {
                if let Ok(mode_val) = serde_json::to_value(conflict.target_mode) {
                    let _ = store.set_value("storage.data_root_mode", mode_val);
                }
                let _ = store.update_builtin(BuiltinModuleId::Storage, |b| {
                    b.storage.data_root_mode = conflict.target_mode;
                    if conflict.target_mode == DataRootMode::Custom {
                        b.storage.custom_data_root = conflict.target_path.clone();
                    }
                });
                view_state.soft_restart_deferred = false;
                view_state.soft_restart_applied = false;
                view_state.soft_restart_applied_summary = None;
                view_state.selected_storage_migration_strategy = *strategy;
                view_state.last_storage_migration_strategy = Some(*strategy);
            }
            view_state.active_modal = None;
        }
        SettingsEvent::ShortcutsPresetSelected(preset) => {
            let preset_owned = preset.clone();
            let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                b.shortcuts.active_preset = preset_owned;
            });
            let custom_map = store.builtin().shortcuts.custom_bindings.clone();
            let suppressed_map = store
                .builtin()
                .shortcuts
                .suppressed_default_bindings
                .clone();
            for entry in &mut view_state.shortcuts_runtime.entries {
                let mut effective: Vec<String> = entry
                    .default_bindings
                    .iter()
                    .filter(|binding| {
                        !suppressed_map.get(&entry.command_id).is_some_and(|list| {
                            list.iter().any(|s| s.eq_ignore_ascii_case(binding))
                        })
                    })
                    .cloned()
                    .collect();
                if let Some(custom) = custom_map.get(&entry.command_id) {
                    for binding in custom {
                        if !effective.iter().any(|e| e.eq_ignore_ascii_case(binding)) {
                            effective.push(binding.clone());
                        }
                    }
                }
                entry.effective_bindings = effective;
                entry.overridden = custom_map
                    .get(&entry.command_id)
                    .is_some_and(|list| !list.is_empty())
                    || suppressed_map
                        .get(&entry.command_id)
                        .is_some_and(|list| !list.is_empty());
            }
            view_state.shortcuts_runtime.last_status_message = None;
        }
        SettingsEvent::ShortcutsScopeFilterChanged(scope) => {
            view_state.shortcuts_runtime.scope_filter = scope.clone();
        }
        SettingsEvent::ShortcutsConflictsOnlyToggled(conflicts_only) => {
            view_state.shortcuts_runtime.conflicts_only = *conflicts_only;
        }
        SettingsEvent::ShortcutsSearchQueryChanged(query) => {
            view_state.shortcuts_runtime.search_query = query.clone();
            view_state.shortcuts_search_input = query.clone();
        }
        SettingsEvent::ShortcutsRecordStarted(command_id) => {
            view_state.shortcuts_runtime.recording_command_id = Some(command_id.clone());
            view_state.shortcuts_runtime.recording_buffer.clear();
        }
        SettingsEvent::ShortcutsRecordCancelled => {
            view_state.shortcuts_runtime.recording_command_id = None;
            view_state.shortcuts_runtime.recording_buffer.clear();
        }
        SettingsEvent::ShortcutsBindingSubmitted { command_id, chord } => {
            let trimmed = chord.trim().to_owned();
            if trimmed.is_empty() {
                view_state.shortcuts_runtime.recording_command_id = None;
                return;
            }
            let target_scope = view_state
                .shortcuts_runtime
                .entries
                .iter()
                .find(|e| e.command_id == *command_id)
                .map(|e| e.scope.clone())
                .unwrap_or_else(|| "Global".to_owned());
            let conflicting: Vec<String> = view_state
                .shortcuts_runtime
                .entries
                .iter()
                .filter(|e| {
                    e.command_id != *command_id
                        && (e.scope == target_scope
                            || e.scope == "Global"
                            || target_scope == "Global")
                        && e.effective_bindings
                            .iter()
                            .any(|b| b.eq_ignore_ascii_case(&trimmed))
                })
                .map(|e| e.command_id.clone())
                .collect();
            if !conflicting.is_empty() && store.builtin().shortcuts.confirm_conflict_override {
                view_state.shortcuts_runtime.pending_conflict = Some(PendingShortcutConflict {
                    command_id: command_id.clone(),
                    chord: trimmed,
                    conflicting_commands: conflicting,
                });
                view_state.active_modal = Some("shortcuts_conflict_override".to_owned());
            } else {
                let cmd = command_id.clone();
                let chord_val = trimmed.clone();
                let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                    let list = b.shortcuts.custom_bindings.entry(cmd).or_default();
                    if !list
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(&chord_val))
                    {
                        list.push(chord_val);
                    }
                });
                if let Some(entry) = view_state
                    .shortcuts_runtime
                    .entries
                    .iter_mut()
                    .find(|e| e.command_id == *command_id)
                {
                    if !entry
                        .effective_bindings
                        .iter()
                        .any(|b| b.eq_ignore_ascii_case(&trimmed))
                    {
                        entry.effective_bindings.push(trimmed);
                    }
                    entry.overridden = true;
                }
                view_state.shortcuts_runtime.recording_command_id = None;
                view_state.shortcuts_runtime.recording_buffer.clear();
            }
        }
        SettingsEvent::ShortcutsConflictOverrideConfirmed => {
            if let Some(conflict) = view_state.shortcuts_runtime.pending_conflict.take() {
                let chord_val = conflict.chord.clone();
                let cmd = conflict.command_id.clone();
                let others = conflict.conflicting_commands.clone();
                let others_with_default: Vec<String> = view_state
                    .shortcuts_runtime
                    .entries
                    .iter()
                    .filter(|entry| {
                        others.contains(&entry.command_id)
                            && entry
                                .default_bindings
                                .iter()
                                .any(|b| b.eq_ignore_ascii_case(&chord_val))
                    })
                    .map(|entry| entry.command_id.clone())
                    .collect();
                let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                    for other in &others {
                        if let Some(list) = b.shortcuts.custom_bindings.get_mut(other) {
                            list.retain(|existing| !existing.eq_ignore_ascii_case(&chord_val));
                        }
                    }
                    for other in &others_with_default {
                        let suppressed = b
                            .shortcuts
                            .suppressed_default_bindings
                            .entry(other.clone())
                            .or_default();
                        if !suppressed
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(&chord_val))
                        {
                            suppressed.push(chord_val.clone());
                        }
                    }
                    let list = b.shortcuts.custom_bindings.entry(cmd).or_default();
                    if !list
                        .iter()
                        .any(|existing| existing.eq_ignore_ascii_case(&chord_val))
                    {
                        list.push(chord_val);
                    }
                });
                for entry in &mut view_state.shortcuts_runtime.entries {
                    if others.contains(&entry.command_id) {
                        entry
                            .effective_bindings
                            .retain(|b| !b.eq_ignore_ascii_case(&conflict.chord));
                        entry.conflict_with.retain(|c| c != &conflict.command_id);
                    } else if entry.command_id == conflict.command_id {
                        if !entry
                            .effective_bindings
                            .iter()
                            .any(|b| b.eq_ignore_ascii_case(&conflict.chord))
                        {
                            entry.effective_bindings.push(conflict.chord.clone());
                        }
                        entry.overridden = true;
                        entry.conflict_with.clear();
                    }
                }
                view_state.shortcuts_runtime.recording_command_id = None;
                view_state.shortcuts_runtime.recording_buffer.clear();
                view_state.shortcuts_runtime.last_status_message = None;
            }
            view_state.active_modal = None;
        }
        SettingsEvent::ShortcutsResetDefaultRequested => {
            view_state.active_modal = Some("shortcuts_reset_default".to_owned());
        }
        SettingsEvent::ShortcutsResetDefaultConfirmed => {
            let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                b.shortcuts.active_preset = "default".to_owned();
                b.shortcuts.custom_bindings.clear();
                b.shortcuts.suppressed_default_bindings.clear();
            });
            for entry in &mut view_state.shortcuts_runtime.entries {
                entry.effective_bindings = entry.default_bindings.clone();
                entry.overridden = false;
                entry.conflict_with.clear();
            }
            view_state.shortcuts_runtime.pending_conflict = None;
            view_state.shortcuts_runtime.recording_command_id = None;
            view_state.shortcuts_runtime.last_status_message = None;
            view_state.active_modal = None;
        }
        SettingsEvent::ShortcutsImportJsonRequested(json) => {
            const MAX_SHORTCUTS_IMPORT_JSON_BYTES: usize = 256 * 1024;
            if json.len() > MAX_SHORTCUTS_IMPORT_JSON_BYTES {
                view_state.shortcuts_import_error = Some(format!(
                    "Shortcuts JSON exceeds maximum size of {MAX_SHORTCUTS_IMPORT_JSON_BYTES} bytes"
                ));
            } else if let Err(err) = serde_json::from_str::<Value>(json) {
                view_state.shortcuts_import_error = Some(err.to_string());
            } else {
                view_state.shortcuts_import_error = None;
            }
        }
        SettingsEvent::ShortcutsExportMarkdownRequested
        | SettingsEvent::DiagnosticsOpenLogDirRequested
        | SettingsEvent::DiagnosticsOpenDevToolsRequested
        | SettingsEvent::DiagnosticsExportBundleRequested
        | SettingsEvent::McpRotateTokenRequested
        | SettingsEvent::SystemReopenWelcomeRequested => {}
        SettingsEvent::DiagnosticsChanged(section) => {
            let next = section.clone();
            let _ = store.update_builtin(BuiltinModuleId::Diagnostics, |b| {
                b.diagnostics = next;
            });
        }
        SettingsEvent::McpChanged(section) => {
            let mut next = section.clone();
            // 高危权限与远程暴露只能通过二次确认事件开启，此处防御性保持当前状态避免绕过确认。
            if !store.builtin().mcp.ui_control_enabled {
                next.ui_control_enabled = false;
            }
            if !store.builtin().mcp.admin_enabled {
                next.admin_enabled = false;
            }
            if store.builtin().mcp.transport != McpTransportMode::CrossDeviceHttp
                && next.transport == McpTransportMode::CrossDeviceHttp
            {
                next.transport = store.builtin().mcp.transport;
            }
            let _ = store.update_builtin(BuiltinModuleId::Mcp, |b| {
                b.mcp = next;
            });
        }
        SettingsEvent::McpEnableUiControlRequested => {
            view_state.active_modal = Some("mcp_enable_ui_control".to_owned());
        }
        SettingsEvent::McpEnableUiControlConfirmed => {
            let _ = store.update_builtin(BuiltinModuleId::Mcp, |b| {
                b.mcp.ui_control_enabled = true;
            });
            view_state.mcp_runtime.last_status_message =
                Some("UI control capability enabled".to_owned());
            view_state.active_modal = None;
        }
        SettingsEvent::McpEnableRemoteExposureRequested => {
            view_state.active_modal = Some("mcp_enable_remote_exposure".to_owned());
        }
        SettingsEvent::McpEnableRemoteExposureConfirmed => {
            let _ = store.update_builtin(BuiltinModuleId::Mcp, |b| {
                b.mcp.transport = McpTransportMode::CrossDeviceHttp;
                b.mcp.require_token_on_loopback = true;
            });
            view_state.mcp_runtime.last_status_message =
                Some("Cross-device HTTP transport enabled".to_owned());
            view_state.active_modal = None;
        }
        SettingsEvent::SystemAndPermissionsChanged(section) => {
            let next = section.clone();
            let _ = store.update_builtin(BuiltinModuleId::SystemAndPermissions, |b| {
                b.system_and_permissions = next;
            });
        }
        SettingsEvent::SystemPermissionToggled {
            permission_id,
            granted,
        } => {
            let pid = permission_id.clone();
            let g = *granted;
            let _ = store.update_builtin(BuiltinModuleId::SystemAndPermissions, |b| {
                b.system_and_permissions.granted_permissions.insert(pid, g);
            });
            if let Some(perm) = view_state
                .system_integration_runtime
                .permissions
                .iter_mut()
                .find(|p| p.id == *permission_id)
            {
                perm.granted = *granted;
            }
        }
        SettingsEvent::ResetTargetSelectionToggled {
            target_id,
            selected,
        } => {
            if *selected {
                view_state
                    .reset_runtime
                    .selected_target_ids
                    .insert(target_id.clone());
            } else {
                view_state
                    .reset_runtime
                    .selected_target_ids
                    .remove(target_id);
            }
        }
        SettingsEvent::ResetPresetRequested(preset) => {
            let plan = view_state.reset_runtime.plan_preset(*preset);
            if plan.is_empty() {
                view_state.reset_runtime.last_status_notice =
                    Some(crate::reset::ResetStatusNotice::NoPresetTargets);
                view_state.reset_runtime.last_status_message = None;
            } else if ResetRuntimeState::plan_requires_confirmation(&plan) {
                let ids: Vec<String> = plan.targets.iter().map(|t| t.id.clone()).collect();
                view_state.open_reset_targets_confirm(
                    ids,
                    plan.requires_irreversible_ack,
                    Some(preset.as_str().to_owned()),
                );
            } else {
                // 安全预设 / 无需确认的计划直接执行并回写报告（G2 BG-07）。
                let (report, pending_plan) = execute_safe_reset_plan(&plan, store);
                view_state.reset_runtime.last_status_notice = None;
                view_state.reset_runtime.last_status_message = None;
                view_state.reset_runtime.last_report = Some(report);
                view_state.reset_runtime.last_pending_plan = pending_plan;
            }
        }
        SettingsEvent::ResetTargetsRequested(target_ids) => {
            let plan = view_state.reset_runtime.registry.plan_targets(target_ids);
            if plan.is_empty() {
                view_state.reset_runtime.last_status_notice =
                    Some(crate::reset::ResetStatusNotice::NoTargetsSelected);
                view_state.reset_runtime.last_status_message = None;
            } else if ResetRuntimeState::plan_requires_confirmation(&plan) {
                let ids: Vec<String> = plan.targets.iter().map(|t| t.id.clone()).collect();
                view_state.open_reset_targets_confirm(
                    ids,
                    plan.requires_irreversible_ack,
                    Some("custom".to_owned()),
                );
            } else {
                let (report, pending_plan) = execute_safe_reset_plan(&plan, store);
                view_state.reset_runtime.last_status_notice = None;
                view_state.reset_runtime.last_status_message = None;
                view_state.reset_runtime.last_report = Some(report);
                view_state.reset_runtime.last_pending_plan = pending_plan;
            }
        }
        SettingsEvent::ResetIrreversibleAckToggled(acked) => {
            if let Some(pending) = view_state.reset_runtime.pending_confirmation.as_mut() {
                pending.irreversible_acked = *acked;
            }
        }
        SettingsEvent::ResetTargetsConfirmed(_target_ids) => {
            if let Some(pending) = view_state.reset_runtime.pending_confirmation.as_ref()
                && pending.requires_irreversible_ack
                && !pending.irreversible_acked
            {
                // 安全门禁：未勾选「我已知晓此操作不可恢复」前禁止确认并保持弹窗打开。
                return;
            }
            view_state.close_modal();
        }
        SettingsEvent::ResetTargetsExecuted {
            report,
            pending_plan,
        } => {
            view_state.reset_runtime.last_status_notice = None;
            view_state.reset_runtime.last_status_message = None;
            view_state.reset_runtime.last_report = Some(report.clone());
            view_state.reset_runtime.last_pending_plan = pending_plan.clone();
            if view_state.is_reset_targets_confirm_open() {
                view_state.close_modal();
            }
        }
        SettingsEvent::RecentAccentColorRemoved { index } => {
            let previous = store.builtin().appearance.recent_accent_colors.clone();
            if store_remove_recent_accent_color(store, *index).is_some() {
                view_state.last_deleted_recent_accent_colors = Some(previous);
            }
        }
        SettingsEvent::RecentAccentColorsCleared => {
            let previous = store_clear_recent_accent_colors(store);
            if !previous.is_empty() {
                view_state.last_deleted_recent_accent_colors = Some(previous);
            }
        }
        SettingsEvent::RecentAccentColorsRestored(colors) => {
            store_restore_recent_accent_colors(store, colors);
            view_state.last_deleted_recent_accent_colors = None;
        }
        SettingsEvent::RecentPictureRemoved { index } => {
            let previous = crate::state::store_background_settings(store).recent_pictures;
            if store_remove_recent_picture(store, *index).is_some() {
                view_state.last_deleted_recent_pictures = Some(previous);
            }
        }
        SettingsEvent::RecentPicturesCleared => {
            let previous = store_clear_recent_pictures(store);
            if !previous.is_empty() {
                view_state.last_deleted_recent_pictures = Some(previous);
            }
        }
        SettingsEvent::RecentPicturesRestored(pictures) => {
            store_restore_recent_pictures(store, pictures);
            view_state.last_deleted_recent_pictures = None;
        }
        SettingsEvent::ShortcutsBindingRemoved { command_id, chord } => {
            let cmd = command_id.clone();
            let chord_val = chord.trim().to_owned();
            if !chord_val.is_empty() {
                let is_default = view_state
                    .shortcuts_runtime
                    .entries
                    .iter()
                    .find(|e| e.command_id == cmd)
                    .is_some_and(|e| {
                        e.default_bindings
                            .iter()
                            .any(|b| b.eq_ignore_ascii_case(&chord_val))
                    });
                let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                    if let Some(list) = b.shortcuts.custom_bindings.get_mut(&cmd) {
                        list.retain(|existing| !existing.eq_ignore_ascii_case(&chord_val));
                        if list.is_empty() {
                            b.shortcuts.custom_bindings.remove(&cmd);
                        }
                    }
                    if is_default {
                        let suppressed = b
                            .shortcuts
                            .suppressed_default_bindings
                            .entry(cmd.clone())
                            .or_default();
                        if !suppressed
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(&chord_val))
                        {
                            suppressed.push(chord_val.clone());
                        }
                    }
                });
                if let Some(entry) = view_state
                    .shortcuts_runtime
                    .entries
                    .iter_mut()
                    .find(|e| e.command_id == *command_id)
                {
                    entry
                        .effective_bindings
                        .retain(|b| !b.eq_ignore_ascii_case(&chord_val));
                    entry.overridden = true;
                }
            }
        }
        SettingsEvent::ShortcutsCommandResetDefault(command_id) => {
            let cmd = command_id.clone();
            let _ = store.update_builtin(BuiltinModuleId::Shortcuts, |b| {
                b.shortcuts.custom_bindings.remove(&cmd);
                b.shortcuts.suppressed_default_bindings.remove(&cmd);
            });
            if let Some(entry) = view_state
                .shortcuts_runtime
                .entries
                .iter_mut()
                .find(|e| e.command_id == *command_id)
            {
                entry.effective_bindings = entry.default_bindings.clone();
                entry.overridden = false;
                entry.conflict_with.clear();
            }
        }
        SettingsEvent::ShortcutsImportModalOpened => {
            view_state.open_shortcuts_import_modal();
        }
        SettingsEvent::ShortcutsImportJsonDraftChanged(text) => {
            view_state.shortcuts_import_json_input = text.clone();
            view_state.shortcuts_import_error = None;
        }
        SettingsEvent::UnknownFieldsDismissed => {
            // 仅本会话延后提示，严禁调用 store.unknown_fields_mut().acknowledge_warning()（G2 BG-04）。
            view_state.unknown_fields_acknowledged = true;
            view_state.active_modal = None;
        }
        SettingsEvent::PromptClearAllRequested { prompt_ids } => {
            view_state.open_prompt_clear_all_confirm(prompt_ids.clone());
        }
        SettingsEvent::PromptClearAllConfirmed => {
            let ids = std::mem::take(&mut view_state.pending_prompt_clear_ids);
            let mut snapshot = Vec::new();
            for prompt_id in &ids {
                if let Some(action) = view_state.session_prompt_decisions.forget(prompt_id) {
                    snapshot.push((
                        prompt_id.clone(),
                        action,
                        PromptSuppressionScope::SessionOnly,
                    ));
                }
            }
            let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                for prompt_id in &ids {
                    if let Some(action) = b
                        .prompts_and_behavior
                        .remembered_decisions
                        .remove(prompt_id)
                    {
                        snapshot.push((
                            prompt_id.clone(),
                            action,
                            PromptSuppressionScope::Persistent,
                        ));
                    }
                    if prompt_id == PROMPT_ID_WINDOW_CLOSE {
                        b.prompts_and_behavior.window_close_policy = WindowClosePolicy::Ask;
                    }
                }
            });
            view_state.last_cleared_prompt_decisions = snapshot;
            view_state.active_modal = None;
        }
        SettingsEvent::PromptClearAllUndoRequested => {
            let snapshot = std::mem::take(&mut view_state.last_cleared_prompt_decisions);
            for (prompt_id, action_id, scope) in snapshot {
                if scope == PromptSuppressionScope::SessionOnly {
                    let _ = view_state
                        .session_prompt_decisions
                        .remember_with_scope(prompt_id, action_id, scope);
                } else {
                    let _ = store.update_builtin(BuiltinModuleId::PromptsAndBehavior, |b| {
                        if prompt_id == PROMPT_ID_WINDOW_CLOSE {
                            b.prompts_and_behavior.window_close_policy = match action_id.as_str() {
                                PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY => {
                                    WindowClosePolicy::MinimizeToTray
                                }
                                PROMPT_ACTION_WINDOW_CLOSE_EXIT => WindowClosePolicy::Exit,
                                _ => WindowClosePolicy::Ask,
                            };
                        }
                        b.prompts_and_behavior
                            .remembered_decisions
                            .insert(prompt_id, action_id);
                    });
                }
            }
        }
        SettingsEvent::McpEnableAdminRequested => {
            view_state.open_mcp_admin_confirm();
        }
        SettingsEvent::McpEnableAdminConfirmed => {
            let _ = store.update_builtin(BuiltinModuleId::Mcp, |b| {
                b.mcp.admin_enabled = true;
            });
            view_state.active_modal = None;
        }
        SettingsEvent::UpdateCancelConfirmRequested => {
            view_state.open_update_cancel_confirm();
        }
        SettingsEvent::UpdateCancelConfirmed => {
            view_state.active_modal = None;
        }
        SettingsEvent::NavigationGuardStay => {
            view_state.pending_navigation_guard = None;
            view_state.active_modal = None;
        }
        SettingsEvent::NavigationGuardDiscardAndLeave => {
            if let Some(guard) = view_state.pending_navigation_guard.take() {
                if guard.has_network_draft {
                    view_state.network_draft.is_dirty = false;
                    view_state.network_save_error = None;
                    view_state.clear_deleted_mirror_rules();
                    view_state.mirror_hosts_inputs.clear();
                }
                if guard.has_install_pending {
                    view_state.install_artifacts.discard_pending();
                }
                view_state.active_modal = None;
                view_state.navigate_to(guard.target_module, guard.target_subpage);
            } else {
                view_state.active_modal = None;
            }
        }
        SettingsEvent::NavigationGuardSaveAndLeave => {
            if let Some(guard) = view_state.pending_navigation_guard.take() {
                if guard.has_network_draft {
                    crate::state::store_sync_network_section(store, &view_state.network_draft);
                    view_state.network_draft.is_dirty = false;
                    view_state.network_save_error = None;
                    view_state.clear_deleted_mirror_rules();
                    view_state.mirror_hosts_inputs.clear();
                }
                if guard.has_install_pending && !view_state.install_artifacts.is_read_only() {
                    let operations = view_state.install_artifacts.pending_operations_vec();
                    if !operations.is_empty() {
                        view_state.install_artifacts.phase = InstallArtifactsPhase::Applying;
                        view_state.install_artifacts.last_message = None;
                        view_state.install_artifacts.discard_pending();
                    }
                }
                view_state.active_modal = None;
                view_state.navigate_to(guard.target_module, guard.target_subpage);
            } else {
                view_state.active_modal = None;
            }
        }
        SettingsEvent::StorageMigrationStrategySelected(strategy) => {
            view_state.selected_storage_migration_strategy = *strategy;
        }
    }
}

/// 纯内存执行无需确认的安全重置/清理计划（G2 BG-07）。
fn execute_safe_reset_plan(
    plan: &unbound_settings_core::maintenance::ResetTargetPlan,
    store: &mut SettingsStore,
) -> (ResetExecutionReport, Option<PendingResetPlan>) {
    use unbound_settings_core::maintenance::{
        RESET_TARGET_SETTINGS_ALL, ResetExecutionPhase, ResetTargetOutcome, ResetTargetStatus,
        execute_settings_all_target,
    };
    let mut sorted_targets = plan.targets.clone();
    sorted_targets.sort_by_key(|target| target.phase);
    let mut report = ResetExecutionReport::new();
    let mut deferred_ids = Vec::new();
    for target in &sorted_targets {
        if target.phase.requires_restart() {
            deferred_ids.push(target.id.clone());
            report.push(ResetTargetOutcome {
                target_id: target.id.clone(),
                phase: target.phase,
                status: ResetTargetStatus::DeferredToRestart,
            });
        } else if target.id == RESET_TARGET_SETTINGS_ALL {
            report.push(execute_settings_all_target(store));
        } else {
            report.push(ResetTargetOutcome {
                target_id: target.id.clone(),
                phase: target.phase,
                status: ResetTargetStatus::Succeeded,
            });
        }
    }
    for unknown_id in &plan.unknown_ids {
        report.push(ResetTargetOutcome {
            target_id: unknown_id.clone(),
            phase: ResetExecutionPhase::LiveHot,
            status: ResetTargetStatus::Failed {
                reason: format!("unknown reset target: {unknown_id}"),
            },
        });
    }
    let pending_plan = if deferred_ids.is_empty() {
        None
    } else {
        Some(PendingResetPlan::new(0, deferred_ids, false))
    };
    (report, pending_plan)
}

/// 将 [`SettingsStore`] 中的主题、强调色、窗口后景材质与效果强度、界面缩放、动效速度、
/// 减弱动态效果与平滑滚动统一同步到 [`unbound_app::AppContext`]，作为框架级标准同步入口。
pub fn apply_settings_to_context(
    store: &SettingsStore,
    ctx: &mut unbound_app::AppContext,
    system_dark: bool,
    system_accent: Option<unbound_math::Color>,
) {
    let theme_pref = store_theme_preference(store);
    ctx.follow_system_theme = theme_pref == ThemePreference::System;
    ctx.theme = store_effective_theme_kind(store, system_dark);
    match store_accent_mode(store) {
        AccentMode::System => {
            ctx.set_system_accent(system_accent);
        }
        AccentMode::Brand(brand) => {
            ctx.set_theme_preset(ctx.preset, brand);
            ctx.set_system_accent(None);
        }
        AccentMode::Custom(rgb) => {
            ctx.set_system_accent(Some(unbound_math::Color::from_hex(rgb & 0x00FF_FFFF)));
        }
    }
    let target_backdrop =
        store_effective_window_backdrop(store, ctx.theme, ctx.transparency_enabled());
    ctx.set_surface_style(store_surface_style(store));
    ctx.set_corner_settings(store_corner_settings(store));
    ctx.set_tab_sizing(store_tab_sizing(store));
    let outline_focus = store_outline_focus_settings(store);
    ctx.set_outline_settings(outline_focus.to_theme_outline());
    ctx.set_focus_visual_policy(outline_focus.effective_focus_visual_policy());
    ctx.set_backdrop(Some(target_backdrop));
    ctx.set_backdrop_strength(store_effective_backdrop_strength(store));
    let _ = ctx.set_ui_scale(store_clamped_ui_scale(store));
    let font = store_font_settings(store);
    ctx.set_ui_font_family(font.ui_font_family.clone());
    ctx.set_cjk_font_family(font.cjk_font_family.clone());
    ctx.set_mono_font_family(font.mono_font_family.clone());
    let _ = ctx.set_font_scale(font.clamped_scale());
    ctx.set_frame_pacing_config(store_frame_pacing_config(store));
    ctx.apply_motion_settings(&store_motion_settings(store));
    ctx.set_background_settings(crate::state::store_background_settings(store));
    ctx.apply_loading_feedback_settings(&store_loading_feedback(store));
    ctx.set_single_click_cooldown_ms(
        store
            .builtin()
            .prompts_and_behavior
            .single_click_cooldown_ms,
    );
    ctx.set_drag_guard_config(crate::state::store_drag_guard_config(store));
    ctx.set_devtools_policy(store_devtools_policy(store));
    let _ = ctx.set_date_time_format_settings(store_date_time_format_settings(store));
}

#[cfg(test)]
mod guidance_pulse_tests {
    use super::*;
    use unbound_widgets::{FocusPulseDismissReason, TargetAnchorRegistry};

    #[test]
    fn navigation_intent_arms_focus_pulse_and_dismisses_on_timeout() {
        let mut store = SettingsStore::default();
        let mut view = SettingsViewState::default();
        let intent = SettingsNavigationIntent::NavigateSettingsPage {
            module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Display),
            subpage_id: Some("advanced".to_owned()),
            section_id: Some("display.scale".to_owned()),
            item_id: "display.ui_scale".to_owned(),
        };

        apply_event(
            &mut store,
            &mut view,
            &SettingsEvent::NavigationIntent(intent),
        );

        assert_eq!(
            view.highlighted_item_id.as_deref(),
            Some("display.ui_scale")
        );
        assert_eq!(
            view.pending_scroll_target.as_deref(),
            Some("display.ui_scale")
        );
        assert_eq!(
            view.pending_expand_section.as_deref(),
            Some("display.scale")
        );
        assert!(view.expanded_sections.contains("display.scale"));
        assert!(view.focus_pulse.is_armed());
        assert_eq!(view.focus_pulse.target_id(), Some("display.ui_scale"));
        assert!(!view.focus_pulse.is_active());

        // 锚点矩形未就绪前不消耗时长
        assert!(!view.tick_focus_pulse(1.0));
        assert!(view.focus_pulse.is_armed());

        // 锚点矩形就绪后启动，播完 1.8s 自动消退并清除高亮
        let mut anchors = TargetAnchorRegistry::new();
        anchors.register("display.ui_scale", Rect::new(20.0, 80.0, 240.0, 48.0));
        assert!(view.focus_pulse.start_if_ready(&anchors).is_some());
        assert!(view.tick_focus_pulse(1.0));
        assert!(view.highlighted_item_id.is_some());
        assert!(!view.tick_focus_pulse(1.0));
        assert_eq!(view.highlighted_item_id, None);
        assert_eq!(
            view.focus_pulse.last_dismiss_reason(),
            Some(FocusPulseDismissReason::Timeout)
        );
    }

    #[test]
    fn focus_pulse_dismisses_on_target_interaction_and_route_switch() {
        let mut view = SettingsViewState::default();
        view.navigate_to(
            SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            None,
        );
        view.highlighted_item_id = Some("appearance.theme".to_owned());
        view.arm_focus_pulse("appearance.theme");

        // 无关目标交互不会清除
        assert!(!view.notify_target_interacted("appearance.accent"));
        assert!(view.focus_pulse.is_armed());

        // 交互目标控件立即消退
        assert!(view.notify_target_interacted("appearance.theme"));
        assert!(!view.focus_pulse.is_armed());
        assert_eq!(view.highlighted_item_id, None);
        assert_eq!(
            view.focus_pulse.last_dismiss_reason(),
            Some(FocusPulseDismissReason::TargetInteraction)
        );

        // 切换子页立即消退
        view.highlighted_item_id = Some("appearance.corner".to_owned());
        view.arm_focus_pulse("appearance.corner");
        view.push_subpage("detail");
        assert!(!view.focus_pulse.is_armed());
        assert_eq!(view.highlighted_item_id, None);
        assert_eq!(
            view.focus_pulse.last_dismiss_reason(),
            Some(FocusPulseDismissReason::RouteChanged)
        );

        // 切换模块立即消退
        view.highlighted_item_id = Some("appearance.detail_opt".to_owned());
        view.arm_focus_pulse("appearance.detail_opt");
        view.navigate_to(
            SettingsModuleId::Builtin(BuiltinSettingsModule::Display),
            None,
        );
        assert!(!view.focus_pulse.is_armed());
        assert_eq!(view.highlighted_item_id, None);
        assert_eq!(
            view.focus_pulse.last_dismiss_reason(),
            Some(FocusPulseDismissReason::RouteChanged)
        );
    }
}

#[cfg(test)]
mod background_context_sync_tests {
    use super::*;

    #[test]
    fn apply_settings_to_context_syncs_live_motion_background_settings() {
        let mut store = SettingsStore::new();
        let mut bg = crate::state::store_background_settings(&store);
        bg.mode = unbound_theme::BackgroundMode::LiveMotion;
        bg.opacity = 0.75;
        bg.live_motion.preset_id = "neural_topology".to_owned();
        store_set_background_settings(&mut store, &bg);

        let mut ctx = unbound_app::AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        apply_settings_to_context(&store, &mut ctx, true, None);

        let synced = ctx.background_settings();
        assert_eq!(synced.mode, unbound_theme::BackgroundMode::LiveMotion);
        assert!((synced.opacity - 0.75).abs() < 1e-4);
        assert_eq!(synced.live_motion.preset_id, "neural_topology");
        assert!(ctx.is_animation_requested());
    }
}
