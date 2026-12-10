//! 设置系统强类型事件流、视图状态与纯函数状态归约器。
//!
//! 严格遵循 ADR-0062 状态持久化红线：
//! - 所有 [`ScrollableArea`] 均显式声明 `ScrollPersistence::Persist(PersistKey)`；
//! - 所有文件选择、网络探针与更新下载/重启操作仅发射意图事件，框架核心零磁盘 I/O 与零阻塞对话框。

use std::collections::BTreeSet;

use unbound_math::Rect;
use unbound_theme::{
    BackgroundSettings, FontSettings, MAX_APP_ZOOM, MIN_APP_ZOOM, MotionSettings, SurfaceStyle,
    ThemeKind, ThemePreference,
};
use unbound_widgets::{PersistKey, ScrollPersistence, ScrollableArea};

use unbound_app::const_fnv1a_hash;

use super::module::{BuiltinSettingsModule, SettingsModuleId};
use super::search::SettingsSearchHit;
use super::state::{
    AccentMode, AppearanceStylePreset, BackdropPreferenceKind, NetworkProfileMode,
    NetworkSettingsState, SettingsState, UpdateChannel,
};

/// 侧边导航栏滚动区的稳定持久化语义键（ADR-0062）。
pub const NAV_SCROLL_PERSIST_KEY: &str = "settings_system.nav_scroll";

/// 设置主内容区滚动区的稳定持久化语义键（ADR-0062）。
pub const CONTENT_SCROLL_PERSIST_KEY: &str = "settings_system.content_scroll";

/// 默认展开的核心设置折叠卡标识列表。
pub const DEFAULT_EXPANDED_SECTIONS: [&str; 5] = [
    "appearance.theme",
    "appearance.accent",
    "background.mode",
    "display.scale",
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
    /// 应用顶层界面风格快捷预设（同步联动 `backdrop` 与 `surface_style`，ADR-0085）。
    AppearancePresetApplied(AppearanceStylePreset),
    /// 独立切换应用内部表面材质风格（Acrylic / Solid / Translucent / Flat，ADR-0085）。
    SurfaceStyleChanged(SurfaceStyle),
    /// 切换强调色来源（系统 / 品牌预设 / 自定义十六进制色）。
    AccentModeChanged(AccentMode),
    /// 切换窗口后景材质偏好（Mica / Tabbed / Acrylic / None）。
    BackdropChanged(BackdropPreferenceKind),
    /// 切换是否在标题栏与窗口边框上显示强调色。
    ShowAccentOnTitleBarChanged(bool),
    /// 更新窗口背景个性化配置。
    BackgroundChanged(BackgroundSettings),
    /// 请求宿主弹出系统文件对话框以选择背景图片（零阻塞 I/O 契约）。
    BrowsePictureRequested,
    /// 请求宿主弹出系统目录对话框以选择幻灯片图片目录（零阻塞 I/O 契约）。
    BrowseSlideshowFolderRequested,
    /// 变更应用 UI 缩放比例。
    UiScaleChanged(f32),
    /// 变更字体族与字号缩放配置。
    FontChanged(FontSettings),
    /// 变更当前显示语言的 BCP-47 标签。
    LocaleChanged(String),
    /// 变更动效速度、减弱动态效果与平滑滚动配置。
    MotionChanged(MotionSettings),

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

    // ── 更新模块：异步操作意图变体 ──
    /// 请求检查新版本更新。
    UpdateCheckRequested,
    /// 请求下载并暂存当前可用更新。
    UpdateDownloadRequested,
    /// 请求取消当前在途更新检查或下载任务。
    UpdateCancelRequested,
    /// 请求立即重启并交接外部更新器应用已暂存更新。
    UpdateRestartNowRequested,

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
    /// 搜索跳转后的高亮定位目标设置项 ID。
    pub highlighted_item_id: Option<String>,
    /// 当前处于展开状态的折叠分组卡片标识集合。
    pub expanded_sections: BTreeSet<String>,
    /// 自定义强调色十六进制输入框缓冲文本。
    pub hex_input: String,
    /// 手动代理主机输入框缓冲文本。
    pub proxy_host_input: String,
    /// 手动代理端口输入框缓冲文本。
    pub proxy_port_input: String,
    /// 代理绕过列表输入框缓冲文本（逗号分隔）。
    pub proxy_bypass_input: String,
    /// 左侧模块导航列表滚动区（显式声明 ADR-0062 持久化键）。
    pub nav_scroll: ScrollableArea,
    /// 右侧设置内容面板滚动区（显式声明 ADR-0062 持久化键）。
    pub content_scroll: ScrollableArea,
    /// 窄窗口折叠导航抽屉当前是否展开。
    pub nav_drawer_open: bool,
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
        Self {
            active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            subpage_stack: Vec::new(),
            search_query: String::new(),
            search_dropdown_open: false,
            highlighted_item_id: None,
            expanded_sections,
            hex_input: String::new(),
            proxy_host_input: String::new(),
            proxy_port_input: String::new(),
            proxy_bypass_input: String::new(),
            nav_scroll,
            content_scroll,
            nav_drawer_open: false,
        }
    }
}

impl SettingsViewState {
    /// 创建默认视图状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 向当前模块的面包屑栈压入子页面（忽略空白字符串，且不重复压入相同栈顶）。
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

    /// 导航至指定模块及可选子页面，自动重置原有面包屑栈。
    pub fn navigate_to(
        &mut self,
        module_id: impl Into<SettingsModuleId>,
        subpage_id: Option<String>,
    ) {
        self.active_module = module_id.into();
        self.subpage_stack.clear();
        self.nav_drawer_open = false;
        if let Some(subpage) = subpage_id {
            self.push_subpage(subpage);
        }
    }

    /// 根据搜索命中项执行跳转、设置高亮目标并收起搜索下拉浮层。
    pub fn navigate_to_hit(&mut self, hit: &SettingsSearchHit) {
        self.navigate_to(hit.module_id.clone(), hit.subpage_id.clone());
        self.highlighted_item_id = Some(hit.item_id.clone());
        self.search_dropdown_open = false;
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
}

/// 纯函数状态归约器：将 [`SettingsEvent`] 确定性地应用到 [`SettingsState`]。
pub fn apply_event(state: &mut SettingsState, event: &SettingsEvent) {
    match event {
        SettingsEvent::ThemeChanged(theme) => {
            state.appearance.theme = *theme;
        }
        SettingsEvent::AppearancePresetApplied(preset) => {
            state.appearance.apply_style_preset(*preset);
        }
        SettingsEvent::SurfaceStyleChanged(style) => {
            state.appearance.surface_style = *style;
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
        SettingsEvent::ShowAccentOnTitleBarChanged(show) => {
            state.appearance.show_accent_on_title_bar = *show;
        }
        SettingsEvent::BackgroundChanged(background) => {
            state.background = background.clone();
        }
        SettingsEvent::BrowsePictureRequested
        | SettingsEvent::BrowseSlideshowFolderRequested
        | SettingsEvent::UpdateCheckRequested
        | SettingsEvent::UpdateDownloadRequested
        | SettingsEvent::UpdateCancelRequested
        | SettingsEvent::UpdateRestartNowRequested
        | SettingsEvent::NetworkSaveRequested
        | SettingsEvent::NetworkDiscardDraftRequested
        | SettingsEvent::NetworkDetectSystemProxyRequested
        | SettingsEvent::NetworkTestConnectivityRequested
        | SettingsEvent::NetworkProbeMirrorsRequested
        | SettingsEvent::NetworkProbeSingleMirrorRequested(_)
        | SettingsEvent::NetworkImportProfileRequested
        | SettingsEvent::NetworkExportProfileRequested
        | SettingsEvent::NetworkImportRulesFromUrlRequested(_)
        | SettingsEvent::ModuleNavigated { .. } => {}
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
        SettingsEvent::LocaleChanged(tag) => {
            let trimmed = tag.trim();
            if !trimmed.is_empty() {
                state.language.locale_tag = trimmed.to_owned();
            }
        }
        SettingsEvent::MotionChanged(motion) => {
            state.motion = motion.clone();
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
        SettingsEvent::ResetRequested(None) => {
            state.reset_defaults();
        }
        SettingsEvent::ResetRequested(Some(module)) => {
            state.reset_module(*module);
        }
    }
}

/// 将 [`SettingsState`] 中的主题、强调色、窗口后景材质、界面缩放、动效速度、减弱动态效果
/// 与平滑滚动统一同步到 [`unbound_app::AppContext`]，作为框架级标准同步入口。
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
    // 遵循 ADR-0085：不从用户外观设置写入只读 OS `transparency_enabled` 闸门，
    // 仅在只读 OS 透明开启且非高对比度主题时放行窗口后景，同时将用户表面材质同步到上下文。
    let allow_backdrop_transparency =
        ctx.transparency_enabled() && ctx.theme != ThemeKind::HighContrast;
    let target_backdrop = state
        .appearance
        .backdrop
        .to_window_backdrop(allow_backdrop_transparency);
    ctx.set_surface_style(state.appearance.surface_style);
    ctx.set_backdrop(Some(target_backdrop));
    let _ = ctx.set_ui_scale(state.display.clamped_ui_scale());
    ctx.set_ui_font_family(state.display.font.ui_font_family.clone());
    ctx.set_mono_font_family(state.display.font.mono_font_family.clone());
    let _ = ctx.set_font_scale(state.display.font.clamped_scale());
    let os_reduced = unbound_platform::prefers_reduced_motion();
    let reduced = state.motion.effective_reduced_motion(os_reduced);
    let speed = state.motion.effective_speed_scale(os_reduced);
    ctx.set_motion_policy(unbound_anim::MotionPolicy::new(reduced, speed));
    ctx.set_smooth_scrolling(state.motion.smooth_scrolling);
}
