//! 设置系统强类型事件流、视图状态与纯函数状态归约器。
//!
//! 严格遵循 ADR-0062 状态持久化红线：
//! - 所有 [`ScrollableArea`] 均显式声明 `ScrollPersistence::Persist(PersistKey)`；
//! - 所有文件选择、网络探针与更新下载/重启操作仅发射意图事件，框架核心零磁盘 I/O 与零阻塞对话框。

use std::collections::{BTreeMap, BTreeSet};

use unbound_anim::MotionPolicy;
use unbound_input::FocusVisualPolicy;
use unbound_math::Rect;
use unbound_math::corner::{CORNER_N_MAX, CORNER_N_MIN, CORNER_N_ROUND};
use unbound_theme::{
    BackgroundSettings, CornerPreset, CornerRadiusScale, DEFAULT_LOADING_FEEDBACK_DELAY_MS,
    DEFAULT_OUTLINE_OUTSET_GAP, DEFAULT_OUTLINE_PRIMARY_WIDTH, DEFAULT_TAB_FIXED_WIDTH,
    DateTimeFormatSettings, FontSettings, LoadingFeedbackSettings, MAX_APP_ZOOM, MIN_APP_ZOOM,
    MotionSettings, SurfaceStyle, TabSizingSettings, TabWidthModePreference, ThemePreference,
};
use unbound_widgets::{
    PageTransitionState, PageTransitionTransform, PersistKey, ReorderableListController,
    ScrollPersistence, ScrollableArea, TransitionMode,
};

use unbound_app::prompt_decisions::PromptSuppressionScope;
use unbound_app::{DevToolsPolicy, const_fnv1a_hash};
use unbound_platform::FramePacingConfig;

use super::module::{BuiltinSettingsModule, SettingsModuleId, SettingsRegistry};
use super::reorder::SettingsSidebarReorderState;
use super::search::SettingsSearchHit;
use super::state::{
    AccentMode, BackdropPreferenceKind, DEFAULT_BACKDROP_STRENGTH,
    INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS, InstallArtifactOperation, InstallArtifactsPhase,
    MirrorRuleView, NetworkProfileMode, NetworkSettingsState, SettingsState, UpdateChannel,
    sanitize_backdrop_strength, sanitize_frame_pacing_config,
};

/// 侧边导航栏滚动区的稳定持久化语义键（ADR-0062）。
pub const NAV_SCROLL_PERSIST_KEY: &str = "settings_system.nav_scroll";

/// 设置主内容区滚动区的稳定持久化语义键（ADR-0062）。
pub const CONTENT_SCROLL_PERSIST_KEY: &str = "settings_system.content_scroll";

/// 全页搜索结果滚动区的稳定持久化语义键（ADR-0062）。
pub const FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY: &str = "settings_system.search_results_scroll";

/// 默认展开的核心设置折叠卡标识列表。
pub const DEFAULT_EXPANDED_SECTIONS: [&str; 7] = [
    "appearance.theme",
    "appearance.accent",
    "appearance.corner_system",
    "background.mode",
    "display.scale",
    "display.frame_pacing",
    "motion.effects",
];

/// 设置系统对外发射的强类型事件流。
///
/// 严格区分两类变体：
/// 1. **纯内存状态归约变体**：宿主可直接调用 [`apply_event`] 确定性更新 [`SettingsState`]；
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
    BackdropChanged(BackdropPreferenceKind),
    /// 拖动连续滑块调整窗口后景效果强度（自动规范化到 `0.0..=1.0`，非有限值回退 `1.0`）。
    BackdropStrengthChanged(f32),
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
    /// 变更更新偏好配置（发布通道、自动检查开关、退出时自动应用）。
    UpdateSettingsChanged {
        /// 目标发布通道。
        channel: UpdateChannel,
        /// 是否自动检查更新。
        auto_check: bool,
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

/// 设置页面交互与视图瞬态状态。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsViewState {
    /// 当前激活的设置模块。
    pub active_module: SettingsModuleId,
    /// 当前模块下的面包屑钻入子页面栈（栈顶为当前子页面）。
    pub subpage_stack: Vec<String>,
    /// 全局搜索框当前输入文本。
    pub search_query: String,
    /// 搜索联想结果浮层是否展开。
    pub search_dropdown_open: bool,
    /// 搜索下拉浮层当前键盘高亮行索引（`ArrowDown` / `ArrowUp` 切换，`Enter` 激活）。
    pub search_highlighted_index: Option<usize>,
    /// 搜索跳转后的高亮定位目标设置项 ID。
    pub highlighted_item_id: Option<String>,
    /// 当前处于展开状态的折叠分组卡片标识集合。
    pub expanded_sections: BTreeSet<String>,
    /// 自定义强调色十六进制输入框缓冲文本。
    pub hex_input: String,
    /// 自定义背景纯色十六进制输入框缓冲文本。
    pub bg_hex_input: String,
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
    /// 右侧设置内容面板滚动区（显式声明 ADR-0062 持久化键）。
    pub content_scroll: ScrollableArea,
    /// 全页搜索结果面板滚动区（显式声明 ADR-0062 持久化键）。
    pub search_results_scroll: ScrollableArea,
    /// 历史页面转场状态机字段（保留以维持下游结构体兼容；内容区转场现由 `content_transition_host` 统一自动托管）。
    pub page_transition: PageTransitionState,
    /// 标记已请求清空搜索框文本，待下一帧 `sync_text_inputs` 同步回写 `WidgetStateStore`。
    pub(crate) search_clear_pending: bool,
    /// 窄窗口折叠导航抽屉当前是否展开。
    pub nav_drawer_open: bool,
    /// 圆角系统自定义超椭圆曲率滑块的最新瞬态值缓冲。
    pub corner_custom_n_input: f32,
    /// 外框与焦点主宽度滑块的最新瞬态值缓冲。
    pub outline_primary_width_input: f32,
    /// 外框与焦点外扩贴合间距滑块的最新瞬态值缓冲。
    pub outline_outset_gap_input: f32,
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
            ScrollPersistence::Persist(PersistKey::new(CONTENT_SCROLL_PERSIST_KEY)),
        );
        let search_results_scroll = ScrollableArea::vertical(
            const_fnv1a_hash(FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY, 0, 0),
            Rect::ZERO,
            0.0,
            ScrollPersistence::Persist(PersistKey::new(FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY)),
        );
        let initial_module = SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance);
        let initial_route_id = compute_settings_route_id(&initial_module, &[]);
        let page_transition =
            PageTransitionState::new(initial_route_id).with_mode(TransitionMode::SingleEnter);
        Self {
            active_module: initial_module,
            subpage_stack: Vec::new(),
            search_query: String::new(),
            search_dropdown_open: false,
            search_highlighted_index: None,
            highlighted_item_id: None,
            expanded_sections,
            hex_input: String::new(),
            bg_hex_input: String::new(),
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
        }
    }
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

    /// 向当前模块的面包屑栈压入子页面（忽略空白字符串，且不重复压入相同栈顶）；
    /// 页面转场由 `content_transition_host` 基于路由 `active_page_id` 自动托管。
    pub fn push_subpage(&mut self, subpage_id: impl Into<String>) {
        let id = subpage_id.into();
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.subpage_stack.last().map(String::as_str) == Some(trimmed) {
            return;
        }
        self.subpage_stack.push(trimmed.to_owned());
    }

    /// 弹出当前最深层子页面并返回其标识；若已处于模块顶层则返回 `None`。
    pub fn pop_subpage(&mut self) -> Option<String> {
        self.subpage_stack.pop()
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
        self.subpage_stack.truncate(segment_index);
        true
    }

    /// 导航至指定模块及可选子页面，自动重置原有面包屑栈。
    pub fn navigate_to(
        &mut self,
        module_id: impl Into<SettingsModuleId>,
        subpage_id: Option<String>,
    ) {
        let target_module = module_id.into();
        let target_subpage = subpage_id
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        self.active_module = target_module;
        self.subpage_stack.clear();
        self.nav_drawer_open = false;
        if let Some(subpage) = target_subpage {
            self.subpage_stack.push(subpage);
        }
    }

    /// 清空全局搜索查询、重置键盘高亮索引并收起搜索浮层，同时标记同步清空输入框缓冲。
    pub fn clear_search(&mut self) {
        self.search_query.clear();
        self.search_dropdown_open = false;
        self.search_highlighted_index = None;
        self.search_clear_pending = true;
    }

    /// 根据搜索命中项执行跳转、设置高亮目标并清空/收起搜索状态。
    pub fn navigate_to_hit(&mut self, hit: &SettingsSearchHit) {
        self.navigate_to(hit.module_id.clone(), hit.subpage_id.clone());
        self.highlighted_item_id = Some(hit.item_id.clone());
        self.clear_search();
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
    pub fn try_trigger_install_artifacts_refresh(
        &mut self,
        state: &SettingsState,
        now_ms: u64,
        debounce_ms: u64,
    ) -> bool {
        if !state.install_artifacts.is_available() || state.install_artifacts.phase.is_busy() {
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
        state: &SettingsState,
        registry: &SettingsRegistry,
        now_ms: u64,
    ) -> Option<SettingsEvent> {
        let on_installation = registry
            .module_contains_builtin(&self.active_module, BuiltinSettingsModule::Installation)
            && state.install_artifacts.is_available();
        let entered = on_installation && !self.was_on_installation_module;
        self.was_on_installation_module = on_installation;
        if entered
            && self.try_trigger_install_artifacts_refresh(
                state,
                now_ms,
                INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS,
            )
        {
            Some(SettingsEvent::InstallArtifactRefresh)
        } else {
            None
        }
    }
}

/// 纯函数状态归约器：将 [`SettingsEvent`] 确定性地应用到 [`SettingsState`]。
pub fn apply_event(state: &mut SettingsState, event: &SettingsEvent) {
    match event {
        SettingsEvent::ThemeChanged(theme) => {
            state.appearance.theme = *theme;
        }
        SettingsEvent::SurfaceStyleChanged(style) => {
            state.appearance.surface_style = *style;
        }
        SettingsEvent::CornerPresetChanged(preset) => {
            state.appearance.corner.preset = *preset;
        }
        SettingsEvent::CornerRadiusScaleChanged(scale) => {
            state.appearance.corner.radius_scale = *scale;
        }
        SettingsEvent::CornerCustomNChanged(n) => {
            let clamped = if n.is_finite() {
                n.clamp(CORNER_N_MIN, CORNER_N_MAX)
            } else {
                CORNER_N_ROUND
            };
            state.appearance.corner.preset = CornerPreset::Custom;
            state.appearance.corner.custom_n = clamped;
        }
        SettingsEvent::OutlinePrimaryWidthChanged(width) => {
            let mut next = state.appearance.outline_focus;
            next.primary_width = *width;
            state.appearance.outline_focus.primary_width = next.clamped_primary_width();
        }
        SettingsEvent::OutlineOutsetGapChanged(gap) => {
            let mut next = state.appearance.outline_focus;
            next.outset_gap = *gap;
            state.appearance.outline_focus.outset_gap = next.clamped_outset_gap();
        }
        SettingsEvent::FocusVisualPolicyChanged(policy) => {
            let mut next = state.appearance.outline_focus;
            next.focus_visual_policy = *policy;
            state.appearance.outline_focus.focus_visual_policy =
                next.effective_focus_visual_policy();
        }
        SettingsEvent::AccentModeChanged(mode) => {
            state.appearance.accent_mode = *mode;
            if let AccentMode::Custom(rgb) = mode {
                state.appearance.push_recent_accent(*rgb);
            }
        }
        SettingsEvent::BackdropChanged(backdrop) => {
            state.appearance.backdrop = *backdrop;
        }
        SettingsEvent::BackdropStrengthChanged(strength) => {
            state.appearance.backdrop_strength = sanitize_backdrop_strength(*strength);
        }
        SettingsEvent::ShowAccentOnTitleBarChanged(show) => {
            state.appearance.show_accent_on_title_bar = *show;
        }
        SettingsEvent::TabWidthModeChanged(mode) => {
            state.appearance.tab_sizing.mode = *mode;
            state.appearance.tab_sizing.sanitize();
        }
        SettingsEvent::TabFixedWidthChanged(width) => {
            state.appearance.tab_sizing.fixed_width = *width;
            state.appearance.tab_sizing.sanitize();
        }
        SettingsEvent::TabSizingChanged(sizing) => {
            state.appearance.tab_sizing = sizing.sanitized();
        }
        SettingsEvent::BackgroundChanged(background) => {
            state.background = background.clone();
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
        | SettingsEvent::DevToolsOpenRequested
        | SettingsEvent::ModuleNavigated { .. } => {}
        SettingsEvent::PromptDecisionChanged {
            prompt_id,
            action_id,
            scope,
        } => {
            let _ = state
                .prompts_and_behavior
                .prompt_decisions
                .remember_with_scope(prompt_id.clone(), action_id.clone(), *scope);
        }
        SettingsEvent::PromptDecisionForgotten(prompt_id) => {
            state
                .prompts_and_behavior
                .prompt_decisions
                .forget(prompt_id);
        }
        SettingsEvent::PromptDecisionsCleared { prompt_ids } => {
            for prompt_id in prompt_ids {
                state
                    .prompts_and_behavior
                    .prompt_decisions
                    .forget(prompt_id);
            }
        }
        SettingsEvent::WindowCloseBehaviorChanged(action) => {
            let _ = state
                .prompts_and_behavior
                .prompt_decisions
                .set_window_close_action(action.as_deref());
        }
        SettingsEvent::DevToolsPolicyChanged(policy) => {
            state.prompts_and_behavior.devtools_policy = *policy;
        }
        SettingsEvent::UiScaleChanged(scale) => {
            state.display.ui_scale = if scale.is_finite() {
                scale.clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
            } else {
                1.0
            };
        }
        SettingsEvent::FontChanged(font) => {
            state.display.font = font.clone();
        }
        SettingsEvent::FramePacingChanged(config) => {
            state.display.frame_pacing = sanitize_frame_pacing_config(*config);
        }
        SettingsEvent::LocaleChanged(tag) => {
            let trimmed = tag.trim();
            if !trimmed.is_empty() {
                state.language.locale_tag = trimmed.to_owned();
            }
        }
        SettingsEvent::DateTimeFormatChanged(date_time) => {
            state.language.date_time = *date_time;
        }
        SettingsEvent::MotionChanged(motion) => {
            state.motion = motion.clone();
        }
        SettingsEvent::LoadingFeedbackChanged(loading_feedback) => {
            state.prompts_and_behavior.loading_feedback = loading_feedback.normalized();
        }
        SettingsEvent::UpdateSettingsChanged {
            channel,
            auto_check,
            apply_on_exit,
        } => {
            state.updates.channel = channel.clone();
            state.updates.auto_check = *auto_check;
            state.updates.apply_on_exit = *apply_on_exit;
        }
        SettingsEvent::UpdateReleaseNotesToggled(expanded) => {
            state.updates.release_notes_expanded = *expanded;
        }
        SettingsEvent::UpdateManualDownloadToggled(expanded) => {
            state.updates.manual_download_expanded = Some(*expanded);
        }
        SettingsEvent::UpdateLocalPackageToggled(expanded) => {
            state.updates.local_package_expanded = *expanded;
        }
        SettingsEvent::UpdateLocalPackagePathChanged(path) => {
            state.updates.local_package_path = path.clone();
        }
        SettingsEvent::UpdateLocalPackageSha256Changed(sha256) => {
            state.updates.local_package_sha256 = sha256.clone();
        }
        SettingsEvent::NetworkProfileModeChanged(mode) => {
            state.network.profile_mode = *mode;
            state.network.is_dirty = true;
        }
        SettingsEvent::NetworkSettingsDraftChanged(draft) => {
            state.network = draft.clone();
            state.network.proxy.timeout_secs = state.network.proxy.clamped_timeout_secs();
            state.network.is_dirty = true;
        }
        SettingsEvent::MirrorRuleReordered { from, to } => {
            state.network.reorder_mirror_rule(*from, *to);
            state.network.is_dirty = true;
        }
        SettingsEvent::MirrorRulesSortedByLatency => {
            state.network.sort_mirrors_by_latency();
            state.network.is_dirty = true;
        }
        SettingsEvent::InstallArtifactRefresh => {
            if state.install_artifacts.is_available() {
                state.install_artifacts.phase = InstallArtifactsPhase::Refreshing;
                state.install_artifacts.last_message = None;
            }
        }
        SettingsEvent::InstallArtifactSetEnabled { id, enabled } => {
            if state.install_artifacts.is_read_only() {
                return;
            }
            let Some(artifact) = state.install_artifacts.find_artifact(id) else {
                return;
            };
            if !artifact.is_toggleable() {
                return;
            }
            if state.install_artifacts.uses_staged_batch_mode() {
                state.install_artifacts.stage_toggle(id, *enabled);
                if matches!(
                    state.install_artifacts.phase,
                    InstallArtifactsPhase::ElevationCancelled
                ) {
                    state.install_artifacts.phase = InstallArtifactsPhase::Ready;
                }
            } else {
                state.install_artifacts.artifact_errors.remove(id);
                state.install_artifacts.busy_artifact_ids.insert(id.clone());
                state.install_artifacts.phase = InstallArtifactsPhase::Applying;
                state.install_artifacts.last_message = None;
            }
        }
        SettingsEvent::InstallArtifactRepair { id } => {
            if state.install_artifacts.is_read_only() {
                return;
            }
            let Some(artifact) = state.install_artifacts.find_artifact(id) else {
                return;
            };
            if !artifact.can_repair() {
                return;
            }
            if state.install_artifacts.uses_staged_batch_mode() {
                state.install_artifacts.stage_repair(id);
                if matches!(
                    state.install_artifacts.phase,
                    InstallArtifactsPhase::ElevationCancelled
                ) {
                    state.install_artifacts.phase = InstallArtifactsPhase::Ready;
                }
            } else {
                state.install_artifacts.artifact_errors.remove(id);
                state.install_artifacts.busy_artifact_ids.insert(id.clone());
                state.install_artifacts.phase = InstallArtifactsPhase::Applying;
                state.install_artifacts.last_message = None;
            }
        }
        SettingsEvent::InstallArtifactApplyBatch { operations } => {
            if state.install_artifacts.is_read_only() || operations.is_empty() {
                return;
            }
            state.install_artifacts.phase = InstallArtifactsPhase::Applying;
            state.install_artifacts.last_message = None;
        }
        SettingsEvent::InstallArtifactDiscardPending => {
            state.install_artifacts.discard_pending();
        }
        SettingsEvent::ResetRequested(None) => {
            state.reset_defaults();
        }
        SettingsEvent::ResetRequested(Some(module)) => {
            state.reset_module(*module);
        }
    }
}

/// 将 [`SettingsState`] 中的主题、强调色、窗口后景材质与效果强度、界面缩放、动效速度、
/// 减弱动态效果与平滑滚动统一同步到 [`unbound_app::AppContext`]，作为框架级标准同步入口。
pub fn apply_settings_to_context(
    state: &SettingsState,
    ctx: &mut unbound_app::AppContext,
    system_dark: bool,
    system_accent: Option<unbound_math::Color>,
) {
    ctx.follow_system_theme = state.appearance.theme == ThemePreference::System;
    ctx.theme = state.effective_theme_kind(system_dark);
    match state.appearance.accent_mode {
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
    // 遵循 ADR-0085 与 ADR-0091：不从用户外观设置写入只读 OS `transparency_enabled` 闸门，
    // 通过统一纯函数解析运行期有效窗口后景（非 FollowDesktop 时挂起为 None 且不篡改持久化偏好）。
    let target_backdrop = state.effective_window_backdrop(ctx.theme, ctx.transparency_enabled());
    ctx.set_surface_style(state.appearance.surface_style);
    ctx.set_corner_settings(state.appearance.corner);
    ctx.set_tab_sizing(state.appearance.tab_sizing);
    ctx.set_outline_settings(state.appearance.outline_focus.to_theme_outline());
    ctx.set_focus_visual_policy(
        state
            .appearance
            .outline_focus
            .effective_focus_visual_policy(),
    );
    ctx.set_backdrop(Some(target_backdrop));
    ctx.set_backdrop_strength(state.appearance.effective_backdrop_strength());
    let _ = ctx.set_ui_scale(state.display.clamped_ui_scale());
    ctx.set_ui_font_family(state.display.font.ui_font_family.clone());
    ctx.set_mono_font_family(state.display.font.mono_font_family.clone());
    let _ = ctx.set_font_scale(state.display.font.clamped_scale());
    ctx.set_frame_pacing_config(state.display.sanitized_frame_pacing());
    ctx.apply_motion_settings(&state.motion);
    ctx.apply_loading_feedback_settings(&state.prompts_and_behavior.loading_feedback);
    ctx.set_single_click_cooldown_ms(state.prompts_and_behavior.single_click_cooldown_ms);
    ctx.set_devtools_policy(state.prompts_and_behavior.devtools_policy);
    let _ = ctx.set_date_time_format_settings(state.language.date_time);
}
