use crate::WidgetCatalogId;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverflowStrategy {
    None,
    OverlayScrollbarVertical,
    OverlayScrollbarBoth,
    TabStripButtons,
    MenuOverflowPopup,
    ExternalScrollView,
}

impl OverflowStrategy {
    #[must_use]
    pub const fn uses_overlay_scrollbar(self) -> bool {
        matches!(
            self,
            Self::OverlayScrollbarVertical | Self::OverlayScrollbarBoth
        )
    }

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WidgetCapabilities {
    pub overflow: OverflowStrategy,
    pub text_elidable: bool,
    pub overlay_flippable: bool,
    pub animates_geometry: bool,
}

impl WidgetCapabilities {
    pub const NONE: Self = Self {
        overflow: OverflowStrategy::None,
        text_elidable: false,
        overlay_flippable: false,
        animates_geometry: false,
    };

    #[must_use]
    pub const fn with_overflow(overflow: OverflowStrategy) -> Self {
        Self {
            overflow,
            ..Self::NONE
        }
    }

    #[must_use]
    pub const fn elidable(mut self) -> Self {
        self.text_elidable = true;
        self
    }

    #[must_use]
    pub const fn flippable(mut self) -> Self {
        self.overlay_flippable = true;
        self
    }

    #[must_use]
    pub const fn animated_geometry(mut self) -> Self {
        self.animates_geometry = true;
        self
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ControlClass {
    Baseline,
    Community,
    Exclusive,
}

impl ControlClass {
    #[must_use]
    pub const fn participates_in_parity(self) -> bool {
        matches!(self, Self::Baseline | Self::Community)
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Community => "community",
            Self::Exclusive => "exclusive",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ControlOrigin {
    WinUi3Official,
    WindowsCommunityToolkit,
    DevWinUI,
    WinUITableView,
    WinUIEx,
    LiveCharts2,
    PowerToys,
    UnboundNative,
}

impl ControlOrigin {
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

    pub const COUNT: usize = Self::ALL.len();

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ControlStatus {
    Implemented,
    Planned,
}

impl ControlStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Implemented => "implemented",
            Self::Planned => "planned",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Implemented => "Implemented",
            Self::Planned => "Planned",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ParityCoverage {
    ReferenceBacked,
    NoUpstreamWinUi3Package,
    InternalPrimitive,
    HostOrHardwareDependent,
    ExclusiveNative,
}

impl ParityCoverage {
    pub const ALL: [Self; 5] = [
        Self::ReferenceBacked,
        Self::NoUpstreamWinUi3Package,
        Self::InternalPrimitive,
        Self::HostOrHardwareDependent,
        Self::ExclusiveNative,
    ];

    pub const COUNT: usize = Self::ALL.len();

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

    #[must_use]
    pub const fn expects_reference_parity(self) -> bool {
        matches!(self, Self::ReferenceBacked)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ControlCategory {
    BasicInput,
    TextAndForm,
    DateAndTime,
    CollectionsAndData,
    LayoutAndContainers,
    Navigation,
    MenusAndToolbars,
    DialogsAndOverlays,
    StatusMediaAndScrolling,
    CanvasGraphAndDevTools,
}

impl ControlCategory {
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

    pub const COUNT: usize = Self::ALL.len();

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

    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        if index < Self::ALL.len() {
            Some(Self::ALL[index])
        } else {
            None
        }
    }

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

    pub fn controls(self) -> impl Iterator<Item = WidgetCatalogId> {
        WidgetCatalogId::ALL
            .iter()
            .copied()
            .filter(move |id| id.category() == self)
    }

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

pub const BASELINE_COUNT: usize = 109;

pub const COMMUNITY_COUNT: usize = 71;

pub const EXCLUSIVE_COUNT: usize = 53;

pub const REFERENCE_BACKED_COUNT: usize = 138;

pub const NO_UPSTREAM_WINUI3_PACKAGE_COUNT: usize = 29;

pub const INTERNAL_PRIMITIVE_COUNT: usize = 5;

pub const HOST_OR_HARDWARE_DEPENDENT_COUNT: usize = 8;

pub const EXCLUSIVE_NATIVE_COUNT: usize = 53;

impl WidgetCatalogId {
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
            | Self::PanelStack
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
            | Self::Popconfirm
            | Self::Toast
            | Self::Tour
            | Self::Overlay
            | Self::StackedNotificationsBehavior
            | Self::TransitionHelper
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

    #[must_use]
    pub const fn capabilities(self) -> WidgetCapabilities {
        match self {
            Self::ScrollView => {
                WidgetCapabilities::with_overflow(OverflowStrategy::OverlayScrollbarBoth)
            }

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

            Self::TabView => {
                WidgetCapabilities::with_overflow(OverflowStrategy::TabStripButtons).elidable()
            }

            Self::CommandBar | Self::MenuBar | Self::CommandBarFlyout => {
                WidgetCapabilities::with_overflow(OverflowStrategy::MenuOverflowPopup).flippable()
            }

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
            Self::PanelStack => {
                WidgetCapabilities::with_overflow(OverflowStrategy::ExternalScrollView)
                    .elidable()
                    .animated_geometry()
            }
            Self::DataGrid
            | Self::ListView
            | Self::GridView
            | Self::ListBox
            | Self::ItemsView
            | Self::TreeTable
            | Self::PropertyGrid
            | Self::Timeline => {
                WidgetCapabilities::with_overflow(OverflowStrategy::ExternalScrollView).elidable()
            }

            Self::Toast | Self::TeachingTip | Self::Tour => WidgetCapabilities::NONE
                .elidable()
                .flippable()
                .animated_geometry(),

            Self::AutoSuggestBox
            | Self::CalendarDatePicker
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

            Self::ColorPicker | Self::DatePicker | Self::Overlay | Self::TimePicker => {
                WidgetCapabilities::NONE.flippable()
            }

            Self::Expander | Self::SettingsExpander | Self::SplitView | Self::SwipeControl => {
                WidgetCapabilities::NONE.elidable().animated_geometry()
            }

            Self::FlipView
            | Self::LoadingOverlay
            | Self::ProgressBar
            | Self::ProgressRing
            | Self::RangeSelector
            | Self::RefreshContainer
            | Self::Skeleton
            | Self::Slider
            | Self::ToggleSwitch => WidgetCapabilities::NONE.animated_geometry(),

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

    pub fn ids_with_overlay_scrollbar() -> impl Iterator<Item = Self> {
        Self::ALL
            .iter()
            .copied()
            .filter(|id| id.capabilities().overflow.uses_overlay_scrollbar())
    }

    #[must_use]
    pub const fn class(self) -> ControlClass {
        match self {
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
            | Self::Watermark
            | Self::AspectRatioBox
            | Self::NinePatch
            | Self::Overlay
            | Self::AvatarGroup
            | Self::Banner
            | Self::Popconfirm
            | Self::Tour
            | Self::HexView
            | Self::PixelInspector
            | Self::Viewport2D
            | Self::CustomViewport
            | Self::CopyButton
            | Self::WizardSteps
            | Self::TransferStage
            | Self::PanelStack => ControlClass::Exclusive,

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

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn origin(self) -> ControlOrigin {
        match self {
            Self::Shield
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

    #[must_use]
    pub const fn status(self) -> ControlStatus {
        ControlStatus::Implemented
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn parity_coverage(self) -> ParityCoverage {
        match self {
            Self::RichTextLine
            | Self::LottieVisualSource
            | Self::PipelineVisual
            | Self::RadialGradientBrush
            | Self::TransitionHelper => ParityCoverage::InternalPrimitive,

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
            | Self::Watermark
            | Self::AspectRatioBox
            | Self::NinePatch
            | Self::Overlay
            | Self::AvatarGroup
            | Self::Banner
            | Self::Popconfirm
            | Self::Tour
            | Self::HexView
            | Self::PixelInspector
            | Self::Viewport2D
            | Self::CustomViewport
            | Self::CopyButton
            | Self::WizardSteps
            | Self::TransferStage
            | Self::PanelStack => ParityCoverage::ExclusiveNative,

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

            Self::AddressBar => "AddressBar",
            Self::AspectRatioBox => "AspectRatioBox",
            Self::AvatarGroup => "AvatarGroup",
            Self::Banner => "Banner",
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
            Self::PanelStack => "PanelStack",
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

    #[must_use]
    pub const fn is_baseline_aligned(self) -> bool {
        matches!(self.class(), ControlClass::Baseline)
    }

    #[must_use]
    pub const fn is_exclusive(self) -> bool {
        matches!(self.class(), ControlClass::Exclusive)
    }

    pub fn ids_in_class(class: ControlClass) -> impl Iterator<Item = Self> {
        Self::ALL
            .iter()
            .copied()
            .filter(move |id| id.class() == class)
    }

    pub fn ids_in_origin(origin: ControlOrigin) -> impl Iterator<Item = Self> {
        Self::ALL
            .iter()
            .copied()
            .filter(move |id| id.origin() == origin)
    }

    pub fn ids_with_parity_coverage(coverage: ParityCoverage) -> impl Iterator<Item = Self> {
        Self::ALL
            .iter()
            .copied()
            .filter(move |id| id.parity_coverage() == coverage)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum RoadmapTier {
    T1,
    T2,
    T3,
    T4,
}

impl RoadmapTier {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::T1 => "t1",
            Self::T2 => "t2",
            Self::T3 => "t3",
            Self::T4 => "t4",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::T1 => "T1",
            Self::T2 => "T2",
            Self::T3 => "T3",
            Self::T4 => "T4",
        }
    }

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ControlRoadmapEntry {
    pub id: &'static str,
    pub canonical_name: &'static str,
    pub origin: ControlOrigin,
    pub category: ControlCategory,
    pub tier: RoadmapTier,
    pub summary: &'static str,
}

impl ControlRoadmapEntry {
    #[must_use]
    pub const fn class(&self) -> ControlClass {
        self.origin.default_class()
    }

    #[must_use]
    pub const fn status(&self) -> ControlStatus {
        ControlStatus::Planned
    }
}

pub struct ControlRoadmap;

impl ControlRoadmap {
    pub const T1_COUNT: usize = 0;
    pub const T2_COUNT: usize = 0;
    pub const T3_COUNT: usize = 0;

    pub const ALL: &'static [ControlRoadmapEntry] = &[];

    pub const COUNT: usize = Self::ALL.len();

    #[must_use]
    pub const fn entries() -> &'static [ControlRoadmapEntry] {
        Self::ALL
    }

    #[must_use]
    pub fn find_by_id(id: &str) -> Option<&'static ControlRoadmapEntry> {
        Self::ALL.iter().find(|entry| entry.id == id)
    }

    pub fn by_tier(tier: RoadmapTier) -> impl Iterator<Item = &'static ControlRoadmapEntry> {
        Self::ALL.iter().filter(move |entry| entry.tier == tier)
    }

    pub fn by_origin(origin: ControlOrigin) -> impl Iterator<Item = &'static ControlRoadmapEntry> {
        Self::ALL.iter().filter(move |entry| entry.origin == origin)
    }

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
        assert_eq!(WidgetCatalogId::COUNT, 233);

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
