//! 组件展厅：目录中的每个组件均由其真实发射器（emitter）绘制，并在侧边栏中一一列出。
//! lang-allow: bilingual widget catalog labels; Chinese is the zh-CN half
//!
//! 每张卡片驱动 [`unbound_widgets::catalog::emit_widget`]——与支撑 Stable Shape 探针的
//! 穷举式、无通配符匹配相同——因此表面、命中区域与语义节点全部来自真实的
//! `unbound-widgets` 发射器，绝非手绘替身。帧会将组件记录在 `Canvas::emitted_widgets` 中，
//! Showcase 覆盖率门禁读取该记录以证明目录已 100% 承载。
//!
//! [`showcase_entry_for_widget`]、[`SIDEBAR_COMPONENT_IDS`]、[`component_nav_label`] 与
//! [`COMPONENT_EXAMPLES`] 由同一份 ID 列表生成，因此无法在不加入侧边栏与展厅入口函数的前提下
//! 向 `WidgetCatalogId` 新增变体。下方的 `const` 断言在编译期将三者严格绑定到 `WidgetCatalogId::ALL`。

use unbound_math::Rect;
use unbound_widgets::WidgetCatalogId;
use unbound_widgets::catalog::{CatalogParams, emit_widget_with_shaper};

use super::{DemoCtx, DemoKind, ExampleDef, KnobSpec, PageInfo};
use crate::canvas::{AlignX, AlignY};

pub mod basic_input;
pub mod canvas_graph_and_devtools;
pub mod collections_and_data;
pub mod date_and_time;
pub mod dialogs_and_overlays;
pub mod install_artifacts_sandbox;
pub mod layout_and_containers;
pub mod menus_and_toolbars;
pub mod navigation;
pub mod status_media_and_scrolling;
pub mod text_and_form;
pub mod update_sandbox;

pub const COMPONENTS_INFO: PageInfo = PageInfo {
    title: "Component gallery",
    short: "All Components",
    description: "All 233 standard components, each listed in the sidebar and painted by its genuine unbound-widgets emitter with a real hit region, semantic node, and interactive knobs.",
    crates: &["unbound-widgets"],
    keywords: "component gallery catalog emitter coverage widget showcase every control tooltip",
};

const KNOBS_ACTION: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Variant", &["Primary", "Secondary", "Outline"], 0),
];

const KNOBS_NUMERIC: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::slider("Value", 0.0, 100.0, 5.0, 50.0, "%"),
];

const KNOBS_DATA: &[KnobSpec] = &[
    KnobSpec::toggle("Compact", false),
    KnobSpec::segmented("Density", &["Comfort", "Normal", "Dense"], 1),
];

const KNOBS_FEEDBACK: &[KnobSpec] = &[
    KnobSpec::segmented("Severity", &["Info", "Success", "Warning", "Error"], 0),
    KnobSpec::toggle("Show Icon", true),
];

const KNOBS_NAV: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Size", &["Small", "Medium", "Large"], 1),
];

const KNOBS_LAYOUT: &[KnobSpec] = &[
    KnobSpec::toggle("Bordered", true),
    KnobSpec::slider("Padding", 8.0, 32.0, 4.0, 16.0, "px"),
];

const KNOBS_INPUT: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("ReadOnly", false),
];

const KNOBS_VISUAL: &[KnobSpec] = &[
    KnobSpec::toggle("Active", true),
    KnobSpec::slider("Scale", 0.5, 2.0, 0.25, 1.0, "x"),
];

const KNOBS_CALENDAR: &[KnobSpec] = &[
    KnobSpec::segmented("SelectionMode", &["None", "Single", "Multiple", "Range"], 1),
    KnobSpec::segmented("DisplayMode", &["Month", "Year", "Decade"], 0),
    KnobSpec::segmented("FirstDayOfWeek", &["Sun", "Mon"], 0),
    KnobSpec::toggle("Today Highlight", true),
    KnobSpec::toggle("Blackout Dates", false),
];

/// 为任意组件目录变体获取非空的属性旋钮。
#[must_use]
pub const fn knobs_for_id(id: WidgetCatalogId) -> &'static [KnobSpec] {
    if let Some(k) = basic_input::knobs_for(id) {
        return k;
    }
    if let Some(k) = text_and_form::knobs_for(id) {
        return k;
    }
    if let Some(k) = date_and_time::knobs_for(id) {
        return k;
    }
    if let Some(k) = collections_and_data::knobs_for(id) {
        return k;
    }
    if let Some(k) = layout_and_containers::knobs_for(id) {
        return k;
    }
    if let Some(k) = navigation::knobs_for(id) {
        return k;
    }
    if let Some(k) = menus_and_toolbars::knobs_for(id) {
        return k;
    }
    if let Some(k) = dialogs_and_overlays::knobs_for(id) {
        return k;
    }
    if let Some(k) = status_media_and_scrolling::knobs_for(id) {
        return k;
    }
    if let Some(k) = canvas_graph_and_devtools::knobs_for(id) {
        return k;
    }
    match id {
        WidgetCatalogId::Button
        | WidgetCatalogId::SplitButton
        | WidgetCatalogId::ToggleButton
        | WidgetCatalogId::HyperlinkButton
        | WidgetCatalogId::RepeatButton
        | WidgetCatalogId::DropDownButton
        | WidgetCatalogId::ToggleSplitButton
        | WidgetCatalogId::InfoBadge
        | WidgetCatalogId::Chip
        | WidgetCatalogId::CheckBox
        | WidgetCatalogId::ToggleSwitch
        | WidgetCatalogId::RadioButton
        | WidgetCatalogId::SelectorBar
        | WidgetCatalogId::Stepper
        | WidgetCatalogId::RatingControl
        | WidgetCatalogId::TagInput
        | WidgetCatalogId::PinInput
        | WidgetCatalogId::CommandBarFlyout
        | WidgetCatalogId::AppBarButton
        | WidgetCatalogId::AppBarToggleButton
        | WidgetCatalogId::AppBarSeparator
        | WidgetCatalogId::RadioButtons
        | WidgetCatalogId::AppBarElementContainer => KNOBS_ACTION,

        WidgetCatalogId::ProgressBar
        | WidgetCatalogId::Slider
        | WidgetCatalogId::NumberBox
        | WidgetCatalogId::ProgressRing
        | WidgetCatalogId::AspectRatioBox
        | WidgetCatalogId::RefreshContainer
        | WidgetCatalogId::AnnotatedScrollBar
        | WidgetCatalogId::RangeSelector
        | WidgetCatalogId::RadialGauge
        | WidgetCatalogId::ImageCropper
        | WidgetCatalogId::PerformanceMonitor
        | WidgetCatalogId::TaskHud => KNOBS_NUMERIC,

        WidgetCatalogId::Table
        | WidgetCatalogId::TreeTable
        | WidgetCatalogId::DataGrid
        | WidgetCatalogId::Chart
        | WidgetCatalogId::CodeBlock
        | WidgetCatalogId::CodeEditor
        | WidgetCatalogId::Descriptions
        | WidgetCatalogId::TerminalView
        | WidgetCatalogId::Timeline
        | WidgetCatalogId::TimelineTrack
        | WidgetCatalogId::ListView
        | WidgetCatalogId::Masonry
        | WidgetCatalogId::VirtualMasonry
        | WidgetCatalogId::AvatarGroup
        | WidgetCatalogId::GenericDataTable
        | WidgetCatalogId::GridView
        | WidgetCatalogId::ListBox
        | WidgetCatalogId::ItemsView
        | WidgetCatalogId::OrbitView
        | WidgetCatalogId::BladeView
        | WidgetCatalogId::SwipeControl
        | WidgetCatalogId::PipelineView => KNOBS_DATA,

        WidgetCatalogId::InfoBar
        | WidgetCatalogId::AlertDialog
        | WidgetCatalogId::Banner
        | WidgetCatalogId::Popconfirm
        | WidgetCatalogId::Toast
        | WidgetCatalogId::ContentDialog
        | WidgetCatalogId::SplitView
        | WidgetCatalogId::Flyout
        | WidgetCatalogId::ToolTip
        | WidgetCatalogId::HoverCard
        | WidgetCatalogId::TeachingTip
        | WidgetCatalogId::Tour => KNOBS_FEEDBACK,

        WidgetCatalogId::BreadcrumbBar
        | WidgetCatalogId::NavigationView
        | WidgetCatalogId::PipsPager
        | WidgetCatalogId::Pivot
        | WidgetCatalogId::TabView
        | WidgetCatalogId::TreeView
        | WidgetCatalogId::MenuFlyout
        | WidgetCatalogId::MenuBar
        | WidgetCatalogId::ContextMenu
        | WidgetCatalogId::CommandPalette
        | WidgetCatalogId::CommandBar
        | WidgetCatalogId::CanvasToolbar
        | WidgetCatalogId::StatusBar
        | WidgetCatalogId::AddressBar
        | WidgetCatalogId::ShortcutBar
        | WidgetCatalogId::ShortcutManager
        | WidgetCatalogId::SplitMenuFlyoutItem
        | WidgetCatalogId::Frame
        | WidgetCatalogId::TitleBar => KNOBS_NAV,

        WidgetCatalogId::Containers
        | WidgetCatalogId::SplitPane
        | WidgetCatalogId::MultiSplit
        | WidgetCatalogId::Dock
        | WidgetCatalogId::ExpanderGroup
        | WidgetCatalogId::PanelStack
        | WidgetCatalogId::Expander
        | WidgetCatalogId::SettingsCard
        | WidgetCatalogId::SettingsExpander
        | WidgetCatalogId::EmptyState
        | WidgetCatalogId::Watermark
        | WidgetCatalogId::LoadingOverlay
        | WidgetCatalogId::NinePatch
        | WidgetCatalogId::StackPanel
        | WidgetCatalogId::Wrap
        | WidgetCatalogId::PropertyGrid
        | WidgetCatalogId::HeaderedContentControl
        | WidgetCatalogId::Grid
        | WidgetCatalogId::Canvas
        | WidgetCatalogId::RelativePanel
        | WidgetCatalogId::VariableSizedWrapGrid
        | WidgetCatalogId::Viewbox
        | WidgetCatalogId::ContentPresenter
        | WidgetCatalogId::TwoPaneView
        | WidgetCatalogId::Divider => KNOBS_LAYOUT,

        WidgetCatalogId::TextBox
        | WidgetCatalogId::TextBoxMultiline
        | WidgetCatalogId::PasswordBox
        | WidgetCatalogId::DatePicker
        | WidgetCatalogId::CalendarDatePicker
        | WidgetCatalogId::AutoSuggestBox
        | WidgetCatalogId::Cascader
        | WidgetCatalogId::ComboBoxEditable
        | WidgetCatalogId::DateRangePicker
        | WidgetCatalogId::TimePicker
        | WidgetCatalogId::HotkeyInput
        | WidgetCatalogId::ColorPicker
        | WidgetCatalogId::ColorSwatch
        | WidgetCatalogId::GradientEditor
        | WidgetCatalogId::CurveEditor
        | WidgetCatalogId::Form
        | WidgetCatalogId::Transfer
        | WidgetCatalogId::FileDrop
        | WidgetCatalogId::ComboBox
        | WidgetCatalogId::QueryBuilder
        | WidgetCatalogId::RichEditBox
        | WidgetCatalogId::SchemaForm => KNOBS_INPUT,

        WidgetCatalogId::NodeGraph
        | WidgetCatalogId::Minimap
        | WidgetCatalogId::Ruler
        | WidgetCatalogId::Gizmo
        | WidgetCatalogId::Image
        | WidgetCatalogId::FontIcon
        | WidgetCatalogId::Skeleton
        | WidgetCatalogId::FlipView
        | WidgetCatalogId::PersonPicture
        | WidgetCatalogId::RichTextBlock
        | WidgetCatalogId::RichTextLine
        | WidgetCatalogId::ScrollView
        | WidgetCatalogId::Overlay
        | WidgetCatalogId::HexView
        | WidgetCatalogId::PixelInspector
        | WidgetCatalogId::Viewport2D
        | WidgetCatalogId::CustomViewport
        | WidgetCatalogId::TextBlock
        | WidgetCatalogId::RichTextBlockOverflow
        | WidgetCatalogId::SymbolIcon
        | WidgetCatalogId::BitmapIcon
        | WidgetCatalogId::PathIcon
        | WidgetCatalogId::ImageIcon
        | WidgetCatalogId::ItemsControl
        | WidgetCatalogId::ItemsRepeater
        | WidgetCatalogId::SemanticZoom
        | WidgetCatalogId::ScrollViewer
        | WidgetCatalogId::ScrollPresenter
        | WidgetCatalogId::MediaTransportControls
        | WidgetCatalogId::MediaPlayerElement
        | WidgetCatalogId::AnimatedIcon
        | WidgetCatalogId::AnimatedVisualPlayer
        | WidgetCatalogId::ParallaxView
        | WidgetCatalogId::WebView2
        | WidgetCatalogId::CaptureElement
        | WidgetCatalogId::SwapChainPanel
        | WidgetCatalogId::AppWindow
        | WidgetCatalogId::MapControl
        | WidgetCatalogId::LottieVisualSource
        | WidgetCatalogId::InkCanvas
        | WidgetCatalogId::InkPresenter
        | WidgetCatalogId::TableViewWasdk
        | WidgetCatalogId::ChartWasdk
        | WidgetCatalogId::MarkdownTextBlock
        | WidgetCatalogId::UniformGrid
        | WidgetCatalogId::ConstrainedBox
        | WidgetCatalogId::DockPanel
        | WidgetCatalogId::SwitchPresenter
        | WidgetCatalogId::HeaderedItemsControl
        | WidgetCatalogId::HeaderedTreeView
        | WidgetCatalogId::PropertySizer
        | WidgetCatalogId::ContentSizer
        | WidgetCatalogId::ColorPickerButton
        | WidgetCatalogId::WrapLayout
        | WidgetCatalogId::StaggeredLayout
        | WidgetCatalogId::Segmented
        | WidgetCatalogId::LayoutTransformControl
        | WidgetCatalogId::MetadataControl
        | WidgetCatalogId::TabbedCommandBar
        | WidgetCatalogId::RichSuggestBox
        | WidgetCatalogId::DataTablePanel
        | WidgetCatalogId::CanvasLayout
        | WidgetCatalogId::StackedNotificationsBehavior
        | WidgetCatalogId::AttachedShadow
        | WidgetCatalogId::PipelineVisual
        | WidgetCatalogId::RadialGradientBrush
        | WidgetCatalogId::TransitionHelper
        | WidgetCatalogId::CameraPreview
        | WidgetCatalogId::RivePlayer
        | WidgetCatalogId::Eyedropper
        | WidgetCatalogId::MarqueeText
        | WidgetCatalogId::AdaptiveGridView
        | WidgetCatalogId::DropShadowPanel
        | WidgetCatalogId::HeaderedTextBlock
        | WidgetCatalogId::OpacityMaskView
        | WidgetCatalogId::DockLayout
        | WidgetCatalogId::UniformGridLayout
        | WidgetCatalogId::CanvasView
        | WidgetCatalogId::TokenView
        | WidgetCatalogId::ImageEx
        | WidgetCatalogId::TileControl
        | WidgetCatalogId::Shield
        | WidgetCatalogId::StepBarWizard
        | WidgetCatalogId::CheckBoxWithDescription
        | WidgetCatalogId::FlipSide
        | WidgetCatalogId::AnalogClock
        | WidgetCatalogId::Magnifier
        | WidgetCatalogId::ExcelColumnFilterTable
        | WidgetCatalogId::SplashScreen
        | WidgetCatalogId::ExpressionNumberBox
        | WidgetCatalogId::LiveChartsSuite
        | WidgetCatalogId::ShortcutKeyVisual
        | WidgetCatalogId::ShortcutHint
        | WidgetCatalogId::CornerPreview
        | WidgetCatalogId::CopyButton
        | WidgetCatalogId::WizardSteps
        | WidgetCatalogId::TransferStage => KNOBS_VISUAL,

        WidgetCatalogId::CalendarView => KNOBS_CALENDAR,
    }
}

/// 任意组件的惯用声明式 Unbound UI 代码。
#[must_use]
pub const fn declarative_code_for_id(id: WidgetCatalogId) -> &'static str {
    if let Some(c) = basic_input::code_for(id) {
        return c;
    }
    if let Some(c) = text_and_form::code_for(id) {
        return c;
    }
    if let Some(c) = date_and_time::code_for(id) {
        return c;
    }
    if let Some(c) = collections_and_data::code_for(id) {
        return c;
    }
    if let Some(c) = layout_and_containers::code_for(id) {
        return c;
    }
    if let Some(c) = navigation::code_for(id) {
        return c;
    }
    if let Some(c) = menus_and_toolbars::code_for(id) {
        return c;
    }
    if let Some(c) = dialogs_and_overlays::code_for(id) {
        return c;
    }
    if let Some(c) = status_media_and_scrolling::code_for(id) {
        return c;
    }
    if let Some(c) = canvas_graph_and_devtools::code_for(id) {
        return c;
    }
    match id {
        WidgetCatalogId::ExpanderGroup => {
            "view.accordion(ui_key!(\"acc\"), AccordionDesc::new(rect, sections));"
        }
        WidgetCatalogId::InfoBar => {
            "view.alert(ui_key!(\"alt\"), AlertDesc::message(\"Notice\").severity(Severity::Info));"
        }
        WidgetCatalogId::AlertDialog => {
            "view.add(ui_key!(\"dlg\"), AlertDialogDesc::new(rect, \"Confirm Action\"));"
        }
        WidgetCatalogId::AspectRatioBox => {
            "view.add(ui_key!(\"box\"), AspectRatioBoxDesc::new(rect, 16.0 / 9.0));"
        }
        WidgetCatalogId::AutoSuggestBox => {
            "view.add(ui_key!(\"ac\"), AutoCompleteDesc::new(rect, suggestions));"
        }
        WidgetCatalogId::PersonPicture => {
            "view.add(ui_key!(\"ava\"), AvatarDesc::initials(rect, \"JD\"));"
        }
        WidgetCatalogId::AvatarGroup => {
            "view.add(ui_key!(\"grp\"), AvatarGroupDesc::new(rect, avatars));"
        }
        WidgetCatalogId::InfoBadge => "view.badge(ui_key!(\"bdg\"), BadgeDesc::label(\"New\"));",
        WidgetCatalogId::Banner => {
            "view.add(ui_key!(\"bnr\"), BannerDesc::new(rect, \"System Banner\"));"
        }
        WidgetCatalogId::BreadcrumbBar => {
            "view.add(ui_key!(\"bc\"), BreadcrumbDesc::new(rect, crumbs));"
        }
        WidgetCatalogId::Button => {
            "view.button(ui_key!(\"btn\"), ButtonDesc::label(\"Click Me\").variant(ButtonVariant::Primary));"
        }
        WidgetCatalogId::HyperlinkButton => {
            "view.add(ui_key!(\"link\"), HyperlinkButtonDesc::new(rect, \"Open docs\"));"
        }
        WidgetCatalogId::RepeatButton => {
            "view.add(ui_key!(\"rep\"), RepeatButtonDesc::new(rect, \"Repeat\"));"
        }
        WidgetCatalogId::DropDownButton => {
            "view.add(ui_key!(\"ddb\"), DropDownButtonDesc::new(rect, \"Options\"));"
        }
        WidgetCatalogId::ToggleSplitButton => {
            "view.add(ui_key!(\"tsb\"), ToggleSplitButtonDesc::new(rect, \"Bold\"));"
        }
        WidgetCatalogId::CanvasToolbar => {
            "view.add(ui_key!(\"tb\"), CanvasToolbarDesc::new(rect));"
        }
        WidgetCatalogId::FlipView => "view.add(ui_key!(\"car\"), CarouselDesc::new(rect, slides));",
        WidgetCatalogId::Cascader => "view.add(ui_key!(\"cas\"), CascaderDesc::new(rect, tree));",
        WidgetCatalogId::Chart => "view.add(ui_key!(\"chr\"), ChartDesc::new(rect, series));",
        WidgetCatalogId::CheckBox => {
            "view.checkbox(ui_key!(\"chk\"), CheckboxDesc::labeled(\"Accept terms\", true));"
        }
        WidgetCatalogId::Chip => "view.badge(ui_key!(\"chp\"), BadgeDesc::label(\"Filter\"));",
        WidgetCatalogId::CodeBlock => {
            "view.add(ui_key!(\"cb\"), CodeBlockDesc::new(rect, code, \"rust\"));"
        }
        WidgetCatalogId::CodeEditor => {
            "view.add(ui_key!(\"ce\"), CodeEditorDesc::new(rect, buffer));"
        }
        WidgetCatalogId::Expander => {
            "view.add(ui_key!(\"col\"), CollapsibleDesc::new(rect, \"Details\"));"
        }
        WidgetCatalogId::SettingsCard => {
            "view.add(ui_key!(\"sc\"), SettingsCardDesc::new(rect, \"SettingsCard\"));"
        }
        WidgetCatalogId::SettingsExpander => {
            "view.add(ui_key!(\"se\"), SettingsExpanderDesc::new(rect, \"SettingsExpander\"));"
        }
        WidgetCatalogId::ColorPicker => "view.add(ui_key!(\"cp\"), ColorPickerDesc::new(rect));",
        WidgetCatalogId::ColorSwatch => {
            "view.color_swatch(ui_key!(\"csw\"), ColorSwatchDesc::swatch(Token::accent_swatch(0), \"Accent\"));"
        }
        WidgetCatalogId::ComboBoxEditable => {
            "view.add(ui_key!(\"cmb\"), ComboboxDesc::new(rect, items));"
        }
        WidgetCatalogId::CommandPalette => {
            "view.add(ui_key!(\"cmd\"), CommandPaletteDesc::new(rect));"
        }
        WidgetCatalogId::Containers => {
            "view.card(ui_key!(\"crd\"), CardDesc::default(), |card| { /* content */ });"
        }
        WidgetCatalogId::ContextMenu => {
            "view.add(ui_key!(\"ctx\"), ContextMenuDesc::new(rect, menu));"
        }
        WidgetCatalogId::CurveEditor => "view.add(ui_key!(\"crv\"), CurveEditorDesc::new(rect));",
        WidgetCatalogId::DataGrid => {
            "view.add(ui_key!(\"dg\"), DataGridDesc::new(rect, grid_model));"
        }
        WidgetCatalogId::CalendarView => "view.add(ui_key!(\"dp\"), DatePickerDesc::new(rect));",
        WidgetCatalogId::DatePicker => {
            "view.add(ui_key!(\"dpw\"), DatePickerWheelDesc::new(rect, date));"
        }
        WidgetCatalogId::CalendarDatePicker => {
            "view.add(ui_key!(\"cdp\"), CalendarDatePickerDesc::new(rect, date));"
        }
        WidgetCatalogId::DateRangePicker => {
            "view.add(ui_key!(\"drp\"), DateRangePickerDesc::new(rect));"
        }
        WidgetCatalogId::Descriptions => {
            "view.descriptions(ui_key!(\"desc\"), DescriptionsDesc::new(rect, items));"
        }
        WidgetCatalogId::Divider => "view.divider(ui_key!(\"div\"), DividerDesc::rule());",
        WidgetCatalogId::Dock => "view.add(ui_key!(\"dck\"), DockDesc::new(rect, dock_tree));",
        WidgetCatalogId::SplitView => {
            "view.add(ui_key!(\"drw\"), DrawerDesc::new(rect, DrawerSide::Right));"
        }
        WidgetCatalogId::EmptyState => {
            "view.add(ui_key!(\"emp\"), EmptyStateDesc::new(rect, \"No Items\"));"
        }
        WidgetCatalogId::FileDrop => "view.add(ui_key!(\"fd\"), FileDropDesc::new(rect));",
        WidgetCatalogId::Form => "view.add(ui_key!(\"frm\"), FormDesc::new(rect, fields));",
        WidgetCatalogId::Gizmo => "view.add(ui_key!(\"gz\"), GizmoDesc::new(rect));",
        WidgetCatalogId::GradientEditor => {
            "view.add(ui_key!(\"ge\"), GradientEditorDesc::new(rect));"
        }
        WidgetCatalogId::HotkeyInput => "view.add(ui_key!(\"hk\"), HotkeyInputDesc::new(rect));",
        WidgetCatalogId::HoverCard => "view.add(ui_key!(\"hc\"), HoverCardDesc::new(rect));",
        WidgetCatalogId::FontIcon => {
            "let desc = FontIconDesc::new(rect, \"\\u{E71D}\").with_fallback(FluentIcon::AllApps);"
        }
        WidgetCatalogId::Image => "view.add(ui_key!(\"img\"), ImageDesc::new(rect, asset_id));",
        WidgetCatalogId::LoadingOverlay => {
            "view.add(ui_key!(\"lo\"), LoadingOverlayDesc::new(rect));"
        }
        WidgetCatalogId::Masonry => "view.add(ui_key!(\"msn\"), MasonryDesc::new(rect, items));",
        WidgetCatalogId::MenuFlyout => "view.add(ui_key!(\"mnu\"), MenuDesc::new(rect, items));",
        WidgetCatalogId::MenuBar => "view.add(ui_key!(\"mb\"), MenuBarDesc::new(rect, menus));",
        WidgetCatalogId::Minimap => "view.add(ui_key!(\"mm\"), MinimapDesc::new(rect));",
        WidgetCatalogId::ContentDialog => {
            "view.add(ui_key!(\"mdl\"), ModalDesc::new(rect, \"Modal Dialog\"));"
        }
        WidgetCatalogId::MultiSplit => {
            "view.multi_split(ui_key!(\"msplit\"), MultiSplitDesc::new(rect, panes));"
        }
        WidgetCatalogId::NinePatch => {
            "view.add(ui_key!(\"np\"), NinePatchDesc::new(rect, asset_id));"
        }
        WidgetCatalogId::NodeGraph => "view.add(ui_key!(\"ng\"), NodeGraphDesc::new(rect, graph));",
        WidgetCatalogId::NumberBox => {
            "view.add(ui_key!(\"ni\"), NumberInputDesc::new(rect).min(0.0).max(100.0));"
        }
        WidgetCatalogId::Overlay => "view.add(ui_key!(\"ov\"), OverlayDesc::new(rect));",
        WidgetCatalogId::PipsPager => {
            "view.add(ui_key!(\"pg\"), PaginationDesc::new(rect, 100).page_size(10));"
        }
        WidgetCatalogId::PinInput => "view.add(ui_key!(\"pin\"), PinInputDesc::new(rect, 6));",
        WidgetCatalogId::Popconfirm => {
            "view.add(ui_key!(\"pcf\"), PopconfirmDesc::new(rect, \"Delete item?\"));"
        }
        WidgetCatalogId::Flyout => "view.add(ui_key!(\"pop\"), PopoverDesc::new(rect));",
        WidgetCatalogId::ProgressBar => "view.progress(ui_key!(\"prg\"), ProgressDesc::bar(0.75));",
        WidgetCatalogId::PropertyGrid => {
            "view.add(ui_key!(\"pgd\"), PropertyGridDesc::new(rect, props));"
        }
        WidgetCatalogId::RadioButton => {
            "view.add(ui_key!(\"rad\"), RadioGroupDesc::new(rect, options));"
        }
        WidgetCatalogId::RatingControl => {
            "view.add(ui_key!(\"rtg\"), RatingDesc::new(rect, 5).value(4.5));"
        }
        WidgetCatalogId::RichTextBlock => {
            "view.add(ui_key!(\"rt\"), RichTextDesc::new(rect, markdown));"
        }
        WidgetCatalogId::RichTextLine => {
            "view.rich_text_line_mono(ui_key!(\"rtl\"), code, spans, 13.0);"
        }
        WidgetCatalogId::Ruler => "view.add(ui_key!(\"rlr\"), RulerDesc::new(rect));",
        WidgetCatalogId::ScrollView => {
            "view.scroll_view(ui_key!(\"sc\"), true, |ui| { /* content */ });"
        }
        WidgetCatalogId::SelectorBar => {
            "view.add(ui_key!(\"seg\"), SegmentedDesc::new(rect, options));"
        }
        WidgetCatalogId::ComboBox => {
            "view.select(ui_key!(\"sel\"), SelectDesc::options(&[\"A\", \"B\"]).selected(0));"
        }
        WidgetCatalogId::Skeleton => "view.add(ui_key!(\"skl\"), SkeletonDesc::new(rect));",
        WidgetCatalogId::Slider => {
            "view.slider(ui_key!(\"sld\"), SliderDesc::range(0.0..=100.0).value(50.0));"
        }
        WidgetCatalogId::ProgressRing => "view.add(ui_key!(\"spn\"), SpinnerDesc::new(rect));",
        WidgetCatalogId::SplitButton => {
            "view.split_button(ui_key!(\"sbtn\"), SplitButtonDesc::new(rect, \"Run\", \"Build & Run\"));"
        }
        WidgetCatalogId::SplitPane => {
            "view.split_pane(ui_key!(\"sp\"), true, |left| {}, |right| {});"
        }
        WidgetCatalogId::StackPanel => "view.add(ui_key!(\"stk\"), StackDesc::new(rect));",
        WidgetCatalogId::StatusBar => {
            "view.add(ui_key!(\"sb\"), StatusBarDesc::new(rect, segments));"
        }
        WidgetCatalogId::Stepper => "view.add(ui_key!(\"stp\"), StepperDesc::new(rect, steps));",
        WidgetCatalogId::ToggleSwitch => "view.switch(ui_key!(\"sw\"), SwitchDesc::on(true));",
        WidgetCatalogId::Table => {
            "view.table(ui_key!(\"tbl\"), TableDesc::columns(cols).rows(rows));"
        }
        WidgetCatalogId::TabView => "view.add(ui_key!(\"tb\"), TabsDesc::new(rect, tabs));",
        WidgetCatalogId::TagInput => "view.add(ui_key!(\"tag\"), TagInputDesc::new(rect, tags));",
        WidgetCatalogId::TerminalView => {
            "view.terminal_view(ui_key!(\"term\"), TerminalViewDesc::new(rect, lines));"
        }
        WidgetCatalogId::TextBoxMultiline => "view.add(ui_key!(\"ta\"), TextAreaDesc::new(rect));",
        WidgetCatalogId::TextBox => {
            "view.text_input(ui_key!(\"txt\"), TextInputDesc::text(\"\").placeholder(\"Search...\"));"
        }
        WidgetCatalogId::PasswordBox => {
            "view.add(ui_key!(\"pwd\"), PasswordBoxDesc::new(rect, \"Password\"));"
        }
        WidgetCatalogId::TimePicker => "view.add(ui_key!(\"tp\"), TimePickerDesc::new(rect));",
        WidgetCatalogId::Timeline => "view.add(ui_key!(\"tl\"), TimelineDesc::new(rect, events));",
        WidgetCatalogId::TimelineTrack => {
            "view.add(ui_key!(\"tlt\"), TimelineTrackDesc::new(rect));"
        }
        WidgetCatalogId::Toast => {
            "view.toast(ui_key!(\"tst\"), ToastEntry::new(1, \"Workspace saved\", Severity::Success));"
        }
        WidgetCatalogId::ToggleButton => {
            "view.toggle_button(ui_key!(\"tbtn\"), ToggleButtonDesc::new(rect, \"Pin\", true));"
        }
        WidgetCatalogId::CommandBar => "view.add(ui_key!(\"tbr\"), ToolbarDesc::new(rect, tools));",
        WidgetCatalogId::ToolTip => {
            "view.tooltip(ui_key!(\"ttp\"), TooltipDesc::labeled(anchor, viewport, \"Auto-flipping hint\"));"
        }
        WidgetCatalogId::Tour => "view.add(ui_key!(\"tur\"), TourDesc::new(rect, step));",
        WidgetCatalogId::Transfer => "view.add(ui_key!(\"tr\"), TransferDesc::new(rect, items));",
        WidgetCatalogId::TreeTable => {
            "view.tree_table(ui_key!(\"ttbl\"), TreeTableDesc::new(rect, rows));"
        }
        WidgetCatalogId::TreeView => {
            "view.add(ui_key!(\"tv\"), TreeViewDesc::new(rect, tree_nodes));"
        }
        WidgetCatalogId::ListView => "view.add(ui_key!(\"vv\"), VirtualViewsDesc::new(rect));",
        WidgetCatalogId::VirtualMasonry => {
            "view.virtual_masonry(ui_key!(\"vm\"), VirtualMasonryDesc::new(rect, 4, 1000));"
        }
        WidgetCatalogId::Watermark => {
            "view.add(ui_key!(\"wm\"), WatermarkDesc::new(rect, \"CONFIDENTIAL\"));"
        }
        WidgetCatalogId::Wrap => "view.add(ui_key!(\"wrp\"), WrapDesc::new(rect));",
        WidgetCatalogId::AddressBar => {
            "view.add(ui_key!(\"addr\"), AddressBarDesc::new(rect, segments));"
        }
        WidgetCatalogId::GenericDataTable => {
            "view.add(ui_key!(\"gdt\"), GenericDataTableDesc::new(rect, cols, 6));"
        }
        WidgetCatalogId::PipelineView => {
            "view.add(ui_key!(\"pipe\"), PipelineViewDesc::new(rect, stages));"
        }
        WidgetCatalogId::Pivot => {
            "view.add(ui_key!(\"pivot\"), PivotDesc::new(rect, &[\"Overview\", \"Activity\", \"Settings\"]).with_selected(0));"
        }
        WidgetCatalogId::QueryBuilder => {
            "view.add(ui_key!(\"qb\"), QueryBuilderDesc::new(rect, QueryCombinator::And, rules));"
        }
        WidgetCatalogId::SchemaForm => {
            "view.add(ui_key!(\"sf\"), SchemaFormDesc::new(rect, fields));"
        }
        WidgetCatalogId::ShortcutBar => {
            "view.add(ui_key!(\"scb\"), ShortcutBarDesc::new(rect, entries));"
        }
        WidgetCatalogId::ShortcutManager => {
            "emit_shortcut_manager(node, &desc, &mgr, &reg, &ov, ctrl, text_ctx);"
        }
        WidgetCatalogId::NavigationView => {
            "view.add(ui_key!(\"nav\"), NavigationViewDesc::new(rect, menu_items));"
        }
        WidgetCatalogId::PerformanceMonitor => {
            "view.performance_monitor(ui_key!(\"perf\"), PerformanceMonitorDesc::embedded(rect, snapshot));"
        }
        WidgetCatalogId::TaskHud => "view.add(ui_key!(\"hud\"), TaskHudDesc::new(rect, tasks));",
        WidgetCatalogId::RichEditBox => {
            "view.add(ui_key!(\"reb\"), RichEditBoxDesc::new(rect, \"Document\"));"
        }
        WidgetCatalogId::GridView => {
            "view.add(ui_key!(\"gv\"), GridViewDesc::new(rect, 3, 2).selected(0));"
        }
        WidgetCatalogId::ListBox => {
            "view.add(ui_key!(\"lb\"), ListBoxDesc::new(rect, items).selected(0));"
        }
        WidgetCatalogId::CommandBarFlyout => {
            "view.add(ui_key!(\"cbf\"), CommandBarFlyoutDesc::new(rect));"
        }
        WidgetCatalogId::AppBarButton => {
            "view.add(ui_key!(\"abb\"), AppBarButtonDesc::new(rect, \"Add\"));"
        }
        WidgetCatalogId::AppBarToggleButton => {
            "view.add(ui_key!(\"atb\"), AppBarToggleButtonDesc::new(rect, \"Bold\", true));"
        }
        WidgetCatalogId::AppBarSeparator => {
            "view.add(ui_key!(\"abs\"), AppBarSeparatorDesc::vertical(rect));"
        }
        WidgetCatalogId::SwipeControl => {
            "view.add(ui_key!(\"swp\"), SwipeControlDesc::new(rect).with_left(\"Delete\"));"
        }
        WidgetCatalogId::RefreshContainer => {
            "view.add(ui_key!(\"rfc\"), RefreshContainerDesc::new(rect).pull(0.6));"
        }
        WidgetCatalogId::TeachingTip => {
            "view.add(ui_key!(\"tip\"), TeachingTipDesc::new(rect, \"Title\", \"Body\"));"
        }
        WidgetCatalogId::AnnotatedScrollBar => {
            "view.add(ui_key!(\"asb\"), AnnotatedScrollBarDesc::new(rect).thumb(0.5));"
        }
        WidgetCatalogId::ItemsView => {
            "view.add(ui_key!(\"iv\"), ItemsViewDesc::new(rect, 6).grid(3));"
        }
        WidgetCatalogId::RangeSelector => {
            "view.add(ui_key!(\"rng\"), RangeSelectorDesc::new(rect, 0.0, 100.0).with_range(20.0, 80.0));"
        }
        WidgetCatalogId::RadialGauge => {
            "view.add(ui_key!(\"rg\"), RadialGaugeDesc::new(rect).value_norm(0.65));"
        }
        WidgetCatalogId::OrbitView => {
            "view.add(ui_key!(\"orb\"), OrbitViewDesc::new(rect).with_nodes(6));"
        }
        WidgetCatalogId::BladeView => {
            "view.add(ui_key!(\"blv\"), BladeViewDesc::new(rect).with_blades(3));"
        }
        WidgetCatalogId::HeaderedContentControl => {
            "view.add(ui_key!(\"hcc\"), HeaderedContentDesc::new(rect, \"Appearance\"));"
        }
        WidgetCatalogId::ImageCropper => {
            "view.add(ui_key!(\"crop\"), ImageCropperDesc::new(rect));"
        }
        WidgetCatalogId::HexView => {
            "view.add(ui_key!(\"hex\"), HexViewDesc::from_bytes(rect, &bytes[..]));"
        }
        WidgetCatalogId::PixelInspector => {
            "emit_pixel_inspector(node, &PixelInspectorDesc::new(rect), state);"
        }
        WidgetCatalogId::Viewport2D => {
            "emit_viewport_2d(node, &Viewport2DDesc::new(rect), false, state);"
        }
        WidgetCatalogId::CustomViewport => {
            "view.custom_viewport(ui_key!(\"custom_vp\"), CustomViewportDesc::new(id));"
        }
        WidgetCatalogId::Grid => "view.add(ui_key!(\"grid\"), GridDesc::new(rect, 3, 2));",
        WidgetCatalogId::Canvas => "view.add(ui_key!(\"cnv\"), CanvasDesc::new(rect));",
        WidgetCatalogId::RelativePanel => {
            "view.add(ui_key!(\"rp\"), RelativePanelDesc::new(rect));"
        }
        WidgetCatalogId::VariableSizedWrapGrid => {
            "view.add(ui_key!(\"vswg\"), VariableSizedWrapGridDesc::new(rect));"
        }
        WidgetCatalogId::Viewbox => "view.add(ui_key!(\"vb\"), ViewboxDesc::new(rect));",
        WidgetCatalogId::ContentPresenter => {
            "view.add(ui_key!(\"cp\"), ContentPresenterDesc::new(rect, \"Content\"));"
        }
        WidgetCatalogId::TwoPaneView => "view.add(ui_key!(\"tpv\"), TwoPaneViewDesc::new(rect));",
        WidgetCatalogId::TextBlock => {
            "view.add(ui_key!(\"txb\"), TextBlockDesc::new(rect, \"Hello, Unbound UI\"));"
        }
        WidgetCatalogId::RichTextBlockOverflow => {
            "view.add(ui_key!(\"rtbo\"), RichTextBlockOverflowDesc::new(rect));"
        }
        WidgetCatalogId::RadioButtons => {
            "view.add(ui_key!(\"rbs\"), RadioButtonsDesc::new(rect, \"Options\", items));"
        }
        WidgetCatalogId::AppBarElementContainer => {
            "view.add(ui_key!(\"abec\"), AppBarElementContainerDesc::new(rect));"
        }
        WidgetCatalogId::SymbolIcon => {
            "view.add(ui_key!(\"sym\"), SymbolIconDesc::new(rect, Symbol::Favorite));"
        }
        WidgetCatalogId::BitmapIcon => {
            "view.add(ui_key!(\"bmp\"), BitmapIconDesc::new(rect, bitmap_uri));"
        }
        WidgetCatalogId::PathIcon => "view.add(ui_key!(\"path\"), PathIconDesc::new(rect, path));",
        WidgetCatalogId::ImageIcon => {
            "view.add(ui_key!(\"imic\"), ImageIconDesc::new(rect, image_source));"
        }
        WidgetCatalogId::SplitMenuFlyoutItem => {
            "view.add(ui_key!(\"smfi\"), SplitMenuFlyoutItemDesc::new(rect, \"Save As\"));"
        }
        WidgetCatalogId::ItemsControl => {
            "view.add(ui_key!(\"ic\"), ItemsControlDesc::default_parity(rect));"
        }
        WidgetCatalogId::ItemsRepeater => {
            "view.add(ui_key!(\"ir\"), ItemsRepeaterDesc::default_parity(rect));"
        }
        WidgetCatalogId::SemanticZoom => {
            "view.add(ui_key!(\"sz\"), SemanticZoomDesc::default_parity(rect));"
        }
        WidgetCatalogId::ScrollViewer => {
            "view.add(ui_key!(\"sv\"), ScrollViewerDesc::default_parity(rect));"
        }
        WidgetCatalogId::ScrollPresenter => {
            "view.add(ui_key!(\"sp\"), ScrollPresenterDesc::default_parity(rect));"
        }
        WidgetCatalogId::Frame => "view.add(ui_key!(\"fr\"), FrameDesc::default_parity(rect));",
        WidgetCatalogId::TitleBar => {
            "view.add(ui_key!(\"tb\"), TitleBarWidgetDesc::default_parity(rect));"
        }
        WidgetCatalogId::MediaTransportControls => {
            "view.add(ui_key!(\"mtc\"), MediaTransportControlsDesc::new(rect));"
        }
        WidgetCatalogId::MediaPlayerElement => {
            "view.add(ui_key!(\"mpe\"), MediaPlayerElementDesc::default_parity(rect));"
        }
        WidgetCatalogId::AnimatedIcon => {
            "view.add(ui_key!(\"ai\"), AnimatedIconDesc::default_parity(rect));"
        }
        WidgetCatalogId::AnimatedVisualPlayer => {
            "view.add(ui_key!(\"avp\"), AnimatedVisualPlayerDesc::default_parity(rect));"
        }
        WidgetCatalogId::ParallaxView => {
            "view.add(ui_key!(\"pv\"), ParallaxViewDesc::default_parity(rect));"
        }
        WidgetCatalogId::WebView2 => {
            "view.add(ui_key!(\"wv2\"), WebView2Desc::default_parity(rect));"
        }
        WidgetCatalogId::CaptureElement => {
            "view.add(ui_key!(\"ce\"), CaptureElementDesc::default_parity(rect));"
        }
        WidgetCatalogId::SwapChainPanel => {
            "view.add(ui_key!(\"scp\"), SwapChainPanelDesc::default_parity(rect));"
        }
        WidgetCatalogId::AppWindow => {
            "view.add(ui_key!(\"aw\"), AppWindowDesc::default_parity(rect));"
        }
        WidgetCatalogId::MapControl => {
            "view.add(ui_key!(\"mc\"), MapControlDesc::default_parity(rect));"
        }
        WidgetCatalogId::LottieVisualSource => {
            "view.add(ui_key!(\"lvs\"), LottieVisualSourceDesc::default_parity(rect));"
        }
        WidgetCatalogId::InkCanvas => {
            "view.add(ui_key!(\"inkc\"), InkCanvasDesc::default_parity(rect));"
        }
        WidgetCatalogId::InkPresenter => {
            "view.add(ui_key!(\"inkp\"), InkPresenterDesc::default_parity(rect));"
        }
        WidgetCatalogId::TableViewWasdk => {
            "view.add(ui_key!(\"tvw\"), TableViewWasdkDesc::default_parity(rect));"
        }
        WidgetCatalogId::ChartWasdk => {
            "view.add(ui_key!(\"chw\"), ChartWasdkDesc::default_parity(rect));"
        }
        WidgetCatalogId::MarkdownTextBlock => {
            "view.add(ui_key!(\"md\"), MarkdownTextBlockDesc::new(rect));"
        }
        WidgetCatalogId::UniformGrid => {
            "view.add(ui_key!(\"ugrid\"), UniformGridDesc::default_parity(rect));"
        }
        WidgetCatalogId::ConstrainedBox => {
            "view.add(ui_key!(\"cbox\"), ConstrainedBoxDesc::default_parity(rect));"
        }
        WidgetCatalogId::DockPanel => {
            "view.add(ui_key!(\"dock\"), DockPanelDesc::default_parity(rect));"
        }
        WidgetCatalogId::SwitchPresenter => {
            "view.add(ui_key!(\"swp\"), SwitchPresenterDesc::default_parity(rect));"
        }
        WidgetCatalogId::HeaderedItemsControl => {
            "view.add(ui_key!(\"hic\"), HeaderedItemsControlDesc::default_parity(rect));"
        }
        WidgetCatalogId::HeaderedTreeView => {
            "view.add(ui_key!(\"htv\"), HeaderedTreeViewDesc::default_parity(rect));"
        }
        WidgetCatalogId::PropertySizer => {
            "view.add(ui_key!(\"psizer\"), PropertySizerDesc::default_parity(rect));"
        }
        WidgetCatalogId::ContentSizer => {
            "view.add(ui_key!(\"csizer\"), ContentSizerDesc::default_parity(rect));"
        }
        WidgetCatalogId::ColorPickerButton => {
            "view.add(ui_key!(\"cpbtn\"), ColorPickerButtonDesc::default_parity(rect));"
        }
        WidgetCatalogId::WrapLayout => {
            "view.add(ui_key!(\"wlay\"), WrapLayoutDesc::default_parity(rect));"
        }
        WidgetCatalogId::StaggeredLayout => {
            "view.add(ui_key!(\"slay\"), StaggeredLayoutDesc::default_parity(rect));"
        }
        WidgetCatalogId::Segmented => {
            "view.add(ui_key!(\"segm\"), SegmentedDesc::default_parity(rect));"
        }
        WidgetCatalogId::LayoutTransformControl => {
            "view.add(ui_key!(\"ltc\"), LayoutTransformControlDesc::default_parity(rect));"
        }
        WidgetCatalogId::MetadataControl => {
            "view.add(ui_key!(\"meta\"), MetadataControlDesc::default_parity(rect));"
        }
        WidgetCatalogId::TabbedCommandBar => {
            "view.add(ui_key!(\"tcb\"), TabbedCommandBarDesc::default_parity(rect));"
        }
        WidgetCatalogId::RichSuggestBox => {
            "view.add(ui_key!(\"rsb\"), RichSuggestBoxDesc::default_parity(rect));"
        }
        WidgetCatalogId::DataTablePanel => {
            "view.add(ui_key!(\"dtp\"), DataTablePanelDesc::default_parity(rect));"
        }
        WidgetCatalogId::CanvasLayout => {
            "view.add(ui_key!(\"clay\"), CanvasLayoutDesc::default_parity(rect));"
        }
        WidgetCatalogId::StackedNotificationsBehavior => {
            "view.add(ui_key!(\"snb\"), StackedNotificationsBehaviorDesc::default_parity(rect));"
        }
        WidgetCatalogId::AttachedShadow => {
            "view.add(ui_key!(\"ashd\"), AttachedShadowDesc::default_parity(rect));"
        }
        WidgetCatalogId::PipelineVisual => {
            "view.add(ui_key!(\"pvis\"), PipelineVisualDesc::default_parity(rect));"
        }
        WidgetCatalogId::RadialGradientBrush => {
            "view.add(ui_key!(\"rgb\"), RadialGradientBrushDesc::default_parity(rect));"
        }
        WidgetCatalogId::TransitionHelper => {
            "view.add(ui_key!(\"thlp\"), TransitionHelperDesc::default_parity(rect));"
        }
        WidgetCatalogId::CameraPreview => {
            "view.add(ui_key!(\"cam\"), CameraPreviewDesc::default_parity(rect));"
        }
        WidgetCatalogId::RivePlayer => {
            "view.add(ui_key!(\"rive\"), RivePlayerDesc::default_parity(rect));"
        }
        WidgetCatalogId::Eyedropper => {
            "view.add(ui_key!(\"eye\"), EyedropperDesc::default_parity(rect));"
        }
        WidgetCatalogId::MarqueeText => {
            "view.add(ui_key!(\"mrq\"), MarqueeTextDesc::default_parity(rect));"
        }
        WidgetCatalogId::AdaptiveGridView => {
            "view.add(ui_key!(\"agv\"), AdaptiveGridViewDesc::default_parity(rect));"
        }
        WidgetCatalogId::DropShadowPanel => {
            "view.add(ui_key!(\"dsp\"), DropShadowPanelDesc::default_parity(rect));"
        }
        WidgetCatalogId::HeaderedTextBlock => {
            "view.add(ui_key!(\"htb\"), HeaderedTextBlockDesc::default_parity(rect));"
        }
        WidgetCatalogId::OpacityMaskView => {
            "view.add(ui_key!(\"omv\"), OpacityMaskViewDesc::default_parity(rect));"
        }
        WidgetCatalogId::DockLayout => {
            "view.add(ui_key!(\"dlay\"), DockLayoutDesc::default_parity(rect));"
        }
        WidgetCatalogId::UniformGridLayout => {
            "view.add(ui_key!(\"ugl\"), UniformGridLayoutDesc::default_parity(rect));"
        }
        WidgetCatalogId::CanvasView => {
            "view.add(ui_key!(\"cview\"), CanvasViewDesc::default_parity(rect));"
        }
        WidgetCatalogId::TokenView => {
            "view.add(ui_key!(\"tview\"), TokenViewDesc::default_parity(rect));"
        }
        WidgetCatalogId::ImageEx => {
            "view.add(ui_key!(\"imgx\"), ImageExDesc::default_parity(rect));"
        }
        WidgetCatalogId::TileControl => {
            "view.add(ui_key!(\"tile\"), TileControlDesc::default_parity(rect));"
        }
        WidgetCatalogId::Shield => "view.add(ui_key!(\"shld\"), ShieldDesc::default_parity(rect));",
        WidgetCatalogId::StepBarWizard => {
            "view.add(ui_key!(\"stepw\"), StepBarWizardDesc::default_parity(rect));"
        }
        WidgetCatalogId::CheckBoxWithDescription => {
            "view.add(ui_key!(\"cbdesc\"), CheckBoxWithDescriptionDesc::default_parity(rect));"
        }
        WidgetCatalogId::FlipSide => {
            "view.add(ui_key!(\"flip\"), FlipSideDesc::default_parity(rect));"
        }
        WidgetCatalogId::AnalogClock => {
            "view.add(ui_key!(\"clk\"), AnalogClockDesc::default_parity(rect));"
        }
        WidgetCatalogId::Magnifier => {
            "view.add(ui_key!(\"mag\"), MagnifierDesc::default_parity(rect));"
        }
        WidgetCatalogId::ExcelColumnFilterTable => {
            "view.add(ui_key!(\"ecft\"), ExcelColumnFilterTableDesc::default_parity(rect));"
        }
        WidgetCatalogId::SplashScreen => {
            "view.add(ui_key!(\"splsh\"), SplashScreenDesc::default_parity(rect));"
        }
        WidgetCatalogId::ExpressionNumberBox => {
            "view.add(ui_key!(\"enb\"), ExpressionNumberBoxDesc::default_parity(rect));"
        }
        WidgetCatalogId::LiveChartsSuite => {
            "view.add(ui_key!(\"lch\"), LiveChartsSuiteDesc::default_parity(rect));"
        }
        WidgetCatalogId::ShortcutKeyVisual => {
            "view.add(ui_key!(\"skv\"), ShortcutKeyVisualDesc::default_parity(rect));"
        }
        WidgetCatalogId::ShortcutHint => {
            "emit_shortcut_hint(node, &ShortcutHintDesc::parse(\"Ctrl+Shift+P\"), state, None);"
        }
        WidgetCatalogId::CornerPreview => {
            "view.corner_preview(ui_key!(\"corner_preview\"), CornerPreviewDesc::default());"
        }
        WidgetCatalogId::CopyButton => {
            "view.add(ui_key!(\"copy\"), CopyButtonDesc::new(rect).with_label(\"Copy\"));"
        }
        WidgetCatalogId::WizardSteps => {
            "view.add(ui_key!(\"steps\"), WizardStepsDesc::default_parity(rect));"
        }
        WidgetCatalogId::TransferStage => {
            "view.add(ui_key!(\"transfer_stage\"), TransferStageDesc::default_parity(rect));"
        }
        WidgetCatalogId::PanelStack => {
            "view.panel_stack(ui_key!(\"sidebar.panels\"), PanelStackConfig::new(UiStateScope::session(\"sidebar\"), ScrollPersistence::Ephemeral), |s| { s.panel(item, |v| { ... }); });"
        }
    }
}

/// 由同一份 ID 列表生成展厅示例、侧边栏组件列表与穷举覆盖率门禁。
/// 新增目录变体时必须在此补充条目（否则下方 `const` 断言会失败），
/// 并在 `emit_widget` 中新增分支（`E0004`）。
macro_rules! define_showcase_components {
    ($( $id:ident => $title:literal, $desc:literal, $height:literal ),+ $(,)?) => {
        /// 侧边栏组件导航项顺序（与 `COMPONENT_EXAMPLES` 卡片一一对应）。
        pub const SIDEBAR_COMPONENT_IDS: [WidgetCatalogId; WidgetCatalogId::COUNT] = [
            $( WidgetCatalogId::$id, )+
        ];

        /// 按目录顺序为每个目录组件生成一张卡片。
        pub const COMPONENT_EXAMPLES: &[ExampleDef] = &[
            $(
                ExampleDef::new(
                    $title,
                    $desc,
                    &["unbound-widgets"],
                    declarative_code_for_id(WidgetCatalogId::$id),
                    concat!(
                        "The genuine ", stringify!($id),
                        " emitter paints this surface; its semantic node and hit region come from the component itself.",
                    ),
                    knobs_for_id(WidgetCatalogId::$id),
                    DemoKind::Component { id: WidgetCatalogId::$id },
                )
                .with_height($height),
            )+
        ];

        /// 将每个目录组件映射到承载它的页面和演示。
        ///
        /// 穷举匹配：禁止 `_ =>` 通配符分支。新增的 `WidgetCatalogId` 变体
        /// 在命名之前将无法通过此处编译，与 `unbound-widgets` 中的探针门禁一致。
        #[deny(unreachable_patterns)]
        pub const fn showcase_entry_for_widget(id: WidgetCatalogId) -> (super::PageId, DemoKind) {
            match id {
                $(
                    WidgetCatalogId::$id => (
                        super::PageId::Components,
                        DemoKind::Component { id: WidgetCatalogId::$id },
                    ),
                )+
            }
        }

        /// 获取每个目录组件在侧边栏中显示的导航名称（穷举匹配，禁止遗漏）。
        #[must_use]
        #[deny(unreachable_patterns)]
        pub const fn component_nav_label(id: WidgetCatalogId) -> &'static str {
            match id {
                $(
                    WidgetCatalogId::$id => $title,
                )+
            }
        }

        /// 获取每个目录组件的英文简介（穷举匹配，禁止遗漏）。
        #[must_use]
        #[deny(unreachable_patterns)]
        pub const fn component_description(id: WidgetCatalogId) -> &'static str {
            match id {
                $(
                    WidgetCatalogId::$id => $desc,
                )+
            }
        }
    };
}

define_showcase_components! {
    ExpanderGroup => "Expander group", "Collapsible sections with a stable header identity.", 340.0,
    InfoBar => "InfoBar", "Severity banner with an optional dismiss affordance.", 280.0,
    AlertDialog => "Alert dialog", "A destructive confirmation placed in the viewport.", 420.0,
    PersonPicture => "PersonPicture", "Initials avatar with a presence indicator.", 280.0,
    InfoBadge => "InfoBadge", "A closable chip — the interactive half of the badge module.", 280.0,
    BreadcrumbBar => "BreadcrumbBar", "Hierarchical trail with per-crumb hit slots.", 280.0,
    Button => "Button", "The flat button: shadow, surface, label, border, focus ring.", 280.0,
    CanvasToolbar => "Canvas toolbar", "Floating zoom and tool controls for the infinite canvas.", 280.0,
    Chart => "Chart", "Line series with axes and a hover crosshair.", 420.0,
    CheckBox => "CheckBox", "A checked box with a shaped mark and label.", 280.0,
    CodeBlock => "Code block", "Syntax-highlighted source with a copy affordance.", 340.0,
    ColorPicker => "Color picker", "HSVA field with HEX / OKLCH readouts.", 360.0,
    ColorSwatch => "Color swatch", "Accent palette tile with a selection ring.", 280.0,
    ComboBoxEditable => "ComboBox (editable)", "Editable trigger with a filtered suggestion list.", 340.0,
    CommandPalette => "Command palette", "Fuzzy command search with shortcuts.", 360.0,
    Containers => "Card container", "Header / body / footer surface from the containers module.", 300.0,
    ContextMenu => "Context menu", "Right-click placement state machine over the menu emitter.", 340.0,
    CurveEditor => "Curve editor", "Editable bezier curve with draggable handles.", 340.0,
    CalendarDatePicker => "Calendar date picker", "Collapsed date trigger with a calendar flyout affordance.", 420.0,
    CalendarView => "CalendarView", "Interactive calendar with Month/Year/Decade views and Single/Multiple/Range selection.", 420.0,
    DatePicker => "DatePicker", "Three-column month / day / year wheel selector.", 420.0,
    Divider => "Divider", "A hairline separator with an optional label.", 280.0,
    Dock => "Dock", "Tabbed panes with drag-to-dock layout.", 340.0,
    SplitView => "SplitView", "A side drawer with a scrim over the viewport.", 340.0,
    DropDownButton => "Drop-down button", "A button with a fixed trailing chevron that opens a menu.", 280.0,
    FileDrop => "File drop", "A drop target with idle and drag-over states.", 340.0,
    Form => "Form", "Field label with required marker and validation message.", 340.0,
    Gizmo => "Gizmo", "Eight-handle transform gizmo with a size bubble.", 300.0,
    HoverCard => "Hover card", "A rich preview anchored to a trigger.", 340.0,
    HyperlinkButton => "Hyperlink button", "Borderless accent text button with hover and pressed veils.", 280.0,
    Image => "Image", "A textured quad bound to an atlas layer.", 280.0,
    MenuFlyout => "MenuFlyout", "Action rows, separators and shortcuts.", 340.0,
    MenuBar => "MenuBar", "Top-level menu items with keyboard traversal.", 340.0,
    Minimap => "Minimap", "A viewport thumbnail over the world bounds.", 300.0,
    ContentDialog => "ContentDialog", "A centered dialog with a focus trap and scrim.", 420.0,
    NodeGraph => "Node graph", "Ported nodes connected by wires.", 420.0,
    NumberBox => "NumberBox", "Stepper with expression evaluation.", 280.0,
    Overlay => "Overlay stack", "Pure placement bookkeeping — emits no primitives of its own.", 340.0,
    Flyout => "Flyout", "An anchored popup with a directional arrow.", 340.0,
    ProgressBar => "ProgressBar", "A determinate bar driven by a value.", 280.0,
    PropertyGrid => "Property grid", "Sectioned inspector rows with reset points.", 420.0,
    RadioButton => "RadioButton", "A single-choice row in a group.", 280.0,
    RichTextBlock => "RichTextBlock", "Markdown parsed into styled runs.", 320.0,
    RichTextLine => "RichTextLine", "Single-line colored TextSpan renderer with monospace support.", 320.0,
    Ruler => "Ruler", "Canvas rulers with draggable guides.", 320.0,
    ScrollView => "ScrollView", "A scrollable viewport with a real scrollbar.", 340.0,
    SelectorBar => "SelectorBar", "An unselected slot of a single-choice pill.", 280.0,
    ComboBox => "ComboBox", "A closed select trigger with a value.", 340.0,
    Skeleton => "Skeleton", "An animated loading placeholder.", 280.0,
    Slider => "Slider", "A continuous track with a thumb and step.", 280.0,
    SplitPane => "Split pane", "A draggable divider between two panes.", 340.0,
    ToggleSwitch => "ToggleSwitch", "An on/off toggle with a shaped label.", 280.0,
    Table => "Table", "Column headers and a virtual row window.", 420.0,
    TabView => "TabView", "An inactive tab slot with close affordance.", 340.0,
    TagInput => "Tag input", "Removable tags with an inline editor.", 280.0,
    TextBoxMultiline => "TextBox (multiline)", "Multi-line editing with line numbers.", 340.0,
    TextBox => "TextBox", "A single-line field with caret and selection.", 280.0,
    Toast => "Toast", "A spring-in notification with a countdown.", 280.0,
    CommandBar => "CommandBar", "Button and toggle items in a row.", 340.0,
    ToolTip => "ToolTip", "A delayed, smart-flipping in-window hint.", 280.0,
    TreeView => "Tree view", "An expandable row with keyboard navigation.", 420.0,
    ListView => "ListView", "A Fenwick-backed variable-height virtual row.", 340.0,
    Expander => "Expander", "Single-section disclosure panel with smooth spring progress.", 340.0,
    SettingsCard => "SettingsCard", "Win11 settings row card with icon, description, and trailing action.", 360.0,
    SettingsExpander => "SettingsExpander", "Expandable Win11 settings card with nested child rows.", 360.0,
    Masonry => "Masonry grid", "Shortest-column adaptive waterfall grid and aspect-ratio box.", 340.0,
    PipsPager => "PipsPager", "Page buttons with ellipsis folding and page-size metadata.", 280.0,
    PasswordBox => "Password box", "Masked text field with a press-and-hold reveal button.", 280.0,
    Stepper => "Stepper", "Horizontal or vertical multi-step progress indicator.", 280.0,
    AutoSuggestBox => "AutoSuggestBox", "Prefix-filtered input with live suggestion badge.", 340.0,
    Banner => "Banner", "Full-width top global status and recovery banner.", 280.0,
    Cascader => "Cascader", "Multi-level hierarchical option selector.", 340.0,
    DateRangePicker => "Date range picker", "Interactive calendar range selector with live hover preview and blackout dates.", 420.0,
    HotkeyInput => "Hotkey input", "Live KeyChord shortcut recorder with conflict status.", 280.0,
    PinInput => "PIN input", "Segmented verification code input with paste splitting.", 280.0,
    Popconfirm => "Popconfirm", "Anchored confirmation bubble for destructive actions.", 340.0,
    RatingControl => "RatingControl", "Five-star rating control with half-star precision.", 280.0,
    RepeatButton => "Repeat button", "Press and hold to fire repeated clicks after the first delay.", 280.0,
    ProgressRing => "ProgressRing", "Continuous loading spinner and overlay lock scrim.", 280.0,
    TimePicker => "Time picker", "Hour, minute, and second stepping time selector.", 340.0,
    Transfer => "Transfer", "Dual-column item transfer list with batch move.", 420.0,
    FlipView => "FlipView", "Spring-snapping slide deck with indicator dots.", 340.0,
    CodeEditor => "Code editor", "Editable code surface with line gutter and active line highlight.", 420.0,
    DataGrid => "Data grid", "Editable virtualized spreadsheet grid with cell selection.", 420.0,
    Timeline => "Timeline", "Chronological event stream with status nodes and timestamps.", 340.0,
    TimelineTrack => "Timeline track", "Multi-track keyframe dope sheet with playhead scrubber.", 340.0,
    Tour => "Tour", "Spotlight walkthrough overlay with target cutout and bubble.", 340.0,
    Watermark => "Watermark", "Non-interactive tiled security watermark overlay.", 280.0,
    AspectRatioBox => "Aspect ratio box", "Maintains fixed width/height proportions.", 280.0,
    AvatarGroup => "Avatar group", "Overlapping avatars with overflow counter.", 280.0,
    Chip => "Chip", "Interactive filter chip with close affordance.", 280.0,
    EmptyState => "Empty state", "Centred empty placeholder with action button.", 280.0,
    GradientEditor => "Gradient editor", "Colour ramp editor with draggable colour stops.", 340.0,
    FontIcon => "FontIcon", "Sized vector icon with rounded corners.", 280.0,
    LoadingOverlay => "Loading overlay", "Full-card scrim with centred spinning loader.", 280.0,
    NinePatch => "Nine-patch", "Nine-slice scaling image with fixed border corners.", 280.0,
    StackPanel => "StackPanel", "Layered container stacking children in z-order.", 280.0,
    StatusBar => "Status bar", "Desktop status strip with aligned segments.", 280.0,
    Wrap => "Wrap layout", "Flow layout wrapping items into lines.", 280.0,
    SplitButton => "Split button", "Primary button paired with a dropdown trigger menu.", 280.0,
    ToggleButton => "Toggle button", "Two-state push button with pressed state lock.", 280.0,
    ToggleSplitButton => "Toggle split button", "A split button whose primary half keeps a checked state.", 280.0,
    TreeTable => "Tree table", "Hierarchical data table with expandable rows and columns.", 420.0,
    MultiSplit => "Multi-split", "Resizable multi-pane container with draggable splitters.", 340.0,
    Descriptions => "Descriptions", "Label-value summary display for structured properties.", 340.0,
    VirtualMasonry => "Virtual masonry", "Virtualized staggered column layout for heterogeneous items.", 340.0,
    TerminalView => "Terminal view", "ANSI-styled virtualized terminal console log viewer.", 420.0,
    AddressBar => "Address bar", "Dual-mode path breadcrumb and full-path text editor.", 340.0,
    GenericDataTable => "Generic data table", "Virtualized table with multi-column sort, Pinyin/Shuangpin filter, and summary footer.", 420.0,
    PipelineView => "Pipeline view", "Render pass and build pipeline stage duration inspector.", 340.0,
    Pivot => "Pivot", "Win11 secondary navigation: plain labels with an accent underline under the selected one.", 340.0,
    QueryBuilder => "Query builder", "Visual AND/OR filter rule builder with field, operator, and value rows.", 420.0,
    SchemaForm => "Schema form", "Declarative schema-driven inspector form with dirty tracking and conditional fields.", 420.0,
    ShortcutBar => "Shortcut bar", "Contextual keycap shortcut hint bar with conflict detection.", 280.0,
    ShortcutManager => "Shortcut manager", "Full-featured keyboard, mouse, wheel, and sequence shortcut manager.", 340.0,
    PerformanceMonitor => "Performance monitor", "Standalone live FPS, frame timing, CPU/GPU breakdown and render watermark monitor.", 300.0,
    TaskHud => "Task HUD", "Background task progress stack with cancellation affordances.", 280.0,
    NavigationView => "NavigationView", "Full-height navigation panel with grouped sections, active and hovered rows, badges and a pinned footer.", 420.0,
    RichEditBox => "Rich edit box", "WinUI 3 native rich text editor area.", 340.0,
    GridView => "Grid view", "Evenly sized cells with a selection frame and hover rounding.", 340.0,
    ListBox => "List box", "Classic single-selection list with a primary accent indicator.", 340.0,
    CommandBarFlyout => "Command bar flyout", "Mini icon toolbar with a trailing overflow menu.", 340.0,
    AppBarButton => "App bar button", "Compact command-bar icon button with hover and pressed veils.", 280.0,
    AppBarToggleButton => "App bar toggle button", "Command-bar toggle with a primary accent underline when checked.", 280.0,
    AppBarSeparator => "App bar separator", "One-pixel divider between command-bar groups.", 280.0,
    SwipeControl => "Swipe control", "List row that reveals leading and trailing action slots.", 300.0,
    RefreshContainer => "Refresh container", "Pull-to-refresh indicator above a scrollable content area.", 340.0,
    TeachingTip => "Teaching tip", "Coaching bubble with a tail, title, body and action buttons.", 340.0,
    AnnotatedScrollBar => "Annotated scroll bar", "Scroll bar with tick labels and a hover preview tag.", 340.0,
    ItemsView => "Items view", "Unified collection that switches between list and grid layouts.", 340.0,
    RangeSelector => "Range selector", "Dual-thumb slider for low / high value ranges.", 280.0,
    RadialGauge => "Radial gauge", "Circular dial with tick marks and a sweeping needle.", 320.0,
    OrbitView => "Orbit view", "Nodes arranged evenly on a circular orbit ring.", 340.0,
    BladeView => "Blade view", "Horizontal multi-level blade panels with active headers.", 340.0,
    HeaderedContentControl => "Headered content", "Shared header strip above a content region.", 280.0,
    ImageCropper => "Image cropper", "Crop frame with eight resize handles and corner scrim.", 340.0,
    HexView => "Hex View", "Virtualized hexadecimal buffer viewer with field span highlights.", 460.0,
    PixelInspector => "Pixel Inspector", "Hover pixel probe HUD displaying coordinates and color values.", 280.0,
    Viewport2D => "Viewport 2D", "Interactive 2D image/texture viewport with pan, zoom, and pixel grid.", 420.0,
    CustomViewport => "Custom Viewport", "Domain-agnostic external GPU offscreen viewport container.", 360.0,
    Grid => "Grid", "Row-and-column layout panel with star and fixed tracks.", 280.0,
    Canvas => "Canvas", "Absolute-coordinate panel positioning children by x/y.", 280.0,
    RelativePanel => "RelativePanel", "Constraint panel aligning children to siblings.", 280.0,
    VariableSizedWrapGrid => "VariableSizedWrapGrid", "Tile grid with multi-cell spans.", 300.0,
    Viewbox => "Viewbox", "Scaling container fitting a single child to bounds.", 280.0,
    ContentPresenter => "ContentPresenter", "Content host with padding and alignment.", 280.0,
    TwoPaneView => "TwoPaneView", "Adaptive dual-pane layout for wide and tall views.", 340.0,
    TextBlock => "TextBlock", "Lightweight read-only text block with wrapping and trimming.", 280.0,
    RichTextBlockOverflow => "RichTextBlockOverflow", "Overflow column continuing rich text content.", 280.0,
    RadioButtons => "RadioButtons", "Headered group managing mutually exclusive radio choices.", 280.0,
    AppBarElementContainer => "AppBarElementContainer", "Command-bar host for arbitrary custom content.", 280.0,
    SymbolIcon => "SymbolIcon", "Built-in Segoe Fluent symbol glyph icon.", 280.0,
    BitmapIcon => "BitmapIcon", "Monochrome or full-color bitmap icon from a URI.", 280.0,
    PathIcon => "PathIcon", "Vector icon rendered from SVG path geometry.", 280.0,
    ImageIcon => "ImageIcon", "Icon displaying a raster or vector image source.", 280.0,
    SplitMenuFlyoutItem => "SplitMenuFlyoutItem", "Menu item combining a primary action with a submenu.", 280.0,
    ItemsControl => "ItemsControl", "Non-selectable bound items presenter.", 280.0,
    ItemsRepeater => "ItemsRepeater", "Virtualized repeater driven by stack layout.", 280.0,
    SemanticZoom => "SemanticZoom", "Dual-view zoomed-in and index container.", 340.0,
    ScrollViewer => "ScrollViewer", "Classic scrollable container with scrollbar.", 340.0,
    ScrollPresenter => "ScrollPresenter", "Low-level scrollable viewport primitive.", 280.0,
    Frame => "Frame", "Page navigation container with back stack.", 340.0,
    TitleBar => "TitleBar", "Shell-fused title bar with caption buttons.", 280.0,
    MediaTransportControls => "MediaTransportControls", "Media playback transport bar.", 280.0,
    MediaPlayerElement => "MediaPlayerElement", "Audio/video playback surface with controls.", 340.0,
    AnimatedIcon => "AnimatedIcon", "Vector animated icon across visual states.", 280.0,
    AnimatedVisualPlayer => "AnimatedVisualPlayer", "Lottie and vector playback host.", 280.0,
    ParallaxView => "ParallaxView", "Scroll-linked foreground/background parallax.", 280.0,
    WebView2 => "WebView2", "Embedded Chromium web content host surface.", 340.0,
    CaptureElement => "CaptureElement", "Live camera preview rendering surface.", 280.0,
    SwapChainPanel => "SwapChainPanel", "DirectX/Vulkan swap-chain composition panel.", 280.0,
    AppWindow => "AppWindow", "Top-level window host managing presenters.", 420.0,
    MapControl => "MapControl", "Interactive map viewport with pin markers.", 340.0,
    LottieVisualSource => "LottieVisualSource", "JSON-backed Lottie animation source.", 280.0,
    InkCanvas => "InkCanvas", "Digital ink canvas with brush toolbar.", 340.0,
    InkPresenter => "InkPresenter", "Low-latency ink stroke rendering surface.", 340.0,
    TableViewWasdk => "TableView (WASDK)", "WASDK experimental editable table view.", 420.0,
    ChartWasdk => "Chart (WASDK)", "WASDK experimental Cartesian chart view.", 420.0,
    MarkdownTextBlock => "MarkdownTextBlock", "Native rich text block rendering Markdown.", 340.0,
    UniformGrid => "UniformGrid", "Equal-sized rows and columns layout grid.", 280.0,
    ConstrainedBox => "ConstrainedBox", "Aspect-ratio and scale constraining container.", 280.0,
    DockPanel => "DockPanel", "Edge-docking panel with last-child fill.", 340.0,
    SwitchPresenter => "SwitchPresenter", "Conditional value-matched content presenter.", 280.0,
    HeaderedItemsControl => "HeaderedItemsControl", "Items collection with unified header.", 280.0,
    HeaderedTreeView => "HeaderedTreeView", "Hierarchical tree view with header.", 340.0,
    PropertySizer => "PropertySizer", "Drag sizer bound to a numeric property.", 280.0,
    ContentSizer => "ContentSizer", "Drag sizer resizing a target sibling element.", 280.0,
    ColorPickerButton => "ColorPickerButton", "Compact color swatch button opening a palette flyout.", 340.0,
    WrapLayout => "WrapLayout", "Wrapping ItemsRepeater layout flowing items across lines.", 280.0,
    StaggeredLayout => "StaggeredLayout", "Masonry layout arranging variable-height cards into columns.", 340.0,
    Segmented => "Segmented", "Multi-option segmented pill selector for single or multi choice.", 280.0,
    LayoutTransformControl => "LayoutTransformControl", "Container applying rotate or scale transforms in layout.", 280.0,
    MetadataControl => "MetadataControl", "Dot-separated key-value metadata strip.", 280.0,
    TabbedCommandBar => "TabbedCommandBar", "Multi-tabbed Ribbon-style command bar surface.", 340.0,
    RichSuggestBox => "RichSuggestBox", "Prefix-triggered mention and tag suggestion input box.", 340.0,
    DataTablePanel => "DataTable", "Headered column layout aligning tabular rows with resizable columns.", 420.0,
    CanvasLayout => "CanvasLayout", "Virtualized ItemsRepeater layout placing items at explicit coordinates.", 280.0,
    StackedNotificationsBehavior => "StackedNotificationsBehavior", "Queued notification banner stack for sequential alerts.", 340.0,
    AttachedShadow => "Shadow", "Attached drop-shadow and card-shadow elevation system.", 280.0,
    PipelineVisual => "PipelineVisual", "Declarative shader effect pipeline visual host.", 280.0,
    RadialGradientBrush => "RadialGradientBrush", "Composition radial gradient brush with focal origin and spread.", 280.0,
    TransitionHelper => "TransitionHelper", "Coordinated element morph and shared-axis transition helper.", 280.0,
    CameraPreview => "CameraPreview", "Webcam preview surface with capture and device controls.", 340.0,
    RivePlayer => "RivePlayer", "Interactive vector state-machine animation player.", 340.0,
    Eyedropper => "Eyedropper", "Screen pixel color sampler with magnified loupe preview.", 280.0,
    MarqueeText => "MarqueeText", "Horizontal scrolling marquee banner for overflowing text.", 280.0,
    AdaptiveGridView => "AdaptiveGridView", "Responsive grid computing columns from container width.", 340.0,
    DropShadowPanel => "DropShadowPanel", "Configurable elevation shadow wrapper around a child.", 280.0,
    HeaderedTextBlock => "HeaderedTextBlock", "Read-only text pairing a label header with value text.", 280.0,
    OpacityMaskView => "OpacityMaskView", "Wrapper applying an alpha opacity mask over child visuals.", 280.0,
    DockLayout => "DockLayout", "Virtualized edge-docking layout for ItemsRepeater panels.", 340.0,
    UniformGridLayout => "UniformGridLayout", "Equal-cell virtualized grid layout for collections.", 280.0,
    CanvasView => "CanvasView", "ItemsControl hosting bound items on an absolute Canvas.", 280.0,
    TokenView => "TokenView", "Selectable token and filter chip collection control.", 280.0,
    ImageEx => "ImageEx", "Enhanced image control with caching, placeholder, and fade-in.", 280.0,
    TileControl => "TileControl", "Repeating tiled background image surface with parallax.", 280.0,
    Shield => "Shield", "Two-segment Shields.io-style status badge with label and value.", 280.0,
    StepBarWizard => "StepBar / MorphingWizard", "Step indicator paired with multi-step wizard surface.", 340.0,
    CheckBoxWithDescription => "CheckBoxWithDescription", "CheckBox pairing primary label with descriptive text.", 280.0,
    FlipSide => "FlipSide", "Two-sided card container with front-to-back flip state.", 340.0,
    AnalogClock => "AnalogClock", "Fluent-styled analog clock face with hour, minute, and second hands.", 340.0,
    Magnifier => "Magnifier", "Local pixel zoom loupe inspector for design and debugging.", 340.0,
    ExcelColumnFilterTable => "ExcelColumnFilterTable", "Data table with Excel-like column filters and tri-state sort.", 420.0,
    SplashScreen => "SplashScreen", "Startup splash host transitioning into the application shell.", 420.0,
    ExpressionNumberBox => "ExpressionNumberBox", "Numeric input evaluating inline arithmetic expressions.", 280.0,
    LiveChartsSuite => "Cartesian / Polar / Pie Chart Suite", "Multi-series chart suite with interactive crosshair tooltips.", 420.0,
    ShortcutKeyVisual => "ShortcutControl / KeyVisual", "PowerToys-style keycap visual display for shortcuts.", 280.0,
    ShortcutHint => "ShortcutHint", "Adaptive inline and trailing shortcut keycap hint with progressive degradation.", 280.0,
    CornerPreview => "CornerPreview", "Live superellipse corner preview pairing a hero specimen with scaled semantic controls.", 280.0,
    CopyButton => "Copy button", "Always-visible low-contrast copy affordance with a 40px card gutter and success feedback.", 240.0,
    WizardSteps => "Wizard steps", "Connected circular step nodes with completed, current, upcoming and error semantics.", 260.0,
    TransferStage => "Transfer stage", "Isometric Fluent depth-stack transfer portal for installation, migration and backup flows.", 260.0,
    PanelStack => "PanelStack", "Fluent 2 vertical collapsible and reorderable panel stack with Intrinsic/Flex sizing, Alt+Click solo/invert, and context menu.", 380.0,
}

/// 按激活语言返回目录组件的侧边栏与卡片标题。
#[must_use]
#[deny(unreachable_patterns)]
pub const fn component_nav_label_localized(
    id: WidgetCatalogId,
    locale: unbound_app::Locale,
) -> &'static str {
    if !locale.is_zh() {
        return component_nav_label(id);
    }
    match id {
        WidgetCatalogId::ExpanderGroup => "折叠面板 (Expander Group)",
        WidgetCatalogId::AddressBar => "地址栏 (Address Bar)",
        WidgetCatalogId::InfoBar => "信息栏 (InfoBar)",
        WidgetCatalogId::AlertDialog => "确认弹窗 (Alert Dialog)",
        WidgetCatalogId::AspectRatioBox => "宽高比容器 (Aspect Ratio Box)",
        WidgetCatalogId::AutoSuggestBox => "自动建议框 (AutoSuggestBox)",
        WidgetCatalogId::PersonPicture => "个人头像 (PersonPicture)",
        WidgetCatalogId::AvatarGroup => "头像组 (Avatar Group)",
        WidgetCatalogId::InfoBadge => "信息徽章 (InfoBadge)",
        WidgetCatalogId::Banner => "全局横幅 (Banner)",
        WidgetCatalogId::BreadcrumbBar => "面包屑导航 (BreadcrumbBar)",
        WidgetCatalogId::Button => "按钮 (Button)",
        WidgetCatalogId::CanvasToolbar => "画布工具栏 (Canvas Toolbar)",
        WidgetCatalogId::FlipView => "翻转视图 (FlipView)",
        WidgetCatalogId::Cascader => "级联选择器 (Cascader)",
        WidgetCatalogId::Chart => "图表 (Chart)",
        WidgetCatalogId::CheckBox => "复选框 (CheckBox)",
        WidgetCatalogId::Chip => "过滤胶囊 (Chip)",
        WidgetCatalogId::CodeBlock => "代码块 (Code Block)",
        WidgetCatalogId::CodeEditor => "代码编辑器 (Code Editor)",
        WidgetCatalogId::Expander => "可展开面板 (Expander)",
        WidgetCatalogId::SettingsCard => "设置卡片 (SettingsCard)",
        WidgetCatalogId::SettingsExpander => "设置折叠卡片 (SettingsExpander)",
        WidgetCatalogId::ColorPicker => "颜色选择器 (Color Picker)",
        WidgetCatalogId::ColorSwatch => "颜色色块 (Color Swatch)",
        WidgetCatalogId::ComboBoxEditable => "可编辑下拉框 (ComboBox)",
        WidgetCatalogId::CommandPalette => "命令面板 (Command Palette)",
        WidgetCatalogId::Containers => "卡片容器 (Card Container)",
        WidgetCatalogId::ContextMenu => "右键菜单 (Context Menu)",
        WidgetCatalogId::CurveEditor => "曲线编辑器 (Curve Editor)",
        WidgetCatalogId::DataGrid => "电子表格网格 (Data Grid)",
        WidgetCatalogId::CalendarDatePicker => "日期触发器 (Calendar Date Picker)",
        WidgetCatalogId::CalendarView => "日历视图 (CalendarView)",
        WidgetCatalogId::DatePicker => "日期选择器 (DatePicker)",
        WidgetCatalogId::DateRangePicker => "日期区间选择器 (Date Range Picker)",
        WidgetCatalogId::Descriptions => "描述列表 (Descriptions)",
        WidgetCatalogId::Divider => "分割线 (Divider)",
        WidgetCatalogId::Dock => "停靠面板 (Dock)",
        WidgetCatalogId::SplitView => "拆分视图 (SplitView)",
        WidgetCatalogId::DropDownButton => "下拉按钮 (Drop-Down Button)",
        WidgetCatalogId::EmptyState => "空状态占位 (Empty State)",
        WidgetCatalogId::FileDrop => "文件拖拽区 (File Drop)",
        WidgetCatalogId::Form => "表单 (Form)",
        WidgetCatalogId::GenericDataTable => "泛型数据表 (Generic Data Table)",
        WidgetCatalogId::Gizmo => "变换操控器 (Gizmo)",
        WidgetCatalogId::GradientEditor => "渐变编辑器 (Gradient Editor)",
        WidgetCatalogId::HotkeyInput => "快捷键录制框 (Hotkey Input)",
        WidgetCatalogId::HoverCard => "悬停预览卡 (Hover Card)",
        WidgetCatalogId::HyperlinkButton => "超链接按钮 (Hyperlink Button)",
        WidgetCatalogId::FontIcon => "字体图标 (FontIcon)",
        WidgetCatalogId::Image => "图像视图 (Image)",
        WidgetCatalogId::LoadingOverlay => "加载遮罩 (Loading Overlay)",
        WidgetCatalogId::Masonry => "瀑布流网格 (Masonry Grid)",
        WidgetCatalogId::MenuFlyout => "菜单浮出 (MenuFlyout)",
        WidgetCatalogId::MenuBar => "菜单栏 (MenuBar)",
        WidgetCatalogId::Minimap => "缩略小地图 (Minimap)",
        WidgetCatalogId::ContentDialog => "内容对话框 (ContentDialog)",
        WidgetCatalogId::MultiSplit => "多列分割面板 (Multi-Split)",
        WidgetCatalogId::NinePatch => "九宫格图像 (Nine-Patch)",
        WidgetCatalogId::NodeGraph => "节点蓝图 (Node Graph)",
        WidgetCatalogId::NumberBox => "数字框 (NumberBox)",
        WidgetCatalogId::Overlay => "浮层栈 (Overlay Stack)",
        WidgetCatalogId::PipsPager => "页码导航 (PipsPager)",
        WidgetCatalogId::PasswordBox => "密码输入框 (Password Box)",
        WidgetCatalogId::PinInput => "验证码输入框 (PIN Input)",
        WidgetCatalogId::PipelineView => "管线阶段视图 (Pipeline View)",
        WidgetCatalogId::Pivot => "页签条 (Pivot)",
        WidgetCatalogId::Popconfirm => "气泡确认框 (Popconfirm)",
        WidgetCatalogId::Flyout => "浮出控件 (Flyout)",
        WidgetCatalogId::ProgressBar => "进度条 (ProgressBar)",
        WidgetCatalogId::PropertyGrid => "属性检视网格 (Property Grid)",
        WidgetCatalogId::QueryBuilder => "查询构建器 (Query Builder)",
        WidgetCatalogId::RadioButton => "单选按钮 (RadioButton)",
        WidgetCatalogId::RatingControl => "评分控件 (RatingControl)",
        WidgetCatalogId::RepeatButton => "长按重复按钮 (Repeat Button)",
        WidgetCatalogId::RichTextBlock => "富文本块 (RichTextBlock)",
        WidgetCatalogId::RichTextLine => "单行富文本 (RichTextLine)",
        WidgetCatalogId::Ruler => "标尺参考线 (Ruler)",
        WidgetCatalogId::SchemaForm => "Schema 表单 (Schema Form)",
        WidgetCatalogId::ScrollView => "滚动视图 (ScrollView)",
        WidgetCatalogId::SelectorBar => "选择条 (SelectorBar)",
        WidgetCatalogId::ComboBox => "下拉框 (ComboBox)",
        WidgetCatalogId::ShortcutBar => "快捷键提示栏 (Shortcut Bar)",
        WidgetCatalogId::ShortcutManager => "快捷键管理面板 (Shortcut Manager)",
        WidgetCatalogId::NavigationView => "导航视图 (NavigationView)",
        WidgetCatalogId::Skeleton => "骨架占位屏 (Skeleton)",
        WidgetCatalogId::Slider => "滑块 (Slider)",
        WidgetCatalogId::ProgressRing => "进度环 (ProgressRing)",
        WidgetCatalogId::SplitButton => "分割按钮 (Split Button)",
        WidgetCatalogId::SplitPane => "双栏分割窗格 (Split Pane)",
        WidgetCatalogId::StackPanel => "堆叠面板 (StackPanel)",
        WidgetCatalogId::StatusBar => "状态栏 (Status Bar)",
        WidgetCatalogId::Stepper => "步骤条 (Stepper)",
        WidgetCatalogId::ToggleSwitch => "切换开关 (Toggle Switch)",
        WidgetCatalogId::Table => "虚拟数据表 (Table)",
        WidgetCatalogId::TabView => "选项卡视图 (TabView)",
        WidgetCatalogId::TagInput => "标签输入框 (Tag Input)",
        WidgetCatalogId::PerformanceMonitor => "性能监测器 (Performance Monitor)",
        WidgetCatalogId::TaskHud => "任务进度坞 (Task HUD)",
        WidgetCatalogId::TerminalView => "终端日志视图 (Terminal View)",
        WidgetCatalogId::TextBoxMultiline => "多行文本框 (TextBox)",
        WidgetCatalogId::TextBox => "文本框 (TextBox)",
        WidgetCatalogId::TimePicker => "时间选择器 (Time Picker)",
        WidgetCatalogId::Timeline => "时间轴 (Timeline)",
        WidgetCatalogId::TimelineTrack => "关键帧轨道 (Timeline Track)",
        WidgetCatalogId::Toast => "吐司通知 (Toast)",
        WidgetCatalogId::ToggleButton => "双态切换按钮 (Toggle Button)",
        WidgetCatalogId::ToggleSplitButton => "切换分割按钮 (Toggle Split Button)",
        WidgetCatalogId::CommandBar => "命令栏 (CommandBar)",
        WidgetCatalogId::ToolTip => "工具提示 (ToolTip)",
        WidgetCatalogId::Tour => "漫游引导 (Tour)",
        WidgetCatalogId::Transfer => "双栏穿梭框 (Transfer)",
        WidgetCatalogId::TreeTable => "树形数据表 (Tree Table)",
        WidgetCatalogId::TreeView => "树形视图 (Tree View)",
        WidgetCatalogId::VirtualMasonry => "虚拟瀑布流 (Virtual Masonry)",
        WidgetCatalogId::ListView => "列表视图 (ListView)",
        WidgetCatalogId::Watermark => "安全水印 (Watermark)",
        WidgetCatalogId::Wrap => "自动换行流 (Wrap Layout)",
        WidgetCatalogId::RichEditBox => "富文本编辑框 (Rich Edit Box)",
        WidgetCatalogId::GridView => "网格视图 (Grid View)",
        WidgetCatalogId::ListBox => "列表框 (List Box)",
        WidgetCatalogId::CommandBarFlyout => "命令条浮层 (Command Bar Flyout)",
        WidgetCatalogId::AppBarButton => "命令栏按钮 (App Bar Button)",
        WidgetCatalogId::AppBarToggleButton => "命令栏切换按钮 (App Bar Toggle Button)",
        WidgetCatalogId::AppBarSeparator => "命令栏分隔线 (App Bar Separator)",
        WidgetCatalogId::SwipeControl => "滑动操作容器 (Swipe Control)",
        WidgetCatalogId::RefreshContainer => "下拉刷新容器 (Refresh Container)",
        WidgetCatalogId::TeachingTip => "教学提示气泡 (Teaching Tip)",
        WidgetCatalogId::AnnotatedScrollBar => "标注滚动条 (Annotated Scroll Bar)",
        WidgetCatalogId::ItemsView => "集合视图 (Items View)",
        WidgetCatalogId::RangeSelector => "区间选择器 (Range Selector)",
        WidgetCatalogId::RadialGauge => "环形仪表 (Radial Gauge)",
        WidgetCatalogId::OrbitView => "环绕视图 (Orbit View)",
        WidgetCatalogId::BladeView => "刀片面板 (Blade View)",
        WidgetCatalogId::HeaderedContentControl => "带标题内容容器 (Headered Content)",
        WidgetCatalogId::ImageCropper => "图像裁剪器 (Image Cropper)",
        WidgetCatalogId::HexView => "十六进制视图 (Hex View)",
        WidgetCatalogId::PixelInspector => "像素探针 (Pixel Inspector)",
        WidgetCatalogId::Viewport2D => "2D 视口 (Viewport 2D)",
        WidgetCatalogId::CustomViewport => "自定义视口 (Custom Viewport)",
        WidgetCatalogId::Grid => "网格面板 (Grid)",
        WidgetCatalogId::Canvas => "绝对画布 (Canvas)",
        WidgetCatalogId::RelativePanel => "相对定位面板 (RelativePanel)",
        WidgetCatalogId::VariableSizedWrapGrid => "可变尺寸换行网格 (VariableSizedWrapGrid)",
        WidgetCatalogId::Viewbox => "缩放视图盒 (Viewbox)",
        WidgetCatalogId::ContentPresenter => "内容呈现器 (ContentPresenter)",
        WidgetCatalogId::TwoPaneView => "双窗格视图 (TwoPaneView)",
        WidgetCatalogId::TextBlock => "文本块 (TextBlock)",
        WidgetCatalogId::RichTextBlockOverflow => "富文本溢出块 (RichTextBlockOverflow)",
        WidgetCatalogId::RadioButtons => "单选按钮组 (RadioButtons)",
        WidgetCatalogId::AppBarElementContainer => "命令栏元素容器 (AppBarElementContainer)",
        WidgetCatalogId::SymbolIcon => "符号图标 (SymbolIcon)",
        WidgetCatalogId::BitmapIcon => "位图图标 (BitmapIcon)",
        WidgetCatalogId::PathIcon => "路径图标 (PathIcon)",
        WidgetCatalogId::ImageIcon => "图像图标 (ImageIcon)",
        WidgetCatalogId::SplitMenuFlyoutItem => "分割菜单项 (SplitMenuFlyoutItem)",
        WidgetCatalogId::ItemsControl => "项集合容器 (ItemsControl)",
        WidgetCatalogId::ItemsRepeater => "虚拟化重复器 (ItemsRepeater)",
        WidgetCatalogId::SemanticZoom => "语义缩放 (SemanticZoom)",
        WidgetCatalogId::ScrollViewer => "滚动视图 (ScrollViewer)",
        WidgetCatalogId::ScrollPresenter => "滚动呈现器 (ScrollPresenter)",
        WidgetCatalogId::Frame => "页面导航帧 (Frame)",
        WidgetCatalogId::TitleBar => "标题栏 (TitleBar)",
        WidgetCatalogId::MediaTransportControls => "媒体传输栏 (MediaTransportControls)",
        WidgetCatalogId::MediaPlayerElement => "媒体播放器 (MediaPlayerElement)",
        WidgetCatalogId::AnimatedIcon => "动态图标 (AnimatedIcon)",
        WidgetCatalogId::AnimatedVisualPlayer => "矢量动效播放器 (AnimatedVisualPlayer)",
        WidgetCatalogId::ParallaxView => "视差容器 (ParallaxView)",
        WidgetCatalogId::WebView2 => "内嵌浏览器 (WebView2)",
        WidgetCatalogId::CaptureElement => "相机预览 (CaptureElement)",
        WidgetCatalogId::SwapChainPanel => "交换链面板 (SwapChainPanel)",
        WidgetCatalogId::AppWindow => "应用窗口 (AppWindow)",
        WidgetCatalogId::MapControl => "地图控件 (MapControl)",
        WidgetCatalogId::LottieVisualSource => "Lottie 动效源 (LottieVisualSource)",
        WidgetCatalogId::InkCanvas => "墨迹画布 (InkCanvas)",
        WidgetCatalogId::InkPresenter => "墨迹呈现器 (InkPresenter)",
        WidgetCatalogId::TableViewWasdk => "实验表格视图 (TableView WASDK)",
        WidgetCatalogId::ChartWasdk => "实验图表 (Chart WASDK)",
        WidgetCatalogId::MarkdownTextBlock => "Markdown 文本块 (MarkdownTextBlock)",
        WidgetCatalogId::UniformGrid => "等距网格 (UniformGrid)",
        WidgetCatalogId::ConstrainedBox => "约束盒 (ConstrainedBox)",
        WidgetCatalogId::DockPanel => "停靠面板 (DockPanel)",
        WidgetCatalogId::SwitchPresenter => "条件切换器 (SwitchPresenter)",
        WidgetCatalogId::HeaderedItemsControl => "带标题集合 (HeaderedItemsControl)",
        WidgetCatalogId::HeaderedTreeView => "带标题树视图 (HeaderedTreeView)",
        WidgetCatalogId::PropertySizer => "属性调尺寸条 (PropertySizer)",
        WidgetCatalogId::ContentSizer => "内容调尺寸条 (ContentSizer)",
        WidgetCatalogId::ColorPickerButton => "取色按钮 (ColorPickerButton)",
        WidgetCatalogId::WrapLayout => "换行流布局 (WrapLayout)",
        WidgetCatalogId::StaggeredLayout => "瀑布流布局 (StaggeredLayout)",
        WidgetCatalogId::Segmented => "分段选择器 (Segmented)",
        WidgetCatalogId::LayoutTransformControl => "布局变换容器 (LayoutTransformControl)",
        WidgetCatalogId::MetadataControl => "元数据信息条 (MetadataControl)",
        WidgetCatalogId::TabbedCommandBar => "多页签命令栏 (TabbedCommandBar)",
        WidgetCatalogId::RichSuggestBox => "富文本提及框 (RichSuggestBox)",
        WidgetCatalogId::DataTablePanel => "数据表列面板 (DataTable)",
        WidgetCatalogId::CanvasLayout => "画布虚拟布局 (CanvasLayout)",
        WidgetCatalogId::StackedNotificationsBehavior => "堆叠通知栏 (StackedNotifications)",
        WidgetCatalogId::AttachedShadow => "附加投影系统 (Shadow)",
        WidgetCatalogId::PipelineVisual => "特效管线视图 (PipelineVisual)",
        WidgetCatalogId::RadialGradientBrush => "径向渐变画刷 (RadialGradientBrush)",
        WidgetCatalogId::TransitionHelper => "转场动画助手 (TransitionHelper)",
        WidgetCatalogId::CameraPreview => "摄像头预览 (CameraPreview)",
        WidgetCatalogId::RivePlayer => "Rive 动画播放器 (RivePlayer)",
        WidgetCatalogId::Eyedropper => "屏幕取色器 (Eyedropper)",
        WidgetCatalogId::MarqueeText => "跑马灯文本 (MarqueeText)",
        WidgetCatalogId::AdaptiveGridView => "自适应网格视图 (AdaptiveGridView)",
        WidgetCatalogId::DropShadowPanel => "投影包装面板 (DropShadowPanel)",
        WidgetCatalogId::HeaderedTextBlock => "带标题文本块 (HeaderedTextBlock)",
        WidgetCatalogId::OpacityMaskView => "透明遮罩视图 (OpacityMaskView)",
        WidgetCatalogId::DockLayout => "停靠虚拟布局 (DockLayout)",
        WidgetCatalogId::UniformGridLayout => "等距网格布局 (UniformGridLayout)",
        WidgetCatalogId::CanvasView => "画布集合视图 (CanvasView)",
        WidgetCatalogId::TokenView => "令牌胶囊集合 (TokenView)",
        WidgetCatalogId::ImageEx => "增强图像控件 (ImageEx)",
        WidgetCatalogId::TileControl => "平铺背景控件 (TileControl)",
        WidgetCatalogId::Shield => "双段状态徽章 (Shield)",
        WidgetCatalogId::StepBarWizard => "步骤向导容器 (StepBarWizard)",
        WidgetCatalogId::CheckBoxWithDescription => "带说明复选框 (CheckBoxWithDescription)",
        WidgetCatalogId::FlipSide => "双面翻转卡片 (FlipSide)",
        WidgetCatalogId::AnalogClock => "指针时钟 (AnalogClock)",
        WidgetCatalogId::Magnifier => "像素放大镜 (Magnifier)",
        WidgetCatalogId::ExcelColumnFilterTable => "列筛选数据表 (ExcelColumnFilterTable)",
        WidgetCatalogId::SplashScreen => "启动画面宿主 (SplashScreen)",
        WidgetCatalogId::ExpressionNumberBox => "表达式数字框 (ExpressionNumberBox)",
        WidgetCatalogId::LiveChartsSuite => "多形态图表套件 (LiveChartsSuite)",
        WidgetCatalogId::ShortcutKeyVisual => "按键帽视觉展示 (ShortcutKeyVisual)",
        WidgetCatalogId::ShortcutHint => "快捷键提示 (ShortcutHint)",
        WidgetCatalogId::CornerPreview => "圆角实时预览 (CornerPreview)",
        WidgetCatalogId::CopyButton => "复制按钮 (CopyButton)",
        WidgetCatalogId::WizardSteps => "向导进度步进 (WizardSteps)",
        WidgetCatalogId::TransferStage => "景深迁移舞台 (TransferStage)",
        WidgetCatalogId::PanelStack => "垂直折叠面板栈 (PanelStack)",
    }
}

/// 按激活语言返回目录组件的卡片简介（穷举覆盖全部目录组件）。
#[must_use]
#[deny(unreachable_patterns)]
pub const fn component_description_localized(
    id: WidgetCatalogId,
    locale: unbound_app::Locale,
) -> &'static str {
    if !locale.is_zh() {
        return component_description(id);
    }
    match id {
        WidgetCatalogId::ExpanderGroup => "带稳定标题节点标识的可折叠分组面板。",
        WidgetCatalogId::InfoBar => "带严重级别标识与可选关闭按钮的信息提示栏。",
        WidgetCatalogId::AlertDialog => "居中于视口的破坏性操作确认对话框。",
        WidgetCatalogId::PersonPicture => "带在线状态指示器的首字母个人头像。",
        WidgetCatalogId::InfoBadge => "可关闭的交互式徽章胶囊，构成徽章模块的交互部分。",
        WidgetCatalogId::BreadcrumbBar => "逐级可独立命中点击的层级面包屑导航条。",
        WidgetCatalogId::Button => "扁平按钮：包含阴影、表面、标签、边框与焦点环。",
        WidgetCatalogId::CanvasToolbar => "面向无限画布的悬浮缩放与工具切换栏。",
        WidgetCatalogId::Chart => "带坐标轴与悬停十字准线的折线数据图表。",
        WidgetCatalogId::CheckBox => "带塑形勾选记号与文字标签的复选框。",
        WidgetCatalogId::CodeBlock => "支持语法高亮与一键复制的代码展示块。",
        WidgetCatalogId::ColorPicker => "HSVA 取色区域并实时输出 HEX / OKLCH 色值。",
        WidgetCatalogId::ColorSwatch => "带选中高亮环的主题强调色块。",
        WidgetCatalogId::ComboBoxEditable => "带实时过滤建议列表的可编辑下拉组合框。",
        WidgetCatalogId::CommandPalette => "支持模糊搜索与快捷键提示的命令面板。",
        WidgetCatalogId::Containers => "由容器模块绘制的页眉 / 正文 / 页脚卡片表面。",
        WidgetCatalogId::ContextMenu => "驱动菜单发射器的右键定位上下文菜单状态机。",
        WidgetCatalogId::CurveEditor => "带可拖拽控制点手柄的贝塞尔曲线编辑器。",
        WidgetCatalogId::CalendarDatePicker => "折叠态日期触发器，点击可展开日历浮层。",
        WidgetCatalogId::CalendarView => "支持单日选择的月历视图控件。",
        WidgetCatalogId::DatePicker => "月 / 日 / 年三列滚轮式日期选择器。",
        WidgetCatalogId::Divider => "支持可选居中文字标签的细线分割符。",
        WidgetCatalogId::Dock => "支持拖拽停靠布局的多页签工作区面板。",
        WidgetCatalogId::SplitView => "带视口遮罩层的侧边抽屉拆分视图。",
        WidgetCatalogId::DropDownButton => "右侧带固定下拉箭头、用于展开菜单的按钮。",
        WidgetCatalogId::FileDrop => "具备空闲态与拖入悬停态的文件拖拽放置区。",
        WidgetCatalogId::Form => "带必填星号标记与校验反馈信息的表单字段。",
        WidgetCatalogId::Gizmo => "带尺寸气泡读数的八手柄变换操控器。",
        WidgetCatalogId::HoverCard => "锚定于触发控件的富内容悬停预览卡片。",
        WidgetCatalogId::HyperlinkButton => "无边框强调色文字按钮，带悬停与按压薄纱。",
        WidgetCatalogId::Image => "绑定至图集图层的纹理四边形视图。",
        WidgetCatalogId::MenuFlyout => "包含操作行、分隔线与快捷键标注的弹出菜单。",
        WidgetCatalogId::MenuBar => "支持键盘焦点遍历的顶层菜单栏。",
        WidgetCatalogId::Minimap => "覆盖世界边界的视口缩略导航小地图。",
        WidgetCatalogId::ContentDialog => "带焦点陷阱与背景遮罩的居中内容对话框。",
        WidgetCatalogId::NodeGraph => "带输入输出端口与贝塞尔连线的节点蓝图。",
        WidgetCatalogId::NumberBox => "支持数学表达式求值的步进数字输入框。",
        WidgetCatalogId::Overlay => "纯定位记账浮层栈，本身不发射可见图元。",
        WidgetCatalogId::Flyout => "带方向指向箭头的锚定浮出弹出层。",
        WidgetCatalogId::ProgressBar => "由当前数值驱动的确定态水平进度条。",
        WidgetCatalogId::PropertyGrid => "支持分组与属性重置点的检视器属性网格。",
        WidgetCatalogId::RadioButton => "单选组内的单行互斥单选按钮。",
        WidgetCatalogId::RichTextBlock => "将 Markdown 解析为多样式文本段的富文本块。",
        WidgetCatalogId::RichTextLine => {
            "支持等宽字体与彩色 TextSpan 的单行富文本控件，无单色回退。"
        }
        WidgetCatalogId::Ruler => "带可拖拽辅助参考线的画布标尺。",
        WidgetCatalogId::ScrollView => "配备真实可拖拽滚动条的可滚动视口。",
        WidgetCatalogId::SelectorBar => "单选分段胶囊中的未选中槽位控件。",
        WidgetCatalogId::ComboBox => "展示当前选中值的收起态下拉选择触发器。",
        WidgetCatalogId::Skeleton => "带微光动画的加载骨架占位符。",
        WidgetCatalogId::Slider => "带拇指滑块与步进刻度的连续轨道滑块。",
        WidgetCatalogId::SplitPane => "双窗格之间带可拖拽分割条的拆分容器。",
        WidgetCatalogId::ToggleSwitch => "带塑形文字标签的开 / 关切换开关。",
        WidgetCatalogId::Table => "带列头与虚拟化行窗口的基础数据表。",
        WidgetCatalogId::TabView => "带关闭按钮的选项卡槽位视图。",
        WidgetCatalogId::TagInput => "带行内文本编辑器的可移除标签输入控件。",
        WidgetCatalogId::TextBoxMultiline => "带行号边栏的多行文本编辑区域。",
        WidgetCatalogId::TextBox => "带光标闪烁与文本选区的单行输入框。",
        WidgetCatalogId::Toast => "带倒计时与弹簧入场动画的吐司通知。",
        WidgetCatalogId::CommandBar => "水平排列按钮与切换项的命令工具栏。",
        WidgetCatalogId::ToolTip => "带延迟显示与窗口边界自动翻转的工具提示。",
        WidgetCatalogId::TreeView => "支持展开折叠与键盘导航的树形目录行。",
        WidgetCatalogId::ListView => "基于树状数组（Fenwick）的变高虚拟列表行。",
        WidgetCatalogId::Expander => "带平滑弹簧展开进度的单节折叠面板。",
        WidgetCatalogId::SettingsCard => "对齐 Windows Community Toolkit 的 Win11 设置项卡片。",
        WidgetCatalogId::SettingsExpander => {
            "带头部卡片与可展开分隔子项列表的 Win11 设置折叠容器。"
        }
        WidgetCatalogId::Masonry => "最短列自适应瀑布流网格与固定比例盒。",
        WidgetCatalogId::PipsPager => "带省略号折叠与页容量信息的页码导航条。",
        WidgetCatalogId::PasswordBox => "带按住显密按钮的掩码密码输入框。",
        WidgetCatalogId::Stepper => "支持水平或垂直布局的多步骤进度指示器。",
        WidgetCatalogId::AutoSuggestBox => "带前缀过滤与实时建议徽章的自动建议输入框。",
        WidgetCatalogId::Banner => "通栏顶部全局状态通知与恢复操作横幅。",
        WidgetCatalogId::Cascader => "多层级联选项选择器。",
        WidgetCatalogId::DateRangePicker => "带快捷预设的双月历日期区间选择器。",
        WidgetCatalogId::HotkeyInput => "带键位冲突状态提示的实时 KeyChord 快捷键录制框。",
        WidgetCatalogId::PinInput => "支持整段粘贴自动拆分的分段验证码输入框。",
        WidgetCatalogId::Popconfirm => "面向破坏性操作的锚定气泡二次确认框。",
        WidgetCatalogId::RatingControl => "支持半星精度的五星评分控件。",
        WidgetCatalogId::RepeatButton => "长按并在初次延迟后持续触发重复点击的按钮。",
        WidgetCatalogId::ProgressRing => "连续旋转加载圆环与遮罩锁定层。",
        WidgetCatalogId::TimePicker => "支持时、分、秒步进调节的时间选择器。",
        WidgetCatalogId::Transfer => "支持批量转移条目的双栏穿梭列表。",
        WidgetCatalogId::FlipView => "带指示圆点与弹簧吸附切换的轮播视图。",
        WidgetCatalogId::CodeEditor => "带行号边栏与当前行高亮的可编辑代码表面。",
        WidgetCatalogId::DataGrid => "支持单元格选中的可编辑虚拟化电子表格网格。",
        WidgetCatalogId::Timeline => "带状态节点与时间戳的按序事件时间轴。",
        WidgetCatalogId::TimelineTrack => "带播放头拖动的动画多轨关键帧轨道表。",
        WidgetCatalogId::Tour => "带目标挖空聚光灯与说明气泡的漫游引导层。",
        WidgetCatalogId::Watermark => "不拦截交互的平铺安全水印覆盖层。",
        WidgetCatalogId::AspectRatioBox => "维持固定宽高比例的布局约束容器。",
        WidgetCatalogId::AvatarGroup => "带溢出计数徽章的叠放头像组。",
        WidgetCatalogId::Chip => "带关闭按钮的交互式过滤标签胶囊。",
        WidgetCatalogId::EmptyState => "带主操作按钮的居中空状态占位视图。",
        WidgetCatalogId::GradientEditor => "带可拖拽色标的渐变色阶编辑器。",
        WidgetCatalogId::FontIcon => "带圆角容器与尺寸控制的矢量字体图标。",
        WidgetCatalogId::LoadingOverlay => "铺满卡片并居中显示旋转加载器的等待遮罩。",
        WidgetCatalogId::NinePatch => "固定四角边框比例的九宫格拉伸图像。",
        WidgetCatalogId::StackPanel => "按 Z 轴顺序层叠排列子元素的堆叠容器。",
        WidgetCatalogId::StatusBar => "按段对齐排列的桌面底部状态栏。",
        WidgetCatalogId::Wrap => "超出宽度自动换行的流式布局容器。",
        WidgetCatalogId::SplitButton => "主操作按钮与右侧下拉菜单触发器的组合按钮。",
        WidgetCatalogId::ToggleButton => "带按下锁定态的双态切换按钮。",
        WidgetCatalogId::ToggleSplitButton => "主操作区保持选中切换状态的分割按钮。",
        WidgetCatalogId::TreeTable => "支持行展开折叠的多列层级树形数据表。",
        WidgetCatalogId::MultiSplit => "带可拖拽分割线的多栏尺寸可调容器。",
        WidgetCatalogId::Descriptions => "面向结构化属性的标签-数值摘要展示列表。",
        WidgetCatalogId::VirtualMasonry => "面向异构条目的虚拟化交错多列瀑布流。",
        WidgetCatalogId::TerminalView => "支持 ANSI 样式着色的虚拟化终端日志视图。",
        WidgetCatalogId::AddressBar => "兼具路径面包屑与完整路径编辑的双模地址栏。",
        WidgetCatalogId::GenericDataTable => "支持多列排序、拼音/双拼过滤与底部汇总的虚拟数据表。",
        WidgetCatalogId::PipelineView => "渲染通道与构建流水线各阶段耗时检视器。",
        WidgetCatalogId::Pivot => "Win11 二级导航页签条：纯文字标签配选中强调下划线。",
        WidgetCatalogId::QueryBuilder => "带字段、操作符与值行的可视化 AND/OR 过滤规则构建器。",
        WidgetCatalogId::SchemaForm => "带脏状态跟踪与条件显隐的声明式 Schema 表单。",
        WidgetCatalogId::ShortcutBar => "带冲突检测的上下文按键帽快捷键提示栏。",
        WidgetCatalogId::ShortcutManager => {
            "支持键鼠滚轮录制、7 种触发时机、多步序列与冲突仲裁的管理面板。"
        }
        WidgetCatalogId::PerformanceMonitor => {
            "支持紧凑胶囊、亚克力浮层与嵌入式面板的实时帧率与 GPU/CPU 性能监测组件。"
        }
        WidgetCatalogId::TaskHud => "带取消操作入口的后台任务进度堆栈浮窗。",
        WidgetCatalogId::NavigationView => {
            "全高导航面板：包含分组标题、选中/悬停行、徽章与固定页脚。"
        }
        WidgetCatalogId::RichEditBox => "WinUI 3 风格的富文本编辑区域。",
        WidgetCatalogId::GridView => "等尺寸网格单元，带选中边框与悬停圆角反馈。",
        WidgetCatalogId::ListBox => "带主强调色指示条的经典单选列表框。",
        WidgetCatalogId::CommandBarFlyout => "带末尾溢出菜单的迷你图标工具条浮层。",
        WidgetCatalogId::AppBarButton => "带悬停与按压薄纱的紧凑命令栏图标按钮。",
        WidgetCatalogId::AppBarToggleButton => "选中时带主强调色下划线的命令栏切换按钮。",
        WidgetCatalogId::AppBarSeparator => "命令栏分组间的 1 像素垂直分隔线。",
        WidgetCatalogId::SwipeControl => "左右滑动可揭示前后操作槽位的列表行容器。",
        WidgetCatalogId::RefreshContainer => "位于可滚动内容区顶部的下拉刷新指示容器。",
        WidgetCatalogId::TeachingTip => "带指向尖角、标题、正文与操作按钮的教学引导气泡。",
        WidgetCatalogId::AnnotatedScrollBar => "带刻度标签与悬停预览气泡的标注滚动条。",
        WidgetCatalogId::ItemsView => "可在列表与网格布局间无缝切换的统一集合视图。",
        WidgetCatalogId::RangeSelector => "用于选择上下界区间的双拇指范围滑块。",
        WidgetCatalogId::RadialGauge => "带刻度线与扫描指针的环形仪表盘。",
        WidgetCatalogId::OrbitView => "将节点均匀排布在圆形轨道上的环绕视图。",
        WidgetCatalogId::BladeView => "带激活标题栏的水平多级刀片展开面板。",
        WidgetCatalogId::HeaderedContentControl => "内容区域上方带共享标题条的组合容器。",
        WidgetCatalogId::ImageCropper => "带八个缩放手柄与四角遮罩的图像裁剪框。",
        WidgetCatalogId::HexView => {
            "支持百万字节级虚拟滚动、结构体字段高亮与偏移定位的十六进制查看器。"
        }
        WidgetCatalogId::PixelInspector => "悬停显示像素坐标、RGBA 通道值与缩放倍率的探针浮层。",
        WidgetCatalogId::Viewport2D => "支持缩放、平移、棋盘格背景与高倍率像素网格的 2D 纹理视口。",
        WidgetCatalogId::CustomViewport => "面向外部 GPU 离屏渲染管线的领域无关通用视口容器。",
        WidgetCatalogId::Grid => "支持比例星号与固定轨道的行列网格布局面板。",
        WidgetCatalogId::Canvas => "按绝对 X/Y 坐标定位子元素的自由画布布局面板。",
        WidgetCatalogId::RelativePanel => "依据兄弟节点与容器边缘约束排布子元素的相对布局面板。",
        WidgetCatalogId::VariableSizedWrapGrid => "支持条目跨多行多列排布的自适应换行瓦片网格。",
        WidgetCatalogId::Viewbox => "将单个子元素按比例缩放或拉伸以适配容器边界的视图盒。",
        WidgetCatalogId::ContentPresenter => "带内边距与对齐控制的内容模板承载呈现器。",
        WidgetCatalogId::TwoPaneView => "可根据可用空间在宽屏与竖屏模式间自适应切换的双窗格布局。",
        WidgetCatalogId::TextBlock => "支持自动换行与省略裁剪的轻量只读文本块。",
        WidgetCatalogId::RichTextBlockOverflow => "承接富文本块溢出内容的连续多栏排版容器。",
        WidgetCatalogId::RadioButtons => "带标题的多列互斥单选按钮分组容器。",
        WidgetCatalogId::AppBarElementContainer => "用于在命令栏中承载任意自定义内容的包装容器。",
        WidgetCatalogId::SymbolIcon => "使用内置 Segoe Fluent 符号字形的矢量图标。",
        WidgetCatalogId::BitmapIcon => "支持单色着色或原色显示的位图资源图标。",
        WidgetCatalogId::PathIcon => "基于 SVG 路径几何数据绘制的矢量图标。",
        WidgetCatalogId::ImageIcon => "直接展示栅格或矢量图像源的图标控件。",
        WidgetCatalogId::SplitMenuFlyoutItem => "将主操作与次级子菜单合二为一的分割菜单项。",
        WidgetCatalogId::ItemsControl => "不可选的基础数据项集合呈现容器。",
        WidgetCatalogId::ItemsRepeater => "由自定义布局驱动的高性能虚拟化重复器。",
        WidgetCatalogId::SemanticZoom => "在详情视图与分组索引间切换的双视图容器。",
        WidgetCatalogId::ScrollViewer => "内置滚动条的经典 XAML 滚动与缩放容器。",
        WidgetCatalogId::ScrollPresenter => "支撑平移、缩放与吸附点的底层滚动视口原语。",
        WidgetCatalogId::Frame => "维护前进后退栈与页面切换的导航容器。",
        WidgetCatalogId::TitleBar => "含拖拽区域与窗口控制按钮的融合标题栏。",
        WidgetCatalogId::MediaTransportControls => "含播放、时间轴、音量与全屏的媒体传输条。",
        WidgetCatalogId::MediaPlayerElement => "集成传输控制条的音视频播放表面。",
        WidgetCatalogId::AnimatedIcon => "在悬停、按下与展开间插值的矢量动态图标。",
        WidgetCatalogId::AnimatedVisualPlayer => "硬件加速的 Lottie 与矢量动画播放宿主。",
        WidgetCatalogId::ParallaxView => "随滚动驱动前景与背景深度视差的容器。",
        WidgetCatalogId::WebView2 => "基于 Chromium 的嵌入式网页宿主表面。",
        WidgetCatalogId::CaptureElement => "绑定系统媒体捕获流的实时相机预览表面。",
        WidgetCatalogId::SwapChainPanel => "嵌入可视树的高性能图形交换链合成面板。",
        WidgetCatalogId::AppWindow => "管理呈现器、标题栏与边界的顶层窗口宿主。",
        WidgetCatalogId::MapControl => "带地理标记点与相机控制的交互式地图视口。",
        WidgetCatalogId::LottieVisualSource => "驱动矢量播放器的 JSON Lottie 动画源。",
        WidgetCatalogId::InkCanvas => "支持笔刷工具栏的压感数字墨迹画布。",
        WidgetCatalogId::InkPresenter => "低延迟数字墨迹输入与笔迹渲染层。",
        WidgetCatalogId::TableViewWasdk => "Windows App SDK 实验性可编辑排序表格。",
        WidgetCatalogId::ChartWasdk => "Windows App SDK 实验性笛卡尔图表。",
        WidgetCatalogId::MarkdownTextBlock => {
            "原生渲染标题、代码块、引用与链接的 Markdown 文本块。"
        }
        WidgetCatalogId::UniformGrid => "按统一行高与列宽排列子项的社区等距网格容器。",
        WidgetCatalogId::ConstrainedBox => "按纵横比、缩放或像素倍数约束子内容尺寸的容器。",
        WidgetCatalogId::DockPanel => "支持四边停靠与末项自动填充的社区停靠布局面板。",
        WidgetCatalogId::SwitchPresenter => "按绑定值匹配分支并动态切换展示内容的呈现器。",
        WidgetCatalogId::HeaderedItemsControl => "自带顶部标题栏的社区集合条目容器。",
        WidgetCatalogId::HeaderedTreeView => "自带顶部标题栏的社区层级树形视图。",
        WidgetCatalogId::PropertySizer => "通过拖拽直接调节绑定数值属性的社区调尺寸手柄。",
        WidgetCatalogId::ContentSizer => "附着目标容器边缘并拖拽缩放尺寸的社区手柄。",
        WidgetCatalogId::ColorPickerButton => "带色块预览与弹出调色板的紧凑社区取色按钮。",
        WidgetCatalogId::WrapLayout => "按行或列自动换行的社区流式条目布局容器。",
        WidgetCatalogId::StaggeredLayout => "将不等高卡片均衡排布到多列的社区瀑布流布局。",
        WidgetCatalogId::Segmented => "支持单选或多选模式的社区分段胶囊选择器。",
        WidgetCatalogId::LayoutTransformControl => "在布局测量阶段应用旋转或缩放变换的社区容器。",
        WidgetCatalogId::MetadataControl => "以圆点分隔展示紧凑元数据条目的社区信息条。",
        WidgetCatalogId::TabbedCommandBar => "提供轻量 Ribbon 风格多页签动作区的社区命令栏。",
        WidgetCatalogId::RichSuggestBox => "支持前缀触发提及与内联标签建议的社区输入框。",
        WidgetCatalogId::DataTablePanel => "带表头与可调列宽的轻量表格列对齐面板。",
        WidgetCatalogId::CanvasLayout => "按显式坐标定位虚拟化条目的画布布局器。",
        WidgetCatalogId::StackedNotificationsBehavior => {
            "按队列依次堆叠展示信息栏或吐司通知的行为容器。"
        }
        WidgetCatalogId::AttachedShadow => "无需外层包装面板即可附加卡片投影的层次阴影系统。",
        WidgetCatalogId::PipelineVisual => "声明式组合着色器与视觉特效管线的渲染宿主。",
        WidgetCatalogId::RadialGradientBrush => "支持焦点原点、半径与扩散模式的径向渐变画刷。",
        WidgetCatalogId::TransitionHelper => "协调元素形变与共享轴过渡的状态转场助手。",
        WidgetCatalogId::CameraPreview => "封装采集初始化与设备切换的实时摄像头预览控件。",
        WidgetCatalogId::RivePlayer => "驱动交互式矢量状态机动画的 Rive 播放器宿主。",
        WidgetCatalogId::Eyedropper => "带放大镜预览的屏幕与窗口像素取色器控件。",
        WidgetCatalogId::MarqueeText => "面向溢出状态文本的平滑水平滚动跑马灯横幅。",
        WidgetCatalogId::AdaptiveGridView => "按容器宽度自动计算列数与项宽的响应式网格视图。",
        WidgetCatalogId::DropShadowPanel => "为任意子元素附加可配置高度投影的包装面板。",
        WidgetCatalogId::HeaderedTextBlock => "将弱化标题与可选正文字段成对展示的只读文本块。",
        WidgetCatalogId::OpacityMaskView => "对任意子视觉节点施加 Alpha 透明遮罩的合成容器。",
        WidgetCatalogId::DockLayout => "面向 ItemsRepeater 的虚拟化四边停靠布局器。",
        WidgetCatalogId::UniformGridLayout => "面向集合控件的等尺寸单元虚拟化网格布局器。",
        WidgetCatalogId::CanvasView => "在绝对坐标画布上承载数据绑定条目的集合视图。",
        WidgetCatalogId::TokenView => "支持键盘导航与移除操作的过滤令牌胶囊集合控件。",
        WidgetCatalogId::ImageEx => "支持异步缓存、占位图与淡入过渡的增强图像控件。",
        WidgetCatalogId::TileControl => "支持滚动视差同步的无缝平铺背景图像控件。",
        WidgetCatalogId::Shield => "由标签段与语义值段组成的 Shields.io 风格双段徽章。",
        WidgetCatalogId::StepBarWizard => "结合步骤进度指示器与多步过渡向导的社区容器。",
        WidgetCatalogId::CheckBoxWithDescription => "为主标签附加次级说明文字的设置页复选框。",
        WidgetCatalogId::FlipSide => "支持正反面平滑 3D 翻转切换的双面内容卡片容器。",
        WidgetCatalogId::AnalogClock => "带时分秒三针与刻度的 Fluent 风格指针时钟表盘。",
        WidgetCatalogId::Magnifier => "面向设计与调试场景的局部像素放大镜检视器。",
        WidgetCatalogId::ExcelColumnFilterTable => "带列头多选筛选与三态排序的 Excel 风格数据表。",
        WidgetCatalogId::SplashScreen => "平滑过渡进入主应用外壳的启动闪屏窗口宿主。",
        WidgetCatalogId::ExpressionNumberBox => "支持内联算术表达式求值与边界约束的增强数字框。",
        WidgetCatalogId::LiveChartsSuite => "覆盖直角、极坐标与饼环形态的交互式图表套件。",
        WidgetCatalogId::ShortcutKeyVisual => "Win11 PowerToys 风格的快捷键按键帽视觉展示控件。",
        WidgetCatalogId::ShortcutHint => {
            "支持多平台方言、连击序列、鼠标微图元与防溢出四级降级的通用快捷键提示。"
        }
        WidgetCatalogId::CornerPreview => {
            "同屏对比大尺寸超椭圆主样本、CSS n=2 参考轮廓线与微缩语义控件的实时圆角预览。"
        }
        WidgetCatalogId::CopyButton => {
            "常显低对比、卡片悬停或聚焦升对比的复制按钮，内置 40px 卡片沟槽契约与复制成功反馈。"
        }
        WidgetCatalogId::WizardSteps => {
            "一条连接线串联带居中标题的圆形节点，区分已完成、当前、未开始与失败，并提供单 Tab 停靠点的方向键导航。"
        }
        WidgetCatalogId::TransferStage => {
            "Fluent 景深叠层迁移流转舞台，呈现双端三层玻璃文件夹、扫描光桥、弧线文件流与速率通道状态。"
        }
        WidgetCatalogId::PanelStack => {
            "Fluent 2 垂直可折叠、可拖拽排序面板栈，支持固定/弹性混排、Alt+Click 独奏反转、右侧独立操作槽与右键开关菜单。"
        }
    }
}

/// 每个目录组件的中英文搜索关键词（支持全拼、小鹤/多方案双拼与首字母检索）。
#[must_use]
#[deny(unreachable_patterns)]
pub const fn component_search_keywords(id: WidgetCatalogId) -> &'static str {
    match id {
        WidgetCatalogId::ExpanderGroup => "折叠面板 手风琴 expander group",
        WidgetCatalogId::AddressBar => "地址栏 路径导航 面包屑 address bar",
        WidgetCatalogId::InfoBar => "信息栏 警告提示 横幅 info bar",
        WidgetCatalogId::AlertDialog => "确认对话框 弹窗 alert dialog",
        WidgetCatalogId::AspectRatioBox => "宽高比容器 比例盒 aspect ratio",
        WidgetCatalogId::AutoSuggestBox => "自动建议框 自动补全输入建议 auto suggest box",
        WidgetCatalogId::PersonPicture => "个人头像 用户状态 person picture",
        WidgetCatalogId::AvatarGroup => "头像组 叠放头像 avatar group",
        WidgetCatalogId::InfoBadge => "信息徽章 标记 info badge",
        WidgetCatalogId::Banner => "全局横幅 顶部通知 banner",
        WidgetCatalogId::BreadcrumbBar => "面包屑 路径导航 breadcrumb bar",
        WidgetCatalogId::Button => "按钮 点击 触发器 button",
        WidgetCatalogId::CanvasToolbar => "画布工具栏 缩放工具 canvas toolbar",
        WidgetCatalogId::FlipView => "翻转视图 轮播走马灯 flip view",
        WidgetCatalogId::Cascader => "级联选择器 多级下拉 cascader",
        WidgetCatalogId::Chart => "图表 折线图 渲染耗时曲线 chart",
        WidgetCatalogId::CheckBox => "复选框 勾选框 check box",
        WidgetCatalogId::Chip => "标签胶囊 过滤标签 chip",
        WidgetCatalogId::CodeBlock => "代码块 语法高亮 code block",
        WidgetCatalogId::CodeEditor => "代码编辑器 着色器编辑 code editor",
        WidgetCatalogId::Expander => "可展开面板 展开收起 expander",
        WidgetCatalogId::SettingsCard => "设置卡片 settings card win11",
        WidgetCatalogId::SettingsExpander => "设置折叠卡片 settings expander win11",
        WidgetCatalogId::ColorPicker => "颜色选择器 调色盘 材质球色彩 color picker",
        WidgetCatalogId::ColorSwatch => "颜色色块 品牌色板 调色板方块 color swatch",
        WidgetCatalogId::ComboBoxEditable => "可编辑下拉框 组合框 combo box editable",
        WidgetCatalogId::CommandPalette => "命令面板 快捷指令搜索 command palette",
        WidgetCatalogId::Containers => "卡片容器 面板 containers card",
        WidgetCatalogId::ContextMenu => "右键菜单 上下文菜单 context menu",
        WidgetCatalogId::CurveEditor => "曲线编辑器 贝塞尔动画曲线 curve editor",
        WidgetCatalogId::DataGrid => "数据网格 电子表格 data grid",
        WidgetCatalogId::CalendarDatePicker => "日期触发器 日历弹层 calendar date picker",
        WidgetCatalogId::CalendarView => "日历视图 月历 calendar view",
        WidgetCatalogId::DatePicker => "日期选择器 滚轮日期 月日年 date picker",
        WidgetCatalogId::DateRangePicker => "日期区间选择器 date range picker",
        WidgetCatalogId::Descriptions => "描述列表 属性键值对 descriptions",
        WidgetCatalogId::Divider => "分割线 分隔符 divider",
        WidgetCatalogId::Dock => "停靠面板 工作区多窗格 dock",
        WidgetCatalogId::SplitView => "拆分视图 侧边抽屉 split view",
        WidgetCatalogId::DropDownButton => "下拉按钮 菜单触发器 drop down button",
        WidgetCatalogId::EmptyState => "空状态 占位提示 empty state",
        WidgetCatalogId::FileDrop => "文件拖拽上传 资产导入 file drop",
        WidgetCatalogId::Form => "表单 校验字段 form",
        WidgetCatalogId::GenericDataTable => {
            "泛型数据表格 拼音双拼过滤 排序汇总 generic data table"
        }
        WidgetCatalogId::Gizmo => "变换操控器 旋转缩放手柄 gizmo",
        WidgetCatalogId::GradientEditor => "渐变编辑器 色阶条 gradient editor",
        WidgetCatalogId::HotkeyInput => "快捷键录制 键位绑定 hotkey input",
        WidgetCatalogId::HoverCard => "悬停预览卡 浮窗卡片 hover card",
        WidgetCatalogId::HyperlinkButton => "超链接按钮 强调色文字 hyperlink button",
        WidgetCatalogId::FontIcon => "字体图标 矢量图标 font icon",
        WidgetCatalogId::Image => "图像 纹理贴图预览 image",
        WidgetCatalogId::LoadingOverlay => "加载遮罩 等待浮层 loading overlay",
        WidgetCatalogId::Masonry => "瀑布流布局 资产墙 masonry",
        WidgetCatalogId::MenuFlyout => "菜单浮出 下拉菜单 menu flyout",
        WidgetCatalogId::MenuBar => "菜单栏 顶部菜单 menu bar",
        WidgetCatalogId::Minimap => "小地图 缩略导航 minimap",
        WidgetCatalogId::ContentDialog => "内容对话框 模态框 弹窗 content dialog",
        WidgetCatalogId::MultiSplit => "多列分割面板 可调分栏 multi split",
        WidgetCatalogId::NinePatch => "九宫格拉伸图 nine patch",
        WidgetCatalogId::NodeGraph => "节点图 着色器管线蓝图 node graph",
        WidgetCatalogId::NumberBox => "数字框 数值输入 步进器 number box",
        WidgetCatalogId::Overlay => "浮层栈 弹出定位层 overlay",
        WidgetCatalogId::PipsPager => "页码导航 分页器 pips pager",
        WidgetCatalogId::PasswordBox => "密码输入框 掩码 显密 password box",
        WidgetCatalogId::PinInput => "验证码输入框 PIN码 pin input",
        WidgetCatalogId::PipelineView => "渲染管线视图 阶段耗时分析 着色器管线 pipeline view",
        WidgetCatalogId::Pivot => "页签条 二级导航 pivot tabs",
        WidgetCatalogId::Popconfirm => "气泡确认框 删除确认 popconfirm",
        WidgetCatalogId::Flyout => "浮出控件 锚定弹窗 flyout",
        WidgetCatalogId::ProgressBar => "进度条 progress bar",
        WidgetCatalogId::PropertyGrid => "属性网格 检视器面板 property grid",
        WidgetCatalogId::QueryBuilder => "查询构建器 过滤规则树 query builder",
        WidgetCatalogId::RadioButton => "单选按钮 单选组 radio button",
        WidgetCatalogId::RatingControl => "评分控件 星级评分 rating control",
        WidgetCatalogId::RepeatButton => "长按重复按钮 连续触发 repeat button",
        WidgetCatalogId::RichTextBlock => "富文本块 Markdown渲染 rich text block",
        WidgetCatalogId::RichTextLine => "rich text line textspan syntax highlight monospace",
        WidgetCatalogId::Ruler => "标尺 辅助参考线 ruler",
        WidgetCatalogId::SchemaForm => "声明式配置表单 属性检查器 schema form",
        WidgetCatalogId::ScrollView => "滚动视图 平滑滚轮 scroll view",
        WidgetCatalogId::SelectorBar => "选择条 分段控制器 selector bar",
        WidgetCatalogId::ComboBox => "下拉框 下拉选择器 枚举选择 combo box",
        WidgetCatalogId::ShortcutBar => "快捷键提示栏 键位冲突检测 shortcut bar",
        WidgetCatalogId::ShortcutManager => "快捷键管理面板 冲突仲裁 序列录制 shortcut manager",
        WidgetCatalogId::NavigationView => "导航视图 侧边栏 导航面板 navigation view",
        WidgetCatalogId::Skeleton => "骨架屏 加载占位 skeleton",
        WidgetCatalogId::Slider => "滑块 区间滑块 磁吸刻度 slider range snap",
        WidgetCatalogId::ProgressRing => "进度环 加载转圈 progress ring",
        WidgetCatalogId::SplitButton => "分割按钮 下拉操作按钮 split button",
        WidgetCatalogId::SplitPane => "双栏分割窗格 split pane",
        WidgetCatalogId::StackPanel => "堆叠面板 层叠容器 stack panel",
        WidgetCatalogId::StatusBar => "底部状态栏 status bar",
        WidgetCatalogId::Stepper => "步骤条 向导进度 stepper",
        WidgetCatalogId::ToggleSwitch => "切换开关 开关 toggle switch",
        WidgetCatalogId::Table => "基础数据表 虚拟行 table",
        WidgetCatalogId::TabView => "选项卡视图 标签页 tab view",
        WidgetCatalogId::TagInput => "标签输入框 多标签编辑 tag input",
        WidgetCatalogId::PerformanceMonitor => {
            "性能监测 帧率 遥测 浮窗 performance monitor fps hud"
        }
        WidgetCatalogId::TaskHud => "后台任务浮窗 烘焙进度栈 task hud",
        WidgetCatalogId::TerminalView => "终端控制台 日志视图 terminal view",
        WidgetCatalogId::TextBoxMultiline => "多行文本框 文本编辑 text box multiline",
        WidgetCatalogId::TextBox => "文本框 单行输入框 只读复制框 text box",
        WidgetCatalogId::TimePicker => "时间选择器 时分秒 time picker",
        WidgetCatalogId::Timeline => "时间轴 事件流 timeline",
        WidgetCatalogId::TimelineTrack => "关键帧轨道 动画时间线 timeline track",
        WidgetCatalogId::Toast => "轻量吐司通知 浮动提示 toast",
        WidgetCatalogId::ToggleButton => "双态切换按钮 按下锁定 toggle button",
        WidgetCatalogId::ToggleSplitButton => "切换分割按钮 选中态 toggle split button",
        WidgetCatalogId::CommandBar => "命令栏 工具栏 command bar",
        WidgetCatalogId::ToolTip => "工具提示 文字提示气泡 tool tip",
        WidgetCatalogId::Tour => "漫游引导 新手聚光灯 tour",
        WidgetCatalogId::Transfer => "穿梭框 双栏列表转移 transfer",
        WidgetCatalogId::TreeTable => "树形表格 层级数据表 tree table",
        WidgetCatalogId::TreeView => "树形视图 目录树 重命名文件 tree view",
        WidgetCatalogId::VirtualMasonry => "虚拟化瀑布流 大规模缩略图 virtual masonry",
        WidgetCatalogId::ListView => "列表视图 变高虚拟列表 list view",
        WidgetCatalogId::Watermark => "安全水印 平铺背景 watermark",
        WidgetCatalogId::Wrap => "自动换行流式布局 wrap",
        WidgetCatalogId::RichEditBox => "富文本编辑框 格式工具条 加粗斜体下划线 rich edit box",
        WidgetCatalogId::GridView => "网格视图 单元选中 悬停圆角 grid view",
        WidgetCatalogId::ListBox => "列表框 单选列表 list box",
        WidgetCatalogId::CommandBarFlyout => "命令条浮层 迷你工具条 更多菜单 command bar flyout",
        WidgetCatalogId::AppBarButton => "命令栏按钮 图标按钮 app bar button",
        WidgetCatalogId::AppBarToggleButton => "命令栏切换按钮 选中指示条 app bar toggle button",
        WidgetCatalogId::AppBarSeparator => "命令栏分隔线 app bar separator",
        WidgetCatalogId::SwipeControl => "滑动操作 左滑右滑删除归档 swipe control",
        WidgetCatalogId::RefreshContainer => "下拉刷新 刷新指示器 refresh container",
        WidgetCatalogId::TeachingTip => "教学提示 引导气泡 尖角 teaching tip",
        WidgetCatalogId::AnnotatedScrollBar => "标注滚动条 刻度标签 悬停预览 annotated scroll bar",
        WidgetCatalogId::ItemsView => "集合视图 列表网格切换 items view",
        WidgetCatalogId::RangeSelector => "区间选择器 双拇指 range selector slider",
        WidgetCatalogId::RadialGauge => "环形仪表 刻度指针 radial gauge dial",
        WidgetCatalogId::OrbitView => "环绕布局 圆形排列 orbit view",
        WidgetCatalogId::BladeView => "刀片面板 多级面板 blade view",
        WidgetCatalogId::HeaderedContentControl => "带标题内容容器 标题条 headered content control",
        WidgetCatalogId::ImageCropper => "图像裁剪 九宫格手柄 image cropper crop",
        WidgetCatalogId::HexView => "十六进制 字节查看器 结构体高亮 hex view binary inspector",
        WidgetCatalogId::PixelInspector => "像素探针 色值采样 坐标 pixel inspector rgba",
        WidgetCatalogId::Viewport2D => "2D视口 纹理视口 缩放平移 像素网格 viewport 2d pan zoom",
        WidgetCatalogId::CustomViewport => {
            "自定义视口 外部渲染 离屏视口 custom viewport gpu offscreen"
        }
        WidgetCatalogId::Grid => "网格面板 行列布局 表格布局 grid panel layout",
        WidgetCatalogId::Canvas => "绝对画布 坐标定位 自由布局 canvas absolute layout",
        WidgetCatalogId::RelativePanel => "相对定位面板 约束布局 锚点排布 relative panel layout",
        WidgetCatalogId::VariableSizedWrapGrid => {
            "可变尺寸换行网格 跨行跨列 瓦片网格 variable sized wrap grid"
        }
        WidgetCatalogId::Viewbox => "缩放视图盒 等比缩放 自适应容器 viewbox scale stretch",
        WidgetCatalogId::ContentPresenter => "内容呈现器 内容宿主 模板承载 content presenter host",
        WidgetCatalogId::TwoPaneView => "双窗格视图 自适应分栏 宽屏竖屏 two pane view dual pane",
        WidgetCatalogId::TextBlock => "文本块 只读文本 标签排版 text block label",
        WidgetCatalogId::RichTextBlockOverflow => {
            "富文本溢出块 多栏续排 富文本 rich text block overflow"
        }
        WidgetCatalogId::RadioButtons => "单选按钮组 互斥选项 分组单选 radio buttons group",
        WidgetCatalogId::AppBarElementContainer => {
            "命令栏元素容器 自定义命令项 app bar element container"
        }
        WidgetCatalogId::SymbolIcon => "符号图标 字形图标 矢量图标 symbol icon glyph",
        WidgetCatalogId::BitmapIcon => "位图图标 单色位图 图标 bitmap icon monochrome",
        WidgetCatalogId::PathIcon => "路径图标 矢量路径 svg path icon vector",
        WidgetCatalogId::ImageIcon => "图像图标 图片图标 图标 image icon",
        WidgetCatalogId::SplitMenuFlyoutItem => "分割菜单项 子菜单 弹出菜单 split menu flyout item",
        WidgetCatalogId::ItemsControl => "项集合 列表容器 items control collection",
        WidgetCatalogId::ItemsRepeater => "重复器 虚拟化 items repeater layout",
        WidgetCatalogId::SemanticZoom => "语义缩放 分组索引 semantic zoom",
        WidgetCatalogId::ScrollViewer => "滚动视图 滚动条 scroll viewer",
        WidgetCatalogId::ScrollPresenter => "滚动呈现器 视口 scroll presenter",
        WidgetCatalogId::Frame => "页面导航 导航帧 frame navigation",
        WidgetCatalogId::TitleBar => "标题栏 窗口控制按钮 title bar caption",
        WidgetCatalogId::MediaTransportControls => "媒体 播放条 media transport controls",
        WidgetCatalogId::MediaPlayerElement => "视频 播放器 media player element",
        WidgetCatalogId::AnimatedIcon => "动态图标 矢量 animated icon",
        WidgetCatalogId::AnimatedVisualPlayer => "动效播放 lottie animated visual player",
        WidgetCatalogId::ParallaxView => "视差 滚动 parallax view",
        WidgetCatalogId::WebView2 => "浏览器 网页 webview2 chromium",
        WidgetCatalogId::CaptureElement => "相机 预览 capture element webcam",
        WidgetCatalogId::SwapChainPanel => "交换链 渲染 swap chain panel directx",
        WidgetCatalogId::AppWindow => "应用窗口 顶层宿主 app window",
        WidgetCatalogId::MapControl => "地图 瓦片 map control",
        WidgetCatalogId::LottieVisualSource => "lottie 动画源 visual source",
        WidgetCatalogId::InkCanvas => "墨迹 画布 ink canvas toolbar",
        WidgetCatalogId::InkPresenter => "墨迹 笔迹 ink presenter",
        WidgetCatalogId::TableViewWasdk => "实验表格 table view wasdk",
        WidgetCatalogId::ChartWasdk => "实验图表 chart wasdk",
        WidgetCatalogId::MarkdownTextBlock => "markdown 富文本 文档 markdown text block",
        WidgetCatalogId::UniformGrid => "等距 网格 布局 uniform grid",
        WidgetCatalogId::ConstrainedBox => "约束 纵横比 缩放 constrained box aspect ratio",
        WidgetCatalogId::DockPanel => "停靠 布局 dock panel",
        WidgetCatalogId::SwitchPresenter => "条件 切换 分支 switch presenter",
        WidgetCatalogId::HeaderedItemsControl => "带标题 集合 列表 headered items control",
        WidgetCatalogId::HeaderedTreeView => "带标题 树 视图 headered tree view",
        WidgetCatalogId::PropertySizer => "属性 调尺寸 分隔 property sizer",
        WidgetCatalogId::ContentSizer => "内容 调尺寸 分隔 content sizer",
        WidgetCatalogId::ColorPickerButton => "取色 按钮 调色板 color picker button",
        WidgetCatalogId::WrapLayout => "换行 流式 布局 wrap layout",
        WidgetCatalogId::StaggeredLayout => "瀑布流 多列 布局 staggered layout masonry",
        WidgetCatalogId::Segmented => "分段 选择器 胶囊 segmented pill",
        WidgetCatalogId::LayoutTransformControl => "布局 变换 旋转 缩放 layout transform control",
        WidgetCatalogId::MetadataControl => "元数据 信息条 分隔符 metadata control",
        WidgetCatalogId::TabbedCommandBar => "多页签 命令栏 ribbon tabbed command bar",
        WidgetCatalogId::RichSuggestBox => "提及 建议 标签 输入框 rich suggest box",
        WidgetCatalogId::DataTablePanel => "数据表 列宽 表格 data table panel",
        WidgetCatalogId::CanvasLayout => "画布 坐标 虚拟布局 canvas layout",
        WidgetCatalogId::StackedNotificationsBehavior => {
            "堆叠 通知 队列 信息栏 stacked notifications behavior"
        }
        WidgetCatalogId::AttachedShadow => "附加 阴影 投影 层次 attached shadow",
        WidgetCatalogId::PipelineVisual => "特效 管线 着色器 pipeline visual",
        WidgetCatalogId::RadialGradientBrush => "径向 渐变 画刷 radial gradient brush",
        WidgetCatalogId::TransitionHelper => "转场 动画 过渡 transition helper",
        WidgetCatalogId::CameraPreview => "摄像头 相机 预览 camera preview",
        WidgetCatalogId::RivePlayer => "矢量 动画 状态机 rive player",
        WidgetCatalogId::Eyedropper => "取色 吸管 放大镜 eyedropper color",
        WidgetCatalogId::MarqueeText => "跑马灯 滚动 文本 marquee text",
        WidgetCatalogId::AdaptiveGridView => "自适应 网格 响应式 adaptive grid view",
        WidgetCatalogId::DropShadowPanel => "投影 阴影 面板 drop shadow panel",
        WidgetCatalogId::HeaderedTextBlock => "标题 文本 只读 headered text block",
        WidgetCatalogId::OpacityMaskView => "透明 遮罩 合成 opacity mask view",
        WidgetCatalogId::DockLayout => "停靠 虚拟 布局 dock layout",
        WidgetCatalogId::UniformGridLayout => "等距 网格 虚拟布局 uniform grid layout",
        WidgetCatalogId::CanvasView => "画布 坐标 集合 canvas view",
        WidgetCatalogId::TokenView => "令牌 标签 胶囊 token view chip",
        WidgetCatalogId::ImageEx => "增强 图像 缓存 淡入 image ex",
        WidgetCatalogId::TileControl => "平铺 背景 视差 tile control",
        WidgetCatalogId::Shield => "徽章 状态 标签 shield badge devwinui",
        WidgetCatalogId::StepBarWizard => "步骤 向导 step bar morphing wizard devwinui",
        WidgetCatalogId::CheckBoxWithDescription => {
            "复选框 说明 描述 checkbox with description devwinui"
        }
        WidgetCatalogId::FlipSide => "翻转 双面 卡片 flip side 3d devwinui",
        WidgetCatalogId::AnalogClock => "时钟 表盘 指针 analog clock devwinui",
        WidgetCatalogId::Magnifier => "放大镜 像素 检视 magnifier loupe devwinui",
        WidgetCatalogId::ExcelColumnFilterTable => {
            "数据表 列筛选 排序 excel column filter table winui tableview"
        }
        WidgetCatalogId::SplashScreen => "启动 闪屏 画面 splash screen winuiex",
        WidgetCatalogId::ExpressionNumberBox => {
            "表达式 数字 算术 计算 expression number box winuiex"
        }
        WidgetCatalogId::LiveChartsSuite => "图表 饼图 极坐标 livecharts suite chart",
        WidgetCatalogId::ShortcutKeyVisual => "快捷键 按键帽 keycap shortcut key visual powertoys",
        WidgetCatalogId::ShortcutHint => "快捷键 提示 键帽 shortcut hint kbd keycap sequence",
        WidgetCatalogId::CornerPreview => {
            "圆角 超椭圆 预览 曲率 corner preview superellipse squircle"
        }
        WidgetCatalogId::CopyButton => "复制 复制按钮 剪贴板 copy clipboard copybutton gutter",
        WidgetCatalogId::WizardSteps => "向导 步骤 进度 步进 流程 wizard steps stepper progress",
        WidgetCatalogId::TransferStage => {
            "迁移 流转 舞台 景深 传输 同步 安装 备份 transfer stage migration portal"
        }
        WidgetCatalogId::PanelStack => {
            "面板栈 折叠 排序 侧栏 检视器 panel stack collapsible reorderable sidebar inspector"
        }
    }
}

/// 返回组件在 `COMPONENT_EXAMPLES` 中的卡片索引。
#[must_use]
pub const fn component_card_index(id: WidgetCatalogId) -> usize {
    let mut j = 0;
    while j < SIDEBAR_COMPONENT_IDS.len() {
        if SIDEBAR_COMPONENT_IDS[j] as usize == id as usize {
            return j;
        }
        j += 1;
    }
    0
}

/// 计算滚动到 `PageId::Components` 上指定组件卡片顶部的精确垂直滚动偏移（逻辑像素）。
#[must_use]
pub fn component_scroll_offset(id: WidgetCatalogId) -> f32 {
    let target_idx = component_card_index(id);
    if target_idx == 0 {
        return 0.0;
    }
    // 页头区高度：PAGE_PAD_TOP (26) + header (140) + PAGE_HEAD_GAP (6) = 172.0
    let mut offset = 172.0_f32;
    for example in COMPONENT_EXAMPLES.iter().take(target_idx) {
        // 单张卡片高度：CARD_PAD_TOP(12) + CARD_HEAD(64) + stage_height + CODE_GAP(6) + CODE_BAR(30) + CARD_PAD_BOTTOM(10) = 122 + stage_height
        // 加卡片间距 CARD_GAP(18) = 140 + stage_height
        offset += 140.0 + example.stage_height;
    }
    offset
}

/// `examples` 是否为 `id` 挂载了卡片（可 const 比较）。
const fn hosts(examples: &[ExampleDef], id: WidgetCatalogId) -> bool {
    let mut j = 0;
    while j < examples.len() {
        if let DemoKind::Component { id: other } = examples[j].demo {
            if other as usize == id as usize {
                return true;
            }
        }
        j += 1;
    }
    false
}

/// 编译期覆盖率门禁：每个目录组件都必须映射到目标页面实际挂载的演示、
/// 出现在侧边栏列表 `SIDEBAR_COMPONENT_IDS` 中，且拥有非空的交互旋钮与导航标签。
const _: () = {
    assert!(
        SIDEBAR_COMPONENT_IDS.len() == WidgetCatalogId::COUNT,
        "SIDEBAR_COMPONENT_IDS must contain every WidgetCatalogId",
    );
    let mut i = 0;
    while i < WidgetCatalogId::COUNT {
        let id = WidgetCatalogId::ALL[i];
        let (page, _demo) = showcase_entry_for_widget(id);
        assert!(
            hosts(page.examples(), id),
            "catalog component is not mounted by its showcase page",
        );
        let idx = component_card_index(id);
        assert!(
            SIDEBAR_COMPONENT_IDS[idx] as usize == id as usize,
            "every catalog component must be present in SIDEBAR_COMPONENT_IDS",
        );
        assert!(
            !component_nav_label(id).is_empty(),
            "every catalog component must have a non-empty sidebar label",
        );
        let knobs = knobs_for_id(id);
        assert!(
            !knobs.is_empty(),
            "every showcase component must have non-empty knobs",
        );
        i += 1;
    }
};

/// 使用真实发射器渲染单个组件卡片。
pub fn component(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    if basic_input::render(ctx, id) {
        return;
    }
    if text_and_form::render(ctx, id) {
        return;
    }
    if date_and_time::render(ctx, id) {
        return;
    }
    if collections_and_data::render(ctx, id) {
        return;
    }
    if layout_and_containers::render(ctx, id) {
        return;
    }
    if navigation::render(ctx, id) {
        return;
    }
    if menus_and_toolbars::render(ctx, id) {
        return;
    }
    if dialogs_and_overlays::render(ctx, id) {
        return;
    }
    if status_media_and_scrolling::render(ctx, id) {
        return;
    }
    if canvas_graph_and_devtools::render(ctx, id) {
        return;
    }
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;

    let clicks = ctx.state.sandbox.get_clicks(id);
    let title_text = if clicks > 0 {
        format!(
            "{} • {} {}",
            id.module_name(),
            clicks,
            ctx.state.locale.pick("clicks", "次点击")
        )
    } else {
        id.module_name().to_string()
    };

    ctx.canvas.text(
        &title_text,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 12.0,
            rect.size.x - 32.0,
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );

    let knobs = knobs_for_id(id);
    let mut pad_x = 24.0_f32;
    let mut bordered = true;
    let mut active = true;
    let mut compact = false;
    let mut show_icon = true;
    let mut read_only = false;
    let mut knob_variant = 0usize;
    let mut knob_value_norm = 0.5_f32;

    if let Some(k0) = knobs.first() {
        match k0 {
            KnobSpec::Segmented { .. } => {
                knob_variant = ctx.knob(0).round().max(0.0) as usize;
            }
            KnobSpec::Toggle {
                label: "Active", ..
            } => {
                active = ctx.knob_on(0);
            }
            KnobSpec::Toggle {
                label: "Bordered", ..
            } => {
                bordered = ctx.knob_on(0);
            }
            KnobSpec::Toggle {
                label: "Compact", ..
            } => {
                compact = ctx.knob_on(0);
            }
            _ => {}
        }
    }
    if let Some(k1) = knobs.get(1) {
        match k1 {
            KnobSpec::Slider {
                label, min, max, ..
            } => {
                let span = (max - min).max(1e-5);
                knob_value_norm = ((ctx.knob(1) - min) / span).clamp(0.0, 1.0);
                if *label == "Padding" {
                    pad_x = ctx.knob(1).clamp(8.0, 32.0);
                }
            }
            KnobSpec::Segmented { .. } => {
                knob_variant = ctx.knob(1).round().max(0.0) as usize;
            }
            KnobSpec::Toggle {
                label: "Show Icon", ..
            } => {
                show_icon = ctx.knob_on(1);
            }
            KnobSpec::Toggle {
                label: "ReadOnly", ..
            } => {
                read_only = ctx.knob_on(1);
            }
            _ => {}
        }
    }

    let stage = Rect::new(
        rect.origin.x + pad_x,
        rect.origin.y + 42.0,
        (rect.size.x - pad_x * 2.0).max(40.0),
        (rect.size.y - 66.0).max(40.0),
    );
    let node = ctx.part(1);
    let checked = ctx.state.sandbox.get_toggle(id);
    let selected_idx = ctx.state.sandbox.get_selected(id);
    let selected = checked || selected_idx > 0;
    let mut state = ctx.canvas.control_state(node, false, selected);
    if matches!(
        knobs.first(),
        Some(
            KnobSpec::Toggle {
                label: "Disabled",
                ..
            } | KnobSpec::CheckBox {
                label: "Disabled",
                ..
            }
        )
    ) && ctx.knob_on(0)
    {
        state.disabled = true;
        state.phase = unbound_widgets::PointerPhase::Idle;
    }

    let value_norm = if let Some(&sandbox_val) = ctx.state.sandbox.slider_values.get(&(id as u8)) {
        (sandbox_val / 100.0).clamp(0.0, 1.0)
    } else {
        knob_value_norm
    };
    let text_step = ctx
        .state
        .sandbox
        .text_buffers
        .get(&(id as u8))
        .map_or(0, |buf| buf.len() / 8);
    let variant_idx = selected_idx
        .wrapping_add(knob_variant)
        .wrapping_add(text_step);

    let params = CatalogParams {
        value_norm,
        variant_idx,
        show_icon,
        bordered,
        active,
        compact,
        read_only,
        toggled: checked,
        click_count: clicks,
    };
    // 记录真实舞台矩形，供点击归约与连续值映射共享同一份几何真源。
    ctx.state.sandbox.set_stage_rect(id, stage);

    if id == WidgetCatalogId::CalendarView || id == WidgetCatalogId::DateRangePicker {
        let cal_w = stage.size.x.clamp(260.0, 340.0);
        let cal_h = stage.size.y.clamp(260.0, 350.0);
        let cal_x = stage.origin.x + ((stage.size.x - cal_w) * 0.5).max(0.0);
        let cal_y = stage.origin.y + ((stage.size.y - cal_h) * 0.5).max(0.0);
        let cal_rect = Rect::new(cal_x, cal_y, cal_w, cal_h);
        let cal_state = if id == WidgetCatalogId::CalendarView {
            ctx.state.sandbox.calendar_stage_rect.set(Some(cal_rect));
            &ctx.state.sandbox.calendar_view
        } else {
            ctx.state.sandbox.date_range_stage_rect.set(Some(cal_rect));
            &ctx.state.sandbox.date_range_picker
        };
        let desc = unbound_widgets::DatePickerDesc::new(cal_rect)
            .with_label(id.module_name())
            .disabled(state.disabled);
        let mut text_ctx = ctx.canvas.text_ctx(1);
        let output =
            unbound_widgets::emit_calendar_view(node, &desc, cal_state, state, &mut text_ctx);
        ctx.canvas.widget_output(id, node, &output);
        return;
    }

    // 针对多子项与连续值控件直连真实发射器并按子热区传递精确 hover / pressed 状态，
    // 彻底消除演示舞台 hover 与点击脱节。
    match id {
        WidgetCatalogId::Pivot => {
            let labels = ["Overview", "Activity", "Settings"];
            let selected = selected_idx % labels.len();
            let desc = unbound_widgets::pivot::PivotDesc::new(
                Rect::new(
                    stage.origin.x,
                    stage.origin.y,
                    stage.size.x.min(360.0),
                    unbound_widgets::pivot::PIVOT_HEIGHT,
                ),
                &labels,
            )
            .with_item_widths(&[104.0, 96.0, 88.0])
            .with_selected(selected);
            let mut out = unbound_widgets::WidgetOutput::default();
            for (idx, label) in labels.iter().enumerate() {
                let item_node = ctx.part(10 + idx as u16);
                let item_state =
                    ctx.canvas
                        .control_state(item_node, state.disabled, idx == selected);
                let item_rect = desc.item_rect(idx);
                let (quads, _) =
                    ctx.canvas
                        .layout_text(label, item_rect, 14.0, AlignX::Center, AlignY::Center);
                let item = unbound_widgets::pivot::emit_pivot_item(
                    item_node, &desc, idx, item_state, &quads,
                );
                if let Some(mut hit) = item.hit.clone() {
                    hit.node = item_node;
                    out.sub_hits.push(hit);
                }
                if let Some(a11y) = item.a11y.clone() {
                    out.sub_a11y.push((item_node, a11y));
                }
                out.append_child_primitives(item);
            }
            ctx.canvas.widget_output(id, node, &out);
            return;
        }
        WidgetCatalogId::SelectorBar => {
            let labels = ["One", "Two", "Three"];
            let selected = selected_idx % labels.len();
            let ctrl_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(320.0),
                stage.size.y.min(36.0),
            );
            let mut desc = unbound_widgets::segmented::SegmentedDesc::new(ctrl_rect, &labels);
            desc.selected = selected;
            let tokens = unbound_widgets::segmented::SegmentedTokens::standard();
            let mut out = unbound_widgets::segmented::emit_segmented_frame(&desc, tokens);
            for (idx, label) in labels.iter().enumerate() {
                let seg_node = ctx.part(10 + idx as u16);
                let seg_state = ctx
                    .canvas
                    .control_state(seg_node, state.disabled, idx == selected);
                let seg_r = desc.segment_rect(idx);
                let (quads, _) =
                    ctx.canvas
                        .layout_text(label, seg_r, 12.5, AlignX::Center, AlignY::Center);
                let seg = unbound_widgets::segmented::emit_segmented_segment(
                    seg_node, &desc, idx, seg_state, &quads, tokens,
                );
                if let Some(mut hit) = seg.hit.clone() {
                    hit.node = seg_node;
                    out.sub_hits.push(hit);
                }
                if let Some(a11y) = seg.a11y.clone() {
                    out.sub_a11y.push((seg_node, a11y));
                }
                out.append_child_primitives(seg);
            }
            ctx.canvas.widget_output(id, node, &out);
            return;
        }
        WidgetCatalogId::TabView => {
            let titles: Vec<&str> = ctx
                .state
                .sandbox
                .tab_view_tabs
                .iter()
                .map(String::as_str)
                .collect();
            let count = titles.len().max(1);
            let active = selected_idx.min(count - 1);
            let desc = unbound_widgets::tabs::TabsDesc::new(
                Rect::new(
                    stage.origin.x,
                    stage.origin.y,
                    stage.size.x,
                    stage.size.y.min(36.0),
                ),
                &titles,
            )
            .with_addable(true);
            let tabs_state = unbound_widgets::tabs::TabsState::new(active);
            // 预先解析每个标签、关闭按钮与新建按钮的真实交互态，避免与可变借用 `text_ctx` 冲突。
            let tab_states: Vec<_> = (0..desc.count())
                .map(|idx| {
                    ctx.canvas.control_state(
                        ctx.part(10 + idx as u16),
                        state.disabled,
                        idx == active,
                    )
                })
                .collect();
            let close_states: Vec<_> = (0..desc.count())
                .map(|idx| {
                    ctx.canvas
                        .control_state(ctx.part(100 + idx as u16), state.disabled, false)
                })
                .collect();
            let add_state = ctx
                .canvas
                .control_state(ctx.part(200), state.disabled, false);
            let mut text_ctx = ctx.canvas.text_ctx(1);
            let mut out = unbound_widgets::tabs::emit_tabs_with_control_states(
                node,
                &desc,
                &tabs_state,
                &mut text_ctx,
                |idx| tab_states[idx],
                |idx| close_states[idx],
                add_state,
            );
            // 将内部子节点键映射为稳定的 `Target::Demo` 部件号，供 hover 与点击路由。
            let add_raw = unbound_widgets::tabs::tab_add_node(node);
            let add_part = ctx.part(200);
            for hit in &mut out.sub_hits {
                if hit.node == add_raw {
                    hit.node = add_part;
                    continue;
                }
                for idx in 0..desc.count() {
                    if hit.node == unbound_widgets::tabs::tab_item_node(node, idx) {
                        hit.node = ctx.part(10 + idx as u16);
                        break;
                    }
                    if hit.node == unbound_widgets::tabs::tab_close_node(node, idx) {
                        hit.node = ctx.part(100 + idx as u16);
                        break;
                    }
                }
            }
            ctx.canvas.widget_output(id, node, &out);
            return;
        }
        WidgetCatalogId::NavigationView => {
            let demo_ids = [1u64, 2, 3, 9];
            let selected_item_id = demo_ids[selected_idx % demo_ids.len()];
            let toggle_part = ctx.part(200);
            let hovered_item = if ctx.canvas.hovered(toggle_part) {
                Some(unbound_widgets::navigation_view::NAVIGATION_VIEW_PANE_TOGGLE_ID)
            } else {
                demo_ids
                    .iter()
                    .enumerate()
                    .find(|(idx, _)| ctx.canvas.hovered(ctx.part(10 + *idx as u16)))
                    .map(|(_, &item_id)| item_id)
            };
            let desc = unbound_widgets::navigation_view::NavigationViewDesc::new(
                stage,
                vec![
                    unbound_widgets::navigation_view::NavigationViewMenuItem::header("Workspace"),
                    unbound_widgets::navigation_view::NavigationViewMenuItem::item(
                        unbound_widgets::navigation_view::NavigationViewItem::new(1, "Home")
                            .with_icon(unbound_icons::FluentIcon::Grid),
                    ),
                    unbound_widgets::navigation_view::NavigationViewMenuItem::item(
                        unbound_widgets::navigation_view::NavigationViewItem::new(2, "Sessions")
                            .with_icon(unbound_icons::FluentIcon::Bolt)
                            .with_info_badge("3"),
                    ),
                    unbound_widgets::navigation_view::NavigationViewMenuItem::separator(),
                    unbound_widgets::navigation_view::NavigationViewMenuItem::item(
                        unbound_widgets::navigation_view::NavigationViewItem::new(3, "Analytics")
                            .with_icon(unbound_icons::FluentIcon::Chart),
                    ),
                ],
            )
            .pane_display_mode(
                unbound_widgets::navigation_view::NavigationViewPaneDisplayMode::Left,
            )
            .open_pane_length(stage.size.x.clamp(
                180.0,
                unbound_widgets::navigation_view::NAVIGATION_VIEW_OPEN_PANE_LENGTH,
            ))
            .selected_item(Some(selected_item_id))
            .hovered_item(hovered_item)
            .footer_menu_items(vec![
                unbound_widgets::navigation_view::NavigationViewMenuItem::item(
                    unbound_widgets::navigation_view::NavigationViewItem::new(9, "Account")
                        .with_icon(unbound_icons::FluentIcon::Sliders),
                ),
            ])
            .label("Component gallery NavigationView");
            let mut nav_state =
                unbound_widgets::navigation_view::NavigationViewState::from_desc(&desc);
            nav_state.is_pane_open = ctx.state.sandbox.nav_demo_pane_open;
            nav_state.set_animations_enabled(false, &desc);
            let mut text_ctx = ctx.canvas.text_ctx(1);
            let mut nav_out = unbound_widgets::navigation_view::emit_navigation_view(
                node,
                &desc,
                state,
                &nav_state,
                &mut text_ctx,
            );
            let toggle_raw = unbound_widgets::navigation_view::navigation_view_row_node(
                node,
                unbound_widgets::navigation_view::NAVIGATION_VIEW_PANE_TOGGLE_ID,
            );
            for hit in &mut nav_out.output.sub_hits {
                if hit.node == toggle_raw {
                    hit.node = toggle_part;
                    continue;
                }
                for (idx, &item_id) in demo_ids.iter().enumerate() {
                    if hit.node
                        == unbound_widgets::navigation_view::navigation_view_row_node(node, item_id)
                    {
                        hit.node = ctx.part(10 + idx as u16);
                        break;
                    }
                }
            }
            ctx.canvas.widget_output(id, node, &nav_out.output);
            return;
        }
        WidgetCatalogId::BreadcrumbBar => {
            let crumbs = vec![
                unbound_widgets::breadcrumb::Crumb::new(1, "Root"),
                unbound_widgets::breadcrumb::Crumb::new(2, "src"),
                unbound_widgets::breadcrumb::Crumb::new(3, "main.rs"),
            ];
            let selected = selected_idx % crumbs.len();
            let desc = unbound_widgets::breadcrumb::BreadcrumbDesc::new(
                Rect::new(stage.origin.x, stage.origin.y, stage.size.x, 28.0),
                crumbs,
            );
            let slots = desc.layout(&[44.0, 36.0, 68.0]);
            let tokens = unbound_widgets::breadcrumb::BreadcrumbTokens::standard();
            let mut out = unbound_widgets::WidgetOutput::default();
            for slot in &slots {
                if let Some(idx) = slot.crumb {
                    let crumb_node = ctx.part(10 + idx as u16);
                    let control =
                        ctx.canvas
                            .control_state(crumb_node, state.disabled, idx == selected);
                    let label_text = desc.crumbs.get(idx).map_or("", |c| c.label.as_str());
                    let (quads, _) = ctx.canvas.layout_text(
                        label_text,
                        slot.rect,
                        13.0,
                        AlignX::Center,
                        AlignY::Center,
                    );
                    let crumb = unbound_widgets::breadcrumb::emit_crumb(
                        &desc, slot, control, &quads, tokens,
                    );
                    if let Some(mut hit) = crumb.hit.clone() {
                        hit.node = crumb_node;
                        out.sub_hits.push(hit);
                    }
                    out.append_child_primitives(crumb);
                }
                let sep = unbound_widgets::breadcrumb::emit_crumb_separator(&desc, slot, tokens);
                out.append_child_primitives(sep);
            }
            ctx.canvas.widget_output(id, node, &out);
            return;
        }
        WidgetCatalogId::RadioButton => {
            let labels = ["Comfortable", "Compact", "Dense"];
            let selected = selected_idx % labels.len();
            let item_w = (stage.size.x / 3.0).clamp(96.0, 140.0);
            let item_h = stage.size.y.min(36.0);
            let tokens = unbound_widgets::radio::RadioTokens::standard();
            let mut out = unbound_widgets::WidgetOutput::default();
            for (idx, &lbl) in labels.iter().enumerate() {
                let r_node = ctx.part(10 + idx as u16);
                let item_r = Rect::new(
                    stage.origin.x + idx as f32 * item_w,
                    stage.origin.y,
                    item_w - 8.0,
                    item_h,
                );
                let mut r_desc = unbound_widgets::radio::RadioDesc::new(item_r, lbl);
                r_desc.selected = idx == selected;
                let r_state = ctx
                    .canvas
                    .control_state(r_node, state.disabled, idx == selected);
                let glyphs = ctx.canvas.shape(
                    lbl,
                    unbound_math::Vec2::new(
                        item_r.origin.x + 24.0,
                        item_r.origin.y + (item_r.size.y - 12.5) * 0.5,
                    ),
                    12.5,
                );
                let r_out =
                    unbound_widgets::radio::emit_radio(r_node, &r_desc, r_state, &glyphs, tokens);
                if let Some(mut hit) = r_out.hit.clone() {
                    hit.node = r_node;
                    out.sub_hits.push(hit);
                }
                if let Some(a11y) = r_out.a11y.clone() {
                    out.sub_a11y.push((r_node, a11y));
                }
                out.append_child_primitives(r_out);
            }
            ctx.canvas.widget_output(id, node, &out);
            return;
        }
        WidgetCatalogId::MenuBar => {
            let labels = ["File", "Edit", "View"];
            let selected = selected_idx % labels.len();
            let desc = unbound_widgets::menubar::MenuBarDesc::new(
                Rect::new(
                    stage.origin.x,
                    stage.origin.y,
                    stage.size.x,
                    unbound_widgets::menubar::MENUBAR_HEIGHT,
                ),
                vec![
                    unbound_widgets::menubar::MenuBarItem::new(1, "File"),
                    unbound_widgets::menubar::MenuBarItem::new(2, "Edit"),
                    unbound_widgets::menubar::MenuBarItem::new(3, "View"),
                ],
            );
            let mut mb_state = unbound_widgets::menubar::MenuBarState::new();
            mb_state.open(selected);
            let rects = desc.layout(&[44.0, 44.0, 48.0]);
            let tokens = unbound_widgets::menubar::MenuBarTokens::standard();
            let mut out = unbound_widgets::WidgetOutput::default();
            for (idx, (item_r, _)) in rects.iter().enumerate() {
                let item_node = ctx.part(10 + idx as u16);
                let item_state =
                    ctx.canvas
                        .control_state(item_node, state.disabled, idx == selected);
                let (quads, _) = ctx.canvas.layout_text(
                    labels[idx],
                    *item_r,
                    13.0,
                    AlignX::Center,
                    AlignY::Center,
                );
                let item_out = unbound_widgets::menubar::emit_menubar_item(
                    &desc, &mb_state, idx, *item_r, item_state, &quads, tokens,
                );
                if let Some(mut hit) = item_out.hit.clone() {
                    hit.node = item_node;
                    out.sub_hits.push(hit);
                }
                out.append_child_primitives(item_out);
            }
            ctx.canvas.widget_output(id, node, &out);
            return;
        }
        WidgetCatalogId::RatingControl => {
            let rating_r = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(200.0),
                stage.size.y.min(36.0),
            );
            let desc =
                unbound_widgets::rating::RatingDesc::new(rating_r, ctx.state.sandbox.rating_value);
            let out = unbound_widgets::rating::emit_rating(node, &desc, state);
            ctx.canvas.widget_output(id, node, &out);
            return;
        }
        WidgetCatalogId::PipsPager => {
            let pg_r = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(380.0),
                stage.size.y.min(36.0),
            );
            let desc = unbound_widgets::pagination::PaginationDesc::new(
                pg_r,
                12,
                ctx.state.sandbox.pips_page,
            );
            let slots = desc.visible_slots();
            let total_slots = 9usize;
            let gap = 4.0_f32;
            let pad = 4.0_f32;
            let slot_w = ((pg_r.width() - pad * 2.0 - gap * (total_slots - 1) as f32)
                / total_slots as f32)
                .max(18.0);
            let slot_h = (pg_r.height() - pad * 2.0).max(18.0);
            let mut glyphs = Vec::new();
            for idx in 0..total_slots {
                let r = Rect::new(
                    pg_r.origin.x + pad + idx as f32 * (slot_w + gap),
                    pg_r.origin.y + pad,
                    slot_w,
                    slot_h,
                );
                let txt = if idx == 0 {
                    "<".to_owned()
                } else if idx == total_slots - 1 {
                    ">".to_owned()
                } else if let Some(p) = slots[idx - 1] {
                    p.to_string()
                } else {
                    "...".to_owned()
                };
                let (q, _) = ctx
                    .canvas
                    .layout_text(&txt, r, 12.0, AlignX::Center, AlignY::Center);
                glyphs.extend(q);
            }
            let out = unbound_widgets::pagination::emit_pagination(node, &desc, state, &glyphs);
            ctx.canvas.widget_output(id, node, &out);
            return;
        }
        WidgetCatalogId::AddressBar => {
            let ab_r = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(560.0),
                unbound_widgets::address_bar::ADDRESS_BAR_HEIGHT,
            );
            let all_segments = ["Workspace", "Assets", "Shaders"];
            let depth = ctx
                .state
                .sandbox
                .address_bar_depth
                .clamp(1, all_segments.len());
            let segments: Vec<String> = all_segments[..depth]
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
            let desc = unbound_widgets::address_bar::AddressBarDesc::new(ab_r, segments);
            let mut ab_state = unbound_widgets::address_bar::AddressBarState::new();
            ab_state.editing = checked;
            // 严格复用组件真实 `compute_layout`，避免硬编码坐标压住刷新键与溢出符号。
            let layout = unbound_widgets::address_bar::compute_layout(&desc);
            let mut glyphs = Vec::new();
            if ab_state.editing {
                let edit_r = layout.edit_text_rect(false);
                if edit_r.width() > 4.0 {
                    let full = desc.full_path();
                    let (q, _) =
                        ctx.canvas
                            .layout_text(&full, edit_r, 12.0, AlignX::Start, AlignY::Center);
                    glyphs.extend(q);
                }
            } else {
                for seg_layout in &layout.segments {
                    if let Some(seg) = desc.segments.get(seg_layout.index) {
                        let (q, _) = ctx.canvas.layout_text(
                            &seg.label,
                            seg_layout.label_rect,
                            12.0,
                            AlignX::Center,
                            AlignY::Center,
                        );
                        glyphs.extend(q);
                    }
                }
            }
            let out = unbound_widgets::address_bar::emit_address_bar(
                node, &desc, &ab_state, state, &glyphs,
            );
            ctx.canvas.widget_output(id, node, &out);
            return;
        }
        WidgetCatalogId::Slider => {
            // 注册连续滑块拖拽区域，支持按住拖拽直达指针对应的滑块值。
            let ctrl_rect = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x.min(320.0),
                stage.size.y.min(36.0),
            );
            ctx.canvas.range(node, ctrl_rect, 0.0, 100.0, 1.0);
        }
        _ => {}
    }

    let output = emit_widget_with_shaper(id, node, state, stage, params, |text, origin, size| {
        ctx.canvas.shape(text, origin, size)
    });
    ctx.canvas.widget_output(id, node, &output);
}

// ============================================================================
// 分类索引页（Category Hub）与直观控件卡片（ADR 0036）
// ============================================================================

const HUB_FILTER_H: f32 = 34.0;
const HUB_CAT_STRIP_H: f32 = 34.0;
const HUB_GAP: f32 = 12.0;
const HUB_CARD_H: f32 = 76.0;

fn hub_columns(width: f32) -> usize {
    if width >= 1040.0 {
        4
    } else if width >= 720.0 {
        3
    } else if width >= 440.0 {
        2
    } else {
        1
    }
}

/// 分类索引页卡片条目：已实现目录控件或规划中生态占位条目。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HubEntry {
    /// 已实现并拥有真实发射器的控件。
    Implemented(WidgetCatalogId),
    /// 登记于 `ControlRoadmap` 的未实现规划条目（索引）。
    Planned(usize),
}

/// 按当前分类、来源层级、具体出处与规划开关过滤展台条目。
#[must_use]
pub fn filtered_hub_entries(state: &crate::state::GalleryState) -> Vec<HubEntry> {
    let mut entries: Vec<HubEntry> = filtered_hub_controls(state)
        .into_iter()
        .map(HubEntry::Implemented)
        .collect();
    if state.include_planned_controls {
        for (idx, entry) in unbound_widgets::ControlRoadmap::ALL.iter().enumerate() {
            if let Some(cat) = state.active_category {
                if entry.category != cat {
                    continue;
                }
            }
            if let Some(origin) = state.active_origin {
                if entry.origin != origin {
                    continue;
                }
            }
            if let Some(class) = state.control_origin_filter {
                if entry.class() != class {
                    continue;
                }
            }
            if let Some(origin) = state.control_specific_origin_filter {
                if entry.origin != origin {
                    continue;
                }
            }
            entries.push(HubEntry::Planned(idx));
        }
    }
    entries
}

/// 按当前分类、来源层级与具体出处项目过滤控件列表。
#[must_use]
pub fn filtered_hub_controls(state: &crate::state::GalleryState) -> Vec<WidgetCatalogId> {
    WidgetCatalogId::ALL
        .iter()
        .copied()
        .filter(|id| {
            if let Some(cat) = state.active_category {
                if id.category() != cat {
                    return false;
                }
            }
            if let Some(origin) = state.active_origin {
                if id.origin() != origin {
                    return false;
                }
            }
            if let Some(class) = state.control_origin_filter {
                if id.class() != class {
                    return false;
                }
            }
            if let Some(origin) = state.control_specific_origin_filter {
                if id.origin() != origin {
                    return false;
                }
            }
            true
        })
        .collect()
}

/// 估算具体出处项目（`ControlOrigin`）筛选条在指定宽度下占用的行数。
fn origin_strip_rows(width: f32, state: &crate::state::GalleryState) -> usize {
    let avail = width.max(240.0);
    let mut rows = 1usize;
    let mut x = 148.0f32;
    for origin in unbound_widgets::ControlOrigin::ALL {
        let impl_count = unbound_widgets::WidgetCatalogId::ids_in_origin(origin)
            .filter(|id| {
                state.active_category.is_none_or(|c| id.category() == c)
                    && state.active_origin.is_none_or(|o| id.origin() == o)
            })
            .count();
        let plan_count = if state.include_planned_controls {
            unbound_widgets::ControlRoadmap::by_origin(origin)
                .filter(|entry| {
                    state.active_category.is_none_or(|c| entry.category == c)
                        && state.active_origin.is_none_or(|o| entry.origin == o)
                })
                .count()
        } else {
            0
        };
        let total_count = impl_count + plan_count;
        if total_count == 0 {
            continue;
        }
        let label = if state.include_planned_controls {
            format!("{} ({impl_count}/{total_count})", origin.badge_label())
        } else {
            format!("{} ({impl_count})", origin.badge_label())
        };
        let w = label.chars().count() as f32 * 7.0 + 20.0;
        if x > 0.0 && x + w > avail {
            rows += 1;
            x = w + 6.0;
        } else {
            x += w + 6.0;
        }
    }
    rows
}

/// 返回分类索引页在指定宽度下的总高度。
#[must_use]
pub fn hub_height(width: f32, state: &crate::state::GalleryState) -> f32 {
    if state.active_roadmap.is_some() {
        return 320.0;
    }
    let items = filtered_hub_entries(state);
    let cols = hub_columns(width);
    let rows = items.len().max(1).div_ceil(cols);
    let cat_strip = if state.active_category.is_none() && state.active_origin.is_none() {
        HUB_CAT_STRIP_H + HUB_GAP
    } else {
        0.0
    };
    let origin_rows = origin_strip_rows(width, state);
    let origin_strip =
        origin_rows as f32 * HUB_CAT_STRIP_H + origin_rows.saturating_sub(1) as f32 * 6.0 + HUB_GAP;
    HUB_FILTER_H
        + HUB_GAP
        + origin_strip
        + cat_strip
        + rows as f32 * HUB_CARD_H
        + (rows.saturating_sub(1)) as f32 * HUB_GAP
        + 16.0
}

/// 绘制单张直观控件卡片（首页快捷区与分类索引页统一复用）。
pub fn draw_control_tile(
    canvas: &mut crate::canvas::Canvas<'_>,
    state: &crate::state::GalleryState,
    rect: Rect,
    id: WidgetCatalogId,
) {
    let palette = *canvas.palette;
    // 使用内容区专属导航目标 `ContentNavComponent`，彻底隔离侧边栏 `NavComponent` 的 NodeId。
    let nav_node = crate::target::id(crate::target::Target::ContentNavComponent(id as u8));
    let visual = canvas.visual(nav_node, false);
    let bg = if visual.is_pressed() || visual.is_hovered() {
        palette.primary_soft
    } else {
        palette.card_bg
    };
    let border = if visual.is_hovered() {
        palette.primary
    } else {
        palette.card_border
    };
    canvas.rect(rect, 8.0, bg, border, 1.0, 0.0);
    // 对卡片内部内容施加矩形裁剪，杜绝任何长文本越出卡片边界。
    canvas.begin_clip(rect);

    // 左侧 T0 中性图标底座
    let cat = id.category();
    let icon_fg = palette.text;
    let icon_bg = unbound_theme::Token::SURFACE_SUNKEN.raw();
    let icon_box = Rect::new(
        rect.origin.x + 12.0,
        rect.origin.y + (rect.size.y - 36.0) * 0.5,
        36.0,
        36.0,
    );
    canvas.rect(icon_box, 4.0, icon_bg, 0, 0.0, 0.0);
    crate::widgets::icon(
        canvas,
        super::home::category_widget_icon(cat),
        icon_box,
        icon_fg,
        icon_bg,
    );

    // 右上角收藏按钮：固定 24x24 点击热区，经统一图标指令渲染矢量星标
    let star_rect = Rect::new(rect.max().x - 32.0, rect.origin.y + 8.0, 24.0, 24.0);
    let starred = state.is_favorite(id);
    let star_node = crate::target::id(crate::target::Target::FavoriteToggle(id as u8));
    let star_visual = canvas.visual(star_node, false);
    let star_bg = if star_visual.is_hovered() || star_visual.is_pressed() {
        palette.surface
    } else {
        0
    };
    // 始终发射背景图元（静止态传透明 0），保持悬停前后图元数恒定以走增量 patch 路径。
    canvas.rect(star_rect, 4.0, star_bg, 0, 0.0, 0.0);
    let star_fg = if starred || star_visual.is_hovered() {
        palette.warning
    } else {
        palette.text_muted
    };
    let star_icon_rect = Rect::new(
        star_rect.origin.x + 4.0,
        star_rect.origin.y + 4.0,
        16.0,
        16.0,
    );
    crate::widgets::icon(
        canvas,
        if starred {
            crate::widgets::Icon::StarFilled
        } else {
            crate::widgets::Icon::Star
        },
        star_icon_rect,
        star_fg,
        star_bg,
    );

    // 静态出处元数据退回 L0 纯次级文本，紧贴星标左侧保留 8px 间距
    let origin_text = super::control_origin_badge(id.origin());
    let origin_w = (canvas.labels.measure(origin_text, 12.0).x + 4.0).min(rect.size.x * 0.42);
    let origin_x = star_rect.origin.x - 8.0 - origin_w;
    canvas.text_elided(
        origin_text,
        Rect::new(origin_x, rect.origin.y + 11.0, origin_w, 18.0),
        12.0,
        palette.text_muted,
        AlignX::End,
        AlignY::Center,
    );

    // 控件规范名：严格钳制在出处文本左缘留白 8px 之内并执行省略号截断，杜绝任何重叠
    let label = component_nav_label_localized(id, state.locale);
    let title_x = icon_box.max().x + 10.0;
    let title_w = (origin_x - title_x - 8.0).max(24.0);
    canvas.text_elided(
        label,
        Rect::new(title_x, rect.origin.y + 11.0, title_w, 18.0),
        12.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
    // 简介最多 2 行，严格限制在卡片内边距范围内
    let desc = super::category_localized_summary(cat, state.locale);
    let desc_w = (rect.max().x - title_x - 12.0).max(40.0);
    canvas.text_wrapped_clamped(
        desc,
        Rect::new(title_x, rect.origin.y + 34.0, desc_w, 34.0),
        12.0,
        palette.text_muted,
        2,
    );
    canvas.end_clip();

    // 主卡片命中区排除右上角 24x24 收藏星标，避免重叠误触
    let card_hit = Rect::new(
        rect.origin.x,
        rect.origin.y,
        (rect.size.x - 36.0).max(0.0),
        rect.size.y,
    );
    canvas.control(
        nav_node,
        card_hit,
        accesskit::Role::Link,
        label,
        unbound_input::CursorKind::Pointer,
        false,
        false,
    );
    canvas.control(
        star_node,
        star_rect,
        accesskit::Role::Button,
        if starred {
            "Remove favorite"
        } else {
            "Add favorite"
        },
        unbound_input::CursorKind::Pointer,
        starred,
        false,
    );
}

/// 沿矩形四边绘制虚线边框，用于区分未实现规划占位卡片与舞台。
fn draw_dashed_border(canvas: &mut crate::canvas::Canvas<'_>, rect: Rect, color: u16) {
    let dash = 6.0_f32;
    let gap = 4.0_f32;
    let step = dash + gap;
    let t = 1.2_f32;

    let mut x = rect.origin.x + 4.0;
    let x_end = rect.max().x - 4.0;
    while x < x_end {
        let w = (x_end - x).min(dash);
        canvas.rect(Rect::new(x, rect.origin.y, w, t), 0.0, color, 0, 0.0, 0.0);
        canvas.rect(
            Rect::new(x, rect.max().y - t, w, t),
            0.0,
            color,
            0,
            0.0,
            0.0,
        );
        x += step;
    }

    let mut y = rect.origin.y + 4.0;
    let y_end = rect.max().y - 4.0;
    while y < y_end {
        let h = (y_end - y).min(dash);
        canvas.rect(Rect::new(rect.origin.x, y, t, h), 0.0, color, 0, 0.0, 0.0);
        canvas.rect(
            Rect::new(rect.max().x - t, y, t, h),
            0.0,
            color,
            0,
            0.0,
            0.0,
        );
        y += step;
    }
}

/// 绘制单张未实现规划占位卡片（虚线边框 + 右上角克制管道元信息文本）。
pub fn draw_planned_tile(
    canvas: &mut crate::canvas::Canvas<'_>,
    state: &crate::state::GalleryState,
    rect: Rect,
    index: usize,
    entry: &unbound_widgets::ControlRoadmapEntry,
) {
    let palette = *canvas.palette;
    let zh = state.locale.is_zh();
    let nav_node = crate::target::id(crate::target::Target::ContentNavRoadmap(index as u8));
    let visual = canvas.visual(nav_node, false);
    let bg = if visual.is_pressed() || visual.is_hovered() {
        palette.primary_soft
    } else {
        palette.surface
    };
    canvas.rect(rect, 8.0, bg, 0, 0.0, 0.0);
    draw_dashed_border(
        canvas,
        rect,
        if visual.is_hovered() {
            palette.primary
        } else {
            palette.text_muted
        },
    );
    canvas.begin_clip(rect);

    let icon_fg = palette.text;
    let icon_bg = unbound_theme::Token::SURFACE_SUNKEN.raw();
    let icon_box = Rect::new(
        rect.origin.x + 12.0,
        rect.origin.y + (rect.size.y - 36.0) * 0.5,
        36.0,
        36.0,
    );
    canvas.rect(icon_box, 4.0, icon_bg, 0, 0.0, 0.0);
    crate::widgets::icon(
        canvas,
        super::home::category_widget_icon(entry.category),
        Rect::new(icon_box.origin.x + 9.0, icon_box.origin.y + 9.0, 18.0, 18.0),
        icon_fg,
        icon_bg,
    );

    // 右上角克制纯文本元信息（去除双彩色胶囊，改以管道次级文本展示状态与来历）
    let status_label = if zh {
        "未实现" // lang-ok: zh-CN localized planned label
    } else {
        "Planned"
    };
    let meta_label = format!("{status_label} | {}", entry.origin.badge_label());
    let meta_w = (canvas.labels.measure(&meta_label, 12.0).x + 4.0).min(rect.size.x * 0.45);
    let meta_x = rect.max().x - 10.0 - meta_w;
    canvas.text_elided(
        &meta_label,
        Rect::new(meta_x, rect.origin.y + 11.0, meta_w, 18.0),
        12.0,
        palette.text_muted,
        AlignX::End,
        AlignY::Center,
    );

    let title_x = icon_box.max().x + 10.0;
    let title_w = (meta_x - title_x - 8.0).max(24.0);
    canvas.text_elided(
        entry.canonical_name,
        Rect::new(title_x, rect.origin.y + 11.0, title_w, 18.0),
        12.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
    let desc_w = (rect.max().x - title_x - 12.0).max(40.0);
    canvas.text_wrapped_clamped(
        entry.summary,
        Rect::new(title_x, rect.origin.y + 34.0, desc_w, 34.0),
        12.0,
        palette.text_muted,
        2,
    );
    canvas.end_clip();

    canvas.control(
        nav_node,
        rect,
        accesskit::Role::Link,
        entry.canonical_name,
        unbound_input::CursorKind::Pointer,
        false,
        false,
    );
}

/// 绘制未实现规划控件的详情占位页（展示目标定位、参考出处、分类与梯队，不伪造交互控件）。
fn draw_planned_detail(
    canvas: &mut crate::canvas::Canvas<'_>,
    state: &crate::state::GalleryState,
    body: Rect,
    entry: &unbound_widgets::ControlRoadmapEntry,
) {
    let palette = *canvas.palette;
    let zh = state.locale.is_zh();
    let stage = Rect::new(body.origin.x, body.origin.y, body.size.x, 260.0);
    canvas.rect(stage, 8.0, palette.surface, 0, 0.0, 0.0);
    draw_dashed_border(canvas, stage, palette.text_muted);

    let pad = 24.0;
    let inner_w = (stage.size.x - pad * 2.0).max(120.0);
    let heading = if zh {
        "规划占位舞台 · 尚未实现真实控件" // lang-ok: zh-CN localized placeholder title
    } else {
        "Planned Roadmap Placeholder · Not Yet Implemented"
    };
    canvas.text(
        heading,
        Rect::new(stage.origin.x + pad, stage.origin.y + pad, inner_w, 24.0),
        16.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
    canvas.text_wrapped(
        entry.summary,
        Rect::new(
            stage.origin.x + pad,
            stage.origin.y + pad + 34.0,
            inner_w,
            44.0,
        ),
        12.5,
        palette.text_muted,
    );

    let meta_lines = [
        format!(
            "Roadmap Tier: {} ({})",
            entry.tier.label(),
            entry.tier.summary()
        ),
        format!(
            "Origin: {} ({})",
            entry.origin.label(),
            entry.origin.reference_url()
        ),
        format!(
            "Category: {} · Alignment Class: {:?}",
            entry.category.label(),
            entry.class()
        ),
        if zh {
            "契约红线：未实现控件不伪造交互假人，不计入 WidgetCatalogId 与真实发射器覆盖率门禁。"
                .to_string() // lang-ok: zh-CN localized notice
        } else {
            "Contract Guard: Planned entries never emit mock widgets and stay isolated from WidgetCatalogId coverage.".to_string()
        },
    ];
    for (i, line) in meta_lines.iter().enumerate() {
        canvas.text(
            line,
            Rect::new(
                stage.origin.x + pad,
                stage.origin.y + pad + 92.0 + i as f32 * 26.0,
                inner_w,
                20.0,
            ),
            12.0,
            if i == 3 {
                palette.warning
            } else {
                palette.text
            },
            AlignX::Start,
            AlignY::Center,
        );
    }
}

/// 绘制分类索引页 / 全部控件总览页（脱离 `ExampleCard` 外框）。
pub fn draw_category_hub(
    canvas: &mut crate::canvas::Canvas<'_>,
    state: &crate::state::GalleryState,
    body: Rect,
) {
    if let Some(idx) = state.active_roadmap {
        if let Some(entry) = unbound_widgets::ControlRoadmap::ALL.get(idx) {
            draw_planned_detail(canvas, state, body, entry);
            return;
        }
    }
    let palette = *canvas.palette;
    let zh = state.locale.is_zh();
    let mut y = body.origin.y;

    // 1. 来源层级筛选条：All / WinUI 3 / Community / Unbound
    let scoped: Vec<WidgetCatalogId> = WidgetCatalogId::ALL
        .iter()
        .copied()
        .filter(|id| {
            state.active_category.is_none_or(|c| id.category() == c)
                && state.active_origin.is_none_or(|o| id.origin() == o)
        })
        .collect();
    let scoped_planned: Vec<&unbound_widgets::ControlRoadmapEntry> =
        if state.include_planned_controls {
            unbound_widgets::ControlRoadmap::ALL
                .iter()
                .filter(|entry| {
                    state.active_category.is_none_or(|c| entry.category == c)
                        && state.active_origin.is_none_or(|o| entry.origin == o)
                })
                .collect()
        } else {
            Vec::new()
        };
    let n_all = scoped.len();
    let n_base = scoped
        .iter()
        .filter(|id| id.class() == unbound_widgets::ControlClass::Baseline)
        .count();
    let n_tk = scoped
        .iter()
        .filter(|id| id.class() == unbound_widgets::ControlClass::Community)
        .count();
    let n_ex = scoped
        .iter()
        .filter(|id| id.class() == unbound_widgets::ControlClass::Exclusive)
        .count();
    let p_all = scoped_planned.len();
    let p_base = scoped_planned
        .iter()
        .filter(|entry| entry.class() == unbound_widgets::ControlClass::Baseline)
        .count();
    let p_tk = scoped_planned
        .iter()
        .filter(|entry| entry.class() == unbound_widgets::ControlClass::Community)
        .count();
    let p_ex = scoped_planned
        .iter()
        .filter(|entry| entry.class() == unbound_widgets::ControlClass::Exclusive)
        .count();

    let fmt_count = |implemented: usize, planned: usize| -> String {
        if state.include_planned_controls {
            format!("{implemented}/{}", implemented + planned)
        } else {
            implemented.to_string()
        }
    };
    let filters = [
        (
            0u8,
            None,
            if zh {
                format!("全部 ({})", fmt_count(n_all, p_all))
            } else {
                format!("All ({})", fmt_count(n_all, p_all))
            },
        ),
        (
            1u8,
            Some(unbound_widgets::ControlClass::Baseline),
            format!("WinUI 3 ({})", fmt_count(n_base, p_base)),
        ),
        (
            2u8,
            Some(unbound_widgets::ControlClass::Community),
            format!("Community ({})", fmt_count(n_tk, p_tk)),
        ),
        (
            3u8,
            Some(unbound_widgets::ControlClass::Exclusive),
            format!("Unbound ({})", fmt_count(n_ex, p_ex)),
        ),
    ];
    // 第 1 排：Fluent 2 Segmented 轨道（r=4.0 + 选中柔底 + 2px 底部指示条）
    let filter_widths: Vec<f32> = filters
        .iter()
        .map(|(_, _, label)| canvas.labels.measure(label, 12.0).x + 20.0)
        .collect();
    let track_w: f32 = filter_widths.iter().sum::<f32>() + 4.0;
    let track_rect = Rect::new(body.origin.x, y, track_w, 28.0);
    canvas.rect(
        track_rect,
        4.0,
        palette.surface,
        palette.card_border,
        1.0,
        0.0,
    );
    let mut fx = body.origin.x + 2.0;
    for ((idx, class_opt, label), w) in filters.into_iter().zip(filter_widths) {
        let seg = Rect::new(fx, y + 2.0, w, 24.0);
        let active = state.control_origin_filter == class_opt;
        let node = crate::target::id(crate::target::Target::ControlFilter(idx));
        let visual = canvas.visual(node, active);
        let fill = if active {
            palette.primary_soft
        } else if visual.is_pressed() {
            palette.selection_fill
        } else if visual.is_hovered() {
            palette.control_hover
        } else {
            0
        };
        let fg = if active || visual.is_hovered() {
            palette.text
        } else {
            palette.text_muted
        };
        canvas.rect(seg, 4.0, fill, 0, 0.0, 0.0);
        if active {
            let bar_w = (seg.size.x - 16.0).max(16.0);
            canvas.rect(
                Rect::new(
                    seg.origin.x + (seg.size.x - bar_w) * 0.5,
                    seg.max().y - 2.0,
                    bar_w,
                    2.0,
                ),
                0.0,
                palette.primary,
                0,
                0.0,
                0.0,
            );
        }
        canvas.text(&label, seg, 12.0, fg, AlignX::Center, AlignY::Center);
        canvas.control(
            node,
            seg,
            accesskit::Role::Button,
            &label,
            unbound_input::CursorKind::Pointer,
            active,
            false,
        );
        fx += w;
    }
    fx = track_rect.max().x;

    // 1.2 仅看已实现 / 含规划中 中性 r=4.0 柔底切换开关与生态进度统计
    let toggle_label = if zh {
        if state.include_planned_controls {
            format!("含规划中 (+{})", unbound_widgets::ControlRoadmap::COUNT) // lang-ok: zh-CN localized toggle
        } else {
            "仅看已实现".to_string() // lang-ok: zh-CN localized toggle
        }
    } else if state.include_planned_controls {
        format!(
            "Include Planned (+{})",
            unbound_widgets::ControlRoadmap::COUNT
        )
    } else {
        "Implemented Only".to_string()
    };
    let tw = canvas.labels.measure(&toggle_label, 12.0).x + 20.0;
    let t_rect = Rect::new(fx + 8.0, y, tw, 28.0);
    let t_active = state.include_planned_controls;
    let t_node = crate::target::id(crate::target::Target::RoadmapFilterToggle(u8::from(
        !t_active,
    )));
    let t_visual = canvas.visual(t_node, t_active);
    let t_fill = if t_active {
        palette.primary_soft
    } else if t_visual.is_pressed() {
        palette.selection_fill
    } else if t_visual.is_hovered() {
        palette.control_hover
    } else {
        palette.card_bg
    };
    let t_fg = if t_active || t_visual.is_hovered() {
        palette.text
    } else {
        palette.text_muted
    };
    canvas.rect(t_rect, 4.0, t_fill, palette.card_border, 1.0, 0.0);
    if t_active {
        let bar_w = (t_rect.size.x - 16.0).max(16.0);
        canvas.rect(
            Rect::new(
                t_rect.origin.x + (t_rect.size.x - bar_w) * 0.5,
                t_rect.max().y - 2.0,
                bar_w,
                2.0,
            ),
            0.0,
            palette.primary,
            0,
            0.0,
            0.0,
        );
    }
    canvas.text(
        &toggle_label,
        t_rect,
        12.0,
        t_fg,
        AlignX::Center,
        AlignY::Center,
    );
    canvas.control(
        t_node,
        t_rect,
        accesskit::Role::Button,
        &toggle_label,
        unbound_input::CursorKind::Pointer,
        t_active,
        false,
    );

    let ecosystem_total =
        unbound_widgets::WidgetCatalogId::COUNT + unbound_widgets::ControlRoadmap::COUNT;
    let progress_text = if zh {
        format!(
            "已实现 {} / 生态总计 {}", // lang-ok: zh-CN localized progress
            unbound_widgets::WidgetCatalogId::COUNT,
            ecosystem_total
        )
    } else {
        format!(
            "Implemented {} / Ecosystem {}",
            unbound_widgets::WidgetCatalogId::COUNT,
            ecosystem_total
        )
    };
    let pw = canvas.labels.measure(&progress_text, 12.0).x + 12.0;
    if t_rect.max().x + 12.0 + pw <= body.max().x {
        canvas.text(
            &progress_text,
            Rect::new(body.max().x - pw, y, pw, 28.0),
            12.0,
            palette.text_muted,
            AlignX::End,
            AlignY::Center,
        );
    }
    y += HUB_FILTER_H + HUB_GAP;

    // 1.5 第 2 排：具体出处项目（ControlOrigin）紧凑 r=4.0 中性细边筛选条（选中态柔底 + 2px 底条，自动换行）
    let mut ox = body.origin.x;
    let all_origins_label = if zh {
        format!("全部出处 ({})", fmt_count(n_all, p_all))
    } else {
        format!("All Origins ({})", fmt_count(n_all, p_all))
    };
    let all_ow = canvas.labels.measure(&all_origins_label, 12.0).x + 16.0;
    let all_orect = Rect::new(ox, y, all_ow, HUB_CAT_STRIP_H);
    let all_oactive = state.control_specific_origin_filter.is_none();
    let all_onode = crate::target::id(crate::target::Target::ControlOriginFilter(0));
    let all_ovisual = canvas.visual(all_onode, all_oactive);
    let all_ofill = if all_oactive {
        palette.primary_soft
    } else if all_ovisual.is_pressed() {
        palette.selection_fill
    } else if all_ovisual.is_hovered() {
        palette.control_hover
    } else {
        palette.surface
    };
    let all_ofg = if all_oactive || all_ovisual.is_hovered() {
        palette.text
    } else {
        palette.text_muted
    };
    canvas.rect(all_orect, 4.0, all_ofill, palette.card_border, 1.0, 0.0);
    if all_oactive {
        let bar_w = (all_orect.size.x - 14.0).max(14.0);
        canvas.rect(
            Rect::new(
                all_orect.origin.x + (all_orect.size.x - bar_w) * 0.5,
                all_orect.max().y - 2.0,
                bar_w,
                2.0,
            ),
            0.0,
            palette.primary,
            0,
            0.0,
            0.0,
        );
    }
    canvas.text(
        &all_origins_label,
        all_orect,
        12.0,
        all_ofg,
        AlignX::Center,
        AlignY::Center,
    );
    canvas.control(
        all_onode,
        all_orect,
        accesskit::Role::Button,
        &all_origins_label,
        unbound_input::CursorKind::Pointer,
        all_oactive,
        false,
    );
    ox += all_ow + 6.0;
    for (o_idx, origin) in unbound_widgets::ControlOrigin::ALL
        .iter()
        .copied()
        .enumerate()
    {
        let impl_count = scoped.iter().filter(|id| id.origin() == origin).count();
        let plan_count = scoped_planned
            .iter()
            .filter(|entry| entry.origin == origin)
            .count();
        let total_count = impl_count + plan_count;
        if total_count == 0 {
            continue;
        }
        let label = format!(
            "{} ({})",
            origin.badge_label(),
            fmt_count(impl_count, plan_count)
        );
        let w = canvas.labels.measure(&label, 12.0).x + 16.0;
        // 筛选项超出当前行宽时自动折行，确保 DevWinUI / WinUI.TableView / WinUIEx / LiveCharts2 / PowerToys 全部可见可点击。
        if ox > body.origin.x && ox + w > body.max().x {
            ox = body.origin.x;
            y += HUB_CAT_STRIP_H + 6.0;
        }
        let item_rect = Rect::new(ox, y, w, HUB_CAT_STRIP_H);
        let active = state.control_specific_origin_filter == Some(origin);
        let node = crate::target::id(crate::target::Target::ControlOriginFilter(
            (o_idx + 1) as u8,
        ));
        let visual = canvas.visual(node, active);
        let fill = if active {
            palette.primary_soft
        } else if visual.is_pressed() {
            palette.selection_fill
        } else if visual.is_hovered() {
            palette.control_hover
        } else {
            palette.surface
        };
        let fg = if active || visual.is_hovered() {
            palette.text
        } else {
            palette.text_muted
        };
        canvas.rect(item_rect, 4.0, fill, palette.card_border, 1.0, 0.0);
        if active {
            let bar_w = (item_rect.size.x - 14.0).max(14.0);
            canvas.rect(
                Rect::new(
                    item_rect.origin.x + (item_rect.size.x - bar_w) * 0.5,
                    item_rect.max().y - 2.0,
                    bar_w,
                    2.0,
                ),
                0.0,
                palette.primary,
                0,
                0.0,
                0.0,
            );
        }
        canvas.text(&label, item_rect, 12.0, fg, AlignX::Center, AlignY::Center);
        canvas.control(
            node,
            item_rect,
            accesskit::Role::Button,
            &label,
            unbound_input::CursorKind::Pointer,
            active,
            false,
        );
        ox += w + 6.0;
    }
    y += HUB_CAT_STRIP_H + HUB_GAP;

    // 2. 第 3 排：在 All Controls 总览页提供无框 r=4.0 幽灵文本分类跳转链接行
    if state.active_category.is_none() && state.active_origin.is_none() {
        let mut cx = body.origin.x;
        for cat in unbound_widgets::ControlCategory::ALL {
            let label = super::category_localized_label(cat, state.locale);
            let w = canvas.labels.measure(label, 12.0).x + 16.0;
            if cx + w > body.max().x {
                break;
            }
            let link_rect = Rect::new(cx, y, w, 24.0);
            let node =
                crate::target::id(crate::target::Target::ContentNavCategory(cat.index() as u8));
            let visual = canvas.visual(node, false);
            let fill = if visual.is_pressed() {
                palette.selection_fill
            } else if visual.is_hovered() {
                palette.control_hover
            } else {
                0
            };
            let fg = if visual.is_hovered() || visual.is_pressed() {
                palette.text
            } else {
                palette.text_muted
            };
            canvas.rect(link_rect, 4.0, fill, 0, 0.0, 0.0);
            canvas.text(label, link_rect, 12.0, fg, AlignX::Center, AlignY::Center);
            canvas.control(
                node,
                link_rect,
                accesskit::Role::Link,
                label,
                unbound_input::CursorKind::Pointer,
                false,
                false,
            );
            cx += w + 6.0;
        }
        y += HUB_CAT_STRIP_H + HUB_GAP;
    }

    // 3. 响应式控件卡片网格（含已实现控件与可选规划占位卡片）
    let items = filtered_hub_entries(state);
    if items.is_empty() {
        let hidden_planned = if !state.include_planned_controls {
            unbound_widgets::ControlRoadmap::ALL
                .iter()
                .filter(|entry| {
                    state.active_category.is_none_or(|c| entry.category == c)
                        && state.active_origin.is_none_or(|o| entry.origin == o)
                        && state
                            .control_origin_filter
                            .is_none_or(|class| entry.class() == class)
                        && state
                            .control_specific_origin_filter
                            .is_none_or(|o| entry.origin == o)
                })
                .count()
        } else {
            0
        };
        let empty_msg = if hidden_planned > 0 {
            if zh {
                format!(
                    "当前筛选下暂无已实现控件（另有 {hidden_planned} 项规划中组件，可点击上方“仅看已实现”切换显示）。" // lang-ok: zh-CN localized empty hint
                )
            } else {
                format!(
                    "No implemented controls match this filter ({hidden_planned} planned controls available; enable 'Include Planned' above to view them)."
                )
            }
        } else if zh {
            "当前来源筛选下暂无控件，点击上方“全部”可恢复显示。".to_string() // lang-ok: zh-CN localized empty hint
        } else {
            "No controls match this origin filter. Select 'All' above to view every control."
                .to_string()
        };
        let empty = Rect::new(body.origin.x, y, body.size.x, 76.0);
        canvas.rect(empty, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);
        canvas.text(
            &empty_msg,
            empty,
            12.0,
            palette.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
        return;
    }

    let cols = hub_columns(body.size.x);
    let cell_w = (body.size.x - HUB_GAP * (cols - 1) as f32) / cols as f32;
    let visible_top = canvas.viewport.origin.y - 60.0;
    let visible_bottom = canvas.viewport.max().y + 60.0;

    // ADR-0129 Direct-Rect FLIP：以稳定业务键对账过滤后的组件卡片网格。
    let mut flip_snapshot = crate::list_transitions::new_grid_snapshot(
        unbound_math::Vec2::new(body.size.x, canvas.viewport.size.y),
        state.content_scroll,
    );
    let mut entry_keys: Vec<u64> = Vec::with_capacity(items.len());
    for (idx, entry) in items.iter().copied().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let local_rect = Rect::new(
            col as f32 * (cell_w + HUB_GAP),
            row as f32 * (HUB_CARD_H + HUB_GAP),
            cell_w,
            HUB_CARD_H,
        );
        let key = match entry {
            HubEntry::Implemented(comp_id) => {
                crate::list_transitions::hub_implemented_stable_key(&format!("{comp_id:?}"))
            }
            HubEntry::Planned(roadmap_idx) => {
                let name = unbound_widgets::ControlRoadmap::ALL
                    .get(roadmap_idx)
                    .map_or("planned", |e| e.id);
                crate::list_transitions::hub_planned_stable_key(name)
            }
        };
        entry_keys.push(key);
        let world_y = y + local_rect.origin.y;
        let item_visible = world_y + HUB_CARD_H >= visible_top && world_y <= visible_bottom;
        crate::list_transitions::push_grid_item_with_visibility(
            &mut flip_snapshot,
            key,
            local_rect,
            item_visible,
        );
    }
    let category_epoch = state
        .active_category
        .map_or(0u64, |c| (c.index() as u64) + 1);
    let origin_epoch = state.active_origin.map_or(0u64, |o| (o as u64) + 1);
    let hub_dataset_epoch = (category_epoch << 8) | origin_epoch;
    let mut transitions = state.list_transitions.borrow_mut();
    let _ = transitions.reconcile_components_hub(&flip_snapshot, hub_dataset_epoch);

    for (idx, entry) in items.iter().copied().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let base_cell = Rect::new(
            body.origin.x + col as f32 * (cell_w + HUB_GAP),
            y + row as f32 * (HUB_CARD_H + HUB_GAP),
            cell_w,
            HUB_CARD_H,
        );
        let cell = crate::list_transitions::apply_flip_rect_offset(
            base_cell,
            transitions.components_hub.item_transform(entry_keys[idx]),
        );
        if cell.max().y < visible_top || cell.origin.y > visible_bottom {
            continue;
        }
        match entry {
            HubEntry::Implemented(comp_id) => draw_control_tile(canvas, state, cell, comp_id),
            HubEntry::Planned(roadmap_idx) => {
                if let Some(roadmap_entry) = unbound_widgets::ControlRoadmap::ALL.get(roadmap_idx) {
                    draw_planned_tile(canvas, state, cell, roadmap_idx, roadmap_entry);
                }
            }
        }
    }
}
