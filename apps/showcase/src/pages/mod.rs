pub mod backdrop;
pub mod canvas;
pub mod collections;
pub mod components;
pub mod corners;
pub mod dag_table;
pub mod design;
pub mod fonts;
pub mod home;
pub mod i18n;
pub mod icons;
pub mod input;
pub mod layout;
pub mod motion;
pub mod parity_report;
pub mod path_picker;
pub mod settings;
pub mod systems;
pub mod text_render;
pub mod theme_lab;

use unbound_app::Locale;
use unbound_math::Rect;
use unbound_widgets::WidgetCatalogId;

use crate::canvas::Canvas;
use crate::state::GalleryState;

pub use components::{
    SIDEBAR_COMPONENT_IDS, component_card_index, component_nav_label,
    component_nav_label_localized, component_scroll_offset, showcase_entry_for_widget,
};
pub use systems::SubsystemId;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CategoryId {
    Home,
    Design,
    Basic,
    Layout,
    Collections,
    Canvas,
    Motion,
    Components,
    System,
}

impl CategoryId {
    pub const ALL: [CategoryId; 8] = [
        CategoryId::Design,
        CategoryId::Basic,
        CategoryId::Layout,
        CategoryId::Collections,
        CategoryId::Canvas,
        CategoryId::Motion,
        CategoryId::System,
        CategoryId::Components,
    ];

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Design => "Design Guidance",
            Self::Basic => "Basic Input",
            Self::Layout => "Layout & Portals",
            Self::Collections => "Collections",
            Self::Canvas => "Infinite Canvas",
            Self::Motion => "Motion & A11y",
            Self::Components => "Controls",
            Self::System => "Engine Systems",
        }
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn localized_label(self, locale: Locale) -> &'static str {
        if locale.is_zh() {
            match self {
                Self::Home => "首页",
                Self::Design => "设计指南",
                Self::Basic => "基础输入",
                Self::Layout => "布局与传送门",
                Self::Collections => "集合与流式资产",
                Self::Canvas => "无限画布",
                Self::Motion => "动效与无障碍",
                Self::Components => "组件目录",
                Self::System => "引擎系统与国际化",
            }
        } else {
            self.label()
        }
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn pages(self) -> &'static [PageId] {
        match self {
            Self::Home => &[PageId::Home],
            Self::Design => &[
                PageId::Colors,
                PageId::ThemeLab,
                PageId::Typography,
                PageId::Fonts,
                PageId::Elevation,
                PageId::Vector,
                PageId::Icons,
                PageId::Corners,
            ],
            Self::Basic => &[
                PageId::Buttons,
                PageId::Toggles,
                PageId::Sliders,
                PageId::TextField,
                PageId::PathPicker,
            ],
            Self::Layout => &[PageId::Flex, PageId::Overlays, PageId::DragDrop],
            Self::Collections => &[PageId::ListView, PageId::Assets, PageId::DagTable],
            Self::Canvas => &[
                PageId::Viewport,
                PageId::MultiViewport,
                PageId::Marquee,
                PageId::Undo,
            ],
            Self::Motion => &[PageId::Springs, PageId::A11y],
            Self::Components => &[PageId::Components],
            Self::System => &[
                PageId::Systems,
                PageId::Parity,
                PageId::I18n,
                PageId::TextRender,
                PageId::Backdrop,
            ],
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PageTemplate {
    Landing,
    CategoryHub,
    Inspector,
    Workshop,
}

#[must_use]
pub const fn category_localized_label(
    cat: unbound_widgets::ControlCategory,
    locale: Locale,
) -> &'static str {
    if !locale.is_zh() {
        return cat.label();
    }
    match cat {
        unbound_widgets::ControlCategory::BasicInput => "基础输入",
        unbound_widgets::ControlCategory::TextAndForm => "文本与表单",
        unbound_widgets::ControlCategory::DateAndTime => "日期与时间",
        unbound_widgets::ControlCategory::CollectionsAndData => "集合与数据",
        unbound_widgets::ControlCategory::LayoutAndContainers => "布局与容器",
        unbound_widgets::ControlCategory::Navigation => "导航与路径",
        unbound_widgets::ControlCategory::MenusAndToolbars => "菜单与工具栏",
        unbound_widgets::ControlCategory::DialogsAndOverlays => "对话框与浮层",
        unbound_widgets::ControlCategory::StatusMediaAndScrolling => "状态、媒体与滚动",
        unbound_widgets::ControlCategory::CanvasGraphAndDevTools => "画布、节点与工作台",
    }
}

#[must_use]
pub const fn category_localized_summary(
    cat: unbound_widgets::ControlCategory,
    locale: Locale,
) -> &'static str {
    if !locale.is_zh() {
        return cat.summary();
    }
    match cat {
        unbound_widgets::ControlCategory::BasicInput => {
            "按钮、复选、开关、滑块与取色等直接交互控件。"
        }
        unbound_widgets::ControlCategory::TextAndForm => {
            "单行/多行文本、富文本、自动补全与结构化表单。"
        }
        unbound_widgets::ControlCategory::DateAndTime => "月历视图、日期/区间选择与时间滚轮。",
        unbound_widgets::ControlCategory::CollectionsAndData => {
            "虚拟化列表、网格、树视图、数据表格与图表。"
        }
        unbound_widgets::ControlCategory::LayoutAndContainers => {
            "卡片容器、折叠面板、分栏与可停靠工作区。"
        }
        unbound_widgets::ControlCategory::Navigation => "NavigationView、标签页、面包屑与地址栏。",
        unbound_widgets::ControlCategory::MenusAndToolbars => {
            "菜单栏、右键菜单、命令栏与全局命令面板。"
        }
        unbound_widgets::ControlCategory::DialogsAndOverlays => {
            "模态对话框、气泡浮层、工具提示与教学引导。"
        }
        unbound_widgets::ControlCategory::StatusMediaAndScrolling => {
            "进度条、信息条、头像图片与按需滚动容器。"
        }
        unbound_widgets::ControlCategory::CanvasGraphAndDevTools => {
            "节点图、曲线/渐变编辑器、时间轴、代码与终端。"
        }
    }
}

#[must_use]
pub const fn control_class_badge(class: unbound_widgets::ControlClass) -> &'static str {
    match class {
        unbound_widgets::ControlClass::Baseline => "WinUI 3",
        unbound_widgets::ControlClass::Community => "Community",
        unbound_widgets::ControlClass::Exclusive => "Unbound",
    }
}

#[must_use]
pub const fn control_origin_badge(origin: unbound_widgets::ControlOrigin) -> &'static str {
    origin.badge_label()
}

#[must_use]
pub const fn category_shell_icon(
    cat: unbound_widgets::ControlCategory,
) -> unbound_icons::FluentIcon {
    match cat {
        unbound_widgets::ControlCategory::BasicInput => unbound_icons::FluentIcon::Snap,
        unbound_widgets::ControlCategory::TextAndForm => unbound_icons::FluentIcon::Layers,
        unbound_widgets::ControlCategory::DateAndTime => unbound_icons::FluentIcon::ChevronDown,
        unbound_widgets::ControlCategory::CollectionsAndData => unbound_icons::FluentIcon::Chart,
        unbound_widgets::ControlCategory::LayoutAndContainers => unbound_icons::FluentIcon::Grid,
        unbound_widgets::ControlCategory::Navigation => unbound_icons::FluentIcon::Layers,
        unbound_widgets::ControlCategory::MenusAndToolbars => {
            unbound_icons::FluentIcon::ChevronDown
        }
        unbound_widgets::ControlCategory::DialogsAndOverlays => unbound_icons::FluentIcon::Dot,
        unbound_widgets::ControlCategory::StatusMediaAndScrolling => {
            unbound_icons::FluentIcon::Chart
        }
        unbound_widgets::ControlCategory::CanvasGraphAndDevTools => unbound_icons::FluentIcon::Snap,
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PageId {
    Home,
    Colors,
    Typography,
    Fonts,
    Elevation,
    Vector,
    Buttons,
    Toggles,
    Sliders,
    TextField,
    Flex,
    Overlays,
    DragDrop,
    ListView,
    Assets,
    Viewport,
    Marquee,
    Undo,
    Springs,
    A11y,
    Telemetry,
    Settings,
    Components,
    Systems,
    I18n,
    Parity,
    TextRender,
    Backdrop,
    Icons,
    Corners,
    PathPicker,
    DagTable,
    MultiViewport,
    ThemeLab,
}

impl PageId {
    pub const ALL: [PageId; 34] = [
        PageId::Home,
        PageId::Colors,
        PageId::Typography,
        PageId::Fonts,
        PageId::Elevation,
        PageId::Vector,
        PageId::Buttons,
        PageId::Toggles,
        PageId::Sliders,
        PageId::TextField,
        PageId::Flex,
        PageId::Overlays,
        PageId::DragDrop,
        PageId::ListView,
        PageId::Assets,
        PageId::Viewport,
        PageId::Marquee,
        PageId::Undo,
        PageId::Springs,
        PageId::A11y,
        PageId::Telemetry,
        PageId::Settings,
        PageId::Components,
        PageId::Systems,
        PageId::I18n,
        PageId::Parity,
        PageId::TextRender,
        PageId::Backdrop,
        PageId::Icons,
        PageId::Corners,
        PageId::PathPicker,
        PageId::DagTable,
        PageId::MultiViewport,
        PageId::ThemeLab,
    ];

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn index(self) -> usize {
        match self {
            Self::Home => 0,
            Self::Colors => 1,
            Self::Typography => 2,
            Self::Fonts => 3,
            Self::Elevation => 4,
            Self::Vector => 5,
            Self::Buttons => 6,
            Self::Toggles => 7,
            Self::Sliders => 8,
            Self::TextField => 9,
            Self::Flex => 10,
            Self::Overlays => 11,
            Self::DragDrop => 12,
            Self::ListView => 13,
            Self::Assets => 14,
            Self::Viewport => 15,
            Self::Marquee => 16,
            Self::Undo => 17,
            Self::Springs => 18,
            Self::A11y => 19,
            Self::Telemetry => 20,
            Self::Settings => 21,
            Self::Components => 22,
            Self::Systems => 23,
            Self::I18n => 24,
            Self::Parity => 25,
            Self::TextRender => 26,
            Self::Backdrop => 27,
            Self::Icons => 28,
            Self::Corners => 29,
            Self::PathPicker => 30,
            Self::DagTable => 31,
            Self::MultiViewport => 32,
            Self::ThemeLab => 33,
        }
    }

    #[must_use]
    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(PageId::Home)
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn category(self) -> CategoryId {
        match self {
            Self::Home => CategoryId::Home,
            Self::Colors
            | Self::ThemeLab
            | Self::Typography
            | Self::Fonts
            | Self::Elevation
            | Self::Vector
            | Self::Icons
            | Self::Corners => CategoryId::Design,
            Self::Buttons | Self::Toggles | Self::Sliders | Self::TextField | Self::PathPicker => {
                CategoryId::Basic
            }
            Self::Flex | Self::Overlays | Self::DragDrop => CategoryId::Layout,
            Self::ListView | Self::Assets | Self::DagTable => CategoryId::Collections,
            Self::Viewport | Self::MultiViewport | Self::Marquee | Self::Undo => CategoryId::Canvas,
            Self::Springs | Self::A11y | Self::Telemetry => CategoryId::Motion,
            Self::Components => CategoryId::Components,
            Self::Systems
            | Self::Parity
            | Self::I18n
            | Self::Settings
            | Self::Backdrop
            | Self::TextRender => CategoryId::System,
        }
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn info(self) -> PageInfo {
        match self {
            Self::Home => home::INFO,
            Self::Colors => design::COLORS_INFO,
            Self::Typography => design::TYPOGRAPHY_INFO,
            Self::Fonts => fonts::FONTS_INFO,
            Self::Elevation => design::ELEVATION_INFO,
            Self::Vector => design::VECTOR_INFO,
            Self::Icons => icons::ICONS_INFO,
            Self::Corners => corners::CORNERS_INFO,
            Self::Buttons => input::BUTTONS_INFO,
            Self::Toggles => input::TOGGLES_INFO,
            Self::Sliders => input::SLIDERS_INFO,
            Self::TextField => input::TEXT_INFO,
            Self::PathPicker => path_picker::PATH_PICKER_INFO,
            Self::Flex => layout::FLEX_INFO,
            Self::Overlays => layout::OVERLAYS_INFO,
            Self::DragDrop => layout::DRAG_INFO,
            Self::ListView => collections::LIST_INFO,
            Self::Assets => collections::ASSETS_INFO,
            Self::DagTable => dag_table::DAG_TABLE_INFO,
            Self::Viewport => canvas::VIEWPORT_INFO,
            Self::MultiViewport => canvas::MULTI_VIEWPORT_INFO,
            Self::Marquee => canvas::MARQUEE_INFO,
            Self::Undo => canvas::UNDO_INFO,
            Self::Springs => motion::SPRINGS_INFO,
            Self::A11y => motion::A11Y_INFO,
            Self::Telemetry => motion::TELEMETRY_INFO,
            Self::Settings => settings::SETTINGS_INFO,
            Self::Components => components::COMPONENTS_INFO,
            Self::Systems => systems::SYSTEMS_INFO,
            Self::I18n => i18n::I18N_INFO,
            Self::Parity => parity_report::PARITY_INFO,
            Self::Backdrop => backdrop::BACKDROP_INFO,
            Self::TextRender => text_render::TEXT_RENDER_INFO,
            Self::ThemeLab => theme_lab::THEME_LAB_INFO,
        }
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn localized_info(self, locale: Locale) -> PageInfo {
        let base = self.info();
        if !locale.is_zh() {
            return base;
        }
        let (title, short, description) = match self {
            Self::Home => (
                "Unbound UI 组件与架构展台",
                "首页",
                "引擎实时导览：GPU 渲染器、多语言文本、Taffy 布局、输入路由、无限画布与性能遥测。本页所有卡片均由框架自举绘制。",
            ),
            Self::Colors => (
                "色彩与调色盘",
                "色彩调色盘",
                "语义颜色令牌在每个主题下一次性解析为 512 槽查找表；图元仅携带令牌索引，切换主题零几何重传。",
            ),
            Self::Typography => (
                "排版与字阶",
                "排版系统",
                "MTSDF 字形图集从 9pt 注释到 60pt 展示标题始终保持锐利边缘，支持无损缩放与中日韩字体回退。",
            ),
            Self::Fonts => (
                "多语言文字与双向排版",
                "字体与书写系统",
                "一套塑形管线承载十二种书写系统：HarfBuzz 附标偏移、BiDi 双向层级与系统字体回退链均在此实时运行。",
            ),
            Self::Elevation => (
                "海拔阴影与圆角裁剪",
                "阴影与裁剪",
                "圆角裁剪与解析阴影共用同一表面图元，圆角、模糊半径与描边均为着色器 uniform，零额外绘制调用。",
            ),
            Self::Vector => (
                "矢量图形与贝塞尔曲线",
                "矢量与曲线",
                "贝塞尔丝带在 GPU 上直接展开，同一曲线图元驱动首屏横幅、焦点环与无限画布缩略图。",
            ),
            Self::Icons => (
                "图标系统（8 大主流形态）",
                "图标系统",
                "统一图标管线覆盖内置 Fluent 矢量、SVG（单色/多色/双语义）、Path、字体与符号、位图与图像、Win11 双色预设、Windows 运行时系统图标及动态矢量图标。",
            ),
            Self::Corners => (
                "圆角系统 / Corner System",
                "圆角系统",
                "统一超椭圆圆角体系覆盖 GPU 着色器、CPU 命中测试、语义圆角角色与 Win11 DWM 窗口，支持直角、切角、CSS n=2、小米 Alive n=3 与 iOS Squircle n=4.5。",
            ),
            Self::Buttons => (
                "按钮与交互状态",
                "按钮",
                "四种视觉权重，完整支持常规、悬停、按压、聚焦与禁用五态，每次按压反馈均走真实路由器命中。",
            ),
            Self::Toggles => (
                "开关与选择控件",
                "选择控件",
                "切换开关、复选框、单选按钮组与分段胶囊，共享统一的稳定节点标识与无障碍语义。",
            ),
            Self::Sliders => (
                "滑块与进度指示器",
                "滑块与进度",
                "支持指针捕获的连续数值滑块，以及由动画时钟驱动的确定态与不确定态进度条/进度环。",
            ),
            Self::TextField => (
                "文本输入与拼音检索",
                "文本输入框",
                "带光标闪烁、拖拽选区、IME 预编辑候选条以及全量汉字拼音/双拼实时过滤沙盒的文本表面。",
            ),
            Self::PathPicker => (
                "路径选择器与全局拖拽引导",
                "路径选择器",
                "零磁盘 I/O 静态路径校验、零抖动聚焦错误气泡，以及单源 GlobalDragState 语义过滤引导与 DragGuardSession 安全投放闭环。",
            ),
            Self::Flex => (
                "弹性布局与盒模型沙盒",
                "弹性布局",
                "舞台背后运行真实 Taffy 弹性求解器：调整方向、间距与对齐方式，容器在帧构建前实时重算。",
            ),
            Self::Overlays => (
                "传送门与浮层定位",
                "浮层与弹窗",
                "菜单、模态框与工具提示在 Portal 层绘制，Tooltip 支持窗口边界自动翻转与安全边距钳制。",
            ),
            Self::DragDrop => (
                "拖拽排序与放置区",
                "拖拽排序",
                "指针捕获、阈值防抖与放置区解析：释放时将新顺序提交至应用状态。",
            ),
            Self::ListView => (
                "10 万行虚拟化列表",
                "虚拟化列表",
                "十万行数据集仅实例化 12 个活跃节点，滚动时复用实体槽位而非每帧分配内存。",
            ),
            Self::Assets => (
                "异步流式资源网格",
                "流式资产网格",
                "后台异步 PNG 解码、环形暂存缓冲上传与渐进式纹理切换，加载期间界面保持满帧响应。",
            ),
            Self::DagTable => (
                "DAG 泳道表格与行内多徽标折叠条",
                "DAG 泳道表格",
                "单滚动宿主虚拟化泳道表格：独立冻结可调宽泳道列、解析贝塞尔曲线、140px 行内多徽标省略与 +N 溢出折叠，以及 6 类独立交互事件。",
            ),
            Self::Viewport => (
                "无限画布与四叉树剔除",
                "视口与四叉树",
                "带松散四叉树空间索引的无界画布：滚轮缩放、拖拽平移，仅向渲染器提交相交分块。",
            ),
            Self::MultiViewport => (
                "多视口编排、同步组与 N 图裁剪",
                "多视口与裁剪",
                "单数据源多视口、多同步组对比与 N 图任意角度空间裁剪验收场景：静止态仅保留 1px 中性发丝线，悬停邻近区域平滑淡入手柄与旋转环。",
            ),
            Self::Marquee => (
                "框选与智能对齐参考线",
                "框选与磁吸",
                "在舞台上拖拽即可框选节点，移动过程中智能参考线自动吸附节点边缘与中心。",
            ),
            Self::Undo => (
                "撤销 / 重做历史时间线",
                "撤销与历史",
                "写时复制（CoW）有界事务历史栈，实时展示当前应用游标、命令标签与字节占用。",
            ),
            Self::Springs => (
                "物理弹簧与缓动曲线",
                "弹簧与缓动",
                "可调刚度、阻尼与质量的解析物理弹簧，以及控制点可交互拖拽的三次贝塞尔曲线编辑器。",
            ),
            Self::A11y => (
                "无障碍语义树与焦点环",
                "无障碍",
                "每个控件均发布角色、名称、状态与焦点顺序，右侧面板实时镜像导出至平台适配器的语义树。",
            ),
            Self::Telemetry => (
                "GPU 与 KPI 性能遥测",
                "性能遥测",
                "实时监测帧耗时、图元数、绘制调用、上传字节数与帧率上限，与顶栏 HUD 同源驱动。",
            ),
            Self::Settings => (
                "设置与个性化",
                "设置",
                "基于框架级模块化 Win11 设置系统：覆盖外观、三态主题跟随、背景材质、显示缩放、多语言、动效与自定义扩展模块。",
            ),
            Self::Components => (
                "232 款标准组件展厅",
                "全部组件",
                "收录全部 232 款标准组件，每个组件均在侧边栏拥有直达入口并由真实 unbound-widgets 发射器绘制。",
            ),
            Self::Systems => (
                "21 个引擎核心子系统全景",
                "引擎子系统",
                "工作区全部 21 个核心 crate 架构矩阵、端到端 6 阶段帧执行管线与无头几何消毒规则全景。",
            ),
            Self::I18n => (
                "原生国际化 (i18n) 与本地化指南",
                "原生 i18n",
                "零外部重型依赖的原生多语言系统：内置中英预设、回退链、占位符插值、单复数、区域数字/日期格式化与三步接入教程。",
            ),
            Self::Parity => (
                "WinUI 3 像素对照报告",
                "像素对照报告",
                "在框架内部直接浏览 WinUI 3 参考截图、本框架同边界渲染与 CIEDE2000 热力图；按色差均值、p99 与包围盒三重阈值判定一致性。",
            ),
            Self::Backdrop => (
                "后景模式与原生云母对照",
                "后景",
                "在运行时对比 DWM 原生云母、自绘壁纸模糊与关闭后景三条路径；页面同步显示用户选择、实际生效模式、Windows 构建号与原生可用性。",
            ),
            Self::TextRender => (
                "文本渲染管线与光栅器控制台",
                "文本渲染",
                "运行期切换 DirectWrite 与 Swash 光栅器、亚像素相位档位、欧氏距离场与 Emoji 路径；底部状态栏实时呈现实际生效报告。",
            ),
            Self::ThemeLab => (
                "全框架主题矩阵展厅",
                "主题矩阵",
                "同屏检视卡片、面板、浮层与对话框四类语义表面，全量原生标准控件与悬浮玻璃组件在明暗、高对比度与关闭透明降级下的实时联动。",
            ),
        };
        PageInfo {
            title,
            short,
            description,
            crates: base.crates,
            keywords: base.keywords,
        }
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn examples(self) -> &'static [ExampleDef] {
        match self {
            Self::Home => home::EXAMPLES,
            Self::Colors => design::COLOR_EXAMPLES,
            Self::Typography => design::TYPOGRAPHY_EXAMPLES,
            Self::Fonts => fonts::FONTS_EXAMPLES,
            Self::Elevation => design::ELEVATION_EXAMPLES,
            Self::Vector => design::VECTOR_EXAMPLES,
            Self::Icons => icons::ICONS_EXAMPLES,
            Self::Corners => corners::CORNERS_EXAMPLES,
            Self::Buttons => input::BUTTON_EXAMPLES,
            Self::Toggles => input::TOGGLE_EXAMPLES,
            Self::Sliders => input::SLIDER_EXAMPLES,
            Self::TextField => input::TEXT_EXAMPLES,
            Self::PathPicker => path_picker::PATH_PICKER_EXAMPLES,
            Self::Flex => layout::FLEX_EXAMPLES,
            Self::Overlays => layout::OVERLAY_EXAMPLES,
            Self::DragDrop => layout::DRAG_EXAMPLES,
            Self::ListView => collections::LIST_EXAMPLES,
            Self::Assets => collections::ASSET_EXAMPLES,
            Self::DagTable => dag_table::DAG_TABLE_EXAMPLES,
            Self::Viewport => canvas::VIEWPORT_EXAMPLES,
            Self::MultiViewport => canvas::MULTI_VIEWPORT_EXAMPLES,
            Self::Marquee => canvas::MARQUEE_EXAMPLES,
            Self::Undo => canvas::UNDO_EXAMPLES,
            Self::Springs => motion::SPRING_EXAMPLES,
            Self::A11y => motion::A11Y_EXAMPLES,
            Self::Telemetry => motion::TELEMETRY_EXAMPLES,
            Self::Settings => settings::SETTINGS_EXAMPLES,
            Self::Components => components::COMPONENT_EXAMPLES,
            Self::Systems => systems::SYSTEMS_EXAMPLES,
            Self::I18n => i18n::I18N_EXAMPLES,
            Self::Parity => parity_report::PARITY_EXAMPLES,
            Self::Backdrop => backdrop::BACKDROP_EXAMPLES,
            Self::TextRender => text_render::TEXT_RENDER_EXAMPLES,
            Self::ThemeLab => theme_lab::THEME_LAB_EXAMPLES,
        }
    }

    #[must_use]
    pub const fn zh_keywords(self) -> &'static str {
        match self {
            Self::Home => "首页 概览 欢迎 主页",
            Self::Colors => "色彩 主题 调色盘 品牌色",
            Self::Typography => "排版 字阶 行高 字体",
            Self::Fonts => "多语言 字体塑形 双向文本 曲线",
            Self::Elevation => "阴影 层级 裁剪 圆角",
            Self::Vector => "矢量图形 路径 描边 曲线",
            Self::Icons => "图标 fluent svg path 字体 符号 位图 双色 win11 系统图标 动态图标",
            Self::Corners => "圆角 超椭圆 小米 原研哉 连续曲率 squircle ios 直角 倒角 bevel",
            Self::Buttons => "按钮 交互状态 焦点环",
            Self::Toggles => "开关 复选框 单选 分段器",
            Self::Sliders => "滑块 进度条 磁吸 区间",
            Self::TextField => "文本输入框 选区 输入法 拼音双拼检索",
            Self::PathPicker => "路径选择器 文件夹 文件 拖放 拖拽 校验 相对路径 绝对路径 扩展名",
            Self::Flex => "弹性布局 盒模型 网格",
            Self::Overlays => "浮层 模态框 抽屉 提示框",
            Self::DragDrop => "拖拽 拖放 列表排序",
            Self::ListView => "虚拟列表 大数据滚动",
            Self::Assets => "资产网格 缩略图 材质球 着色器",
            Self::DagTable => "泳道图 拓扑 流水线 徽标折叠 虚拟表格 dag lane table badge strip",
            Self::Viewport => "无限画布 视口 四叉树",
            Self::MultiViewport => {
                "多视口 分屏 同步组 任意角度 卷帘 扇形 空间裁剪 multi viewport sync wipe"
            }
            Self::Marquee => "框选 对齐吸附",
            Self::Undo => "撤销 重做 历史栈",
            Self::Springs => "弹簧动画 缓动物理",
            Self::A11y => "无障碍 语义树 焦点顺序",
            Self::Telemetry => "性能遥测 帧耗时 显存监控",
            Self::Settings => "设置 关于 双拼方案 小鹤双拼 帧率上限",
            Self::Components => "组件展厅 全部标准组件 目录",
            Self::Systems => "引擎子系统 架构全景 渲染管线",
            Self::I18n => "国际化 本地化 多语言 翻译 中英文切换 i18n locale",
            Self::Parity => "像素对照 差分报告 参考截图 色差 热力图 winui parity",
            Self::Backdrop => {
                "后景 云母 原生 自绘 透明 交换链 材质 backdrop mica native self-drawn"
            }
            Self::TextRender => {
                "文本渲染 光栅化 亚像素 相位 距离场 emoji directwrite swash cosmic text render console"
            }
            Self::ThemeLab => {
                "主题 矩阵 表面 卡片 面板 浮层 对话框 悬浮 玻璃 高对比度 透明 降级 密度 theme matrix lab"
            }
        }
    }

    #[must_use]
    pub fn match_score(self, query: &str) -> Option<u32> {
        let info = self.info();
        let zh_info = self.localized_info(Locale::ZhCn);
        let zh_keywords = self.zh_keywords();
        let haystack = format!(
            "{} {} {} {} {} {} {} {} {}",
            info.title,
            info.nav_label(),
            info.description,
            info.keywords,
            info.crates.join(" "),
            self.category().label(),
            zh_info.title,
            zh_info.short,
            zh_keywords
        );
        let matcher = unbound_text::PinyinMatcher::new();
        let mut total = 0;
        for term in query.split_whitespace() {
            total += matcher.match_text(&haystack, term)?.score;
        }
        Some(total)
    }

    #[must_use]
    pub fn matches(self, query: &str) -> bool {
        self.match_score(query).is_some()
    }
}

const _: () = {
    let mut i = 0;
    while i < PageId::ALL.len() {
        let page = PageId::ALL[i];
        assert!(
            page.index() == i,
            "PageId::ALL order must match PageId::index()",
        );
        let mut count = if matches!(page, PageId::Home | PageId::Telemetry | PageId::Settings) {
            1
        } else {
            0
        };
        let mut c = 0;
        while c < CategoryId::ALL.len() {
            let pages = CategoryId::ALL[c].pages();
            let mut p = 0;
            while p < pages.len() {
                if pages[p] as usize == page as usize {
                    count += 1;
                }
                p += 1;
            }
            c += 1;
        }
        assert!(
            count == 1,
            "every PageId in PageId::ALL must appear exactly once in Home, CategoryId::ALL, or footer",
        );
        i += 1;
    }
};

#[derive(Copy, Clone, Debug)]
pub struct PageInfo {
    pub title: &'static str,
    pub short: &'static str,
    pub description: &'static str,
    pub crates: &'static [&'static str],
    pub keywords: &'static str,
}

impl PageInfo {
    #[must_use]
    pub const fn nav_label(&self) -> &'static str {
        self.short
    }
}

#[derive(Copy, Clone, Debug)]
pub enum KnobSpec {
    Toggle {
        label: &'static str,
        default_on: bool,
    },
    CheckBox {
        label: &'static str,
        default_on: bool,
    },
    Slider {
        label: &'static str,
        min: f32,
        max: f32,
        step: f32,
        default: f32,
        unit: &'static str,
    },
    Segmented {
        label: &'static str,
        options: &'static [&'static str],
        default_index: usize,
    },
}

impl KnobSpec {
    pub const fn toggle(label: &'static str, default_on: bool) -> Self {
        Self::Toggle { label, default_on }
    }

    pub const fn check(label: &'static str, default_on: bool) -> Self {
        Self::CheckBox { label, default_on }
    }

    pub const fn slider(
        label: &'static str,
        min: f32,
        max: f32,
        step: f32,
        default: f32,
        unit: &'static str,
    ) -> Self {
        Self::Slider {
            label,
            min,
            max,
            step,
            default,
            unit,
        }
    }

    pub const fn segmented(
        label: &'static str,
        options: &'static [&'static str],
        default_index: usize,
    ) -> Self {
        Self::Segmented {
            label,
            options,
            default_index,
        }
    }

    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Toggle { label, .. }
            | Self::CheckBox { label, .. }
            | Self::Slider { label, .. }
            | Self::Segmented { label, .. } => label,
        }
    }

    #[must_use]
    pub fn default_value(&self) -> f32 {
        match self {
            Self::Toggle { default_on, .. } | Self::CheckBox { default_on, .. } => {
                if *default_on {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Slider { default, .. } => *default,
            Self::Segmented { default_index, .. } => *default_index as f32,
        }
    }

    #[must_use]
    pub const fn range(&self) -> Option<(f32, f32, f32)> {
        match self {
            Self::Slider { min, max, step, .. } => Some((*min, *max, *step)),
            _ => None,
        }
    }

    #[must_use]
    pub const fn options(&self) -> Option<&'static [&'static str]> {
        match self {
            Self::Segmented { options, .. } => Some(options),
            _ => None,
        }
    }

    #[must_use]
    pub fn localized_label(&self, locale: Locale) -> &'static str {
        let label = self.label();
        if !locale.is_zh() {
            return label;
        }
        match label {
            "Active" => "激活状态",
            "Active Only" => "仅显示活跃",
            "Backdrop Strength" => "后景材质强度",
            "Crosshair" => "十字准星",
            "Expand Subfolders" => "展开子文件夹",
            "Fallback Value" => "回退数值",
            "Grid Active" => "网格激活",
            "Points" => "数据点数",
            "Position" => "位置",
            "Rows" => "行数",
            "Shortcut Footer" => "快捷键页脚",
            "Shortcut Popover" => "快捷键浮层",
            "Show Diagnostics" => "显示诊断信息",
            "Width" => "宽度",
            "Align" => "对齐方式",
            "Anchor" => "锚点位置",
            "Body size" => "正文字号",
            "Bordered" => "显示边框",
            "Budget line" => "帧预算参考线",
            "Clip radius" => "裁剪圆角",
            "Clock" => "时钟制式",
            "Seconds" => "显示秒数",
            "Columns" => "列数",
            "Compact" => "紧凑模式",
            "Control points" => "控制点",
            "Corner radius" => "圆角半径",
            "Cull off-screen" => "视口外剔除",
            "Curvature" => "曲率",
            "Curve" => "缓动曲线",
            "Damping" => "阻尼",
            "Dark scrim" => "深色遮罩",
            "Decimals" => "小数位数",
            "Density" => "布局密度",
            "Depth" => "四叉树深度",
            "Direction" => "排列方向",
            "Disabled" => "禁用态",
            "Duration" => "时长",
            "Fallback" => "字体回退",
            "Fill shapes" => "填充图形",
            "Focus ring" => "焦点环",
            "Focus visible" => "焦点可见",
            "Font size" => "字号",
            "Force RTL Override" => "强制 RTL 覆盖",
            "Full width" => "铺满宽度",
            "GPU timing" => "GPU 计时",
            "Gap" => "间距",
            "Grid" => "背景网格",
            "Grid step" => "网格步长",
            "Hairline border" => "细线描边",
            "Hex labels" => "十六进制色值",
            "HoverPreview" => "悬停预览",
            "ShellBottomLine" => "壳层底边线",
            "StripActions" => "标签栏操作",
            "High contrast" | "High Contrast" => "高对比度",
            "Highlight Stage" => "高亮阶段",
            "Initials" => "首字母",
            "Italic slant" => "斜体倾角",
            "Items" => "条目数量",
            "Layer Filter" => "分层筛选",
            "Ligatures" => "连字特性",
            "Limit" => "历史上限",
            "Margin" => "外边距",
            "Metric" => "遥测指标",
            "Mode" => "模式",
            "Motion" => "动效偏好",
            "Movement" => "位移动效",
            "Namespace" => "命名空间",
            "Options" => "选项数",
            "Overscan" => "预取缓冲",
            "Padding" => "内边距",
            "Pause" => "暂停动画",
            "Preferred" => "首选方位",
            "Preset" => "预设",
            "Quality" => "纹理质量",
            "Query" => "检索词",
            "Read only" | "ReadOnly" => "只读模式",
            "Ring width" => "焦点环线宽",
            "Role" => "语义角色",
            "Row height" => "行高",
            "Sample Amount" => "示例数值",
            "Scale" => "缩放倍率",
            "Scheme" => "双拼方案",
            "Scope" => "作用域",
            "Script group" => "书写系统分组",
            "Blackout Dates" => "禁用日期",
            "DisplayMode" => "视图层级",
            "FirstDayOfWeek" => "周起始日",
            "Selection" => "选区模式",
            "SelectionMode" => "选择模式",
            "Today Highlight" => "今日高亮",
            "Severity" => "严重级别",
            "Shadow blur" => "阴影模糊",
            "Show IME" => "显示 IME 候选",
            "Show Icon" => "显示图标",
            "Show Metrics" => "显示指标",
            "Show Rule Thresholds" => "显示规则阈值",
            "Show chunk labels" => "显示分块标签",
            "Show drop zones" => "显示放置区",
            "Tab strip" => "标签栏",
            "Active space" => "当前空间",
            "Show flyout" => "显示浮层",
            "Show guides" => "显示参考线",
            "Show labels" => "显示标签",
            "Show overflow" => "显示溢出区",
            "Show overscan" => "显示预取区",
            "Show shortcut hints" => "显示快捷键提示",
            "Show slot ids" => "显示槽位编号",
            "Show ticks" => "显示刻度",
            "Show velocity" => "显示速度",
            "Shuangpin" => "双拼方案",
            "Simulate Missing Zh Key" => "模拟缺失中文词条",
            "Simulate Patch" => "模拟差分补丁",
            "Size" => "尺寸",
            "Smart guides" => "智能对齐线",
            "Snap threshold" => "吸附阈值",
            "Specimen" => "字形样本",
            "Speed" => "慢放倍速",
            "Step Focus" => "当前步骤",
            "Stiffness" => "刚度",
            "Streaming" => "流式加载",
            "Stroke" => "描边宽度",
            "Task Count" => "任务数量",
            "Telemetry opt-in" => "开启遥测采集",
            "Threshold" => "阈值",
            "Tracking / Scale" => "字距 / 缩放",
            "Traversal" => "遍历顺序",
            "Value" => "当前值",
            "Variant" => "视觉变体",
            "Weight" => "字重",
            "Window" => "时间窗口",
            "24h Format" => "24 小时制",
            "Action" => "操作",
            "Action Button" => "操作按钮",
            "Action Icon" => "操作图标",
            "Active Col" => "当前列",
            "Active Column" => "当前列",
            "Active Row" => "当前行",
            "Active Slide" => "当前幻灯片",
            "Active Step" => "当前步骤",
            "Active Tab" => "当前标签页",
            "Active Wire" => "激活连线",
            "ActiveStep" => "当前步骤",
            "Adaptive Label" => "自适应标签",
            "Addable" => "允许新增",
            "Allow Blackout Span" => "允许跨禁用日",
            "Allow Half" => "允许半星",
            "Angle" => "角度",
            "Animated" => "启用动画",
            "Aspect" => "宽高比",
            "Auto Capture" => "自动捕获",
            "Avail Width" => "可用宽度",
            "Axis" => "主轴方向",
            "BackButton" => "返回按钮",
            "Backdrop Blur" => "背景模糊",
            "Backend" => "渲染后端",
            "Bar Width" => "工具栏宽度",
            "Blades" => "面板数量",
            "Block Gap" => "段落间距",
            "Blur" => "模糊半径",
            "Bold" => "加粗",
            "Border" => "显示边框",
            "Border Width" => "边框宽度",
            "Buffered" => "已缓冲进度",
            "Cached" => "已缓存",
            "Camera X" => "相机 X",
            "Camera Y" => "相机 Y",
            "CanGoBack" => "允许返回",
            "Case" => "当前分支",
            "Center X" => "中心 X",
            "Center Y" => "中心 Y",
            "Chart Kind" => "图表类型",
            "CheckState" => "勾选状态",
            "Checked" => "已勾选",
            "Chrome" => "外框样式",
            "Clearable" => "显示清除按钮",
            "Click Enabled" => "允许点击",
            "Closable" => "可关闭",
            "Close Button" => "关闭按钮",
            "Col 1 Weight" => "首列权重",
            "Col Gap" => "列间距",
            "Collapse Section" => "折叠分组",
            "Collapsed" => "折叠状态",
            "Color" => "颜色",
            "Column Gap" => "列间距",
            "Column Width" => "列宽",
            "ColumnOrder" => "列顺序",
            "Combinator" => "组合逻辑",
            "CompactWidth" => "紧凑宽度",
            "Conflict" => "冲突状态",
            "Content" => "显示内容",
            "Copyable" => "允许复制",
            "Corner Radius" => "圆角半径",
            "Cursor Line" => "光标行",
            "Day Offset" => "日期偏移",
            "Decorative" => "装饰性微动效",
            "Depth Z" => "Z 轴深度",
            "Desired Width" => "期望宽度",
            "Device" => "设备",
            "Device Filter" => "设备筛选",
            "Dialect" => "按键风格",
            "Disable Last" => "禁用末项",
            "DisableLast" => "禁用末项",
            "Dismissible" => "可关闭",
            "Divisions" => "分段数",
            "Dot Only" => "仅显示圆点",
            "Dragging" => "拖拽中",
            "Drop Preview" => "放置预览",
            "Editing" => "编辑模式",
            "Elevated" => "浮起阴影",
            "Elevation" => "阴影层级",
            "Error State" => "错误状态",
            "Events" => "事件数量",
            "Exclusive" => "互斥展开",
            "Expand Children" => "展开子节点",
            "Expanded" => "展开状态",
            "Expression" => "表达式",
            "Filled" => "已填位数",
            "Filter" => "筛选条件",
            "Filtered" => "启用过滤",
            "First Col" => "首列宽度",
            "Flipped" => "翻转状态",
            "Flow Pin" => "执行流引脚",
            "Follow Tail" => "跟随末尾",
            "Font Size" => "字号",
            "FontSize" => "字号",
            "Footer" => "底部栏",
            "Format" => "颜色格式",
            "Frame Budget" => "帧预算",
            "Gap X" => "水平间距",
            "Gap Y" => "垂直间距",
            "Glyph" => "字形图标",
            "Grid Cells" => "网格格数",
            "Grid Step" => "网格步长",
            "Grip" => "手柄样式",
            "Guide X" => "参考线 X",
            "Gutter" => "分隔槽宽",
            "Has Date" => "已选日期",
            "Header & Footer" => "页眉与页脚",
            "Header H" => "标题栏高度",
            "Height" => "高度",
            "High" => "上限值",
            "Highlight" => "高亮项",
            "Highlight Line" => "高亮行",
            "Highlight Selected" => "高亮选中项",
            "Highlighted" => "高亮项",
            "Horizontal Guide" => "水平参考线",
            "Hour" => "小时",
            "Hovered Row" => "悬停行",
            "Hue" => "色相",
            "Include Warning" => "包含警告",
            "Indent" => "缩进",
            "Indent Guides" => "缩进参考线",
            "Indeterminate" => "不确定态",
            "Indicator" => "指示器位置",
            "Inset" => "内缩边距",
            "Interactive" => "可交互",
            "Invert Y" => "反转 Y 轴",
            "Metallic" => "金属度",
            "Nav Preset" => "导航预设",
            "Roughness" => "粗糙度",
            "Surface Tex" => "表面纹理",
            "Up Axis" => "上轴方向",
            "Wire Opacity" => "线框不透明度",
            "Interval" => "触发间隔",
            "Inverted" => "反向排列",
            "Italic" => "斜体",
            "Item" => "选项",
            "Item Height" => "条目高度",
            "Item Padding" => "条目标距",
            "Item Size" => "条目尺寸",
            "Item Width" => "条目宽度",
            "Keyframes" => "关键帧数",
            "Language" => "编程语言",
            "Last Child Fill" => "末项填充",
            "Layers" => "图层数",
            "Layout" => "布局方式",
            "Length" => "长度",
            "Line Height" => "行高",
            "Line Numbers" => "显示行号",
            "LineHeight" => "行高",
            "Loading" => "加载中",
            "Logs Expanded" => "展开日志",
            "Low" => "下限值",
            "Masked" => "密文掩码",
            "Max Cols" => "最大列数",
            "Max Rows" => "最大行数",
            "Max Tags" => "最大标签数",
            "Max Visible" => "最大可见数",
            "Menu Open" => "展开菜单",
            "Mid Offset" => "中点偏移",
            "Min Wide" => "宽屏阈值",
            "Min Width" => "最小宽度",
            "Minute" => "分钟",
            "Monochrome" => "单色模式",
            "MonthFormat" => "月份格式",
            "Multiple" => "多选",
            "Nav Pane Style" => "导航窗格样式",
            "NavButtons" => "导航按钮",
            "Nodes" => "节点数量",
            "ObjectFit" => "填充模式",
            "Offset" => "偏移量",
            "Offset X" => "水平偏移",
            "Offset Y" => "垂直偏移",
            "On" => "开启状态",
            "Opacity" => "不透明度",
            "Open" => "展开状态",
            "Open Flyout" => "打开浮层",
            "Open Menu" => "打开菜单",
            "Open Section" => "展开分区",
            "Open Suggestions" => "展开建议列表",
            "Orientation" => "方向",
            "Overflow Drawer" => "溢出抽屉",
            "Overflow Open" => "展开溢出菜单",
            "Overlap" => "重叠量",
            "P1 X" => "控制点 P1 X",
            "P2 Y" => "控制点 P2 Y",
            "Padding X" => "水平内边距",
            "Padding Y" => "垂直内边距",
            "Page" => "当前页面",
            "Pane Width" => "窗格宽度",
            "Pane1 Len" => "主窗格尺寸",
            "PaneMode" => "窗格模式",
            "Panes" => "窗格数量",
            "Pass Load" => "通道负载",
            "Path" => "路径",
            "Peak Scale" => "峰值缩放",
            "Phase" => "相位",
            "Pin X" => "图钉 X",
            "Pin Y" => "图钉 Y",
            "Placeholder" => "占位文案",
            "Placement" => "弹出方位",
            "Playhead" => "播放头位置",
            "Playing" => "播放中",
            "Precision" => "小数精度",
            "Prefilled" => "预填内容",
            "Presence" => "在线状态",
            "Progress" => "进度",
            "Pull" => "下拉距离",
            "Query Filter" => "检索筛选",
            "Queued" => "排队数量",
            "Radius" => "圆角半径",
            "Rating" => "评分",
            "Ratio" => "比例",
            "Recording" => "录制中",
            "Refresh" => "刷新按钮",
            "Refreshing" => "刷新中",
            "Removable" => "可移除",
            "Required" => "必填项",
            "Resolution" => "分辨率",
            "Reveal" => "显示密码",
            "Rotation" => "旋转角度",
            "Row Gap" => "行间距",
            "Row Height" => "行高",
            "Rules" => "规则数量",
            "Sample" => "示例",
            "Scroll Offset" => "滚动偏移",
            "Scroll Ratio" => "滚动比例",
            "Search" => "搜索框",
            "Second" => "秒",
            "Secondary Action" => "次要操作",
            "Segments" => "分段数",
            "Selected" => "选中项",
            "Selected Border" => "选中边框",
            "Selected Row" => "选中行",
            "Separator" => "分隔符",
            "Series" => "系列类型",
            "Settings" => "设置入口",
            "Shift X" => "水平位移",
            "Shift Y" => "垂直位移",
            "Shimmer Phase" => "微光相位",
            "Shortcut" => "快捷键",
            "Show Action" => "显示操作",
            "Show Arrow" => "显示箭头",
            "Show Digital" => "显示数字时钟",
            "Show Divider" => "显示分割线",
            "Show Dot" => "显示圆点",
            "Show Frame" => "显示外框",
            "Show Grid" => "显示网格",
            "Show Icons" => "显示图标",
            "Show Label" => "显示标签",
            "Show Middle Info" => "显示中部信息",
            "Show More" => "显示更多",
            "Show Popup" => "显示弹出层",
            "Show Preview" => "显示预览",
            "Show Right Info" => "显示右侧信息",
            "Show Seconds" => "显示秒数",
            "Show Shortcut" => "显示快捷键",
            "Show Size" => "显示尺寸",
            "Show Ticks" => "显示刻度",
            "ShowSubtitle" => "显示副标题",
            "Side" => "停靠侧",
            "Simulate Held" => "模拟长按",
            "Slice Inset" => "九宫格边距",
            "Slides" => "幻灯片数",
            "Slot Width" => "槽位宽度",
            "Sort" => "排序方式",
            "Source" => "动画源",
            "Spacing" => "间距",
            "Split Ratio" => "分栏比例",
            "Split Right" => "右侧分栏",
            "Stages" => "阶段数量",
            "State Machine" => "状态机",
            "Status" => "状态",
            "Step" => "步骤",
            "Steps" => "总步数",
            "Stops" => "色标数量",
            "Stretch" => "拉伸模式",
            "Striped" => "斑马纹",
            "Stroke Width" => "描边宽度",
            "Style" => "样式",
            "Summary Footer" => "汇总底栏",
            "Swatch" => "色块索引",
            "Symbol" => "符号图标",
            "Tail" => "尖角方位",
            "Target" => "目标",
            "Target Count" => "目标数量",
            "Thumb" => "滑块位置",
            "Tile Size" => "图块尺寸",
            "Tint" => "着色",
            "TitlePreset" => "标题预设",
            "Tone" => "语义色调",
            "Tool" => "工具",
            "TotalPages" => "总页数",
            "Trigger Prefix" => "触发前缀",
            "Underline" => "下划线",
            "Unit" => "单位",
            "Validation" => "校验状态",
            "Validation Error" => "校验错误",
            "Value Tooltip" => "数值提示",
            "View" => "视图模式",
            "Visibility" => "可见性",
            "WidthMode" => "宽度模式",
            "With Label" => "显示标签",
            "With URI" => "附带链接",
            "Zoom" => "缩放倍率",
            "Zoom Factor" => "缩放倍数",
            "Category" => "分类",
            "Accent" => "强调色",
            "Paint" => "绘制模式",
            "Simulate Fallback" => "模拟矢量回退",
            "ShowAsMonochrome" => "单色掩码着色",
            "Accent Tint" => "强调着色",
            "Simulate Non-Windows Fallback" => "模拟非 Windows 回退",
            "Reduced Motion" => "减少动态效果",
            "Mesh" => "网格模型",
            "Shading" => "着色模式",
            "Projection" => "投影方式",
            "Palette" => "配色方案",
            "Animate" => "自动动画",
            "MSAA" => "多重采样",
            "Render Scale" => "渲染缩放",
            "AABB" => "包围盒",
            "Auto Rotate" => "自动旋转",
            "Transparent Bg" => "透明背景",
            "Corner" => "停靠角落",
            "Exponent n" => "超椭圆指数 n",
            "CSS n=2 overlay" => "叠加 CSS n=2 参考线",
            "Radius scale" => "圆角尺度",
            "Curvature n" => "曲率指数 n",
            "GatePhase" => "加载阶段",
            "MountPolicy" => "挂载策略",
            "Reduced motion" => "减弱动效",
            "ReducedMotion" => "减弱动效",
            "Show handles" => "显示拖拽手柄",
            "Speed scale" => "速度倍率",
            "TierPolicy" => "分层策略",
            "Transition" => "转场效果",
            "Artifacts Preset" => "安装产物预设",
            "Simulate UAC Cancel" => "模拟 UAC 取消",
            "Single-Expand" => "单展开模式",
            "Scene mirror X" => "场景水平镜像",
            "Detail zoom" => "局部缩放",
            "Detail angle" => "局部旋转角度",
            "Scale space" => "缩放空间",
            "Sync mask" => "同步掩码",
            "Group A zoom" => "A 组缩放",
            "Group A pan X" => "A 组水平平移",
            "Geometry" => "裁切几何",
            "Pair mode" => "成对比对模式",
            "Transparency" => "透明效果",
            "DPI Preview" => "DPI 缩放预览",
            other => other,
        }
    }

    #[must_use]
    pub fn localized_option(option: &'static str, locale: Locale) -> &'static str {
        if !locale.is_zh() {
            return option;
        }
        match option {
            "1. Register" => "1. 注册词条",
            "Add" => "新增",
            "Bottom-Right" => "右下",
            "From / To" => "起始 / 目标",
            "GPU / Vulkan / Pass" => "GPU / Vulkan / 通道",
            "List / Grid" => "列表 / 网格",
            "Maintainer" => "维护者",
            "Min / Max" => "最小 / 最大",
            "Open File" => "打开文件",
            "Rename" => "重命名",
            "Renderer" => "渲染器",
            "Run" => "运行",
            "Step 4" => "步骤 4",
            "Top-Left" => "左上",
            "UI / Layout / Flex" => "UI / 布局 / 弹性",
            "UI / Widgets / Table" => "UI / 控件 / 表格",
            "Undo" => "撤销",
            "2. Switch" => "2. 切换语言",
            "3. Render" => "3. 视图渲染",
            "All (12)" => "全部 (12)",
            "All (21)" => "全部 (21)",
            "All (44)" => "全部 (44)",
            "Settings (21)" => "系统设置 (21)",
            "Files & Workspace (23)" => "文件与工作区 (23)",
            "All (46)" => "全部 (46)",
            "Layout & Panes (8)" => "布局与窗格 (8)",
            "Command Bar (20)" => "命令栏 (20)",
            "Viewer & Media (18)" => "查看器与媒体 (18)",
            "Icon Accent" => "图标强调色",
            "Arabic BiDi + numbers" => "阿拉伯语 BiDi + 数字",
            "Bold 700" => "粗体 700",
            "Bottom" => "下方",
            "CJK + Latin" => "中日韩 + 拉丁",
            "Center" => "居中",
            "Column" => "纵向",
            "Comfort" => "舒适",
            "Comfortable" => "舒适",
            "Compact" => "紧凑",
            "Horizontal" => "水平",
            "Vertical" => "垂直",
            "Default" => "默认空间",
            "Design" => "设计空间",
            "Backend" => "后端空间",
            "Complex & RTL" => "复杂文字与 RTL",
            "Custom input" => "自定义输入",
            "Dense" => "密集",
            "Determinate" => "确定态",
            "Diff" => "差分",
            "Draw calls" => "绘制调用",
            "Ease" => "缓入缓出",
            "Ease out" => "缓出",
            "East Asian (CJK)" => "东亚文字 (CJK)",
            "End" => "末端",
            "Ephemeral" => "临时（不持久化）",
            "Error" => "错误",
            "European & Cyrillic" => "欧洲与西里尔",
            "Foundation" => "基础层",
            "Frame" => "帧耗时",
            "Full" => "完整",
            "Icon" => "图标",
            "Indeterminate" => "不确定态",
            "Info" => "信息",
            "Input" => "输入",
            "Large" => "大",
            "Latin" => "拉丁",
            "Layout" => "布局",
            "Left" => "左侧",
            "Line" => "整行",
            "Linear" => "线性",
            "Math & symbols" => "数学与符号",
            "Medium" => "中",
            "Medium 500" => "中等 500",
            "Microsoft" => "微软双拼",
            "Mixed" => "混合",
            "Decade" => "十年",
            "Mixed pangram" => "多语混排范例",
            "Mon" => "周一",
            "Month" => "月",
            "Multiple" => "多选",
            "Natural" => "自然码",
            "None" => "无",
            "Standard" => "标准",
            "Blender" => "Blender 键位",
            "Maya" => "Maya 键位",
            "Y-Up" => "Y 轴朝上",
            "Z-Up" => "Z 轴朝上",
            "Albedo" => "反照率 (Albedo)",
            "MatCap" => "材质球 (MatCap)",
            "Normal" => "标准",
            "Outline" => "描边",
            "Present" => "呈现",
            "Persistent" => "持久化",
            "Plain" => "纯文本",
            "Primary" => "主要",
            "Reduced" => "减弱动效",
            "Range" => "范围",
            "Regular 400" => "常规 400",
            "Right" => "右侧",
            "Row" => "横向",
            "Runtime" => "运行时",
            "Scene" => "场景",
            "Scoped" => "作用域内",
            "Secondary" => "次要",
            "Session" => "会话内",
            "Single" => "单选",
            "Small" => "小",
            "SmartABC" => "智能 ABC",
            "Sogou" => "搜狗双拼",
            "Start" => "起始",
            "Status" => "状态",
            "Subtle" => "轻量",
            "Success" => "成功",
            "Sun" => "周日",
            "Surface" => "表面",
            "Text" => "文本",
            "Top" => "上方",
            "Uploads" => "上传量",
            "Visual" => "视觉顺序",
            "Warning" => "警告",
            "Word" => "单词",
            "Xiaohe" => "小鹤双拼",
            "Year" => "年",
            "Ziguang" => "紫光双拼",
            "3 Steps" => "3 步",
            "4 Steps" => "4 步",
            "Action" => "交互",
            "Adaptive" => "自适应",
            "All" => "全部",
            "Apple" => "苹果",
            "Archive" => "归档",
            "Area" => "面积图",
            "Asc" => "升序",
            "Author" => "作者",
            "Auto" => "自动",
            "24h" => "24 小时制",
            "12h" => "12 小时制",
            "Show" => "显示",
            "Hide" => "隐藏",
            "Away" => "离开",
            "Banana" => "香蕉",
            "Bar" => "柱状图",
            "Both" => "全部",
            "BottomRight" => "右下",
            "Branch: main" => "分支: main",
            "Build" => "构建",
            "Busy" => "忙碌",
            "Cartesian" => "直角坐标",
            "Checked" => "已勾选",
            "Cherry" => "樱桃",
            "Closed" => "收起",
            "Completed" => "已完成",
            "Connect" => "连线",
            "Contain" => "等比适应",
            "Cover" => "等比填充",
            "Custom" => "自定义",
            "Day" => "日",
            "Delete" => "删除",
            "Desc" => "降序",
            "Destructive" => "危险操作",
            "Details" => "详情",
            "Docs" => "文档",
            "Document 1" => "文档 1",
            "Dots" => "圆点",
            "Due date" => "截止日期",
            "EaseIn" => "缓入",
            "Edit" => "编辑",
            "Elevated" => "浮起",
            "Eraser" => "橡皮擦",
            "Errors" => "错误",
            "Expanded" => "展开",
            "Explorer" => "资源管理器",
            "Failed" => "失败",
            "Favorite" => "收藏",
            "File" => "文件",
            "Fill" => "填充",
            "First" => "第一项",
            "Fixed" => "固定",
            "Front Cam" => "前置摄像头",
            "Full Name" => "完整名称",
            "Grid" => "网格",
            "Hand" => "抓手",
            "Header" => "标题栏",
            "Hidden" => "隐藏",
            "Highlighter" => "荧光笔",
            "Home" => "首页",
            "Hour" => "时",
            "Hover" => "悬停",
            "Idle" => "空闲",
            "Ink Pen" => "墨水笔",
            "Insert" => "插入",
            "Keyboard" => "键盘",
            "Layout / Flex" => "布局 / 弹性",
            "Lg" => "大",
            "License" => "许可证",
            "List" => "列表",
            "Loading" => "加载中",
            "Localhost" => "本地主机",
            "Logs" => "日志",
            "Md" => "中",
            "Metrics" => "指标",
            "Minimal" => "极简",
            "Minute" => "分",
            "Mouse" => "鼠标",
            "Neutral" => "中性",
            "Numbers" => "数字",
            "Numeric" => "数字",
            "Offline" => "离线",
            "Online" => "在线",
            "Open" => "打开",
            "Option A" => "选项 A",
            "Option B" => "选项 B",
            "Option C" => "选项 C",
            "Other" => "其他",
            "Outlined" => "描边",
            "Output" => "输出",
            "Overview" => "概览",
            "Pen" => "钢笔",
            "Pick date" => "选择日期",
            "Pie" => "饼图",
            "Pill" => "胶囊",
            "Plan" => "规划",
            "Polar" => "极坐标",
            "Ready" => "就绪",
            "Reset" => "重置",
            "Running" => "运行中",
            "Save" => "保存",
            "Search" => "搜索",
            "Second" => "第二项",
            "Select" => "选择",
            "Select a date" => "选择日期",
            "Settings" => "设置",
            "Shader" => "着色器",
            "ShellChrome" => "外壳风格",
            "Ship" => "发布",
            "Sm" => "小",
            "Solid" => "实心",
            "Spring" => "弹簧",
            "Status: Ready" => "状态: 就绪",
            "Step 1" => "步骤 1",
            "Step 2" => "步骤 2",
            "Step 3" => "步骤 3",
            "TopLeft" => "左上",
            "Unbound App" => "Unbound 应用",
            "Unchecked" => "未勾选",
            "Uniform" => "等比缩放",
            "UniformToFill" => "等比铺满",
            "Unread" => "未读",
            "View" => "视图",
            "Virtual" => "虚拟设备",
            "Vulkan / Pass" => "Vulkan / 通道",
            "Week" => "周",
            "Wheel" => "滚轮",
            "Widgets / Table" => "组件 / 表格",
            "Win11 Acrylic" => "Win11 亚克力",
            "Xs" => "超小",
            "Zoom: 100%" => "缩放: 100%",
            "ZoomedIn" => "放大视图",
            "ZoomedOut" => "缩小视图",
            "failing" => "失败",
            "passing" => "通过",
            "warning" => "警告",
            "16px" => "16 像素",
            "20px" => "20 像素",
            "24px" => "24 像素",
            "32px" => "32 像素",
            "Regular" => "常规",
            "Filled" => "实心",
            "Core" => "核心",
            "Files" => "文件",
            "Navigation" => "导航",
            "Media" => "媒体",
            "Accent" => "强调色",
            "Danger" => "危险",
            "Stroke" => "描边",
            "Fill + Stroke" => "填充 + 描边",
            "Torus Knot" => "环形结",
            "UV Sphere" => "经纬球",
            "Beveled Cube" => "倒角立方体",
            "Solid Lit" => "实体光照",
            "Faceted" => "刻面着色",
            "Normals" => "法线视图",
            "Wireframe" => "线框模式",
            "Solid + Wire" => "实体 + 线框",
            "Point Cloud" => "点云模式",
            "Perspective" => "透视投影",
            "Orthographic" => "正交投影",
            "Aurora" => "极光",
            "Sunset" => "日落",
            "Emerald" => "翡翠",
            "Mono" => "单色",
            "4x" => "4x 抗锯齿",
            "1x" => "1x 关闭",
            "TopRight" => "右上",
            "BottomLeft" => "左下",
            "Sharp" => "直角",
            "Bevel" => "切角 n=1",
            "CSS n=2" => "CSS 圆弧 n=2",
            "Xiaomi n=3" => "小米 Alive n=3",
            "iOS n=4.5" => "iOS 超椭圆 n=4.5",
            "Generous" => "宽松",
            "Anchored Flyout" => "锚定浮层",
            "CardGrid" => "卡片网格",
            "TileGrid" => "磁贴网格",
            "CrossFade" => "交叉淡入",
            "DetailSplit" => "详情分栏",
            "Dual-Line" => "双行",
            "DualSlide" => "双向滑动",
            "Eager" => "立即挂载",
            "FastSilent" => "快速静默",
            "LazyKeepAlive" => "懒加载并保留",
            "LazyUnmount" => "懒加载并卸载",
            "PendingDelay" => "延迟占位",
            "Revealing" => "渐显",
            "SettingsCards" => "设置卡片",
            "Single-Line" => "单行",
            "SingleEnter" => "单页入场",
            "SinglePreset" => "单档预设",
            "SpinnerFallback" => "微调加载回退",
            "Split Compare" => "分栏对比",
            "CompactPill" => "轻胶囊",
            "History" => "历史抽屉",
            "Stacked (3)" => "堆叠 (3)",
            "StandardCard" => "标准通知卡",
            "SystemBannerCard" => "系统状态卡",
            "StandardModal" => "标准模态",
            "TextBlock" => "文本块",
            "TieredSpinnerToSkeleton" => "骨架屏分层降级",
            "Visible" => "可见",
            "SettingsCard" => "设置卡片",
            "Install Artifacts" => "安装产物",
            "Unavailable" => "不可用",
            "PerUser" => "当前用户 (PerUser)",
            "Win PerMachine" => "Win 机器级",
            "Linux PerMachine" => "Linux 机器级",
            "Unknown Ext" => "未知扩展",
            "Sidebar" => "侧边栏",
            "Card" => "卡片",
            "Balanced" => "均衡",
            "Spacious" => "宽松",
            "1x2" => "1×2 并排",
            "2x2" => "2×2 四格",
            "Main+2" => "主视口+双副",
            "NormalizedFit" => "归一化适配",
            "1:1" => "1:1 像素比",
            "CameraOnly" => "仅同步相机",
            "Stripes" => "平行条带",
            "RadialPie" => "径向扇形",
            "ActivePair" => "基准/目标比对",
            "Onion" => "洋葱皮",
            "Blink" => "闪烁比对",
            "Split" => "分割线",
            "Follow" => "跟随宿主",
            "Light" => "浅色",
            "Dark" => "深色",
            "High Contrast" => "高对比度",
            "Teal" => "青绿",
            "Amber" => "琥珀",
            "Rose" => "玫瑰红",
            "1.0x" => "1.0 倍",
            "1.5x" => "1.5 倍",
            "2.0x" => "2.0 倍",
            other => other,
        }
    }

    #[must_use]
    pub fn localized_options(&self, locale: Locale) -> Option<Vec<&'static str>> {
        self.options().map(|opts| {
            opts.iter()
                .map(|opt| Self::localized_option(opt, locale))
                .collect()
        })
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DemoKind {
    Hero,
    CapabilityGrid,
    ControlIndex,
    Palette { compare: bool },
    Typography { scaling: bool },
    ScriptMatrix,
    CurveInspector,
    BidiSandbox,
    Elevation { clipping: bool },
    Vector { shapes: bool },
    Icons { section: usize },
    CornerSuperellipseLab,
    CornerComponentWall,
    CornerFidelityLab,
    Buttons { icons: bool },
    Selection { segmented: bool },
    Sliders { progress: bool },
    TextField { selection: bool },
    PinyinSandbox,
    ShortcutManager,
    Flex { box_model: bool },
    Overlays { tooltips: bool },
    ResizablePopups,
    DragDrop,
    WorkspaceSpaces,
    PanelStack,
    VirtualList { metrics: bool },
    AssetGrid,
    Viewport { quadtree: bool },
    MultiViewportStage { multi_source: bool },
    MultiLayerWipe,
    Marquee { snapping: bool },
    Undo,
    Springs { easing: bool },
    CollapsiblePane,
    IconMotionLink,
    PresenceAndDynamicSplit,
    A11y { focus_rings: bool },
    Telemetry { graph: bool },
    About,
    PinyinEngine,
    Systems { mode: u8 },
    I18n { mode: u8 },
    ParityReport,
    Backdrop,
    TextRender,
    ThemeMatrix,
    ThemeMatrixTokens,
    Component { id: WidgetCatalogId },
}

#[derive(Copy, Clone, Debug)]
pub struct ExampleDef {
    pub title: &'static str,
    pub description: &'static str,
    pub crates: &'static [&'static str],
    pub code: &'static str,
    pub a11y: &'static str,
    pub knobs: &'static [KnobSpec],
    pub demo: DemoKind,
    pub stage_height: f32,
}

impl ExampleDef {
    #[must_use]
    pub const fn new(
        title: &'static str,
        description: &'static str,
        crates: &'static [&'static str],
        code: &'static str,
        a11y: &'static str,
        knobs: &'static [KnobSpec],
        demo: DemoKind,
    ) -> Self {
        Self {
            title,
            description,
            crates,
            code,
            a11y,
            knobs,
            demo,
            stage_height: 220.0,
        }
    }

    #[must_use]
    pub const fn with_height(mut self, height: f32) -> Self {
        self.stage_height = height;
        self
    }

    #[must_use]
    pub const fn localized_header(&self, locale: Locale) -> (&'static str, &'static str) {
        if !locale.is_zh() {
            return (self.title, self.description);
        }
        match self.demo {
            DemoKind::Hero => (
                "首屏横幅 (Hero Banner)",
                "组合表面：多层圆角矩形、解析阴影与贝塞尔丝带曲线，全部来自与外壳相同的图元流。",
            ),
            DemoKind::CapabilityGrid => (
                "核心特性入口 (Featured Capabilities)",
                "通往框架四大差异化特性的快捷入口，点击任意卡片即可像侧边栏导航一样跳转。",
            ),
            DemoKind::ControlIndex => (
                "全部页面索引 (All Controls)",
                "展厅页面网格索引：每个磁贴都是真实的导航目标，使首页本身即自举的导航视图。",
            ),
            DemoKind::Palette { compare: false } => (
                "语义色板 (Semantic Swatches)",
                "外壳消费的十二个核心颜色令牌，同时展示语义角色名与存储在图元中的槽位编号。",
            ),
            DemoKind::Palette { compare: true } => (
                "亮暗主题对等 (Light / Dark Parity)",
                "亮色与暗色主题共享完全相同的槽位布局，切换主题仅重写 4 KiB 颜色查找表。",
            ),
            DemoKind::Typography { scaling: false } => (
                "字号阶梯 (Type Scale)",
                "七级字阶体系：正文字号支持通过右侧旋钮实时调节，字形共享同一图集缓存。",
            ),
            DemoKind::Typography { scaling: true } => (
                "极限缩放 (Extreme Scaling)",
                "字形四边形携带屏幕空间偏导数，400% 放大下依然呈现平滑的 MTSDF 矢量轮廓。",
            ),
            DemoKind::ScriptMatrix => (
                "全球书写系统矩阵 (Global Script Matrix)",
                "同一字号下渲染十二种文字系统，右侧徽章实时回读塑形器实际命中的系统字体族。",
            ),
            DemoKind::CurveInspector => (
                "曲线与字干锐度检查器 (Curve & Stem Sharpness)",
                "针对边角敏感字符（O/G/C/Q/S 与汉字永/国/回）的七级字号瀑布流与五级字重测试。",
            ),
            DemoKind::BidiSandbox => (
                "多语言与双向文本沙盒 (Multilingual & BiDi Sandbox)",
                "支持阿拉伯语/希伯来语 RTL 与数字混排，切换到自定义预设即可直接使用输入法键入。",
            ),
            DemoKind::Elevation { clipping: false } => (
                "海拔阴影阶梯 (Elevation Ladder)",
                "三级解析阴影：模糊半径与圆角均为单精度 uniform，平滑阴影与扁平矩形开销一致。",
            ),
            DemoKind::Elevation { clipping: true } => (
                "圆角裁剪 (Rounded Clipping)",
                "子内容由父表面的 SDF 圆角精确裁剪，切换右侧开关可观察溢出边界。",
            ),
            DemoKind::Vector { shapes: false } => (
                "贝塞尔丝带 (Bézier Ribbons)",
                "二次曲线段由超级着色器直接描边，曲率旋钮可实时移动控制点，线宽在缩放下保持稳定。",
            ),
            DemoKind::Vector { shapes: true } => (
                "几何形状语言 (Shape Language)",
                "圆角表面、圆环与丝带共用同一套图元，构成整套图标与首屏装饰的几何词汇表。",
            ),
            DemoKind::Icons { section: 0 } => (
                "1. 内置语义矢量图标 (FluentIcon)",
                "137 个 MIT 许可的 Fluent 矢量图标，支持 Regular/Filled 变体与物理像素精准光栅化。",
            ),
            DemoKind::Icons { section: 1 } => (
                "2. SVG 图标：单色 / 多色 / 语义令牌",
                "支持单色着色、全彩保留与语义令牌动态重着色，自动适应亮暗主题切换。",
            ),
            DemoKind::Icons { section: 2 } => (
                "3. 矢量路径图标 (PathIcon)",
                "直接使用 SVG path d 字符串或几何曲线绘制自定义矢量图标，任意 DPI 清晰锐利。",
            ),
            DemoKind::Icons { section: 3 } => (
                "4. 字体与符号图标 (FontIcon / SymbolIcon)",
                "支持 Windows 运行时 Segoe Fluent Icons 字体字形及跨平台确定性矢量回退。",
            ),
            DemoKind::Icons { section: 4 } => (
                "5. 位图与图像图标 (BitmapIcon / ImageIcon)",
                "支持单色掩码着色位图与全彩 RGBA 图像，适配物理像素比例无损缩放。",
            ),
            DemoKind::Icons { section: 5 } => (
                "6. 双色分层图标 (DuotonePreset)",
                "Win11 文件资源管理器风格双色图标：主轮廓与强调色双层独立着色，零版权风险。",
            ),
            DemoKind::Icons { section: 6 } => (
                "7. 平台运行时系统图标 (SystemIcon)",
                "Windows 运行时调用 SHGetStockIconInfo/SHGetFileInfoW 提取原生图标，非 Windows 自动矢量回退。",
            ),
            DemoKind::Icons { section: 7 } => (
                "8. 动态与状态图标 (AnimatedIcon / Refresh)",
                "展示状态驱动动画图标与修复后的清晰 Refresh 刷新图标，彻底消除糊状重叠。",
            ),
            DemoKind::Icons { section: 8 } => (
                "9. Fluent Color 彩色图标库（44 项全展示）",
                "44 个 MIT 许可的渐变彩色图标（Settings 21 项 / Files & Workspace 23 项），支持高对比度自动单色回退与禁用态实时预览。",
            ),
            DemoKind::Icons { section: 9 } => (
                "10. 命令栏与查看器双色预设（46 项全展示）",
                "46 个双层 R8 语义双色预设（含真实 AppBarButton 命令栏交互预览），支持强调色、高对比度与禁用态实时切换。",
            ),
            DemoKind::Icons { .. } => (
                "11. 图标交互微动效（Icon Motion）",
                "展示图标交互动效层级对照、多款专属动画图标（支持 1.0x/0.25x/0.05x 慢放）、50 行列表并发限流演示、无障碍开关与重绘区域可视化。",
            ),
            DemoKind::CornerSuperellipseLab => (
                "超椭圆数学与小米 Alive n=3 对比实验室",
                "并排对比标准 CSS n=2 圆弧、Bevel 切角（n=1）、小米 Alive（n=3）与 iOS Squircle（n=4.5），实时读取 6-bit GPU 编码与几何连续性。",
            ),
            DemoKind::CornerComponentWall => (
                "全局控件联动墙与一键应用",
                "实时预览卡片、按钮、输入框、焦点环与 CORNER_EXEMPT 正圆控件，支持一键写入全局外观设置并同步至 Showcase 窗口。",
            ),
            DemoKind::CornerFidelityLab => (
                "粗描边、阴影与圆角裁剪放大检视台",
                "三联放大检视梯度归一化等宽粗描边、远场钳制各向同性阴影与 80B GpuClipNode 超椭圆圆角裁剪贴合度。",
            ),
            DemoKind::Buttons { icons: false } => (
                "按钮变体 (Button Variants)",
                "主按钮、次按钮、轻量按钮与图标按钮共享统一命中标识，点击按钮可验证完整事件闭环。",
            ),
            DemoKind::Buttons { icons: true } => (
                "几何图标按钮 (Icon Buttons)",
                "标题栏与导航栏使用的几何图标词汇表，纯图元绘制，自动继承主题色与像素网格。",
            ),
            DemoKind::Selection { segmented: false } => (
                "开关、复选与单选 (Switch, Check & Radio)",
                "三种选择模型遵循相同的焦点行为：单选按钮成组互斥，开关与复选框相互独立。",
            ),
            DemoKind::Selection { segmented: true } => (
                "分段控制器 (Segmented Control)",
                "带平滑滑动指示胶囊的单选分段控件，由物理弹簧驱动过渡动画。",
            ),
            DemoKind::Sliders { progress: false } => (
                "连续滑块 (Continuous Sliders)",
                "在轨道任意位置按下拖拽，指针捕获确保光标移出控件行后滑块依然精准跟随。",
            ),
            DemoKind::Sliders { progress: true } => (
                "进度条与进度环 (Progress)",
                "确定态与不确定态进度指示器，进度条与圆环均由真实的 emit_progress 发射器绘制。",
            ),
            DemoKind::TextField { selection: false } => (
                "聚焦文本输入框 (Focused Text Field)",
                "点击输入框即可键入文字，支持剪贴板复制/剪切/粘贴，光标随动画时钟闪烁。",
            ),
            DemoKind::TextField { selection: true } => (
                "文本选区与输入法候选条 (Selection & IME)",
                "展示词级/行级选区高亮矩形，以及锚定在光标下方的 IME 预编辑与候选词条。",
            ),
            DemoKind::ShortcutManager => (
                "统一快捷键管理面板 (Shortcut Manager)",
                "展示跨设备键鼠/滚轮录制、7 种触发时机、多步序列与底部快捷键栏实时联动。",
            ),
            DemoKind::PinyinSandbox => (
                "拼音与双拼实时过滤沙盒 (Pinyin & Shuangpin Sandbox)",
                "覆盖 20,992 汉字与多音字，支持全拼、6 套双拼（默认小鹤双拼）与首字母缩写实时匹配高亮。",
            ),
            DemoKind::Flex { box_model: false } => (
                "弹性布局沙盒 (Flex Sandbox)",
                "实时弹性容器中的四个子节点，虚线框显示求解后的内容盒，支持切换方向、间距与对齐。",
            ),
            DemoKind::Flex { box_model: true } => (
                "盒模型检视器 (Box Model)",
                "外边距（Margin）、边框（Border）、内边距（Padding）与内容区四层嵌套表面可视化。",
            ),
            DemoKind::Overlays { tooltips: false } => (
                "菜单与模态对话框 (Menus & Dialogs)",
                "菜单与对话框均在 Portal 层（Layer 2）绘制并优先捕获点击，背景遮罩阻断底层输入。",
            ),
            DemoKind::Overlays { tooltips: true } => (
                "窗口内自适应工具提示 (In-Window Auto-Positioning Tooltips)",
                "悬停四角或中心按钮：TooltipDesc 自动检测窗口边界并翻转方向、钳制安全边距。",
            ),
            DemoKind::ResizablePopups => (
                "可缩放锚定浮层与居中模态框 (Resizable Flyout & StandardModal)",
                "右侧锚定 Flyout 按 AutoFromPlacement 仅开放左/上/左上 3 向并锁定锚点；左侧居中 StandardModal 支持 8 向对称缩放与双击复位，实时展示四级 UiStateScope 与 desired/effective 尺寸分离。",
            ),
            DemoKind::WorkspaceSpaces => (
                "垂直标签栏、色彩组与命名工作空间 (Workspace Spaces)",
                "支持水平/垂直标签栏一键切换、Fluent 2 标签色彩组、右键菜单、左上角搜索浮层与命名工作空间单活切换。",
            ),
            DemoKind::PanelStack => (
                "垂直可折叠、可排序面板栈 (PanelStack)",
                "固定属性面板与弹性滚动列表面板混排，支持标题栏右侧计数与 + 按钮独立交互、带宿主追加项的右键开关菜单、Alt+Left Click 独奏/反转、拖拽重排浮层及 Sidebar/Card 变体与三档密度实时切换。",
            ),
            DemoKind::DragDrop => (
                "可拖拽排序卡片 (Sortable Cards)",
                "按住并拖拽任意卡片，放置目标针对四个槽位实时解析，释放鼠标时提交新排序。",
            ),
            DemoKind::VirtualList { metrics: false } => (
                "100,000 行虚拟列表 (100 000 Rows)",
                "滚动舞台或拖拽右侧滚动条：无论数据集多大，活跃节点数始终保持恒定。",
            ),
            DemoKind::VirtualList { metrics: true } => (
                "虚拟化遥测指标 (Virtualization Metrics)",
                "右侧面板实时展示虚拟化器遥测：可见行范围、预取区、实例化节点数与每帧复用计数。",
            ),
            DemoKind::AssetGrid => (
                "渐进式流式图像网格 (Progressive Image Grid)",
                "每个图块执行异步解码、环形暂存缓冲上传与纹理切换，加载中自动显示骨架屏微光。",
            ),
            DemoKind::Viewport { quadtree: false } => (
                "平移、缩放与视口剔除 (Pan, Zoom & Cull)",
                "在舞台上滚动滚轮缩放、拖拽平移，右上角与底栏实时报告四叉树剔除后的可见节点数。",
            ),
            DemoKind::Viewport { quadtree: true } => (
                "四叉树空间索引覆盖层 (Quadtree Overlay)",
                "直接可视化松散四叉树空间划分：每一层级将分块四等分，直至达到深度预算。",
            ),
            DemoKind::MultiViewportStage {
                multi_source: false,
            } => (
                "单数据源多视口与作用域策略 (Single-Source Multi-Viewport)",
                "同一画布源共享于多个视口：场景级平铺/镜像与视口级旋转/通道/滤镜按作用域策略实时合成。",
            ),
            DemoKind::MultiViewportStage { multi_source: true } => (
                "多数据源与多同步组对比 (Multi-Source Sync Groups)",
                "多同步组并行隔离：A 组按配置掩码与缩放空间联动，B 组保持独立视角，无多余顶部栏干扰。",
            ),
            DemoKind::MultiLayerWipe => (
                "N 图任意角度空间裁剪与极简覆盖层 (N-Image Arbitrary-Angle Clip)",
                "支持平行条带、径向扇形与基准/目标比对三种几何模式；静止态仅显 1px 发丝线，悬停或拖拽分割线平滑淡入手柄与旋转环。",
            ),
            DemoKind::Marquee { snapping: false } => (
                "矩形框选 (Box Selection)",
                "在舞台空白处拖拽拉出框选矩形，中心点落在框内的节点将在释放时被选中。",
            ),
            DemoKind::Marquee { snapping: true } => (
                "智能对齐参考线 (Smart Guides)",
                "拖拽过程中，落入吸附阈值内的节点边缘与中心会自动发射水平与垂直对齐参考线。",
            ),
            DemoKind::Undo => (
                "撤销 / 重做历史时间线 (History Timeline)",
                "点击按钮推入新移动命令并测试撤销与重做，推入新命令时自动截断重做分支。",
            ),
            DemoKind::Springs { easing: false } => (
                "物理弹簧实验室 (Spring Lab)",
                "切换目标位置观察滑块收敛，刚度与阻尼作为物理参数实时调节，实时报告速度与过冲。",
            ),
            DemoKind::Springs { easing: true } => (
                "交互式三次贝塞尔曲线 (Cubic Easing)",
                "直接拖拽两个控制点手柄重塑缓动曲线，或通过右侧预设加载标准曲线。",
            ),
            DemoKind::CollapsiblePane => (
                "可折叠分栏与树箭头旋转 (Collapsible Pane & Tree Chevron)",
                "演练入场、展开、折叠、中途反相推挤过渡与树节点箭头 0°↔90° 平滑旋转，支持倍速与减弱动画切换。",
            ),
            DemoKind::IconMotionLink => (
                "图标交互微动效专题区入口 (Icon Motion)",
                "一键跳转至 Icons 页「Icon Motion」专题区，预览体验动效层级对照、慢放演示墙、50 行列表并发限流与重绘区域提示。",
            ),
            DemoKind::PresenceAndDynamicSplit => (
                "自动显隐 Presence、Overlay 退场与动态分栏",
                "演示双向 PopupSlide 退场与同键快速重开、模态内下拉原子 Z 序包络、分栏方向交叉淡出、dynamic_split_panes 动态增删重排、外部纹理 GhostPolicy 占位对比与五分类策略/抑制开关。",
            ),
            DemoKind::A11y { focus_rings: false } => (
                "无障碍语义树镜像 (Semantic Tree)",
                "点击左侧按钮切换焦点，右侧面板实时镜像导出的语义节点角色、名称与聚焦状态。",
            ),
            DemoKind::A11y { focus_rings: true } => (
                "无障碍焦点环 (Focus Rings)",
                "焦点环粗细与对比度均由主题令牌驱动，作为外扩描边圆角矩形绘制，绝不引起布局抖动。",
            ),
            DemoKind::Telemetry { graph: false } => (
                "运行时 KPI 仪表盘 (Runtime KPIs)",
                "当前帧实时计数器：帧耗时、FPS、图元总数、间接绘制调用、上传字节数与帧预算。",
            ),
            DemoKind::Telemetry { graph: true } => (
                "滚动帧耗时曲线图 (Frame Graph)",
                "带 16.7ms 预算参考线的实时滑动窗口图表，由真实帧历史数据与 Chart 发射器绘制。",
            ),
            DemoKind::About => (
                "关于本构建版本 (About This Build)",
                "Unbound UI 引擎级 Rust 图形界面工作区概览，以及实时生效的全局帧率上限控制器。",
            ),
            DemoKind::PinyinEngine => (
                "拼音与双拼运行时配置台 (Pinyin & Shuangpin Config)",
                "实时切换小鹤、自然码、微软、搜狗、紫光、智能ABC 六套双拼方案并联动全局搜索框。",
            ),
            DemoKind::Systems { mode: 0 } => (
                "21 个引擎核心子系统矩阵 (21 Engine Subsystems Matrix)",
                "工作区全部 21 个核心 crate 交互式目录，点击任意子系统磁贴可检视其分层、职责与红线指标。",
            ),
            DemoKind::Systems { mode: 1 } => (
                "6 阶段帧执行管线与场景差分 (Frame Pipeline & Scene Diff)",
                "从 Win32 原生输入、命中路由、Taffy 增量排版到恒定形状图元差分与 Vulkan 1.3 呈现。",
            ),
            DemoKind::Systems { mode: 2 } => (
                "Host-Guest ABI 与无头几何体检 (ABI & Headless Sanitizers)",
                "零依赖客体插件通过 #[repr(C)] ABI 发射节点，配合 5 项无头几何与对比度规则毫秒级自检。",
            ),
            DemoKind::Systems { .. } => (
                "托管系统托盘交互控台 (Managed System Tray Console)",
                "动态修改 Tooltip、切换图标源与状态、增删与勾选菜单项、开关关闭到托盘策略，并实时查看 TrayEvent 日志与心跳急救状态。",
            ),
            DemoKind::I18n { mode: 0 } => (
                "交互式 i18n 资源包与插值沙盒 (i18n Bundle & Interpolation)",
                "实时演练键值查找、{name} 占位符插值、单复数规则（.zero/.one/.other）与缺失键自动回退。",
            ),
            DemoKind::I18n { mode: 1 } => (
                "区域感知数字/日期格式化与 RTL 检视器 (Locale Formatting & RTL)",
                "对比不同区域（en-US / zh-CN / de-DE / ar-SA）下的千分位数字、日历日期与阅读方向。",
            ),
            DemoKind::I18n { .. } => (
                "三步接入原生 i18n 指南 (3-Step Integration Guide)",
                "手把手教你如何在自己的 Unbound UI 项目中注册双语词条、绑定语言切换与声明式渲染。",
            ),
            DemoKind::ParityReport => (
                "WinUI 3 像素对照矩阵 (WinUI 3 Pixel Parity)",
                "28 个用例逐像素比对：左为 WinUI 3 官方截图，中为本框架同边界渲染，右为 CIEDE2000 热力图；本页完全由框架自身绘制。",
            ),
            DemoKind::Backdrop => (
                "后景模式切换台 (Backdrop Mode Switcher)",
                "四条后景路径的运行时对照：选择 Auto / Native / SelfDrawn / Off，宿主在下一帧解析并更新实际生效模式。",
            ),
            DemoKind::TextRender => (
                "文本渲染管线控制台 (Text Render Pipeline Console)",
                "运行期切换光栅化后端、亚像素相位档位与距离场设置；底部状态栏实时呈现实际生效报告。",
            ),
            DemoKind::ThemeMatrix => (
                "全框架主题矩阵 (Full-Framework Theme Matrix)",
                "同屏展示四类语义表面、原生标准控件与悬浮玻璃组件，支持明暗/高对比度与关闭透明实色保护降级的实时联动。",
            ),
            DemoKind::ThemeMatrixTokens => (
                "无障碍与表面状态对照 (Accessibility & Surface Parity Matrix)",
                "并排校验浅色、深色、高对比度与关闭透明降级四态下的表面不透明度、模糊半径与查找表完整性。",
            ),
            DemoKind::Component { id } => (
                components::component_nav_label_localized(id, locale),
                components::component_description_localized(id, locale),
            ),
        }
    }
}

pub struct DemoCtx<'a, 'b> {
    pub canvas: &'a mut Canvas<'b>,
    pub state: &'a GalleryState,
    pub page: PageId,
    pub card: usize,
    pub rect: Rect,
    pub knobs: &'a [f32],
}

impl DemoCtx<'_, '_> {
    #[must_use]
    pub fn knob(&self, index: usize) -> f32 {
        self.knobs.get(index).copied().unwrap_or(0.0)
    }

    #[must_use]
    pub fn knob_on(&self, index: usize) -> bool {
        self.knob(index) > 0.5
    }

    #[must_use]
    pub fn part(&self, part: u16) -> u64 {
        crate::target::id(crate::target::Target::Demo(
            self.page.index() as u8,
            self.card as u8,
            part,
        ))
    }

    pub fn control(
        &mut self,
        part: u16,
        rect: Rect,
        role: accesskit::Role,
        label: &str,
        selected: bool,
    ) -> u64 {
        self.canvas.demo_control(
            self.page.index() as u8,
            self.card as u8,
            part,
            rect,
            role,
            label,
            selected,
        );
        self.part(part)
    }

    pub fn control_state(
        &mut self,
        part: u16,
        rect: Rect,
        role: accesskit::Role,
        label: &str,
        disabled: bool,
        selected: bool,
    ) -> u64 {
        let node = self.part(part);
        self.canvas.control(
            node,
            rect,
            role,
            label,
            if disabled {
                unbound_input::CursorKind::NotAllowed
            } else {
                unbound_input::CursorKind::Pointer
            },
            disabled,
            selected,
        );
        node
    }

    pub fn control_expandable(
        &mut self,
        part: u16,
        rect: Rect,
        role: accesskit::Role,
        label: &str,
        selected: bool,
        expanded: bool,
    ) -> u64 {
        self.canvas.demo_control_expandable(
            self.page.index() as u8,
            self.card as u8,
            part,
            rect,
            role,
            label,
            selected,
            expanded,
        );
        self.part(part)
    }
}

pub fn render_demo(ctx: &mut DemoCtx<'_, '_>, demo: DemoKind) {
    match demo {
        DemoKind::Hero => home::hero(ctx),
        DemoKind::CapabilityGrid => home::capability_grid(ctx),
        DemoKind::ControlIndex => home::control_index(ctx),
        DemoKind::Palette { compare } => design::palette(ctx, compare),
        DemoKind::Typography { scaling } => design::typography(ctx, scaling),
        DemoKind::ScriptMatrix => fonts::script_matrix(ctx),
        DemoKind::CurveInspector => fonts::curve_inspector(ctx),
        DemoKind::BidiSandbox => fonts::bidi_sandbox(ctx),
        DemoKind::Elevation { clipping } => design::elevation(ctx, clipping),
        DemoKind::Vector { shapes } => design::vector(ctx, shapes),
        DemoKind::Icons { section } => icons::draw_icons(ctx, section as u8),
        DemoKind::CornerSuperellipseLab => corners::superellipse_lab(ctx),
        DemoKind::CornerComponentWall => corners::component_wall(ctx),
        DemoKind::CornerFidelityLab => corners::fidelity_lab(ctx),
        DemoKind::Buttons { icons } => input::buttons(ctx, icons),
        DemoKind::Selection { segmented } => input::selection(ctx, segmented),
        DemoKind::Sliders { progress } => input::sliders(ctx, progress),
        DemoKind::TextField { selection } => input::text_field(ctx, selection),
        DemoKind::PinyinSandbox => input::pinyin_sandbox(ctx),
        DemoKind::ShortcutManager => input::shortcut_manager(ctx),
        DemoKind::Flex { box_model } => layout::flex(ctx, box_model),
        DemoKind::Overlays { tooltips } => layout::overlays(ctx, tooltips),
        DemoKind::ResizablePopups => layout::resizable_popups(ctx),
        DemoKind::DragDrop => layout::drag_drop(ctx),
        DemoKind::WorkspaceSpaces => layout::workspace_spaces(ctx),
        DemoKind::PanelStack => layout::panel_stack(ctx),
        DemoKind::VirtualList { metrics } => collections::virtual_list(ctx, metrics),
        DemoKind::AssetGrid => collections::asset_grid(ctx),
        DemoKind::Viewport { quadtree } => canvas::viewport(ctx, quadtree),
        DemoKind::MultiViewportStage { multi_source } => {
            canvas::multi_viewport_stage(ctx, multi_source)
        }
        DemoKind::MultiLayerWipe => canvas::multi_layer_wipe(ctx),
        DemoKind::Marquee { snapping } => canvas::marquee(ctx, snapping),
        DemoKind::Undo => canvas::undo(ctx),
        DemoKind::Springs { easing } => motion::springs(ctx, easing),
        DemoKind::CollapsiblePane => motion::collapsible_pane(ctx),
        DemoKind::IconMotionLink => motion::icon_motion_link(ctx),
        DemoKind::PresenceAndDynamicSplit => motion::presence_and_dynamic_split(ctx),
        DemoKind::A11y { focus_rings } => motion::a11y(ctx, focus_rings),
        DemoKind::Telemetry { graph } => motion::telemetry(ctx, graph),
        DemoKind::About => motion::about(ctx),
        DemoKind::PinyinEngine => motion::pinyin_engine(ctx),
        DemoKind::Systems { mode } => systems::systems(ctx, mode),
        DemoKind::I18n { mode } => i18n::i18n_demo(ctx, mode),
        DemoKind::ParityReport => parity_report::report(ctx),
        DemoKind::Backdrop => backdrop::backdrop(ctx),
        DemoKind::TextRender => text_render::text_render(ctx),
        DemoKind::ThemeMatrix => theme_lab::theme_matrix(ctx),
        DemoKind::ThemeMatrixTokens => theme_lab::theme_matrix_tokens(ctx),
        DemoKind::Component { id } => components::component(ctx, id),
    }
}
