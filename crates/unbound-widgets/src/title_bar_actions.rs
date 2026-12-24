//! 标题栏可扩展动作栏与溢出浮层模型（`title_bar_actions`）。
//!
//! 面向无边框窗口标题栏提供类似 Chrome / Edge 扩展按钮的统一能力：
//! - 标题栏右侧仅显示已「钉住（pinned）」的图标与一个 `...`（更多）溢出按钮；
//! - 右键标题栏外置图标可切换「钉住 / 取消钉住」；
//! - 点击 `...` 打开溢出列表浮层，每一行右侧直接提供钉住/取消钉住按钮，无底部 footer；
//! - 框架默认内置置顶、三态主题切换（跟随系统 / 浅色 / 深色，不含高对比度）、
//!   七语种自适应高度下拉菜单（不含搜索框）与可选更新入口；
//! - 严格遵循 ADR-0062（零磁盘 I/O，仅暴露内存态导出/导入接口）与 ADR-0078（全单色 `FluentIcon`）。

use accesskit::{Role, Toggled};
use unbound_a11y::A11yNode;
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_theme::{Locale, ThemeKind, ThemePreference};

use crate::combobox::ComboItem;
use crate::menu::{MenuItem, MenuItemId};
use crate::shell::WidgetIcon;

/// 内置动作 ID：窗口置顶。
pub const TITLE_BAR_ACTION_ALWAYS_ON_TOP: &str = "framework.always_on_top";
/// 内置动作 ID：三态主题切换（跟随系统 / 浅色 / 深色）。
pub const TITLE_BAR_ACTION_THEME_MODE: &str = "framework.theme_mode";
/// 内置动作 ID：语言切换（自适应高度下拉菜单）。
pub const TITLE_BAR_ACTION_LANGUAGE: &str = "framework.language";
/// 内置动作 ID：检查与安装更新。
pub const TITLE_BAR_ACTION_UPDATE: &str = "framework.update";

/// 标题栏动作图标按钮默认边长（逻辑像素，对齐 32px 标准标题栏）。
pub const TITLE_BAR_ACTION_BUTTON_SIZE: f32 = 32.0;
/// 标题栏相邻动作图标按钮间距（逻辑像素）。
pub const TITLE_BAR_ACTION_GAP: f32 = 2.0;
/// 溢出浮层默认宽度（逻辑像素）。
pub const TITLE_BAR_OVERFLOW_POPOVER_WIDTH: f32 = 300.0;
/// 溢出浮层标题栏高度（逻辑像素）。
pub const TITLE_BAR_OVERFLOW_HEADER_HEIGHT: f32 = 40.0;
/// 溢出浮层单行高度（逻辑像素，容纳主文案 + 状态副文案）。
pub const TITLE_BAR_OVERFLOW_ROW_HEIGHT: f32 = 48.0;
/// 溢出浮层内容区上下内边距（逻辑像素）。
pub const TITLE_BAR_OVERFLOW_PADDING: f32 = 6.0;
/// 溢出浮层行内右侧钉住/取消钉住按钮边长（逻辑像素）。
pub const TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE: f32 = 28.0;
/// 溢出浮层行内图标尺寸（逻辑像素）。
pub const TITLE_BAR_OVERFLOW_ICON_SIZE: f32 = 16.0;
/// 溢出浮层行内水平内边距（逻辑像素）。
pub const TITLE_BAR_OVERFLOW_ROW_PADDING_X: f32 = 12.0;
/// 语言自适应下拉菜单单行高度（逻辑像素）。
pub const TITLE_BAR_LANGUAGE_ITEM_HEIGHT: f32 = 32.0;
/// 语言自适应下拉菜单上下内边距（逻辑像素）。
pub const TITLE_BAR_LANGUAGE_PADDING_Y: f32 = 4.0;

/// 标题栏动作语义类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TitleBarActionKind {
    /// 窗口置顶切换。
    AlwaysOnTop,
    /// 三态主题切换（仅 `System` / `Light` / `Dark`，排除 `HighContrast`）。
    ThemeThreeState,
    /// 语言选择（使用自适应高度标准下拉菜单，不含搜索框）。
    LanguageSelector,
    /// 框架更新入口。
    Update,
    /// 宿主应用自定义动作（如历史记录等）。
    Custom,
}

/// 标题栏更新动作的轻量状态快照（与具体更新引擎解耦）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TitleBarUpdateState {
    /// 当前已是最新版本或尚未检查。
    #[default]
    Idle,
    /// 正在检查更新。
    Checking,
    /// 发现新版本可供下载/更新。
    Available {
        /// 新版本号文本。
        version: String,
    },
    /// 正在下载更新包。
    Downloading {
        /// 下载进度百分比（0..=100）。
        percent: u8,
    },
    /// 更新包已就绪，等待重启安装。
    ReadyToRestart {
        /// 已就绪版本号文本。
        version: String,
    },
    /// 检查或下载失败。
    Error {
        /// 简短错误说明。
        message: String,
    },
}

impl TitleBarUpdateState {
    /// 当前状态是否需要在 `...` 溢出按钮或更新行上显示提示圆点。
    #[must_use]
    pub const fn shows_badge_dot(&self) -> bool {
        matches!(
            self,
            Self::Available { .. } | Self::ReadyToRestart { .. } | Self::Error { .. }
        )
    }
}

/// 单个标题栏动作项的纯数据描述。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleBarActionItem {
    /// 唯一稳定标识符（用于持久化钉住集合与上下文菜单路由）。
    pub id: String,
    /// 动作语义类型。
    pub kind: TitleBarActionKind,
    /// 动作图标（遵循 ADR-0078，一律使用单色 `FluentIcon`）。
    pub icon: FluentIcon,
    /// 显示主标题。
    pub label: String,
    /// 可选状态副标题（如当前主题模式、当前语言、更新状态）。
    pub subtitle: Option<String>,
    /// 首次初始化时是否默认钉住到标题栏外侧。
    pub pinned_by_default: bool,
    /// 当前是否处于激活态（如窗口已置顶）。
    pub active: bool,
    /// 当前是否可交互。
    pub enabled: bool,
    /// 是否显示轻量提示圆点（如存在可用更新）。
    pub badge_dot: bool,
}

impl TitleBarActionItem {
    /// 构造标准动作项。
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        kind: TitleBarActionKind,
        icon: FluentIcon,
        label: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            icon,
            label: label.into(),
            subtitle: None,
            pinned_by_default: false,
            active: false,
            enabled: true,
            badge_dot: false,
        }
    }

    /// 构造宿主应用自定义动作项。
    #[must_use]
    pub fn custom(id: impl Into<String>, icon: FluentIcon, label: impl Into<String>) -> Self {
        Self::new(id, TitleBarActionKind::Custom, icon, label)
    }

    /// 设置可选副标题。
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 设置是否默认钉住到标题栏外侧。
    #[must_use]
    pub const fn with_pinned_by_default(mut self, pinned: bool) -> Self {
        self.pinned_by_default = pinned;
        self
    }

    /// 设置是否处于激活态。
    #[must_use]
    pub const fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// 设置是否可用。
    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 设置是否显示轻量提示圆点。
    #[must_use]
    pub const fn with_badge_dot(mut self, badge_dot: bool) -> Self {
        self.badge_dot = badge_dot;
        self
    }
}

/// 标题栏动作栏配置（框架默认启用）。
///
/// 默认内置置顶、三态主题（跟随系统 / 浅色 / 深色）、语言切换与更新入口；
/// 宿主应用可通过 `with_extra_item` 追加自定义动作，或按需关闭特定默认项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleBarActionsConfig {
    /// 是否启用框架内置标题栏动作栏（默认 `true`）。
    pub enabled: bool,
    /// 是否内置「窗口置顶」按钮（默认 `true`）。
    pub include_always_on_top: bool,
    /// 是否内置「三态主题切换」按钮（默认 `true`，仅跟随系统/浅色/深色）。
    pub include_theme_mode: bool,
    /// 是否内置「语言切换」按钮（默认 `true`，七语种自适应下拉菜单）。
    pub include_language: bool,
    /// 是否内置「更新」入口（默认 `true`）。
    pub include_update: bool,
    /// 溢出浮层顶部标题覆写（`None` 时按当前 `Locale` 取默认本地化标题）。
    pub header_title: Option<String>,
    /// 宿主应用追加的自定义动作列表。
    pub extra_items: Vec<TitleBarActionItem>,
}

impl Default for TitleBarActionsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            include_always_on_top: true,
            include_theme_mode: true,
            include_language: true,
            include_update: true,
            header_title: None,
            extra_items: Vec::new(),
        }
    }
}

impl TitleBarActionsConfig {
    /// 构造默认配置。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 启用或禁用标题栏动作栏。
    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 控制是否包含内置置顶动作。
    #[must_use]
    pub const fn with_always_on_top(mut self, include: bool) -> Self {
        self.include_always_on_top = include;
        self
    }

    /// 控制是否包含内置三态主题动作。
    #[must_use]
    pub const fn with_theme_mode(mut self, include: bool) -> Self {
        self.include_theme_mode = include;
        self
    }

    /// 控制是否包含内置语言切换动作。
    #[must_use]
    pub const fn with_language(mut self, include: bool) -> Self {
        self.include_language = include;
        self
    }

    /// 控制是否包含内置更新动作。
    #[must_use]
    pub const fn with_update(mut self, include: bool) -> Self {
        self.include_update = include;
        self
    }

    /// 覆写溢出浮层顶部标题。
    #[must_use]
    pub fn with_header_title(mut self, title: impl Into<String>) -> Self {
        self.header_title = Some(title.into());
        self
    }

    /// 追加一个宿主应用自定义动作。
    #[must_use]
    pub fn with_extra_item(mut self, item: TitleBarActionItem) -> Self {
        self.extra_items.push(item);
        self
    }

    /// 结合运行时状态展开最终有序动作清单。
    #[must_use]
    pub fn build_items(
        &self,
        locale: Locale,
        always_on_top: bool,
        theme_preference: ThemePreference,
        resolved_theme: ThemeKind,
        update_state: &TitleBarUpdateState,
    ) -> Vec<TitleBarActionItem> {
        if !self.enabled {
            return Vec::new();
        }
        let labels = TitleBarActionsLabels::for_locale(locale);
        let normalized_pref = normalize_theme_preference_three_state(theme_preference);
        let mut items = Vec::with_capacity(4 + self.extra_items.len());

        if self.include_always_on_top {
            let (subtitle, icon) = if always_on_top {
                (labels.always_on_top_on, FluentIcon::Unpin)
            } else {
                (labels.always_on_top_off, FluentIcon::Pin)
            };
            items.push(
                TitleBarActionItem::new(
                    TITLE_BAR_ACTION_ALWAYS_ON_TOP,
                    TitleBarActionKind::AlwaysOnTop,
                    icon,
                    labels.always_on_top,
                )
                .with_subtitle(subtitle)
                .with_active(always_on_top)
                .with_pinned_by_default(true),
            );
        }

        if self.include_theme_mode {
            let theme_subtitle = match normalized_pref {
                ThemePreference::Light => labels.theme_light.to_owned(),
                ThemePreference::Dark => labels.theme_dark.to_owned(),
                ThemePreference::System | ThemePreference::HighContrast => {
                    let resolved_label = match resolved_theme {
                        ThemeKind::Light => labels.theme_light,
                        ThemeKind::Dark | ThemeKind::HighContrast => labels.theme_dark,
                    };
                    format!("{} ({resolved_label})", labels.theme_system)
                }
            };
            items.push(
                TitleBarActionItem::new(
                    TITLE_BAR_ACTION_THEME_MODE,
                    TitleBarActionKind::ThemeThreeState,
                    theme_preference_icon(normalized_pref),
                    labels.theme_mode,
                )
                .with_subtitle(theme_subtitle)
                .with_pinned_by_default(false),
            );
        }

        if self.include_language {
            items.push(
                TitleBarActionItem::new(
                    TITLE_BAR_ACTION_LANGUAGE,
                    TitleBarActionKind::LanguageSelector,
                    FluentIcon::Globe,
                    labels.language,
                )
                .with_subtitle(locale.native_name())
                .with_pinned_by_default(false),
            );
        }

        if self.include_update {
            let (icon, subtitle, enabled) = match update_state {
                TitleBarUpdateState::Idle => {
                    (FluentIcon::Download, labels.update_idle.to_owned(), true)
                }
                TitleBarUpdateState::Checking => {
                    (FluentIcon::Sync, labels.update_checking.to_owned(), false)
                }
                TitleBarUpdateState::Available { version } => (
                    FluentIcon::Download,
                    format!("{}: {version}", labels.update_available),
                    true,
                ),
                TitleBarUpdateState::Downloading { percent } => (
                    FluentIcon::Download,
                    format!("{} {}%", labels.update_downloading, (*percent).min(100)),
                    false,
                ),
                TitleBarUpdateState::ReadyToRestart { version } => (
                    FluentIcon::Sync,
                    format!("{}: {version}", labels.update_ready),
                    true,
                ),
                TitleBarUpdateState::Error { message } => (
                    FluentIcon::Download,
                    if message.is_empty() {
                        labels.update_error.to_owned()
                    } else {
                        message.clone()
                    },
                    true,
                ),
            };
            items.push(
                TitleBarActionItem::new(
                    TITLE_BAR_ACTION_UPDATE,
                    TitleBarActionKind::Update,
                    icon,
                    labels.update,
                )
                .with_subtitle(subtitle)
                .with_enabled(enabled)
                .with_badge_dot(update_state.shows_badge_dot())
                .with_pinned_by_default(false),
            );
        }

        items.extend(self.extra_items.iter().cloned());
        items
    }
}

/// 将主题偏好归一化为标题栏默认支持的三态（`System` / `Light` / `Dark`，不含高对比度）。
#[must_use]
pub const fn normalize_theme_preference_three_state(pref: ThemePreference) -> ThemePreference {
    match pref {
        ThemePreference::Light => ThemePreference::Light,
        ThemePreference::Dark => ThemePreference::Dark,
        ThemePreference::System | ThemePreference::HighContrast => ThemePreference::System,
    }
}

/// 以「跟随系统」为起点的三态主题循环：`System -> Light -> Dark -> System`。
#[must_use]
pub const fn cycle_theme_preference_three_state(pref: ThemePreference) -> ThemePreference {
    match pref {
        ThemePreference::System | ThemePreference::HighContrast => ThemePreference::Light,
        ThemePreference::Light => ThemePreference::Dark,
        ThemePreference::Dark => ThemePreference::System,
    }
}

/// 返回三态主题偏好对应的内置单色图标：电脑（跟随系统）/ 太阳（浅色）/ 月亮（深色）。
#[must_use]
pub const fn theme_preference_icon(pref: ThemePreference) -> FluentIcon {
    match pref {
        ThemePreference::Light => FluentIcon::Sun,
        ThemePreference::Dark => FluentIcon::Moon,
        ThemePreference::System | ThemePreference::HighContrast => FluentIcon::Desktop,
    }
}

/// 构造内置语言自适应下拉菜单选项列表（复用 `Locale::ALL`，无搜索框）。
#[must_use]
pub fn language_dropdown_items() -> Vec<ComboItem> {
    Locale::ALL
        .iter()
        .map(|locale| ComboItem::new(locale.tag(), locale.native_name()))
        .collect()
}

/// 计算语言自适应下拉菜单高度（按选项数量自适应，并在视口空间不足时钳制最大高度）。
#[must_use]
pub fn language_dropdown_height(item_count: usize, max_viewport_height: f32) -> f32 {
    let raw =
        item_count as f32 * TITLE_BAR_LANGUAGE_ITEM_HEIGHT + TITLE_BAR_LANGUAGE_PADDING_Y * 2.0;
    if max_viewport_height.is_finite() && max_viewport_height > 0.0 {
        raw.min(max_viewport_height)
    } else {
        raw
    }
}

/// 标题栏动作栏与溢出浮层的七语种静态本地化文案表。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TitleBarActionsLabels {
    /// 溢出浮层顶部标题。
    pub header_title: &'static str,
    /// `...` 更多按钮提示文案。
    pub more_tooltip: &'static str,
    /// 置顶动作名称。
    pub always_on_top: &'static str,
    /// 置顶已开启副文案。
    pub always_on_top_on: &'static str,
    /// 置顶未开启副文案。
    pub always_on_top_off: &'static str,
    /// 主题切换动作名称。
    pub theme_mode: &'static str,
    /// 跟随系统主题文案。
    pub theme_system: &'static str,
    /// 浅色主题文案。
    pub theme_light: &'static str,
    /// 深色主题文案。
    pub theme_dark: &'static str,
    /// 语言切换动作名称。
    pub language: &'static str,
    /// 更新动作名称。
    pub update: &'static str,
    /// 更新空闲副文案。
    pub update_idle: &'static str,
    /// 更新检查中副文案。
    pub update_checking: &'static str,
    /// 发现新版本副文案前缀。
    pub update_available: &'static str,
    /// 更新下载中副文案前缀。
    pub update_downloading: &'static str,
    /// 更新就绪待重启副文案前缀。
    pub update_ready: &'static str,
    /// 更新失败默认副文案。
    pub update_error: &'static str,
    /// 右键菜单 / 浮层按钮：钉住到标题栏。
    pub pin_to_title_bar: &'static str,
    /// 右键菜单 / 浮层按钮：从标题栏取消钉住。
    pub unpin_from_title_bar: &'static str,
    /// 右键菜单：管理工具栏操作（打开溢出浮层）。
    pub manage_toolbar_actions: &'static str,
    /// 右键菜单：恢复默认固定项。
    pub reset_pinned_to_defaults: &'static str,
}

impl Default for TitleBarActionsLabels {
    fn default() -> Self {
        Self::for_locale(Locale::EnUs)
    }
}

impl TitleBarActionsLabels {
    /// 按指定 [`Locale`] 返回标题栏动作栏本地化文案表（单一真相源位于 `locales/title_bar_actions_labels/*.toml`）。
    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        let cat =
            crate::i18n::catalogs::title_bar_actions::TitleBarActionsCatalog::for_locale(locale);
        Self {
            header_title: cat.header_title,
            more_tooltip: cat.more_tooltip,
            always_on_top: cat.always_on_top,
            always_on_top_on: cat.always_on_top_on,
            always_on_top_off: cat.always_on_top_off,
            theme_mode: cat.theme_mode,
            theme_system: cat.theme_system,
            theme_light: cat.theme_light,
            theme_dark: cat.theme_dark,
            language: cat.language,
            update: cat.update,
            update_idle: cat.update_idle,
            update_checking: cat.update_checking,
            update_available: cat.update_available,
            update_downloading: cat.update_downloading,
            update_ready: cat.update_ready,
            update_error: cat.update_error,
            pin_to_title_bar: cat.pin_to_title_bar,
            unpin_from_title_bar: cat.unpin_from_title_bar,
            manage_toolbar_actions: cat.manage_toolbar_actions,
            reset_pinned_to_defaults: cat.reset_pinned_to_defaults,
        }
    }
}

/// 标题栏动作栏的纯内存交互与钉住状态（符合 ADR-0062，零磁盘 I/O）。
/// `...` 溢出主浮层派生的独立子浮层类型（禁止在主菜单内原地撑开改变布局）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TitleBarOverflowSubmenu {
    /// 无打开的子浮层。
    #[default]
    None,
    /// 独立语言选择子浮层。
    Language,
    /// 轻量更新检测子浮层（内含显式「前往更新页」入口，不直接强跳整页）。
    UpdateCheck,
}

/// 标题栏溢出主浮层与独立子弹层之间的水平安全间距（逻辑像素）。
pub const TITLE_BAR_SUBMENU_GAP: f32 = 6.0;

/// 计算独立子弹层相对溢出主浮层的安全锚定矩形（优先向右展开，右侧贴边时自动向左翻转）。
#[must_use]
pub fn compute_title_bar_submenu_rect(
    parent_rect: unbound_math::Rect,
    anchor_row_y: f32,
    submenu_width: f32,
    submenu_height: f32,
    viewport: unbound_math::Rect,
) -> unbound_math::Rect {
    let w = submenu_width
        .max(120.0)
        .min((viewport.width() - 16.0).max(120.0));
    let h = submenu_height
        .max(80.0)
        .min((viewport.height() - 16.0).max(80.0));
    let right_x = parent_rect.max().x + TITLE_BAR_SUBMENU_GAP;
    let left_x = parent_rect.origin.x - TITLE_BAR_SUBMENU_GAP - w;
    let x = if right_x + w <= viewport.max().x - 8.0 {
        right_x
    } else {
        left_x.max(viewport.origin.x + 8.0)
    };
    let min_y = viewport.origin.y + 8.0;
    let max_y = (viewport.max().y - 8.0 - h).max(min_y);
    let y = anchor_row_y.clamp(min_y, max_y);
    unbound_math::Rect::new(x, y, w, h)
}

/// 轻量更新检测子弹层的数据模型（展示状态摘要 + 立即检查 + 显式前往更新页按钮）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleBarUpdatePopoverModel {
    /// 弹窗标题。
    pub title: String,
    /// 当前更新状态摘要。
    pub summary: String,
    /// 「立即检查更新」按钮文案。
    pub check_now_label: String,
    /// 显式「前往更新页」按钮文案。
    pub open_page_label: String,
    /// 当前是否正在检测/下载中（用于展示加载反馈与禁用重复触发）。
    pub is_busy: bool,
}

/// 根据当前更新状态与语言生成轻量更新检测子弹层模型。
#[must_use]
pub fn build_title_bar_update_popover_model(
    locale: Locale,
    state: &TitleBarUpdateState,
) -> TitleBarUpdatePopoverModel {
    let cat = crate::i18n::catalogs::title_bar_actions::TitleBarActionsCatalog::for_locale(locale);
    let (summary, is_busy) = match state {
        TitleBarUpdateState::Idle => (cat.update_popover_idle.to_owned(), false),
        TitleBarUpdateState::Checking => (cat.update_popover_checking.to_owned(), true),
        TitleBarUpdateState::Available { version } => {
            (cat.fmt_update_popover_available(version), false)
        }
        TitleBarUpdateState::Downloading { percent } => {
            (cat.fmt_update_popover_downloading(*percent), true)
        }
        TitleBarUpdateState::ReadyToRestart { version } => {
            (cat.fmt_update_popover_ready(version), false)
        }
        TitleBarUpdateState::Error { message } => (cat.fmt_update_popover_error(message), false),
    };
    TitleBarUpdatePopoverModel {
        title: cat.update_popover_title.to_owned(),
        summary,
        check_now_label: cat.update_popover_check_now.to_owned(),
        open_page_label: cat.update_popover_open_page.to_owned(),
        is_busy,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TitleBarActionsState {
    pinned_ids: Vec<String>,
    initialized: bool,
    /// `...` 溢出浮层是否打开。
    pub popover_open: bool,
    /// 浮层内语言下拉菜单是否展开（与 `active_submenu == Language` 保持同步）。
    pub language_dropdown_open: bool,
    /// 当前独立打开的子浮层类型（语言选择 / 轻量更新检测）。
    pub active_submenu: TitleBarOverflowSubmenu,
    /// 当前被右键菜单打开的标题栏动作 ID（用于「钉住 / 取消钉住」）。
    pub context_menu_target: Option<String>,
}

impl TitleBarActionsState {
    /// 创建未初始化的默认状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 首次使用时根据动作列表中的 `pinned_by_default` 自动播种默认钉住集合。
    pub fn init_defaults_if_needed(&mut self, items: &[TitleBarActionItem]) {
        if self.initialized {
            return;
        }
        self.reset_pinned_to_defaults(items);
    }

    /// 重置钉住列表为当前动作清单中 `pinned_by_default == true` 的项。
    pub fn reset_pinned_to_defaults(&mut self, items: &[TitleBarActionItem]) {
        self.pinned_ids.clear();
        for item in items {
            if item.pinned_by_default && !self.pinned_ids.iter().any(|id| id == &item.id) {
                self.pinned_ids.push(item.id.clone());
            }
        }
        self.initialized = true;
    }

    /// 判断指定动作当前是否已钉住到标题栏外侧。
    #[must_use]
    pub fn is_pinned(&self, id: &str) -> bool {
        self.pinned_ids.iter().any(|entry| entry == id)
    }

    /// 显式设置指定动作的钉住状态。
    pub fn set_pinned(&mut self, id: &str, pinned: bool) {
        self.initialized = true;
        if pinned {
            if !self.is_pinned(id) {
                self.pinned_ids.push(id.to_owned());
            }
        } else {
            self.pinned_ids.retain(|entry| entry != id);
        }
    }

    /// 切换指定动作的钉住状态，并返回切换后的新状态（`true` 表示已钉住）。
    pub fn toggle_pin(&mut self, id: &str) -> bool {
        let next = !self.is_pinned(id);
        self.set_pinned(id, next);
        next
    }

    /// 按动作清单原有顺序筛选出所有已钉住到标题栏外侧的动作。
    #[must_use]
    pub fn pinned_items<'a>(&self, items: &'a [TitleBarActionItem]) -> Vec<&'a TitleBarActionItem> {
        items
            .iter()
            .filter(|item| self.is_pinned(&item.id))
            .collect()
    }

    /// 导出已钉住动作 ID 集合（供宿主应用自行持久化）。
    #[must_use]
    pub fn export_pinned_ids(&self) -> Vec<String> {
        self.pinned_ids.clone()
    }

    /// 导入宿主应用恢复的已钉住动作 ID 集合（自动去重并保留顺序）。
    pub fn import_pinned_ids(&mut self, ids: impl IntoIterator<Item = String>) {
        self.pinned_ids.clear();
        for id in ids {
            if !id.is_empty() && !self.pinned_ids.iter().any(|existing| existing == &id) {
                self.pinned_ids.push(id);
            }
        }
        self.initialized = true;
    }

    /// 切换 `...` 溢出浮层开关（关闭浮层时同步收起所有独立子弹层）。
    pub fn toggle_popover(&mut self) {
        self.popover_open = !self.popover_open;
        if !self.popover_open {
            self.language_dropdown_open = false;
            self.active_submenu = TitleBarOverflowSubmenu::None;
        }
        self.context_menu_target = None;
    }

    /// 关闭 `...` 溢出浮层与所有独立子弹层。
    pub fn close_popover(&mut self) {
        self.popover_open = false;
        self.language_dropdown_open = false;
        self.active_submenu = TitleBarOverflowSubmenu::None;
    }

    /// 切换独立语言选择子弹层（与 `UpdateCheck` 互斥）。
    pub fn toggle_language_dropdown(&mut self) {
        if self.active_submenu == TitleBarOverflowSubmenu::Language {
            self.active_submenu = TitleBarOverflowSubmenu::None;
            self.language_dropdown_open = false;
        } else {
            self.active_submenu = TitleBarOverflowSubmenu::Language;
            self.language_dropdown_open = true;
        }
    }

    /// 切换轻量更新检测子弹层（与 `Language` 互斥）。
    pub fn toggle_update_popover(&mut self) {
        if self.active_submenu == TitleBarOverflowSubmenu::UpdateCheck {
            self.active_submenu = TitleBarOverflowSubmenu::None;
        } else {
            self.active_submenu = TitleBarOverflowSubmenu::UpdateCheck;
            self.language_dropdown_open = false;
        }
    }

    /// 仅关闭当前独立子弹层，保留溢出主浮层。
    pub fn close_submenu(&mut self) {
        self.active_submenu = TitleBarOverflowSubmenu::None;
        self.language_dropdown_open = false;
    }

    /// 查询当前打开的独立子弹层类型。
    #[must_use]
    pub const fn active_submenu(&self) -> TitleBarOverflowSubmenu {
        self.active_submenu
    }

    /// 打开指定标题栏动作图标的右键菜单。
    pub fn open_context_menu(&mut self, id: impl Into<String>) {
        self.context_menu_target = Some(id.into());
        self.popover_open = false;
        self.language_dropdown_open = false;
        self.active_submenu = TitleBarOverflowSubmenu::None;
    }

    /// 关闭当前右键菜单。
    pub fn close_context_menu(&mut self) {
        self.context_menu_target = None;
    }

    /// 根据当前钉住状态返回右键菜单项文案。
    #[must_use]
    pub fn context_menu_pin_label(&self, id: &str, locale: Locale) -> &'static str {
        let labels = TitleBarActionsLabels::for_locale(locale);
        if self.is_pinned(id) {
            labels.unpin_from_title_bar
        } else {
            labels.pin_to_title_bar
        }
    }

    /// 判断当前已钉住集合是否与 `items` 中 `pinned_by_default == true` 的默认集合完全一致（忽略顺序）。
    #[must_use]
    pub fn is_pinned_default(&self, items: &[TitleBarActionItem]) -> bool {
        let mut default_ids: Vec<&str> = Vec::new();
        for item in items {
            if item.pinned_by_default && !default_ids.contains(&item.id.as_str()) {
                default_ids.push(item.id.as_str());
            }
        }
        self.pinned_ids.len() == default_ids.len()
            && default_ids
                .iter()
                .all(|default_id| self.is_pinned(default_id))
    }
}

/// 标题栏右侧动作条（已钉住图标 + `...` 溢出按钮）的几何布局结果。
#[derive(Clone, Debug, PartialEq)]
pub struct TitleBarActionsStripLayout {
    /// 已钉住按钮矩形（按显示顺序从左到右排列）。
    pub pinned_rects: Vec<(String, Rect)>,
    /// `...` 溢出菜单触发按钮矩形（固定紧靠窗口控制按钮左侧）。
    pub more_button_rect: Rect,
    /// 整个动作条占据的总外框矩形。
    pub bounds: Rect,
}

/// 计算标题栏右侧动作条的几何布局（紧贴 `right_edge` 左侧向左边排布）。
#[must_use]
pub fn compute_title_bar_actions_strip_layout(
    right_edge: f32,
    bar_top: f32,
    bar_height: f32,
    items: &[TitleBarActionItem],
    state: &TitleBarActionsState,
) -> TitleBarActionsStripLayout {
    let size = TITLE_BAR_ACTION_BUTTON_SIZE.min(bar_height.max(0.0));
    let top = bar_top + (bar_height - size).max(0.0) * 0.5;
    let more_x = right_edge - size;
    let more_button_rect = Rect::new(more_x, top, size, size);

    let pinned = state.pinned_items(items);
    let mut pinned_rects = Vec::with_capacity(pinned.len());
    let mut cursor_right = more_x - TITLE_BAR_ACTION_GAP;
    for item in pinned.iter().rev() {
        let x = cursor_right - size;
        pinned_rects.push((item.id.clone(), Rect::new(x, top, size, size)));
        cursor_right = x - TITLE_BAR_ACTION_GAP;
    }
    pinned_rects.reverse();

    let left = pinned_rects
        .first()
        .map_or(more_x, |(_, rect)| rect.origin.x);
    let bounds = Rect::new(left, top, (right_edge - left).max(0.0), size);
    TitleBarActionsStripLayout {
        pinned_rects,
        more_button_rect,
        bounds,
    }
}

/// 溢出浮层内单行布局矩形集合。
#[derive(Clone, Debug, PartialEq)]
pub struct TitleBarOverflowRowLayout {
    /// 对应动作 ID。
    pub id: String,
    /// 整行矩形。
    pub row_rect: Rect,
    /// 左侧单色图标矩形。
    pub icon_rect: Rect,
    /// 右侧直接钉住/取消钉住按钮矩形。
    pub pin_button_rect: Rect,
    /// 当前是否已钉住。
    pub pinned: bool,
}

/// 溢出浮层整体几何布局（参考 Chrome/Edge 扩展浮层，无底部 footer）。
#[derive(Clone, Debug, PartialEq)]
pub struct TitleBarOverflowPopoverLayout {
    /// 浮层总外框矩形。
    pub bounds: Rect,
    /// 顶部标题栏矩形。
    pub header_rect: Rect,
    /// 列表行几何集合（无 footer）。
    pub rows: Vec<TitleBarOverflowRowLayout>,
}

/// 基于 `...` 溢出按钮锚点计算溢出浮层几何（无 footer）。
#[must_use]
pub fn compute_title_bar_overflow_popover_layout(
    anchor: Rect,
    items: &[TitleBarActionItem],
    state: &TitleBarActionsState,
) -> TitleBarOverflowPopoverLayout {
    let width = TITLE_BAR_OVERFLOW_POPOVER_WIDTH;
    let total_height = TITLE_BAR_OVERFLOW_HEADER_HEIGHT
        + TITLE_BAR_OVERFLOW_PADDING * 2.0
        + items.len() as f32 * TITLE_BAR_OVERFLOW_ROW_HEIGHT;
    let origin_x = (anchor.origin.x + anchor.width() - width).max(0.0);
    let origin_y = anchor.origin.y + anchor.height() + 4.0;
    let bounds = Rect::new(origin_x, origin_y, width, total_height);
    let header_rect = Rect::new(origin_x, origin_y, width, TITLE_BAR_OVERFLOW_HEADER_HEIGHT);

    let mut rows = Vec::with_capacity(items.len());
    let mut y = origin_y + TITLE_BAR_OVERFLOW_HEADER_HEIGHT + TITLE_BAR_OVERFLOW_PADDING;
    for item in items {
        let row_rect = Rect::new(origin_x, y, width, TITLE_BAR_OVERFLOW_ROW_HEIGHT);
        let icon_rect = Rect::new(
            origin_x + TITLE_BAR_OVERFLOW_ROW_PADDING_X,
            y + (TITLE_BAR_OVERFLOW_ROW_HEIGHT - TITLE_BAR_OVERFLOW_ICON_SIZE) * 0.5,
            TITLE_BAR_OVERFLOW_ICON_SIZE,
            TITLE_BAR_OVERFLOW_ICON_SIZE,
        );
        let pin_button_rect = Rect::new(
            origin_x + width
                - TITLE_BAR_OVERFLOW_ROW_PADDING_X
                - TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE,
            y + (TITLE_BAR_OVERFLOW_ROW_HEIGHT - TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE) * 0.5,
            TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE,
            TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE,
        );
        rows.push(TitleBarOverflowRowLayout {
            id: item.id.clone(),
            row_rect,
            icon_rect,
            pin_button_rect,
            pinned: state.is_pinned(&item.id),
        });
        y += TITLE_BAR_OVERFLOW_ROW_HEIGHT;
    }

    TitleBarOverflowPopoverLayout {
        bounds,
        header_rect,
        rows,
    }
}

/// 为 `...` 溢出按钮构造语义无障碍节点。
#[must_use]
pub fn a11y_node_for_more_button(rect: Rect, locale: Locale, popover_open: bool) -> A11yNode {
    let labels = TitleBarActionsLabels::for_locale(locale);
    A11yNode::new(Role::Button, labels.more_tooltip, rect).expanded(popover_open)
}

/// 为标题栏动作图标按钮构造语义无障碍节点。
#[must_use]
pub fn a11y_node_for_action_button(item: &TitleBarActionItem, rect: Rect) -> A11yNode {
    let name = match &item.subtitle {
        Some(sub) if !sub.is_empty() => format!("{} ({sub})", item.label),
        _ => item.label.clone(),
    };
    let mut node = A11yNode::new(Role::Button, name, rect).disabled(!item.enabled);
    if matches!(item.kind, TitleBarActionKind::AlwaysOnTop) {
        node = node.with_toggled(if item.active {
            Toggled::True
        } else {
            Toggled::False
        });
    }
    node
}

/// 为溢出浮层行内右侧钉住/取消钉住按钮构造语义无障碍节点。
#[must_use]
pub fn a11y_node_for_pin_button(
    item: &TitleBarActionItem,
    rect: Rect,
    pinned: bool,
    locale: Locale,
) -> A11yNode {
    let labels = TitleBarActionsLabels::for_locale(locale);
    let action_label = if pinned {
        labels.unpin_from_title_bar
    } else {
        labels.pin_to_title_bar
    };
    A11yNode::new(
        Role::Button,
        format!("{}: {}", action_label, item.label),
        rect,
    )
    .with_toggled(if pinned {
        Toggled::True
    } else {
        Toggled::False
    })
}

/// 右键菜单项 ID 前缀：执行/切换目标动作。
pub const TITLE_BAR_CTX_ID_TRIGGER_PREFIX: &str = "title_bar.trigger:";
/// 右键菜单项 ID 前缀：固定/取消固定目标动作。
pub const TITLE_BAR_CTX_ID_TOGGLE_PIN_PREFIX: &str = "title_bar.toggle_pin:";
/// 右键菜单项 ID：打开「管理工具栏操作...」溢出浮层。
pub const TITLE_BAR_CTX_ID_OPEN_OVERFLOW: &str = "title_bar.open_overflow";
/// 右键菜单项 ID：恢复默认固定项。
pub const TITLE_BAR_CTX_ID_RESET_DEFAULTS: &str = "title_bar.reset_defaults";

/// 标题栏动作右键上下文菜单命令（纯数据，遵循 ADR-0062 零磁盘 I/O）。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TitleBarActionContextCommand {
    /// 执行或切换当前目标动作。
    TriggerAction(String),
    /// 固定到工具栏或从工具栏取消固定目标动作。
    TogglePin(String),
    /// 打开「管理工具栏操作...」溢出浮层。
    OpenOverflowMenu,
    /// 恢复默认固定项集合。
    ResetPinnedToDefaults,
}

impl TitleBarActionContextCommand {
    /// 返回与当前命令绑定的稳定 [`MenuItemId`]。
    #[must_use]
    pub fn menu_item_id(&self) -> MenuItemId {
        match self {
            Self::TriggerAction(id) => MenuItemId(format!("{TITLE_BAR_CTX_ID_TRIGGER_PREFIX}{id}")),
            Self::TogglePin(id) => MenuItemId(format!("{TITLE_BAR_CTX_ID_TOGGLE_PIN_PREFIX}{id}")),
            Self::OpenOverflowMenu => MenuItemId(TITLE_BAR_CTX_ID_OPEN_OVERFLOW.to_owned()),
            Self::ResetPinnedToDefaults => MenuItemId(TITLE_BAR_CTX_ID_RESET_DEFAULTS.to_owned()),
        }
    }

    /// 将 [`MenuItemId`] 反向解析为对应的 [`TitleBarActionContextCommand`]。
    #[must_use]
    pub fn from_menu_item_id(id: &MenuItemId) -> Option<Self> {
        let raw = id.0.as_str();
        if let Some(target_id) = raw.strip_prefix(TITLE_BAR_CTX_ID_TRIGGER_PREFIX) {
            return (!target_id.is_empty()).then(|| Self::TriggerAction(target_id.to_owned()));
        }
        if let Some(target_id) = raw.strip_prefix(TITLE_BAR_CTX_ID_TOGGLE_PIN_PREFIX) {
            return (!target_id.is_empty()).then(|| Self::TogglePin(target_id.to_owned()));
        }
        match raw {
            TITLE_BAR_CTX_ID_OPEN_OVERFLOW => Some(Self::OpenOverflowMenu),
            TITLE_BAR_CTX_ID_RESET_DEFAULTS => Some(Self::ResetPinnedToDefaults),
            _ => None,
        }
    }
}

/// 构造标题栏动作右键上下文菜单的标准 [`MenuItem`] 列表（遵循 ADR-0062 与 ADR-0078）。
///
/// 菜单顺序固定为：
/// 1. 执行/切换当前动作（沿用动作自身的单色 [`FluentIcon`] 与 `enabled` 状态）
/// 2. 分隔线
/// 3. 从工具栏取消固定 / 固定到工具栏（自动依据当前固定态切换文案与单色图标）
/// 4. 管理工具栏操作...（打开溢出浮层）
/// 5. 恢复默认固定项（当前固定集合已等于默认固定集合时置灰禁用）
#[must_use]
pub fn build_title_bar_action_context_menu(
    target: &TitleBarActionItem,
    all_items: &[TitleBarActionItem],
    state: &TitleBarActionsState,
    locale: Locale,
) -> Vec<MenuItem> {
    let labels = TitleBarActionsLabels::for_locale(locale);
    let pinned = state.is_pinned(&target.id);
    let is_default = state.is_pinned_default(all_items);

    let (pin_label, pin_icon) = if pinned {
        (labels.unpin_from_title_bar, FluentIcon::Unpin)
    } else {
        (labels.pin_to_title_bar, FluentIcon::Pin)
    };

    vec![
        MenuItem::action(target.label.clone())
            .with_id(TitleBarActionContextCommand::TriggerAction(target.id.clone()).menu_item_id())
            .with_widget_icon(WidgetIcon::fluent(target.icon))
            .with_disabled(!target.enabled),
        MenuItem::separator(),
        MenuItem::action(pin_label)
            .with_id(TitleBarActionContextCommand::TogglePin(target.id.clone()).menu_item_id())
            .with_widget_icon(WidgetIcon::fluent(pin_icon)),
        MenuItem::action(labels.manage_toolbar_actions)
            .with_id(TitleBarActionContextCommand::OpenOverflowMenu.menu_item_id())
            .with_widget_icon(WidgetIcon::fluent(FluentIcon::MoreHorizontal)),
        MenuItem::action(labels.reset_pinned_to_defaults)
            .with_id(TitleBarActionContextCommand::ResetPinnedToDefaults.menu_item_id())
            .with_widget_icon(WidgetIcon::fluent(FluentIcon::Refresh))
            .with_disabled(is_default),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_icons::IconSource;

    fn sample_items(locale: Locale) -> Vec<TitleBarActionItem> {
        TitleBarActionsConfig::default().build_items(
            locale,
            false,
            ThemePreference::System,
            ThemeKind::Dark,
            &TitleBarUpdateState::Idle,
        )
    }

    fn assert_monochrome_fluent(icon: &WidgetIcon, expected: FluentIcon) {
        match icon {
            WidgetIcon::Source(IconSource::Fluent { icon, .. }) => {
                assert_eq!(*icon, expected);
            }
            other => panic!("expected monochrome FluentIcon::{expected:?}, got {other:?}"),
        }
    }

    #[test]
    fn context_menu_labels_cover_all_seven_locales_and_are_non_empty() {
        assert_eq!(Locale::ALL.len(), 7);
        for locale in Locale::ALL {
            let labels = TitleBarActionsLabels::for_locale(locale);
            assert!(
                !labels.manage_toolbar_actions.trim().is_empty(),
                "manage_toolbar_actions empty for {locale:?}"
            );
            assert!(
                !labels.reset_pinned_to_defaults.trim().is_empty(),
                "reset_pinned_to_defaults empty for {locale:?}"
            );
            assert!(
                !labels.pin_to_title_bar.trim().is_empty(),
                "pin_to_title_bar empty for {locale:?}"
            );
            assert!(
                !labels.unpin_from_title_bar.trim().is_empty(),
                "unpin_from_title_bar empty for {locale:?}"
            );
        }
    }

    #[test]
    fn context_menu_command_roundtrips_menu_item_ids() {
        let cases = [
            TitleBarActionContextCommand::TriggerAction(TITLE_BAR_ACTION_ALWAYS_ON_TOP.to_owned()),
            TitleBarActionContextCommand::TogglePin(TITLE_BAR_ACTION_THEME_MODE.to_owned()),
            TitleBarActionContextCommand::OpenOverflowMenu,
            TitleBarActionContextCommand::ResetPinnedToDefaults,
        ];
        for cmd in cases {
            let id = cmd.menu_item_id();
            assert_eq!(
                TitleBarActionContextCommand::from_menu_item_id(&id),
                Some(cmd)
            );
        }
        assert_eq!(
            TitleBarActionContextCommand::from_menu_item_id(&MenuItemId("unknown.cmd".to_owned())),
            None
        );
        assert_eq!(
            TitleBarActionContextCommand::from_menu_item_id(&MenuItemId(
                TITLE_BAR_CTX_ID_TRIGGER_PREFIX.to_owned()
            )),
            None
        );
        assert_eq!(
            TitleBarActionContextCommand::from_menu_item_id(&MenuItemId(
                TITLE_BAR_CTX_ID_TOGGLE_PIN_PREFIX.to_owned()
            )),
            None
        );
    }

    #[test]
    fn context_menu_pinned_default_state_disables_reset_and_uses_unpin() {
        let items = sample_items(Locale::ZhCn);
        let mut state = TitleBarActionsState::new();
        state.init_defaults_if_needed(&items);
        assert!(state.is_pinned_default(&items));

        let labels = TitleBarActionsLabels::for_locale(Locale::ZhCn);
        let menu = build_title_bar_action_context_menu(&items[0], &items, &state, Locale::ZhCn);
        assert_eq!(menu.len(), 5);

        assert_eq!(menu[0].label, items[0].label);
        assert!(!menu[0].disabled);
        assert_monochrome_fluent(&menu[0].widget_icon, items[0].icon);
        assert_eq!(
            menu[0]
                .id
                .as_ref()
                .and_then(TitleBarActionContextCommand::from_menu_item_id),
            Some(TitleBarActionContextCommand::TriggerAction(
                TITLE_BAR_ACTION_ALWAYS_ON_TOP.to_owned()
            ))
        );

        assert!(menu[1].separator);

        assert_eq!(menu[2].label, labels.unpin_from_title_bar);
        assert!(!menu[2].disabled);
        assert_monochrome_fluent(&menu[2].widget_icon, FluentIcon::Unpin);
        assert_eq!(
            menu[2]
                .id
                .as_ref()
                .and_then(TitleBarActionContextCommand::from_menu_item_id),
            Some(TitleBarActionContextCommand::TogglePin(
                TITLE_BAR_ACTION_ALWAYS_ON_TOP.to_owned()
            ))
        );

        assert_eq!(menu[3].label, labels.manage_toolbar_actions);
        assert!(!menu[3].disabled);
        assert_monochrome_fluent(&menu[3].widget_icon, FluentIcon::MoreHorizontal);
        assert_eq!(
            menu[3]
                .id
                .as_ref()
                .and_then(TitleBarActionContextCommand::from_menu_item_id),
            Some(TitleBarActionContextCommand::OpenOverflowMenu)
        );

        assert_eq!(menu[4].label, labels.reset_pinned_to_defaults);
        assert!(menu[4].disabled);
        assert_monochrome_fluent(&menu[4].widget_icon, FluentIcon::Refresh);
        assert_eq!(
            menu[4]
                .id
                .as_ref()
                .and_then(TitleBarActionContextCommand::from_menu_item_id),
            Some(TitleBarActionContextCommand::ResetPinnedToDefaults)
        );
    }

    #[test]
    fn context_menu_unpinned_non_default_enables_reset_and_respects_disabled_target() {
        let mut items = sample_items(Locale::EnUs);
        items[1].enabled = false;

        let mut state = TitleBarActionsState::new();
        state.init_defaults_if_needed(&items);
        state.set_pinned(TITLE_BAR_ACTION_ALWAYS_ON_TOP, false);
        assert!(!state.is_pinned_default(&items));

        let labels = TitleBarActionsLabels::for_locale(Locale::EnUs);
        let menu = build_title_bar_action_context_menu(&items[1], &items, &state, Locale::EnUs);
        assert_eq!(menu.len(), 5);

        assert!(menu[0].disabled);
        assert_monochrome_fluent(&menu[0].widget_icon, items[1].icon);
        assert_eq!(menu[2].label, labels.pin_to_title_bar);
        assert_monochrome_fluent(&menu[2].widget_icon, FluentIcon::Pin);
        assert!(!menu[4].disabled);
        assert_monochrome_fluent(&menu[4].widget_icon, FluentIcon::Refresh);
    }

    #[test]
    fn always_on_top_uses_distinct_icons_and_submenu_flips_cleanly() {
        let cfg = TitleBarActionsConfig::default();
        let off = cfg.build_items(
            Locale::ZhCn,
            false,
            ThemePreference::System,
            ThemeKind::Dark,
            &TitleBarUpdateState::Idle,
        );
        let on = cfg.build_items(
            Locale::ZhCn,
            true,
            ThemePreference::System,
            ThemeKind::Dark,
            &TitleBarUpdateState::Idle,
        );
        let pin_off = off
            .iter()
            .find(|i| i.id == TITLE_BAR_ACTION_ALWAYS_ON_TOP)
            .unwrap();
        let pin_on = on
            .iter()
            .find(|i| i.id == TITLE_BAR_ACTION_ALWAYS_ON_TOP)
            .unwrap();
        assert_eq!(pin_off.icon, FluentIcon::Pin);
        assert_eq!(pin_on.icon, FluentIcon::Unpin);

        let parent = unbound_math::Rect::new(980.0, 44.0, 260.0, 320.0);
        let viewport = unbound_math::Rect::new(0.0, 0.0, 1280.0, 720.0);
        let sub = compute_title_bar_submenu_rect(parent, 120.0, 220.0, 200.0, viewport);
        assert!(sub.origin.x + sub.width() <= parent.origin.x);
        assert!(sub.origin.x >= 0.0);

        let update_model = build_title_bar_update_popover_model(
            Locale::ZhCn,
            &TitleBarUpdateState::Available {
                version: "2.3.0".to_owned(),
            },
        );
        assert!(update_model.summary.contains("2.3.0"));
        assert!(!update_model.open_page_label.is_empty());
        assert!(!update_model.check_now_label.is_empty());
    }

    #[test]
    fn update_popover_model_localizes_all_seven_locales_without_raw_key_leak() {
        let states = [
            TitleBarUpdateState::Idle,
            TitleBarUpdateState::Checking,
            TitleBarUpdateState::Available {
                version: "2.4.0".to_owned(),
            },
            TitleBarUpdateState::Downloading { percent: 65 },
            TitleBarUpdateState::ReadyToRestart {
                version: "2.4.0".to_owned(),
            },
            TitleBarUpdateState::Error {
                message: "timeout".to_owned(),
            },
        ];

        for locale in Locale::ALL {
            for state in &states {
                let model = build_title_bar_update_popover_model(locale, state);
                for text in [
                    model.title.as_str(),
                    model.summary.as_str(),
                    model.check_now_label.as_str(),
                    model.open_page_label.as_str(),
                ] {
                    assert!(
                        !text.trim().is_empty(),
                        "empty text for {locale:?} {state:?}"
                    );
                    for leaked in ["{version}", "{percent}", "{message}", "update_popover_"] {
                        assert!(
                            !text.contains(leaked),
                            "raw key/placeholder `{leaked}` leaked for {locale:?}: {text}"
                        );
                    }
                }
                match state {
                    TitleBarUpdateState::Available { version }
                    | TitleBarUpdateState::ReadyToRestart { version } => {
                        assert!(model.summary.contains(version));
                        assert!(!model.is_busy);
                    }
                    TitleBarUpdateState::Downloading { percent } => {
                        assert!(model.summary.contains(&percent.to_string()));
                        assert!(model.is_busy);
                    }
                    TitleBarUpdateState::Error { message } => {
                        assert!(model.summary.contains(message));
                        assert!(!model.is_busy);
                    }
                    TitleBarUpdateState::Checking => assert!(model.is_busy),
                    TitleBarUpdateState::Idle => assert!(!model.is_busy),
                }
            }
            if locale != Locale::EnUs {
                let localized =
                    build_title_bar_update_popover_model(locale, &TitleBarUpdateState::Idle);
                let english =
                    build_title_bar_update_popover_model(Locale::EnUs, &TitleBarUpdateState::Idle);
                assert_ne!(localized.title, english.title);
                assert_ne!(localized.summary, english.summary);
                assert_ne!(localized.check_now_label, english.check_now_label);
                assert_ne!(localized.open_page_label, english.open_page_label);
            }
        }
    }
}
