//! 每个标准控件在各状态下都保持恒定的图元数量。
//!
//! 渲染器可以通过修补发生变化的切片来修复*绘制*变更，但前提是场景结构保持不变：
//! 图元的出现或消失会使其后所有图元重新编号，从而迫使整个图元池重写。
//! 悬停控件是 UI 中最常见的操作，因此控件保证走低开销路径：
//!
//!
//!
//! > 控件的状态绝不会改变其输出的图元数量。
//!
//!
//! 需要不同外观的状态仅修改图元的*字段*——颜色槽位、边框宽度、不透明度——而绝不改变图元数量。
//!
//!
//!
//! 该探针由目录驱动：[`unbound_widgets::catalog::probe_widget`] 运行每个组件的真实输出器，
//! 其详尽 `match` 是编译期门禁，防止新组件绕过此契约。

use unbound_widgets::catalog::probe_widget;
use unbound_widgets::{ControlState, PointerPhase, WidgetCatalogId};

/// 控件可能处于的每一种状态组合：阶段 × 聚焦 × 禁用 × 选中。
fn states() -> Vec<ControlState> {
    let mut states = Vec::new();
    for phase in [
        PointerPhase::Idle,
        PointerPhase::Hovered,
        PointerPhase::Pressed,
    ] {
        for focused in [false, true] {
            for disabled in [false, true] {
                for selected in [false, true] {
                    states.push(ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        selected,
                    });
                }
            }
        }
    }
    states
}

/// 悬停时合法不改变图元的组件列表。
///
/// 每个条目保持惰性都有明确记录的原因，而非疏漏：
///
/// * 装饰性 / 只读表面从不响应指针：
///   `Divider`、`Skeleton`、`ProgressBar`、`Image`、`PersonPicture`、`RichTextBlock`、
///   `Containers`、`Form`（仅布局与校验）。
/// * 浮层外框响应 `disabled`/`focused`，但自身没有悬停底色：
///   `ContentDialog`、`SplitView`、`AlertDialog`、`Flyout`、`ToolTip`、
///   `HoverCard`、`InfoBar`（仅焦点环）、`Toast`（仅不透明度）。
/// * 悬停高亮驻留在各自交互状态（如 `MenuState::highlighted`、`ChartState::hover`、
///   `TableState`、`PropertyGridState` 等）而非 `ControlState::phase` 中的组件：
///   `MenuFlyout`、`ContextMenu`、`Chart`、`Table`、`PropertyGrid`、`CommandPalette`、
///   `BreadcrumbBar`、`ColorPicker`、`CurveEditor`、`Minimap`、
///   `Gizmo`、`NodeGraph`、`Ruler`、`TaskHud`（子图标按钮悬停态由 `TaskHudControlStates::hovered_target` 独立追踪，避免整卡悬停串扰）。
/// * `Overlay` 仅做定位/栈记账，不输出任何图元。
/// * `Pivot` 的整排只有一个命中区域，`ControlState` 不携带「悬停在哪一项」，
///   逐标签悬停反馈由调用方用独立命中区域自行维护。
const INERT_BY_DESIGN: &[WidgetCatalogId] = &[
    WidgetCatalogId::InfoBar,
    WidgetCatalogId::AlertDialog,
    WidgetCatalogId::AspectRatioBox,
    WidgetCatalogId::PersonPicture,
    WidgetCatalogId::AvatarGroup,
    WidgetCatalogId::InfoBadge,
    WidgetCatalogId::BreadcrumbBar,
    WidgetCatalogId::Chart,
    WidgetCatalogId::ColorPicker,
    WidgetCatalogId::ColorSwatch,
    WidgetCatalogId::CommandPalette,
    WidgetCatalogId::Containers,
    WidgetCatalogId::ContextMenu,
    WidgetCatalogId::CurveEditor,
    WidgetCatalogId::Descriptions,
    WidgetCatalogId::Divider,
    WidgetCatalogId::SplitView,
    WidgetCatalogId::EmptyState,
    WidgetCatalogId::Form,
    WidgetCatalogId::Gizmo,
    WidgetCatalogId::GradientEditor,
    WidgetCatalogId::HoverCard,
    WidgetCatalogId::FontIcon,
    WidgetCatalogId::Image,
    WidgetCatalogId::LoadingOverlay,
    WidgetCatalogId::MenuFlyout,
    WidgetCatalogId::Minimap,
    WidgetCatalogId::ContentDialog,
    WidgetCatalogId::MultiSplit,
    WidgetCatalogId::NinePatch,
    WidgetCatalogId::NodeGraph,
    WidgetCatalogId::Overlay,
    WidgetCatalogId::Pivot,
    WidgetCatalogId::Flyout,
    WidgetCatalogId::ProgressBar,
    WidgetCatalogId::PropertyGrid,
    WidgetCatalogId::RichTextBlock,
    WidgetCatalogId::RichTextLine,
    WidgetCatalogId::Ruler,
    WidgetCatalogId::Skeleton,
    WidgetCatalogId::ProgressRing,
    WidgetCatalogId::StackPanel,
    WidgetCatalogId::StatusBar,
    WidgetCatalogId::Table,
    WidgetCatalogId::TaskHud,
    WidgetCatalogId::TerminalView,
    WidgetCatalogId::Toast,
    WidgetCatalogId::ToolTip,
    WidgetCatalogId::TreeTable,
    WidgetCatalogId::VirtualMasonry,
    WidgetCatalogId::Watermark,
    WidgetCatalogId::Wrap,
    WidgetCatalogId::AppBarSeparator,
    WidgetCatalogId::Grid,
    WidgetCatalogId::Canvas,
    WidgetCatalogId::RelativePanel,
    WidgetCatalogId::VariableSizedWrapGrid,
    WidgetCatalogId::Viewbox,
    WidgetCatalogId::ContentPresenter,
    WidgetCatalogId::TwoPaneView,
    WidgetCatalogId::TextBlock,
    WidgetCatalogId::RichTextBlockOverflow,
    WidgetCatalogId::RadioButtons,
    WidgetCatalogId::AppBarElementContainer,
    WidgetCatalogId::SymbolIcon,
    WidgetCatalogId::BitmapIcon,
    WidgetCatalogId::PathIcon,
    WidgetCatalogId::ImageIcon,
    WidgetCatalogId::ItemsControl,
    WidgetCatalogId::ItemsRepeater,
    WidgetCatalogId::SemanticZoom,
    WidgetCatalogId::ScrollViewer,
    WidgetCatalogId::ScrollPresenter,
    WidgetCatalogId::Frame,
    WidgetCatalogId::TitleBar,
    WidgetCatalogId::MediaTransportControls,
    WidgetCatalogId::MediaPlayerElement,
    WidgetCatalogId::AnimatedIcon,
    WidgetCatalogId::AnimatedVisualPlayer,
    WidgetCatalogId::ParallaxView,
    WidgetCatalogId::WebView2,
    WidgetCatalogId::CaptureElement,
    WidgetCatalogId::SwapChainPanel,
    WidgetCatalogId::AppWindow,
    WidgetCatalogId::MapControl,
    WidgetCatalogId::LottieVisualSource,
    WidgetCatalogId::InkCanvas,
    WidgetCatalogId::InkPresenter,
    WidgetCatalogId::TableViewWasdk,
    WidgetCatalogId::ChartWasdk,
    WidgetCatalogId::MarkdownTextBlock,
    WidgetCatalogId::UniformGrid,
    WidgetCatalogId::ConstrainedBox,
    WidgetCatalogId::DockPanel,
    WidgetCatalogId::SwitchPresenter,
    WidgetCatalogId::HeaderedItemsControl,
    WidgetCatalogId::HeaderedTreeView,
    WidgetCatalogId::PropertySizer,
    WidgetCatalogId::ContentSizer,
    WidgetCatalogId::ColorPickerButton,
    WidgetCatalogId::WrapLayout,
    WidgetCatalogId::StaggeredLayout,
    WidgetCatalogId::Segmented,
    WidgetCatalogId::LayoutTransformControl,
    WidgetCatalogId::MetadataControl,
    WidgetCatalogId::TabbedCommandBar,
    WidgetCatalogId::RichSuggestBox,
    WidgetCatalogId::DataTablePanel,
    WidgetCatalogId::CanvasLayout,
    WidgetCatalogId::StackedNotificationsBehavior,
    WidgetCatalogId::AttachedShadow,
    WidgetCatalogId::PipelineVisual,
    WidgetCatalogId::RadialGradientBrush,
    WidgetCatalogId::TransitionHelper,
    WidgetCatalogId::CameraPreview,
    WidgetCatalogId::RivePlayer,
    WidgetCatalogId::Eyedropper,
    WidgetCatalogId::MarqueeText,
    WidgetCatalogId::AdaptiveGridView,
    WidgetCatalogId::DropShadowPanel,
    WidgetCatalogId::HeaderedTextBlock,
    WidgetCatalogId::OpacityMaskView,
    WidgetCatalogId::DockLayout,
    WidgetCatalogId::UniformGridLayout,
    WidgetCatalogId::CanvasView,
    WidgetCatalogId::TokenView,
    WidgetCatalogId::ImageEx,
    WidgetCatalogId::TileControl,
    WidgetCatalogId::Shield,
    WidgetCatalogId::StepBarWizard,
    WidgetCatalogId::CheckBoxWithDescription,
    WidgetCatalogId::FlipSide,
    WidgetCatalogId::AnalogClock,
    WidgetCatalogId::Magnifier,
    WidgetCatalogId::ExcelColumnFilterTable,
    WidgetCatalogId::SplashScreen,
    WidgetCatalogId::ExpressionNumberBox,
    WidgetCatalogId::LiveChartsSuite,
    WidgetCatalogId::ShortcutKeyVisual,
    WidgetCatalogId::ShortcutHint,
    WidgetCatalogId::CornerPreview,
    WidgetCatalogId::WizardSteps,
    WidgetCatalogId::TransferStage,
];

/// 在测试 crate 中镜像的编译期门禁：无通配符的详尽 `match`。
/// 新变体在命名处理前无法通过编译，与 `catalog.rs` 中的探针一致。
///
fn component_name(id: WidgetCatalogId) -> &'static str {
    match id {
        WidgetCatalogId::ExpanderGroup => "accordion",
        WidgetCatalogId::InfoBar => "alert",
        WidgetCatalogId::AlertDialog => "alert_dialog",
        WidgetCatalogId::PersonPicture => "avatar",
        WidgetCatalogId::InfoBadge => "badge",
        WidgetCatalogId::BreadcrumbBar => "breadcrumb",
        WidgetCatalogId::Button => "button",
        WidgetCatalogId::CanvasToolbar => "canvas_toolbar",
        WidgetCatalogId::Chart => "chart",
        WidgetCatalogId::CheckBox => "checkbox",
        WidgetCatalogId::CodeBlock => "code_block",
        WidgetCatalogId::ColorPicker => "color_picker",
        WidgetCatalogId::ColorSwatch => "color_swatch",
        WidgetCatalogId::ComboBoxEditable => "combobox",
        WidgetCatalogId::CommandPalette => "command_palette",
        WidgetCatalogId::Containers => "containers",
        WidgetCatalogId::ContextMenu => "context_menu",
        WidgetCatalogId::CurveEditor => "curve_editor",
        WidgetCatalogId::CalendarView => "date_picker",
        WidgetCatalogId::Divider => "divider",
        WidgetCatalogId::Dock => "dock",
        WidgetCatalogId::SplitView => "drawer",
        WidgetCatalogId::FileDrop => "file_drop",
        WidgetCatalogId::Form => "form",
        WidgetCatalogId::Gizmo => "gizmo",
        WidgetCatalogId::HoverCard => "hover_card",
        WidgetCatalogId::Image => "image",
        WidgetCatalogId::MenuFlyout => "menu",
        WidgetCatalogId::MenuBar => "menubar",
        WidgetCatalogId::Minimap => "minimap",
        WidgetCatalogId::ContentDialog => "modal",
        WidgetCatalogId::NodeGraph => "node_graph",
        WidgetCatalogId::NumberBox => "number_input",
        WidgetCatalogId::Overlay => "overlay",
        WidgetCatalogId::Flyout => "popover",
        WidgetCatalogId::ProgressBar => "progress",
        WidgetCatalogId::PropertyGrid => "property_grid",
        WidgetCatalogId::RadioButton => "radio",
        WidgetCatalogId::RichTextBlock => "rich_text",
        WidgetCatalogId::RichTextLine => "rich_text_line",
        WidgetCatalogId::Ruler => "ruler",
        WidgetCatalogId::ScrollView => "scroll",
        WidgetCatalogId::SelectorBar => "segmented",
        WidgetCatalogId::ComboBox => "select",
        WidgetCatalogId::Skeleton => "skeleton",
        WidgetCatalogId::Slider => "slider",
        WidgetCatalogId::SplitPane => "split_pane",
        WidgetCatalogId::ToggleSwitch => "switch",
        WidgetCatalogId::Table => "table",
        WidgetCatalogId::TabView => "tabs",
        WidgetCatalogId::TagInput => "tag_input",
        WidgetCatalogId::TextBoxMultiline => "text_area",
        WidgetCatalogId::TextBox => "text_input",
        WidgetCatalogId::Toast => "toast",
        WidgetCatalogId::CommandBar => "toolbar",
        WidgetCatalogId::ToolTip => "tooltip",
        WidgetCatalogId::TreeView => "tree_view",
        WidgetCatalogId::ListView => "virtual_views",
        WidgetCatalogId::Expander => "collapsible",
        WidgetCatalogId::Masonry => "masonry",
        WidgetCatalogId::PipsPager => "pagination",
        WidgetCatalogId::Stepper => "stepper",
        WidgetCatalogId::AutoSuggestBox => "autocomplete",
        WidgetCatalogId::Banner => "banner",
        WidgetCatalogId::Cascader => "cascader",
        WidgetCatalogId::DateRangePicker => "date_range_picker",
        WidgetCatalogId::HotkeyInput => "hotkey_input",
        WidgetCatalogId::PinInput => "pin_input",
        WidgetCatalogId::Popconfirm => "popconfirm",
        WidgetCatalogId::RatingControl => "rating",
        WidgetCatalogId::ProgressRing => "spinner",
        WidgetCatalogId::TimePicker => "time_picker",
        WidgetCatalogId::Transfer => "transfer",
        WidgetCatalogId::FlipView => "carousel",
        WidgetCatalogId::CodeEditor => "code_editor",
        WidgetCatalogId::DataGrid => "data_grid",
        WidgetCatalogId::Timeline => "timeline",
        WidgetCatalogId::TimelineTrack => "timeline_track",
        WidgetCatalogId::Tour => "tour",
        WidgetCatalogId::Watermark => "watermark",
        WidgetCatalogId::AspectRatioBox => "masonry",
        WidgetCatalogId::AvatarGroup => "avatar",
        WidgetCatalogId::Chip => "badge",
        WidgetCatalogId::EmptyState => "hover_card",
        WidgetCatalogId::GradientEditor => "curve_editor",
        WidgetCatalogId::FontIcon => "font_icon",
        WidgetCatalogId::LoadingOverlay => "spinner",
        WidgetCatalogId::NinePatch => "image",
        WidgetCatalogId::StackPanel => "containers",
        WidgetCatalogId::StatusBar => "toolbar",
        WidgetCatalogId::Wrap => "containers",
        WidgetCatalogId::SplitButton => "split_button",
        WidgetCatalogId::ToggleButton => "toggle_button",
        WidgetCatalogId::TreeTable => "tree_table",
        WidgetCatalogId::MultiSplit => "multi_split",
        WidgetCatalogId::Descriptions => "descriptions",
        WidgetCatalogId::VirtualMasonry => "virtual_masonry",
        WidgetCatalogId::TerminalView => "terminal_view",
        WidgetCatalogId::AddressBar => "address_bar",
        WidgetCatalogId::GenericDataTable => "generic_data_table",
        WidgetCatalogId::PipelineView => "pipeline_view",
        WidgetCatalogId::Pivot => "pivot",
        WidgetCatalogId::QueryBuilder => "query_builder",
        WidgetCatalogId::SchemaForm => "schema_form",
        WidgetCatalogId::ShortcutManager => "shortcut_manager",
        WidgetCatalogId::ShortcutBar => "shortcut_bar",
        WidgetCatalogId::NavigationView => "navigation_view",
        WidgetCatalogId::PerformanceMonitor => "performance_monitor",
        WidgetCatalogId::TaskHud => "task_hud",
        WidgetCatalogId::CalendarDatePicker => "calendar_date_picker",
        WidgetCatalogId::DatePicker => "date_picker_wheel",
        WidgetCatalogId::DropDownButton => "drop_down_button",
        WidgetCatalogId::HyperlinkButton => "hyperlink_button",
        WidgetCatalogId::PasswordBox => "password_box",
        WidgetCatalogId::RepeatButton => "repeat_button",
        WidgetCatalogId::ToggleSplitButton => "toggle_split_button",
        WidgetCatalogId::RichEditBox => "rich_edit_box",
        WidgetCatalogId::GridView => "grid_view",
        WidgetCatalogId::ListBox => "list_box",
        WidgetCatalogId::CommandBarFlyout => "command_bar_flyout",
        WidgetCatalogId::AppBarButton => "app_bar",
        WidgetCatalogId::AppBarToggleButton => "app_bar",
        WidgetCatalogId::AppBarSeparator => "app_bar",
        WidgetCatalogId::SwipeControl => "swipe_control",
        WidgetCatalogId::RefreshContainer => "refresh_container",
        WidgetCatalogId::TeachingTip => "teaching_tip",
        WidgetCatalogId::AnnotatedScrollBar => "annotated_scroll_bar",
        WidgetCatalogId::ItemsView => "items_view",
        WidgetCatalogId::RangeSelector => "range_selector",
        WidgetCatalogId::RadialGauge => "radial_gauge",
        WidgetCatalogId::OrbitView => "orbit_view",
        WidgetCatalogId::BladeView => "blade_view",
        WidgetCatalogId::HeaderedContentControl => "headered_content",
        WidgetCatalogId::ImageCropper => "image_cropper",
        WidgetCatalogId::HexView => "hex_view",
        WidgetCatalogId::PixelInspector => "pixel_inspector",
        WidgetCatalogId::Viewport2D => "viewport_2d",
        WidgetCatalogId::CustomViewport => "custom_viewport",
        WidgetCatalogId::SettingsCard => "settings_card",
        WidgetCatalogId::SettingsExpander => "settings_expander",
        WidgetCatalogId::Grid => "grid_panel",
        WidgetCatalogId::Canvas => "canvas_panel",
        WidgetCatalogId::RelativePanel => "relative_panel",
        WidgetCatalogId::VariableSizedWrapGrid => "variable_sized_wrap_grid",
        WidgetCatalogId::Viewbox => "viewbox",
        WidgetCatalogId::ContentPresenter => "content_presenter",
        WidgetCatalogId::TwoPaneView => "two_pane_view",
        WidgetCatalogId::TextBlock => "text_block",
        WidgetCatalogId::RichTextBlockOverflow => "rich_text_block_overflow",
        WidgetCatalogId::RadioButtons => "radio_buttons",
        WidgetCatalogId::AppBarElementContainer => "app_bar_element_container",
        WidgetCatalogId::SymbolIcon => "symbol_icon",
        WidgetCatalogId::BitmapIcon => "bitmap_icon",
        WidgetCatalogId::PathIcon => "path_icon",
        WidgetCatalogId::ImageIcon => "image_icon",
        WidgetCatalogId::SplitMenuFlyoutItem => "split_menu_flyout_item",
        WidgetCatalogId::ItemsControl => "items_control",
        WidgetCatalogId::ItemsRepeater => "items_repeater",
        WidgetCatalogId::SemanticZoom => "semantic_zoom",
        WidgetCatalogId::ScrollViewer => "scroll_viewer",
        WidgetCatalogId::ScrollPresenter => "scroll_presenter",
        WidgetCatalogId::Frame => "frame",
        WidgetCatalogId::TitleBar => "title_bar_widget",
        WidgetCatalogId::MediaTransportControls => "media_transport_controls",
        WidgetCatalogId::MediaPlayerElement => "media_player_element",
        WidgetCatalogId::AnimatedIcon => "animated_icon",
        WidgetCatalogId::AnimatedVisualPlayer => "animated_visual_player",
        WidgetCatalogId::ParallaxView => "parallax_view",
        WidgetCatalogId::WebView2 => "web_view_2",
        WidgetCatalogId::CaptureElement => "capture_element",
        WidgetCatalogId::SwapChainPanel => "swap_chain_panel",
        WidgetCatalogId::AppWindow => "app_window",
        WidgetCatalogId::MapControl => "map_control",
        WidgetCatalogId::LottieVisualSource => "lottie_visual_source",
        WidgetCatalogId::InkCanvas => "ink_canvas",
        WidgetCatalogId::InkPresenter => "ink_presenter",
        WidgetCatalogId::TableViewWasdk => "table_view_wasdk",
        WidgetCatalogId::ChartWasdk => "chart_wasdk",
        WidgetCatalogId::MarkdownTextBlock => "markdown_text_block",
        WidgetCatalogId::UniformGrid => "uniform_grid",
        WidgetCatalogId::ConstrainedBox => "constrained_box",
        WidgetCatalogId::DockPanel => "dock_panel",
        WidgetCatalogId::SwitchPresenter => "switch_presenter",
        WidgetCatalogId::HeaderedItemsControl => "headered_items_control",
        WidgetCatalogId::HeaderedTreeView => "headered_tree_view",
        WidgetCatalogId::PropertySizer => "property_sizer",
        WidgetCatalogId::ContentSizer => "content_sizer",
        WidgetCatalogId::ColorPickerButton => "color_picker_button",
        WidgetCatalogId::WrapLayout => "wrap_layout",
        WidgetCatalogId::StaggeredLayout => "staggered_layout",
        WidgetCatalogId::Segmented => "segmented",
        WidgetCatalogId::LayoutTransformControl => "layout_transform_control",
        WidgetCatalogId::MetadataControl => "metadata_control",
        WidgetCatalogId::TabbedCommandBar => "tabbed_command_bar",
        WidgetCatalogId::RichSuggestBox => "rich_suggest_box",
        WidgetCatalogId::DataTablePanel => "data_table_panel",
        WidgetCatalogId::CanvasLayout => "canvas_layout",
        WidgetCatalogId::StackedNotificationsBehavior => "stacked_notifications_behavior",
        WidgetCatalogId::AttachedShadow => "attached_shadow",
        WidgetCatalogId::PipelineVisual => "pipeline_visual",
        WidgetCatalogId::RadialGradientBrush => "radial_gradient_brush",
        WidgetCatalogId::TransitionHelper => "transition_helper",
        WidgetCatalogId::CameraPreview => "camera_preview",
        WidgetCatalogId::RivePlayer => "rive_player",
        WidgetCatalogId::Eyedropper => "eyedropper",
        WidgetCatalogId::MarqueeText => "marquee_text",
        WidgetCatalogId::AdaptiveGridView => "adaptive_grid_view",
        WidgetCatalogId::DropShadowPanel => "drop_shadow_panel",
        WidgetCatalogId::HeaderedTextBlock => "headered_text_block",
        WidgetCatalogId::OpacityMaskView => "opacity_mask_view",
        WidgetCatalogId::DockLayout => "dock_layout",
        WidgetCatalogId::UniformGridLayout => "uniform_grid_layout",
        WidgetCatalogId::CanvasView => "canvas_view",
        WidgetCatalogId::TokenView => "token_view",
        WidgetCatalogId::ImageEx => "image_ex",
        WidgetCatalogId::TileControl => "tile_control",
        WidgetCatalogId::Shield => "shield",
        WidgetCatalogId::StepBarWizard => "step_bar_wizard",
        WidgetCatalogId::CheckBoxWithDescription => "checkbox_with_description",
        WidgetCatalogId::FlipSide => "flip_side",
        WidgetCatalogId::AnalogClock => "analog_clock",
        WidgetCatalogId::Magnifier => "magnifier",
        WidgetCatalogId::ExcelColumnFilterTable => "excel_column_filter_table",
        WidgetCatalogId::SplashScreen => "splash_screen",
        WidgetCatalogId::ExpressionNumberBox => "expression_number_box",
        WidgetCatalogId::LiveChartsSuite => "livecharts_suite",
        WidgetCatalogId::ShortcutKeyVisual => "shortcut_key_visual",
        WidgetCatalogId::ShortcutHint => "shortcut_hint",
        WidgetCatalogId::CornerPreview => "corner_preview",
        WidgetCatalogId::CopyButton => "copy_button",
        WidgetCatalogId::WizardSteps => "wizard_steps",
        WidgetCatalogId::TransferStage => "transfer_stage",
        WidgetCatalogId::PanelStack => "panel_stack",
    }
}

#[test]
fn no_control_changes_its_primitive_count_between_states() {
    let mut failures = Vec::new();
    for &id in WidgetCatalogId::ALL {
        let baseline = probe_widget(id, ControlState::default()).primitives.len();
        for state in states() {
            let count = probe_widget(id, state).primitives.len();
            if count != baseline {
                failures.push(format!(
                    "{} emits {count} primitives in {state:?}, but {baseline} when idle",
                    id.module_name()
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} control(s) changed shape with their state:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// 探针不得流于形式：悬停必须实际改变*某些字段*。
///
/// 若所有状态绘制完全相同，上方的形状测试虽会通过却毫无意义，因此本测试断言契约的另一半：
/// 状态变更即字段变更，这正是渲染器可直接修补的部分。
/// 上方 [`INERT_BY_DESIGN`] 中列出的组件因已记录的原因豁免。
///
///
#[test]
fn every_interactive_control_paints_differently_when_hovered() {
    let idle = ControlState {
        phase: PointerPhase::Idle,
        ..ControlState::default()
    };
    let hovered = ControlState {
        phase: PointerPhase::Hovered,
        ..ControlState::default()
    };
    let mut same = Vec::new();
    for &id in WidgetCatalogId::ALL {
        let idle_primitives = probe_widget(id, idle).primitives;
        let hovered_primitives = probe_widget(id, hovered).primitives;
        if idle_primitives == hovered_primitives && !INERT_BY_DESIGN.contains(&id) {
            same.push(id.module_name());
        }
    }
    assert!(
        same.is_empty(),
        "these controls paint the same idle and hovered: {same:?}"
    );
}

#[test]
fn the_probe_covers_every_component() {
    let mut probed = Vec::new();
    for &id in WidgetCatalogId::ALL {
        // 详尽 match 是门禁；witness 证明探针确实运行了该组件的输出器。
        //
        let name = component_name(id);
        assert_eq!(name, id.module_name());
        let probe = probe_widget(id, ControlState::default());
        assert_eq!(probe.witness.id(), id);
        probed.push(id);
    }
    probed.sort_unstable_by_key(|id| *id as usize);
    probed.dedup();
    assert_eq!(
        probed.len(),
        WidgetCatalogId::COUNT,
        "the probe must cover every component exactly once"
    );
    // 控件目录的条目数：这个数字是门禁——新增控件必须同步更新，
    // 否则「每个控件都被探针覆盖」这句话就不再成立。
    assert_eq!(WidgetCatalogId::COUNT, 233);
}

#[test]
fn calendar_view_and_date_range_picker_respond_to_hover_and_press_with_stable_shape() {
    let idle = ControlState {
        phase: PointerPhase::Idle,
        ..ControlState::default()
    };
    let hovered = ControlState {
        phase: PointerPhase::Hovered,
        ..ControlState::default()
    };
    let pressed = ControlState {
        phase: PointerPhase::Pressed,
        ..ControlState::default()
    };

    for id in [
        WidgetCatalogId::CalendarView,
        WidgetCatalogId::DateRangePicker,
    ] {
        assert!(
            !INERT_BY_DESIGN.contains(&id),
            "{id:?} must not be listed in INERT_BY_DESIGN"
        );
        let idle_prims = probe_widget(id, idle).primitives;
        let hovered_prims = probe_widget(id, hovered).primitives;
        let pressed_prims = probe_widget(id, pressed).primitives;

        assert_eq!(
            idle_prims.len(),
            hovered_prims.len(),
            "{id:?} primitive count must stay stable between Idle and Hovered"
        );
        assert_eq!(
            idle_prims.len(),
            pressed_prims.len(),
            "{id:?} primitive count must stay stable between Idle and Pressed"
        );
        assert_ne!(
            idle_prims, hovered_prims,
            "{id:?} must paint differently when hovered"
        );
        assert_ne!(
            idle_prims, pressed_prims,
            "{id:?} must paint differently when pressed"
        );
    }
}

#[test]
fn all_catalog_widgets_emit_zero_local_focus_ring_primitives_across_24_states() {
    let focus_ring_raw = u32::from(unbound_theme::Token::FOCUS_RING.raw());
    let all_states = states();
    for &id in WidgetCatalogId::ALL {
        for &state in &all_states {
            let probe = probe_widget(id, state);
            assert!(
                !probe.primitives.iter().any(|p| {
                    p.prim_type() == unbound_gpu::data::PrimType::Stroke
                        && p.border_token_or_tex == focus_ring_raw
                }),
                "{id:?} must not emit local Token::FOCUS_RING stroke primitive in state {state:?}"
            );
        }
    }
}

#[test]
fn notice_family_copy_button_keeps_24_state_and_copied_stable_shape() {
    use unbound_icons::{FluentIcon, IconAtlas, IconSource};
    use unbound_math::Rect;
    use unbound_widgets::alert::{AlertDesc, Severity, emit_alert};
    use unbound_widgets::banner::{BannerDesc, emit_banner};
    use unbound_widgets::notice::{NoticeEntry, NoticeGlyphSet, NoticeRenderOptions, emit_notice};
    use unbound_widgets::toast::{ToastEntry, emit_toast};
    use unbound_widgets::{IconEmitContext, WidgetOutput};

    let rect = Rect::new(0.0, 0.0, 420.0, 64.0);
    let all_states = states();
    let mut atlas = IconAtlas::new();

    type NoticeEmitter = Box<dyn Fn(bool, ControlState) -> WidgetOutput>;
    let builders: [(&str, NoticeEmitter); 5] = [
        (
            "Alert",
            Box::new(move |copied, state| {
                let mut desc = AlertDesc::new(rect, Severity::Warning, "Notice").dismissible();
                desc.copied = copied;
                emit_alert(1, &desc, &[], state)
            }),
        ),
        (
            "Banner",
            Box::new(move |copied, state| {
                let mut desc = BannerDesc::new(rect, "Notice", Severity::Info);
                desc.copied = copied;
                emit_banner(2, &desc, state, &[])
            }),
        ),
        (
            "NoticeStandardCard",
            Box::new(move |copied, state| {
                let entry = NoticeEntry::standard_card(3, "Notice", "Detail")
                    .with_severity(Severity::Info)
                    .with_copyable(true);
                emit_notice(
                    3,
                    &entry,
                    rect,
                    &NoticeGlyphSet::default(),
                    state,
                    NoticeRenderOptions {
                        copied,
                        ..NoticeRenderOptions::default()
                    },
                )
                .output
            }),
        ),
        (
            "NoticeSystemBanner",
            Box::new(move |copied, state| {
                let entry = NoticeEntry::system_banner(4, "Notice", "Detail")
                    .with_severity(Severity::Success)
                    .with_copyable(true);
                emit_notice(
                    4,
                    &entry,
                    rect,
                    &NoticeGlyphSet::default(),
                    state,
                    NoticeRenderOptions {
                        copied,
                        ..NoticeRenderOptions::default()
                    },
                )
                .output
            }),
        ),
        (
            "Toast",
            Box::new(move |copied, state| {
                let mut entry = ToastEntry::new(5, "Notice", Severity::Success).copyable(true);
                entry.copied = copied;
                entry.y_spring.value = 0.0;
                entry.opacity_spring.value = 1.0;
                emit_toast(5, &entry, rect, &[], state).output
            }),
        ),
    ];

    for (name, build) in builders {
        let mut raw_counts = Vec::with_capacity(48);
        let mut resolved_counts = Vec::with_capacity(48);
        for copied in [false, true] {
            let expected = IconSource::fluent(if copied {
                FluentIcon::Check
            } else {
                FluentIcon::Copy
            });
            for &state in &all_states {
                let mut out = build(copied, state);
                let is_overlay = !out.overlays.is_empty();
                if is_overlay {
                    let ov = &out.overlays[0];
                    assert!(
                        ov.icons.iter().any(|ic| ic.source == expected),
                        "{name} overlay must emit {expected:?}"
                    );
                    raw_counts.push(ov.primitives.len());
                } else {
                    assert_eq!(out.icons.len(), 1, "{name} must emit 1 copy icon command");
                    assert_eq!(out.icons[0].source, expected, "{name} icon mismatch");
                    raw_counts.push(out.primitives.len());
                }
                IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                    &mut out,
                    &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
                );
                let resolved_len = if is_overlay {
                    out.overlays[0].primitives.len()
                } else {
                    out.primitives.len()
                };
                resolved_counts.push(resolved_len);
            }
        }
        assert!(
            raw_counts.windows(2).all(|w| w[0] == w[1]),
            "{name} raw primitive count diverged across 24 states × copied: {raw_counts:?}"
        );
        assert!(
            resolved_counts.windows(2).all(|w| w[0] == w[1]),
            "{name} resolved primitive count diverged across 24 states × copied: {resolved_counts:?}"
        );
    }
}

#[test]
fn seven_core_interactive_widgets_expose_icon_motion_override_m3_cap_and_stable_shape() {
    use unbound_anim::{IconMotionOverride, IconMotionProfile, IconMotionTier, RotationDirection};
    use unbound_icons::{
        CustomIconRig, CustomIconRigLayer, DuotonePreset, FluentIcon, IconAtlas, PathIconSource,
        RIG_VIEW_BOX_20, RigLayerMotion,
    };
    use unbound_math::Rect;
    use unbound_text::{GlyphCache, TextEngine};
    use unbound_widgets::app_bar::{AppBarButtonDesc, emit_app_bar_button};
    use unbound_widgets::button::{ButtonDesc, emit_button};
    use unbound_widgets::navigation_view::{
        NavigationViewDesc, NavigationViewItem, NavigationViewMenuItem,
        NavigationViewPaneDisplayMode, NavigationViewState, emit_navigation_view,
    };
    use unbound_widgets::shell::{IconButtonDesc, WidgetIcon, emit_icon_button};
    use unbound_widgets::split_button::{SplitButtonDesc, SplitButtonState, emit_split_button};
    use unbound_widgets::toggle_button::{ToggleButtonDesc, ToggleButtonState, emit_toggle_button};
    use unbound_widgets::toolbar::{
        ToolbarDesc, ToolbarItem, ToolbarState, ToolbarTokens, emit_toolbar_item,
    };
    use unbound_widgets::{IconEmitContext, TextCtx};

    let custom_rig = CustomIconRig::builder().with_layer(
        CustomIconRigLayer::from_path(
            PathIconSource::new("M4 10H16", RIG_VIEW_BOX_20).with_stroke(1.5),
        )
        .with_motion(RigLayerMotion::new().with_rotation_deg(15.0)),
    );
    let custom_override = IconMotionOverride::Profile(IconMotionProfile::Spin {
        direction: RotationDirection::Clockwise,
    });
    let rect = Rect::new(0.0, 0.0, 120.0, 36.0);
    let sq = Rect::new(0.0, 0.0, 36.0, 36.0);
    let all_states = states();
    let mut atlas = IconAtlas::new();
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();

    // 1. ButtonDesc：支持 .with_icon_motion(...)，标准按钮槽位上限 M3，24 态 Stable Shape 恒定。
    let mut counts = Vec::new();
    for icon in [
        WidgetIcon::duotone_source(DuotonePreset::Delete),
        WidgetIcon::custom_rig(custom_rig.clone()),
    ] {
        let mut per_icon_counts = Vec::new();
        for &st in &all_states {
            let desc = ButtonDesc::new(rect, "Action")
                .with_widget_icon(icon.clone())
                .with_icon_motion(custom_override);
            let mut out = emit_button(101, &desc, st, &mut []);
            assert_eq!(out.icons.len(), 1);
            let binding = out.icons[0]
                .motion_slot
                .expect("ButtonDesc icon must carry motion binding");
            assert_eq!(
                binding.slot.max_tier(),
                if st.disabled {
                    IconMotionTier::M0
                } else {
                    IconMotionTier::M3
                }
            );
            assert_eq!(
                binding.override_mode,
                if st.disabled {
                    IconMotionOverride::Disabled
                } else {
                    custom_override
                }
            );
            IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
                &mut out,
                &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
            );
            per_icon_counts.push(out.primitives.len());
        }
        assert!(per_icon_counts.windows(2).all(|w| w[0] == w[1]));
        counts.push(per_icon_counts[0]);
    }
    assert!(counts[0] > 0 && counts[1] > 0);

    // 2. IconButtonDesc：支持 .with_icon_motion(...)，标准 36px 按钮槽位 M3，24 态恒定。
    let mut ib_counts = Vec::new();
    for &st in &all_states {
        let desc = IconButtonDesc::new(WidgetIcon::custom_rig(custom_rig.clone()), "Custom")
            .with_rect(sq)
            .with_icon_motion(custom_override);
        let mut out = emit_icon_button(102, &desc, st);
        assert_eq!(out.icons.len(), 1);
        let binding = out.icons[0]
            .motion_slot
            .expect("IconButtonDesc must carry motion binding");
        assert_eq!(
            binding.slot.max_tier(),
            if st.disabled {
                IconMotionTier::M0
            } else {
                IconMotionTier::M3
            }
        );
        assert_eq!(
            binding.override_mode,
            if st.disabled {
                IconMotionOverride::Disabled
            } else {
                custom_override
            }
        );
        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
            &mut out,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        ib_counts.push(out.primitives.len());
    }
    assert!(ib_counts.windows(2).all(|w| w[0] == w[1]));

    // 3. ToggleButtonDesc：支持 .with_icon_motion(...)，槽位 M3。
    let mut tb_counts = Vec::new();
    let toggle_state = ToggleButtonState::new(false);
    for &st in &all_states {
        let desc = ToggleButtonDesc::new(rect, "Pin", false)
            .with_icon(WidgetIcon::duotone_source(DuotonePreset::Pin))
            .with_icon_motion(custom_override);
        let mut out = emit_toggle_button(103, &desc, &toggle_state, st);
        assert_eq!(out.icons.len(), 1);
        let binding = out.icons[0]
            .motion_slot
            .expect("ToggleButtonDesc must carry motion binding");
        assert_eq!(
            binding.slot.max_tier(),
            if st.disabled {
                IconMotionTier::M0
            } else {
                IconMotionTier::M3
            }
        );
        assert_eq!(
            binding.override_mode,
            if st.disabled {
                IconMotionOverride::Disabled
            } else {
                custom_override
            }
        );
        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
            &mut out,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        tb_counts.push(out.primitives.len());
    }
    assert!(tb_counts.windows(2).all(|w| w[0] == w[1]));

    // 4. SplitButtonDesc：支持 .with_icon_motion(...)，主图标槽位 M3。
    let mut sb_counts = Vec::new();
    let split_state = SplitButtonState::new();
    for &st in &all_states {
        let desc = SplitButtonDesc::new(rect, "Save")
            .with_icon(WidgetIcon::duotone_source(DuotonePreset::Sort))
            .with_icon_motion(custom_override);
        let mut out = emit_split_button(104, &desc, &split_state, st);
        let main_binding = out.icons[0]
            .motion_slot
            .expect("SplitButtonDesc main icon must carry motion binding");
        assert_eq!(
            main_binding.slot.max_tier(),
            if st.disabled {
                IconMotionTier::M0
            } else {
                IconMotionTier::M3
            }
        );
        assert_eq!(
            main_binding.override_mode,
            if st.disabled {
                IconMotionOverride::Disabled
            } else {
                custom_override
            }
        );
        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
            &mut out,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        sb_counts.push(out.primitives.len());
    }
    assert!(sb_counts.windows(2).all(|w| w[0] == w[1]));

    // 5. AppBarButtonDesc：支持 .with_icon_motion(...)，槽位 M3。
    let mut ab_counts = Vec::new();
    for &st in &all_states {
        let desc = AppBarButtonDesc::new(Rect::new(0.0, 0.0, 68.0, 48.0), "Sync")
            .with_icon(FluentIcon::Refresh)
            .with_icon_motion(custom_override);
        let mut out = emit_app_bar_button(105, &desc, st, &mut []);
        assert_eq!(out.icons.len(), 1);
        let binding = out.icons[0]
            .motion_slot
            .expect("AppBarButtonDesc must carry motion binding");
        assert_eq!(
            binding.slot.max_tier(),
            if st.disabled {
                IconMotionTier::M0
            } else {
                IconMotionTier::M3
            }
        );
        assert_eq!(
            binding.override_mode,
            if st.disabled {
                IconMotionOverride::Disabled
            } else {
                custom_override
            }
        );
        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
            &mut out,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        ab_counts.push(out.primitives.len());
    }
    assert!(ab_counts.windows(2).all(|w| w[0] == w[1]));

    // 6. ToolbarItem：支持 .with_icon_motion(...)，槽位 M3。
    let tb_desc = ToolbarDesc::new(
        Rect::new(0.0, 0.0, 320.0, 40.0),
        vec![
            ToolbarItem::button(1, "Refresh")
                .with_icon(FluentIcon::Refresh)
                .with_icon_motion(custom_override),
        ],
    );
    let tb_layout = tb_desc.layout();
    let tb_rect = tb_layout.rects[0].expect("toolbar item rect");
    let tb_state = ToolbarState::new();
    let tb_tokens = ToolbarTokens::standard();
    let mut ti_counts = Vec::new();
    for &st in &all_states {
        let mut out = emit_toolbar_item(&tb_desc, &tb_state, 0, tb_rect, st, &[], tb_tokens);
        assert_eq!(out.icons.len(), 1);
        let binding = out.icons[0]
            .motion_slot
            .expect("ToolbarItem must carry motion binding");
        assert_eq!(
            binding.slot.max_tier(),
            if st.disabled {
                IconMotionTier::M0
            } else {
                IconMotionTier::M3
            }
        );
        assert_eq!(
            binding.override_mode,
            if st.disabled {
                IconMotionOverride::Disabled
            } else {
                custom_override
            }
        );
        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
            &mut out,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        ti_counts.push(out.primitives.len());
    }
    assert!(ti_counts.windows(2).all(|w| w[0] == w[1]));

    // 7. NavigationViewItem：支持 .with_icon_motion(...) 并向导航项图标透传。
    let nav_desc = NavigationViewDesc::new(
        Rect::new(0.0, 0.0, 260.0, 320.0),
        vec![NavigationViewMenuItem::Item(
            NavigationViewItem::new(1, "Home")
                .with_icon(FluentIcon::Home)
                .with_icon_motion(custom_override),
        )],
    )
    .pane_display_mode(NavigationViewPaneDisplayMode::Left);
    let mut tctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    let nav_state = NavigationViewState::default();
    let nav_out = emit_navigation_view(
        107,
        &nav_desc,
        ControlState::default(),
        &nav_state,
        &mut tctx,
    );
    let nav_home = nav_out
        .output
        .icons
        .iter()
        .find(|ic| {
            ic.motion_slot
                .is_some_and(|b| b.override_mode == custom_override)
        })
        .expect("NavigationViewItem must propagate icon_motion override");
    assert_eq!(
        nav_home.motion_slot.unwrap().slot.max_tier(),
        IconMotionTier::M3
    );
}
