//! WinUI 3 规范名、目录分类与控件能力边界的唯一事实源。
//!
//! 目录枚举以 WinUI 3 官方规范名为主键（例如 `ToggleSwitch`、`ComboBox`），而差分系统、
//! 展台与设计规律巡检同样以官方名称寻址同一个控件。本模块承担四项编译期穷举职责：
//!
//! 1. [`WidgetCatalogId::winui3_name`] 返回该组件对应的官方规范名；
//! 2. [`WidgetCatalogId::from_winui3_name`] 按官方规范名反查目录标识；
//! 3. [`WidgetCatalogId::class`] 区分基准对齐控件、Community Toolkit 控件与
//!    自有独有控件，供批量差分与风格巡检筛选；
//! 4. [`WidgetCatalogId::capabilities`] 声明全部 138 个变体的 [`WidgetCapabilities`]
//!    （含 [`OverflowStrategy`]、文本截断、浮层贴边翻转与几何动画标记，遵循 ADR-0031）；
//! 5. [`WidgetCatalogId::parity_coverage`] 声明全部 138 个变体的 [`ParityCoverage`]
//!    真机像素对照边界（遵循 ADR-0053）。
//!
//! 所有映射均为无通配符穷举 `match`，新增目录变体时若不在此处归类会直接触发 `E0004` 编译失败。

use crate::WidgetCatalogId;

/// 控件内容溢出时的官方处理策略（ADR-0031）。
///
/// 由 [`WidgetCatalogId::capabilities`] 在编译期穷举声明，并由运行期参数化契约测试
/// 自动遍历校验所有声明 `OverlayScrollbar*` 的组件。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverflowStrategy {
    /// 控件自身无内部滚动或溢出容器行为。
    None,
    /// 仅垂直方向溢出时渲染 Win11 按需叠加滚动条（复用 `emit_scrollbar`）。
    OverlayScrollbarVertical,
    /// 水平与垂直双轴溢出时渲染 Win11 按需叠加滚动条（如 `ScrollView`）。
    OverlayScrollbarBoth,
    /// 水平溢出走左右翻页箭头按钮，不绘制底边滚动条（如 `TabView`）。
    TabStripButtons,
    /// 溢出项收敛至弹出式溢出菜单（如 `CommandBar`、`MenuBar`）。
    MenuOverflowPopup,
    /// 自身不内置滚动容器，长内容由宿主外层 `ScrollView` 承载（如 `Form`）。
    ExternalScrollView,
}

impl OverflowStrategy {
    /// 该策略在内容溢出时是否渲染按需叠加滚动条（含单轴垂直与双轴）。
    #[must_use]
    pub const fn uses_overlay_scrollbar(self) -> bool {
        matches!(
            self,
            Self::OverlayScrollbarVertical | Self::OverlayScrollbarBoth
        )
    }

    /// 策略的稳定标识，用于测试诊断与合规报告。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::OverlayScrollbarVertical => "overlay-scrollbar-vertical",
            Self::OverlayScrollbarBoth => "overlay-scrollbar-both",
            Self::TabStripButtons => "tab-strip-buttons",
            Self::MenuOverflowPopup => "menu-overflow-popup",
            Self::ExternalScrollView => "external-scroll-view",
        }
    }
}

/// 控件在能力边界（Widget Capability Boundary）上的正交维度声明。
///
/// 全部 [`WidgetCatalogId`] 变体均须通过无通配符的穷举 `match` 返回本结构体，
/// 确保未来新增控件不会在溢出滚动条、文本截断、贴边翻转或几何动画维度上静默漏检。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WidgetCapabilities {
    /// 内容溢出时的官方策略。
    pub overflow: OverflowStrategy,
    /// 文本标签或单元格在窄容器下是否需要截断省略或裁剪。
    pub text_elidable: bool,
    /// 浮层或弹出表面在贴近视口边缘时是否需要自动翻转或夹紧定位。
    pub overlay_flippable: bool,
    /// 是否包含驱动几何坐标或尺寸变化的过渡动画（须受中间帧几何不变量测试看守）。
    pub animates_geometry: bool,
}

impl WidgetCapabilities {
    /// 默认基础能力：无内部滚动、不自动截断、非贴边翻转浮层、无几何动画。
    pub const NONE: Self = Self {
        overflow: OverflowStrategy::None,
        text_elidable: false,
        overlay_flippable: false,
        animates_geometry: false,
    };

    /// 以指定溢出策略构造能力声明。
    #[must_use]
    pub const fn with_overflow(overflow: OverflowStrategy) -> Self {
        Self {
            overflow,
            ..Self::NONE
        }
    }

    /// 标记文本在窄容器下支持截断省略或裁剪。
    #[must_use]
    pub const fn elidable(mut self) -> Self {
        self.text_elidable = true;
        self
    }

    /// 标记浮层支持贴边自动翻转与视口夹紧。
    #[must_use]
    pub const fn flippable(mut self) -> Self {
        self.overlay_flippable = true;
        self
    }

    /// 标记控件包含几何动画（须通过中间帧几何不变量回归）。
    #[must_use]
    pub const fn animated_geometry(mut self) -> Self {
        self.animates_geometry = true;
        self
    }
}

/// 组件在三合一清单中的工程对齐层级（ADR-0048）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ControlClass {
    /// WinUI 3 官方存在的基准对齐控件，可进入一对一参考图差分。
    Baseline,
    /// Windows Community Toolkit 及主流开源社区库中的扩展控件。
    Community,
    /// WinUI 3 不存在的 Unbound 自有独有控件，走 Fluent 规律巡检。
    Exclusive,
}

impl ControlClass {
    /// 该分类是否参与一对一参考图像素差分。
    #[must_use]
    pub const fn participates_in_parity(self) -> bool {
        matches!(self, Self::Baseline | Self::Community)
    }

    /// 分类的稳定标识，用于报告与测试。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Community => "community",
            Self::Exclusive => "exclusive",
        }
    }
}

/// 控件在真实 WinUI 3 生态中的具体出处项目（ADR-0048）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ControlOrigin {
    /// Microsoft WinUI 3 / Windows App SDK 官方控件库。
    WinUi3Official,
    /// Windows Community Toolkit 官方社区扩展库。
    WindowsCommunityToolkit,
    /// DevWinUI 开源组件库。
    DevWinUI,
    /// WinUI.TableView 开源数据表组件。
    WinUITableView,
    /// WinUIEx 开源窗口与增强输入组件库。
    WinUIEx,
    /// LiveCharts2 开源图表组件库。
    LiveCharts2,
    /// Microsoft PowerToys 开源工具箱组件。
    PowerToys,
    /// Unbound 原生自有组件。
    UnboundNative,
}

impl ControlOrigin {
    /// 按展台来历分组顺序排列的全部 8 个具体出处项目。
    pub const ALL: [Self; 8] = [
        Self::WinUi3Official,
        Self::WindowsCommunityToolkit,
        Self::DevWinUI,
        Self::WinUITableView,
        Self::WinUIEx,
        Self::LiveCharts2,
        Self::PowerToys,
        Self::UnboundNative,
    ];

    /// 出处项目总数。
    pub const COUNT: usize = Self::ALL.len();

    /// 出处项目的稳定短标识，用于路由与测试。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WinUi3Official => "winui3-official",
            Self::WindowsCommunityToolkit => "windows-community-toolkit",
            Self::DevWinUI => "dev-winui",
            Self::WinUITableView => "winui-tableview",
            Self::WinUIEx => "winui-ex",
            Self::LiveCharts2 => "livecharts2",
            Self::PowerToys => "powertoys",
            Self::UnboundNative => "unbound-native",
        }
    }

    /// 出处项目的英文完整显示名称。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WinUi3Official => "Microsoft WinUI 3",
            Self::WindowsCommunityToolkit => "Windows Community Toolkit",
            Self::DevWinUI => "DevWinUI",
            Self::WinUITableView => "WinUI.TableView",
            Self::WinUIEx => "WinUIEx",
            Self::LiveCharts2 => "LiveCharts2",
            Self::PowerToys => "PowerToys",
            Self::UnboundNative => "Unbound Native",
        }
    }

    /// 展台卡片右上角使用的紧凑英文来源角标文案。
    #[must_use]
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::WinUi3Official => "WinUI 3",
            Self::WindowsCommunityToolkit => "Toolkit",
            Self::DevWinUI => "DevWinUI",
            Self::WinUITableView => "TableView",
            Self::WinUIEx => "WinUIEx",
            Self::LiveCharts2 => "LiveCharts2",
            Self::PowerToys => "PowerToys",
            Self::UnboundNative => "Unbound",
        }
    }

    /// 该出处项目默认对应的工程对齐层级。
    #[must_use]
    pub const fn default_class(self) -> ControlClass {
        match self {
            Self::WinUi3Official => ControlClass::Baseline,
            Self::WindowsCommunityToolkit
            | Self::DevWinUI
            | Self::WinUITableView
            | Self::WinUIEx
            | Self::LiveCharts2
            | Self::PowerToys => ControlClass::Community,
            Self::UnboundNative => ControlClass::Exclusive,
        }
    }

    /// 出处项目的官方文档或开源仓库地址。
    #[must_use]
    pub const fn reference_url(self) -> &'static str {
        match self {
            Self::WinUi3Official => {
                "https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/"
            }
            Self::WindowsCommunityToolkit => "https://github.com/CommunityToolkit/Windows",
            Self::DevWinUI => "https://github.com/ghost1372/DevWinUI",
            Self::WinUITableView => "https://github.com/w-ahmad/WinUI.TableView",
            Self::WinUIEx => "https://github.com/dotMorten/Winuiex",
            Self::LiveCharts2 => {
                "https://livecharts.dev/docs/winui/2.0.0-rc1/Overview.Installation"
            }
            Self::PowerToys => "https://github.com/microsoft/PowerToys",
            Self::UnboundNative => "https://github.com/unbound-ui/unbound-ui",
        }
    }
}

/// 控件工程实现状态（ADR-0048）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ControlStatus {
    /// 已实现真实发射器并纳入 `WidgetCatalogId`。
    Implemented,
    /// 登记于 `ControlRoadmap`、尚未实现但在展台提前可见的规划占位。
    Planned,
}

impl ControlStatus {
    /// 状态的稳定短标识。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Implemented => "implemented",
            Self::Planned => "planned",
        }
    }

    /// 状态的英文显示名称。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Implemented => "Implemented",
            Self::Planned => "Planned",
        }
    }
}

/// 控件在真机像素对照（Parity）中的覆盖边界（ADR-0053、ADR-0058）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ParityCoverage {
    /// 具备真实 WinUI 3 / 社区 8.x NuGet 真机参考宿主配方，纳入 1:1 像素对照报告。
    ReferenceBacked,
    /// 停留在 UWP 7.x 或无原生 WinUI 3 对应包（如 `BladeView`、`OrbitView`），严禁手写假人凑对照。
    NoUpstreamWinUi3Package,
    /// 行级或内部合成原语（如 `RichTextLine`），由上层完整控件承担真机对照。
    InternalPrimitive,
    /// 依赖外部进程、硬件流或顶层 OS 窗口宿主（如 `WebView2`、`CaptureElement`、`SwapChainPanel`、`AppWindow`、`MapControl`），无法静态离屏截图，走契约与结构单测。
    HostOrHardwareDependent,
    /// Unbound 自有独有控件，WinUI 3 无对应物，不参与 1:1 像素差分而走 Fluent 规律巡检。
    ExclusiveNative,
}

impl ParityCoverage {
    /// 按清单统计顺序排列的全部 5 种真机对照覆盖边界。
    pub const ALL: [Self; 5] = [
        Self::ReferenceBacked,
        Self::NoUpstreamWinUi3Package,
        Self::InternalPrimitive,
        Self::HostOrHardwareDependent,
        Self::ExclusiveNative,
    ];

    /// 覆盖边界变体总数。
    pub const COUNT: usize = Self::ALL.len();

    /// 覆盖边界的稳定短标识，用于报告与测试。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReferenceBacked => "reference-backed",
            Self::NoUpstreamWinUi3Package => "no-upstream-winui3-package",
            Self::InternalPrimitive => "internal-primitive",
            Self::HostOrHardwareDependent => "host-or-hardware-dependent",
            Self::ExclusiveNative => "exclusive-native",
        }
    }

    /// 覆盖边界的英文显示名称。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ReferenceBacked => "Reference-Backed",
            Self::NoUpstreamWinUi3Package => "No Upstream WinUI 3 Package",
            Self::InternalPrimitive => "Internal Primitive",
            Self::HostOrHardwareDependent => "Host or Hardware Dependent",
            Self::ExclusiveNative => "Exclusive Native",
        }
    }

    /// 覆盖边界的一句话英文说明。
    #[must_use]
    pub const fn summary(self) -> &'static str {
        match self {
            Self::ReferenceBacked => {
                "Backed by a real WinUI 3 or Community Toolkit 8.x NuGet reference host recipe."
            }
            Self::NoUpstreamWinUi3Package => {
                "Remained on UWP 7.x without a native WinUI 3 package; never uses hand-drawn mock references."
            }
            Self::InternalPrimitive => {
                "Line-level or internal composition primitive covered indirectly by higher-level controls."
            }
            Self::HostOrHardwareDependent => {
                "Depends on an external host engine, hardware stream, or top-level OS window; verified by contract tests without mock references."
            }
            Self::ExclusiveNative => {
                "Unbound-native control with no WinUI 3 counterpart; governed by Fluent design checks."
            }
        }
    }

    /// 该覆盖边界是否应纳入 1:1 真机像素对照报告。
    #[must_use]
    pub const fn expects_reference_parity(self) -> bool {
        matches!(self, Self::ReferenceBacked)
    }
}

/// 目录控件的 10 个功能分类（展台导航树、分类索引与首页导览的唯一事实源）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ControlCategory {
    /// 基础输入（按钮、选择、滑块与取色）。
    BasicInput,
    /// 文本编辑与结构化表单。
    TextAndForm,
    /// 日期、月历与时间选择。
    DateAndTime,
    /// 集合视图、树表与数据可视化。
    CollectionsAndData,
    /// 布局容器、分栏与停靠工作区。
    LayoutAndContainers,
    /// 顶层导航、标签页与路径定位。
    Navigation,
    /// 菜单栏、命令栏与快捷工具条。
    MenusAndToolbars,
    /// 对话框、气泡浮层与通知反馈。
    DialogsAndOverlays,
    /// 状态进度、媒体展示与滚动容器。
    StatusMediaAndScrolling,
    /// 无限画布、节点图与专业开发者工具（Unbound 特色）。
    CanvasGraphAndDevTools,
}

impl ControlCategory {
    /// 按展台导航顺序排列的全部 10 个功能分类。
    pub const ALL: [Self; 10] = [
        Self::BasicInput,
        Self::TextAndForm,
        Self::DateAndTime,
        Self::CollectionsAndData,
        Self::LayoutAndContainers,
        Self::Navigation,
        Self::MenusAndToolbars,
        Self::DialogsAndOverlays,
        Self::StatusMediaAndScrolling,
        Self::CanvasGraphAndDevTools,
    ];

    /// 分类总数。
    pub const COUNT: usize = Self::ALL.len();

    /// 返回分类在 [`Self::ALL`] 中的稳定索引。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::BasicInput => 0,
            Self::TextAndForm => 1,
            Self::DateAndTime => 2,
            Self::CollectionsAndData => 3,
            Self::LayoutAndContainers => 4,
            Self::Navigation => 5,
            Self::MenusAndToolbars => 6,
            Self::DialogsAndOverlays => 7,
            Self::StatusMediaAndScrolling => 8,
            Self::CanvasGraphAndDevTools => 9,
        }
    }

    /// 按索引还原分类。
    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        if index < Self::ALL.len() {
            Some(Self::ALL[index])
        } else {
            None
        }
    }

    /// 分类的稳定短标识，用于路由与测试。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BasicInput => "basic-input",
            Self::TextAndForm => "text-and-form",
            Self::DateAndTime => "date-and-time",
            Self::CollectionsAndData => "collections-and-data",
            Self::LayoutAndContainers => "layout-and-containers",
            Self::Navigation => "navigation",
            Self::MenusAndToolbars => "menus-and-toolbars",
            Self::DialogsAndOverlays => "dialogs-and-overlays",
            Self::StatusMediaAndScrolling => "status-media-and-scrolling",
            Self::CanvasGraphAndDevTools => "canvas-graph-and-devtools",
        }
    }

    /// 分类的英文标准显示名称。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BasicInput => "Basic Input",
            Self::TextAndForm => "Text & Form",
            Self::DateAndTime => "Date & Time",
            Self::CollectionsAndData => "Collections & Data",
            Self::LayoutAndContainers => "Layout & Containers",
            Self::Navigation => "Navigation",
            Self::MenusAndToolbars => "Menus & Toolbars",
            Self::DialogsAndOverlays => "Dialogs & Overlays",
            Self::StatusMediaAndScrolling => "Status, Media & Scrolling",
            Self::CanvasGraphAndDevTools => "Canvas, Graph & DevTools",
        }
    }

    /// 分类的一句话英文概述。
    #[must_use]
    pub const fn summary(self) -> &'static str {
        match self {
            Self::BasicInput => "Buttons, toggles, sliders, pickers and direct actions.",
            Self::TextAndForm => {
                "Single/multi-line text, rich editors, schema forms and structured inputs."
            }
            Self::DateAndTime => "Calendar views, date/range pickers and time wheels.",
            Self::CollectionsAndData => "Virtualized lists, grids, trees, data tables and charts.",
            Self::LayoutAndContainers => {
                "Cards, expanders, split panes, docking and adaptive panels."
            }
            Self::Navigation => "NavigationView, tabs, breadcrumbs, pivots and address bars.",
            Self::MenusAndToolbars => {
                "Menu bars, context flyouts, command bars and command palette."
            }
            Self::DialogsAndOverlays => {
                "Modal dialogs, flyouts, tooltips, teaching tips and toasts."
            }
            Self::StatusMediaAndScrolling => {
                "Progress indicators, info bars, avatars, images and scroll views."
            }
            Self::CanvasGraphAndDevTools => {
                "Node graphs, curve/gradient editors, timelines, code and terminal."
            }
        }
    }

    /// 遍历归属该分类的全部目录控件。
    pub fn controls(self) -> impl Iterator<Item = WidgetCatalogId> {
        WidgetCatalogId::ALL
            .iter()
            .copied()
            .filter(move |id| id.category() == self)
    }

    /// 返回该分类下的控件数量。
    #[must_use]
    pub const fn count(self) -> usize {
        let mut idx = 0;
        let mut total = 0;
        while idx < WidgetCatalogId::ALL.len() {
            if WidgetCatalogId::ALL[idx].category() as u8 == self as u8 {
                total += 1;
            }
            idx += 1;
        }
        total
    }
}

/// 基准对齐控件总数（WinUI 3 官方标准控件与变体）。
pub const BASELINE_COUNT: usize = 110;

/// 社区生态对齐控件总数（含 Windows Community Toolkit 与开源社区组件）。
pub const COMMUNITY_COUNT: usize = 72;

/// Unbound 自有独有控件总数。
pub const EXCLUSIVE_COUNT: usize = 54;

/// 具备 WinUI 3 / 社区 8.x 原生真机参考配方覆盖的控件总数（Baseline 70 + Community 20）。
pub const REFERENCE_BACKED_COUNT: usize = 139;

/// 停留在 UWP 7.x 或无原生 WinUI 3 对应包的社区控件总数（`BladeView`、`OrbitView`）。
pub const NO_UPSTREAM_WINUI3_PACKAGE_COUNT: usize = 30;

/// 行级或内部合成原语控件总数（`RichTextLine`）。
pub const INTERNAL_PRIMITIVE_COUNT: usize = 5;

/// 依赖外部进程、硬件流或顶层 OS 窗口宿主的控件总数（ADR-0058）。
pub const HOST_OR_HARDWARE_DEPENDENT_COUNT: usize = 8;

/// Unbound 自有独有控件的 Parity 边界总数（与 `EXCLUSIVE_COUNT` 一致）。
pub const EXCLUSIVE_NATIVE_COUNT: usize = 54;

impl WidgetCatalogId {
    /// 返回该控件所属的功能分类（编译期穷举，禁止通配符）。
    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn category(self) -> ControlCategory {
        match self {
            Self::Button
            | Self::ToggleButton
            | Self::SplitButton
            | Self::ToggleSplitButton
            | Self::DropDownButton
            | Self::HyperlinkButton
            | Self::RepeatButton
            | Self::CheckBox
            | Self::RadioButton
            | Self::ToggleSwitch
            | Self::Slider
            | Self::RangeSelector
            | Self::RatingControl
            | Self::ColorPicker
            | Self::ColorSwatch
            | Self::ComboBox
            | Self::ComboBoxEditable
            | Self::Chip
            | Self::Stepper
            | Self::SwipeControl
            | Self::RadioButtons
            | Self::ColorPickerButton
            | Self::Segmented
            | Self::Eyedropper
            | Self::TokenView
            | Self::CheckBoxWithDescription
            | Self::ShortcutKeyVisual
            | Self::CopyButton => ControlCategory::BasicInput,
            Self::TextBox
            | Self::TextBoxMultiline
            | Self::PasswordBox
            | Self::NumberBox
            | Self::AutoSuggestBox
            | Self::RichEditBox
            | Self::RichTextBlock
            | Self::RichTextLine
            | Self::TagInput
            | Self::PinInput
            | Self::HotkeyInput
            | Self::Cascader
            | Self::Form
            | Self::SchemaForm
            | Self::Descriptions
            | Self::PropertyGrid
            | Self::QueryBuilder
            | Self::Transfer
            | Self::FileDrop
            | Self::TextBlock
            | Self::RichTextBlockOverflow
            | Self::MarkdownTextBlock
            | Self::RichSuggestBox
            | Self::HeaderedTextBlock
            | Self::ExpressionNumberBox => ControlCategory::TextAndForm,
            Self::DatePicker
            | Self::CalendarDatePicker
            | Self::CalendarView
            | Self::DateRangePicker
            | Self::TimePicker
            | Self::AnalogClock => ControlCategory::DateAndTime,
            Self::ListView
            | Self::GridView
            | Self::ListBox
            | Self::ItemsView
            | Self::TreeView
            | Self::TreeTable
            | Self::Table
            | Self::DataGrid
            | Self::GenericDataTable
            | Self::Masonry
            | Self::VirtualMasonry
            | Self::FlipView
            | Self::Chart
            | Self::Timeline
            | Self::OrbitView
            | Self::PipelineView
            | Self::ItemsControl
            | Self::ItemsRepeater
            | Self::SemanticZoom
            | Self::TableViewWasdk
            | Self::ChartWasdk
            | Self::HeaderedItemsControl
            | Self::HeaderedTreeView
            | Self::StaggeredLayout
            | Self::DataTablePanel
            | Self::AdaptiveGridView
            | Self::ExcelColumnFilterTable
            | Self::LiveChartsSuite => ControlCategory::CollectionsAndData,
            Self::Containers
            | Self::StackPanel
            | Self::Wrap
            | Self::Expander
            | Self::SettingsExpander
            | Self::ExpanderGroup
            | Self::SplitView
            | Self::SplitPane
            | Self::MultiSplit
            | Self::Dock
            | Self::BladeView
            | Self::HeaderedContentControl
            | Self::Grid
            | Self::Canvas
            | Self::RelativePanel
            | Self::VariableSizedWrapGrid
            | Self::Viewbox
            | Self::ContentPresenter
            | Self::TwoPaneView
            | Self::UniformGrid
            | Self::ConstrainedBox
            | Self::DockPanel
            | Self::SwitchPresenter
            | Self::PropertySizer
            | Self::ContentSizer
            | Self::WrapLayout
            | Self::LayoutTransformControl
            | Self::CanvasLayout
            | Self::AttachedShadow
            | Self::DropShadowPanel
            | Self::OpacityMaskView
            | Self::DockLayout
            | Self::UniformGridLayout
            | Self::CanvasView
            | Self::FlipSide
            | Self::SettingsCard
            | Self::CornerPreview
            | Self::AspectRatioBox
            | Self::Divider
            | Self::NinePatch
            | Self::EmptyState
            | Self::Watermark
            | Self::AppWindow => ControlCategory::LayoutAndContainers,
            Self::NavigationView
            | Self::TabView
            | Self::Pivot
            | Self::BreadcrumbBar
            | Self::SelectorBar
            | Self::PipsPager
            | Self::AddressBar
            | Self::Frame
            | Self::TitleBar
            | Self::StepBarWizard
            | Self::WizardSteps
            | Self::TransferStage => ControlCategory::Navigation,
            Self::MenuBar
            | Self::MenuFlyout
            | Self::ContextMenu
            | Self::CommandBar
            | Self::CommandBarFlyout
            | Self::AppBarButton
            | Self::AppBarToggleButton
            | Self::AppBarSeparator
            | Self::CommandPalette
            | Self::StatusBar
            | Self::ShortcutBar
            | Self::ShortcutHint
            | Self::ShortcutManager
            | Self::AppBarElementContainer
            | Self::SplitMenuFlyoutItem
            | Self::TabbedCommandBar => ControlCategory::MenusAndToolbars,
            Self::ContentDialog
            | Self::AlertDialog
            | Self::Flyout
            | Self::HoverCard
            | Self::ToolTip
            | Self::TeachingTip
            | Self::Callout
            | Self::Popconfirm
            | Self::Toast
            | Self::Tour
            | Self::NotificationCenter
            | Self::Overlay
            | Self::Popup
            | Self::StackedNotificationsBehavior
            | Self::TransitionHelper
            | Self::Growl
            | Self::SplashScreen => ControlCategory::DialogsAndOverlays,
            Self::ProgressBar
            | Self::ProgressRing
            | Self::LoadingOverlay
            | Self::InfoBar
            | Self::Banner
            | Self::InfoBadge
            | Self::Skeleton
            | Self::RadialGauge
            | Self::PerformanceMonitor
            | Self::TaskHud
            | Self::PersonPicture
            | Self::AvatarGroup
            | Self::Image
            | Self::FontIcon
            | Self::ImageCropper
            | Self::ScrollView
            | Self::RefreshContainer
            | Self::AnnotatedScrollBar
            | Self::SymbolIcon
            | Self::BitmapIcon
            | Self::PathIcon
            | Self::ImageIcon
            | Self::ScrollViewer
            | Self::ScrollPresenter
            | Self::MediaTransportControls
            | Self::MediaPlayerElement
            | Self::AnimatedIcon
            | Self::AnimatedVisualPlayer
            | Self::ParallaxView
            | Self::WebView2
            | Self::CaptureElement
            | Self::MapControl
            | Self::LottieVisualSource
            | Self::RadialGradientBrush
            | Self::CameraPreview
            | Self::RivePlayer
            | Self::MarqueeText
            | Self::ImageEx
            | Self::TileControl
            | Self::Shield => ControlCategory::StatusMediaAndScrolling,
            Self::NodeGraph
            | Self::CanvasToolbar
            | Self::Minimap
            | Self::Gizmo
            | Self::Ruler
            | Self::CurveEditor
            | Self::GradientEditor
            | Self::TimelineTrack
            | Self::CodeBlock
            | Self::CodeEditor
            | Self::TerminalView
            | Self::HexView
            | Self::PixelInspector
            | Self::Viewport2D
            | Self::CustomViewport
            | Self::SwapChainPanel
            | Self::InkCanvas
            | Self::InkPresenter
            | Self::MetadataControl
            | Self::PipelineVisual
            | Self::Magnifier => ControlCategory::CanvasGraphAndDevTools,
        }
    }

    /// 该组件的能力边界声明（编译期穷举，禁止通配符）。
    #[must_use]
    pub const fn capabilities(self) -> WidgetCapabilities {
        match self {
            // 1. 双轴按需叠加滚动条。
            Self::ScrollView => {
                WidgetCapabilities::with_overflow(OverflowStrategy::OverlayScrollbarBoth)
            }

            // 2. 垂直按需叠加滚动条（已统一接入 emit_scrollbar 的目录组件）。
            Self::NavigationView => {
                WidgetCapabilities::with_overflow(OverflowStrategy::OverlayScrollbarVertical)
                    .elidable()
                    .animated_geometry()
            }
            Self::TreeView | Self::Table | Self::GenericDataTable => {
                WidgetCapabilities::with_overflow(OverflowStrategy::OverlayScrollbarVertical)
                    .elidable()
            }
            Self::TextBoxMultiline => {
                WidgetCapabilities::with_overflow(OverflowStrategy::OverlayScrollbarVertical)
            }
            Self::MenuFlyout | Self::ContextMenu => {
                WidgetCapabilities::with_overflow(OverflowStrategy::OverlayScrollbarVertical)
                    .elidable()
                    .flippable()
            }

            // 3. 水平标签条翻页箭头按钮（显式排除底边滚动条）。
            Self::TabView => {
                WidgetCapabilities::with_overflow(OverflowStrategy::TabStripButtons).elidable()
            }

            // 4. 溢出项收敛至弹出式溢出菜单。
            Self::CommandBar | Self::MenuBar | Self::CommandBarFlyout => {
                WidgetCapabilities::with_overflow(OverflowStrategy::MenuOverflowPopup).flippable()
            }

            // 5. 无内置滚动容器，长内容由宿主外层 ScrollView 承载。
            Self::Form
            | Self::SchemaForm
            | Self::Descriptions
            | Self::Containers
            | Self::StackPanel
            | Self::Wrap
            | Self::Masonry
            | Self::VirtualMasonry
            | Self::RichEditBox
            | Self::CodeBlock
            | Self::CodeEditor
            | Self::TerminalView
            | Self::BladeView => {
                WidgetCapabilities::with_overflow(OverflowStrategy::ExternalScrollView)
            }
            Self::ExpanderGroup => {
                WidgetCapabilities::with_overflow(OverflowStrategy::ExternalScrollView)
                    .animated_geometry()
            }
            Self::DataGrid
            | Self::ListView
            | Self::GridView
            | Self::ListBox
            | Self::ItemsView
            | Self::TreeTable
            | Self::PropertyGrid
            | Self::NotificationCenter
            | Self::Timeline => {
                WidgetCapabilities::with_overflow(OverflowStrategy::ExternalScrollView).elidable()
            }

            // 6. 无内部滚动容器：带贴边翻转与几何动画的浮层。
            Self::Toast | Self::TeachingTip | Self::Tour => WidgetCapabilities::NONE
                .elidable()
                .flippable()
                .animated_geometry(),

            // 7. 无内部滚动容器：带贴边翻转与文本截断的弹出层/下拉触发器。
            Self::AutoSuggestBox
            | Self::CalendarDatePicker
            | Self::Callout
            | Self::Cascader
            | Self::ComboBox
            | Self::ComboBoxEditable
            | Self::CommandPalette
            | Self::DateRangePicker
            | Self::DropDownButton
            | Self::Flyout
            | Self::HoverCard
            | Self::Popconfirm
            | Self::SplitButton
            | Self::ToggleSplitButton
            | Self::ToolTip => WidgetCapabilities::NONE.elidable().flippable(),

            // 8. 无内部滚动容器：带贴边翻转的非文本浮层。
            Self::ColorPicker | Self::DatePicker | Self::Overlay | Self::TimePicker => {
                WidgetCapabilities::NONE.flippable()
            }

            // 9. 无内部滚动容器：带几何动画且文本可截断的控件。
            Self::Expander | Self::SettingsExpander | Self::SplitView | Self::SwipeControl => {
                WidgetCapabilities::NONE.elidable().animated_geometry()
            }

            // 10. 无内部滚动容器：带几何动画的交互/指示控件。
            Self::FlipView
            | Self::LoadingOverlay
            | Self::ProgressBar
            | Self::ProgressRing
            | Self::RangeSelector
            | Self::RefreshContainer
            | Self::Skeleton
            | Self::Slider
            | Self::ToggleSwitch => WidgetCapabilities::NONE.animated_geometry(),

            // 11. 无内部滚动容器：文本可截断的标准内联/提示/输入控件。
            Self::AddressBar
            | Self::AlertDialog
            | Self::AppBarButton
            | Self::AppBarToggleButton
            | Self::Banner
            | Self::BreadcrumbBar
            | Self::Button
            | Self::CheckBox
            | Self::Chip
            | Self::ContentDialog
            | Self::HeaderedContentControl
            | Self::SettingsCard
            | Self::HyperlinkButton
            | Self::InfoBar
            | Self::PasswordBox
            | Self::Pivot
            | Self::RadioButton
            | Self::RepeatButton
            | Self::RichTextBlock
            | Self::RichTextLine
            | Self::SelectorBar
            | Self::ShortcutBar
            | Self::ShortcutHint
            | Self::ShortcutManager
            | Self::StatusBar
            | Self::Stepper
            | Self::TagInput
            | Self::PerformanceMonitor
            | Self::TaskHud
            | Self::TextBox
            | Self::ToggleButton
            | Self::Transfer => WidgetCapabilities::NONE.elidable(),

            // 12. 其余固定尺寸、画布/图形/辅助类控件。
            Self::AnnotatedScrollBar
            | Self::AppBarSeparator
            | Self::AspectRatioBox
            | Self::AvatarGroup
            | Self::CalendarView
            | Self::CanvasToolbar
            | Self::Chart
            | Self::ColorSwatch
            | Self::CornerPreview
            | Self::CurveEditor
            | Self::Divider
            | Self::Dock
            | Self::EmptyState
            | Self::FileDrop
            | Self::FontIcon
            | Self::Gizmo
            | Self::GradientEditor
            | Self::HotkeyInput
            | Self::Image
            | Self::ImageCropper
            | Self::InfoBadge
            | Self::Minimap
            | Self::MultiSplit
            | Self::NinePatch
            | Self::NodeGraph
            | Self::NumberBox
            | Self::OrbitView
            | Self::PersonPicture
            | Self::PinInput
            | Self::PipelineView
            | Self::PipsPager
            | Self::QueryBuilder
            | Self::RadialGauge
            | Self::RatingControl
            | Self::Ruler
            | Self::SplitPane
            | Self::TimelineTrack
            | Self::HexView
            | Self::PixelInspector
            | Self::Viewport2D
            | Self::CustomViewport
            | Self::Watermark
            | Self::Grid
            | Self::Canvas
            | Self::RelativePanel
            | Self::VariableSizedWrapGrid
            | Self::Viewbox
            | Self::ContentPresenter
            | Self::TwoPaneView
            | Self::TextBlock
            | Self::RichTextBlockOverflow
            | Self::RadioButtons
            | Self::AppBarElementContainer
            | Self::SymbolIcon
            | Self::BitmapIcon
            | Self::PathIcon
            | Self::ImageIcon
            | Self::SplitMenuFlyoutItem
            | Self::ItemsControl
            | Self::ItemsRepeater
            | Self::SemanticZoom
            | Self::ScrollViewer
            | Self::ScrollPresenter
            | Self::Frame
            | Self::Popup
            | Self::TitleBar
            | Self::MediaTransportControls
            | Self::MediaPlayerElement
            | Self::AnimatedIcon
            | Self::AnimatedVisualPlayer
            | Self::ParallaxView
            | Self::WebView2
            | Self::CaptureElement
            | Self::SwapChainPanel
            | Self::AppWindow
            | Self::MapControl
            | Self::LottieVisualSource
            | Self::InkCanvas
            | Self::InkPresenter
            | Self::TableViewWasdk
            | Self::ChartWasdk
            | Self::MarkdownTextBlock
            | Self::UniformGrid
            | Self::ConstrainedBox
            | Self::DockPanel
            | Self::SwitchPresenter
            | Self::HeaderedItemsControl
            | Self::HeaderedTreeView
            | Self::PropertySizer
            | Self::ContentSizer
            | Self::ColorPickerButton
            | Self::WrapLayout
            | Self::StaggeredLayout
            | Self::Segmented
            | Self::LayoutTransformControl
            | Self::MetadataControl
            | Self::TabbedCommandBar
            | Self::RichSuggestBox
            | Self::DataTablePanel
            | Self::CanvasLayout
            | Self::StackedNotificationsBehavior
            | Self::AttachedShadow
            | Self::PipelineVisual
            | Self::RadialGradientBrush
            | Self::TransitionHelper
            | Self::CameraPreview
            | Self::RivePlayer
            | Self::Eyedropper
            | Self::MarqueeText
            | Self::AdaptiveGridView
            | Self::DropShadowPanel
            | Self::HeaderedTextBlock
            | Self::OpacityMaskView
            | Self::DockLayout
            | Self::UniformGridLayout
            | Self::CanvasView
            | Self::TokenView
            | Self::ImageEx
            | Self::TileControl
            | Self::Growl
            | Self::Shield
            | Self::StepBarWizard
            | Self::CheckBoxWithDescription
            | Self::FlipSide
            | Self::AnalogClock
            | Self::Magnifier
            | Self::ExcelColumnFilterTable
            | Self::SplashScreen
            | Self::ExpressionNumberBox
            | Self::LiveChartsSuite
            | Self::ShortcutKeyVisual
            | Self::CopyButton
            | Self::WizardSteps
            | Self::TransferStage => WidgetCapabilities::NONE,
        }
    }

    /// 迭代所有声明了按需叠加滚动条策略（单轴或双轴）的目录标识。
    pub fn ids_with_overlay_scrollbar() -> impl Iterator<Item = Self> {
        Self::ALL
            .iter()
            .copied()
            .filter(|id| id.capabilities().overflow.uses_overlay_scrollbar())
    }

    /// 该组件在三合一清单中的分类。
    #[must_use]
    pub const fn class(self) -> ControlClass {
        match self {
            // Windows Community Toolkit 及社区生态对齐控件。
            Self::DataGrid
            | Self::Table
            | Self::GenericDataTable
            | Self::SplitPane
            | Self::MultiSplit
            | Self::TagInput
            | Self::Form
            | Self::Descriptions
            | Self::SchemaForm
            | Self::Wrap
            | Self::Masonry
            | Self::VirtualMasonry
            | Self::Skeleton
            | Self::ColorSwatch
            | Self::RangeSelector
            | Self::RadialGauge
            | Self::OrbitView
            | Self::BladeView
            | Self::HeaderedContentControl
            | Self::ImageCropper
            | Self::SettingsCard
            | Self::SettingsExpander
            | Self::MarkdownTextBlock
            | Self::UniformGrid
            | Self::ConstrainedBox
            | Self::DockPanel
            | Self::SwitchPresenter
            | Self::HeaderedItemsControl
            | Self::HeaderedTreeView
            | Self::PropertySizer
            | Self::ContentSizer
            | Self::ColorPickerButton
            | Self::WrapLayout
            | Self::StaggeredLayout
            | Self::Segmented
            | Self::LayoutTransformControl
            | Self::MetadataControl
            | Self::TabbedCommandBar
            | Self::RichSuggestBox
            | Self::DataTablePanel
            | Self::CanvasLayout
            | Self::StackedNotificationsBehavior
            | Self::AttachedShadow
            | Self::PipelineVisual
            | Self::RadialGradientBrush
            | Self::TransitionHelper
            | Self::CameraPreview
            | Self::RivePlayer
            | Self::Eyedropper
            | Self::MarqueeText
            | Self::AdaptiveGridView
            | Self::DropShadowPanel
            | Self::HeaderedTextBlock
            | Self::OpacityMaskView
            | Self::DockLayout
            | Self::UniformGridLayout
            | Self::CanvasView
            | Self::TokenView
            | Self::ImageEx
            | Self::TileControl
            | Self::Growl
            | Self::Shield
            | Self::StepBarWizard
            | Self::CheckBoxWithDescription
            | Self::FlipSide
            | Self::AnalogClock
            | Self::Magnifier
            | Self::ExcelColumnFilterTable
            | Self::SplashScreen
            | Self::ExpressionNumberBox
            | Self::LiveChartsSuite
            | Self::ShortcutKeyVisual => ControlClass::Community,

            // Unbound 自有独有控件。
            Self::NodeGraph
            | Self::CanvasToolbar
            | Self::Minimap
            | Self::Gizmo
            | Self::Ruler
            | Self::CurveEditor
            | Self::GradientEditor
            | Self::TimelineTrack
            | Self::CodeBlock
            | Self::CodeEditor
            | Self::TerminalView
            | Self::CommandPalette
            | Self::Dock
            | Self::StatusBar
            | Self::AddressBar
            | Self::Cascader
            | Self::DateRangePicker
            | Self::HotkeyInput
            | Self::PinInput
            | Self::ShortcutBar
            | Self::ShortcutHint
            | Self::ShortcutManager
            | Self::CornerPreview
            | Self::Stepper
            | Self::Transfer
            | Self::Chart
            | Self::PropertyGrid
            | Self::PipelineView
            | Self::QueryBuilder
            | Self::PerformanceMonitor
            | Self::TaskHud
            | Self::TreeTable
            | Self::Timeline
            | Self::Chip
            | Self::Divider
            | Self::EmptyState
            | Self::FileDrop
            | Self::NotificationCenter
            | Self::Watermark
            | Self::AspectRatioBox
            | Self::NinePatch
            | Self::Overlay
            | Self::AvatarGroup
            | Self::Banner
            | Self::Callout
            | Self::Popconfirm
            | Self::Tour
            | Self::HexView
            | Self::PixelInspector
            | Self::Viewport2D
            | Self::CustomViewport
            | Self::CopyButton
            | Self::WizardSteps
            | Self::TransferStage => ControlClass::Exclusive,

            // 其余全部为 WinUI 3 基准对齐控件。
            Self::ExpanderGroup
            | Self::InfoBar
            | Self::AlertDialog
            | Self::AutoSuggestBox
            | Self::PersonPicture
            | Self::InfoBadge
            | Self::BreadcrumbBar
            | Self::Button
            | Self::CalendarDatePicker
            | Self::FlipView
            | Self::CheckBox
            | Self::Expander
            | Self::ColorPicker
            | Self::ComboBoxEditable
            | Self::Containers
            | Self::ContextMenu
            | Self::CalendarView
            | Self::DatePicker
            | Self::SplitView
            | Self::DropDownButton
            | Self::HoverCard
            | Self::HyperlinkButton
            | Self::FontIcon
            | Self::Image
            | Self::LoadingOverlay
            | Self::MenuFlyout
            | Self::MenuBar
            | Self::ContentDialog
            | Self::NumberBox
            | Self::PipsPager
            | Self::PasswordBox
            | Self::Pivot
            | Self::Flyout
            | Self::ProgressBar
            | Self::RadioButton
            | Self::RatingControl
            | Self::RepeatButton
            | Self::RichTextBlock
            | Self::RichTextLine
            | Self::ScrollView
            | Self::SelectorBar
            | Self::ComboBox
            | Self::NavigationView
            | Self::Slider
            | Self::ProgressRing
            | Self::SplitButton
            | Self::StackPanel
            | Self::ToggleSwitch
            | Self::TabView
            | Self::TextBoxMultiline
            | Self::TextBox
            | Self::TimePicker
            | Self::Toast
            | Self::ToggleButton
            | Self::ToggleSplitButton
            | Self::CommandBar
            | Self::ToolTip
            | Self::TreeView
            | Self::ListView
            | Self::RichEditBox
            | Self::GridView
            | Self::ListBox
            | Self::CommandBarFlyout
            | Self::AppBarButton
            | Self::AppBarToggleButton
            | Self::AppBarSeparator
            | Self::SwipeControl
            | Self::RefreshContainer
            | Self::TeachingTip
            | Self::AnnotatedScrollBar
            | Self::ItemsView
            | Self::Grid
            | Self::Canvas
            | Self::RelativePanel
            | Self::VariableSizedWrapGrid
            | Self::Viewbox
            | Self::ContentPresenter
            | Self::TwoPaneView
            | Self::TextBlock
            | Self::RichTextBlockOverflow
            | Self::RadioButtons
            | Self::AppBarElementContainer
            | Self::SymbolIcon
            | Self::BitmapIcon
            | Self::PathIcon
            | Self::ImageIcon
            | Self::SplitMenuFlyoutItem
            | Self::ItemsControl
            | Self::ItemsRepeater
            | Self::SemanticZoom
            | Self::ScrollViewer
            | Self::ScrollPresenter
            | Self::Frame
            | Self::Popup
            | Self::TitleBar
            | Self::MediaTransportControls
            | Self::MediaPlayerElement
            | Self::AnimatedIcon
            | Self::AnimatedVisualPlayer
            | Self::ParallaxView
            | Self::WebView2
            | Self::CaptureElement
            | Self::SwapChainPanel
            | Self::AppWindow
            | Self::MapControl
            | Self::LottieVisualSource
            | Self::InkCanvas
            | Self::InkPresenter
            | Self::TableViewWasdk
            | Self::ChartWasdk => ControlClass::Baseline,
        }
    }

    /// 该组件在 WinUI 3 生态中的具体出处项目（编译期穷举）。
    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn origin(self) -> ControlOrigin {
        match self {
            Self::Growl
            | Self::Shield
            | Self::StepBarWizard
            | Self::CheckBoxWithDescription
            | Self::FlipSide
            | Self::AnalogClock
            | Self::Magnifier => ControlOrigin::DevWinUI,
            Self::ExcelColumnFilterTable => ControlOrigin::WinUITableView,
            Self::SplashScreen | Self::ExpressionNumberBox => ControlOrigin::WinUIEx,
            Self::LiveChartsSuite => ControlOrigin::LiveCharts2,
            Self::ShortcutKeyVisual => ControlOrigin::PowerToys,
            _ => match self.class() {
                ControlClass::Baseline => ControlOrigin::WinUi3Official,
                ControlClass::Community => ControlOrigin::WindowsCommunityToolkit,
                ControlClass::Exclusive => ControlOrigin::UnboundNative,
            },
        }
    }

    /// 该目录组件的实现状态（`WidgetCatalogId` 仅收录已实现控件）。
    #[must_use]
    pub const fn status(self) -> ControlStatus {
        ControlStatus::Implemented
    }

    /// 该组件在真机像素对照中的覆盖边界（编译期穷举，禁止通配符）。
    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn parity_coverage(self) -> ParityCoverage {
        match self {
            // 1. 行级或内部合成原语（由上层完整控件承担真机对照）。
            Self::RichTextLine
            | Self::LottieVisualSource
            | Self::PipelineVisual
            | Self::RadialGradientBrush
            | Self::TransitionHelper => ParityCoverage::InternalPrimitive,

            // 2. 停留在 UWP 7.x、无原生 WinUI 3 对应包的社区控件。
            Self::BladeView
            | Self::OrbitView
            | Self::SplitMenuFlyoutItem
            | Self::InkCanvas
            | Self::InkPresenter
            | Self::TableViewWasdk
            | Self::ChartWasdk
            | Self::Eyedropper
            | Self::MarqueeText
            | Self::AdaptiveGridView
            | Self::DropShadowPanel
            | Self::HeaderedTextBlock
            | Self::OpacityMaskView
            | Self::DockLayout
            | Self::UniformGridLayout
            | Self::CanvasView
            | Self::TokenView
            | Self::ImageEx
            | Self::TileControl
            | Self::Growl
            | Self::Shield
            | Self::StepBarWizard
            | Self::CheckBoxWithDescription
            | Self::FlipSide
            | Self::AnalogClock
            | Self::Magnifier
            | Self::ExcelColumnFilterTable
            | Self::ExpressionNumberBox
            | Self::LiveChartsSuite
            | Self::ShortcutKeyVisual => ParityCoverage::NoUpstreamWinUi3Package,
            Self::WebView2
            | Self::CaptureElement
            | Self::SwapChainPanel
            | Self::AppWindow
            | Self::MapControl
            | Self::CameraPreview
            | Self::RivePlayer
            | Self::SplashScreen => ParityCoverage::HostOrHardwareDependent,

            // 3. Unbound 自有独有控件（45 项）。
            Self::NodeGraph
            | Self::CanvasToolbar
            | Self::Minimap
            | Self::Gizmo
            | Self::Ruler
            | Self::CurveEditor
            | Self::GradientEditor
            | Self::TimelineTrack
            | Self::CodeBlock
            | Self::CodeEditor
            | Self::TerminalView
            | Self::CommandPalette
            | Self::Dock
            | Self::StatusBar
            | Self::AddressBar
            | Self::Cascader
            | Self::DateRangePicker
            | Self::HotkeyInput
            | Self::PinInput
            | Self::ShortcutBar
            | Self::ShortcutHint
            | Self::ShortcutManager
            | Self::CornerPreview
            | Self::Stepper
            | Self::Transfer
            | Self::Chart
            | Self::PropertyGrid
            | Self::PipelineView
            | Self::QueryBuilder
            | Self::PerformanceMonitor
            | Self::TaskHud
            | Self::TreeTable
            | Self::Timeline
            | Self::Chip
            | Self::Divider
            | Self::EmptyState
            | Self::FileDrop
            | Self::NotificationCenter
            | Self::Watermark
            | Self::AspectRatioBox
            | Self::NinePatch
            | Self::Overlay
            | Self::AvatarGroup
            | Self::Banner
            | Self::Callout
            | Self::Popconfirm
            | Self::Tour
            | Self::HexView
            | Self::PixelInspector
            | Self::Viewport2D
            | Self::CustomViewport
            | Self::CopyButton
            | Self::WizardSteps
            | Self::TransferStage => ParityCoverage::ExclusiveNative,

            // 4. 具备真实 WinUI 3 官方或社区 8.x NuGet 真机参考配方的控件（Baseline 70 + Community 20）。
            Self::ExpanderGroup
            | Self::InfoBar
            | Self::AlertDialog
            | Self::AutoSuggestBox
            | Self::PersonPicture
            | Self::InfoBadge
            | Self::BreadcrumbBar
            | Self::Button
            | Self::CalendarDatePicker
            | Self::FlipView
            | Self::CheckBox
            | Self::Expander
            | Self::ColorPicker
            | Self::ComboBoxEditable
            | Self::Containers
            | Self::ContextMenu
            | Self::CalendarView
            | Self::DatePicker
            | Self::SplitView
            | Self::DropDownButton
            | Self::HoverCard
            | Self::HyperlinkButton
            | Self::FontIcon
            | Self::Image
            | Self::LoadingOverlay
            | Self::MenuFlyout
            | Self::MenuBar
            | Self::ContentDialog
            | Self::NumberBox
            | Self::PipsPager
            | Self::PasswordBox
            | Self::Pivot
            | Self::Flyout
            | Self::ProgressBar
            | Self::RadioButton
            | Self::RatingControl
            | Self::RepeatButton
            | Self::RichTextBlock
            | Self::ScrollView
            | Self::SelectorBar
            | Self::ComboBox
            | Self::NavigationView
            | Self::Slider
            | Self::ProgressRing
            | Self::SplitButton
            | Self::StackPanel
            | Self::ToggleSwitch
            | Self::TabView
            | Self::TextBoxMultiline
            | Self::TextBox
            | Self::TimePicker
            | Self::Toast
            | Self::ToggleButton
            | Self::ToggleSplitButton
            | Self::CommandBar
            | Self::ToolTip
            | Self::TreeView
            | Self::ListView
            | Self::RichEditBox
            | Self::GridView
            | Self::ListBox
            | Self::CommandBarFlyout
            | Self::AppBarButton
            | Self::AppBarToggleButton
            | Self::AppBarSeparator
            | Self::SwipeControl
            | Self::RefreshContainer
            | Self::TeachingTip
            | Self::AnnotatedScrollBar
            | Self::ItemsView
            | Self::DataGrid
            | Self::Table
            | Self::GenericDataTable
            | Self::SplitPane
            | Self::MultiSplit
            | Self::TagInput
            | Self::Form
            | Self::Descriptions
            | Self::SchemaForm
            | Self::Wrap
            | Self::Masonry
            | Self::VirtualMasonry
            | Self::Skeleton
            | Self::ColorSwatch
            | Self::RangeSelector
            | Self::RadialGauge
            | Self::HeaderedContentControl
            | Self::ImageCropper
            | Self::SettingsCard
            | Self::SettingsExpander
            | Self::Grid
            | Self::Canvas
            | Self::RelativePanel
            | Self::VariableSizedWrapGrid
            | Self::Viewbox
            | Self::ContentPresenter
            | Self::TwoPaneView
            | Self::TextBlock
            | Self::RichTextBlockOverflow
            | Self::RadioButtons
            | Self::AppBarElementContainer
            | Self::SymbolIcon
            | Self::BitmapIcon
            | Self::PathIcon
            | Self::ImageIcon
            | Self::ItemsControl
            | Self::ItemsRepeater
            | Self::SemanticZoom
            | Self::ScrollViewer
            | Self::ScrollPresenter
            | Self::Frame
            | Self::Popup
            | Self::TitleBar
            | Self::MediaTransportControls
            | Self::MediaPlayerElement
            | Self::AnimatedIcon
            | Self::AnimatedVisualPlayer
            | Self::ParallaxView
            | Self::MarkdownTextBlock
            | Self::UniformGrid
            | Self::ConstrainedBox
            | Self::DockPanel
            | Self::SwitchPresenter
            | Self::HeaderedItemsControl
            | Self::HeaderedTreeView
            | Self::PropertySizer
            | Self::ContentSizer
            | Self::ColorPickerButton
            | Self::WrapLayout
            | Self::StaggeredLayout
            | Self::Segmented
            | Self::LayoutTransformControl
            | Self::MetadataControl
            | Self::TabbedCommandBar
            | Self::RichSuggestBox
            | Self::DataTablePanel
            | Self::CanvasLayout
            | Self::StackedNotificationsBehavior
            | Self::AttachedShadow => ParityCoverage::ReferenceBacked,
        }
    }

    /// 该组件对应的 WinUI 3 官方规范名（自有独有控件返回自身显示名）。
    #[must_use]
    pub const fn winui3_name(self) -> &'static str {
        match self {
            Self::ExpanderGroup | Self::Expander => "Expander",
            Self::InfoBar => "InfoBar",
            Self::AlertDialog | Self::ContentDialog => "ContentDialog",
            Self::AutoSuggestBox => "AutoSuggestBox",
            Self::PersonPicture => "PersonPicture",
            Self::InfoBadge => "InfoBadge",
            Self::BreadcrumbBar => "BreadcrumbBar",
            Self::Button => "Button",
            Self::CalendarDatePicker => "CalendarDatePicker",
            Self::FlipView => "FlipView",
            Self::CheckBox => "CheckBox",
            Self::ColorPicker => "ColorPicker",
            Self::ComboBoxEditable | Self::ComboBox => "ComboBox",
            Self::Containers => "Border",
            Self::ContextMenu | Self::MenuFlyout => "MenuFlyout",
            Self::CalendarView => "CalendarView",
            Self::DatePicker => "DatePicker",
            Self::SplitView => "SplitView",
            Self::DropDownButton => "DropDownButton",
            Self::HoverCard | Self::Flyout => "Flyout",
            Self::HyperlinkButton => "HyperlinkButton",
            Self::FontIcon => "FontIcon",
            Self::Image => "Image",
            Self::LoadingOverlay | Self::ProgressRing => "ProgressRing",
            Self::MenuBar => "MenuBar",
            Self::NavigationView => "NavigationView",
            Self::NumberBox => "NumberBox",
            Self::PipsPager => "PipsPager",
            Self::PasswordBox => "PasswordBox",
            Self::Pivot => "Pivot",
            Self::ProgressBar => "ProgressBar",
            Self::RadioButton => "RadioButton",
            Self::RatingControl => "RatingControl",
            Self::RepeatButton => "RepeatButton",
            Self::RichTextBlock => "RichTextBlock",
            Self::RichTextLine => "RichTextLine",
            Self::ScrollView => "ScrollView",
            Self::SelectorBar => "SelectorBar",
            Self::Slider => "Slider",
            Self::SplitButton => "SplitButton",
            Self::StackPanel => "StackPanel",
            Self::ToggleSwitch => "ToggleSwitch",
            Self::TabView => "TabView",
            Self::TextBoxMultiline | Self::TextBox => "TextBox",
            Self::TimePicker => "TimePicker",
            Self::Toast => "TeachingTip",
            Self::ToggleButton => "ToggleButton",
            Self::ToggleSplitButton => "ToggleSplitButton",
            Self::CommandBar => "CommandBar",
            Self::ToolTip => "ToolTip",
            Self::TreeView => "TreeView",
            Self::ListView => "ListView",

            // Community Toolkit 规范名。
            Self::DataGrid | Self::GenericDataTable => "DataGrid",
            Self::Table => "TableView",
            Self::SplitPane | Self::MultiSplit => "GridSplitter",
            Self::TagInput => "TokenizingTextBox",
            Self::Form | Self::SchemaForm => "SettingsCard",
            Self::Descriptions => "SettingsExpander",
            Self::Wrap => "WrapPanel",
            Self::Masonry | Self::VirtualMasonry => "StaggeredPanel",
            Self::Skeleton => "Shimmer",
            Self::ColorSwatch => "ColorPalette",

            // 自有独有控件没有 WinUI 3 对应物，显示名保持自身标识。
            Self::AddressBar => "AddressBar",
            Self::AspectRatioBox => "AspectRatioBox",
            Self::AvatarGroup => "AvatarGroup",
            Self::Banner => "Banner",
            Self::Callout => "Callout",
            Self::CanvasToolbar => "CanvasToolbar",
            Self::Cascader => "Cascader",
            Self::Chart => "Chart",
            Self::Chip => "Chip",
            Self::CodeBlock => "CodeBlock",
            Self::CodeEditor => "CodeEditor",
            Self::CommandPalette => "CommandPalette",
            Self::CurveEditor => "CurveEditor",
            Self::DateRangePicker => "DateRangePicker",
            Self::Divider => "Divider",
            Self::Dock => "Dock",
            Self::EmptyState => "EmptyState",
            Self::FileDrop => "FileDrop",
            Self::Gizmo => "Gizmo",
            Self::GradientEditor => "GradientEditor",
            Self::HotkeyInput => "HotkeyInput",
            Self::Minimap => "Minimap",
            Self::NinePatch => "NinePatch",
            Self::NodeGraph => "NodeGraph",
            Self::NotificationCenter => "NotificationCenter",
            Self::Overlay => "Overlay",
            Self::PinInput => "PinInput",
            Self::PipelineView => "PipelineView",
            Self::Popconfirm => "Popconfirm",
            Self::PropertyGrid => "PropertyGrid",
            Self::QueryBuilder => "QueryBuilder",
            Self::Ruler => "Ruler",
            Self::ShortcutBar => "ShortcutBar",
            Self::ShortcutHint => "ShortcutHint",
            Self::CornerPreview => "CornerPreview",
            Self::CopyButton => "CopyButton",
            Self::WizardSteps => "WizardSteps",
            Self::TransferStage => "TransferStage",
            Self::ShortcutManager => "ShortcutManager",
            Self::StatusBar => "StatusBar",
            Self::Stepper => "Stepper",
            Self::PerformanceMonitor => "PerformanceMonitor",
            Self::TaskHud => "TaskHud",
            Self::TerminalView => "TerminalView",
            Self::Timeline => "Timeline",
            Self::TimelineTrack => "TimelineTrack",
            Self::Tour => "Tour",
            Self::Transfer => "Transfer",
            Self::TreeTable => "TreeTable",
            Self::HexView => "HexView",
            Self::PixelInspector => "PixelInspector",
            Self::Viewport2D => "Viewport2D",
            Self::CustomViewport => "CustomViewport",
            Self::Watermark => "Watermark",

            // P1：后续补齐的 WinUI 3 官方控件。
            Self::RichEditBox => "RichEditBox",
            Self::GridView => "GridView",
            Self::ListBox => "ListBox",
            Self::CommandBarFlyout => "CommandBarFlyout",
            Self::AppBarButton => "AppBarButton",
            Self::AppBarToggleButton => "AppBarToggleButton",
            Self::AppBarSeparator => "AppBarSeparator",
            Self::SwipeControl => "SwipeControl",
            Self::RefreshContainer => "RefreshContainer",
            Self::TeachingTip => "TeachingTip",
            Self::AnnotatedScrollBar => "AnnotatedScrollBar",
            Self::ItemsView => "ItemsView",

            // P2：Community Toolkit 选补控件。
            Self::RangeSelector => "RangeSelector",
            Self::RadialGauge => "RadialGauge",
            Self::OrbitView => "OrbitView",
            Self::BladeView => "BladeView",
            Self::HeaderedContentControl => "HeaderedContentControl",
            Self::SettingsCard => "SettingsCard",
            Self::SettingsExpander => "SettingsExpander",
            Self::ImageCropper => "ImageCropper",
            Self::Grid => "Grid",
            Self::Canvas => "Canvas",
            Self::RelativePanel => "RelativePanel",
            Self::VariableSizedWrapGrid => "VariableSizedWrapGrid",
            Self::Viewbox => "Viewbox",
            Self::ContentPresenter => "ContentPresenter",
            Self::TwoPaneView => "TwoPaneView",
            Self::TextBlock => "TextBlock",
            Self::RichTextBlockOverflow => "RichTextBlockOverflow",
            Self::RadioButtons => "RadioButtons",
            Self::AppBarElementContainer => "AppBarElementContainer",
            Self::SymbolIcon => "SymbolIcon",
            Self::BitmapIcon => "BitmapIcon",
            Self::PathIcon => "PathIcon",
            Self::ImageIcon => "ImageIcon",
            Self::SplitMenuFlyoutItem => "SplitMenuFlyoutItem",
            Self::ItemsControl => "ItemsControl",
            Self::ItemsRepeater => "ItemsRepeater",
            Self::SemanticZoom => "SemanticZoom",
            Self::ScrollViewer => "ScrollViewer",
            Self::ScrollPresenter => "ScrollPresenter",
            Self::Frame => "Frame",
            Self::Popup => "Popup",
            Self::TitleBar => "TitleBar",
            Self::MediaTransportControls => "MediaTransportControls",
            Self::MediaPlayerElement => "MediaPlayerElement",
            Self::AnimatedIcon => "AnimatedIcon",
            Self::AnimatedVisualPlayer => "AnimatedVisualPlayer",
            Self::ParallaxView => "ParallaxView",
            Self::WebView2 => "WebView2",
            Self::CaptureElement => "CaptureElement",
            Self::SwapChainPanel => "SwapChainPanel",
            Self::AppWindow => "AppWindow",
            Self::MapControl => "MapControl",
            Self::LottieVisualSource => "LottieVisualSource",
            Self::InkCanvas => "InkCanvas",
            Self::InkPresenter => "InkPresenter",
            Self::TableViewWasdk => "TableView (WASDK Experimental)",
            Self::ChartWasdk => "Chart (WASDK Experimental)",
            Self::MarkdownTextBlock => "MarkdownTextBlock",
            Self::UniformGrid => "UniformGrid",
            Self::ConstrainedBox => "ConstrainedBox",
            Self::DockPanel => "DockPanel",
            Self::SwitchPresenter => "SwitchPresenter",
            Self::HeaderedItemsControl => "HeaderedItemsControl",
            Self::HeaderedTreeView => "HeaderedTreeView",
            Self::PropertySizer => "PropertySizer",
            Self::ContentSizer => "ContentSizer",
            Self::ColorPickerButton => "ColorPickerButton",
            Self::WrapLayout => "WrapLayout",
            Self::StaggeredLayout => "StaggeredLayout",
            Self::Segmented => "Segmented",
            Self::LayoutTransformControl => "LayoutTransformControl",
            Self::MetadataControl => "MetadataControl",
            Self::TabbedCommandBar => "TabbedCommandBar",
            Self::RichSuggestBox => "RichSuggestBox",
            Self::DataTablePanel => "DataTable",
            Self::CanvasLayout => "CanvasLayout",
            Self::StackedNotificationsBehavior => "StackedNotificationsBehavior",
            Self::AttachedShadow => "Shadow",
            Self::PipelineVisual => "PipelineVisual",
            Self::RadialGradientBrush => "RadialGradientBrush",
            Self::TransitionHelper => "TransitionHelper",
            Self::CameraPreview => "CameraPreview",
            Self::RivePlayer => "RivePlayer",
            Self::Eyedropper => "Eyedropper",
            Self::MarqueeText => "MarqueeText",
            Self::AdaptiveGridView => "AdaptiveGridView",
            Self::DropShadowPanel => "DropShadowPanel",
            Self::HeaderedTextBlock => "HeaderedTextBlock",
            Self::OpacityMaskView => "OpacityMaskView",
            Self::DockLayout => "DockLayout",
            Self::UniformGridLayout => "UniformGridLayout",
            Self::CanvasView => "CanvasView",
            Self::TokenView => "TokenView",
            Self::ImageEx => "ImageEx",
            Self::TileControl => "TileControl",
            Self::Growl => "Growl",
            Self::Shield => "Shield",
            Self::StepBarWizard => "StepBar / MorphingWizard",
            Self::CheckBoxWithDescription => "CheckBoxWithDescription",
            Self::FlipSide => "FlipSide",
            Self::AnalogClock => "AnalogClock",
            Self::Magnifier => "Magnifier",
            Self::ExcelColumnFilterTable => "ExcelColumnFilterTable",
            Self::SplashScreen => "SplashScreen",
            Self::ExpressionNumberBox => "ExpressionNumberBox",
            Self::LiveChartsSuite => "Cartesian / Polar / Pie Chart Suite",
            Self::ShortcutKeyVisual => "ShortcutControl / KeyVisual",
        }
    }

    /// 按 WinUI 3 官方规范名（或自有控件显示名）反查目录标识。
    ///
    /// 同一规范名对应多个变体时返回一对一差分使用的主变体：
    /// `Expander → Expander`、`ContentDialog → ContentDialog`、`MenuFlyout → MenuFlyout`、
    /// `ComboBox → ComboBox`、`NavigationView → NavigationView`、`Flyout → Flyout`、
    /// `ProgressRing → ProgressRing`、`TextBox → TextBox`、`StackPanel → StackPanel`。
    #[must_use]
    pub fn from_winui3_name(name: &str) -> Option<Self> {
        let mut found = None;
        for &id in Self::ALL {
            if id.winui3_name().eq_ignore_ascii_case(name) {
                if id.is_primary_canonical() {
                    return Some(id);
                }
                if found.is_none() {
                    found = Some(id);
                }
            }
        }
        found
    }

    /// 该变体是否是同名规范名的主变体（一对一差分的默认落点）。
    #[must_use]
    pub const fn is_primary_canonical(self) -> bool {
        matches!(
            self,
            Self::Expander
                | Self::ContentDialog
                | Self::MenuFlyout
                | Self::ComboBox
                | Self::NavigationView
                | Self::Flyout
                | Self::ProgressRing
                | Self::TextBox
                | Self::StackPanel
                | Self::DataGrid
                | Self::SplitPane
                | Self::Form
                | Self::Masonry
                | Self::TeachingTip
                | Self::SettingsCard
                | Self::SettingsExpander
        )
    }

    /// 是否属于 WinUI 3 基准对齐控件。
    #[must_use]
    pub const fn is_baseline_aligned(self) -> bool {
        matches!(self.class(), ControlClass::Baseline)
    }

    /// 是否属于 Unbound 自有独有控件。
    #[must_use]
    pub const fn is_exclusive(self) -> bool {
        matches!(self.class(), ControlClass::Exclusive)
    }

    /// 按工程对齐层级筛选目录标识。
    pub fn ids_in_class(class: ControlClass) -> impl Iterator<Item = Self> {
        Self::ALL
            .iter()
            .copied()
            .filter(move |id| id.class() == class)
    }

    /// 按具体出处项目筛选目录标识。
    pub fn ids_in_origin(origin: ControlOrigin) -> impl Iterator<Item = Self> {
        Self::ALL
            .iter()
            .copied()
            .filter(move |id| id.origin() == origin)
    }

    /// 按真机像素对照覆盖边界筛选目录标识。
    pub fn ids_with_parity_coverage(coverage: ParityCoverage) -> impl Iterator<Item = Self> {
        Self::ALL
            .iter()
            .copied()
            .filter(move |id| id.parity_coverage() == coverage)
    }
}

/// 生态规划扩充梯队（ADR-0048）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum RoadmapTier {
    /// T1：WinUI 3 / Windows App SDK 官方未覆盖或待补齐控件。
    T1,
    /// T2：Windows Community Toolkit 8.x & Labs 高频扩展控件。
    T2,
    /// T3：主流开源社区项目标杆控件。
    T3,
    /// T4：商业企业套件参考池（按业务需求评估）。
    T4,
}

impl RoadmapTier {
    /// 梯队的稳定短标识。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::T1 => "t1",
            Self::T2 => "t2",
            Self::T3 => "t3",
            Self::T4 => "t4",
        }
    }

    /// 梯队的简短英文显示标签。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::T1 => "T1",
            Self::T2 => "T2",
            Self::T3 => "T3",
            Self::T4 => "T4",
        }
    }

    /// 梯队的英文说明。
    #[must_use]
    pub const fn summary(self) -> &'static str {
        match self {
            Self::T1 => "Microsoft WinUI 3 / Windows App SDK Official Extensions",
            Self::T2 => "Windows Community Toolkit 8.x & Labs",
            Self::T3 => "Community Open-Source Ecosystem Benchmarks",
            Self::T4 => "Enterprise Suite Reference Pool",
        }
    }
}

/// 独立于 `WidgetCatalogId` 的单条未实现生态规划控件元数据（ADR-0048）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ControlRoadmapEntry {
    /// 稳定短标识（用于路由与测试索引）。
    pub id: &'static str,
    /// 官方或原项目规范名称。
    pub canonical_name: &'static str,
    /// 具体出处项目。
    pub origin: ControlOrigin,
    /// 所属 10 大功能分类。
    pub category: ControlCategory,
    /// 扩充梯队（T1 / T2 / T3 / T4）。
    pub tier: RoadmapTier,
    /// 一句话英文用途简述。
    pub summary: &'static str,
}

impl ControlRoadmapEntry {
    /// 该规划条目对应的工程对齐层级。
    #[must_use]
    pub const fn class(&self) -> ControlClass {
        self.origin.default_class()
    }

    /// 该规划条目的实现状态（固定为 `ControlStatus::Planned`）。
    #[must_use]
    pub const fn status(&self) -> ControlStatus {
        ControlStatus::Planned
    }
}

/// 生态规划路线表静态注册表（ADR-0048）。
///
/// 仅登记尚未落地为 `WidgetCatalogId` 的生态规划控件，不参与 `Stable Shape`
/// 探针与真实发射器覆盖率门禁。
pub struct ControlRoadmap;

impl ControlRoadmap {
    /// T1 梯队规划数量（WinUI 3 官方 40 项）。
    pub const T1_COUNT: usize = 0;
    /// T2 梯队规划数量（Windows Community Toolkit 38 项）。
    pub const T2_COUNT: usize = 0;
    /// T3 梯队规划数量（开源社区标杆 12 项）。
    pub const T3_COUNT: usize = 0;

    /// 全量 90 项生态规划条目（T1 40 + T2 38 + T3 12）。
    pub const ALL: &'static [ControlRoadmapEntry] = &[];

    /// 规划条目总数（当前为 90 项）。
    pub const COUNT: usize = Self::ALL.len();

    /// 返回全部规划条目切片。
    #[must_use]
    pub const fn entries() -> &'static [ControlRoadmapEntry] {
        Self::ALL
    }

    /// 按稳定标识查找规划条目。
    #[must_use]
    pub fn find_by_id(id: &str) -> Option<&'static ControlRoadmapEntry> {
        Self::ALL.iter().find(|entry| entry.id == id)
    }

    /// 按扩充梯队筛选规划条目。
    pub fn by_tier(tier: RoadmapTier) -> impl Iterator<Item = &'static ControlRoadmapEntry> {
        Self::ALL.iter().filter(move |entry| entry.tier == tier)
    }

    /// 按具体出处项目筛选规划条目。
    pub fn by_origin(origin: ControlOrigin) -> impl Iterator<Item = &'static ControlRoadmapEntry> {
        Self::ALL.iter().filter(move |entry| entry.origin == origin)
    }

    /// 按功能分类筛选规划条目。
    pub fn by_category(
        category: ControlCategory,
    ) -> impl Iterator<Item = &'static ControlRoadmapEntry> {
        Self::ALL
            .iter()
            .filter(move |entry| entry.category == category)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_variant_has_a_stable_display_name() {
        for &id in WidgetCatalogId::ALL {
            assert!(
                !id.winui3_name().is_empty(),
                "{} must expose a canonical name",
                id.module_name()
            );
        }
    }

    #[test]
    fn the_three_way_inventory_totals_match_the_spec() {
        let baseline = WidgetCatalogId::ids_in_class(ControlClass::Baseline).count();
        let community = WidgetCatalogId::ids_in_class(ControlClass::Community).count();
        let exclusive = WidgetCatalogId::ids_in_class(ControlClass::Exclusive).count();
        assert_eq!(baseline, BASELINE_COUNT);
        assert_eq!(community, COMMUNITY_COUNT);
        assert_eq!(exclusive, EXCLUSIVE_COUNT);
        assert_eq!(baseline + community + exclusive, WidgetCatalogId::COUNT);
    }

    #[test]
    fn settings_card_and_expander_belong_to_community_toolkit() {
        for id in [
            WidgetCatalogId::SettingsCard,
            WidgetCatalogId::SettingsExpander,
        ] {
            assert_eq!(id.class(), ControlClass::Community);
            assert_eq!(id.origin(), ControlOrigin::WindowsCommunityToolkit);
            assert!(id.class().participates_in_parity());
        }
    }

    #[test]
    fn orthogonal_provenance_metadata_partitions_all_catalog_variants() {
        let winui = WidgetCatalogId::ids_in_origin(ControlOrigin::WinUi3Official).count();
        let community: usize = ControlOrigin::ALL
            .iter()
            .copied()
            .filter(|origin| origin.default_class() == ControlClass::Community)
            .map(|origin| WidgetCatalogId::ids_in_origin(origin).count())
            .sum();
        let unbound = WidgetCatalogId::ids_in_origin(ControlOrigin::UnboundNative).count();
        assert_eq!(winui, BASELINE_COUNT);
        assert_eq!(community, COMMUNITY_COUNT);
        assert_eq!(unbound, EXCLUSIVE_COUNT);
        assert_eq!(winui + community + unbound, WidgetCatalogId::COUNT);

        for &id in WidgetCatalogId::ALL {
            assert_eq!(id.status(), ControlStatus::Implemented);
            assert_eq!(id.origin().default_class(), id.class());
            assert!(!id.origin().label().is_empty());
            assert!(!id.origin().badge_label().is_empty());
            assert!(!id.origin().reference_url().is_empty());
        }
        assert!(ControlClass::Baseline.participates_in_parity());
        assert!(ControlClass::Community.participates_in_parity());
        assert!(!ControlClass::Exclusive.participates_in_parity());
    }

    #[test]
    fn canonical_names_resolve_back_to_a_catalog_id() {
        for &id in WidgetCatalogId::ALL {
            let resolved = WidgetCatalogId::from_winui3_name(id.winui3_name())
                .expect("every canonical name must resolve");
            assert_eq!(resolved.winui3_name(), id.winui3_name());
        }
    }

    #[test]
    fn renamed_controls_use_the_official_winui3_spelling() {
        assert_eq!(WidgetCatalogId::ToggleSwitch.winui3_name(), "ToggleSwitch");
        assert_eq!(WidgetCatalogId::CheckBox.winui3_name(), "CheckBox");
        assert_eq!(WidgetCatalogId::ComboBox.winui3_name(), "ComboBox");
        assert_eq!(WidgetCatalogId::TextBox.winui3_name(), "TextBox");
        assert_eq!(
            WidgetCatalogId::from_winui3_name("ToggleSwitch"),
            Some(WidgetCatalogId::ToggleSwitch)
        );
        assert_eq!(
            WidgetCatalogId::from_winui3_name("combobox"),
            Some(WidgetCatalogId::ComboBox)
        );
    }

    #[test]
    fn exclusive_controls_never_enter_one_to_one_parity() {
        for id in WidgetCatalogId::ids_in_class(ControlClass::Exclusive) {
            assert!(!id.class().participates_in_parity());
        }
    }

    #[test]
    fn capability_matrix_covers_all_134_variants_and_adr_0031_contracts() {
        assert_eq!(WidgetCatalogId::COUNT, 236);

        assert_eq!(
            WidgetCatalogId::ScrollView.capabilities().overflow,
            OverflowStrategy::OverlayScrollbarBoth
        );
        for id in [
            WidgetCatalogId::NavigationView,
            WidgetCatalogId::TreeView,
            WidgetCatalogId::Table,
            WidgetCatalogId::GenericDataTable,
            WidgetCatalogId::TextBoxMultiline,
            WidgetCatalogId::MenuFlyout,
            WidgetCatalogId::ContextMenu,
        ] {
            assert_eq!(
                id.capabilities().overflow,
                OverflowStrategy::OverlayScrollbarVertical,
                "{id:?} must declare OverlayScrollbarVertical"
            );
        }

        assert_eq!(
            WidgetCatalogId::TabView.capabilities().overflow,
            OverflowStrategy::TabStripButtons
        );
        assert!(
            !WidgetCatalogId::TabView
                .capabilities()
                .overflow
                .uses_overlay_scrollbar()
        );
        assert_eq!(
            WidgetCatalogId::Form.capabilities().overflow,
            OverflowStrategy::ExternalScrollView
        );
        assert_eq!(
            WidgetCatalogId::SchemaForm.capabilities().overflow,
            OverflowStrategy::ExternalScrollView
        );
        assert_eq!(
            WidgetCatalogId::CommandBar.capabilities().overflow,
            OverflowStrategy::MenuOverflowPopup
        );
        assert!(
            WidgetCatalogId::NavigationView
                .capabilities()
                .animates_geometry
        );

        let overlay_ids: Vec<WidgetCatalogId> =
            WidgetCatalogId::ids_with_overlay_scrollbar().collect();
        assert_eq!(overlay_ids.len(), 8);
    }

    #[test]
    fn control_categories_partition_all_134_variants() {
        assert_eq!(ControlCategory::ALL.len(), 10);
        let mut sum = 0usize;
        for (idx, cat) in ControlCategory::ALL.iter().copied().enumerate() {
            assert_eq!(cat.index(), idx);
            assert_eq!(ControlCategory::from_index(idx), Some(cat));
            let count = cat.count();
            assert!(count > 0, "{cat:?} must not be empty");
            assert_eq!(cat.controls().count(), count);
            assert!(!cat.label().is_empty());
            assert!(!cat.summary().is_empty());
            sum += count;
        }
        assert_eq!(sum, WidgetCatalogId::COUNT);
    }

    #[test]
    fn roadmap_contains_all_entries_across_t1_t2_t3() {
        use std::collections::BTreeSet;

        assert_eq!(ControlRoadmap::COUNT, 0);
        assert_eq!(
            ControlRoadmap::by_tier(RoadmapTier::T1).count(),
            ControlRoadmap::T1_COUNT
        );
        assert_eq!(
            ControlRoadmap::by_tier(RoadmapTier::T2).count(),
            ControlRoadmap::T2_COUNT
        );
        assert_eq!(
            ControlRoadmap::by_tier(RoadmapTier::T3).count(),
            ControlRoadmap::T3_COUNT
        );
        assert_eq!(
            ControlRoadmap::T1_COUNT + ControlRoadmap::T2_COUNT + ControlRoadmap::T3_COUNT,
            ControlRoadmap::COUNT
        );

        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for entry in ControlRoadmap::entries() {
            assert!(!entry.id.is_empty());
            assert!(!entry.canonical_name.is_empty());
            assert!(!entry.summary.is_empty());
            assert_eq!(entry.status(), ControlStatus::Planned);
            assert_eq!(entry.class(), entry.origin.default_class());
            assert!(ids.insert(entry.id), "duplicate roadmap id: {}", entry.id);
            assert!(
                names.insert(entry.canonical_name.to_ascii_lowercase()),
                "duplicate roadmap canonical_name: {}",
                entry.canonical_name
            );
            assert_eq!(ControlRoadmap::find_by_id(entry.id), Some(entry));
        }
    }

    #[test]
    fn roadmap_has_zero_name_collisions_with_widget_catalog() {
        for entry in ControlRoadmap::entries() {
            for &catalog_id in WidgetCatalogId::ALL {
                assert!(
                    !entry
                        .canonical_name
                        .eq_ignore_ascii_case(catalog_id.winui3_name()),
                    "roadmap entry '{}' collides with WidgetCatalogId::{:?} ('{}')",
                    entry.canonical_name,
                    catalog_id,
                    catalog_id.winui3_name()
                );
                assert_ne!(
                    entry.id,
                    catalog_id.module_name(),
                    "roadmap id '{}' collides with WidgetCatalogId::{:?} module_name",
                    entry.id,
                    catalog_id
                );
            }
        }
    }

    #[test]
    fn parity_coverage_partitions_all_catalog_variants_and_boundaries() {
        use std::collections::BTreeSet;

        let reference_backed =
            WidgetCatalogId::ids_with_parity_coverage(ParityCoverage::ReferenceBacked).count();
        let no_upstream =
            WidgetCatalogId::ids_with_parity_coverage(ParityCoverage::NoUpstreamWinUi3Package)
                .count();
        let internal_primitive =
            WidgetCatalogId::ids_with_parity_coverage(ParityCoverage::InternalPrimitive).count();
        let host_or_hardware =
            WidgetCatalogId::ids_with_parity_coverage(ParityCoverage::HostOrHardwareDependent)
                .count();
        let exclusive_native =
            WidgetCatalogId::ids_with_parity_coverage(ParityCoverage::ExclusiveNative).count();

        assert_eq!(reference_backed, REFERENCE_BACKED_COUNT);
        assert_eq!(no_upstream, NO_UPSTREAM_WINUI3_PACKAGE_COUNT);
        assert_eq!(internal_primitive, INTERNAL_PRIMITIVE_COUNT);
        assert_eq!(host_or_hardware, HOST_OR_HARDWARE_DEPENDENT_COUNT);
        assert_eq!(exclusive_native, EXCLUSIVE_NATIVE_COUNT);
        assert_eq!(
            reference_backed
                + no_upstream
                + internal_primitive
                + host_or_hardware
                + exclusive_native,
            WidgetCatalogId::COUNT
        );

        assert_eq!(
            WidgetCatalogId::BladeView.parity_coverage(),
            ParityCoverage::NoUpstreamWinUi3Package
        );
        assert_eq!(
            WidgetCatalogId::OrbitView.parity_coverage(),
            ParityCoverage::NoUpstreamWinUi3Package
        );
        assert_eq!(
            WidgetCatalogId::RichTextLine.parity_coverage(),
            ParityCoverage::InternalPrimitive
        );

        for &id in WidgetCatalogId::ALL {
            match id.parity_coverage() {
                ParityCoverage::ReferenceBacked => {
                    assert!(id.class().participates_in_parity());
                    assert!(id.parity_coverage().expects_reference_parity());
                }
                ParityCoverage::NoUpstreamWinUi3Package => {
                    assert!(id.class().participates_in_parity());
                    assert!(!id.parity_coverage().expects_reference_parity());
                }
                ParityCoverage::InternalPrimitive => {
                    assert!(id.class().participates_in_parity());
                    assert!(!id.parity_coverage().expects_reference_parity());
                }
                ParityCoverage::HostOrHardwareDependent => {
                    assert!(id.class().participates_in_parity());
                    assert!(!id.parity_coverage().expects_reference_parity());
                }
                ParityCoverage::ExclusiveNative => {
                    assert_eq!(id.class(), ControlClass::Exclusive);
                    assert!(!id.parity_coverage().expects_reference_parity());
                }
            }
        }

        let mut slugs = BTreeSet::new();
        for coverage in ParityCoverage::ALL {
            assert!(!coverage.as_str().is_empty());
            assert!(!coverage.label().is_empty());
            assert!(!coverage.summary().is_empty());
            assert!(slugs.insert(coverage.as_str()));
        }
    }
}
