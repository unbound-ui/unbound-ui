# WinUI 3 控件对齐、缺失与自有独有控件全量清单

> 本文档由 `just gen-inventory` 基于 `crates/unbound-widgets` 编译期元数据（`WidgetCatalogId` 与 `ControlRoadmap`）自动生成，请勿手工编辑。一致性由 `just gate-check` 自动校验。

所有命名均以官方/原项目规范名为主键，按四正交维度管理：**`ControlClass`（工程对齐层级） × `ControlOrigin`（具体出处项目） × `ControlStatus`（实现状态） × `ParityCoverage`（真机像素对照边界）**。

## 一、总览统计

| 维度 | `ControlClass` | 数量 | 说明 |
| --- | --- | --- | --- |
| **已实现 · WinUI 3 官方基准对齐控件** | `Baseline` | **110** | 已实现真实发射器并纳入 `WidgetCatalogId`，直接参与 1:1 像素差分（含 1 项内部原语） |
| **已实现 · 社区生态扩展控件** | `Community` | **72** | 对应 Windows Community Toolkit 与主流开源社区库扩展组件（含 `SettingsCard` / `SettingsExpander`） |
| **已实现 · Unbound 自有独有控件** | `Exclusive` | **54** | WinUI 3 无对应物，面向节点图、时间轴、代码/终端与数据工作台的自有组件 |
| **已实现小计（`WidgetCatalogId`）** | — | **236** | 全部受 `Stable Shape` 探针与 100% 展台发射器覆盖率门禁约束 |
| **未实现 · 生态规划路线图（`ControlRoadmap`）** | `Baseline` / `Community` | **0** | T1: 0 / T2: 0 / T3: 0，在 `apps/showcase` 以虚线占位呈现 |
| **生态总计** | — | **236** | 已实现 (236) + 规划中 (0) |

## 二、按真机对照覆盖边界（`ParityCoverage`）汇总

| `ParityCoverage` | 显示标签 | Baseline | Community | Exclusive | 合计 | 真机对照资格 | 说明 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `ReferenceBacked` | Reference-Backed | 98 | 41 | 0 | **139** | 纳入 1:1 真机差分 | 具备真实 WinUI 3 / 社区 8.x NuGet 真机参考宿主配方 |
| `NoUpstreamWinUi3Package` | No Upstream WinUI 3 Package | 5 | 25 | 0 | **30** | 不纳入 1:1 差分 | 停留在 UWP 7.x 或无原生 WinUI 3 对应包，严禁手写假人凑对照 |
| `InternalPrimitive` | Internal Primitive | 2 | 3 | 0 | **5** | 不纳入 1:1 差分 | 行级或内部合成原语，由上层完整控件承担真机对照 |
| `HostOrHardwareDependent` | Host or Hardware Dependent | 5 | 3 | 0 | **8** | 不纳入 1:1 差分 | 依赖外部进程、硬件流或顶层 OS 窗口宿主，无法静态离屏截图，走契约与结构单测 |
| `ExclusiveNative` | Exclusive Native | 0 | 0 | 54 | **54** | 不纳入 1:1 差分 | Unbound 自有独有控件，WinUI 3 无对应物，走 Fluent 规律巡检 |

## 三、按具体出处项目（`ControlOrigin`）汇总

| `ControlOrigin` | 显示名称 | `ControlClass` | 已实现 | 规划中 | 合计 | 参考来源 |
| --- | --- | --- | --- | --- | --- | --- |
| `WinUi3Official` | Microsoft WinUI 3 | `Baseline` | 110 | 0 | 110 | [Link](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/) |
| `WindowsCommunityToolkit` | Windows Community Toolkit | `Community` | 60 | 0 | 60 | [Link](https://github.com/CommunityToolkit/Windows) |
| `DevWinUI` | DevWinUI | `Community` | 7 | 0 | 7 | [Link](https://github.com/ghost1372/DevWinUI) |
| `WinUITableView` | WinUI.TableView | `Community` | 1 | 0 | 1 | [Link](https://github.com/w-ahmad/WinUI.TableView) |
| `WinUIEx` | WinUIEx | `Community` | 2 | 0 | 2 | [Link](https://github.com/dotMorten/Winuiex) |
| `LiveCharts2` | LiveCharts2 | `Community` | 1 | 0 | 1 | [Link](https://livecharts.dev/docs/winui/2.0.0-rc1/Overview.Installation) |
| `PowerToys` | PowerToys | `Community` | 1 | 0 | 1 | [Link](https://github.com/microsoft/PowerToys) |
| `UnboundNative` | Unbound Native | `Exclusive` | 54 | 0 | 54 | [Link](https://github.com/unbound-ui/unbound-ui) |

## 四、按功能分类（`ControlCategory`）汇总

| `ControlCategory` | 英文标签 | 已实现 | 规划中 | 合计 |
| --- | --- | --- | --- | --- |
| `BasicInput` | Basic Input | 28 | 0 | 28 |
| `TextAndForm` | Text & Form | 25 | 0 | 25 |
| `DateAndTime` | Date & Time | 6 | 0 | 6 |
| `CollectionsAndData` | Collections & Data | 28 | 0 | 28 |
| `LayoutAndContainers` | Layout & Containers | 43 | 0 | 43 |
| `Navigation` | Navigation | 12 | 0 | 12 |
| `MenusAndToolbars` | Menus & Toolbars | 16 | 0 | 16 |
| `DialogsAndOverlays` | Dialogs & Overlays | 17 | 0 | 17 |
| `StatusMediaAndScrolling` | Status, Media & Scrolling | 40 | 0 | 40 |
| `CanvasGraphAndDevTools` | Canvas, Graph & DevTools | 21 | 0 | 21 |

## 五、已实现控件清单（`WidgetCatalogId` · 共 236 项）

### 5.1 WinUI 3 官方基准对齐控件（Baseline）（110 项）

| `WidgetCatalogId` | 规范名 | `ControlCategory` | `ControlOrigin` | `ParityCoverage` | 源码模块 |
| --- | --- | --- | --- | --- | --- |
| `ExpanderGroup` | Expander | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `accordion.rs` |
| `InfoBar` | InfoBar | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `alert.rs` |
| `AlertDialog` | ContentDialog | `Dialogs & Overlays` | `Microsoft WinUI 3` | `ReferenceBacked` | `alert_dialog.rs` |
| `AutoSuggestBox` | AutoSuggestBox | `Text & Form` | `Microsoft WinUI 3` | `ReferenceBacked` | `autocomplete.rs` |
| `PersonPicture` | PersonPicture | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `avatar.rs` |
| `InfoBadge` | InfoBadge | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `badge.rs` |
| `BreadcrumbBar` | BreadcrumbBar | `Navigation` | `Microsoft WinUI 3` | `ReferenceBacked` | `breadcrumb.rs` |
| `Button` | Button | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `button.rs` |
| `CalendarDatePicker` | CalendarDatePicker | `Date & Time` | `Microsoft WinUI 3` | `ReferenceBacked` | `calendar_date_picker.rs` |
| `FlipView` | FlipView | `Collections & Data` | `Microsoft WinUI 3` | `ReferenceBacked` | `carousel.rs` |
| `CheckBox` | CheckBox | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `checkbox.rs` |
| `Expander` | Expander | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `collapsible.rs` |
| `ColorPicker` | ColorPicker | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `color_picker.rs` |
| `ComboBoxEditable` | ComboBox | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `combobox.rs` |
| `Containers` | Border | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `containers.rs` |
| `ContextMenu` | MenuFlyout | `Menus & Toolbars` | `Microsoft WinUI 3` | `ReferenceBacked` | `context_menu.rs` |
| `CalendarView` | CalendarView | `Date & Time` | `Microsoft WinUI 3` | `ReferenceBacked` | `date_picker.rs` |
| `DatePicker` | DatePicker | `Date & Time` | `Microsoft WinUI 3` | `ReferenceBacked` | `date_picker_wheel.rs` |
| `SplitView` | SplitView | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `drawer.rs` |
| `DropDownButton` | DropDownButton | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `drop_down_button.rs` |
| `HoverCard` | Flyout | `Dialogs & Overlays` | `Microsoft WinUI 3` | `ReferenceBacked` | `hover_card.rs` |
| `HyperlinkButton` | HyperlinkButton | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `hyperlink_button.rs` |
| `FontIcon` | FontIcon | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `font_icon.rs` |
| `Image` | Image | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `image.rs` |
| `LoadingOverlay` | ProgressRing | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `spinner.rs` |
| `MenuFlyout` | MenuFlyout | `Menus & Toolbars` | `Microsoft WinUI 3` | `ReferenceBacked` | `menu.rs` |
| `MenuBar` | MenuBar | `Menus & Toolbars` | `Microsoft WinUI 3` | `ReferenceBacked` | `menubar.rs` |
| `ContentDialog` | ContentDialog | `Dialogs & Overlays` | `Microsoft WinUI 3` | `ReferenceBacked` | `modal.rs` |
| `NumberBox` | NumberBox | `Text & Form` | `Microsoft WinUI 3` | `ReferenceBacked` | `number_input.rs` |
| `PipsPager` | PipsPager | `Navigation` | `Microsoft WinUI 3` | `ReferenceBacked` | `pagination.rs` |
| `PasswordBox` | PasswordBox | `Text & Form` | `Microsoft WinUI 3` | `ReferenceBacked` | `password_box.rs` |
| `Pivot` | Pivot | `Navigation` | `Microsoft WinUI 3` | `ReferenceBacked` | `pivot.rs` |
| `Flyout` | Flyout | `Dialogs & Overlays` | `Microsoft WinUI 3` | `ReferenceBacked` | `popover.rs` |
| `ProgressBar` | ProgressBar | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `progress.rs` |
| `RadioButton` | RadioButton | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `radio.rs` |
| `RatingControl` | RatingControl | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `rating.rs` |
| `RepeatButton` | RepeatButton | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `repeat_button.rs` |
| `RichTextBlock` | RichTextBlock | `Text & Form` | `Microsoft WinUI 3` | `ReferenceBacked` | `rich_text.rs` |
| `RichTextLine` | RichTextLine | `Text & Form` | `Microsoft WinUI 3` | `InternalPrimitive` | `rich_text_line.rs` |
| `ScrollView` | ScrollView | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `scroll.rs` |
| `SelectorBar` | SelectorBar | `Navigation` | `Microsoft WinUI 3` | `ReferenceBacked` | `segmented.rs` |
| `ComboBox` | ComboBox | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `select.rs` |
| `NavigationView` | NavigationView | `Navigation` | `Microsoft WinUI 3` | `ReferenceBacked` | `navigation_view.rs` |
| `Slider` | Slider | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `slider.rs` |
| `ProgressRing` | ProgressRing | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `spinner.rs` |
| `SplitButton` | SplitButton | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `split_button.rs` |
| `StackPanel` | StackPanel | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `containers.rs` |
| `ToggleSwitch` | ToggleSwitch | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `switch.rs` |
| `TabView` | TabView | `Navigation` | `Microsoft WinUI 3` | `ReferenceBacked` | `tabs.rs` |
| `TextBoxMultiline` | TextBox | `Text & Form` | `Microsoft WinUI 3` | `ReferenceBacked` | `text_area.rs` |
| `TextBox` | TextBox | `Text & Form` | `Microsoft WinUI 3` | `ReferenceBacked` | `text_input.rs` |
| `TimePicker` | TimePicker | `Date & Time` | `Microsoft WinUI 3` | `ReferenceBacked` | `time_picker.rs` |
| `Toast` | TeachingTip | `Dialogs & Overlays` | `Microsoft WinUI 3` | `ReferenceBacked` | `toast.rs` |
| `ToggleButton` | ToggleButton | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `toggle_button.rs` |
| `ToggleSplitButton` | ToggleSplitButton | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `toggle_split_button.rs` |
| `CommandBar` | CommandBar | `Menus & Toolbars` | `Microsoft WinUI 3` | `ReferenceBacked` | `toolbar.rs` |
| `ToolTip` | ToolTip | `Dialogs & Overlays` | `Microsoft WinUI 3` | `ReferenceBacked` | `tooltip.rs` |
| `TreeView` | TreeView | `Collections & Data` | `Microsoft WinUI 3` | `ReferenceBacked` | `tree_view.rs` |
| `ListView` | ListView | `Collections & Data` | `Microsoft WinUI 3` | `ReferenceBacked` | `virtual_views.rs` |
| `AnnotatedScrollBar` | AnnotatedScrollBar | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `annotated_scroll_bar.rs` |
| `AppBarButton` | AppBarButton | `Menus & Toolbars` | `Microsoft WinUI 3` | `ReferenceBacked` | `app_bar.rs` |
| `AppBarSeparator` | AppBarSeparator | `Menus & Toolbars` | `Microsoft WinUI 3` | `ReferenceBacked` | `app_bar.rs` |
| `AppBarToggleButton` | AppBarToggleButton | `Menus & Toolbars` | `Microsoft WinUI 3` | `ReferenceBacked` | `app_bar.rs` |
| `CommandBarFlyout` | CommandBarFlyout | `Menus & Toolbars` | `Microsoft WinUI 3` | `ReferenceBacked` | `command_bar_flyout.rs` |
| `GridView` | GridView | `Collections & Data` | `Microsoft WinUI 3` | `ReferenceBacked` | `grid_view.rs` |
| `ItemsView` | ItemsView | `Collections & Data` | `Microsoft WinUI 3` | `ReferenceBacked` | `items_view.rs` |
| `ListBox` | ListBox | `Collections & Data` | `Microsoft WinUI 3` | `ReferenceBacked` | `list_box.rs` |
| `RefreshContainer` | RefreshContainer | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `refresh_container.rs` |
| `RichEditBox` | RichEditBox | `Text & Form` | `Microsoft WinUI 3` | `ReferenceBacked` | `rich_edit_box.rs` |
| `SwipeControl` | SwipeControl | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `swipe_control.rs` |
| `TeachingTip` | TeachingTip | `Dialogs & Overlays` | `Microsoft WinUI 3` | `ReferenceBacked` | `teaching_tip.rs` |
| `Grid` | Grid | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `grid_panel.rs` |
| `Canvas` | Canvas | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `canvas_panel.rs` |
| `RelativePanel` | RelativePanel | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `relative_panel.rs` |
| `VariableSizedWrapGrid` | VariableSizedWrapGrid | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `variable_sized_wrap_grid.rs` |
| `Viewbox` | Viewbox | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `viewbox.rs` |
| `ContentPresenter` | ContentPresenter | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `content_presenter.rs` |
| `TwoPaneView` | TwoPaneView | `Layout & Containers` | `Microsoft WinUI 3` | `ReferenceBacked` | `two_pane_view.rs` |
| `TextBlock` | TextBlock | `Text & Form` | `Microsoft WinUI 3` | `ReferenceBacked` | `text_block.rs` |
| `RichTextBlockOverflow` | RichTextBlockOverflow | `Text & Form` | `Microsoft WinUI 3` | `ReferenceBacked` | `rich_text_block_overflow.rs` |
| `RadioButtons` | RadioButtons | `Basic Input` | `Microsoft WinUI 3` | `ReferenceBacked` | `radio_buttons.rs` |
| `AppBarElementContainer` | AppBarElementContainer | `Menus & Toolbars` | `Microsoft WinUI 3` | `ReferenceBacked` | `app_bar_element_container.rs` |
| `SymbolIcon` | SymbolIcon | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `symbol_icon.rs` |
| `BitmapIcon` | BitmapIcon | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `bitmap_icon.rs` |
| `PathIcon` | PathIcon | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `path_icon.rs` |
| `ImageIcon` | ImageIcon | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `image_icon.rs` |
| `SplitMenuFlyoutItem` | SplitMenuFlyoutItem | `Menus & Toolbars` | `Microsoft WinUI 3` | `NoUpstreamWinUi3Package` | `split_menu_flyout_item.rs` |
| `ItemsControl` | ItemsControl | `Collections & Data` | `Microsoft WinUI 3` | `ReferenceBacked` | `items_control.rs` |
| `ItemsRepeater` | ItemsRepeater | `Collections & Data` | `Microsoft WinUI 3` | `ReferenceBacked` | `items_repeater.rs` |
| `SemanticZoom` | SemanticZoom | `Collections & Data` | `Microsoft WinUI 3` | `ReferenceBacked` | `semantic_zoom.rs` |
| `ScrollViewer` | ScrollViewer | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `scroll_viewer.rs` |
| `ScrollPresenter` | ScrollPresenter | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `scroll_presenter.rs` |
| `Frame` | Frame | `Navigation` | `Microsoft WinUI 3` | `ReferenceBacked` | `frame.rs` |
| `Popup` | Popup | `Dialogs & Overlays` | `Microsoft WinUI 3` | `ReferenceBacked` | `popup.rs` |
| `TitleBar` | TitleBar | `Navigation` | `Microsoft WinUI 3` | `ReferenceBacked` | `title_bar_widget.rs` |
| `MediaTransportControls` | MediaTransportControls | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `media_transport_controls.rs` |
| `MediaPlayerElement` | MediaPlayerElement | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `media_player_element.rs` |
| `AnimatedIcon` | AnimatedIcon | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `animated_icon.rs` |
| `AnimatedVisualPlayer` | AnimatedVisualPlayer | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `animated_visual_player.rs` |
| `ParallaxView` | ParallaxView | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `ReferenceBacked` | `parallax_view.rs` |
| `WebView2` | WebView2 | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `HostOrHardwareDependent` | `web_view_2.rs` |
| `CaptureElement` | CaptureElement | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `HostOrHardwareDependent` | `capture_element.rs` |
| `SwapChainPanel` | SwapChainPanel | `Canvas, Graph & DevTools` | `Microsoft WinUI 3` | `HostOrHardwareDependent` | `swap_chain_panel.rs` |
| `AppWindow` | AppWindow | `Layout & Containers` | `Microsoft WinUI 3` | `HostOrHardwareDependent` | `app_window.rs` |
| `MapControl` | MapControl | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `HostOrHardwareDependent` | `map_control.rs` |
| `LottieVisualSource` | LottieVisualSource | `Status, Media & Scrolling` | `Microsoft WinUI 3` | `InternalPrimitive` | `lottie_visual_source.rs` |
| `InkCanvas` | InkCanvas | `Canvas, Graph & DevTools` | `Microsoft WinUI 3` | `NoUpstreamWinUi3Package` | `ink_canvas.rs` |
| `InkPresenter` | InkPresenter | `Canvas, Graph & DevTools` | `Microsoft WinUI 3` | `NoUpstreamWinUi3Package` | `ink_presenter.rs` |
| `TableViewWasdk` | TableView (WASDK Experimental) | `Collections & Data` | `Microsoft WinUI 3` | `NoUpstreamWinUi3Package` | `table_view_wasdk.rs` |
| `ChartWasdk` | Chart (WASDK Experimental) | `Collections & Data` | `Microsoft WinUI 3` | `NoUpstreamWinUi3Package` | `chart_wasdk.rs` |

### 5.2 社区生态扩展控件（Community）（72 项）

| `WidgetCatalogId` | 规范名 | `ControlCategory` | `ControlOrigin` | `ParityCoverage` | 源码模块 |
| --- | --- | --- | --- | --- | --- |
| `ColorSwatch` | ColorPalette | `Basic Input` | `Windows Community Toolkit` | `ReferenceBacked` | `color_swatch.rs` |
| `DataGrid` | DataGrid | `Collections & Data` | `Windows Community Toolkit` | `ReferenceBacked` | `data_grid.rs` |
| `Descriptions` | SettingsExpander | `Text & Form` | `Windows Community Toolkit` | `ReferenceBacked` | `descriptions.rs` |
| `Form` | SettingsCard | `Text & Form` | `Windows Community Toolkit` | `ReferenceBacked` | `form.rs` |
| `GenericDataTable` | DataGrid | `Collections & Data` | `Windows Community Toolkit` | `ReferenceBacked` | `generic_data_table.rs` |
| `Masonry` | StaggeredPanel | `Collections & Data` | `Windows Community Toolkit` | `ReferenceBacked` | `masonry.rs` |
| `MultiSplit` | GridSplitter | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `multi_split.rs` |
| `SchemaForm` | SettingsCard | `Text & Form` | `Windows Community Toolkit` | `ReferenceBacked` | `schema_form.rs` |
| `Skeleton` | Shimmer | `Status, Media & Scrolling` | `Windows Community Toolkit` | `ReferenceBacked` | `skeleton.rs` |
| `SplitPane` | GridSplitter | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `split_pane.rs` |
| `Table` | TableView | `Collections & Data` | `Windows Community Toolkit` | `ReferenceBacked` | `table.rs` |
| `TagInput` | TokenizingTextBox | `Text & Form` | `Windows Community Toolkit` | `ReferenceBacked` | `tag_input.rs` |
| `VirtualMasonry` | StaggeredPanel | `Collections & Data` | `Windows Community Toolkit` | `ReferenceBacked` | `virtual_masonry.rs` |
| `Wrap` | WrapPanel | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `containers.rs` |
| `BladeView` | BladeView | `Layout & Containers` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `blade_view.rs` |
| `HeaderedContentControl` | HeaderedContentControl | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `headered_content.rs` |
| `ImageCropper` | ImageCropper | `Status, Media & Scrolling` | `Windows Community Toolkit` | `ReferenceBacked` | `image_cropper.rs` |
| `OrbitView` | OrbitView | `Collections & Data` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `orbit_view.rs` |
| `RadialGauge` | RadialGauge | `Status, Media & Scrolling` | `Windows Community Toolkit` | `ReferenceBacked` | `radial_gauge.rs` |
| `RangeSelector` | RangeSelector | `Basic Input` | `Windows Community Toolkit` | `ReferenceBacked` | `range_selector.rs` |
| `SettingsCard` | SettingsCard | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `settings_card.rs` |
| `SettingsExpander` | SettingsExpander | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `settings_expander.rs` |
| `MarkdownTextBlock` | MarkdownTextBlock | `Text & Form` | `Windows Community Toolkit` | `ReferenceBacked` | `markdown_text_block.rs` |
| `UniformGrid` | UniformGrid | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `uniform_grid.rs` |
| `ConstrainedBox` | ConstrainedBox | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `constrained_box.rs` |
| `DockPanel` | DockPanel | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `dock_panel.rs` |
| `SwitchPresenter` | SwitchPresenter | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `switch_presenter.rs` |
| `HeaderedItemsControl` | HeaderedItemsControl | `Collections & Data` | `Windows Community Toolkit` | `ReferenceBacked` | `headered_items_control.rs` |
| `HeaderedTreeView` | HeaderedTreeView | `Collections & Data` | `Windows Community Toolkit` | `ReferenceBacked` | `headered_tree_view.rs` |
| `PropertySizer` | PropertySizer | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `property_sizer.rs` |
| `ContentSizer` | ContentSizer | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `content_sizer.rs` |
| `ColorPickerButton` | ColorPickerButton | `Basic Input` | `Windows Community Toolkit` | `ReferenceBacked` | `color_picker_button.rs` |
| `WrapLayout` | WrapLayout | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `wrap_layout.rs` |
| `StaggeredLayout` | StaggeredLayout | `Collections & Data` | `Windows Community Toolkit` | `ReferenceBacked` | `staggered_layout.rs` |
| `Segmented` | Segmented | `Basic Input` | `Windows Community Toolkit` | `ReferenceBacked` | `segmented.rs` |
| `LayoutTransformControl` | LayoutTransformControl | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `layout_transform_control.rs` |
| `MetadataControl` | MetadataControl | `Canvas, Graph & DevTools` | `Windows Community Toolkit` | `ReferenceBacked` | `metadata_control.rs` |
| `TabbedCommandBar` | TabbedCommandBar | `Menus & Toolbars` | `Windows Community Toolkit` | `ReferenceBacked` | `tabbed_command_bar.rs` |
| `RichSuggestBox` | RichSuggestBox | `Text & Form` | `Windows Community Toolkit` | `ReferenceBacked` | `rich_suggest_box.rs` |
| `DataTablePanel` | DataTable | `Collections & Data` | `Windows Community Toolkit` | `ReferenceBacked` | `data_table_panel.rs` |
| `CanvasLayout` | CanvasLayout | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `canvas_layout.rs` |
| `StackedNotificationsBehavior` | StackedNotificationsBehavior | `Dialogs & Overlays` | `Windows Community Toolkit` | `ReferenceBacked` | `stacked_notifications_behavior.rs` |
| `AttachedShadow` | Shadow | `Layout & Containers` | `Windows Community Toolkit` | `ReferenceBacked` | `attached_shadow.rs` |
| `PipelineVisual` | PipelineVisual | `Canvas, Graph & DevTools` | `Windows Community Toolkit` | `InternalPrimitive` | `pipeline_visual.rs` |
| `RadialGradientBrush` | RadialGradientBrush | `Status, Media & Scrolling` | `Windows Community Toolkit` | `InternalPrimitive` | `radial_gradient_brush.rs` |
| `TransitionHelper` | TransitionHelper | `Dialogs & Overlays` | `Windows Community Toolkit` | `InternalPrimitive` | `transition_helper.rs` |
| `CameraPreview` | CameraPreview | `Status, Media & Scrolling` | `Windows Community Toolkit` | `HostOrHardwareDependent` | `camera_preview.rs` |
| `RivePlayer` | RivePlayer | `Status, Media & Scrolling` | `Windows Community Toolkit` | `HostOrHardwareDependent` | `rive_player.rs` |
| `Eyedropper` | Eyedropper | `Basic Input` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `eyedropper.rs` |
| `MarqueeText` | MarqueeText | `Status, Media & Scrolling` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `marquee_text.rs` |
| `AdaptiveGridView` | AdaptiveGridView | `Collections & Data` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `adaptive_grid_view.rs` |
| `DropShadowPanel` | DropShadowPanel | `Layout & Containers` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `drop_shadow_panel.rs` |
| `HeaderedTextBlock` | HeaderedTextBlock | `Text & Form` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `headered_text_block.rs` |
| `OpacityMaskView` | OpacityMaskView | `Layout & Containers` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `opacity_mask_view.rs` |
| `DockLayout` | DockLayout | `Layout & Containers` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `dock_layout.rs` |
| `UniformGridLayout` | UniformGridLayout | `Layout & Containers` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `uniform_grid_layout.rs` |
| `CanvasView` | CanvasView | `Layout & Containers` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `canvas_view.rs` |
| `TokenView` | TokenView | `Basic Input` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `token_view.rs` |
| `ImageEx` | ImageEx | `Status, Media & Scrolling` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `image_ex.rs` |
| `TileControl` | TileControl | `Status, Media & Scrolling` | `Windows Community Toolkit` | `NoUpstreamWinUi3Package` | `tile_control.rs` |
| `Growl` | Growl | `Dialogs & Overlays` | `DevWinUI` | `NoUpstreamWinUi3Package` | `growl.rs` |
| `Shield` | Shield | `Status, Media & Scrolling` | `DevWinUI` | `NoUpstreamWinUi3Package` | `shield.rs` |
| `StepBarWizard` | StepBar / MorphingWizard | `Navigation` | `DevWinUI` | `NoUpstreamWinUi3Package` | `step_bar_wizard.rs` |
| `CheckBoxWithDescription` | CheckBoxWithDescription | `Basic Input` | `DevWinUI` | `NoUpstreamWinUi3Package` | `checkbox_with_description.rs` |
| `FlipSide` | FlipSide | `Layout & Containers` | `DevWinUI` | `NoUpstreamWinUi3Package` | `flip_side.rs` |
| `AnalogClock` | AnalogClock | `Date & Time` | `DevWinUI` | `NoUpstreamWinUi3Package` | `analog_clock.rs` |
| `Magnifier` | Magnifier | `Canvas, Graph & DevTools` | `DevWinUI` | `NoUpstreamWinUi3Package` | `magnifier.rs` |
| `ExcelColumnFilterTable` | ExcelColumnFilterTable | `Collections & Data` | `WinUI.TableView` | `NoUpstreamWinUi3Package` | `excel_column_filter_table.rs` |
| `SplashScreen` | SplashScreen | `Dialogs & Overlays` | `WinUIEx` | `HostOrHardwareDependent` | `splash_screen.rs` |
| `ExpressionNumberBox` | ExpressionNumberBox | `Text & Form` | `WinUIEx` | `NoUpstreamWinUi3Package` | `expression_number_box.rs` |
| `LiveChartsSuite` | Cartesian / Polar / Pie Chart Suite | `Collections & Data` | `LiveCharts2` | `NoUpstreamWinUi3Package` | `livecharts_suite.rs` |
| `ShortcutKeyVisual` | ShortcutControl / KeyVisual | `Basic Input` | `PowerToys` | `NoUpstreamWinUi3Package` | `shortcut_key_visual.rs` |

### 5.3 Unbound 自有独有控件（Exclusive）（54 项）

| `WidgetCatalogId` | 规范名 | `ControlCategory` | `ControlOrigin` | `ParityCoverage` | 源码模块 |
| --- | --- | --- | --- | --- | --- |
| `AddressBar` | AddressBar | `Navigation` | `Unbound Native` | `ExclusiveNative` | `address_bar.rs` |
| `AspectRatioBox` | AspectRatioBox | `Layout & Containers` | `Unbound Native` | `ExclusiveNative` | `masonry.rs` |
| `AvatarGroup` | AvatarGroup | `Status, Media & Scrolling` | `Unbound Native` | `ExclusiveNative` | `avatar.rs` |
| `Banner` | Banner | `Status, Media & Scrolling` | `Unbound Native` | `ExclusiveNative` | `banner.rs` |
| `Callout` | Callout | `Dialogs & Overlays` | `Unbound Native` | `ExclusiveNative` | `callout.rs` |
| `CanvasToolbar` | CanvasToolbar | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `canvas_toolbar.rs` |
| `Cascader` | Cascader | `Text & Form` | `Unbound Native` | `ExclusiveNative` | `cascader.rs` |
| `Chart` | Chart | `Collections & Data` | `Unbound Native` | `ExclusiveNative` | `chart.rs` |
| `Chip` | Chip | `Basic Input` | `Unbound Native` | `ExclusiveNative` | `badge.rs` |
| `CodeBlock` | CodeBlock | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `code_block.rs` |
| `CodeEditor` | CodeEditor | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `code_editor.rs` |
| `CommandPalette` | CommandPalette | `Menus & Toolbars` | `Unbound Native` | `ExclusiveNative` | `command_palette.rs` |
| `CurveEditor` | CurveEditor | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `curve_editor.rs` |
| `DateRangePicker` | DateRangePicker | `Date & Time` | `Unbound Native` | `ExclusiveNative` | `date_range_picker.rs` |
| `Divider` | Divider | `Layout & Containers` | `Unbound Native` | `ExclusiveNative` | `divider.rs` |
| `Dock` | Dock | `Layout & Containers` | `Unbound Native` | `ExclusiveNative` | `dock.rs` |
| `EmptyState` | EmptyState | `Layout & Containers` | `Unbound Native` | `ExclusiveNative` | `hover_card.rs` |
| `FileDrop` | FileDrop | `Text & Form` | `Unbound Native` | `ExclusiveNative` | `file_drop.rs` |
| `Gizmo` | Gizmo | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `gizmo.rs` |
| `GradientEditor` | GradientEditor | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `curve_editor.rs` |
| `HotkeyInput` | HotkeyInput | `Text & Form` | `Unbound Native` | `ExclusiveNative` | `hotkey_input.rs` |
| `Minimap` | Minimap | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `minimap.rs` |
| `NinePatch` | NinePatch | `Layout & Containers` | `Unbound Native` | `ExclusiveNative` | `image.rs` |
| `NodeGraph` | NodeGraph | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `node_graph.rs` |
| `NotificationCenter` | NotificationCenter | `Dialogs & Overlays` | `Unbound Native` | `ExclusiveNative` | `notification_center.rs` |
| `Overlay` | Overlay | `Dialogs & Overlays` | `Unbound Native` | `ExclusiveNative` | `overlay.rs` |
| `PinInput` | PinInput | `Text & Form` | `Unbound Native` | `ExclusiveNative` | `pin_input.rs` |
| `PipelineView` | PipelineView | `Collections & Data` | `Unbound Native` | `ExclusiveNative` | `pipeline_view.rs` |
| `Popconfirm` | Popconfirm | `Dialogs & Overlays` | `Unbound Native` | `ExclusiveNative` | `popconfirm.rs` |
| `PropertyGrid` | PropertyGrid | `Text & Form` | `Unbound Native` | `ExclusiveNative` | `property_grid.rs` |
| `QueryBuilder` | QueryBuilder | `Text & Form` | `Unbound Native` | `ExclusiveNative` | `query_builder.rs` |
| `Ruler` | Ruler | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `ruler.rs` |
| `ShortcutBar` | ShortcutBar | `Menus & Toolbars` | `Unbound Native` | `ExclusiveNative` | `shortcut_bar.rs` |
| `ShortcutManager` | ShortcutManager | `Menus & Toolbars` | `Unbound Native` | `ExclusiveNative` | `shortcut_manager.rs` |
| `StatusBar` | StatusBar | `Menus & Toolbars` | `Unbound Native` | `ExclusiveNative` | `toolbar.rs` |
| `Stepper` | Stepper | `Basic Input` | `Unbound Native` | `ExclusiveNative` | `stepper.rs` |
| `PerformanceMonitor` | PerformanceMonitor | `Status, Media & Scrolling` | `Unbound Native` | `ExclusiveNative` | `performance_monitor.rs` |
| `TaskHud` | TaskHud | `Status, Media & Scrolling` | `Unbound Native` | `ExclusiveNative` | `task_hud.rs` |
| `TerminalView` | TerminalView | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `terminal_view.rs` |
| `Timeline` | Timeline | `Collections & Data` | `Unbound Native` | `ExclusiveNative` | `timeline.rs` |
| `TimelineTrack` | TimelineTrack | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `timeline_track.rs` |
| `Tour` | Tour | `Dialogs & Overlays` | `Unbound Native` | `ExclusiveNative` | `tour.rs` |
| `Transfer` | Transfer | `Text & Form` | `Unbound Native` | `ExclusiveNative` | `transfer.rs` |
| `TreeTable` | TreeTable | `Collections & Data` | `Unbound Native` | `ExclusiveNative` | `tree_table.rs` |
| `Watermark` | Watermark | `Layout & Containers` | `Unbound Native` | `ExclusiveNative` | `watermark.rs` |
| `HexView` | HexView | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `hex_view.rs` |
| `PixelInspector` | PixelInspector | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `pixel_inspector.rs` |
| `Viewport2D` | Viewport2D | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `viewport_2d.rs` |
| `CustomViewport` | CustomViewport | `Canvas, Graph & DevTools` | `Unbound Native` | `ExclusiveNative` | `custom_viewport.rs` |
| `ShortcutHint` | ShortcutHint | `Menus & Toolbars` | `Unbound Native` | `ExclusiveNative` | `shortcut_hint.rs` |
| `CornerPreview` | CornerPreview | `Layout & Containers` | `Unbound Native` | `ExclusiveNative` | `corner_preview.rs` |
| `CopyButton` | CopyButton | `Basic Input` | `Unbound Native` | `ExclusiveNative` | `copy_button.rs` |
| `WizardSteps` | WizardSteps | `Navigation` | `Unbound Native` | `ExclusiveNative` | `wizard_steps.rs` |
| `TransferStage` | TransferStage | `Navigation` | `Unbound Native` | `ExclusiveNative` | `transfer_stage.rs` |

## 六、未实现生态扩充路线图（`ControlRoadmap` · 共 0 项）

### 6.1 T1 · Microsoft WinUI 3 官方未覆盖 / 扩展控件（0 项）

| ID | 规范名 | `ControlOrigin` | `ControlCategory` | 梯队 | 目标定位 |
| --- | --- | --- | --- | --- | --- |

### 6.2 T2 · Windows Community Toolkit 8.x & Labs（0 项）

| ID | 规范名 | `ControlOrigin` | `ControlCategory` | 梯队 | 目标定位 |
| --- | --- | --- | --- | --- | --- |

### 6.3 T3 · 主流开源社区项目标杆控件（0 项）

| ID | 规范名 | `ControlOrigin` | `ControlCategory` | 梯队 | 目标定位 |
| --- | --- | --- | --- | --- | --- |

