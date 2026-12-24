//! lang-allow: 内置七语种设置元数据与语种自称
//! 模块化设置注册表与开放扩展契约。
//!
//! 提供七大内置设置模块（Appearance、Background、Display、Language、Network、
//! Updates、PromptsAndBehavior）的七语种标准化描述符、原生复合模块（[`SettingsModuleKind::Composite`]）、
//! 侧栏轻量分组头与置底定位（[`SettingsModulePlacement`]）、开放多语种列表 [`LocaleOption`]，
//! 以及允许宿主应用一行裁剪内置模块、注册自定义或复合业务模块、重排导航顺序或向模块追加
//! 可搜索行插槽的 [`SettingsRegistry`]。
use serde::{Deserialize, Serialize};
use unbound_icons::{FluentColorIcon, FluentIcon};
use unbound_widgets::WidgetIcon;
use unbound_widgets::reorder::{
    LinearOrderOverlay, LinearReconciledNode, ReconciledNode, ReorderLayoutOverlay, SanitizeConfig,
    SourceItem, UserGroupKind, reconcile_hierarchical, reconcile_linear,
};

use unbound_app::i18n::Locale;
use unbound_app::prompt_decisions::{PromptDecisionRegistry, PromptDescriptor};

use super::event::SettingsViewState;
use super::i18n::{LocalizedText, SettingsStrings};
use super::install_artifacts::{
    installation_module_description, installation_module_title, installation_overview_description,
    installation_overview_title,
};

/// 十五大内置设置模块枚举（含 10 个常显通用模块 + 5 个条件内置模块）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuiltinSettingsModule {
    /// 外观与主题（主题模式、界面风格预设、表面材质、强调色、圆角系统与四分类动画）。
    Appearance,
    /// 个性化背景（壁纸、纯色、幻灯片与可读性薄纱）。
    Background,
    /// 显示与字体（UI 缩放、界面字体、等宽字体、字号缩放）。
    Display,
    /// 语言与区域（开放式 BCP-47 语种选择器）。
    Language,
    /// 工作区与标签页（会话恢复、标签页尺寸、垂直标签页、悬停/实时预览与欢迎页）。
    Workspace,
    /// 输入与搜索（滚轮倍率、拖拽防抖、单击冷却、右键菜单模式与拼音/双拼/首字母检索）。
    InputAndSearch,
    /// 快捷键管理（条件内置模块：作用域/冲突筛选、预设方案、多键位录制与导入导出）。
    Shortcuts,
    /// 网络与代理（共享网络档案、代理配置、URL 镜像重写与测速）。
    Network,
    /// 应用更新（检查更新、增量差分下载、脱敏更新日志与重启交接）。
    Updates,
    /// 提示与行为（已记忆弹窗决策、主窗口关闭行为与 UI 调试工具策略）。
    PromptsAndBehavior,
    /// 存储与缓存（缓存目录、容量上限、自动清理与数据根模式切换）。
    Storage,
    /// 诊断与性能（条件内置模块：日志级别、日志落盘、DevTools、遥测、脱敏诊断包与性能门禁）。
    Diagnostics,
    /// MCP 服务与权限（条件内置模块：传输模式、监听端口、Token 鉴权、白名单与分级能力权限）。
    Mcp,
    /// 系统集成与权限（条件内置模块：开机自启、静默托盘、欢迎页、应用能力权限与隐私保护）。
    SystemAndPermissions,
    /// 安装产物管理（条件内置模块：快捷方式、PATH 环境变量、文件关联与修复维护）。
    Installation,
}

impl BuiltinSettingsModule {
    /// 全部十五大内置模块的权威默认注册顺序（Experience 7 项 + System 8 项，`Installation` 位于 `Updates` 之上）。
    pub const ALL: [Self; 15] = [
        Self::Appearance,
        Self::Background,
        Self::Display,
        Self::Language,
        Self::Workspace,
        Self::InputAndSearch,
        Self::Shortcuts,
        Self::Network,
        Self::PromptsAndBehavior,
        Self::Storage,
        Self::Diagnostics,
        Self::Mcp,
        Self::SystemAndPermissions,
        Self::Installation,
        Self::Updates,
    ];

    /// 返回该内置模块所属的权威侧栏分区。
    #[must_use]
    pub const fn default_zone(self) -> SettingsSidebarZone {
        match self {
            Self::Appearance
            | Self::Background
            | Self::Display
            | Self::Language
            | Self::Workspace
            | Self::InputAndSearch
            | Self::Shortcuts => SettingsSidebarZone::Experience,
            Self::Network
            | Self::PromptsAndBehavior
            | Self::Storage
            | Self::Diagnostics
            | Self::Mcp
            | Self::SystemAndPermissions
            | Self::Installation
            | Self::Updates => SettingsSidebarZone::System,
        }
    }

    /// 返回稳定的小写模块标识符。
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Background => "background",
            Self::Display => "display",
            Self::Language => "language",
            Self::Workspace => "workspace",
            Self::InputAndSearch => "input_and_search",
            Self::Shortcuts => "shortcuts",
            Self::Network => "network",
            Self::Updates => "updates",
            Self::PromptsAndBehavior => "prompts_and_behavior",
            Self::Storage => "storage",
            Self::Diagnostics => "diagnostics",
            Self::Mcp => "mcp",
            Self::SystemAndPermissions => "system_and_permissions",
            Self::Installation => "installation",
        }
    }

    /// 返回该内置模块在侧边导航中使用的矢量图标。
    #[must_use]
    pub const fn icon(self) -> FluentIcon {
        match self {
            Self::Appearance => FluentIcon::Palette,
            Self::Background => FluentIcon::Image,
            Self::Display => FluentIcon::Desktop,
            Self::Language => FluentIcon::Globe,
            Self::Workspace => FluentIcon::Window,
            Self::InputAndSearch => FluentIcon::Search,
            Self::Shortcuts => FluentIcon::Keyboard,
            Self::Network => FluentIcon::Cloud,
            Self::Updates => FluentIcon::Sync,
            Self::PromptsAndBehavior => FluentIcon::Settings,
            Self::Storage => FluentIcon::Folder,
            Self::Diagnostics => FluentIcon::Pulse,
            Self::Mcp => FluentIcon::Terminal,
            Self::SystemAndPermissions => FluentIcon::Shield,
            Self::Installation => FluentIcon::Package,
        }
    }

    /// 返回该内置模块在 L1 左侧导航栏默认使用的多色图标。
    #[must_use]
    pub const fn color_icon(self) -> FluentColorIcon {
        match self {
            Self::Appearance => FluentColorIcon::Appearance,
            Self::Background => FluentColorIcon::Background,
            Self::Display => FluentColorIcon::Display,
            Self::Language => FluentColorIcon::Language,
            Self::Workspace => FluentColorIcon::Workspace,
            Self::InputAndSearch => FluentColorIcon::Accessibility,
            Self::Shortcuts => FluentColorIcon::Shortcuts,
            Self::Network => FluentColorIcon::Network,
            Self::Updates => FluentColorIcon::Updates,
            Self::PromptsAndBehavior => FluentColorIcon::Settings,
            Self::Storage => FluentColorIcon::Storage,
            Self::Diagnostics => FluentColorIcon::Performance,
            Self::Mcp => FluentColorIcon::Advanced,
            Self::SystemAndPermissions => FluentColorIcon::PrivacySecurity,
            Self::Installation => FluentColorIcon::Apps,
        }
    }

    /// 判断该内置模块是否为条件内置模块（默认隐藏，仅在运行期激活后展示与参与搜索）。
    #[must_use]
    pub const fn is_conditional(self) -> bool {
        matches!(
            self,
            Self::Shortcuts
                | Self::Diagnostics
                | Self::Mcp
                | Self::SystemAndPermissions
                | Self::Installation
        )
    }

    /// 按字符串标识符匹配内置模块。
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "appearance" => Some(Self::Appearance),
            "background" => Some(Self::Background),
            "display" => Some(Self::Display),
            "language" => Some(Self::Language),
            "workspace" => Some(Self::Workspace),
            "input_and_search" => Some(Self::InputAndSearch),
            "shortcuts" => Some(Self::Shortcuts),
            "network" => Some(Self::Network),
            "updates" => Some(Self::Updates),
            "prompts_and_behavior" => Some(Self::PromptsAndBehavior),
            "storage" => Some(Self::Storage),
            "diagnostics" => Some(Self::Diagnostics),
            "mcp" => Some(Self::Mcp),
            "system_and_permissions" => Some(Self::SystemAndPermissions),
            "installation" => Some(Self::Installation),
            _ => None,
        }
    }
}

/// 统一设置模块标识（内置模块或宿主注册的自定义/复合模块）。
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SettingsModuleId {
    /// 框架内置八大标准模块之一。
    Builtin(BuiltinSettingsModule),
    /// 宿主应用扩展的自定义或复合模块标识。
    Custom(String),
}

impl Default for SettingsModuleId {
    fn default() -> Self {
        Self::Builtin(BuiltinSettingsModule::Appearance)
    }
}

impl SettingsModuleId {
    /// 返回模块的稳定字符串标识。
    #[must_use]
    pub fn id_str(&self) -> &str {
        match self {
            Self::Builtin(builtin) => builtin.id(),
            Self::Custom(custom) => custom.as_str(),
        }
    }

    /// 若为内置模块则返回对应的 [`BuiltinSettingsModule`]。
    #[must_use]
    pub const fn as_builtin(&self) -> Option<BuiltinSettingsModule> {
        match self {
            Self::Builtin(builtin) => Some(*builtin),
            Self::Custom(_) => None,
        }
    }
}

impl From<BuiltinSettingsModule> for SettingsModuleId {
    fn from(module: BuiltinSettingsModule) -> Self {
        Self::Builtin(module)
    }
}

impl From<&str> for SettingsModuleId {
    fn from(id: &str) -> Self {
        match BuiltinSettingsModule::from_id(id) {
            Some(builtin) => Self::Builtin(builtin),
            None => Self::Custom(id.to_owned()),
        }
    }
}

impl From<String> for SettingsModuleId {
    fn from(id: String) -> Self {
        match BuiltinSettingsModule::from_id(&id) {
            Some(builtin) => Self::Builtin(builtin),
            None => Self::Custom(id),
        }
    }
}

/// 设置模块的类别语义（单内置模块、原生复合聚合模块或自定义业务模块）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsModuleKind {
    /// 单个框架内置标准模块。
    Builtin(BuiltinSettingsModule),
    /// 按声明顺序聚合多个内置模块的复合模块（共享单一侧栏入口、搜索聚合与吸顶预览）。
    Composite {
        /// 按渲染与聚合顺序排列的内置模块集合。
        builtins: Vec<BuiltinSettingsModule>,
    },
    /// 宿主应用自定义业务模块。
    Custom,
}

impl SettingsModuleKind {
    /// 判断该模块类别是否包含指定内置模块。
    #[must_use]
    pub fn contains_builtin(&self, builtin: BuiltinSettingsModule) -> bool {
        match self {
            Self::Builtin(b) => *b == builtin,
            Self::Composite { builtins } => builtins.contains(&builtin),
            Self::Custom => false,
        }
    }

    /// 按声明顺序返回该模块包含的内置模块切片（自定义模块返回空切片）。
    #[must_use]
    pub fn builtins(&self) -> &[BuiltinSettingsModule] {
        match self {
            Self::Builtin(b) => core::slice::from_ref(b),
            Self::Composite { builtins } => builtins.as_slice(),
            Self::Custom => &[],
        }
    }
}

/// 设置模块在侧边导航栏中的布局位置。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SettingsModulePlacement {
    /// 主导航滚动区（默认）。
    #[default]
    Primary,
    /// 固定置底区域（位于侧栏底部，与主列表视觉分隔）。
    PinnedBottom,
}

/// 可选语种元数据项（支持宿主任意替换或扩展多语种列表）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocaleOption {
    /// 标准 BCP-47 语言标签（例如 `"en-US"`、`"zh-CN"`、`"ja-JP"`）。
    pub tag: String,
    /// 语言自称显示名（例如 `"English"`、`"简体中文"`）。
    pub native_name: String,
    /// 英文标准名称（例如 `"English (United States)"`、`"Simplified Chinese"`）。
    pub english_name: String,
    /// 可选区域或补充说明副标题。
    pub subtitle: Option<String>,
}

impl LocaleOption {
    /// 构造一个语种选项。
    #[must_use]
    pub fn new(
        tag: impl Into<String>,
        native_name: impl Into<String>,
        english_name: impl Into<String>,
    ) -> Self {
        Self {
            tag: tag.into(),
            native_name: native_name.into(),
            english_name: english_name.into(),
            subtitle: None,
        }
    }

    /// 附加可选副标题说明。
    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 返回内置默认语种列表（首位为 `"auto"` 跟随系统，随后为 `en-US` 与 `zh-CN`）；下游可通过
    /// [`SettingsRegistry::set_locales`] 自由替换或扩展至任意语种集合。
    #[must_use]
    pub fn default_locales() -> Vec<Self> {
        vec![
            Self::new(
                unbound_app::i18n::AUTO_LOCALE_TAG,
                "跟随系统 / Follow System",
                "Follow System",
            )
            .with_subtitle("Auto"),
            Self::new("en-US", "English", "English (United States)").with_subtitle("United States"),
            Self::new("zh-CN", "简体中文", "Simplified Chinese")
                .with_subtitle("Chinese (Simplified)"),
        ]
    }
}

/// 单个可搜索设置项的元数据（供全局多语种搜索索引与跳转高亮定位）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsItemMeta {
    /// 设置项稳定唯一键（如 `"appearance.backdrop"`）。
    pub item_id: String,
    /// 所属模块标识。
    pub module_id: SettingsModuleId,
    /// 可选所属子页面标识（用于面包屑钻入跳转）。
    pub subpage_id: Option<String>,
    /// 多语种标题（必含英文回退）。
    pub title: LocalizedText,
    /// 多语种说明（必含英文回退）。
    pub description: LocalizedText,
    /// 多语种检索关键词（无论当前界面语种如何，均参与搜索匹配）。
    pub keywords: Vec<String>,
}

impl SettingsItemMeta {
    /// 构造单个可搜索设置项元数据。
    #[must_use]
    pub fn new(
        item_id: impl Into<String>,
        module_id: impl Into<SettingsModuleId>,
        title: impl Into<LocalizedText>,
        description: impl Into<LocalizedText>,
    ) -> Self {
        Self {
            item_id: item_id.into(),
            module_id: module_id.into(),
            subpage_id: None,
            title: title.into(),
            description: description.into(),
            keywords: Vec::new(),
        }
    }

    /// 为设置项绑定所属子页面标识（用于面包屑钻入定位）。
    #[must_use]
    pub fn with_subpage(mut self, subpage_id: impl Into<String>) -> Self {
        self.subpage_id = Some(subpage_id.into());
        self
    }

    /// 链式附加检索关键词列表。
    #[must_use]
    pub fn with_keywords(mut self, keywords: Vec<String>) -> Self {
        self.keywords = keywords;
        self
    }

    /// 按当前界面语言返回对应标题。
    #[must_use]
    pub fn title_for(&self, locale: Locale) -> &str {
        self.title.resolve(locale)
    }

    /// 按当前界面语言返回对应说明文本。
    #[must_use]
    pub fn description_for(&self, locale: Locale) -> &str {
        self.description.resolve(locale)
    }
}

/// 单个设置模块的完整注册描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsModuleDescriptor {
    /// 模块唯一标识。
    pub id: SettingsModuleId,
    /// 模块类别语义（单内置模块、复合模块或自定义模块）。
    pub kind: SettingsModuleKind,
    /// 多语种模块标题（必含英文回退）。
    pub title: LocalizedText,
    /// 多语种模块简介（必含英文回退）。
    pub description: LocalizedText,
    /// 模块侧边栏图标单槽（支持 `FluentColorIcon`、`DuotonePreset`、`FluentIcon` 等）。
    pub icon: WidgetIcon,
    /// 侧边栏布局位置（默认 [`SettingsModulePlacement::Primary`]）。
    pub placement: SettingsModulePlacement,
    /// 是否为条件内置模块（默认隐藏，仅在对应运行期状态激活时展示与参与搜索）。
    pub conditional: bool,
    /// 该模块下可供全局搜索索引的设置项清单（复合模块除内置聚合项外可附加自定义扩展项）。
    pub items: Vec<SettingsItemMeta>,
}

impl SettingsModuleDescriptor {
    /// 构造设置模块描述符（`icon` 支持 `FluentColorIcon`、`DuotonePreset`、`FluentIcon` 或 `WidgetIcon`）。
    #[must_use]
    pub fn new(
        id: impl Into<SettingsModuleId>,
        title: impl Into<LocalizedText>,
        description: impl Into<LocalizedText>,
        icon: impl Into<WidgetIcon>,
    ) -> Self {
        let id = id.into();
        let (kind, conditional) = match &id {
            SettingsModuleId::Builtin(builtin) => (
                SettingsModuleKind::Builtin(*builtin),
                builtin.is_conditional(),
            ),
            SettingsModuleId::Custom(_) => (SettingsModuleKind::Custom, false),
        };
        Self {
            id,
            kind,
            title: title.into(),
            description: description.into(),
            icon: icon.into(),
            placement: SettingsModulePlacement::Primary,
            conditional,
            items: Vec::new(),
        }
    }

    /// 构造按声明顺序聚合多个内置模块的复合设置模块描述符（自动去重并保留声明顺序）。
    #[must_use]
    pub fn composite(
        id: impl Into<SettingsModuleId>,
        builtins: Vec<BuiltinSettingsModule>,
        title: impl Into<LocalizedText>,
        description: impl Into<LocalizedText>,
        icon: impl Into<WidgetIcon>,
    ) -> Self {
        let mut unique_builtins = Vec::with_capacity(builtins.len());
        for builtin in builtins {
            if !unique_builtins.contains(&builtin) {
                unique_builtins.push(builtin);
            }
        }
        let conditional =
            !unique_builtins.is_empty() && unique_builtins.iter().all(|b| b.is_conditional());
        Self {
            id: id.into(),
            kind: SettingsModuleKind::Composite {
                builtins: unique_builtins,
            },
            title: title.into(),
            description: description.into(),
            icon: icon.into(),
            placement: SettingsModulePlacement::Primary,
            conditional,
            items: Vec::new(),
        }
    }

    /// 链式替换模块侧边栏图标。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// 链式设置模块在侧边栏中的布局位置（主导航区或置底固定区）。
    #[must_use]
    pub const fn with_placement(mut self, placement: SettingsModulePlacement) -> Self {
        self.placement = placement;
        self
    }

    /// 链式设置模块是否为条件显示模块（未激活时默认隐藏）。
    #[must_use]
    pub const fn with_conditional(mut self, conditional: bool) -> Self {
        self.conditional = conditional;
        self
    }

    /// 链式附加模块内可搜索设置项清单。
    #[must_use]
    pub fn with_items(mut self, items: Vec<SettingsItemMeta>) -> Self {
        self.items = items;
        self
    }

    /// 按当前界面语言返回对应模块标题。
    #[must_use]
    pub fn title_for(&self, locale: Locale) -> &str {
        self.title.resolve(locale)
    }

    /// 按当前界面语言返回对应模块简介。
    #[must_use]
    pub fn description_for(&self, locale: Locale) -> &str {
        self.description.resolve(locale)
    }
}

/// 固定底栏槽位最大允许条目数（硬限）。
pub const SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS: usize = 2;

/// 设置侧栏扁平一级项舒适建议上限（对齐 Windows 11 扁平低噪侧栏规范）。
pub const SETTINGS_SIDEBAR_RECOMMENDED_MAX_ITEMS: usize = 10;

/// 设置侧栏扁平一级项硬上限（超出预算时应通过父域钻入卡下沉为二级子页，禁止恢复侧栏分组小标题）。
pub const SETTINGS_SIDEBAR_HARD_MAX_ITEMS: usize = 12;

/// 复合内置模块次级内置页的二级子页标识前缀（如 `builtin:background`、`builtin:display`）。
pub const COMPOSITE_BUILTIN_SUBPAGE_PREFIX: &str = "builtin:";

/// 构造复合内置模块次级内置页的规范二级子页 ID。
#[must_use]
pub fn composite_builtin_subpage_id(builtin: BuiltinSettingsModule) -> String {
    format!("{COMPOSITE_BUILTIN_SUBPAGE_PREFIX}{}", builtin.id())
}

/// 解析复合内置模块次级内置页 ID 对应的 [`BuiltinSettingsModule`]。
#[must_use]
pub fn parse_composite_builtin_subpage_id(subpage_id: &str) -> Option<BuiltinSettingsModule> {
    let raw = subpage_id.strip_prefix(COMPOSITE_BUILTIN_SUBPAGE_PREFIX)?;
    BuiltinSettingsModule::ALL
        .iter()
        .copied()
        .find(|builtin| builtin.id() == raw)
}

/// 设置侧栏三段式权威分区。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SettingsSidebarZone {
    /// 顶部通用体验区（外观、背景、显示与字体、语言与区域、动效）。
    Experience,
    /// 中部宿主应用业务区（默认自定义模块归属区，支持命名分组与区内排序）。
    #[default]
    App,
    /// 末尾系统与维护区（网络与代理、提示与行为、更新及宿主追加的系统尾项）。
    System,
}

/// 侧栏单源纯函数投影条目（由声明式视图与画布门面统一消费）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidebarEntry {
    /// 轻量分组标题（纯视觉非交互节点，焦点与命中跳过）。
    Header {
        /// 当前语种解析后的分组标题文本。
        title: String,
    },
    /// 分区 1px 分隔线（纯视觉非交互节点，自动折叠空区并剔除首尾及连续孤儿线）。
    Separator,
    /// 用户自定义 1px 分隔线（键位于 `user_sep:{n}` 命名空间，支持右键删除与重排）。
    UserSeparator {
        /// 单调递增的用户分隔线稳定键。
        id: String,
    },
    /// 单层用户可折叠分组（硬限 1 层，禁止组内再建组；支持折叠展开、内联重命名与无损解散）。
    CollapsibleGroup {
        /// 单调递增的用户分组稳定键（`user_grp:{n}`）。
        id: String,
        /// 已清洗的分组标题。
        title: String,
        /// 当前是否处于折叠态。
        collapsed: bool,
        /// 组内有序投影子条目（仅包含模块项或用户分隔线）。
        children: Vec<SidebarEntry>,
    },
    /// 可交互的设置模块导航项。
    Item {
        /// 指向 [`SettingsRegistry::modules`] 的真实下标（用于动作编解码）。
        module_index: usize,
        /// 模块唯一标识。
        module_id: SettingsModuleId,
    },
}

/// 侧栏固定底栏投影项（硬限 ≤ 2 项）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarFooterItem {
    /// 指向 [`SettingsRegistry::modules`] 的真实下标。
    pub module_index: usize,
    /// 模块唯一标识。
    pub module_id: SettingsModuleId,
}

/// 侧栏单源投影结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SidebarProjection {
    /// 主滚动区投影条目序列（保证无首尾与连续孤儿分隔线）。
    pub entries: Vec<SidebarEntry>,
    /// 固定底栏投影项（硬限 ≤ 2 项；空时不占高度也不绘制顶部分隔线）。
    pub footer_items: Vec<SidebarFooterItem>,
}

impl SidebarProjection {
    /// 按展示顺序扁平收集主滚动区内全部设置模块项（含单层可折叠分组内的模块项）。
    #[must_use]
    pub fn flatten_main_items(&self) -> Vec<(usize, SettingsModuleId)> {
        fn collect(entries: &[SidebarEntry], out: &mut Vec<(usize, SettingsModuleId)>) {
            for entry in entries {
                match entry {
                    SidebarEntry::Item {
                        module_index,
                        module_id,
                    } => out.push((*module_index, module_id.clone())),
                    SidebarEntry::CollapsibleGroup { children, .. } => collect(children, out),
                    SidebarEntry::Header { .. }
                    | SidebarEntry::Separator
                    | SidebarEntry::UserSeparator { .. } => {}
                }
            }
        }
        let mut out = Vec::new();
        collect(&self.entries, &mut out);
        out
    }
}

/// 标准桌面预设中聚合 `Appearance`、`Background`、`Display` 的复合常规模块稳定标识。
pub const STANDARD_GENERAL_MODULE_ID: &str = "general";

/// 五语种顶层设置页签标准文案常量（`en-US` / `zh-CN` / `zh-TW` / `ja-JP` / `ko-KR`）。
pub const SETTINGS_PAGE_TITLE: [(&str, &str); 5] = [
    ("en-US", "Settings"),
    ("zh-CN", "设置"),
    ("zh-TW", "設定"),
    ("ja-JP", "設定"),
    ("ko-KR", "설정"),
];

/// 按 [`Locale`] 解析顶层设置页签标准标题（未知语种回退英文 `"Settings"`）。
#[must_use]
pub const fn settings_page_title(locale: Locale) -> &'static str {
    match locale {
        Locale::ZhCn => "设置",
        Locale::ZhTw => "設定",
        Locale::JaJp => "設定",
        Locale::KoKr => "설정",
        Locale::EnUs | Locale::DeDe | Locale::FrFr => "Settings",
    }
}

/// 返回标准桌面预设复合常规模块 `general` 的五语种标题（`常规与外观` / `General & Appearance`）。
#[must_use]
pub fn standard_general_module_title() -> LocalizedText {
    five_locale(
        "General & Appearance",
        "常规与外观",
        "一般與外觀",
        "一般と外観",
        "일반 및 모양",
    )
}

/// 返回标准桌面预设复合常规模块 `general` 的五语种简介。
#[must_use]
pub fn standard_general_module_description() -> LocalizedText {
    five_locale(
        "Theme, background, display scaling, fonts, and frame pacing",
        "主题、背景、显示缩放、字体与帧率节流",
        "主題、背景、顯示縮放、字型與影格率節流",
        "テーマ、背景、表示スケーリング、フォント、フレーム制御",
        "테마, 배경, 디스플레이 배율, 글꼴 및 프레임 제어",
    )
}

/// 标准桌面设置预设的可选通用模块能力开关。
///
/// 默认仅启用最小三段式闭环（`Experience`: `general` + `Language`；`System`: `Network` +
/// `PromptsAndBehavior` + `Updates`）。其余通用模块通过本结构体按白名单显式开启：
/// - 可选 `App` 区模块按框架权威顺序排列：`workspace`、`input_and_search`、`shortcuts`、
///   `storage`、`mcp`、`system_and_permissions`；
/// - 可选 `System` 区模块按框架权威顺序排列于 `PromptsAndBehavior` 与 `Updates` 之间：
///   `diagnostics`、`installation`。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StandardDesktopCapabilities {
    /// 是否启用工作区与标签页模块（`App` 区）。
    pub workspace: bool,
    /// 是否启用输入与搜索模块（`App` 区）。
    pub input_and_search: bool,
    /// 是否启用快捷键管理模块（`App` 区）。
    pub shortcuts: bool,
    /// 是否启用存储与缓存模块（`App` 区；启用时统一重置入口挂载于此页脚）。
    pub storage: bool,
    /// 是否启用 MCP 服务与权限模块（`App` 区）。
    pub mcp: bool,
    /// 是否启用系统集成与权限模块（`App` 区）。
    pub system_and_permissions: bool,
    /// 是否启用诊断与性能模块（`System` 区，`Updates` 之上）。
    pub diagnostics: bool,
    /// 是否启用安装产物管理模块（`System` 区，`Updates` 之上）。
    pub installation: bool,
}

impl StandardDesktopCapabilities {
    /// 最小能力集（仅保留 `general`、`Language`、`Network`、`PromptsAndBehavior`、`Updates`）。
    #[must_use]
    pub const fn minimal() -> Self {
        Self {
            workspace: false,
            input_and_search: false,
            shortcuts: false,
            storage: false,
            mcp: false,
            system_and_permissions: false,
            diagnostics: false,
            installation: false,
        }
    }

    /// 全开能力集（开启全部 6 个可选 `App` 模块与全部 2 个可选 `System` 模块）。
    #[must_use]
    pub const fn all() -> Self {
        Self {
            workspace: true,
            input_and_search: true,
            shortcuts: true,
            storage: true,
            mcp: true,
            system_and_permissions: true,
            diagnostics: true,
            installation: true,
        }
    }
}

/// 标准桌面预设下各内置模块所属的权威侧栏分区。
#[must_use]
const fn standard_desktop_zone_for(builtin: BuiltinSettingsModule) -> SettingsSidebarZone {
    match builtin {
        BuiltinSettingsModule::Appearance
        | BuiltinSettingsModule::Background
        | BuiltinSettingsModule::Display
        | BuiltinSettingsModule::Language => SettingsSidebarZone::Experience,
        BuiltinSettingsModule::Workspace
        | BuiltinSettingsModule::InputAndSearch
        | BuiltinSettingsModule::Shortcuts
        | BuiltinSettingsModule::Storage
        | BuiltinSettingsModule::Mcp
        | BuiltinSettingsModule::SystemAndPermissions => SettingsSidebarZone::App,
        BuiltinSettingsModule::Network
        | BuiltinSettingsModule::PromptsAndBehavior
        | BuiltinSettingsModule::Diagnostics
        | BuiltinSettingsModule::Installation
        | BuiltinSettingsModule::Updates => SettingsSidebarZone::System,
    }
}

/// 统一重置与清理（`ResetRuntimeState`）宿主承载模块策略。
///
/// 通过显式策略替代硬编码二选一回落，避免自绘「存储与缓存」页的宿主在 `Updates` 页出现双重置入口，
/// 或在裁剪 `Storage` 与 `Updates` 后静默失控。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ResetCleanupHostPolicy {
    /// 自动选择：优先挂载至 `Storage`；未启用 `Storage` 时回落至 `Updates`；两者皆无返回 `None`。
    #[default]
    Auto,
    /// 显式挂载至指定内置模块（未注册时返回 `None`）。
    Builtin(BuiltinSettingsModule),
    /// 显式挂载至指定宿主自定义模块（未注册时返回 `None`）。
    Custom(SettingsModuleId),
    /// 显式禁用框架内置统一重置入口（由宿主自行承载或隐藏）。
    Disabled,
}

/// 模块化设置系统核心注册表与统筹管理器。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsRegistry {
    modules: Vec<SettingsModuleDescriptor>,
    /// 模块 ID 到侧栏分区的显式映射。
    module_zones: std::collections::HashMap<SettingsModuleId, SettingsSidebarZone>,
    /// 固定底栏模块 ID 顺序列表（硬限 ≤ 2 项）。
    footer_order: Vec<SettingsModuleId>,
    locales: Vec<LocaleOption>,
    search_enabled: bool,
    prompt_decisions: PromptDecisionRegistry,
    /// 是否由 [`Self::with_standard_desktop_preset`] 构建（决定可选通用模块归属 `App` 区）。
    standard_desktop_preset: bool,
    /// 统一重置与清理区块承载模块策略。
    reset_cleanup_host_policy: ResetCleanupHostPolicy,
}

impl Default for SettingsRegistry {
    fn default() -> Self {
        Self::with_default_modules()
    }
}

impl SettingsRegistry {
    /// 创建空白模块注册表（不含内置平铺模块，便于宿主从零组装复合模块与自定义模块）。
    #[must_use]
    pub fn empty() -> Self {
        Self {
            modules: Vec::new(),
            module_zones: std::collections::HashMap::new(),
            footer_order: Vec::new(),
            locales: LocaleOption::default_locales(),
            search_enabled: true,
            prompt_decisions: PromptDecisionRegistry::with_builtins(),
            standard_desktop_preset: false,
            reset_cleanup_host_policy: ResetCleanupHostPolicy::Auto,
        }
    }

    /// 创建默认配置：开启全部 15 大内置原子模块、启用全局搜索、注册默认语种表、内置弹窗决策注册表与全部可搜索设置项。
    #[must_use]
    pub fn with_default_modules() -> Self {
        let mut module_zones =
            std::collections::HashMap::with_capacity(BuiltinSettingsModule::ALL.len());
        let modules = BuiltinSettingsModule::ALL
            .into_iter()
            .map(|builtin| {
                module_zones.insert(SettingsModuleId::Builtin(builtin), builtin.default_zone());
                builtin_module_descriptor(builtin)
            })
            .collect();
        Self {
            modules,
            module_zones,
            footer_order: Vec::new(),
            locales: LocaleOption::default_locales(),
            search_enabled: true,
            prompt_decisions: PromptDecisionRegistry::with_builtins(),
            standard_desktop_preset: false,
            reset_cleanup_host_policy: ResetCleanupHostPolicy::Auto,
        }
    }

    /// 创建统一标准桌面设置预设（三段式权威骨架）：
    /// - `Experience`：`general`（复合 `Appearance + Background + Display`）→ `Language`；
    /// - `App`：按白名单能力开关开启可选通用模块（`workspace`、`input_and_search`、`shortcuts`、
    ///   `storage`、`mcp`、`system_and_permissions`），宿主自定义分组继续挂载于此区；
    /// - `System`：`Network` → `PromptsAndBehavior` → 可选 `Diagnostics` → 可选 `Installation` → `Updates` 置底。
    #[must_use]
    pub fn with_standard_desktop_preset(caps: &StandardDesktopCapabilities) -> Self {
        let mut registry = Self {
            modules: Vec::new(),
            module_zones: std::collections::HashMap::new(),
            footer_order: Vec::new(),
            locales: LocaleOption::default_locales(),
            search_enabled: true,
            prompt_decisions: PromptDecisionRegistry::with_builtins(),
            standard_desktop_preset: true,
            reset_cleanup_host_policy: ResetCleanupHostPolicy::Auto,
        };

        // 1. Experience 区：general 复合页 -> Language
        let general = SettingsModuleDescriptor::composite(
            STANDARD_GENERAL_MODULE_ID,
            vec![
                BuiltinSettingsModule::Appearance,
                BuiltinSettingsModule::Background,
                BuiltinSettingsModule::Display,
            ],
            standard_general_module_title(),
            standard_general_module_description(),
            WidgetIcon::fluent_color(BuiltinSettingsModule::Appearance.color_icon()),
        );
        registry.register_module_in_zone(SettingsSidebarZone::Experience, general);
        registry.push_standard_builtin(BuiltinSettingsModule::Language);

        // 2. App 区：按权威顺序开启白名单可选通用模块
        let app_optionals = [
            (caps.workspace, BuiltinSettingsModule::Workspace),
            (caps.input_and_search, BuiltinSettingsModule::InputAndSearch),
            (caps.shortcuts, BuiltinSettingsModule::Shortcuts),
            (caps.storage, BuiltinSettingsModule::Storage),
            (caps.mcp, BuiltinSettingsModule::Mcp),
            (
                caps.system_and_permissions,
                BuiltinSettingsModule::SystemAndPermissions,
            ),
        ];
        for (enabled, builtin) in app_optionals {
            if enabled {
                registry.push_standard_builtin(builtin);
            }
        }

        // 3. System 区：Network -> PromptsAndBehavior -> 可选 Diagnostics -> 可选 Installation -> Updates
        registry.push_standard_builtin(BuiltinSettingsModule::Network);
        registry.push_standard_builtin(BuiltinSettingsModule::PromptsAndBehavior);
        if caps.diagnostics {
            registry.push_standard_builtin(BuiltinSettingsModule::Diagnostics);
        }
        if caps.installation {
            registry.push_standard_builtin(BuiltinSettingsModule::Installation);
        }
        registry.push_standard_builtin(BuiltinSettingsModule::Updates);

        registry
    }

    /// 内部按标准桌面分区顺序直接推入内置模块。
    fn push_standard_builtin(&mut self, builtin: BuiltinSettingsModule) {
        let id = SettingsModuleId::Builtin(builtin);
        self.module_zones
            .insert(id, standard_desktop_zone_for(builtin));
        self.modules.push(builtin_module_descriptor(builtin));
    }

    /// 是否由 [`Self::with_standard_desktop_preset`] 构建。
    #[must_use]
    pub const fn is_standard_desktop_preset(&self) -> bool {
        self.standard_desktop_preset
    }

    /// 判断注册表中是否存在包含指定内置模块（含复合模块聚合）的条目。
    #[must_use]
    pub fn has_builtin_module(&self, builtin: BuiltinSettingsModule) -> bool {
        self.modules
            .iter()
            .any(|module| module.kind.contains_builtin(builtin))
    }

    /// 显式设置「统一重置与清理」区块的承载模块策略。
    #[must_use]
    pub fn with_reset_cleanup_host(mut self, policy: ResetCleanupHostPolicy) -> Self {
        self.reset_cleanup_host_policy = policy;
        self
    }

    /// 返回当前注册表下「统一重置与清理」（`ResetRuntimeState`）的唯一承载模块。
    ///
    /// - [`ResetCleanupHostPolicy::Auto`]：启用 `Storage` 时挂载至 `Storage`；否则若启用 `Updates`
    ///   则回落至 `Updates`；两者皆无则返回 `None`；
    /// - [`ResetCleanupHostPolicy::Builtin`]：仅当指定内置模块已注册时返回 `Some(...)`；
    /// - [`ResetCleanupHostPolicy::Custom`]：仅当指定模块 ID 已注册时返回 `Some(...)`；
    /// - [`ResetCleanupHostPolicy::Disabled`]：始终返回 `None`。
    #[must_use]
    pub fn reset_cleanup_host_module(&self) -> Option<SettingsModuleId> {
        match &self.reset_cleanup_host_policy {
            ResetCleanupHostPolicy::Auto => {
                if self.has_builtin_module(BuiltinSettingsModule::Storage) {
                    Some(SettingsModuleId::Builtin(BuiltinSettingsModule::Storage))
                } else if self.has_builtin_module(BuiltinSettingsModule::Updates) {
                    Some(SettingsModuleId::Builtin(BuiltinSettingsModule::Updates))
                } else {
                    None
                }
            }
            ResetCleanupHostPolicy::Builtin(builtin) => self
                .has_builtin_module(*builtin)
                .then_some(SettingsModuleId::Builtin(*builtin)),
            ResetCleanupHostPolicy::Custom(id) => self
                .modules
                .iter()
                .any(|module| &module.id == id)
                .then(|| id.clone()),
            ResetCleanupHostPolicy::Disabled => None,
        }
    }

    /// 返回模块所属的侧栏分区（固定底栏模块返回 `None`）。
    #[must_use]
    pub fn zone_of(&self, id: &SettingsModuleId) -> Option<SettingsSidebarZone> {
        if !self.modules.iter().any(|m| &m.id == id) || self.footer_order.contains(id) {
            return None;
        }
        Some(self.effective_zone_for(id))
    }

    /// 内部解析模块的有效分区。
    fn effective_zone_for(&self, id: &SettingsModuleId) -> SettingsSidebarZone {
        match id {
            SettingsModuleId::Builtin(builtin) if self.standard_desktop_preset => {
                standard_desktop_zone_for(*builtin)
            }
            SettingsModuleId::Builtin(builtin) => builtin.default_zone(),
            SettingsModuleId::Custom(_) => self
                .module_zones
                .get(id)
                .copied()
                .unwrap_or(SettingsSidebarZone::App),
        }
    }

    /// 内部按三段式分区 + 底栏顺序重整 `self.modules`，保持各区内相对顺序不变。
    fn normalize_zone_order(&mut self) {
        let mut exp = Vec::new();
        let mut app = Vec::new();
        let mut sys = Vec::new();
        let mut footer = Vec::new();

        for module in core::mem::take(&mut self.modules) {
            if self.footer_order.contains(&module.id) {
                footer.push(module);
            } else {
                match self.effective_zone_for(&module.id) {
                    SettingsSidebarZone::Experience => exp.push(module),
                    SettingsSidebarZone::App => app.push(module),
                    SettingsSidebarZone::System => sys.push(module),
                }
            }
        }

        // 底栏按 footer_order 顺序排列。
        let mut ordered_footer = Vec::with_capacity(footer.len());
        for fid in &self.footer_order {
            if let Some(pos) = footer.iter().position(|m| &m.id == fid) {
                ordered_footer.push(footer.remove(pos));
            }
        }
        ordered_footer.extend(footer);

        exp.extend(app);
        exp.extend(sys);
        exp.extend(ordered_footer);
        self.modules = exp;
    }

    /// 内部合并额外可搜索设置项（按 `item_id` 去重覆盖或追加）。
    fn merge_items(target: &mut SettingsModuleDescriptor, items: Vec<SettingsItemMeta>) {
        let owner_id = target.id.clone();
        for mut item in items {
            item.module_id = owner_id.clone();
            if let Some(existing) = target
                .items
                .iter_mut()
                .find(|existing| existing.item_id == item.item_id)
            {
                *existing = item;
            } else {
                target.items.push(item);
            }
        }
    }

    /// 移除指定模块（支持传入 [`BuiltinSettingsModule`]、[`SettingsModuleId`] 或 `&str`）。
    pub fn without_module(&mut self, id: impl Into<SettingsModuleId>) -> &mut Self {
        let target = id.into();
        self.modules.retain(|module| module.id != target);
        self.module_zones.remove(&target);
        self.footer_order.retain(|fid| fid != &target);
        self
    }

    /// 注册或覆盖一个设置模块。
    ///
    /// - 对自定义模块：默认归入 [`SettingsSidebarZone::App`]（若显式设置了
    ///   [`SettingsModulePlacement::PinnedBottom`] 则委托至 [`Self::register_footer_module`]）；
    /// - 对内置模块（[`SettingsModuleId::Builtin`]）：**禁止覆盖内置标题、图标与所属分区**，
    ///   仅合并额外可搜索设置项。
    pub fn register_module(&mut self, desc: SettingsModuleDescriptor) -> &mut Self {
        if let SettingsModuleId::Builtin(builtin) = desc.id {
            let zone = self.effective_zone_for(&desc.id);
            self.module_zones.insert(desc.id.clone(), zone);
            self.footer_order.retain(|fid| fid != &desc.id);
            if let Some(existing) = self.modules.iter_mut().find(|m| m.id == desc.id) {
                Self::merge_items(existing, desc.items);
            } else {
                let mut canonical = builtin_module_descriptor(builtin);
                Self::merge_items(&mut canonical, desc.items);
                self.modules.push(canonical);
                self.normalize_zone_order();
            }
            return self;
        }

        if desc.placement == SettingsModulePlacement::PinnedBottom {
            return self.register_footer_module(desc);
        }

        let zone = self
            .module_zones
            .get(&desc.id)
            .copied()
            .filter(|_| !self.footer_order.contains(&desc.id))
            .unwrap_or(SettingsSidebarZone::App);
        self.register_module_in_zone(zone, desc)
    }

    /// 显式按分区注册模块（支持宿主向 [`SettingsSidebarZone::System`] 追加系统尾项）。
    ///
    /// 若传入内置模块，仍受内置防篡改约束保护（仅合并额外可搜索项）。
    pub fn register_module_in_zone(
        &mut self,
        zone: SettingsSidebarZone,
        mut desc: SettingsModuleDescriptor,
    ) -> &mut Self {
        if matches!(desc.id, SettingsModuleId::Builtin(_)) {
            return self.register_module(desc);
        }
        desc.placement = SettingsModulePlacement::Primary;
        self.footer_order.retain(|fid| fid != &desc.id);
        let prev_zone = self.module_zones.insert(desc.id.clone(), zone);
        if let Some(existing) = self.modules.iter_mut().find(|m| m.id == desc.id) {
            *existing = desc;
            if prev_zone != Some(zone) {
                self.normalize_zone_order();
            }
        } else {
            self.modules.push(desc);
            self.normalize_zone_order();
        }
        self
    }

    /// 注册固定底栏模块（硬限至多 2 项；超出时触发 `debug_assert!` 并在 release 静默回落至 `System` 尾区）。
    pub fn register_footer_module(&mut self, mut desc: SettingsModuleDescriptor) -> &mut Self {
        if matches!(desc.id, SettingsModuleId::Builtin(_)) {
            return self.register_module(desc);
        }
        if self.footer_order.contains(&desc.id) {
            desc.placement = SettingsModulePlacement::PinnedBottom;
            if let Some(existing) = self.modules.iter_mut().find(|m| m.id == desc.id) {
                *existing = desc;
            }
            return self;
        }
        if self.footer_order.len() >= SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS {
            debug_assert!(
                false,
                "SettingsRegistry footer supports at most {SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS} modules"
            );
            desc.placement = SettingsModulePlacement::Primary;
            return self.register_module_in_zone(SettingsSidebarZone::System, desc);
        }
        desc.placement = SettingsModulePlacement::PinnedBottom;
        self.modules.retain(|m| m.id != desc.id);
        self.module_zones.remove(&desc.id);
        self.footer_order.push(desc.id.clone());
        self.modules.push(desc);
        self.normalize_zone_order();
        self
    }

    /// 在 [`SettingsSidebarZone::App`] 区内按指定下标位置插入设置模块（仅在 `App` 区内生效，越界自动夹紧）。
    ///
    /// 若传入内置模块则保持其内置分区与元数据不变，仅合并可搜索项。
    pub fn insert_module_at(
        &mut self,
        index: usize,
        mut desc: SettingsModuleDescriptor,
    ) -> &mut Self {
        if matches!(desc.id, SettingsModuleId::Builtin(_)) {
            return self.register_module(desc);
        }
        desc.placement = SettingsModulePlacement::Primary;
        self.footer_order.retain(|fid| fid != &desc.id);
        self.module_zones
            .insert(desc.id.clone(), SettingsSidebarZone::App);
        self.modules.retain(|m| m.id != desc.id);

        let mut exp = Vec::new();
        let mut app = Vec::new();
        let mut sys = Vec::new();
        let mut footer = Vec::new();
        for m in core::mem::take(&mut self.modules) {
            if self.footer_order.contains(&m.id) {
                footer.push(m);
            } else {
                match self.effective_zone_for(&m.id) {
                    SettingsSidebarZone::Experience => exp.push(m),
                    SettingsSidebarZone::App => app.push(m),
                    SettingsSidebarZone::System => sys.push(m),
                }
            }
        }
        let clamped = index.min(app.len());
        app.insert(clamped, desc);
        exp.extend(app);
        exp.extend(sys);
        exp.extend(footer);
        self.modules = exp;
        self
    }

    /// 仅在 [`SettingsSidebarZone::App`] 区内按指定顺序重排模块；`Experience` 与 `System` 顺序受锁定不受影响。
    pub fn reorder_modules(&mut self, order: &[SettingsModuleId]) -> &mut Self {
        let mut exp = Vec::new();
        let mut app = Vec::new();
        let mut sys = Vec::new();
        let mut footer = Vec::new();
        for m in core::mem::take(&mut self.modules) {
            if self.footer_order.contains(&m.id) {
                footer.push(m);
            } else {
                match self.effective_zone_for(&m.id) {
                    SettingsSidebarZone::Experience => exp.push(m),
                    SettingsSidebarZone::App => app.push(m),
                    SettingsSidebarZone::System => sys.push(m),
                }
            }
        }
        let mut reordered_app = Vec::with_capacity(app.len());
        for id in order {
            if let Some(pos) = app.iter().position(|m| &m.id == id) {
                reordered_app.push(app.remove(pos));
            }
        }
        reordered_app.extend(app);
        exp.extend(reordered_app);
        exp.extend(sys);
        exp.extend(footer);
        self.modules = exp;
        self
    }

    /// 判断指定模块描述符在给定运行期状态下是否可见（未激活的条件模块默认隐藏）。
    #[must_use]
    pub fn is_module_visible(
        module: &SettingsModuleDescriptor,
        state: Option<&SettingsViewState>,
    ) -> bool {
        if !module.conditional {
            return true;
        }
        let builtins = module.kind.builtins();
        if builtins.is_empty() {
            return false;
        }
        builtins
            .iter()
            .filter(|b| b.is_conditional())
            .any(|&b| state.is_some_and(|s| s.is_builtin_conditional_active(b)))
    }

    /// 判断指定模块标识在当前注册表与运行期状态下是否已注册且可见。
    #[must_use]
    pub fn is_module_id_visible(
        &self,
        id: &SettingsModuleId,
        state: Option<&SettingsViewState>,
    ) -> bool {
        self.find_module(id)
            .is_some_and(|module| Self::is_module_visible(module, state))
    }

    /// 返回当前可见的首个设置模块标识（按主导航区优先、其次固定底栏顺序）。
    #[must_use]
    pub fn first_visible_module_id(
        &self,
        state: Option<&SettingsViewState>,
    ) -> Option<SettingsModuleId> {
        let proj = self.project_sidebar_filtered(Locale::EnUs, state);
        if let Some((_, first_main)) = proj.flatten_main_items().into_iter().next() {
            return Some(first_main);
        }
        proj.footer_items
            .into_iter()
            .next()
            .map(|item| item.module_id)
    }

    /// 若 `current` 在当前注册表与运行期状态下不可见（如未激活条件模块或已裁剪模块），自动回退至首个可见模块。
    #[must_use]
    pub fn resolve_visible_active_module(
        &self,
        current: &SettingsModuleId,
        state: Option<&SettingsViewState>,
    ) -> SettingsModuleId {
        if self.is_module_id_visible(current, state) {
            return current.clone();
        }
        self.first_visible_module_id(state)
            .unwrap_or_else(|| current.clone())
    }

    /// 纯函数侧栏投影器：按三段式分区与固定底栏生成带分组头与去孤儿分隔线的 [`SidebarProjection`]。
    ///
    /// 保持既有签名不变，默认过滤未激活的条件内置模块（例如未检测到安装产物时的 `Installation`）。
    #[must_use]
    pub fn project_sidebar(&self, locale: Locale) -> SidebarProjection {
        self.project_sidebar_filtered(locale, None)
    }

    /// 按运行期 [`SettingsViewState`] 条件过滤的纯函数侧栏投影器。
    #[must_use]
    pub fn project_sidebar_for_state(
        &self,
        locale: Locale,
        state: &SettingsViewState,
    ) -> SidebarProjection {
        self.project_sidebar_filtered(locale, Some(state))
    }

    /// 统计当前可见的设置侧栏一级项总数（含固定底栏，不含分隔线）。
    #[must_use]
    pub fn visible_sidebar_item_count(&self, state: Option<&SettingsViewState>) -> usize {
        self.modules
            .iter()
            .filter(|module| Self::is_module_visible(module, state))
            .count()
    }

    /// 判断当前可见的设置侧栏一级项是否超出硬上限 [`SETTINGS_SIDEBAR_HARD_MAX_ITEMS`]（`12`）。
    ///
    /// 用于宿主集成测试与规范门禁校验：若返回 `true`，应将低频或重型子模块通过父域钻入卡
    /// 下沉为二级子页，而非恢复静态侧栏分组小标题。
    #[must_use]
    pub fn exceeds_sidebar_hard_limit(&self, state: Option<&SettingsViewState>) -> bool {
        self.visible_sidebar_item_count(state) > SETTINGS_SIDEBAR_HARD_MAX_ITEMS
    }

    /// 内部带条件状态过滤的侧栏投影核心实现。
    fn project_sidebar_filtered(
        &self,
        locale: Locale,
        state: Option<&SettingsViewState>,
    ) -> SidebarProjection {
        let mut exp: Vec<(usize, &SettingsModuleDescriptor)> = Vec::new();
        let mut app: Vec<(usize, &SettingsModuleDescriptor)> = Vec::new();
        let mut sys: Vec<(usize, &SettingsModuleDescriptor)> = Vec::new();
        let mut footer_items: Vec<SidebarFooterItem> = Vec::new();

        for (idx, module) in self.modules.iter().enumerate() {
            if !Self::is_module_visible(module, state) {
                continue;
            }
            if self.footer_order.contains(&module.id)
                && footer_items.len() < SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS
            {
                footer_items.push(SidebarFooterItem {
                    module_index: idx,
                    module_id: module.id.clone(),
                });
                continue;
            }
            match self.effective_zone_for(&module.id) {
                SettingsSidebarZone::Experience => exp.push((idx, module)),
                SettingsSidebarZone::App => app.push((idx, module)),
                SettingsSidebarZone::System => sys.push((idx, module)),
            }
        }

        let mut entries = Vec::new();
        let mut has_prev_zone = false;
        for zone_items in [exp, app, sys] {
            if zone_items.is_empty() {
                continue;
            }
            if has_prev_zone {
                entries.push(SidebarEntry::Separator);
            }
            let _ = locale;
            for (module_index, module) in zone_items {
                entries.push(SidebarEntry::Item {
                    module_index,
                    module_id: module.id.clone(),
                });
            }
            has_prev_zone = true;
        }

        SidebarProjection {
            entries,
            footer_items,
        }
    }

    /// 按 ADR-0079 三段式默认顺序生成主滚动区的初始 [`ReorderLayoutOverlay`]（不含固定底栏项与未激活条件模块）。
    #[must_use]
    pub fn default_sidebar_overlay(&self) -> ReorderLayoutOverlay {
        self.default_sidebar_overlay_filtered(None)
    }

    /// 按运行期 [`SettingsViewState`] 过滤生成主滚动区的初始 [`ReorderLayoutOverlay`]。
    #[must_use]
    pub fn default_sidebar_overlay_for_state(
        &self,
        state: &SettingsViewState,
    ) -> ReorderLayoutOverlay {
        self.default_sidebar_overlay_filtered(Some(state))
    }

    fn default_sidebar_overlay_filtered(
        &self,
        state: Option<&SettingsViewState>,
    ) -> ReorderLayoutOverlay {
        let mut exp = Vec::new();
        let mut app = Vec::new();
        let mut sys = Vec::new();
        let mut footer_count = 0usize;

        for module in &self.modules {
            if !Self::is_module_visible(module, state) {
                continue;
            }
            if self.footer_order.contains(&module.id)
                && footer_count < SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS
            {
                footer_count = footer_count.saturating_add(1);
                continue;
            }
            let key = module.id.id_str().to_owned();
            match self.effective_zone_for(&module.id) {
                SettingsSidebarZone::Experience => exp.push(key),
                SettingsSidebarZone::App => app.push(key),
                SettingsSidebarZone::System => sys.push(key),
            }
        }

        exp.extend(app);
        exp.extend(sys);
        ReorderLayoutOverlay::from_item_ids(exp)
    }

    /// 按默认顺序生成固定底栏（硬限 `<= 2` 项）的初始 [`LinearOrderOverlay`]。
    #[must_use]
    pub fn default_footer_overlay(&self) -> LinearOrderOverlay {
        let mut ids = Vec::new();
        for module in &self.modules {
            if self.footer_order.contains(&module.id)
                && ids.len() < SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS
            {
                ids.push(module.id.id_str().to_owned());
            }
        }
        LinearOrderOverlay::from_item_ids(ids)
    }

    /// 叠加用户布局覆盖层的单源侧栏投影器（ADR-0079 + ADR-0125 双层契约）。
    ///
    /// - 当 `main_overlay` 为 `None` 时，完全沿用 [`Self::project_sidebar`] 的 ADR-0079 三段式默认投影；
    /// - 当 `main_overlay` 为 `Some` 时，通过 [`reconcile_hierarchical`] 以
    ///   [`SanitizeConfig::settings_sidebar`]（硬限 1 层可折叠分组）对主滚动区全部模块执行跨区无损调和；
    /// - 固定底栏 `footer_items` 独立于主滚动区，仅在 `footer_overlay` 存在时按 [`reconcile_linear`]
    ///   执行底栏内部互换，严禁与主滚动区混排。
    #[must_use]
    pub fn project_sidebar_with_overlay(
        &self,
        locale: Locale,
        main_overlay: Option<&ReorderLayoutOverlay>,
        footer_overlay: Option<&LinearOrderOverlay>,
        fallback_group_title: &str,
    ) -> SidebarProjection {
        self.project_sidebar_with_overlay_filtered(
            locale,
            None,
            main_overlay,
            footer_overlay,
            fallback_group_title,
        )
    }

    /// 结合运行期 [`SettingsViewState`] 与用户布局覆盖层的单源侧栏投影器。
    #[must_use]
    pub fn project_sidebar_with_overlay_for_state(
        &self,
        locale: Locale,
        state: &SettingsViewState,
        main_overlay: Option<&ReorderLayoutOverlay>,
        footer_overlay: Option<&LinearOrderOverlay>,
        fallback_group_title: &str,
    ) -> SidebarProjection {
        self.project_sidebar_with_overlay_filtered(
            locale,
            Some(state),
            main_overlay,
            footer_overlay,
            fallback_group_title,
        )
    }

    fn project_sidebar_with_overlay_filtered(
        &self,
        locale: Locale,
        state: Option<&SettingsViewState>,
        main_overlay: Option<&ReorderLayoutOverlay>,
        footer_overlay: Option<&LinearOrderOverlay>,
        fallback_group_title: &str,
    ) -> SidebarProjection {
        let baseline = self.project_sidebar_filtered(locale, state);

        let entries = if let Some(overlay) = main_overlay {
            let mut module_lookup: std::collections::HashMap<
                &str,
                (usize, &SettingsModuleDescriptor),
            > = std::collections::HashMap::new();
            let mut source_items = Vec::new();
            let mut exp = Vec::new();
            let mut app = Vec::new();
            let mut sys = Vec::new();
            let mut footer_count = 0usize;

            for (idx, module) in self.modules.iter().enumerate() {
                if !Self::is_module_visible(module, state) {
                    continue;
                }
                if self.footer_order.contains(&module.id)
                    && footer_count < SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS
                {
                    footer_count = footer_count.saturating_add(1);
                    continue;
                }
                module_lookup.insert(module.id.id_str(), (idx, module));
                match self.effective_zone_for(&module.id) {
                    SettingsSidebarZone::Experience => exp.push(module.id.id_str()),
                    SettingsSidebarZone::App => app.push(module.id.id_str()),
                    SettingsSidebarZone::System => sys.push(module.id.id_str()),
                }
            }
            for id in exp.into_iter().chain(app).chain(sys) {
                source_items.push(SourceItem::new(id));
            }

            let config =
                SanitizeConfig::settings_sidebar().with_fallback_group_title(fallback_group_title);
            let reconciled = reconcile_hierarchical(&source_items, overlay, &config);

            fn map_reconciled_nodes(
                nodes: Vec<ReconciledNode>,
                lookup: &std::collections::HashMap<&str, (usize, &SettingsModuleDescriptor)>,
                out: &mut Vec<SidebarEntry>,
            ) {
                for node in nodes {
                    match node {
                        ReconciledNode::Item(id) => {
                            if let Some(&(module_index, desc)) = lookup.get(id.as_str()) {
                                out.push(SidebarEntry::Item {
                                    module_index,
                                    module_id: desc.id.clone(),
                                });
                            }
                        }
                        ReconciledNode::UserSeparator { id } => {
                            out.push(SidebarEntry::UserSeparator { id });
                        }
                        ReconciledNode::UserGroup {
                            id,
                            title,
                            kind,
                            collapsed,
                            children,
                        } => match kind {
                            UserGroupKind::SectionHeader => {
                                out.push(SidebarEntry::Header { title });
                                map_reconciled_nodes(children, lookup, out);
                            }
                            UserGroupKind::Collapsible => {
                                let mut mapped_children = Vec::with_capacity(children.len());
                                map_reconciled_nodes(children, lookup, &mut mapped_children);
                                out.push(SidebarEntry::CollapsibleGroup {
                                    id,
                                    title,
                                    collapsed,
                                    children: mapped_children,
                                });
                            }
                        },
                    }
                }
            }

            let mut projected_entries = Vec::with_capacity(reconciled.projected.len());
            map_reconciled_nodes(reconciled.projected, &module_lookup, &mut projected_entries);
            projected_entries
        } else {
            baseline.entries
        };

        let footer_items = if let Some(f_overlay) = footer_overlay {
            if baseline.footer_items.is_empty() {
                Vec::new()
            } else {
                let mut footer_lookup: std::collections::HashMap<&str, &SidebarFooterItem> =
                    std::collections::HashMap::with_capacity(baseline.footer_items.len());
                let mut source_ids = Vec::with_capacity(baseline.footer_items.len());
                for item in &baseline.footer_items {
                    footer_lookup.insert(item.module_id.id_str(), item);
                    source_ids.push(item.module_id.id_str().to_owned());
                }
                let reconciled = reconcile_linear(&source_ids, f_overlay, 0);
                reconciled
                    .projected
                    .into_iter()
                    .filter_map(|node| match node {
                        LinearReconciledNode::Item(id) => {
                            footer_lookup.get(id.as_str()).cloned().cloned()
                        }
                        LinearReconciledNode::UserSeparator { .. } => None,
                    })
                    .take(SETTINGS_SIDEBAR_FOOTER_MAX_ITEMS)
                    .collect()
            }
        } else {
            baseline.footer_items
        };

        SidebarProjection {
            entries,
            footer_items,
        }
    }

    /// 向指定已注册模块追加额外可搜索设置项（供宿主向内置或复合模块注入扩展行插槽时同步纳入搜索）。
    ///
    /// 若传入 [`BuiltinSettingsModule`] 且注册表中不存在对应的平铺单模块，将自动匹配包含该内置模块的复合模块。
    pub fn register_extra_items(
        &mut self,
        module_id: impl Into<SettingsModuleId>,
        items: Vec<SettingsItemMeta>,
    ) -> &mut Self {
        let target = module_id.into();
        let target_index =
            self.modules
                .iter()
                .position(|m| m.id == target)
                .or_else(|| match &target {
                    SettingsModuleId::Builtin(builtin) => self
                        .modules
                        .iter()
                        .position(|m| m.kind.contains_builtin(*builtin)),
                    SettingsModuleId::Custom(_) => None,
                });
        if let Some(idx) = target_index {
            let module = &mut self.modules[idx];
            let owner_id = module.id.clone();
            for mut item in items {
                item.module_id = owner_id.clone();
                if let Some(existing) = module
                    .items
                    .iter_mut()
                    .find(|existing| existing.item_id == item.item_id)
                {
                    *existing = item;
                } else {
                    module.items.push(item);
                }
            }
        }
        self
    }

    /// 替换可选语种列表（支持下游扩展至任意多语种）。
    pub fn set_locales(&mut self, locales: Vec<LocaleOption>) -> &mut Self {
        self.locales = locales;
        self
    }

    /// 启用或禁用内置全局设置搜索框。
    pub fn set_search_enabled(&mut self, enabled: bool) -> &mut Self {
        self.search_enabled = enabled;
        self
    }

    /// 返回当前已注册模块列表（按展示顺序排列）。
    #[must_use]
    pub fn modules(&self) -> &[SettingsModuleDescriptor] {
        &self.modules
    }

    /// 按模块标识查找已注册模块描述符。
    #[must_use]
    pub fn find_module(&self, id: &SettingsModuleId) -> Option<&SettingsModuleDescriptor> {
        self.modules.iter().find(|m| &m.id == id)
    }

    /// 判断已注册模块是否表示或包含指定内置模块（统一兼容单内置模块与复合模块）。
    #[must_use]
    pub fn module_contains_builtin(
        &self,
        module_id: &SettingsModuleId,
        builtin: BuiltinSettingsModule,
    ) -> bool {
        self.find_module(module_id)
            .is_some_and(|module| module.kind.contains_builtin(builtin))
    }

    /// 返回当前可选语种列表。
    #[must_use]
    pub fn locales(&self) -> &[LocaleOption] {
        &self.locales
    }

    /// 返回是否启用了全局设置搜索。
    #[must_use]
    pub const fn search_enabled(&self) -> bool {
        self.search_enabled
    }

    /// 返回关联的弹窗决策元数据注册表只读引用。
    #[must_use]
    pub const fn prompt_decisions(&self) -> &PromptDecisionRegistry {
        &self.prompt_decisions
    }

    /// 返回关联的弹窗决策元数据注册表可变引用（变更将自动同步参与全局多语种搜索）。
    pub fn prompt_decisions_mut(&mut self) -> &mut PromptDecisionRegistry {
        &mut self.prompt_decisions
    }

    /// 注册或原地更新一条弹窗决策描述符（自动纳入「提示与行为」模块列表与多语种全局搜索）。
    pub fn register_prompt_decision(&mut self, descriptor: PromptDescriptor) -> &mut Self {
        self.prompt_decisions.register(descriptor);
        self
    }

    /// 注销指定 `prompt_id` 的弹窗决策描述符。
    pub fn unregister_prompt_decision(&mut self, prompt_id: &str) -> Option<PromptDescriptor> {
        self.prompt_decisions.unregister(prompt_id)
    }

    /// 整体替换弹窗决策元数据注册表。
    pub fn set_prompt_decisions(&mut self, registry: PromptDecisionRegistry) -> &mut Self {
        self.prompt_decisions = registry;
        self
    }
}

/// 从七语种 [`SettingsStrings`] 静态表构建完整七语种 [`LocalizedText`]。
fn localized_from_strings(pick: fn(&SettingsStrings) -> &'static str) -> LocalizedText {
    let mut text = LocalizedText::new(pick(&SettingsStrings::EN));
    for locale in Locale::ALL {
        if locale != Locale::EnUs {
            text = text.with_translation(locale.tag(), pick(&SettingsStrings::for_locale(locale)));
        }
    }
    text
}

/// 构造包含全部五语种（`en-US` / `zh-CN` / `zh-TW` / `ja-JP` / `ko-KR`）的 [`LocalizedText`]。
fn five_locale(en: &str, zh_cn: &str, zh_tw: &str, ja_jp: &str, ko_kr: &str) -> LocalizedText {
    LocalizedText::new(en)
        .with_translation("zh-CN", zh_cn)
        .with_translation("zh-TW", zh_tw)
        .with_translation("ja-JP", ja_jp)
        .with_translation("ko-KR", ko_kr)
}

/// 构造单个内置设置项元数据的内部辅助函数。
fn builtin_item(
    module: BuiltinSettingsModule,
    item_id: &str,
    title: LocalizedText,
    description: LocalizedText,
    keywords: &[&str],
) -> SettingsItemMeta {
    SettingsItemMeta {
        item_id: item_id.to_owned(),
        module_id: SettingsModuleId::Builtin(module),
        subpage_id: None,
        title,
        description,
        keywords: keywords.iter().map(|&kw| kw.to_owned()).collect(),
    }
}

/// 返回内置模块只读缓存描述符引用（进程内按模块惰性初始化一次，零重复分配，线程安全）。
pub(crate) fn builtin_module_descriptor_ref(
    module: BuiltinSettingsModule,
) -> &'static SettingsModuleDescriptor {
    static CACHE: [std::sync::OnceLock<SettingsModuleDescriptor>; 15] =
        [const { std::sync::OnceLock::new() }; 15];
    let idx = match module {
        BuiltinSettingsModule::Appearance => 0,
        BuiltinSettingsModule::Background => 1,
        BuiltinSettingsModule::Display => 2,
        BuiltinSettingsModule::Language => 3,
        BuiltinSettingsModule::Workspace => 4,
        BuiltinSettingsModule::InputAndSearch => 5,
        BuiltinSettingsModule::Shortcuts => 6,
        BuiltinSettingsModule::Network => 7,
        BuiltinSettingsModule::Updates => 8,
        BuiltinSettingsModule::PromptsAndBehavior => 9,
        BuiltinSettingsModule::Storage => 10,
        BuiltinSettingsModule::Diagnostics => 11,
        BuiltinSettingsModule::Mcp => 12,
        BuiltinSettingsModule::SystemAndPermissions => 13,
        BuiltinSettingsModule::Installation => 14,
    };
    CACHE[idx].get_or_init(|| build_builtin_module_descriptor(module))
}

/// 为内置模块构建标准描述符与完整多语种搜索元数据（供默认注册表与复合模块搜索聚合复用）。
pub(crate) fn builtin_module_descriptor(module: BuiltinSettingsModule) -> SettingsModuleDescriptor {
    builtin_module_descriptor_ref(module).clone()
}

fn build_builtin_module_descriptor(module: BuiltinSettingsModule) -> SettingsModuleDescriptor {
    match module {
        BuiltinSettingsModule::Appearance => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: localized_from_strings(|s| s.appearance_title),
            description: localized_from_strings(|s| s.appearance_description),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: false,
            items: vec![
                builtin_item(
                    module,
                    "appearance.theme",
                    five_locale(
                        "App theme",
                        "应用主题",
                        "應用程式主題",
                        "アプリテーマ",
                        "앱 테마",
                    ),
                    five_locale(
                        "Choose light, dark, high contrast, or follow system appearance",
                        "选择浅色、深色、高对比度或跟随系统外观",
                        "選擇淺色、深色、高對比度或跟隨系統外觀",
                        "ライト、ダーク、ハイコントラスト、またはシステム外観に追従する設定を選択します",
                        "라이트, 다크, 고대비 또는 시스템 외관 따르기를 선택합니다",
                    ),
                    &[
                        "theme",
                        "dark",
                        "light",
                        "system",
                        "high contrast",
                        "主题",
                        "深色",
                        "浅色",
                        "暗黑",
                        "跟随系统",
                        "高对比度",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.surface_style",
                    five_locale(
                        "Surface material",
                        "表面材质",
                        "表面材質",
                        "サーフェス質感",
                        "표면 재질",
                    ),
                    five_locale(
                        "Choose Acrylic, Solid, Translucent, or Flat surface style for cards, panels, and overlays",
                        "为卡片、侧栏面板与浮层选择毛玻璃、纯色、半透明薄纱或扁平表面材质",
                        "為卡片、側欄面板與浮層選擇毛玻璃、純色、半透明薄紗或扁平表面材質",
                        "カード、パネル、オーバーレイにアクリル、ソリッド、半透明、フラット質感を選択します",
                        "카드, 패널, 오버레이에 아크릴, 단색, 반투명 또는 플랫 표면 스타일을 선택합니다",
                    ),
                    &[
                        "surface style",
                        "surface material",
                        "surface",
                        "acrylic",
                        "solid",
                        "translucent",
                        "flat",
                        "frosted",
                        "glass",
                        "blur",
                        "表面材质",
                        "表面风格",
                        "毛玻璃",
                        "亚克力",
                        "纯色",
                        "薄纱",
                        "半透明",
                        "扁平",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.accent",
                    five_locale(
                        "Accent color",
                        "强调色",
                        "強調色",
                        "アクセントカラー",
                        "강조 색",
                    ),
                    five_locale(
                        "Follow system accent, pick an OKLCH brand preset, or enter a custom hex color",
                        "跟随系统强调色、选择 OKLCH 品牌预设或输入自定义十六进制颜色",
                        "跟隨系統強調色、選擇 OKLCH 品牌預設或輸入自訂十六進位顏色",
                        "システム強調色に追従、OKLCH ブランドプリセット選択、またはカスタム 16 進カラーを入力します",
                        "시스템 강조 색 따르기, OKLCH 브랜드 프리셋 선택 또는 사용자 지정 16진수 색상을 입력합니다",
                    ),
                    &[
                        "accent",
                        "color",
                        "palette",
                        "hex",
                        "brand",
                        "oklch",
                        "强调色",
                        "主题色",
                        "颜色",
                        "色板",
                        "自定义颜色",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.title_bar_accent",
                    five_locale(
                        "Show accent color on title bar",
                        "在标题栏显示强调色",
                        "在標題列顯示強調色",
                        "タイトルバーにアクセントカラーを表示",
                        "제목 표시줄에 강조 색 표시",
                    ),
                    five_locale(
                        "Tint window title bars and borders with the active accent color",
                        "使用当前强调色为窗口标题栏与边框着色",
                        "使用目前強調色為視窗標題列與邊框著色",
                        "現在のアクセントカラーでウィンドウのタイトルバーと境界線を着色します",
                        "현재 강조 색으로 창 제목 표시줄과 테두리에 색상을 입힙니다",
                    ),
                    &["title bar", "border", "tint", "标题栏", "边框", "强调色"],
                ),
                builtin_item(
                    module,
                    "appearance.corner_system",
                    five_locale(
                        "Corner system",
                        "圆角系统",
                        "圓角系統",
                        "角丸システム",
                        "모서리 시스템",
                    ),
                    five_locale(
                        "Configure global corner curve preset, radius scale, and superellipse curvature",
                        "配置全局圆角曲率预设、圆角尺度与超椭圆连续曲率",
                        "設定全域圓角曲率預設、圓角尺度與超橢圓連續曲率",
                        "全体の角丸カーブプリセット、半径スケール、スーパー楕円曲率を設定します",
                        "전역 모서리 곡선 프리셋, 반경 배율 및 초타원 곡률을 구성합니다",
                    ),
                    &[
                        "corner",
                        "radius",
                        "squircle",
                        "superellipse",
                        "xiaomi",
                        "ios",
                        "sharp",
                        "圆角",
                        "超椭圆",
                        "小米",
                        "直角",
                        "平滑",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.outline_primary_width",
                    five_locale(
                        "Outline primary width",
                        "外框主宽度",
                        "外框主寬度",
                        "アウトライン主幅",
                        "외곽선 기본 너비",
                    ),
                    five_locale(
                        "Choose a preset or custom selection outline width (1.0–4.0 px); focus ring thickness scales proportionally",
                        "选择预设或自定义选中外框主宽度（1.0–4.0 px），焦点环线宽同步按比例缩放",
                        "選擇預設或自訂選取外框主寬度（1.0–4.0 px），焦點環線寬同步依比例縮放",
                        "選択アウトライン主幅（1.0–4.0 px）をプリセットまたはカスタムで調整し、フォーカスリング線幅を比例連動させます",
                        "선택 외곽선 기본 너비(1.0–4.0 px)를 프리셋 또는 사용자 지정으로 조정하고 포커스 링 두께를 비례 연동합니다",
                    ),
                    &[
                        "outline",
                        "outline width",
                        "stroke",
                        "stroke width",
                        "selection",
                        "selection outline",
                        "border",
                        "thickness",
                        "light focus",
                        "0.75x",
                        "custom",
                        "外框",
                        "选框",
                        "选中外框",
                        "外框宽度",
                        "主宽度",
                        "选框粗细",
                        "轻焦点",
                        "线宽",
                        "自定义",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.outline_outset_gap",
                    five_locale(
                        "Outset fit gap",
                        "外扩贴合间距",
                        "外擴貼合間距",
                        "外向きフィット間隔",
                        "바깥쪽 맞춤 간격",
                    ),
                    five_locale(
                        "Choose a preset or custom spacing between the element edge and its outer outline (0.0–4.0 px)",
                        "选择预设或自定义外框相对内层控件边界的外扩贴合间距（0.0–4.0 px）",
                        "選擇預設或自訂外框相對內層控制項邊界的外擴貼合間距（0.0–4.0 px）",
                        "要素境界と外向きアウトラインの間の間隔（0.0–4.0 px）をプリセットまたはカスタムで調整します",
                        "요소 경계와 바깥쪽 외곽선 사이의 간격(0.0–4.0 px)을 프리셋 또는 사용자 지정으로 조정합니다",
                    ),
                    &[
                        "outline",
                        "outset",
                        "outset gap",
                        "gap",
                        "offset",
                        "spacing",
                        "flush",
                        "custom",
                        "贴合间距",
                        "外扩间距",
                        "紧贴",
                        "间距",
                        "外扩",
                        "自定义",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.focus_visual_policy",
                    five_locale(
                        "Focus ring visibility",
                        "焦点显示策略",
                        "焦點顯示策略",
                        "フォーカスリング表示ポリシー",
                        "포커스 링 표시 정책",
                    ),
                    five_locale(
                        "Show high-contrast focus ring on keyboard navigation only or always",
                        "切换高对比双层焦点环仅键盘触发或始终显示（不影响选中外框）",
                        "切換高對比雙層焦點環僅鍵盤觸發或始終顯示（不影響選取外框）",
                        "高コントラストのフォーカスリングをキーボード操作時のみ表示するか常に表示するか切り替えます",
                        "고대비 포커스 링을 키보드 탐색 시에만 표시할지 항상 표시할지 전환합니다",
                    ),
                    &[
                        "focus",
                        "focus policy",
                        "focus ring",
                        "keyboard",
                        "keyboard focus",
                        "always",
                        "auto",
                        "accessibility",
                        "a11y",
                        "焦点",
                        "焦点显示策略",
                        "焦点策略",
                        "仅键盘触发",
                        "始终显示",
                        "键盘焦点",
                        "焦点环",
                        "无障碍",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.tab_sizing",
                    five_locale(
                        "Tab width mode",
                        "标签宽度模式",
                        "分頁寬度模式",
                        "タブ幅モード",
                        "탭 너비 모드",
                    ),
                    five_locale(
                        "Choose whether tabs size dynamically to their titles or keep a uniform fixed width",
                        "选择标签按标题长度自适应排布，或统一使用固定宽度",
                        "選擇分頁依標題長度自動調整，或統一使用固定寬度",
                        "タブをタイトルに応じて自動調整するか、一定の固定幅にするかを選択します",
                        "탭 너비를 제목 길이에 맞춰 자동 조정할지 또는 균일한 고정 너비로 유지할지 선택합니다",
                    ),
                    &[
                        "tab",
                        "tabs",
                        "tab width",
                        "tab width mode",
                        "tab sizing",
                        "adaptive",
                        "fixed",
                        "fixed width",
                        "tab bar",
                        "标签",
                        "标签宽度",
                        "标签宽度模式",
                        "标签栏",
                        "自适应",
                        "固定宽度",
                        "分頁寬度",
                        "タブ幅",
                        "탭 너비",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.tab_sizing.fixed_width",
                    five_locale(
                        "Fixed tab width",
                        "固定标签宽度",
                        "固定分頁寬度",
                        "固定タブ幅",
                        "고정 탭 너비",
                    ),
                    five_locale(
                        "Set the uniform width (100–280 dp) used for tabs in fixed width mode",
                        "设置固定宽度模式下单个标签的统一宽度（100–280 dp）",
                        "設定固定寬度模式下單一分頁的統一寬度（100–280 dp）",
                        "固定幅モードで使用するタブ幅（100–280 dp）を設定します",
                        "고정 너비 모드에서 사용할 균일한 탭 너비(100–280 dp)를 설정합니다",
                    ),
                    &[
                        "tab",
                        "tab width",
                        "fixed tab width",
                        "fixed width",
                        "dp",
                        "标签宽度",
                        "固定宽度",
                        "固定标签宽度",
                        "分頁寬度",
                        "固定タブ幅",
                        "고정 탭 너비",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.animations",
                    five_locale("Animations", "动画", "動畫", "アニメーション", "애니메이션"),
                    five_locale(
                        "Control global animations, speed, reduced motion, and per-category motion policies",
                        "控制全局动画总开关、默认速率、减弱动态效果及五分类动效策略",
                        "控制全域動畫總開關、預設速率、減弱動態效果與五分類動效策略",
                        "全体のアニメーション、速度、視差効果低減およびカテゴリ別モーションを制御します",
                        "전역 애니메이션, 속도, 동작 줄이기 및 카테고리별 모션 정책을 제어합니다",
                    ),
                    &["animations", "motion", "动画", "动效", "过渡"],
                ),
                builtin_item(
                    module,
                    "appearance.animations.reduced_motion",
                    five_locale(
                        "Reduced motion",
                        "减弱动态效果",
                        "減弱動態效果",
                        "視差効果を減らす",
                        "동작 줄이기",
                    ),
                    five_locale(
                        "Follow system accessibility preference or force reduced motion on or off",
                        "跟随系统无障碍偏好，或始终开启/关闭减弱动态效果",
                        "跟隨系統無障礙偏好，或始終開啟/關閉減弱動態效果",
                        "システムのアクセシビリティ設定に従うか、視差効果低減を常にオン/オフにします",
                        "시스템 접근성 설정을 따르거나 동작 줄이기를 항상 켜고 끕니다",
                    ),
                    &[
                        "reduced motion",
                        "accessibility",
                        "a11y",
                        "减弱动态效果",
                        "无障碍",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.animations.speed",
                    five_locale(
                        "Default animation speed",
                        "默认动画速度",
                        "預設動畫速度",
                        "既定のアニメーション速度",
                        "기본 애니메이션 속도",
                    ),
                    five_locale(
                        "Adjust global default animation speed multiplier from 0.5x to 2.0x",
                        "在 0.5x 至 2.0x 范围内调整全局默认动画速度倍率",
                        "在 0.5x 至 2.0x 範圍內調整全域預設動畫速度倍率",
                        "全体の既定アニメーション速度倍率を 0.5x から 2.0x の範囲で調整します",
                        "전역 기본 애니메이션 속도 배율을 0.5x에서 2.0x 사이로 조정합니다",
                    ),
                    &[
                        "animation speed",
                        "default speed",
                        "默认动画速度",
                        "动画速度",
                        "倍率",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.animations.movement",
                    five_locale(
                        "Movement & transitions",
                        "移动与转场动画",
                        "移動與轉場動畫",
                        "移動・画面遷移アニメーション",
                        "이동 및 전환 애니메이션",
                    ),
                    five_locale(
                        "Page slides, panel collapse, spring indicators, and spatial transitions",
                        "页面滑动、折叠面板、弹簧指示条及空间位移动效",
                        "頁面滑動、摺疊面板、彈簧指示條與空間位移動效",
                        "ページスライド、パネル折りたたみ、スプリングインジケーターおよび空間遷移",
                        "페이지 슬라이드, 패널 접기, 스프링 표시기 및 공간 전환 애니메이션",
                    ),
                    &[
                        "movement",
                        "page transition",
                        "accordion",
                        "移动与转场",
                        "页面切换",
                        "折叠",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.animations.surface_fade",
                    five_locale(
                        "Fades & surface transitions",
                        "显隐与材质过渡",
                        "顯隱與材質過渡",
                        "表示・マテリアル遷移",
                        "표시 및 재질 전환",
                    ),
                    five_locale(
                        "Toast, OSD, theme color LUT cross-fades, and surface opacity transitions",
                        "轻通知、缩放浮窗、主题颜色渐变与表面材质显隐过渡",
                        "輕通知、縮放浮窗、主題色彩漸變與表面材質顯隱過渡",
                        "トースト、OSD、テーマカラー遷移およびサーフェス不透明度フェード",
                        "토스트, OSD, 테마 색상 전환 및 표면 불투명도 페이드",
                    ),
                    &[
                        "surface transitions",
                        "fade",
                        "toast",
                        "显隐与材质",
                        "淡入淡出",
                        "主题过渡",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.animations.scrolling",
                    five_locale(
                        "Smooth scrolling & inertia",
                        "平滑滚动与惯性",
                        "平滑捲動與慣性",
                        "スムーズスクロールと慣性",
                        "부드러운 스크롤 및 관성",
                    ),
                    five_locale(
                        "Smooth wheel deceleration, fling inertia, and scrollbar fade transitions",
                        "平滑滚轮减速、惯性滚动及滚动条显隐过渡",
                        "平滑滾輪減速、慣性捲動與捲動條顯隱過渡",
                        "滑らかなホイール減速、慣性スクロールおよびスクロールバーフェード",
                        "부드러운 휠 감속, 관성 스크롤 및 스크롤바 페이드 전환",
                    ),
                    &[
                        "smooth scrolling",
                        "scroll",
                        "inertia",
                        "平滑滚动",
                        "惯性滚动",
                        "滚轮",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.animations.decorative",
                    five_locale(
                        "Decorative & ambient",
                        "装饰与循环动效",
                        "裝飾與循環動效",
                        "装飾・ループモーション",
                        "장식 및 반복 모션",
                    ),
                    five_locale(
                        "Skeleton shimmer, loading spinners, icon micro-interactions, indeterminate progress, and ambient loops",
                        "骨架屏扫光、加载环、图标悬停微动效、不确定进度条与循环装饰动效",
                        "骨架屏掃光、載入環、圖示懸停微動效、不確定進度條與循環裝飾動效",
                        "スケルトンシマー、ローディングスピナー、アイコンのホバー微動、不定プログレスおよびループ装飾",
                        "스켈레톤 시머, 로딩 스피너, 아이콘 호버 마이크로 모션, 불확정 진행 표시줄 및 반복 장식 모션",
                    ),
                    &[
                        "decorative",
                        "skeleton",
                        "spinner",
                        "shimmer",
                        "icon motion",
                        "icon hover",
                        "图标动效",
                        "悬停微动效",
                        "图标微交互",
                        "圖示動效",
                        "装饰与循环",
                        "骨架屏",
                        "加载环",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.animations.layout_transition",
                    five_locale(
                        "Layout & list transitions",
                        "布局与列表过渡",
                        "佈局與清單過渡",
                        "レイアウト・リスト遷移",
                        "레이아웃 및 목록 전환",
                    ),
                    five_locale(
                        "Smooth repositioning and enter/exit transitions when sorting, filtering, or searching collections",
                        "列表、网格、表格与树在排序、过滤和搜索时的重排与进退场过渡",
                        "清單、網格、表格與樹狀檢視在排序、篩選與搜尋時的重排與進退場過渡",
                        "リスト・グリッド・テーブル・ツリーの並べ替え・フィルタ・検索時のレイアウト遷移",
                        "목록, 그리드, 표 및 트리의 정렬, 필터링, 검색 시 레이아웃 재배치 전환",
                    ),
                    &[
                        "layout transition",
                        "list transition",
                        "sort",
                        "filter",
                        "flip",
                        "布局与列表过渡",
                        "布局过渡",
                        "排序动画",
                        "过滤动画",
                        "列表重排",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Background => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: localized_from_strings(|s| s.background_title),
            description: localized_from_strings(|s| s.background_description),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: false,
            items: vec![
                builtin_item(
                    module,
                    "background.mode",
                    five_locale(
                        "Background mode",
                        "背景模式",
                        "背景模式",
                        "背景モード",
                        "배경 모드",
                    ),
                    five_locale(
                        "Follow desktop backdrop or choose picture, solid color, slideshow, or live video",
                        "跟随桌面后景，或选择自定义图片、纯色、幻灯片放映或动态视频",
                        "跟隨桌面背景，或選擇自訂圖片、純色、投影片放映或動態影片",
                        "デスクトップ背景に追従するか、画像・単色・スライドショー・ライブ動画を選択します",
                        "데스크톱 배경을 따르거나 사진, 단색, 슬라이드 쇼 또는 라이브 비디오를 선택합니다",
                    ),
                    &[
                        "background",
                        "wallpaper",
                        "picture",
                        "solid",
                        "slideshow",
                        "video",
                        "live",
                        "背景",
                        "壁纸",
                        "图片",
                        "纯色",
                        "幻灯片",
                        "视频",
                        "动态视频",
                        "动态壁纸",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.backdrop",
                    five_locale(
                        "Window backdrop material",
                        "窗口后景材质",
                        "視窗背景材質",
                        "ウィンドウ背景マテリアル",
                        "창 배경 재질",
                    ),
                    five_locale(
                        "Switch between Mica, Tabbed, Acrylic, or theme neutral solid when following desktop",
                        "跟随桌面时在云母、Tabbed、亚克力或跟随主题的中性纯色底之间切换",
                        "跟隨桌面時在雲母、Tabbed、壓克力或跟隨主題的中性純色底之間切換",
                        "デスクトップ追従時に Mica、Tabbed、Acrylic、またはテーマ準拠の単色背景を切り替えます",
                        "데스크톱 따르기 시 Mica, Tabbed, Acrylic 또는 테마 중립 단색 배경 간에 전환합니다",
                    ),
                    &[
                        "backdrop",
                        "mica",
                        "tabbed",
                        "acrylic",
                        "material",
                        "云母",
                        "亚克力",
                        "材质",
                        "后景",
                        "背景材质",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.backdrop_strength",
                    five_locale(
                        "Window backdrop strength",
                        "窗口后景效果强度",
                        "視窗後景效果強度",
                        "ウィンドウ背景マテリアルの強さ",
                        "창 배경 재질 강도",
                    ),
                    five_locale(
                        "Adjust the blend intensity of Mica, Tabbed, or Acrylic backdrop",
                        "调节云母、Tabbed 或亚克力后景材质的透出强弱",
                        "調整雲母、Tabbed 或壓克力後景材質的透出強弱",
                        "Mica、Tabbed、Acrylic 背景マテリアルのブレンド強度を調整します",
                        "Mica, Tabbed 또는 Acrylic 배경 재질의 혼합 강도를 조절합니다",
                    ),
                    &[
                        "backdrop",
                        "strength",
                        "intensity",
                        "mica",
                        "tabbed",
                        "acrylic",
                        "云母",
                        "亚克力",
                        "后景",
                        "后景效果强度",
                        "强度",
                        "强弱",
                    ],
                ),
                builtin_item(
                    module,
                    "appearance.page_background_mode",
                    five_locale(
                        "Page background mode",
                        "页面背景模式",
                        "頁面背景模式",
                        "ページ背景モード",
                        "페이지 배경 모드",
                    ),
                    five_locale(
                        "Choose whether content pages reveal the window background or use a solid surface; automatically falls back to solid in high contrast or when transparency is disabled",
                        "控制各内容页面是透出窗口背景还是使用纯色底板；在高对比度或关闭透明材质时自动回退纯色",
                        "控制各內容頁面是透出視窗背景還是使用純色底板；在高對比度或關閉透明材質時自動回退純色",
                        "各コンテンツページでウィンドウ背景を透かすか単色サーフェスを使うかを選択します。ハイコントラストまたは透明効果オフ時は自動で単色に戻ります",
                        "각 콘텐츠 페이지가 창 배경을 비출지 단색 표면을 사용할지 선택합니다. 고대비 또는 투명 효과 해제 시 자동으로 단색으로 전환됩니다",
                    ),
                    &[
                        "page background",
                        "page_background_mode",
                        "follow window",
                        "solid",
                        "transparent",
                        "页面背景",
                        "跟随窗口",
                        "纯色",
                        "透明",
                        "底板",
                    ],
                ),
                builtin_item(
                    module,
                    "background.picture",
                    five_locale(
                        "Background picture",
                        "背景图片",
                        "背景圖片",
                        "背景画像",
                        "배경 사진",
                    ),
                    five_locale(
                        "Pick an image file or choose from recent pictures",
                        "浏览选择图片文件或从最近使用图片中切换",
                        "瀏覽選擇圖片檔案或從最近使用的圖片切換",
                        "画像ファイルを参照するか、最近使用した画像から選択します",
                        "이미지 파일을 찾아보거나 최근 사용한 사진에서 선택합니다",
                    ),
                    &[
                        "picture", "image", "photo", "browse", "图片", "壁纸", "浏览",
                    ],
                )
                .with_subpage("picture"),
                builtin_item(
                    module,
                    "background.video",
                    five_locale(
                        "Background video",
                        "动态视频背景",
                        "動態影片背景",
                        "背景動画",
                        "배경 비디오",
                    ),
                    five_locale(
                        "Select a local video file as a live looping window background",
                        "选择本地视频文件作为实时循环的窗口动态背景",
                        "選擇本機影片檔案作為即時循環的視窗動態背景",
                        "ローカル動画ファイルをループ再生するライブウィンドウ背景として選択します",
                        "로컬 비디오 파일을 실시간 반복 창 배경으로 선택합니다",
                    ),
                    &[
                        "video",
                        "mp4",
                        "live",
                        "wallpaper",
                        "browse",
                        "视频",
                        "动态背景",
                        "动态壁纸",
                        "浏览视频",
                    ],
                )
                .with_subpage("video"),
                builtin_item(
                    module,
                    "background.fit",
                    five_locale(
                        "Choose a fit for your background",
                        "选择背景契合方式",
                        "選擇背景契合方式",
                        "背景の表示方法を選択",
                        "배경 맞춤 방식 선택",
                    ),
                    five_locale(
                        "Adjust how background images fill, fit, stretch, tile, center, or span",
                        "调整背景图片的填充、适应、拉伸、平铺、居中或跨区方式",
                        "調整背景圖片的填滿、符合、延展、並排、置中或跨距方式",
                        "背景画像の塗りつぶし・フィット・拡大・タイル・中央・スパン配置を調整します",
                        "배경 이미지의 채우기, 맞춤, 늘리기, 바둑판식, 가운데 또는 스팬 방식을 조정합니다",
                    ),
                    &[
                        "fit", "fill", "stretch", "tile", "center", "span", "契合", "填充", "适应",
                        "拉伸", "平铺", "居中",
                    ],
                ),
                builtin_item(
                    module,
                    "background.blur",
                    five_locale(
                        "Background blur",
                        "背景模糊强度",
                        "背景模糊強度",
                        "背景のぼかし",
                        "배경 흐림 효과",
                    ),
                    five_locale(
                        "Soften custom picture, slideshow, or live video backgrounds independently from window backdrop",
                        "独立调节自定义图片、幻灯片或动态视频背景的模糊柔化强度（默认 0% 清晰直出）",
                        "獨立調整自訂圖片、投影片或動態影片背景的模糊柔化強度（預設 0% 清晰直出）",
                        "ウィンドウ背景とは独立してカスタム画像・スライドショー・動画背景のぼかし強度を調整します",
                        "창 배경과 독립적으로 사용자 지정 사진, 슬라이드 쇼 또는 라이브 비디오 배경의 흐림 강도를 조정합니다",
                    ),
                    &[
                        "blur",
                        "soften",
                        "frosted",
                        "background",
                        "wallpaper",
                        "模糊",
                        "背景模糊",
                        "柔化",
                        "壁纸",
                        "清晰",
                    ],
                ),
                builtin_item(
                    module,
                    "background.scrim",
                    five_locale(
                        "Readability scrim & opacity",
                        "可读性薄纱与不透明度",
                        "可讀性薄紗與不透明度",
                        "視認性スクリムと不透明度",
                        "가독성 스크림 및 불투명도",
                    ),
                    five_locale(
                        "Balance custom wallpaper visibility with foreground text contrast",
                        "调节自定义壁纸不透明度与前景文字可读性保护薄纱强度",
                        "調整自訂桌布不透明度與前景文字可讀性保護薄紗強度",
                        "カスタム壁紙の見え方と前景テキストのコントラストのバランスを調整します",
                        "사용자 지정 배경 화면 표시와 전경 텍스트 대비의 균형을 조정합니다",
                    ),
                    &[
                        "scrim",
                        "opacity",
                        "contrast",
                        "readability",
                        "薄纱",
                        "遮罩",
                        "不透明度",
                        "对比度",
                        "可读性",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Display => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: localized_from_strings(|s| s.display_title),
            description: localized_from_strings(|s| s.display_description),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: false,
            items: vec![
                builtin_item(
                    module,
                    "display.ui_scale",
                    five_locale("UI scale", "界面缩放", "介面縮放", "UI スケール", "UI 배율"),
                    five_locale(
                        "Scale interface controls and layout density between 25% and 500%",
                        "在 25% 至 500% 范围内缩放界面控件与布局密度",
                        "在 25% 至 500% 範圍內縮放介面控制項與版面密度",
                        "25% から 500% の範囲で UI コントロールとレイアウト密度を拡大・縮小します",
                        "25%에서 500% 사이로 인터페이스 컨트롤과 레이아웃 밀도를 조정합니다",
                    ),
                    &[
                        "scale", "zoom", "dpi", "size", "缩放", "比例", "放大", "缩小",
                    ],
                ),
                builtin_item(
                    module,
                    "display.ui_font",
                    five_locale(
                        "Interface font family",
                        "界面字体",
                        "介面字型",
                        "インターフェースフォント",
                        "인터페이스 글꼴",
                    ),
                    five_locale(
                        "Override the default sans-serif interface typeface",
                        "自定义界面主字体族或跟随系统默认字体",
                        "自訂介面主字型族或跟隨系統預設字型",
                        "既定のサンセリフ系 UI フォントを上書きします",
                        "기본 산세리프 인터페이스 글꼴을 재정의합니다",
                    ),
                    &["font", "typeface", "ui font", "字体", "界面字体", "排版"],
                ),
                builtin_item(
                    module,
                    "display.cjk_font",
                    five_locale(
                        "CJK / East Asian font",
                        "中文与东亚字体",
                        "中文與東亞字型",
                        "日本語・CJK フォント",
                        "한국어 및 동아시아 글꼴",
                    ),
                    five_locale(
                        "Choose the system font family used for Chinese, Japanese, and Korean text",
                        "选择中文、日文与韩文文字使用的本机系统字体，统一混排字形与字重",
                        "選擇中文、日文與韓文文字使用的本機系統字型，統一混排字形與字重",
                        "日本語・中国語・韓国語のテキストに使用するシステムフォントを選択します",
                        "한국어·중국어·일본어 텍스트에 사용할 시스템 글꼴을 선택합니다",
                    ),
                    &[
                        "cjk",
                        "chinese",
                        "japanese",
                        "korean",
                        "east asian",
                        "font",
                        "中文",
                        "中文字体",
                        "东亚字体",
                        "微软雅黑",
                        "黑体",
                        "宋体",
                        "楷体",
                    ],
                ),
                builtin_item(
                    module,
                    "display.mono_font",
                    five_locale(
                        "Monospace font family",
                        "等宽字体",
                        "等寬字型",
                        "等幅フォント",
                        "고정폭 글꼴",
                    ),
                    five_locale(
                        "Choose the font family used for code blocks and numeric readouts",
                        "选择用于代码块与等宽数值显示的字体族",
                        "選擇用於程式碼區塊與等寬數值顯示的字型族",
                        "コードブロックや数値表示に使用する等幅フォントを選択します",
                        "코드 블록과 숫자 표시에 사용할 고정폭 글꼴을 선택합니다",
                    ),
                    &[
                        "mono",
                        "monospace",
                        "code font",
                        "等宽",
                        "代码字体",
                        "等宽字体",
                    ],
                ),
                builtin_item(
                    module,
                    "display.font_scale",
                    five_locale(
                        "Text size scale",
                        "文字缩放",
                        "文字縮放",
                        "文字サイズ倍率",
                        "텍스트 크기 배율",
                    ),
                    five_locale(
                        "Adjust global text size multiplier from 75% to 200%",
                        "在 75% 至 200% 范围内调整全局文字大小倍率",
                        "在 75% 至 200% 範圍內調整全域文字大小倍率",
                        "全体のテキストサイズ倍率を 75% から 200% の範囲で調整します",
                        "전역 텍스트 크기 배율을 75%에서 200%까지 조정합니다",
                    ),
                    &["text size", "font scale", "字号", "文字大小", "字体缩放"],
                ),
                builtin_item(
                    module,
                    "display.frame_pacing",
                    five_locale(
                        "Frame rate pacing",
                        "帧率调度",
                        "幀率排程",
                        "フレームレート制御",
                        "프레임 속도 조절",
                    ),
                    five_locale(
                        "Configure display refresh alignment, low-latency interactive boost, and present sync",
                        "配置显示器刷新率对齐、主动交互低延迟加速与呈现同步策略",
                        "設定顯示器更新率對齊、主動互動低延遲加速與呈現同步策略",
                        "ディスプレイのリフレッシュレート同期、低遅延インタラクション加速、表示同期を設定します",
                        "디스플레이 주사율 동기화, 저지연 상호작용 부스트 및 표시 동기화를 구성합니다",
                    ),
                    &[
                        "frame rate",
                        "fps",
                        "pacing",
                        "refresh rate",
                        "hz",
                        "帧率",
                        "帧率调度",
                        "限帧",
                        "刷新率",
                    ],
                ),
                builtin_item(
                    module,
                    "display.frame_pacing.base_cap",
                    five_locale(
                        "Standard and animation frame rate cap",
                        "常规与动画帧率上限",
                        "一般與動畫幀率上限",
                        "通常・アニメーションのフレームレート上限",
                        "일반 및 애니메이션 프레임 속도 상한",
                    ),
                    five_locale(
                        "Align steady-state rendering to the active monitor refresh rate or set a fixed FPS limit",
                        "自动对齐当前显示器刷新率，或设定固定常规帧率上限",
                        "自動對齊目前顯示器更新率，或設定固定一般幀率上限",
                        "現在のモニターのリフレッシュレートに合わせるか、固定の FPS 上限を設定します",
                        "현재 모니터 주사율에 맞추거나 고정 FPS 상한을 설정합니다",
                    ),
                    &[
                        "base cap",
                        "match display",
                        "fps limit",
                        "常规帧率",
                        "动画帧率",
                        "对齐显示器",
                    ],
                ),
                builtin_item(
                    module,
                    "display.frame_pacing.low_latency_interaction",
                    five_locale(
                        "Low-latency active interaction",
                        "主动交互低延迟",
                        "主動互動低延遲",
                        "低遅延アクティブインタラクション",
                        "저지연 능동 상호작용",
                    ),
                    five_locale(
                        "Uncap or raise the frame rate during dragging, scrolling, held keys, and active hover changes",
                        "在拖拽、滚轮缩放、长按按键与有效悬停变化期间自动启用无上限低延迟交互预算",
                        "在拖曳、滾輪縮放、長按按鍵與有效懸停變化期間自動啟用無上限低延遲互動預算",
                        "ドラッグ、スクロール、キー長押し、有効なホバー変化時に低遅延予算（既定無制限）を有効化します",
                        "드래그, 스크롤, 키 길게 누르기 및 유효한 호버 변화 시 저지연 예산(기본 무제한)을 활성화합니다",
                    ),
                    &[
                        "low latency",
                        "interactive boost",
                        "unlimited",
                        "uncapped",
                        "240hz",
                        "低延迟",
                        "交互加速",
                        "主动交互",
                        "无上限",
                        "不限帧",
                        "跟手",
                    ],
                ),
                builtin_item(
                    module,
                    "display.frame_pacing.present_sync",
                    five_locale(
                        "Present sync mode",
                        "呈现同步模式",
                        "呈現同步模式",
                        "表示同期モード",
                        "표시 동기화 모드",
                    ),
                    five_locale(
                        "Choose between tear-free Auto, hardware Strict VSync, or Low-latency tearing",
                        "在自动（无撕裂）、严格 VSync 硬件锁帧与低延迟（允许撕裂）之间切换",
                        "在自動（無撕裂）、嚴格 VSync 硬體鎖幀與低延遲（允許撕裂）之間切換",
                        "自動（ティアリングなし）、厳格 VSync、低遅延（ティアリング許可）から選択します",
                        "자동(티어링 없음), 엄격한 VSync, 저지연(티어링 허용) 중 선택합니다",
                    ),
                    &[
                        "vsync",
                        "strict vsync",
                        "present sync",
                        "tearing",
                        "mailbox",
                        "fifo",
                        "垂直同步",
                        "呈现同步",
                        "撕裂",
                    ],
                ),
                builtin_item(
                    module,
                    "display.frame_pacing.unfocused_idle",
                    five_locale(
                        "Unfocused idle frame rate",
                        "后台失焦降帧策略",
                        "背景失焦降幀策略",
                        "非アクティブ時のフレームレート制限",
                        "백그라운드 비활성 프레임 제한",
                    ),
                    five_locale(
                        "Optionally lower the frame rate after the window stays unfocused and idle",
                        "窗口失去焦点并超过空闲宽限期后可选降低渲染帧率以节省功耗",
                        "視窗失去焦點並超過閒置寬限期後可選降低渲染幀率以節省功耗",
                        "ウィンドウが非アクティブかつアイドル状態になった後にフレームレートを下げます",
                        "창이 비활성 유휴 상태가 된 후 프레임 속도를 낮춰 전력을 절약합니다",
                    ),
                    &[
                        "unfocused",
                        "background",
                        "idle fps",
                        "power",
                        "失焦",
                        "后台降帧",
                        "节能",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Language => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: localized_from_strings(|s| s.language_title),
            description: localized_from_strings(|s| s.language_description),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: false,
            items: vec![
                builtin_item(
                    module,
                    "language.locale",
                    five_locale(
                        "Display language",
                        "显示语言",
                        "顯示語言",
                        "表示言語",
                        "표시 언어",
                    ),
                    five_locale(
                        "Select the language used for menus, labels, and formatting",
                        "选择界面菜单、标签与区域格式所使用的显示语言",
                        "選擇介面選單、標籤與區域格式所使用的顯示語言",
                        "メニュー、ラベル、書式設定に使用する表示言語を選択します",
                        "메뉴, 레이블 및 서식에 사용할 표시 언어를 선택합니다",
                    ),
                    &[
                        "language",
                        "locale",
                        "i18n",
                        "english",
                        "chinese",
                        "region",
                        "语言",
                        "中文",
                        "英文",
                        "区域",
                        "国际化",
                    ],
                ),
                builtin_item(
                    module,
                    "language.date_time.region_policy",
                    five_locale(
                        "Regional format",
                        "区域格式策略",
                        "地區格式原則",
                        "地域形式ポリシー",
                        "지역 형식 정책",
                    ),
                    five_locale(
                        "Choose whether month names, weekdays, and system defaults follow the OS or app language",
                        "决定月份名、星期名、上下午标签及「跟随系统」选项的解析来源",
                        "決定月份名稱、星期名稱、上下午標籤及「跟隨系統」選項的解析來源",
                        "月名・曜日・午前/午後ラベルおよび「システムに従う」の基準を選択します",
                        "월/요일 이름, 오전/오후 레이블 및 시스템 기본값의 해석 기준을 선택합니다",
                    ),
                    &[
                        "region",
                        "regional",
                        "date time",
                        "datetime",
                        "locale",
                        "system",
                        "区域",
                        "区域格式",
                        "跟随系统",
                        "日期时间",
                        "地域",
                        "지역",
                    ],
                ),
                builtin_item(
                    module,
                    "language.date_time.date_format",
                    five_locale(
                        "Date format",
                        "日期格式",
                        "日期格式",
                        "日付の形式",
                        "날짜 형식",
                    ),
                    five_locale(
                        "Choose how calendar dates are formatted across the app",
                        "选择应用内公历日期的显示格式预设",
                        "選擇應用程式內西曆日期的顯示格式預設",
                        "アプリ内での日付の表示形式プリセットを選択します",
                        "앱 전체에서 날짜를 표시할 형식 프리셋을 선택합니다",
                    ),
                    &[
                        "date",
                        "date format",
                        "iso",
                        "iso8601",
                        "yyyy-mm-dd",
                        "mm/dd/yyyy",
                        "dd/mm/yyyy",
                        "calendar",
                        "日期",
                        "日期格式",
                        "年月日",
                        "日历",
                        "日付",
                        "날짜",
                    ],
                ),
                builtin_item(
                    module,
                    "language.date_time.clock_format",
                    five_locale(
                        "Time format",
                        "时间制式",
                        "時間制式",
                        "時刻の形式",
                        "시간 형식",
                    ),
                    five_locale(
                        "Choose between 24-hour and 12-hour clock display",
                        "切换 24 小时制或 12 小时制时间显示",
                        "切換 24 小時制或 12 小時制時間顯示",
                        "24時間制または12時間制の表示を選択します",
                        "24시간제 또는 12시간제 시간 표시를 선택합니다",
                    ),
                    &[
                        "time",
                        "clock",
                        "24h",
                        "12h",
                        "24-hour",
                        "12-hour",
                        "am",
                        "pm",
                        "时间",
                        "时间制式",
                        "小时制",
                        "24小时",
                        "12小时",
                        "上下午",
                        "時刻",
                        "時間",
                        "시간",
                    ],
                ),
                builtin_item(
                    module,
                    "language.date_time.seconds_display",
                    five_locale(
                        "Seconds display",
                        "秒数显示",
                        "秒數顯示",
                        "秒の表示",
                        "초 표시",
                    ),
                    five_locale(
                        "Show or hide seconds in formatted timestamps",
                        "控制在常规时间显示中是否包含秒数",
                        "控制在常規時間顯示中是否包含秒數",
                        "通常の時刻表示に秒を含めるかどうかを設定します",
                        "일반 시간 표시에서 초 단위 표시 여부를 설정합니다",
                    ),
                    &[
                        "seconds",
                        "second",
                        "timestamp",
                        "time",
                        "秒",
                        "秒数",
                        "显示秒",
                        "隐藏秒",
                        "时间戳",
                        "秒数表示",
                        "초",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Network => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: localized_from_strings(|s| s.network_title),
            description: localized_from_strings(|s| s.network_description),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: false,
            items: vec![
                builtin_item(
                    module,
                    "network.profile_mode",
                    five_locale(
                        "Network profile source",
                        "网络配置来源",
                        "網路設定來源",
                        "ネットワークプロファイルソース",
                        "네트워크 프로필 소스",
                    ),
                    five_locale(
                        "Inherit the shared cross-app network profile or override per application",
                        "继承跨应用共享网络档案，或为当前应用启用独立覆盖配置",
                        "繼承跨應用程式共享網路設定檔，或為目前應用程式啟用獨立覆寫設定",
                        "アプリ間で共有されるネットワークプロファイルを継承するか、アプリ単位で上書きします",
                        "앱 간 공유 네트워크 프로필을 상속하거나 현재 앱에 대해 독립 재정의를 사용합니다",
                    ),
                    &[
                        "network",
                        "profile",
                        "shared",
                        "override",
                        "import",
                        "export",
                        "网络",
                        "档案",
                        "共享",
                        "独立覆盖",
                        "导入",
                        "导出",
                    ],
                ),
                builtin_item(
                    module,
                    "network.proxy",
                    five_locale(
                        "Proxy configuration",
                        "代理配置",
                        "代理設定",
                        "プロキシ設定",
                        "프록시 구성",
                    ),
                    five_locale(
                        "Configure automatic system proxy, manual HTTP/HTTPS/SOCKS5 proxy, bypass list, and timeout",
                        "配置自动系统代理、手动 HTTP/HTTPS/SOCKS5 代理、绕过列表与超时时间",
                        "設定自動系統代理、手動 HTTP/HTTPS/SOCKS5 代理、略過清單與逾時時間",
                        "自動システムプロキシ、手動 HTTP/HTTPS/SOCKS5 プロキシ、バイパスリスト、タイムアウトを設定します",
                        "자동 시스템 프록시, 수동 HTTP/HTTPS/SOCKS5 프록시, 우회 목록 및 시간 제한을 구성합니다",
                    ),
                    &[
                        "proxy",
                        "http",
                        "https",
                        "socks5",
                        "direct",
                        "bypass",
                        "timeout",
                        "代理",
                        "系统代理",
                        "直连",
                        "绕过",
                        "超时",
                    ],
                ),
                builtin_item(
                    module,
                    "network.mirrors",
                    five_locale(
                        "URL mirror rewrite rules",
                        "URL 镜像重写规则",
                        "URL 鏡像重寫規則",
                        "URL ミラー書き換えルール",
                        "URL 미러 재작성 규칙",
                    ),
                    five_locale(
                        "Manage prefix-wrap or host-replace acceleration mirrors, probe latency, and sort by speed",
                        "管理前缀包裹或域名替换镜像加速规则、手动测速与按延迟排序",
                        "管理前綴包裹或網域替換鏡像加速規則、手動測速與依延遲排序",
                        "プレフィックス追加やホスト置換の加速ミラー管理、遅延計測、速度順ソートを行います",
                        "접두사 래핑 또는 호스트 교체 가속 미러 관리, 지연 시간 측정 및 속도순 정렬을 수행합니다",
                    ),
                    &[
                        "mirror",
                        "rewrite",
                        "prefix",
                        "host",
                        "latency",
                        "probe",
                        "accelerate",
                        "镜像",
                        "加速",
                        "重写",
                        "测速",
                        "延迟",
                        "回退",
                        "builtin",
                        "preset",
                        "restore",
                        "github",
                        "内置",
                        "预设",
                        "恢复内置镜像",
                        "恢复默认镜像",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Updates => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: localized_from_strings(|s| s.updates_title),
            description: localized_from_strings(|s| s.updates_description),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: false,
            items: vec![
                builtin_item(
                    module,
                    "updates.check",
                    five_locale(
                        "Check for updates",
                        "检查更新",
                        "檢查更新",
                        "アップデートを確認",
                        "업데이트 확인",
                    ),
                    five_locale(
                        "Check for new versions, view incremental delta savings, release notes, and restart to apply",
                        "检查新版本、查看增量差分节省流量、更新日志并重启应用更新",
                        "檢查新版本、檢視增量差分節省流量、更新日誌並重新啟動套用更新",
                        "新バージョン確認、差分節約量やリリースノートの閲覧、再起動による適用を行います",
                        "새 버전 확인, 증분 델타 절감량 및 릴리스 노트 보기, 재시작으로 적용을 수행합니다",
                    ),
                    &[
                        "update",
                        "updates",
                        "upgrade",
                        "check",
                        "version",
                        "delta",
                        "restart",
                        "release notes",
                        "更新",
                        "升级",
                        "检查更新",
                        "版本",
                        "增量",
                        "重启",
                        "更新日志",
                        "resume",
                        "pause",
                        "checkpoint",
                        "断点续传",
                        "暂停",
                        "继续下载",
                    ],
                ),
                builtin_item(
                    module,
                    "updates.manual_download",
                    five_locale(
                        "Manual download",
                        "手动下载引导",
                        "手動下載引導",
                        "手動ダウンロード",
                        "수동 다운로드",
                    ),
                    five_locale(
                        "Copy or open mirror direct link, original direct link, and release page in your browser",
                        "复制或用浏览器打开镜像直链、原始直链与发布页链接进行手动下载",
                        "複製或使用瀏覽器開啟鏡像直連、原始直連與發佈頁連結進行手動下載",
                        "ミラー直リンク、オリジナル直リンク、リリースページをコピーまたはブラウザで開きます",
                        "미러 직접 링크, 원본 직접 링크 및 릴리스 페이지를 복사하거나 브라우저에서 엽니다",
                    ),
                    &[
                        "manual",
                        "download",
                        "link",
                        "mirror",
                        "release",
                        "copy",
                        "browser",
                        "手动下载",
                        "直链",
                        "镜像直链",
                        "发布页",
                        "复制链接",
                    ],
                ),
                builtin_item(
                    module,
                    "updates.local_package",
                    five_locale(
                        "Update from local package",
                        "从本地安装包更新",
                        "從本機安裝套件更新",
                        "ローカルパッケージから更新",
                        "로컬 패키지에서 업데이트",
                    ),
                    five_locale(
                        "Import a local .zip or .tar.gz / .tgz archive with optional SHA-256 checksum to verify and stage offline",
                        "选择本地 .zip 或 .tar.gz / .tgz 离线安装包与可选 SHA-256 校验和进行校验并暂存更新",
                        "選擇本機 .zip 或 .tar.gz / .tgz 離線安裝套件與選用 SHA-256 雜湊值進行驗證並暫存更新",
                        "ローカルの .zip または .tar.gz / .tgz アーカイブと任意の SHA-256 チェックサムでオフライン検証・ステージングします",
                        "로컬 .zip 또는 .tar.gz / .tgz 아카이브와 선택적 SHA-256 체크섬으로 오프라인 검증 및 스테이징합니다",
                    ),
                    &[
                        "offline",
                        "local",
                        "package",
                        "archive",
                        "zip",
                        "tar.gz",
                        "tgz",
                        "sha256",
                        "checksum",
                        "离线",
                        "离线安装包",
                        "本地安装包",
                        "本地包",
                        "校验",
                        "哈希",
                    ],
                ),
                builtin_item(
                    module,
                    "updates.channel",
                    five_locale(
                        "Release channel",
                        "发布通道",
                        "發佈通道",
                        "リリースチャネル",
                        "릴리스 채널",
                    ),
                    five_locale(
                        "Switch between Stable and Preview update channels",
                        "在稳定版与预览版更新通道之间切换",
                        "在穩定版與預覽版更新通道之間切換",
                        "安定版とプレビュー版の更新チャネルを切り替えます",
                        "안정판과 미리 보기 업데이트 채널 간에 전환합니다",
                    ),
                    &["channel", "stable", "preview", "通道", "稳定版", "预览版"],
                ),
                builtin_item(
                    module,
                    "updates.auto_check",
                    five_locale(
                        "Automatic update checks",
                        "自动检查更新",
                        "自動檢查更新",
                        "自動アップデート確認",
                        "자동 업데이트 확인",
                    ),
                    five_locale(
                        "Automatically check for updates and apply staged updates on app exit",
                        "自动检查可用更新并在应用退出时自动应用已暂存更新",
                        "自動檢查可用更新並在應用程式結束時自動套用已暫存更新",
                        "更新を自動的に確認し、アプリ終了時にステージ済み更新を自動適用します",
                        "업데이트를 자동으로 확인하고 앱 종료 시 스테이징된 업데이트를 자동 적용합니다",
                    ),
                    &[
                        "auto",
                        "automatic",
                        "background",
                        "apply on exit",
                        "自动检查",
                        "自动更新",
                        "退出时应用",
                    ],
                ),
                builtin_item(
                    module,
                    "updates.auto_download",
                    five_locale(
                        "Automatically download updates",
                        "自动下载更新",
                        "自動下載更新",
                        "更新を自動的にダウンロードする",
                        "자동으로 업데이트 다운로드",
                    ),
                    five_locale(
                        "Download available updates silently in the background without interrupting your work",
                        "发现新版本后在后台静默下载并暂存，不打断当前工作",
                        "發現新版本後在背景靜默下載並暫存，不打斷目前工作",
                        "作業を妨げずに新しい更新をバックグラウンドで静かにダウンロードします",
                        "작업을 방해하지 않고 백그라운드에서 새 업데이트를 조용히 다운로드합니다",
                    ),
                    &[
                        "auto download",
                        "background download",
                        "silent download",
                        "自动下载",
                        "后台下载",
                        "静默下载",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::PromptsAndBehavior => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: localized_from_strings(|s| s.prompts_behavior_title),
            description: localized_from_strings(|s| s.prompts_behavior_description),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: false,
            items: vec![
                builtin_item(
                    module,
                    "prompts_and_behavior.remembered_decisions",
                    five_locale(
                        "Remembered prompt decisions",
                        "已记忆弹窗决策",
                        "已記憶對話框決策",
                        "記憶済みの確認ダイアログ設定",
                        "기억된 확인 대화 상자 결정",
                    ),
                    five_locale(
                        "Review, change, or reset remembered \"Don't ask again\" dialog choices",
                        "查看、修改或重置已在确认弹窗中记住的“不再提示”决策",
                        "檢視、修改或重設已在確認對話框中記住的「不再詢問」決策",
                        "「次回から確認しない」で記憶したダイアログの選択を確認・変更・リセットします",
                        "확인 대화 상자에서 기억한 \"다시 묻지 않기\" 선택 항목을 검토, 변경 또는 재설정합니다",
                    ),
                    &[
                        "prompt",
                        "prompts",
                        "dialog",
                        "confirm",
                        "remember",
                        "remembered",
                        "decision",
                        "decisions",
                        "don't ask",
                        "reset",
                        "clear",
                        "提示",
                        "弹窗",
                        "确认",
                        "不再提示",
                        "决策",
                        "已记忆",
                        "每次询问",
                        "清空",
                    ],
                ),
                builtin_item(
                    module,
                    "prompts_and_behavior.window_close",
                    five_locale(
                        "Window close behavior",
                        "关闭主窗口行为",
                        "關閉主視窗行為",
                        "メインウィンドウを閉じる時の動作",
                        "기본 창 닫기 동작",
                    ),
                    five_locale(
                        "Choose whether closing the main window asks, minimizes to tray, or exits",
                        "选择关闭主窗口时每次询问、最小化到托盘或直接退出应用",
                        "選擇關閉主視窗時每次詢問、最小化到系統匣或直接結束應用程式",
                        "メインウィンドウを閉じた際に確認する・トレイに最小化する・終了するを選択します",
                        "기본 창을 닫을 때 매번 묻기, 트레이로 최소화 또는 종료 중 선택합니다",
                    ),
                    &[
                        "close",
                        "window",
                        "main window",
                        "tray",
                        "minimize",
                        "exit",
                        "quit",
                        "ask",
                        "关闭",
                        "主窗口",
                        "关闭主窗口",
                        "托盘",
                        "最小化",
                        "最小化到托盘",
                        "退出",
                    ],
                ),
                builtin_item(
                    module,
                    "prompts_and_behavior.devtools",
                    five_locale(
                        "UI DevTools",
                        "UI 调试工具",
                        "UI 偵錯工具",
                        "UI 開発者ツール",
                        "UI 개발자 도구",
                    ),
                    five_locale(
                        "Configure UI inspection tools policy (Enabled, Hotkey only, or Disabled) and quick launch",
                        "配置 UI 调试与元素检查工具策略（完整启用、仅热键或禁用）并支持快速打开",
                        "設定 UI 偵錯與元素檢查工具策略（完整啟用、僅快捷鍵或停用）並支援快速開啟",
                        "UI 検査ツールのポリシー（有効・ショートカットのみ・無効）とクイック起動を設定します",
                        "UI 검사 도구 정책(사용, 단축키만 사용 또는 사용 안 함)과 빠른 실행을 구성합니다",
                    ),
                    &[
                        "devtools",
                        "dev tools",
                        "debug",
                        "inspect",
                        "inspector",
                        "f12",
                        "hotkey",
                        "console",
                        "调试",
                        "调试工具",
                        "开发者工具",
                        "检查元素",
                        "热键",
                        "控制台",
                    ],
                ),
                builtin_item(
                    module,
                    "prompts_and_behavior.loading_delay",
                    five_locale(
                        "Loading placeholder delay",
                        "加载占位延迟",
                        "載入佔位延遲",
                        "読み込みプレースホルダー遅延",
                        "로딩 자리 표시자 지연",
                    ),
                    five_locale(
                        "Wait before showing loading spinners or skeletons to prevent flicker on fast operations",
                        "显示加载指示器或骨架屏前的静默等待时间，避免快速操作闪烁",
                        "顯示載入指示器或骨架畫面前的靜默等待時間，避免快速操作閃爍",
                        "高速な操作でのちらつきを防ぐため、読み込みインジケーターやスケルトン表示までの待機時間を設定します",
                        "빠른 작업 시 깜빡임을 방지하기 위해 로딩 표시기나 스켈레톤을 표시하기 전 대기 시간을 설정합니다",
                    ),
                    &[
                        "loading",
                        "delay",
                        "placeholder",
                        "skeleton",
                        "spinner",
                        "flicker",
                        "debounce",
                        "加载",
                        "延迟",
                        "加载占位延迟",
                        "占位",
                        "骨架屏",
                        "防闪烁",
                        "載入",
                        "延遲",
                        "読み込み",
                        "遅延",
                        "로딩",
                        "지연",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Workspace => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: five_locale(
                "Workspace",
                "工作区",
                "工作區",
                "ワークスペース",
                "작업 공간",
            ),
            description: five_locale(
                "Session restore, tab sizing, vertical tabs, hover previews, and startup welcome page",
                "会话恢复、标签页尺寸、垂直标签页、悬停预览与首启欢迎页",
                "工作階段還原、分頁大小、垂直分頁、懸停預覽與首次啟動歡迎頁",
                "セッション復元、タブ幅、垂直タブ、ホバープレビュー、起動時ウェルカムページ",
                "세션 복원, 탭 크기, 세로 탭, 호버 미리 보기 및 시작 환영 페이지",
            ),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: false,
            items: vec![
                builtin_item(
                    module,
                    "workspace.restore_session",
                    five_locale(
                        "Restore previous session",
                        "恢复上次会话",
                        "還原上次工作階段",
                        "前回のセッションを復元",
                        "이전 세션 복원",
                    ),
                    five_locale(
                        "Reopen tabs and windows from your previous session on startup",
                        "启动时自动恢复上次打开的标签页与窗口",
                        "啟動時自動還原上次開啟的分頁與視窗",
                        "起動時に前回のタブとウィンドウを復元",
                        "시작 시 이전 세션의 탭과 창을 다시 엽니다",
                    ),
                    &[
                        "workspace",
                        "session",
                        "restore",
                        "startup",
                        "tabs",
                        "工作区",
                        "会话",
                        "恢复",
                        "标签页",
                    ],
                ),
                builtin_item(
                    module,
                    "workspace.confirm_multi_tab_close",
                    five_locale(
                        "Confirm before closing multiple tabs",
                        "多标签关闭确认",
                        "關閉多個分頁前確認",
                        "複数タブを閉じる前に確認",
                        "여러 탭 닫기 확인",
                    ),
                    five_locale(
                        "Show a confirmation prompt when closing a window with multiple open tabs",
                        "关闭包含多个标签页的窗口前弹出确认提示",
                        "關閉包含多個分頁的視窗前彈出確認提示",
                        "複数タブが開いたウィンドウを閉じる前に確認",
                        "여러 탭이 열린 창을 닫기 전에 확인",
                    ),
                    &["workspace", "tab", "close", "confirm", "标签页", "关闭确认"],
                ),
                builtin_item(
                    module,
                    "workspace.tab_sizing",
                    five_locale(
                        "Tab sizing & recent tabs",
                        "标签宽度与最近标签上限",
                        "分頁寬度與最近分頁上限",
                        "タブ幅と最近のタブ上限",
                        "탭 크기 및 최근 탭 한도",
                    ),
                    five_locale(
                        "Configure horizontal tab min/max width and recently closed tab history limit",
                        "调整水平标签最小/最大宽度与最近关闭标签保留上限",
                        "調整水平分頁最小/最大寬度與最近關閉分頁保留上限",
                        "水平タブの最小・最大幅と履歴上限を設定",
                        "가로 탭 최소/최대 너비와 최근 닫은 탭 한도를 설정",
                    ),
                    &[
                        "workspace",
                        "tab width",
                        "recent tabs",
                        "min width",
                        "max width",
                        "标签宽度",
                        "最近标签",
                    ],
                ),
                builtin_item(
                    module,
                    "workspace.vertical_tabs",
                    five_locale(
                        "Vertical tabs",
                        "垂直标签页",
                        "垂直分頁",
                        "垂直タブ",
                        "세로 탭",
                    ),
                    five_locale(
                        "Display tabs along the side rail with pinned state and custom rail width",
                        "在侧栏以垂直方式展示标签页并配置固定状态与宽度",
                        "在側欄以垂直方式顯示分頁並設定固定狀態與寬度",
                        "サイドレールに垂直タブを表示し幅と固定状態を設定",
                        "측면 레일에 세로 탭을 표시하고 고정 상태와 너비를 설정",
                    ),
                    &[
                        "workspace",
                        "vertical",
                        "tabs",
                        "sidebar",
                        "pinned",
                        "垂直标签",
                        "侧边栏",
                    ],
                ),
                builtin_item(
                    module,
                    "workspace.tab_previews",
                    five_locale(
                        "Tab hover & live previews",
                        "标签悬停与实时预览",
                        "分頁懸停與即時預覽",
                        "タブのホバーとライブプレビュー",
                        "탭 호버 및 실시간 미리 보기",
                    ),
                    five_locale(
                        "Preview tab titles and live content thumbnails when hovering over tabs",
                        "鼠标悬停标签页时展示摘要或实时内容缩略图预览",
                        "滑鼠懸停分頁時顯示摘要或即時內容縮圖預覽",
                        "タブにホバーした際のプレビューとライブサムネイルを設定",
                        "탭 위에 마우스를 올릴 때 미리 보기와 실시간 썸네일을 표시",
                    ),
                    &[
                        "workspace",
                        "hover",
                        "preview",
                        "live preview",
                        "悬停预览",
                        "实时预览",
                    ],
                ),
                builtin_item(
                    module,
                    "workspace.welcome_and_persistence",
                    five_locale(
                        "Welcome page & persistence policy",
                        "首启欢迎页与页面持久化策略",
                        "歡迎頁與頁面持久化原則",
                        "ウェルカムページと永続化ポリシー",
                        "환영 페이지 및 유지 정책",
                    ),
                    five_locale(
                        "Control whether the welcome page opens on startup and how open pages persist",
                        "控制首次启动欢迎页与标签页状态持久化策略",
                        "控制首次啟動歡迎頁與分頁狀態持久化原則",
                        "ウェルカムページの表示とページ状態の永続化方針を設定",
                        "시작 환영 페이지 표시 및 페이지 상태 유지 정책을 설정",
                    ),
                    &[
                        "workspace",
                        "welcome",
                        "persistence",
                        "pinned only",
                        "clean start",
                        "欢迎页",
                        "持久化",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::InputAndSearch => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: five_locale(
                "Input & Search",
                "输入与搜索",
                "輸入與搜尋",
                "入力と検索",
                "입력 및 검색",
            ),
            description: five_locale(
                "Scroll speed, pointer debounce, context menus, and Pinyin / Shuangpin search matching",
                "滚轮倍率、鼠标防抖、右键菜单模式与拼音/双拼/首字母检索配置",
                "滾輪倍率、滑鼠防抖、右鍵選單模式與拼音/雙拼/首字母檢索設定",
                "スクロール倍率、ドラッグ閾値、右クリックメニュー、ピンイン検索設定",
                "스크롤 배율, 포인터 디바운스, 컨텍스트 메뉴 및 병음/쌍병 검색 설정",
            ),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: false,
            items: vec![
                builtin_item(
                    module,
                    "input_and_search.pointer",
                    five_locale(
                        "Wheel scroll & pointer thresholds",
                        "滚轮倍率与鼠标防抖",
                        "滾輪倍率與滑鼠防抖",
                        "スクロール倍率とドラッグ閾値",
                        "휠 스크롤 및 포인터 임계값",
                    ),
                    five_locale(
                        "Adjust wheel scroll multiplier, drag debounce threshold, and single-click cooldown",
                        "调整鼠标滚轮倍率、拖拽防抖阈值与单击误触冷却时长",
                        "調整滑鼠滾輪倍率、拖曳防抖閾值與單擊誤觸冷卻時長",
                        "ホイール倍率、ドラッグ判定、クリック冷却時間を調整",
                        "휠 스크롤 배율, 드래그 임계값 및 단일 클릭 쿨다운 조정",
                    ),
                    &[
                        "input", "wheel", "scroll", "drag", "debounce", "cooldown", "click",
                        "滚轮", "拖拽", "防抖", "冷却",
                    ],
                ),
                builtin_item(
                    module,
                    "input_and_search.menus_and_dropdown",
                    five_locale(
                        "Context menu & dropdown footer",
                        "右键菜单与下拉提示页脚",
                        "右鍵選單與下拉提示頁尾",
                        "コンテキストメニューとショートカットフッター",
                        "컨텍스트 메뉴 및 드롭다운 바닥글",
                    ),
                    five_locale(
                        "Choose compact or full context menus and toggle dropdown keyboard shortcut hints",
                        "选择精简或完整右键菜单并切换输入联想下拉快捷键提示页脚",
                        "選擇精簡或完整右鍵選單並切換輸入聯想下拉快捷鍵提示頁尾",
                        "右クリックメニュー形式とドロップダウンのショートカット表示を設定",
                        "간소화 또는 전체 컨텍스트 메뉴와 드롭다운 단축키 힌트 설정",
                    ),
                    &[
                        "input",
                        "context menu",
                        "right click",
                        "dropdown",
                        "footer",
                        "右键菜单",
                        "下拉提示",
                    ],
                ),
                builtin_item(
                    module,
                    "input_and_search.pinyin_search",
                    five_locale(
                        "Pinyin, Shuangpin & initials search",
                        "拼音、双拼与首字母检索",
                        "拼音、雙拼與首字母檢索",
                        "ピンイン・双拼・頭文字検索",
                        "병음, 쌍병 및 초성 검색",
                    ),
                    five_locale(
                        "Enable Quanpin, 6 Shuangpin keyboard schemes, and initials matching in settings search",
                        "启用全拼、六套双拼方案与拼音首字母检索，直接赋能全局设置搜索",
                        "啟用全拼、六套雙拼方案與拼音首字母檢索，直接賦能全域設定搜尋",
                        "全拼・6種の双拼配列・頭文字検索を設定検索に適用",
                        "전병, 6종 쌍병 배열 및 이니셜 검색을 설정 검색에 적용",
                    ),
                    &[
                        "search",
                        "pinyin",
                        "quanpin",
                        "shuangpin",
                        "xiaohe",
                        "ziranma",
                        "microsoft",
                        "sogou",
                        "initials",
                        "拼音",
                        "全拼",
                        "双拼",
                        "小鹤",
                        "自然码",
                        "首字母",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Shortcuts => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: localized_from_strings(|s| s.shortcuts_title),
            description: five_locale(
                "Keybinding presets, multi-chord recording, conflict detection, and JSON / Markdown export",
                "快捷键预设方案、作用域与冲突筛选、多键位录制、JSON 导入与 Markdown 速查表导出",
                "快捷鍵預設方案、作用域與衝突篩選、多鍵位錄製、JSON 匯入與 Markdown 速查表匯出",
                "キーバインドプリセット、競合検出、マルチキー録音、JSON/Markdown 出力",
                "단축키 프리셋, 충돌 감지, 다중 키 녹화 및 JSON/Markdown 내보내기",
            ),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: true,
            items: vec![
                builtin_item(
                    module,
                    "shortcuts.presets",
                    five_locale(
                        "Shortcut preset & filters",
                        "预设方案与作用域筛选",
                        "預設方案與作用域篩選",
                        "プリセットとスコープ絞り込み",
                        "프리셋 및 범위 필터",
                    ),
                    five_locale(
                        "Switch keymap presets and filter commands by scope, conflicts, or keyword",
                        "切换快捷键预设方案，并按作用域、冲突或关键词/拼音筛选命令",
                        "切換快捷鍵預設方案，並依作用域、衝突或關鍵字篩選命令",
                        "キーマッププリセット切替とスコープ・競合フィルタ",
                        "키맵 프리셋 전환 및 범위/충돌/키워드 필터링",
                    ),
                    &[
                        "shortcuts",
                        "keymap",
                        "hotkey",
                        "preset",
                        "scope",
                        "conflict",
                        "快捷键",
                        "热键",
                        "预设",
                        "冲突",
                    ],
                ),
                builtin_item(
                    module,
                    "shortcuts.bindings",
                    five_locale(
                        "Command keybindings & recording",
                        "命令多键位录制与冲突覆盖",
                        "命令多鍵位錄製與衝突覆蓋",
                        "コマンドキー割り当てと録音",
                        "명령 키 바인딩 및 녹화",
                    ),
                    five_locale(
                        "Record multiple keybindings per action with conflict confirmation and reset",
                        "为单个动作录制多个键位组合，支持冲突二次确认与恢复默认",
                        "為單一動作錄製多個鍵位組合，支援衝突二次確認與恢復預設",
                        "アクションごとの複数キー割り当て・競合確認・リセット",
                        "동작별 다중 키 바인딩 녹화, 충돌 확인 및 기본값 복원",
                    ),
                    &[
                        "shortcuts",
                        "record",
                        "binding",
                        "chord",
                        "override",
                        "reset",
                        "录制",
                        "键位",
                        "恢复默认",
                    ],
                ),
                builtin_item(
                    module,
                    "shortcuts.import_export",
                    five_locale(
                        "Import JSON & export Markdown cheatsheet",
                        "JSON 导入与 Markdown 速查表导出",
                        "JSON 匯入與 Markdown 速查表匯出",
                        "JSON 読込と Markdown チートシート出力",
                        "JSON 가져오기 및 Markdown 치트시트 내보내기",
                    ),
                    five_locale(
                        "Import custom shortcut overrides or export a printable Markdown reference table",
                        "导入自定义快捷键 JSON 配置或导出 Markdown 快捷键速查表",
                        "匯入自訂快捷鍵 JSON 設定或匯出 Markdown 快捷鍵速查表",
                        "カスタムキー設定の JSON インポートと Markdown 出力",
                        "사용자 지정 단축키 JSON 가져오기 또는 Markdown 치트시트 내보내기",
                    ),
                    &[
                        "shortcuts",
                        "import",
                        "export",
                        "json",
                        "markdown",
                        "cheatsheet",
                        "导入",
                        "导出",
                        "速查表",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Storage => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: five_locale(
                "Storage",
                "存储与缓存",
                "儲存與快取",
                "ストレージ",
                "저장소",
            ),
            description: five_locale(
                "Cache directory, capacity limit, missing-asset cleanup, and data root mode",
                "通用缓存目录、最大缓存上限、缺失资源自动清理与数据根目录模式",
                "通用快取目錄、最大快取上限、遺失資源自動清理與資料根目錄模式",
                "キャッシュ保存先、容量上限、欠損アセット自動掃除、データルート設定",
                "캐시 디렉터리, 용량 한도, 누락 리소스 자동 정리 및 데이터 루트 모드",
            ),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: false,
            items: vec![
                builtin_item(
                    module,
                    "storage.cache",
                    five_locale(
                        "Cache directory & size limit",
                        "缓存目录与容量上限",
                        "快取目錄與容量上限",
                        "キャッシュディレクトリと容量上限",
                        "캐시 디렉터리 및 용량 한도",
                    ),
                    five_locale(
                        "Configure the cache location, maximum cache size in MiB, and automatic cleanup",
                        "设置通用缓存目录路径、最大缓存容量上限及缺失资源自动清理",
                        "設定通用快取目錄路徑、最大快取容量上限及遺失資源自動清理",
                        "キャッシュ保存先、最大容量（MiB）、欠損アセット自動削除を設定",
                        "캐시 위치, 최대 용량(MiB) 및 누락 리소스 자동 정리를 설정",
                    ),
                    &[
                        "storage",
                        "cache",
                        "directory",
                        "limit",
                        "clean",
                        "cleanup",
                        "存储",
                        "缓存",
                        "目录",
                        "清理",
                    ],
                ),
                builtin_item(
                    module,
                    "storage.data_root",
                    five_locale(
                        "Data root mode & migration",
                        "数据根模式与迁移",
                        "資料根模式與遷移",
                        "データルートモードと移行",
                        "데이터 루트 모드 및 마이그레이션",
                    ),
                    five_locale(
                        "Switch between Standard, Portable, and Custom data root directories with migration confirmation",
                        "在标准、便携与自定义数据根目录间切换，并在迁移冲突时二次确认",
                        "在標準、可攜與自訂資料根目錄間切換，並在遷移衝突時二次確認",
                        "標準・ポータブル・カスタムのデータルート切替と移行確認",
                        "표준, 포터블 및 사용자 지정 데이터 루트 전환 및 마이그레이션 확인",
                    ),
                    &[
                        "storage",
                        "data root",
                        "portable",
                        "custom",
                        "migration",
                        "数据根",
                        "便携",
                        "迁移",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Diagnostics => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: five_locale(
                "Diagnostics",
                "诊断与性能",
                "診斷與效能",
                "診断とパフォーマンス",
                "진단 및 성능",
            ),
            description: five_locale(
                "Log level, file logging, DevTools console, telemetry, redacted bundles, and performance status",
                "运行日志级别、文件日志、DevTools 控制台、匿名遥测、离线脱敏诊断包与性能状态",
                "執行日誌層級、日誌寫入、DevTools 主控台、匿名遙測、離線去識別診斷包與效能狀態",
                "ログレベル、ファイル出力、DevTools、匿名テレメトリ、診断バンドル、パフォーマンス状態",
                "로그 수준, 파일 로깅, DevTools 콘솔, 익명 텔레메트리, 진단 번들 및 성능 상태",
            ),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: true,
            items: vec![
                builtin_item(
                    module,
                    "diagnostics.logging",
                    five_locale(
                        "Runtime log level & log directory",
                        "运行日志级别与文件日志",
                        "執行日誌層級與日誌目錄",
                        "ログレベルとログ出力先",
                        "런타임 로그 수준 및 로그 디렉터리",
                    ),
                    five_locale(
                        "Adjust runtime log verbosity, toggle file logging, and open the log folder",
                        "调整运行日志详细级别、切换日志文件保存开关并打开日志目录",
                        "調整執行日誌詳細層級、切換日誌寫入開關並開啟日誌目錄",
                        "ログ詳細度、ファイル出力切替、ログフォルダ表示を設定",
                        "런타임 로그 수준, 파일 로깅 토글 및 로그 폴더 열기",
                    ),
                    &[
                        "diagnostics",
                        "log",
                        "logging",
                        "trace",
                        "debug",
                        "info",
                        "warn",
                        "error",
                        "日志",
                        "诊断",
                    ],
                ),
                builtin_item(
                    module,
                    "diagnostics.tools_and_bundle",
                    five_locale(
                        "DevTools console, telemetry & diagnostic bundle",
                        "DevTools、遥测与离线脱敏诊断包",
                        "DevTools、遙測與離線診斷包",
                        "DevTools・テレメトリ・診断バンドル",
                        "DevTools, 텔레메트리 및 진단 번들",
                    ),
                    five_locale(
                        "Control in-app DevTools console, anonymous telemetry, and export a redacted offline bundle",
                        "管理应用内 DevTools 控制台、匿名诊断遥测并导出离线脱敏诊断包",
                        "管理應用程式內 DevTools 主控台、匿名診斷遙測並匯出離線去識別診斷包",
                        "アプリ内 DevTools、匿名テレメトリ、オフライン診断バンドル出力",
                        "앱 내 DevTools 콘솔, 익명 텔레메트리 및 오프라인 진단 번들 내보내기",
                    ),
                    &[
                        "diagnostics",
                        "devtools",
                        "console",
                        "telemetry",
                        "bundle",
                        "redact",
                        "export",
                        "诊断包",
                        "遥测",
                        "脱敏",
                    ],
                ),
                builtin_item(
                    module,
                    "diagnostics.performance_gate",
                    five_locale(
                        "Performance status & target tier",
                        "性能状态与目标档位",
                        "效能狀態與目標檔位",
                        "パフォーマンス状態と目標ティア",
                        "성능 상태 및 목표 티어",
                    ),
                    five_locale(
                        "Inspect live frame-time health status and select Power Saver, Balanced, or Performance tier",
                        "查看性能健康状态指标并选择节能、均衡或性能优先目标档位",
                        "檢視效能健康狀態並選擇節能、均衡或效能優先目標檔位",
                        "フレーム時間ヘルス状態と省電力・バランス・高パフォーマンス切替",
                        "성능 상태 확인 및 절전/균형/고성능 목표 티어 선택",
                    ),
                    &[
                        "diagnostics",
                        "performance",
                        "health",
                        "fps",
                        "frame time",
                        "tier",
                        "性能",
                        "状态",
                        "档位",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Mcp => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: five_locale("MCP", "MCP 服务", "MCP 服務", "MCP サービス", "MCP 서비스"),
            description: five_locale(
                "Model Context Protocol transport, loopback token auth, host allowlists, and capability tiers",
                "MCP 总开关、Stdio IPC、传输模式、监听端口、回环 Token 鉴权、白名单与分级能力权限",
                "MCP 總開關、Stdio IPC、傳輸模式、監聽連接埠、回環 Token 驗證、白名單與分級能力權限",
                "MCP サーバー有効化、Stdio/HTTP 転送、トークン認証、許可ホストと権限ティア",
                "MCP 서버 활성화, Stdio/HTTP 전송, 토큰 인증, 허용 호스트 및 권한 티어",
            ),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: true,
            items: vec![
                builtin_item(
                    module,
                    "mcp.service_and_transport",
                    five_locale(
                        "MCP service & transport mode",
                        "MCP 总开关与传输模式",
                        "MCP 總開關與傳輸模式",
                        "MCP サービスと転送モード",
                        "MCP 서비스 및 전송 모드",
                    ),
                    five_locale(
                        "Enable MCP service, Stdio IPC, loopback HTTP, or cross-device HTTP with host and port",
                        "控制 MCP 总开关、Stdio IPC、传输模式及监听地址与端口",
                        "控制 MCP 總開關、Stdio IPC、傳輸模式及監聽位址與連接埠",
                        "MCP 有効化、Stdio IPC、転送モード、ホスト・ポートを設定",
                        "MCP 활성화, Stdio IPC, 전송 모드 및 호스트/포트 설정",
                    ),
                    &[
                        "mcp",
                        "stdio",
                        "ipc",
                        "http",
                        "transport",
                        "port",
                        "host",
                        "remote",
                        "cross device",
                        "传输",
                        "端口",
                        "远程暴露",
                    ],
                ),
                builtin_item(
                    module,
                    "mcp.auth_and_allowlist",
                    five_locale(
                        "Token authentication & allowlists",
                        "Token 鉴权与 Host / Origin 白名单",
                        "Token 驗證與 Host / Origin 白名單",
                        "トークン認証と許可リスト",
                        "토큰 인증 및 허용 목록",
                    ),
                    five_locale(
                        "Enforce bearer token authentication on loopback and manage Allowed Hosts and Origins",
                        "配置回环 Bearer Token 强制鉴权、令牌轮换与 Allowed Hosts / Origins 白名单",
                        "設定回環 Bearer Token 強制驗證、權杖輪換與 Allowed Hosts / Origins 白名單",
                        "ループバック認証トークン、トークン再生成、許可 Host/Origin 管理",
                        "루프백 토큰 인증, 토큰 순환 및 허용 Host/Origin 관리",
                    ),
                    &[
                        "mcp",
                        "token",
                        "bearer",
                        "auth",
                        "loopback",
                        "allowed hosts",
                        "allowed origins",
                        "鉴权",
                        "令牌",
                        "白名单",
                    ],
                ),
                builtin_item(
                    module,
                    "mcp.capabilities",
                    five_locale(
                        "Capability permissions",
                        "分级能力权限",
                        "分級能力權限",
                        "機能権限ティア",
                        "기능 권한 티어",
                    ),
                    five_locale(
                        "Manage Read-only, Write, UI control, and Admin capability tiers with confirmation for high-risk access",
                        "管理只读、写入、UI 操控与管理权限档位，高危能力默认关闭并需二次确认",
                        "管理唯讀、寫入、UI 操控與管理權限檔位，高危能力預設關閉並需二次確認",
                        "読取・書込・UI 操作・管理ティアの権限を管理（高リスク機能は確認必須）",
                        "읽기 전용, 쓰기, UI 제어 및 관리자 권한 티어 관리",
                    ),
                    &[
                        "mcp",
                        "permission",
                        "capability",
                        "read only",
                        "write",
                        "ui control",
                        "admin",
                        "权限",
                        "操控",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::SystemAndPermissions => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: five_locale(
                "System & Permissions",
                "系统集成与权限",
                "系統整合與權限",
                "システムと権限",
                "시스템 및 권한",
            ),
            description: five_locale(
                "Launch at login, tray startup, welcome page, capability permissions audit, and privacy toggles",
                "开机自启与静默托盘、重新打开欢迎页、应用能力权限授权审计与通用隐私保护开关",
                "開機自動啟動與背景系統列、重新開啟歡迎頁、應用程式能力權限與隱私保護",
                "ログイン時起動、トレイ格納、ウェルカムページ、機能権限管理とプライバシー",
                "로그인 시 시작, 트레이 시작, 환영 페이지, 기능 권한 감사 및 개인정보 보호",
            ),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: true,
            items: vec![
                builtin_item(
                    module,
                    "system_and_permissions.startup",
                    five_locale(
                        "Launch at login & tray startup",
                        "开机自启与静默托盘",
                        "開機自啟與靜默系統列",
                        "ログイン時起動とトレイ起動",
                        "로그인 시 시작 및 트레이 시작",
                    ),
                    five_locale(
                        "Start automatically when you sign in, launch minimized to tray, or reopen the welcome page",
                        "配置开机自启、启动时最小化到系统托盘及重新打开首启欢迎页",
                        "設定開機自啟、啟動時最小化至系統列及重新開啟歡迎頁",
                        "自動起動・トレイ最小化起動・ウェルカムページ再表示を設定",
                        "로그인 시 자동 시작, 트레이 최소화 시작 및 환영 페이지 다시 열기",
                    ),
                    &[
                        "system",
                        "autostart",
                        "login",
                        "tray",
                        "minimized",
                        "welcome",
                        "开机自启",
                        "托盘",
                        "欢迎页",
                    ],
                ),
                builtin_item(
                    module,
                    "system_and_permissions.permissions",
                    five_locale(
                        "App capability permissions & audit",
                        "应用能力权限与审计",
                        "應用程式能力權限與稽核",
                        "アプリ機能権限と監査ログ",
                        "앱 기능 권한 및 감사",
                    ),
                    five_locale(
                        "Grant or revoke application capability permissions and review the recent permission audit trail",
                        "授权或撤销通用应用能力权限并查看近期权限变更审计记录",
                        "授權或撤銷通用應用程式能力權限並檢視近期權限變更稽核紀錄",
                        "アプリ機能権限の許可・取消と直近の監査履歴を確認",
                        "앱 기능 권한 부여/철회 및 최근 권한 감사 기록 확인",
                    ),
                    &[
                        "permissions",
                        "grant",
                        "revoke",
                        "audit",
                        "capability",
                        "security",
                        "权限",
                        "授权",
                        "撤销",
                        "审计",
                    ],
                ),
                builtin_item(
                    module,
                    "system_and_permissions.privacy",
                    five_locale(
                        "Privacy protection",
                        "隐私保护开关",
                        "隱私保護開關",
                        "プライバシー保護",
                        "개인정보 보호",
                    ),
                    five_locale(
                        "Hide recent items from the taskbar and redact local file paths in exported reports",
                        "在任务栏隐藏最近项目并在导出报告时自动脱敏本地路径",
                        "在工作列隱藏最近項目並在匯出報告時自動去識別本地路徑",
                        "タスクバーの履歴非表示とレポート内のパス秘匿化を設定",
                        "작업 표시줄 최근 항목 숨기기 및 보고서 경로 마스킹 설정",
                    ),
                    &[
                        "privacy",
                        "taskbar",
                        "redact",
                        "paths",
                        "隐私",
                        "脱敏",
                        "任务栏",
                    ],
                ),
            ],
        },
        BuiltinSettingsModule::Installation => SettingsModuleDescriptor {
            id: SettingsModuleId::Builtin(module),
            kind: SettingsModuleKind::Builtin(module),
            title: installation_module_title(),
            description: installation_module_description(),
            icon: WidgetIcon::fluent_color(module.color_icon()),
            placement: SettingsModulePlacement::Primary,
            conditional: true,
            items: vec![builtin_item(
                module,
                "installation.artifacts",
                installation_overview_title(),
                installation_overview_description(),
                &[
                    "installation",
                    "installer",
                    "install",
                    "artifact",
                    "artifacts",
                    "shortcut",
                    "shortcuts",
                    "desktop",
                    "start menu",
                    "path",
                    "file association",
                    "associations",
                    "repair",
                    "安装",
                    "安装产物",
                    "快捷方式",
                    "桌面快捷方式",
                    "开始菜单",
                    "环境变量",
                    "文件关联",
                    "修复",
                ],
            )],
        },
    }
}

#[cfg(test)]
mod tests {
    use unbound_i18n::Locale;

    use super::{BuiltinSettingsModule, builtin_module_descriptor};

    #[test]
    fn shortcuts_module_title_covers_all_seven_locales() {
        let descriptor = builtin_module_descriptor(BuiltinSettingsModule::Shortcuts);
        let expected = [
            (Locale::EnUs, "Shortcuts"),
            (Locale::ZhCn, "快捷键"),
            (Locale::ZhTw, "快捷鍵"),
            (Locale::JaJp, "ショートカット"),
            (Locale::KoKr, "단축키"),
            (Locale::DeDe, "Tastenkürzel"),
            (Locale::FrFr, "Raccourcis"),
        ];

        assert_eq!(Locale::ALL.len(), expected.len());
        for (locale, expected_title) in expected {
            let resolved = descriptor.title.resolve(locale);
            assert!(
                !resolved.trim().is_empty(),
                "Shortcuts title should be non-empty for {}",
                locale.tag()
            );
            assert_eq!(
                resolved,
                expected_title,
                "Shortcuts title mismatch for {}",
                locale.tag()
            );
            if locale != Locale::EnUs {
                assert_eq!(
                    descriptor.title.explicit_translation(locale.tag()),
                    Some(expected_title),
                    "Shortcuts title must provide explicit translation for {}",
                    locale.tag()
                );
            }
        }
    }
}
