//! `layout_and_containers` 分类组件的真实交互示例、专属旋钮与 API 代码片段。
//! lang-allow: bilingual showcase labels and widget API snippets

use crate::demo_i18n::DemoLocaleExt as _;
use accesskit::Role;
use unbound_icons::FluentIcon;
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::accordion::{
    AccordionDesc, AccordionSection, AccordionState, AccordionTokens, emit_accordion_body,
    emit_accordion_header,
};
use unbound_widgets::app_window::{AppWindowDesc, emit_app_window_with_shaper};
use unbound_widgets::attached_shadow::{AttachedShadowDesc, emit_attached_shadow_with_shaper};
use unbound_widgets::blade_view::{BladeViewDesc, emit_blade_view};
use unbound_widgets::canvas_layout::{
    CanvasLayoutDesc, CanvasLayoutItem, emit_canvas_layout_with_shaper,
};
use unbound_widgets::canvas_panel::{CanvasChild, CanvasPanelDesc, emit_canvas_panel_with_shaper};
use unbound_widgets::canvas_view::{CanvasViewDesc, CanvasViewItem, emit_canvas_view_with_shaper};
use unbound_widgets::collapsible::{CollapsibleDesc, emit_collapsible};
use unbound_widgets::constrained_box::{ConstrainedBoxDesc, emit_constrained_box_with_shaper};
use unbound_widgets::containers::{
    CardDesc, CardTokens, StackDesc, WrapDesc, emit_border, emit_card, emit_stack,
};
use unbound_widgets::content_presenter::{
    ContentPresenterDesc, emit_content_presenter_with_shaper,
};
use unbound_widgets::content_sizer::{ContentSizerDesc, emit_content_sizer};
use unbound_widgets::divider::{DividerDesc, DividerTokens, emit_divider};
use unbound_widgets::dock::{
    DockNode, DockTab, DockTokens, DockTree, DockZone, emit_dock_pane, emit_dock_tab,
};
use unbound_widgets::dock_layout::{
    DockLayoutDesc, DockLayoutEdge, DockLayoutItem, emit_dock_layout_with_shaper,
};
use unbound_widgets::dock_panel::{
    DockPanelDesc, DockPanelEdge, DockPanelItem, emit_dock_panel_with_shaper,
};
use unbound_widgets::drawer::{DrawerDesc, DrawerSide, DrawerState, drawer_rect, emit_drawer};
use unbound_widgets::drop_shadow_panel::{DropShadowPanelDesc, emit_drop_shadow_panel_with_shaper};
use unbound_widgets::flip_side::{FlipSideDesc, emit_flip_side_with_shaper};
use unbound_widgets::grid_panel::{
    GridCell, GridPanelDesc, GridTrack, emit_grid_panel_with_shaper,
};
use unbound_widgets::headered_content::{HeaderedContentDesc, emit_headered_content};
use unbound_widgets::hover_card::{EmptyStateDesc, emit_empty_state};
use unbound_widgets::image::{NinePatchDesc, emit_nine_patch};
use unbound_widgets::layout_transform_control::{
    LayoutTransformControlDesc, emit_layout_transform_control_with_shaper,
};
use unbound_widgets::masonry::AspectRatioBoxDesc;
use unbound_widgets::multi_split::{MultiSplitDesc, MultiSplitState, emit_multi_split};
use unbound_widgets::opacity_mask_view::{OpacityMaskViewDesc, emit_opacity_mask_view_with_shaper};
use unbound_widgets::panel_stack::{
    DragHandleVisibility, PanelStackDensity, PanelStackHeaderWidget, PanelStackVariant,
    emit_panel_stack_header,
};
use unbound_widgets::primitive;
use unbound_widgets::property_sizer::{PropertySizerDesc, SizerOrientation, emit_property_sizer};
use unbound_widgets::relative_panel::{
    RelativeAnchor, RelativeChild, RelativePanelDesc, emit_relative_panel_with_shaper,
};
use unbound_widgets::scroll::ScrollAxis;
use unbound_widgets::settings_card::{
    SETTINGS_CARD_MIN_HEIGHT, SettingsCardDesc, shape_and_emit_settings_card,
};
use unbound_widgets::settings_expander::{
    SETTINGS_EXPANDER_ITEM_HEIGHT, SettingsExpanderDesc, SettingsExpanderItem,
    shape_and_emit_settings_expander,
};
use unbound_widgets::shell::WidgetIcon;
use unbound_widgets::split_pane::{
    SplitGripStyle, SplitPaneDesc, SplitPaneState, SplitPaneTokens, emit_split_pane,
    emit_split_pane_panes,
};
use unbound_widgets::switch_presenter::{
    SwitchCase, SwitchPresenterDesc, emit_switch_presenter_with_shaper,
};
use unbound_widgets::two_pane_view::{TwoPaneViewDesc, emit_two_pane_view_with_shaper};
use unbound_widgets::uniform_grid::{UniformGridDesc, emit_uniform_grid_with_shaper};
use unbound_widgets::uniform_grid_layout::{
    UniformGridLayoutDesc, emit_uniform_grid_layout_with_shaper,
};
use unbound_widgets::variable_sized_wrap_grid::{
    VariableSizedWrapGridDesc, WrapGridTile, emit_variable_sized_wrap_grid_with_shaper,
};
use unbound_widgets::viewbox::{ViewboxDesc, ViewboxStretch, emit_viewbox_with_shaper};
use unbound_widgets::watermark::{WatermarkDesc, emit_watermark};
use unbound_widgets::wrap_layout::{WrapLayoutDesc, emit_wrap_layout_with_shaper};
use unbound_widgets::{WidgetCatalogId, WidgetOutput};

use crate::canvas::{AlignX, AlignY};
use crate::pages::{DemoCtx, KnobSpec};
use crate::standalone_demo::StandaloneDemoKind;
use crate::state::COMPONENT_PART_LAUNCH_DEMO_BASE;
use crate::widgets::{self, ButtonVariant};

// ============================================================================
// 专属属性旋钮定义
// ============================================================================

const KNOBS_CONTAINERS: &[KnobSpec] = &[
    KnobSpec::segmented("Style", &["Elevated", "Outlined"], 0),
    KnobSpec::slider("Elevation", 0.0, 4.0, 1.0, 1.0, "lvl"),
    KnobSpec::toggle("Header & Footer", true),
];

const KNOBS_STACK_PANEL: &[KnobSpec] = &[
    KnobSpec::slider("Layers", 2.0, 5.0, 1.0, 3.0, ""),
    KnobSpec::slider("Inset", 8.0, 24.0, 4.0, 16.0, "px"),
];

const KNOBS_WRAP: &[KnobSpec] = &[
    KnobSpec::slider("Gap X", 4.0, 20.0, 2.0, 8.0, "px"),
    KnobSpec::slider("Gap Y", 4.0, 20.0, 2.0, 8.0, "px"),
    KnobSpec::slider("Items", 4.0, 10.0, 1.0, 8.0, ""),
];

const KNOBS_EXPANDER: &[KnobSpec] = &[
    KnobSpec::toggle("Expanded", true),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_SETTINGS_EXPANDER: &[KnobSpec] = &[
    KnobSpec::toggle("Expanded", true),
    KnobSpec::slider("Items", 1.0, 3.0, 1.0, 3.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_EXPANDER_GROUP: &[KnobSpec] = &[
    KnobSpec::toggle("Exclusive", false),
    KnobSpec::segmented("Open Section", &["First", "Second", "All"], 0),
];

const KNOBS_PANEL_STACK: &[KnobSpec] = &[
    KnobSpec::segmented("Variant", &["Sidebar", "Card"], 0),
    KnobSpec::segmented("Density", &["Compact", "Balanced", "Spacious"], 1),
    KnobSpec::toggle("Single-Expand", false),
];

const KNOBS_SPLIT_VIEW: &[KnobSpec] = &[
    KnobSpec::toggle("Open", true),
    KnobSpec::segmented("Side", &["Left", "Right"], 1),
    KnobSpec::slider("Pane Width", 140.0, 260.0, 20.0, 200.0, "px"),
];

const KNOBS_SPLIT_PANE: &[KnobSpec] = &[
    KnobSpec::segmented("Axis", &["Horizontal", "Vertical"], 0),
    KnobSpec::slider("Ratio", 0.2, 0.8, 0.05, 0.45, ""),
    KnobSpec::segmented("Grip", &["Dots", "Pill"], 1),
    KnobSpec::toggle("Show Divider", true),
];

const KNOBS_MULTI_SPLIT: &[KnobSpec] = &[
    KnobSpec::slider("Panes", 2.0, 4.0, 1.0, 3.0, ""),
    KnobSpec::segmented("Axis", &["Horizontal", "Vertical"], 0),
    KnobSpec::slider("Gutter", 4.0, 12.0, 2.0, 6.0, "px"),
];

const KNOBS_DOCK: &[KnobSpec] = &[
    KnobSpec::segmented("Active Tab", &["Explorer", "Search", "Outline"], 0),
    KnobSpec::toggle("Split Right", false),
    KnobSpec::toggle("Drop Preview", true),
];

const KNOBS_BLADE_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Blades", 2.0, 4.0, 1.0, 3.0, ""),
    KnobSpec::segmented("Active", &["Overview", "Settings", "Logs", "Metrics"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_HEADERED_CONTENT: &[KnobSpec] = &[
    KnobSpec::toggle("Chrome", true),
    KnobSpec::slider("Header H", 24.0, 48.0, 4.0, 34.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_GRID: &[KnobSpec] = &[
    KnobSpec::slider("Row Gap", 0.0, 16.0, 2.0, 6.0, "px"),
    KnobSpec::slider("Col Gap", 0.0, 16.0, 2.0, 6.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_CANVAS: &[KnobSpec] = &[
    KnobSpec::slider("Offset X", 0.0, 48.0, 4.0, 16.0, "px"),
    KnobSpec::slider("Offset Y", 0.0, 32.0, 4.0, 12.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_RELATIVE_PANEL: &[KnobSpec] = &[
    KnobSpec::slider("Padding", 4.0, 24.0, 4.0, 12.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_VAR_WRAP_GRID: &[KnobSpec] = &[
    KnobSpec::slider("Item Size", 36.0, 64.0, 4.0, 52.0, "px"),
    KnobSpec::slider("Max Cols", 2.0, 5.0, 1.0, 4.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_VIEWBOX: &[KnobSpec] = &[
    KnobSpec::segmented("Stretch", &["Uniform", "UniformToFill", "Fill", "None"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_CONTENT_PRESENTER: &[KnobSpec] = &[
    KnobSpec::slider("Padding X", 4.0, 32.0, 4.0, 16.0, "px"),
    KnobSpec::slider("Padding Y", 4.0, 24.0, 4.0, 12.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_TWO_PANE_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Pane1 Len", 80.0, 200.0, 10.0, 140.0, "px"),
    KnobSpec::slider("Min Wide", 200.0, 600.0, 50.0, 300.0, "px"),
    KnobSpec::slider("Gap", 0.0, 16.0, 2.0, 8.0, "px"),
];

const KNOBS_UNIFORM_GRID: &[KnobSpec] = &[
    KnobSpec::slider("Columns", 2.0, 4.0, 1.0, 3.0, ""),
    KnobSpec::slider("First Col", 0.0, 2.0, 1.0, 0.0, ""),
    KnobSpec::slider("Spacing", 0.0, 16.0, 2.0, 6.0, "px"),
];

const KNOBS_CONSTRAINED_BOX: &[KnobSpec] = &[
    KnobSpec::segmented("Aspect", &["1:1", "16:9", "4:3"], 1),
    KnobSpec::slider("Scale", 0.5, 1.0, 0.1, 0.9, "x"),
];

const KNOBS_DOCK_PANEL: &[KnobSpec] = &[
    KnobSpec::toggle("Last Child Fill", true),
    KnobSpec::slider("Spacing", 0.0, 16.0, 2.0, 6.0, "px"),
];

const KNOBS_SWITCH_PRESENTER: &[KnobSpec] = &[
    KnobSpec::segmented("Case", &["Loading", "Ready", "Error", "Other"], 1),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_PROPERTY_SIZER: &[KnobSpec] = &[
    KnobSpec::segmented("Orientation", &["Vertical", "Horizontal"], 0),
    KnobSpec::slider("Value", 120.0, 360.0, 10.0, 220.0, "px"),
    KnobSpec::toggle("Inverted", false),
];

const KNOBS_CONTENT_SIZER: &[KnobSpec] = &[
    KnobSpec::segmented("Orientation", &["Vertical", "Horizontal"], 0),
    KnobSpec::slider("Target", 100.0, 320.0, 10.0, 200.0, "px"),
    KnobSpec::toggle("Inverted", false),
];

const KNOBS_WRAP_LAYOUT: &[KnobSpec] = &[
    KnobSpec::slider("Gap X", 2.0, 16.0, 2.0, 8.0, "px"),
    KnobSpec::slider("Gap Y", 2.0, 16.0, 2.0, 8.0, "px"),
    KnobSpec::slider("Item Width", 56.0, 104.0, 8.0, 76.0, "px"),
];

const KNOBS_LAYOUT_TRANSFORM: &[KnobSpec] = &[
    KnobSpec::slider("Angle", 0.0, 45.0, 5.0, 15.0, "deg"),
    KnobSpec::slider("Scale", 0.6, 1.2, 0.1, 0.9, "x"),
];

const KNOBS_ATTACHED_SHADOW: &[KnobSpec] = &[
    KnobSpec::slider("Blur", 4.0, 28.0, 2.0, 14.0, "px"),
    KnobSpec::slider("Corner radius", 0.0, 20.0, 2.0, 8.0, "px"),
];

const KNOBS_DROP_SHADOW_PANEL: &[KnobSpec] = &[
    KnobSpec::slider("Blur", 4.0, 28.0, 2.0, 14.0, "px"),
    KnobSpec::slider("Offset X", -12.0, 16.0, 2.0, 4.0, "px"),
    KnobSpec::slider("Offset Y", 0.0, 20.0, 2.0, 8.0, "px"),
];

const KNOBS_OPACITY_MASK: &[KnobSpec] = &[
    KnobSpec::slider("Opacity", 0.1, 1.0, 0.1, 0.7, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_DOCK_LAYOUT: &[KnobSpec] = &[
    KnobSpec::toggle("Last Child Fill", true),
    KnobSpec::slider("Spacing", 0.0, 16.0, 2.0, 6.0, "px"),
];

const KNOBS_UNIFORM_GRID_LAYOUT: &[KnobSpec] = &[
    KnobSpec::slider("Min Width", 56.0, 112.0, 8.0, 72.0, "px"),
    KnobSpec::slider("Spacing", 0.0, 16.0, 2.0, 6.0, "px"),
];

const KNOBS_CANVAS_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Grid Step", 12.0, 40.0, 4.0, 20.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_FLIP_SIDE: &[KnobSpec] = &[
    KnobSpec::toggle("Flipped", false),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_SETTINGS_CARD: &[KnobSpec] = &[
    KnobSpec::toggle("Click Enabled", true),
    KnobSpec::toggle("Action Icon", true),
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Mode", &["SettingsCard", "Install Artifacts"], 0),
    KnobSpec::segmented(
        "Artifacts Preset",
        &[
            "Unavailable",
            "PerUser",
            "Win PerMachine",
            "Linux PerMachine",
            "Unknown Ext",
        ],
        1,
    ),
    KnobSpec::toggle("Simulate UAC Cancel", false),
];

const KNOBS_ASPECT_RATIO_BOX: &[KnobSpec] = &[
    KnobSpec::segmented("Ratio", &["1:1", "4:3", "16:9", "21:9"], 2),
    KnobSpec::toggle("Elevated", true),
];

const KNOBS_DIVIDER: &[KnobSpec] = &[
    KnobSpec::segmented("Orientation", &["Horizontal", "Vertical"], 0),
    KnobSpec::toggle("With Label", true),
    KnobSpec::slider("Inset", 0.0, 32.0, 4.0, 0.0, "px"),
];

const KNOBS_NINE_PATCH: &[KnobSpec] = &[
    KnobSpec::slider("Slice Inset", 8.0, 24.0, 2.0, 16.0, "px"),
    KnobSpec::toggle("Show Grid", true),
];

const KNOBS_EMPTY_STATE: &[KnobSpec] = &[
    KnobSpec::toggle("Show Action", true),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_WATERMARK: &[KnobSpec] = &[
    KnobSpec::slider("Opacity", 0.05, 0.45, 0.05, 0.16, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_APP_WINDOW: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::slider("Padding", 8.0, 24.0, 4.0, 12.0, "px"),
];

/// 返回该分类下各组件的专属属性旋钮；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn knobs_for(id: WidgetCatalogId) -> Option<&'static [KnobSpec]> {
    match id {
        WidgetCatalogId::Containers => Some(KNOBS_CONTAINERS),
        WidgetCatalogId::StackPanel => Some(KNOBS_STACK_PANEL),
        WidgetCatalogId::Wrap => Some(KNOBS_WRAP),
        WidgetCatalogId::Expander => Some(KNOBS_EXPANDER),
        WidgetCatalogId::SettingsExpander => Some(KNOBS_SETTINGS_EXPANDER),
        WidgetCatalogId::ExpanderGroup => Some(KNOBS_EXPANDER_GROUP),
        WidgetCatalogId::PanelStack => Some(KNOBS_PANEL_STACK),
        WidgetCatalogId::SplitView => Some(KNOBS_SPLIT_VIEW),
        WidgetCatalogId::SplitPane => Some(KNOBS_SPLIT_PANE),
        WidgetCatalogId::MultiSplit => Some(KNOBS_MULTI_SPLIT),
        WidgetCatalogId::Dock => Some(KNOBS_DOCK),
        WidgetCatalogId::BladeView => Some(KNOBS_BLADE_VIEW),
        WidgetCatalogId::HeaderedContentControl => Some(KNOBS_HEADERED_CONTENT),
        WidgetCatalogId::Grid => Some(KNOBS_GRID),
        WidgetCatalogId::Canvas | WidgetCatalogId::CanvasLayout => Some(KNOBS_CANVAS),
        WidgetCatalogId::RelativePanel => Some(KNOBS_RELATIVE_PANEL),
        WidgetCatalogId::VariableSizedWrapGrid => Some(KNOBS_VAR_WRAP_GRID),
        WidgetCatalogId::Viewbox => Some(KNOBS_VIEWBOX),
        WidgetCatalogId::ContentPresenter => Some(KNOBS_CONTENT_PRESENTER),
        WidgetCatalogId::TwoPaneView => Some(KNOBS_TWO_PANE_VIEW),
        WidgetCatalogId::UniformGrid => Some(KNOBS_UNIFORM_GRID),
        WidgetCatalogId::ConstrainedBox => Some(KNOBS_CONSTRAINED_BOX),
        WidgetCatalogId::DockPanel => Some(KNOBS_DOCK_PANEL),
        WidgetCatalogId::SwitchPresenter => Some(KNOBS_SWITCH_PRESENTER),
        WidgetCatalogId::PropertySizer => Some(KNOBS_PROPERTY_SIZER),
        WidgetCatalogId::ContentSizer => Some(KNOBS_CONTENT_SIZER),
        WidgetCatalogId::WrapLayout => Some(KNOBS_WRAP_LAYOUT),
        WidgetCatalogId::LayoutTransformControl => Some(KNOBS_LAYOUT_TRANSFORM),
        WidgetCatalogId::AttachedShadow => Some(KNOBS_ATTACHED_SHADOW),
        WidgetCatalogId::DropShadowPanel => Some(KNOBS_DROP_SHADOW_PANEL),
        WidgetCatalogId::OpacityMaskView => Some(KNOBS_OPACITY_MASK),
        WidgetCatalogId::DockLayout => Some(KNOBS_DOCK_LAYOUT),
        WidgetCatalogId::UniformGridLayout => Some(KNOBS_UNIFORM_GRID_LAYOUT),
        WidgetCatalogId::CanvasView => Some(KNOBS_CANVAS_VIEW),
        WidgetCatalogId::FlipSide => Some(KNOBS_FLIP_SIDE),
        WidgetCatalogId::SettingsCard => Some(KNOBS_SETTINGS_CARD),
        WidgetCatalogId::AspectRatioBox => Some(KNOBS_ASPECT_RATIO_BOX),
        WidgetCatalogId::Divider => Some(KNOBS_DIVIDER),
        WidgetCatalogId::NinePatch => Some(KNOBS_NINE_PATCH),
        WidgetCatalogId::EmptyState => Some(KNOBS_EMPTY_STATE),
        WidgetCatalogId::Watermark => Some(KNOBS_WATERMARK),
        WidgetCatalogId::AppWindow => Some(KNOBS_APP_WINDOW),
        _ => None,
    }
}

// ============================================================================
// 真实 API 示例代码片段
// ============================================================================

/// 返回该分类下各组件的真实 API 示例代码；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn code_for(id: WidgetCatalogId) -> Option<&'static str> {
    match id {
        WidgetCatalogId::Containers => Some(
            "let desc = CardDesc::new(rect).elevated(1).with_header(36.0).with_footer(28.0);\nemit_card(&desc, CardTokens::standard())",
        ),
        WidgetCatalogId::StackPanel => {
            Some("let desc = StackDesc::new(rect);\nlet out = emit_stack(&desc, Token::SURFACE);")
        }
        WidgetCatalogId::Wrap => Some(
            "let wrap = WrapDesc::new(rect, 28.0).with_gaps(8.0, 8.0);\nlet slots = wrap.layout(&sizes);",
        ),
        WidgetCatalogId::Expander => Some(
            "let desc = CollapsibleDesc::new(rect, \"Rendering Details\", open);\nemit_collapsible(node, &desc, state, &glyphs)",
        ),
        WidgetCatalogId::SettingsExpander => Some(
            "let desc = SettingsExpanderDesc::new(rect, \"Graphics Pipeline\").expanded(true).with_items(items);\nshape_and_emit_settings_expander(node, &desc, state, &mut text_ctx)",
        ),
        WidgetCatalogId::ExpanderGroup => Some(
            "let desc = AccordionDesc::new(rect, sections).exclusive();\nemit_accordion_header(&desc, &accordion, 0, state, &glyphs, AccordionTokens::standard())",
        ),
        WidgetCatalogId::PanelStack => Some(
            "view.panel_stack(ui_key!(\"inspector.panels\"), PanelStackConfig::new(UiStateScope::session(\"inspector\"), ScrollPersistence::Ephemeral)\n    .with_variant(PanelStackVariant::Sidebar)\n    .with_density(PanelStackDensity::Balanced), |stack| {\n    stack.panel_with_trailing(PanelStackItem::new(\"layers\", \"Layers\").with_sizing(PanelSizing::flex()), trailing, body);\n});",
        ),
        WidgetCatalogId::SplitView => Some(
            "let desc = DrawerDesc::new(rect, DrawerSide::Right, 200.0);\nemit_drawer(node, &desc, &DrawerState::new(true), &[], &glyphs, state)",
        ),
        WidgetCatalogId::SplitPane => Some(
            "let desc = SplitPaneDesc::horizontal(rect).with_grip_style(SplitGripStyle::Pill);\nemit_split_pane(node, &desc, &SplitPaneState::new(0.45), state, SplitPaneTokens::standard())",
        ),
        WidgetCatalogId::MultiSplit => Some(
            "let desc = MultiSplitDesc::new(rect, 3).axis(ScrollAxis::Horizontal);\nemit_multi_split(node, &desc, &MultiSplitState::new(3), state)",
        ),
        WidgetCatalogId::Dock => Some(
            "let mut tree = DockTree::new(tabs);\nlet panes = tree.layout(rect);\nemit_dock_pane(&panes[0], DockTokens::standard(), 10)",
        ),
        WidgetCatalogId::BladeView => Some(
            "let desc = BladeViewDesc::new(rect).with_blades(3).active(0);\nemit_blade_view(node, &desc, state, &mut glyphs)",
        ),
        WidgetCatalogId::HeaderedContentControl => Some(
            "let desc = HeaderedContentDesc::new(rect, \"Appearance\").with_header_height(34.0);\nemit_headered_content(node, &desc, state, &mut glyphs)",
        ),
        WidgetCatalogId::Grid => Some(
            "let desc = GridPanelDesc::new(rect).with_rows(rows).with_columns(cols).with_cells(cells).with_spacing(6.0, 6.0);\nemit_grid_panel_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::Canvas => Some(
            "let desc = CanvasPanelDesc::new(rect).add_child(CanvasChild::new(16.0, 12.0, 112.0, 44.0, \"Node A\"));\nemit_canvas_panel_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::RelativePanel => Some(
            "let desc = RelativePanelDesc::new(rect).with_padding(12.0).with_children(children);\nemit_relative_panel_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::VariableSizedWrapGrid => Some(
            "let desc = VariableSizedWrapGridDesc::new(rect).with_item_size(52.0, 52.0).with_max_columns(4).with_tiles(tiles);\nemit_variable_sized_wrap_grid_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::Viewbox => Some(
            "let desc = ViewboxDesc::new(rect, Vec2::new(160.0, 90.0)).with_stretch(ViewboxStretch::Uniform);\nemit_viewbox_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::ContentPresenter => Some(
            "let desc = ContentPresenterDesc::new(rect, \"Presented Content\").with_padding(16.0, 12.0);\nemit_content_presenter_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::TwoPaneView => Some(
            "let desc = TwoPaneViewDesc::new(rect).with_pane1_length(140.0).with_pane_gap(8.0).with_labels(\"Navigation\", \"Details\");\nemit_two_pane_view_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::UniformGrid => Some(
            "let desc = UniformGridDesc::new(rect, items).with_grid(0, 3).with_spacing(6.0, 6.0);\nemit_uniform_grid_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::ConstrainedBox => Some(
            "let desc = ConstrainedBoxDesc::new(rect, 16.0 / 9.0).with_scale(0.9, 0.9);\nemit_constrained_box_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::DockPanel => Some(
            "let desc = DockPanelDesc::new(rect, items).with_spacing(6.0, 6.0).with_last_child_fill(true);\nemit_dock_panel_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::SwitchPresenter => Some(
            "let desc = SwitchPresenterDesc::new(rect, \"Ready\", cases).with_default_content(\"Fallback\");\nemit_switch_presenter_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::PropertySizer => Some(
            "let desc = PropertySizerDesc::new(rect).with_orientation(SizerOrientation::Vertical).with_range(220.0, 120.0, 360.0);\nemit_property_sizer(node, &desc, state)",
        ),
        WidgetCatalogId::ContentSizer => Some(
            "let desc = ContentSizerDesc::new(rect).with_orientation(SizerOrientation::Vertical).with_extent_bounds(200.0, 100.0, 320.0);\nemit_content_sizer(node, &desc, state)",
        ),
        WidgetCatalogId::WrapLayout => Some(
            "let desc = WrapLayoutDesc::new(rect, items).with_spacing(8.0, 8.0).with_item_size(76.0, 28.0);\nemit_wrap_layout_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::LayoutTransformControl => Some(
            "let desc = LayoutTransformControlDesc::new(rect, \"Transformed\").with_angle(15.0).with_scale(0.9, 0.9);\nemit_layout_transform_control_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::CanvasLayout => Some(
            "let desc = CanvasLayoutDesc::new(rect, vec![CanvasLayoutItem::new(16.0, 12.0, 108.0, 42.0, \"Item A\")]);\nemit_canvas_layout_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::AttachedShadow => Some(
            "let desc = AttachedShadowDesc::new(rect, \"AttachedShadow\").with_blur_radius(14.0).with_corner_radius(8.0);\nemit_attached_shadow_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::DropShadowPanel => Some(
            "let desc = DropShadowPanelDesc::new(rect, \"DropShadowPanel\").with_blur_radius(14.0).with_offset(4.0, 8.0);\nemit_drop_shadow_panel_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::OpacityMaskView => Some(
            "let desc = OpacityMaskViewDesc::new(rect, \"Masked Surface\").with_mask_opacity(0.7);\nemit_opacity_mask_view_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::DockLayout => Some(
            "let desc = DockLayoutDesc::new(rect).with_items(items).with_spacing(6.0).with_last_child_fill(true);\nemit_dock_layout_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::UniformGridLayout => Some(
            "let desc = UniformGridLayoutDesc::new(rect).with_items(items).with_min_item_size(72.0, 44.0).with_spacing(6.0, 6.0);\nemit_uniform_grid_layout_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::CanvasView => Some(
            "let desc = CanvasViewDesc::new(rect).with_grid_step(20.0).with_items(items);\nemit_canvas_view_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::FlipSide => Some(
            "let desc = FlipSideDesc::new(rect, \"Front Face\", \"Back Face\").with_flipped(flipped);\nemit_flip_side_with_shaper(node, &desc, state, &mut shape)",
        ),
        WidgetCatalogId::SettingsCard => Some(
            "let desc = SettingsCardDesc::new(rect, \"Hardware Acceleration\").with_icon(FluentIcon::Grid).click_enabled(true);\nshape_and_emit_settings_card(node, &desc, state, &mut text_ctx)",
        ),
        WidgetCatalogId::AspectRatioBox => Some(
            "let fit = AspectRatioBoxDesc { bounds: rect, ratio: 16.0 / 9.0 }.fit();\nemit_card(&CardDesc::new(fit), CardTokens::standard())",
        ),
        WidgetCatalogId::Divider => Some(
            "let desc = DividerDesc::horizontal(rect).with_label(\"Section\").with_inset(0.0);\nemit_divider(&desc, &glyphs, 56.0, DividerTokens::standard())",
        ),
        WidgetCatalogId::NinePatch => Some(
            "let desc = NinePatchDesc::new(rect, Vec2::new(64.0, 64.0), 0, [16.0; 4]);\nemit_nine_patch(node, &desc, state)",
        ),
        WidgetCatalogId::EmptyState => Some(
            "let desc = EmptyStateDesc::new(rect, \"No results found\").with_action(\"Reset Filters\");\nemit_empty_state(node, &desc, &glyphs, state)",
        ),
        WidgetCatalogId::Watermark => Some(
            "let mut desc = WatermarkDesc::new(rect, \"CONFIDENTIAL\");\ndesc.opacity = 0.16;\nemit_watermark(&desc, state, &glyphs)",
        ),
        WidgetCatalogId::AppWindow => Some(
            "let desc = AppWindowDesc::new(rect, \"Unbound Studio\", \"Main workspace\");\nemit_app_window_with_shaper(node, &desc, state, &mut shape)",
        ),
        _ => None,
    }
}

// ============================================================================
// 真实发射器渲染舞台
// ============================================================================

/// 绘制卡片顶部模块名标题，并返回标准舞台矩形。
fn begin_stage(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId, pad_x: f32) -> Rect {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    ctx.canvas.text(
        id.module_name(),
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
    let stage = Rect::new(
        rect.origin.x + pad_x,
        rect.origin.y + 42.0,
        (rect.size.x - pad_x * 2.0).max(40.0),
        (rect.size.y - 66.0).max(40.0),
    );
    ctx.state.sandbox.set_stage_rect(id, stage);
    stage
}

/// 渲染该分类下组件的真实交互舞台；已处理返回 `true`，否则返回 `false` 走默认回退。
pub fn render(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> bool {
    // 先校验是否属于本模块负责的 42 个组件，非本模块立即返回 `false` 避免多余绘制。
    if knobs_for(id).is_none() {
        return false;
    }

    let pad_x = match id {
        WidgetCatalogId::AppWindow => ctx.knob(1).clamp(8.0, 24.0),
        _ => 24.0,
    };
    let stage = begin_stage(ctx, id, pad_x);
    let node = ctx.part(1);
    let checked = ctx.state.sandbox.get_toggle(id);
    let selected_idx = ctx.state.sandbox.get_selected(id);
    let o = stage.origin;

    let output: WidgetOutput = match id {
        WidgetCatalogId::Containers => {
            let style_idx = ctx.knob(0).round().max(0.0) as usize;
            let elevation = ctx.knob(1).round().clamp(0.0, 4.0) as u8;
            let with_bands = ctx.knob_on(2);
            let mut desc = CardDesc::new(stage).elevated(elevation);
            if with_bands {
                desc = desc.with_header(38.0).with_footer(32.0);
            }
            let mut out = if style_idx == 1 {
                emit_border(&desc, Token::SURFACE, Token::CARD_BORDER)
            } else {
                emit_card(&desc, CardTokens::standard())
            };
            if let Some(hdr) = desc.header_rect() {
                let (g, _) = ctx.canvas.layout_text(
                    "Release Summary Card",
                    Rect::new(
                        hdr.origin.x + 14.0,
                        hdr.origin.y,
                        (hdr.size.x - 28.0).max(20.0),
                        hdr.size.y,
                    ),
                    13.0,
                    AlignX::Start,
                    AlignY::Center,
                );
                primitive::glyphs(
                    &g,
                    Token::TEXT_PRIMARY,
                    desc.z + 1,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            let body = desc.body_rect();
            let body_title = if style_idx == 1 {
                "Outlined border container (1px hairline stroke)"
            } else {
                "Elevated card surface with theme-aware shadow"
            };
            let (bg, _) = ctx.canvas.layout_text(
                body_title,
                Rect::new(
                    body.origin.x + 14.0,
                    body.origin.y + 12.0,
                    (body.size.x - 28.0).max(20.0),
                    20.0,
                ),
                12.5,
                AlignX::Start,
                AlignY::Top,
            );
            primitive::glyphs(
                &bg,
                Token::TEXT_PRIMARY,
                desc.z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            let meta = format!(
                "Variant: {}  |  Elevation: {}  |  Bands: {}",
                if style_idx == 1 {
                    "Outlined"
                } else {
                    "Elevated"
                },
                elevation,
                if with_bands {
                    "Header + Footer"
                } else {
                    "Body Only"
                }
            );
            let (mg, _) = ctx.canvas.layout_text(
                &meta,
                Rect::new(
                    body.origin.x + 14.0,
                    body.origin.y + 38.0,
                    (body.size.x - 28.0).max(20.0),
                    20.0,
                ),
                11.5,
                AlignX::Start,
                AlignY::Top,
            );
            primitive::glyphs(
                &mg,
                Token::TEXT_SECONDARY,
                desc.z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            if let Some(ftr) = desc.footer_rect() {
                let (fg, _) = ctx.canvas.layout_text(
                    "Status: Synced  •  Updated 2m ago",
                    Rect::new(
                        ftr.origin.x + 14.0,
                        ftr.origin.y,
                        (ftr.size.x - 28.0).max(20.0),
                        ftr.size.y,
                    ),
                    11.5,
                    AlignX::Start,
                    AlignY::Center,
                );
                primitive::glyphs(
                    &fg,
                    Token::TEXT_SECONDARY,
                    desc.z + 1,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            out
        }

        WidgetCatalogId::StackPanel => {
            let count = ctx.knob(0).round().clamp(2.0, 5.0) as usize;
            let step = ctx.knob(1).clamp(8.0, 24.0);
            let desc = StackDesc::new(stage);
            let mut out = emit_stack(&desc, Token::SURFACE);
            let layers = desc.layout(count);
            for (idx, _) in layers.iter().enumerate() {
                let inset = idx as f32 * step;
                let max_inset_x = (stage.size.x - 108.0).max(0.0) * 0.5;
                let max_inset_y = (stage.size.y - 40.0).max(0.0) * 0.5;
                let ix = inset.min(max_inset_x);
                let iy = (inset * 0.7).min(max_inset_y);
                let layer_r = Rect::new(
                    o.x + ix,
                    o.y + iy,
                    (stage.size.x - ix * 2.0).max(96.0),
                    (stage.size.y - iy * 2.0).max(32.0),
                );
                let fill = match idx % 3 {
                    0 => Token::SURFACE_SUNKEN,
                    1 => Token::SURFACE_RAISED,
                    _ => Token::PRIMARY_SOFT,
                };
                let border = if idx + 1 == count {
                    Token::PRIMARY
                } else {
                    Token::CARD_BORDER
                };
                let z = desc.layer_z(idx);
                out.primitives
                    .push(primitive::outlined(layer_r, 8.0, fill, border, 1.0, 0.0, z));
                let lbl = format!("Layer {} (z={})", idx + 1, z);
                let (g, _) = ctx.canvas.layout_text(
                    &lbl,
                    Rect::new(
                        layer_r.origin.x + 12.0,
                        layer_r.origin.y + 6.0,
                        (layer_r.size.x - 24.0).max(20.0),
                        18.0,
                    ),
                    11.5,
                    AlignX::Start,
                    AlignY::Top,
                );
                primitive::glyphs(
                    &g,
                    Token::TEXT_PRIMARY,
                    z + 1,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            out
        }

        WidgetCatalogId::Wrap => {
            let gap_x = ctx.knob(0).clamp(4.0, 20.0);
            let gap_y = ctx.knob(1).clamp(4.0, 20.0);
            let item_count = ctx.knob(2).round().clamp(4.0, 10.0) as usize;
            let card = CardDesc::new(stage);
            let mut out = emit_card(&card, CardTokens::standard());
            let items = [
                "Layout", "Vulkan", "SDF", "Text", "Input", "Theme", "A11y", "Motion", "Shader",
                "HitTest",
            ];
            let widths = [74.0, 74.0, 56.0, 58.0, 64.0, 72.0, 58.0, 72.0, 76.0, 78.0];
            let inner = Rect::new(
                o.x + 14.0,
                o.y + 14.0,
                (stage.size.x - 28.0).max(40.0),
                (stage.size.y - 28.0).max(28.0),
            );
            let wrap = WrapDesc::new(inner, 30.0).with_gaps(gap_x, gap_y);
            let sizes: Vec<Vec2> = widths[..item_count]
                .iter()
                .map(|&w| Vec2::new(w, 30.0))
                .collect();
            for (idx, item_r) in wrap.layout(&sizes).into_iter().enumerate() {
                if item_r.max().y > inner.max().y + 1.0 {
                    break;
                }
                out.primitives.push(primitive::outlined(
                    item_r,
                    15.0,
                    Token::PRIMARY_SOFT,
                    Token::PRIMARY,
                    1.0,
                    0.0,
                    card.z + 1,
                ));
                let (g, _) = ctx.canvas.layout_text(
                    items[idx],
                    item_r,
                    12.0,
                    AlignX::Center,
                    AlignY::Center,
                );
                primitive::glyphs(
                    &g,
                    Token::PRIMARY,
                    card.z + 2,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            out
        }

        WidgetCatalogId::Expander => {
            let open = ctx.knob_on(0) ^ checked;
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, open);
            // `emit_collapsible` 内部标题栏标准高度为 48px，折叠与展开态均需对齐 48px 基准。
            let header_h = 48.0;
            let h = if open {
                stage.size.y.min(200.0).max(header_h + 64.0)
            } else {
                header_h
            };
            let exp_r = Rect::new(o.x, o.y, stage.size.x.min(520.0), h);
            let desc = CollapsibleDesc::new(exp_r, "Rendering Details", open);
            let (glyphs, _) = ctx.canvas.layout_text(
                "Rendering Details",
                Rect::new(
                    exp_r.origin.x + 16.0,
                    exp_r.origin.y,
                    (exp_r.size.x - 56.0).max(40.0),
                    header_h,
                ),
                13.5,
                AlignX::Start,
                AlignY::Center,
            );
            let mut out = emit_collapsible(node, &desc, state, &glyphs);
            if open {
                // 标题栏与内容区之间的细分隔线。
                out.primitives.push(primitive::surface(
                    Rect::new(
                        exp_r.origin.x + 12.0,
                        exp_r.origin.y + header_h,
                        (exp_r.size.x - 24.0).max(1.0),
                        1.0,
                    ),
                    0.0,
                    Token::DIVIDER,
                    desc.z + 2,
                ));
                let rows = [
                    "Pipeline: Vulkan 1.3 SDF + Subpixel Glyph Atlas",
                    "Frame Pacing: Adaptive VSync (120 Hz target)",
                    "Accessibility: AccessKit tree synchronized per frame",
                ];
                let mut body_glyphs = Vec::new();
                for (row_idx, line) in rows.iter().enumerate() {
                    let y = exp_r.origin.y + header_h + 14.0 + row_idx as f32 * 26.0;
                    if y + 18.0 > exp_r.max().y - 8.0 {
                        break;
                    }
                    let (lg, _) = ctx.canvas.layout_text(
                        line,
                        Rect::new(
                            exp_r.origin.x + 16.0,
                            y,
                            (exp_r.size.x - 32.0).max(40.0),
                            20.0,
                        ),
                        12.0,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    body_glyphs.extend(lg);
                }
                primitive::glyphs(
                    &body_glyphs,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::TEXT_SECONDARY
                    },
                    desc.z + 4,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            out
        }

        WidgetCatalogId::SettingsExpander => {
            let expanded = ctx.knob_on(0) ^ checked;
            let item_count = ctx.knob(1).round().clamp(1.0, 3.0) as usize;
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, expanded);
            let all_items = [
                SettingsExpanderItem::new("GPU Acceleration")
                    .with_description("Use Vulkan compute pipeline for vector shadows")
                    .with_action_label("On"),
                SettingsExpanderItem::new("Render Backend")
                    .with_description("Automatic hardware adapter selection with fallback")
                    .with_action_label("Auto"),
                SettingsExpanderItem::new("Frame Telemetry")
                    .with_description("Collect per-frame layout and upload timings")
                    .with_action_label("Off"),
            ];
            let items = all_items[..item_count].to_vec();
            let total_h = if expanded {
                SETTINGS_CARD_MIN_HEIGHT + items.len() as f32 * SETTINGS_EXPANDER_ITEM_HEIGHT
            } else {
                SETTINGS_CARD_MIN_HEIGHT
            };
            let se_r = Rect::new(
                o.x,
                o.y,
                stage.size.x.min(520.0),
                total_h.min(stage.size.y.max(SETTINGS_CARD_MIN_HEIGHT)),
            );
            let desc = SettingsExpanderDesc::new(se_r, "Graphics Pipeline")
                .with_description("Expandable Win11 settings group with nested rows")
                .with_icon(FluentIcon::Layers)
                .expanded(expanded)
                .with_items(items)
                .disabled(disabled);
            let mut text_ctx = ctx.canvas.text_ctx(1);
            shape_and_emit_settings_expander(node, &desc, state, &mut text_ctx)
        }

        WidgetCatalogId::PanelStack => {
            let variant = if ctx.knob(0) >= 0.5 {
                PanelStackVariant::Card
            } else {
                PanelStackVariant::Sidebar
            };
            let density = match ctx.knob(1).round().clamp(0.0, 2.0) as usize {
                0 => PanelStackDensity::Compact,
                2 => PanelStackDensity::Spacious,
                _ => PanelStackDensity::Balanced,
            };
            let exclusive = ctx.knob_on(2);
            let active_idx = selected_idx % 3;
            let header_h = density.header_height();
            let card_gap = if variant == PanelStackVariant::Card {
                4.0
            } else {
                0.0
            };
            let stack_w = stage.size.x.min(520.0);
            let panels = [
                (
                    "properties",
                    "Properties",
                    FluentIcon::Settings,
                    "Intrinsic",
                    "Transform: (128, 64) · Opacity: 100% · Visible: On",
                ),
                (
                    "layers",
                    "Scene Layers",
                    FluentIcon::Layers,
                    "5",
                    "Flex list: Main Canvas · HUD Overlay · Grid · Guides · Selection",
                ),
                (
                    "assets",
                    "Asset Library",
                    FluentIcon::Folder,
                    "12",
                    "Flex list: Fluent Icons · Typography Tokens · Surface Materials",
                ),
            ];

            let mut out = WidgetOutput::default();
            let mut cursor_y = o.y;
            for (idx, (pid, title, icon, badge, body_copy)) in panels.iter().enumerate() {
                let expanded = if exclusive {
                    idx == active_idx
                } else {
                    idx != 2 || active_idx == 2
                };
                let hdr_node = ctx.part(20 + idx as u16);
                let hdr_state = ctx.canvas.control_state(hdr_node, false, expanded);
                let hdr_r = Rect::new(o.x, cursor_y, stack_w, header_h);
                let desc = PanelStackHeaderWidget::new(*pid, *title, expanded)
                    .with_icon(WidgetIcon::fluent(*icon))
                    .with_density(density)
                    .with_variant(variant)
                    .with_drag_handle_visibility(DragHandleVisibility::Always)
                    .with_position_in_set(idx + 1, panels.len());
                let title_x = hdr_r.origin.x + density.horizontal_padding() + 42.0;
                let title_r = Rect::new(
                    title_x,
                    hdr_r.origin.y,
                    (hdr_r.size.x - (title_x - hdr_r.origin.x) - 82.0).max(40.0),
                    hdr_r.size.y,
                );
                let (hdr_g, _) = ctx.canvas.layout_text(
                    title,
                    title_r,
                    density.title_font_size(),
                    AlignX::Start,
                    AlignY::Center,
                );
                let hdr_out = emit_panel_stack_header(hdr_node, &desc, hdr_r, hdr_state, &hdr_g);
                out.append_child_primitives(hdr_out);

                // 右侧 header_trailing 徽章预览（与左侧折叠热区物理分槽）。
                let badge_w = 58.0;
                let badge_r = Rect::new(
                    hdr_r.max().x - badge_w - 8.0,
                    hdr_r.origin.y + (hdr_r.size.y - 18.0) * 0.5,
                    badge_w,
                    18.0,
                );
                out.primitives
                    .push(primitive::surface(badge_r, 4.0, Token::ACCENT_SOFT, 610));
                let (bg, _) =
                    ctx.canvas
                        .layout_text(badge, badge_r, 10.0, AlignX::Center, AlignY::Center);
                primitive::glyphs(
                    &bg,
                    Token::ACCENT,
                    612,
                    &mut out.primitives,
                    &mut out.payloads,
                );

                cursor_y += header_h;
                if expanded {
                    let body_h = 44.0;
                    let body_r = Rect::new(o.x, cursor_y, stack_w, body_h);
                    if variant == PanelStackVariant::Card {
                        out.primitives
                            .push(primitive::surface(body_r, 4.0, Token::CARD_BG, 595));
                    } else {
                        out.primitives.push(primitive::surface(
                            Rect::new(o.x, body_r.max().y - 1.0, stack_w, 1.0),
                            0.0,
                            Token::DIVIDER,
                            596,
                        ));
                    }
                    let (copy_g, _) = ctx.canvas.layout_text(
                        body_copy,
                        Rect::new(
                            body_r.origin.x + 14.0,
                            body_r.origin.y + 4.0,
                            (body_r.size.x - 28.0).max(40.0),
                            body_r.size.y - 8.0,
                        ),
                        11.5,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    primitive::glyphs(
                        &copy_g,
                        Token::TEXT_SECONDARY,
                        602,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                    cursor_y += body_h;
                }
                cursor_y += card_gap;
            }
            out
        }

        WidgetCatalogId::ExpanderGroup => {
            let exclusive = ctx.knob_on(0);
            let mode = ctx.knob(1).round().clamp(0.0, 2.0) as usize;
            let mut desc = AccordionDesc::new(
                Rect::new(o.x, o.y, stage.size.x.min(520.0), stage.size.y.max(220.0)),
                vec![
                    AccordionSection::new(1, "General", 56.0),
                    AccordionSection::new(2, "Rendering", 56.0),
                    AccordionSection::new(3, "Accessibility", 52.0),
                ],
            );
            if exclusive {
                desc = desc.exclusive();
            }
            let mut acc = AccordionState::new(3);
            let clicked_slot = selected_idx % 2;
            match mode {
                0 => {
                    acc.open(&desc, clicked_slot);
                }
                1 => {
                    acc.open(&desc, (1 + clicked_slot) % 3);
                }
                _ => {
                    acc.open(&desc, 0);
                    acc.open(&desc, 1);
                    if !exclusive {
                        acc.open(&desc, 2);
                    }
                }
            }
            acc.snap(&desc);
            let tokens = AccordionTokens::standard();
            let titles = ["General", "Rendering", "Accessibility"];
            let bodies = [
                "Theme tokens, window chrome, and startup workspace preferences.",
                "Subpixel glyph cache, MSAA sampling, and SDF clip tolerances.",
                "AccessKit semantic roles, focus rings, and keyboard shortcuts.",
            ];
            let mut out = WidgetOutput::default();
            for idx in 0..3 {
                let hdr_node = ctx.part(10 + idx as u16);
                let hdr_state = ctx.canvas.control_state(hdr_node, false, acc.is_open(idx));
                let hdr_r = desc.header_rect(&acc, idx);
                let (hdr_g, _) = ctx.canvas.layout_text(
                    titles[idx],
                    Rect::new(
                        hdr_r.origin.x + 30.0,
                        hdr_r.origin.y,
                        (hdr_r.size.x - 44.0).max(20.0),
                        hdr_r.size.y,
                    ),
                    13.0,
                    AlignX::Start,
                    AlignY::Center,
                );
                let hdr_out = emit_accordion_header(&desc, &acc, idx, hdr_state, &hdr_g, tokens);
                out.append_child_primitives(hdr_out);
                if acc.is_open(idx) {
                    let body_r = desc.body_rect(&acc, idx);
                    let body_out = emit_accordion_body(&desc, &acc, idx, tokens);
                    out.append_child_primitives(body_out);
                    if body_r.size.y > 22.0 {
                        let (bg, _) = ctx.canvas.layout_text(
                            bodies[idx],
                            Rect::new(
                                body_r.origin.x + 14.0,
                                body_r.origin.y + 8.0,
                                (body_r.size.x - 28.0).max(20.0),
                                (body_r.size.y - 16.0).max(16.0),
                            ),
                            12.0,
                            AlignX::Start,
                            AlignY::Center,
                        );
                        primitive::glyphs(
                            &bg,
                            Token::TEXT_SECONDARY,
                            desc.z + 1,
                            &mut out.primitives,
                            &mut out.payloads,
                        );
                    }
                }
            }
            out
        }

        WidgetCatalogId::SplitView => {
            let open = ctx.knob_on(0) ^ checked;
            let side = if ctx.knob(1).round() < 0.5 {
                DrawerSide::Left
            } else {
                DrawerSide::Right
            };
            let pane_w = ctx.knob(2).clamp(140.0, (stage.size.x * 0.55).max(140.0));
            let state = ctx.canvas.control_state(node, false, open);
            let desc = DrawerDesc::new(stage, side, pane_w);
            let drawer = DrawerState::new(open);
            let panel = drawer_rect(&desc, drawer.openness());

            // 绘制底层主内容视口，保证抽屉展开与收起两态均层次分明。
            let mut out = WidgetOutput::default();
            out.primitives.push(primitive::outlined(
                stage,
                8.0,
                Token::SURFACE_SUNKEN,
                Token::CARD_BORDER,
                1.0,
                0.0,
                900,
            ));
            let content_x = if open && matches!(side, DrawerSide::Left) {
                o.x + pane_w + 16.0
            } else {
                o.x + 18.0
            };
            let content_w = if open {
                (stage.size.x - pane_w - 34.0).max(80.0)
            } else {
                (stage.size.x - 36.0).max(80.0)
            };
            let (main_title, _) = ctx.canvas.layout_text(
                "Main Workspace View",
                Rect::new(content_x, o.y + 18.0, content_w, 22.0),
                13.5,
                AlignX::Start,
                AlignY::Center,
            );
            primitive::glyphs(
                &main_title,
                Token::TEXT_PRIMARY,
                902,
                &mut out.primitives,
                &mut out.payloads,
            );
            let status_line = if open {
                "SplitView pane is open — click stage to collapse"
            } else {
                "SplitView pane is collapsed — click stage or toggle Open"
            };
            let (main_sub, _) = ctx.canvas.layout_text(
                status_line,
                Rect::new(content_x, o.y + 46.0, content_w, 20.0),
                12.0,
                AlignX::Start,
                AlignY::Center,
            );
            primitive::glyphs(
                &main_sub,
                Token::TEXT_SECONDARY,
                902,
                &mut out.primitives,
                &mut out.payloads,
            );
            // 主内容区占位卡片块。
            let card_r = Rect::new(
                content_x,
                o.y + 82.0,
                content_w.min(260.0),
                (stage.size.y - 102.0).clamp(48.0, 120.0),
            );
            out.primitives.push(primitive::outlined(
                card_r,
                6.0,
                Token::CARD_BG,
                Token::CARD_BORDER,
                1.0,
                0.0,
                901,
            ));
            let (card_g, _) = ctx.canvas.layout_text(
                "Document Viewport",
                card_r,
                12.0,
                AlignX::Center,
                AlignY::Center,
            );
            primitive::glyphs(
                &card_g,
                Token::TEXT_SECONDARY,
                902,
                &mut out.primitives,
                &mut out.payloads,
            );

            let drawer_out = emit_drawer(
                node,
                &desc,
                &drawer,
                unbound_input::ScopeId::from_raw(node),
                &[],
                state,
            )
            .output;
            out.append_child_primitives(drawer_out);

            if open {
                let (hdr_g, _) = ctx.canvas.layout_text(
                    "Navigation Pane",
                    Rect::new(
                        panel.origin.x + 14.0,
                        panel.origin.y + 14.0,
                        (panel.size.x - 28.0).max(20.0),
                        22.0,
                    ),
                    13.0,
                    AlignX::Start,
                    AlignY::Center,
                );
                primitive::glyphs(
                    &hdr_g,
                    Token::TEXT_PRIMARY,
                    desc.z + 3,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                let nav_items = ["Overview", "Workspace", "Assets", "Settings"];
                for (idx, item) in nav_items.iter().enumerate() {
                    let row_r = Rect::new(
                        panel.origin.x + 10.0,
                        panel.origin.y + 46.0 + idx as f32 * 34.0,
                        (panel.size.x - 20.0).max(20.0),
                        28.0,
                    );
                    if row_r.max().y > panel.max().y - 8.0 {
                        break;
                    }
                    let row_fill = if idx == 0 {
                        Token::PRIMARY_SOFT
                    } else {
                        Token::SURFACE_RAISED
                    };
                    out.primitives
                        .push(primitive::surface(row_r, 4.0, row_fill, desc.z + 2));
                    let (ig, _) = ctx.canvas.layout_text(
                        item,
                        Rect::new(
                            row_r.origin.x + 10.0,
                            row_r.origin.y,
                            (row_r.size.x - 20.0).max(12.0),
                            row_r.size.y,
                        ),
                        12.0,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    primitive::glyphs(
                        &ig,
                        if idx == 0 {
                            Token::PRIMARY
                        } else {
                            Token::TEXT_PRIMARY
                        },
                        desc.z + 3,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
            out
        }

        WidgetCatalogId::SplitPane => {
            let horizontal = ctx.knob(0).round() < 0.5;
            let ratio = ctx.state.sandbox.split_pane_ratio.clamp(0.15, 0.85);
            let grip = if ctx.knob(2).round() < 0.5 {
                SplitGripStyle::Dots
            } else {
                SplitGripStyle::Pill
            };
            let show_div = ctx.knob_on(3);
            let state = ctx.canvas.control_state(node, false, false);
            let pane_stage = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                (stage.size.y - 38.0).max(80.0),
            );
            let desc = if horizontal {
                SplitPaneDesc::horizontal(pane_stage)
            } else {
                SplitPaneDesc::vertical(pane_stage)
            }
            .with_grip_style(grip)
            .with_divider(show_div);
            let split_state = SplitPaneState::new(ratio);
            let mut out =
                emit_split_pane_panes(&desc, &split_state, Token::SURFACE, Token::SURFACE_SUNKEN);
            let splitter = emit_split_pane(
                node,
                &desc,
                &split_state,
                state,
                SplitPaneTokens::standard(),
            );
            out.append_child_primitives(splitter);
            let layout = split_state.layout(&desc);
            let pct_first = (ratio * 100.0).round() as u32;
            let pct_second = 100_u32.saturating_sub(pct_first);
            let first_label = format!("First Pane ({pct_first}%)");
            let second_label = format!("Second Pane ({pct_second}%)");
            let (g_first, _) = ctx.canvas.layout_text(
                &first_label,
                Rect::new(
                    layout.first.origin.x + 12.0,
                    layout.first.origin.y + 12.0,
                    (layout.first.size.x - 24.0).max(20.0),
                    22.0,
                ),
                12.5,
                AlignX::Start,
                AlignY::Center,
            );
            let (g_second, _) = ctx.canvas.layout_text(
                &second_label,
                Rect::new(
                    layout.second.origin.x + 12.0,
                    layout.second.origin.y + 12.0,
                    (layout.second.size.x - 24.0).max(20.0),
                    22.0,
                ),
                12.5,
                AlignX::Start,
                AlignY::Center,
            );
            primitive::glyphs(
                &g_first,
                Token::TEXT_PRIMARY,
                desc.z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            primitive::glyphs(
                &g_second,
                Token::TEXT_PRIMARY,
                desc.z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }

        WidgetCatalogId::MultiSplit => {
            let count = ctx.knob(0).round().clamp(2.0, 4.0) as usize;
            let axis = if ctx.knob(1).round() < 0.5 {
                ScrollAxis::Horizontal
            } else {
                ScrollAxis::Vertical
            };
            let gutter = ctx.knob(2).clamp(4.0, 12.0);
            let state = ctx.canvas.control_state(node, false, false);
            let ms_stage = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                (stage.size.y - 38.0).max(80.0),
            );
            let desc = MultiSplitDesc::new(ms_stage, count)
                .axis(axis)
                .with_gutter_size(gutter);
            let weights = ctx.state.sandbox.multi_split_weights_for_count(count);
            let ms_state = MultiSplitState::from_weights(weights);
            let mut out = emit_multi_split(node, &desc, &ms_state, state);
            let names = ["Navigation", "Editor", "Preview", "Console"];
            for (idx, pr) in ms_state.pane_rects(&desc).into_iter().enumerate() {
                let (g, _) = ctx.canvas.layout_text(
                    names[idx],
                    Rect::new(
                        pr.origin.x + 10.0,
                        pr.origin.y + 10.0,
                        (pr.size.x - 20.0).max(16.0),
                        20.0,
                    ),
                    12.5,
                    AlignX::Start,
                    AlignY::Center,
                );
                primitive::glyphs(
                    &g,
                    Token::TEXT_PRIMARY,
                    704,
                    &mut out.primitives,
                    &mut out.payloads,
                );
                if pr.size.y > 48.0 {
                    let dim = format!("{:.0} × {:.0}px", pr.size.x, pr.size.y);
                    let (dg, _) = ctx.canvas.layout_text(
                        &dim,
                        Rect::new(
                            pr.origin.x + 10.0,
                            pr.origin.y + 32.0,
                            (pr.size.x - 20.0).max(16.0),
                            18.0,
                        ),
                        11.0,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    primitive::glyphs(
                        &dg,
                        Token::TEXT_SECONDARY,
                        704,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
            out
        }

        WidgetCatalogId::Dock => {
            let active_idx = ctx.state.sandbox.dock_active_tab.min(2);
            let split_right = ctx.state.sandbox.dock_split_right || ctx.knob_on(1);
            let dock_stage = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                (stage.size.y - 38.0).max(88.0),
            );
            let mut tree = DockTree::new(vec![
                DockTab::new(1, "Explorer"),
                DockTab::new(2, "Search"),
                DockTab::new(3, "Outline"),
            ]);
            // 先把激活标签索引写入根标签组，再执行右侧分屏拷贝，确保左半区高亮同步。
            if let Some(DockNode::Tabs { active, .. }) = tree.node_mut(0) {
                *active = active_idx;
            }
            if split_right {
                tree.insert(0, DockZone::Right, vec![DockTab::new(4, "Inspector")]);
            }
            let panes = tree.layout(dock_stage);
            let tokens = DockTokens::standard();
            let mut out = WidgetOutput::default();
            if let Some(pane) = panes.first() {
                out.append_child_primitives(emit_dock_pane(pane, tokens, 10));
                let tab_titles = ["Explorer", "Search", "Outline"];
                let tab_w = ((pane.rect.size.x - 12.0) / 3.0).clamp(58.0, 104.0);
                for (idx, title) in tab_titles.iter().enumerate() {
                    let tab_r = pane.tab_rect(idx, tab_w);
                    let tab_node = ctx.part(10 + idx as u16);
                    let tab_state = ctx.canvas.control_state(tab_node, false, idx == active_idx);
                    let (tg, _) =
                        ctx.canvas
                            .layout_text(title, tab_r, 12.0, AlignX::Center, AlignY::Center);
                    out.append_child_primitives(emit_dock_tab(
                        pane, idx, tab_w, tab_state, &tg, tokens, 11,
                    ));
                }
                let tab_lines: &[&str] = match active_idx {
                    0 => &[
                        "src/lib.rs — Crate root & exports",
                        "src/layout.rs — Flex & Grid solver",
                        "src/theme.rs — Fluent design tokens",
                    ],
                    1 => &[
                        "Query: \"emit_dock_pane\" (3 matches)",
                        "dock.rs:640  pub fn emit_dock_pane",
                        "showcase.rs:1006  emit_dock_pane(pane)",
                    ],
                    _ => &[
                        "struct DockTree",
                        "enum DockNode { Split, Tabs }",
                        "fn layout(&self, rect: Rect)",
                    ],
                };
                for (line_idx, text) in tab_lines.iter().enumerate() {
                    let y = pane.rect.origin.y + 46.0 + line_idx as f32 * 24.0;
                    if y + 18.0 > pane.rect.max().y - 8.0 {
                        break;
                    }
                    let (body, _) = ctx.canvas.layout_text(
                        text,
                        Rect::new(
                            pane.rect.origin.x + 14.0,
                            y,
                            (pane.rect.size.x - 28.0).max(20.0),
                            20.0,
                        ),
                        12.0,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    primitive::glyphs(
                        &body,
                        if line_idx == 0 {
                            Token::TEXT_PRIMARY
                        } else {
                            Token::TEXT_SECONDARY
                        },
                        12,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
            if let Some(pane2) = panes.get(1) {
                out.append_child_primitives(emit_dock_pane(pane2, tokens, 10));
                let tab_w2 = (pane2.rect.size.x - 12.0).clamp(64.0, 112.0);
                let tab_r = pane2.tab_rect(0, tab_w2);
                let (tg, _) = ctx.canvas.layout_text(
                    "Inspector",
                    tab_r,
                    12.0,
                    AlignX::Center,
                    AlignY::Center,
                );
                let t_state = ctx.canvas.control_state(ctx.part(20), false, true);
                // `pane2.tabs` 中 Inspector 位于索引 `0`（原代码误传 tab id `4` 导致返回空输出）。
                out.append_child_primitives(emit_dock_tab(
                    pane2, 0, tab_w2, t_state, &tg, tokens, 11,
                ));
                let props = ["Width: 50%", "Zone: Right", "Active: Inspector"];
                for (line_idx, text) in props.iter().enumerate() {
                    let y = pane2.rect.origin.y + 46.0 + line_idx as f32 * 24.0;
                    if y + 18.0 > pane2.rect.max().y - 8.0 {
                        break;
                    }
                    let (pg, _) = ctx.canvas.layout_text(
                        text,
                        Rect::new(
                            pane2.rect.origin.x + 14.0,
                            y,
                            (pane2.rect.size.x - 28.0).max(20.0),
                            20.0,
                        ),
                        12.0,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    primitive::glyphs(
                        &pg,
                        Token::TEXT_SECONDARY,
                        12,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
            out
        }

        WidgetCatalogId::BladeView => {
            let blades = ctx.knob(0).round().clamp(2.0, 4.0) as usize;
            let active = (ctx.knob(1).round().max(0.0) as usize) % blades;
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let bv_r = Rect::new(o.x, o.y, stage.size.x, stage.size.y.min(260.0));
            let desc = BladeViewDesc::new(bv_r)
                .with_blades(blades)
                .active(active)
                .disabled(disabled);
            let titles = ["Overview", "Settings", "Logs", "Metrics"];
            let body_lines: [&[&str]; 4] = [
                &["Cluster: East-1", "Nodes: 12 online", "Uptime: 99.98%"],
                &["Auto-scale: On", "Tier: Standard", "Region: Taipei"],
                &["14:20 Sync OK", "14:21 Cache hit", "14:22 Ready"],
                &["CPU: 24%", "Mem: 1.4 GB", "P99: 4.2 ms"],
            ];
            let mut glyphs = Vec::new();
            for (idx, title) in titles[..blades].iter().enumerate() {
                if let Some(hdr) = desc.header_rect(idx) {
                    let (g, _) = ctx.canvas.layout_text(
                        title,
                        Rect::new(
                            hdr.origin.x + 10.0,
                            hdr.origin.y,
                            (hdr.size.x - 20.0).max(16.0),
                            hdr.size.y,
                        ),
                        12.0,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    glyphs.extend(g);
                }
            }
            let mut out = emit_blade_view(node, &desc, state, &mut glyphs);
            for (idx, lines) in body_lines[..blades].iter().enumerate() {
                if let (Some(blade), Some(hdr)) = (desc.blade_rect(idx), desc.header_rect(idx)) {
                    let mut bg = Vec::new();
                    for (row_idx, text) in lines.iter().enumerate() {
                        let y = hdr.max().y + 12.0 + row_idx as f32 * 24.0;
                        if y + 18.0 > blade.max().y - 8.0 {
                            break;
                        }
                        let (lg, _) = ctx.canvas.layout_text(
                            text,
                            Rect::new(
                                blade.origin.x + 10.0,
                                y,
                                (blade.size.x - 20.0).max(16.0),
                                20.0,
                            ),
                            11.5,
                            AlignX::Start,
                            AlignY::Center,
                        );
                        bg.extend(lg);
                    }
                    primitive::glyphs(
                        &bg,
                        if disabled {
                            Token::TEXT_DISABLED
                        } else {
                            Token::TEXT_SECONDARY
                        },
                        desc.z + 3,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
            out
        }

        WidgetCatalogId::HeaderedContentControl => {
            let chrome = ctx.knob_on(0);
            let header_h = ctx.knob(1).clamp(24.0, 48.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, checked);
            let hc_r = Rect::new(o.x, o.y, stage.size.x.min(500.0), stage.size.y.min(200.0));
            let desc = HeaderedContentDesc::new(hc_r, "Appearance")
                .with_header_height(header_h)
                .with_chrome(chrome)
                .disabled(disabled);
            let hdr = desc.header_rect();
            let (mut glyphs, _) = ctx.canvas.layout_text(
                &desc.header,
                Rect::new(
                    hdr.origin.x + 14.0,
                    hdr.origin.y,
                    (hdr.size.x - 28.0).max(20.0),
                    hdr.size.y,
                ),
                13.0,
                AlignX::Start,
                AlignY::Center,
            );
            let mut out = emit_headered_content(node, &desc, state, &mut glyphs);
            let body_r = desc.content_rect();
            let rows = [
                "Theme Mode: System Default (Fluent Dark / Light)",
                "Accent Color: Sky Blue (#60CDFF)",
                "Density: Standard (48px row height)",
            ];
            let mut body_glyphs = Vec::new();
            for (idx, line) in rows.iter().enumerate() {
                let y = body_r.origin.y + 12.0 + idx as f32 * 26.0;
                if y + 18.0 > body_r.max().y - 8.0 {
                    break;
                }
                let (lg, _) = ctx.canvas.layout_text(
                    line,
                    Rect::new(
                        body_r.origin.x + 14.0,
                        y,
                        (body_r.size.x - 28.0).max(20.0),
                        20.0,
                    ),
                    12.0,
                    AlignX::Start,
                    AlignY::Center,
                );
                body_glyphs.extend(lg);
            }
            primitive::glyphs(
                &body_glyphs,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                desc.z + 3,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }

        WidgetCatalogId::Grid => {
            let row_gap = ctx.knob(0).clamp(0.0, 16.0);
            let col_gap = ctx.knob(1).clamp(0.0, 16.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = GridPanelDesc::new(stage)
                .with_rows(vec![
                    GridTrack::Pixel(38.0),
                    GridTrack::Star(1.0),
                    GridTrack::Pixel(34.0),
                ])
                .with_columns(vec![
                    GridTrack::Pixel(96.0),
                    GridTrack::Star(1.5),
                    GridTrack::Star(1.0),
                ])
                .with_spacing(row_gap, col_gap)
                .with_cells(vec![
                    GridCell::new(0, 0, 1, 3, "Header (col-span 3)"),
                    GridCell::new(1, 0, 2, 1, "Sidebar (2r)"),
                    GridCell::new(1, 1, 1, 1, "Workspace (1.5*)"),
                    GridCell::new(1, 2, 1, 1, "Inspector (1*)"),
                    GridCell::new(2, 1, 1, 2, "Status Bar (col-span 2)"),
                ]);
            emit_grid_panel_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::Canvas => {
            let ox = ctx.knob(0).clamp(0.0, 48.0);
            let oy = ctx.knob(1).clamp(0.0, 32.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let x1 = 16.0 + ox;
            let y1 = 14.0 + oy;
            let x2 = (148.0 + ox).min((stage.size.x - 132.0).max(20.0));
            let y2 = (56.0 + oy).min((stage.size.y - 58.0).max(20.0));
            let x3 = (268.0 + ox * 0.5).min((stage.size.x - 124.0).max(20.0));
            let y3 = (108.0 + oy * 0.5).min((stage.size.y - 54.0).max(20.0));
            let desc = CanvasPanelDesc::new(stage)
                .add_child(CanvasChild::new(
                    x1,
                    y1,
                    114.0,
                    44.0,
                    format!("A ({x1:.0}, {y1:.0})"),
                ))
                .add_child(CanvasChild::new(
                    x2,
                    y2,
                    120.0,
                    46.0,
                    format!("B ({x2:.0}, {y2:.0})"),
                ))
                .add_child(CanvasChild::new(
                    x3,
                    y3,
                    114.0,
                    44.0,
                    format!("C ({x3:.0}, {y3:.0})"),
                ));
            emit_canvas_panel_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::RelativePanel => {
            let padding = ctx.knob(0).clamp(4.0, 24.0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = RelativePanelDesc::new(stage)
                .with_padding(padding)
                .with_children(vec![
                    RelativeChild::new(104.0, 38.0, RelativeAnchor::TopLeft, 0.0, "Anchor (TL)"),
                    RelativeChild::new(118.0, 38.0, RelativeAnchor::RightOf(0), 10.0, "RightOf(0)"),
                    RelativeChild::new(232.0, 42.0, RelativeAnchor::Below(0), 10.0, "Below(0)"),
                    RelativeChild::new(112.0, 38.0, RelativeAnchor::AlignRight, 0.0, "AlignRight"),
                    RelativeChild::new(
                        148.0,
                        34.0,
                        RelativeAnchor::AlignBottom,
                        0.0,
                        "AlignBottom",
                    ),
                ]);
            emit_relative_panel_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::VariableSizedWrapGrid => {
            let item_sz = ctx.knob(0).clamp(36.0, 64.0);
            let max_cols = ctx.knob(1).round().clamp(2.0, 5.0) as usize;
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = VariableSizedWrapGridDesc::new(stage)
                .with_item_size(item_sz, item_sz)
                .with_max_columns(max_cols)
                .with_tiles(vec![
                    WrapGridTile::new(2, 1, "Hero 2x1"),
                    WrapGridTile::new(1, 2, "Tall 1x2"),
                    WrapGridTile::new(1, 1, "1x1"),
                    WrapGridTile::new(1, 1, "Stat"),
                    WrapGridTile::new(2, 1, "Chart 2x1"),
                    WrapGridTile::new(1, 1, "Log"),
                ]);
            emit_variable_sized_wrap_grid_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::Viewbox => {
            let stretch = match ctx.knob(0).round().clamp(0.0, 3.0) as usize {
                0 => ViewboxStretch::Uniform,
                1 => ViewboxStretch::UniformToFill,
                2 => ViewboxStretch::Fill,
                _ => ViewboxStretch::None,
            };
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = ViewboxDesc::new(stage, Vec2::new(160.0, 90.0))
                .with_stretch(stretch)
                .with_label("160x90 Content");
            emit_viewbox_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::ContentPresenter => {
            let px = ctx.knob(0).clamp(4.0, 32.0);
            let py = ctx.knob(1).clamp(4.0, 24.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = ContentPresenterDesc::new(stage, "Presented Content").with_padding(px, py);
            emit_content_presenter_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::TwoPaneView => {
            let pane1_len = ctx.knob(0).clamp(80.0, 200.0);
            let min_wide = ctx.knob(1).clamp(200.0, 600.0);
            let gap = ctx.knob(2).clamp(0.0, 16.0);
            let state = ctx.canvas.control_state(node, false, false);
            let desc = TwoPaneViewDesc::new(stage)
                .with_pane1_length(pane1_len)
                .with_min_wide_width(min_wide)
                .with_pane_gap(gap)
                .with_labels("Navigation (Pane 1)", "Detail Workspace (Pane 2)");
            emit_two_pane_view_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::UniformGrid => {
            let cols = ctx.knob(0).round().clamp(2.0, 4.0) as usize;
            let first_col = ctx.knob(1).round().clamp(0.0, (cols - 1) as f32) as usize;
            let spacing = ctx.knob(2).clamp(0.0, 16.0);
            let state = ctx.canvas.control_state(node, false, false);
            let items = vec![
                "Tile 1".to_owned(),
                "Tile 2".to_owned(),
                "Tile 3".to_owned(),
                "Tile 4".to_owned(),
                "Tile 5".to_owned(),
                "Tile 6".to_owned(),
            ];
            let desc = UniformGridDesc::new(stage, items)
                .with_grid(0, cols)
                .with_first_column(first_col)
                .with_spacing(spacing, spacing);
            emit_uniform_grid_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::ConstrainedBox => {
            let ratio = match ctx.knob(0).round().clamp(0.0, 2.0) as usize {
                0 => 1.0,
                1 => 16.0 / 9.0,
                _ => 4.0 / 3.0,
            };
            let scale = ctx.knob(1).clamp(0.5, 1.0);
            let state = ctx.canvas.control_state(node, false, false);
            let desc = ConstrainedBoxDesc::new(stage, ratio)
                .with_scale(scale, scale)
                .with_content_label("ConstrainedBox");
            emit_constrained_box_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::DockPanel => {
            let fill = ctx.knob_on(0);
            let spacing = ctx.knob(1).clamp(0.0, 16.0);
            let state = ctx.canvas.control_state(node, false, false);
            let desc = DockPanelDesc::new(
                stage,
                vec![
                    DockPanelItem::new(DockPanelEdge::Top, 36.0, "Top Toolbar"),
                    DockPanelItem::new(DockPanelEdge::Bottom, 28.0, "Bottom Status"),
                    DockPanelItem::new(DockPanelEdge::Left, 96.0, "Left Nav"),
                    DockPanelItem::new(DockPanelEdge::Right, 88.0, "Right Info"),
                    DockPanelItem::new(DockPanelEdge::Right, 72.0, "Center Fill"),
                ],
            )
            .with_last_child_fill(fill)
            .with_spacing(spacing, spacing);
            emit_dock_panel_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::SwitchPresenter => {
            let case_val = match ctx.knob(0).round().clamp(0.0, 3.0) as usize {
                0 => "Loading",
                1 => "Ready",
                2 => "Error",
                _ => "Other",
            };
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = SwitchPresenterDesc::new(
                stage,
                case_val,
                vec![
                    SwitchCase::new("Loading", "State: Loading assets..."),
                    SwitchCase::new("Ready", "State: Workspace Ready"),
                    SwitchCase::new("Error", "State: Failed to connect"),
                ],
            )
            .with_default_content("State: Default fallback");
            emit_switch_presenter_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::PropertySizer => {
            let orient = if ctx.knob(0).round() < 0.5 {
                SizerOrientation::Vertical
            } else {
                SizerOrientation::Horizontal
            };
            let val = ctx.knob(1).clamp(120.0, 360.0);
            let inverted = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, false, false);
            let frac = ((val - 120.0) / (360.0 - 120.0)).clamp(0.0, 1.0);
            let (bound_r, sizer_r, rest_r) = match orient {
                SizerOrientation::Vertical => {
                    let bw = (88.0 + frac * (stage.size.x - 188.0).max(20.0))
                        .min((stage.size.x - 72.0).max(40.0));
                    (
                        Rect::new(o.x, o.y, bw, stage.size.y),
                        Rect::new(o.x + bw, o.y, 12.0, stage.size.y),
                        Rect::new(
                            o.x + bw + 12.0,
                            o.y,
                            (stage.size.x - bw - 12.0).max(24.0),
                            stage.size.y,
                        ),
                    )
                }
                SizerOrientation::Horizontal => {
                    let bh = (44.0 + frac * (stage.size.y - 108.0).max(16.0))
                        .min((stage.size.y - 52.0).max(32.0));
                    (
                        Rect::new(o.x, o.y, stage.size.x, bh),
                        Rect::new(o.x, o.y + bh, stage.size.x, 12.0),
                        Rect::new(
                            o.x,
                            o.y + bh + 12.0,
                            stage.size.x,
                            (stage.size.y - bh - 12.0).max(24.0),
                        ),
                    )
                }
            };
            let desc = PropertySizerDesc::new(sizer_r)
                .with_orientation(orient)
                .with_range(val, 120.0, 360.0)
                .with_drag_inverted(inverted);
            let mut out = emit_property_sizer(node, &desc, state);
            out.primitives.push(primitive::outlined(
                bound_r,
                6.0,
                Token::PRIMARY_SOFT,
                Token::PRIMARY,
                1.0,
                0.0,
                700,
            ));
            out.primitives.push(primitive::outlined(
                rest_r,
                6.0,
                Token::SURFACE_SUNKEN,
                Token::CARD_BORDER,
                1.0,
                0.0,
                700,
            ));
            let bound_label = format!("Bound: {val:.0}px{}", if inverted { " (Inv)" } else { "" });
            let (bg, _) =
                ctx.canvas
                    .layout_text(&bound_label, bound_r, 12.0, AlignX::Center, AlignY::Center);
            primitive::glyphs(
                &bg,
                Token::PRIMARY,
                702,
                &mut out.primitives,
                &mut out.payloads,
            );
            let (rg, _) = ctx.canvas.layout_text(
                "Flexible Sibling",
                rest_r,
                12.0,
                AlignX::Center,
                AlignY::Center,
            );
            primitive::glyphs(
                &rg,
                Token::TEXT_SECONDARY,
                702,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }

        WidgetCatalogId::ContentSizer => {
            let orient = if ctx.knob(0).round() < 0.5 {
                SizerOrientation::Vertical
            } else {
                SizerOrientation::Horizontal
            };
            let target = ctx.knob(1).clamp(100.0, 320.0);
            let inverted = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, false, false);
            let frac = ((target - 100.0) / (320.0 - 100.0)).clamp(0.0, 1.0);
            let (target_r, sizer_r, rest_r) = match orient {
                SizerOrientation::Vertical => {
                    let tw = (88.0 + frac * (stage.size.x - 188.0).max(20.0))
                        .min((stage.size.x - 72.0).max(40.0));
                    (
                        Rect::new(o.x, o.y, tw, stage.size.y),
                        Rect::new(o.x + tw, o.y, 12.0, stage.size.y),
                        Rect::new(
                            o.x + tw + 12.0,
                            o.y,
                            (stage.size.x - tw - 12.0).max(24.0),
                            stage.size.y,
                        ),
                    )
                }
                SizerOrientation::Horizontal => {
                    let th = (44.0 + frac * (stage.size.y - 108.0).max(16.0))
                        .min((stage.size.y - 52.0).max(32.0));
                    (
                        Rect::new(o.x, o.y, stage.size.x, th),
                        Rect::new(o.x, o.y + th, stage.size.x, 12.0),
                        Rect::new(
                            o.x,
                            o.y + th + 12.0,
                            stage.size.x,
                            (stage.size.y - th - 12.0).max(24.0),
                        ),
                    )
                }
            };
            let desc = ContentSizerDesc::new(sizer_r)
                .with_orientation(orient)
                .with_extent_bounds(target, 100.0, 320.0)
                .with_drag_inverted(inverted);
            let mut out = emit_content_sizer(node, &desc, state);
            out.primitives.push(primitive::outlined(
                target_r,
                6.0,
                Token::CARD_BG,
                Token::PRIMARY,
                1.0,
                0.0,
                700,
            ));
            out.primitives.push(primitive::outlined(
                rest_r,
                6.0,
                Token::SURFACE_SUNKEN,
                Token::CARD_BORDER,
                1.0,
                0.0,
                700,
            ));
            let target_label = format!(
                "Target Content: {target:.0}px{}",
                if inverted { " (Inv)" } else { "" }
            );
            let (tg, _) = ctx.canvas.layout_text(
                &target_label,
                target_r,
                12.0,
                AlignX::Center,
                AlignY::Center,
            );
            primitive::glyphs(
                &tg,
                Token::TEXT_PRIMARY,
                702,
                &mut out.primitives,
                &mut out.payloads,
            );
            let (rg, _) = ctx.canvas.layout_text(
                "Remaining Area",
                rest_r,
                12.0,
                AlignX::Center,
                AlignY::Center,
            );
            primitive::glyphs(
                &rg,
                Token::TEXT_SECONDARY,
                702,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }

        WidgetCatalogId::WrapLayout => {
            let gap_x = ctx.knob(0).clamp(2.0, 16.0);
            let gap_y = ctx.knob(1).clamp(2.0, 16.0);
            let item_w = ctx.knob(2).clamp(56.0, 104.0);
            let state = ctx.canvas.control_state(node, false, false);
            let items = (1..=10).map(|i| format!("Chip {i:02}")).collect();
            let desc = WrapLayoutDesc::new(stage, items)
                .with_spacing(gap_x, gap_y)
                .with_item_size(item_w, 30.0);
            emit_wrap_layout_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::LayoutTransformControl => {
            let angle = ctx.knob(0).clamp(0.0, 45.0);
            let scale = ctx.knob(1).clamp(0.6, 1.2);
            let state = ctx.canvas.control_state(node, false, false);
            let desc = LayoutTransformControlDesc::new(stage, "Transformed")
                .with_angle(angle)
                .with_scale(scale, scale);
            emit_layout_transform_control_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::CanvasLayout => {
            let ox = ctx.knob(0).clamp(0.0, 48.0);
            let oy = ctx.knob(1).clamp(0.0, 32.0);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, false);
            let x1 = 14.0 + ox;
            let y1 = 14.0 + oy;
            let x2 = (146.0 + ox).min((stage.size.x - 128.0).max(20.0));
            let y2 = (56.0 + oy).min((stage.size.y - 56.0).max(20.0));
            let x3 = (264.0 + ox * 0.5).min((stage.size.x - 122.0).max(20.0));
            let y3 = (106.0 + oy * 0.5).min((stage.size.y - 54.0).max(20.0));
            let desc = CanvasLayoutDesc::new(
                stage,
                vec![
                    CanvasLayoutItem::new(x1, y1, 110.0, 42.0, format!("Item A ({x1:.0},{y1:.0})")),
                    CanvasLayoutItem::new(x2, y2, 118.0, 44.0, format!("Item B ({x2:.0},{y2:.0})")),
                    CanvasLayoutItem::new(x3, y3, 112.0, 42.0, format!("Item C ({x3:.0},{y3:.0})")),
                ],
            );
            emit_canvas_layout_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::AttachedShadow => {
            let blur = ctx.knob(0).clamp(4.0, 28.0);
            let radius = ctx.knob(1).clamp(0.0, 20.0);
            let state = ctx.canvas.control_state(node, false, false);
            // 留出外围边距，确保高模糊半径阴影完整呈现不被舞台边缘裁剪。
            let shadow_r = Rect::new(
                o.x + 28.0,
                o.y + 20.0,
                (stage.size.x - 56.0).max(80.0),
                (stage.size.y - 44.0).max(60.0),
            );
            let desc = AttachedShadowDesc::new(shadow_r, "AttachedShadow")
                .with_blur_radius(blur)
                .with_corner_radius(radius);
            emit_attached_shadow_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::DropShadowPanel => {
            let blur = ctx.knob(0).clamp(4.0, 28.0);
            let ox = ctx.knob(1).clamp(-12.0, 16.0);
            let oy = ctx.knob(2).clamp(0.0, 20.0);
            let state = ctx.canvas.control_state(node, false, false);
            let panel_r = Rect::new(
                o.x + 28.0,
                o.y + 18.0,
                (stage.size.x - 56.0).max(80.0),
                (stage.size.y - 46.0).max(60.0),
            );
            let desc = DropShadowPanelDesc::new(panel_r, "DropShadowPanel")
                .with_blur_radius(blur)
                .with_offset(ox, oy);
            emit_drop_shadow_panel_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::OpacityMaskView => {
            let opacity = ctx.knob(0).clamp(0.1, 1.0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = OpacityMaskViewDesc::new(stage, "Masked Surface").with_mask_opacity(opacity);
            emit_opacity_mask_view_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::DockLayout => {
            let fill = ctx.knob_on(0);
            let spacing = ctx.knob(1).clamp(0.0, 16.0);
            let state = ctx.canvas.control_state(node, false, false);
            let desc = DockLayoutDesc::new(stage)
                .with_last_child_fill(fill)
                .with_spacing(spacing)
                .with_items(vec![
                    DockLayoutItem::new(DockLayoutEdge::Top, 36.0, "Top Header"),
                    DockLayoutItem::new(DockLayoutEdge::Bottom, 28.0, "Bottom Bar"),
                    DockLayoutItem::new(DockLayoutEdge::Left, 96.0, "Left Sidebar"),
                    DockLayoutItem::new(DockLayoutEdge::Right, 88.0, "Right Panel"),
                    DockLayoutItem::new(DockLayoutEdge::Bottom, 52.0, "Center Fill"),
                ]);
            emit_dock_layout_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::UniformGridLayout => {
            let min_w = ctx.knob(0).clamp(56.0, 112.0);
            let spacing = ctx.knob(1).clamp(0.0, 16.0);
            let state = ctx.canvas.control_state(node, false, false);
            let items = (1..=8).map(|i| format!("Cell {i}")).collect();
            let desc = UniformGridLayoutDesc::new(stage)
                .with_items(items)
                .with_min_item_size(min_w, 44.0)
                .with_spacing(spacing, spacing);
            emit_uniform_grid_layout_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::CanvasView => {
            let grid_step = ctx.knob(0).clamp(12.0, 40.0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let x3 = (272.0_f32).min((stage.size.x - 116.0).max(24.0));
            let y3 = (104.0_f32).min((stage.size.y - 54.0).max(24.0));
            let desc = CanvasViewDesc::new(stage)
                .with_grid_step(grid_step)
                .with_items(vec![
                    CanvasViewItem::new(20.0, 16.0, 102.0, 42.0, "Node 1"),
                    CanvasViewItem::new(148.0, 48.0, 108.0, 46.0, "Node 2"),
                    CanvasViewItem::new(x3, y3, 104.0, 42.0, "Node 3"),
                ]);
            emit_canvas_view_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::FlipSide => {
            // 通过 `sandbox.toggles` 持久化翻转态，并与右侧 `Flipped` 旋钮异或联动。
            let flipped = checked ^ ctx.knob_on(0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, flipped);
            let desc = FlipSideDesc::new(
                stage,
                "Front Face — Click to flip",
                "Back Face — Click to return",
            )
            .with_flipped(flipped);
            emit_flip_side_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            })
        }

        WidgetCatalogId::SettingsCard => {
            if ctx.knob(3).round().clamp(0.0, 1.0) as usize == 1 {
                let disabled = ctx.knob_on(2);
                let preset_idx = ctx.knob(4).round().clamp(0.0, 4.0) as usize;
                let preset =
                    super::install_artifacts_sandbox::InstallArtifactsSandboxPreset::from_segment(
                        preset_idx,
                    );
                let simulate_uac_cancel = ctx.knob_on(5);
                super::install_artifacts_sandbox::render_install_artifacts_sandbox(
                    ctx,
                    id,
                    node,
                    stage,
                    preset,
                    simulate_uac_cancel,
                    disabled,
                );
                return true;
            }
            let click_enabled = ctx.knob_on(0);
            let show_icon = ctx.knob_on(1);
            let disabled = ctx.knob_on(2);
            let state = ctx.canvas.control_state(node, disabled, checked);
            let card_w = stage.size.x.min(520.0);
            let card_y = o.y + ((stage.size.y - SETTINGS_CARD_MIN_HEIGHT) * 0.35).max(0.0);
            let sc_r = Rect::new(o.x, card_y, card_w, SETTINGS_CARD_MIN_HEIGHT);
            let desc = SettingsCardDesc::new(sc_r, "Hardware Acceleration")
                .with_description("Use GPU rendering pipeline for Fluent materials and shadows")
                .with_icon(FluentIcon::Grid)
                .with_action_label(if checked { "Active" } else { "Enabled" })
                .click_enabled(click_enabled)
                .action_icon_visible(show_icon)
                .disabled(disabled);
            let mut text_ctx = ctx.canvas.text_ctx(1);
            shape_and_emit_settings_card(node, &desc, state, &mut text_ctx)
        }

        WidgetCatalogId::AspectRatioBox => {
            let (ratio, label) = match ctx.knob(0).round().clamp(0.0, 3.0) as usize {
                0 => (1.0, "1 : 1 AspectRatioBox"),
                1 => (4.0 / 3.0, "4 : 3 AspectRatioBox"),
                2 => (16.0 / 9.0, "16 : 9 AspectRatioBox"),
                _ => (21.0 / 9.0, "21 : 9 AspectRatioBox"),
            };
            let elevated = ctx.knob_on(1);
            let desc = AspectRatioBoxDesc {
                bounds: stage,
                ratio,
            };
            let fitted = desc.fit();
            let card = CardDesc::new(fitted).elevated(u8::from(elevated));
            let mut out = emit_card(&card, CardTokens::standard());
            let (g, _) =
                ctx.canvas
                    .layout_text(label, fitted, 13.0, AlignX::Center, AlignY::Center);
            primitive::glyphs(
                &g,
                Token::TEXT_PRIMARY,
                card.z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }

        WidgetCatalogId::Divider => {
            let horizontal = ctx.knob(0).round() < 0.5;
            let with_label = ctx.knob_on(1);
            let inset = ctx.knob(2).clamp(0.0, 32.0);
            let div_r = if horizontal {
                Rect::new(o.x, o.y + stage.size.y * 0.5 - 8.0, stage.size.x, 16.0)
            } else {
                Rect::new(o.x + stage.size.x * 0.5 - 8.0, o.y, 16.0, stage.size.y)
            };
            let mut desc = if horizontal {
                DividerDesc::horizontal(div_r)
            } else {
                DividerDesc::vertical(div_r)
            }
            .with_inset(inset);
            let glyphs = if with_label && horizontal {
                desc = desc.with_label("Section");
                let (g, _) =
                    ctx.canvas
                        .layout_text("Section", div_r, 12.0, AlignX::Center, AlignY::Center);
                g
            } else {
                Vec::new()
            };
            let mut out = emit_divider(&desc, &glyphs, 56.0, DividerTokens::standard());
            // 补充分隔线两侧的上下文块，直观呈现水平/垂直方向与缩进边距效果。
            let (first_r, second_r, first_txt, second_txt) = if horizontal {
                (
                    Rect::new(
                        o.x,
                        o.y + 8.0,
                        stage.size.x,
                        (div_r.origin.y - o.y - 16.0).max(24.0),
                    ),
                    Rect::new(
                        o.x,
                        div_r.max().y + 8.0,
                        stage.size.x,
                        (stage.max().y - div_r.max().y - 16.0).max(24.0),
                    ),
                    "Primary Section Content",
                    "Secondary Section Content",
                )
            } else {
                (
                    Rect::new(
                        o.x,
                        o.y + 8.0,
                        (div_r.origin.x - o.x - 12.0).max(40.0),
                        stage.size.y - 16.0,
                    ),
                    Rect::new(
                        div_r.max().x + 12.0,
                        o.y + 8.0,
                        (stage.max().x - div_r.max().x - 12.0).max(40.0),
                        stage.size.y - 16.0,
                    ),
                    "Left Column",
                    "Right Column",
                )
            };
            let (g1, _) =
                ctx.canvas
                    .layout_text(first_txt, first_r, 12.0, AlignX::Center, AlignY::Center);
            let (g2, _) =
                ctx.canvas
                    .layout_text(second_txt, second_r, 12.0, AlignX::Center, AlignY::Center);
            primitive::glyphs(
                &g1,
                Token::TEXT_SECONDARY,
                desc.z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            primitive::glyphs(
                &g2,
                Token::TEXT_SECONDARY,
                desc.z + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }

        WidgetCatalogId::NinePatch => {
            let patch = ctx.knob(0).clamp(8.0, 24.0);
            let show_grid = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, false, false);
            let np_w = stage.size.x.min(360.0);
            let np_h = stage.size.y.min(180.0);
            let np_r = Rect::new(
                o.x + (stage.size.x - np_w) * 0.5,
                o.y + (stage.size.y - np_h) * 0.5,
                np_w,
                np_h,
            );
            let desc = NinePatchDesc::new(np_r, Vec2::new(64.0, 64.0), 0, [patch; 4]);
            let mut out = emit_nine_patch(node, &desc, state);
            if show_grid {
                for (idx, cell) in desc.cells().iter().enumerate() {
                    let is_corner = matches!(idx, 0 | 2 | 6 | 8);
                    let is_center = idx == 4;
                    let fill = if is_corner {
                        Token::PRIMARY_SOFT
                    } else if is_center {
                        Token::SURFACE_RAISED
                    } else {
                        Token::SURFACE_SUNKEN
                    };
                    out.primitives.push(primitive::outlined(
                        *cell,
                        2.0,
                        fill,
                        Token::OUTLINE,
                        1.0,
                        0.0,
                        desc.z + 1,
                    ));
                }
            }
            out
        }

        WidgetCatalogId::EmptyState => {
            let show_action = ctx.knob_on(0);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let mut desc = EmptyStateDesc::new(stage, "No results found")
                .with_message("Try adjusting your search or filter criteria.");
            if show_action {
                desc = desc.with_action("Reset Filters");
            }
            let (mut glyphs, _) = ctx.canvas.layout_text(
                "No results found",
                desc.title_rect(),
                13.5,
                AlignX::Center,
                AlignY::Center,
            );
            let (mg, _) = ctx.canvas.layout_text(
                "Try adjusting your search or filter criteria.",
                desc.message_rect(),
                12.0,
                AlignX::Center,
                AlignY::Center,
            );
            glyphs.extend(mg);
            let mut out = emit_empty_state(node, &desc, &glyphs, state).output;
            if let Some(act_r) = desc.action_rect() {
                let (act_g, _) = ctx.canvas.layout_text(
                    "Reset Filters",
                    act_r,
                    12.0,
                    AlignX::Center,
                    AlignY::Center,
                );
                primitive::glyphs(
                    &act_g,
                    Token::ON_PRIMARY,
                    desc.z + 2,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            out
        }

        WidgetCatalogId::Watermark => {
            let opacity = ctx.knob(0).clamp(0.05, 0.45);
            let disabled = ctx.knob_on(1);
            let state = ctx.canvas.control_state(node, disabled, false);
            let wm_r = Rect::new(o.x, o.y, stage.size.x, stage.size.y);
            // 先绘制底层文档预览卡，再覆盖平铺水印，使透明度变化清晰可见。
            let card = CardDesc::new(wm_r);
            let mut out = emit_card(&card, CardTokens::standard());
            let doc_lines = [
                "Quarterly Architecture Review — Draft",
                "Prepared for Unbound UI Core Engineering",
                "Distribution restricted to internal reviewers only.",
            ];
            for (idx, line) in doc_lines.iter().enumerate() {
                let y = wm_r.origin.y + 20.0 + idx as f32 * 28.0;
                if y + 20.0 > wm_r.max().y - 12.0 {
                    break;
                }
                let (dg, _) = ctx.canvas.layout_text(
                    line,
                    Rect::new(
                        wm_r.origin.x + 20.0,
                        y,
                        (wm_r.size.x - 40.0).max(40.0),
                        22.0,
                    ),
                    if idx == 0 { 13.5 } else { 12.0 },
                    AlignX::Start,
                    AlignY::Center,
                );
                primitive::glyphs(
                    &dg,
                    if idx == 0 {
                        Token::TEXT_PRIMARY
                    } else {
                        Token::TEXT_SECONDARY
                    },
                    card.z + 1,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            let mut desc = WatermarkDesc::new(wm_r, "CONFIDENTIAL");
            desc.opacity = opacity;
            let mut glyphs = Vec::new();
            let cols = 3;
            let rows = 3;
            let cw = wm_r.width() / cols as f32;
            let ch = wm_r.height() / rows as f32;
            for r in 0..rows {
                for c in 0..cols {
                    let cell = Rect::new(
                        wm_r.origin.x + c as f32 * cw,
                        wm_r.origin.y + r as f32 * ch,
                        cw,
                        ch,
                    );
                    let (g, _) = ctx.canvas.layout_text(
                        "CONFIDENTIAL",
                        cell,
                        11.5,
                        AlignX::Center,
                        AlignY::Center,
                    );
                    glyphs.extend(g);
                }
            }
            out.append_child_primitives(emit_watermark(&desc, state, &glyphs));
            out
        }

        WidgetCatalogId::AppWindow => {
            let disabled = ctx.knob_on(0);
            let theme_idx = ctx.state.sandbox.app_window_theme_idx % 3;
            let caption_state = ctx.state.sandbox.app_window_caption_state;
            let nav_idx = ctx.state.sandbox.app_window_nav_idx % 3;
            let theme_label = match theme_idx {
                1 => "Acrylic Backdrop",
                2 => "Solid Surface",
                _ => "Mica Backdrop",
            };
            let caption_label = match caption_state {
                1 => "Minimized",
                2 => "Maximized",
                3 => "Close Requested",
                _ => "Normal",
            };
            let win_stage = Rect::new(
                stage.origin.x,
                stage.origin.y,
                stage.size.x,
                (stage.size.y - 38.0).max(96.0),
            );
            let subtitle = format!("{theme_label} · {caption_label}");
            let state = ctx.canvas.control_state(node, disabled, false);
            let desc = AppWindowDesc::new(win_stage, "Unbound Studio", &subtitle);
            let mut out = emit_app_window_with_shaper(node, &desc, state, |text, pos, size| {
                ctx.canvas.shape(text, pos, size)
            });
            // 在舞台客户区下方补充缩微侧栏 + 内容卡布局，实时反映导航项与窗口状态。
            let body_top = win_stage.origin.y + 62.0;
            let body_h = (win_stage.max().y - body_top - 12.0).max(0.0);
            if body_h >= 54.0 && win_stage.size.x >= 220.0 {
                let side_w = (win_stage.size.x * 0.28).clamp(84.0, 148.0);
                let side_r = Rect::new(win_stage.origin.x + 14.0, body_top, side_w, body_h);
                let main_r = Rect::new(
                    side_r.max().x + 10.0,
                    body_top,
                    (win_stage.max().x - side_r.max().x - 24.0).max(60.0),
                    body_h,
                );
                let bg = if disabled {
                    Token::CONTROL_DISABLED_BG
                } else if theme_idx == 2 {
                    Token::SURFACE
                } else {
                    Token::SURFACE_RAISED
                };
                let border = if disabled {
                    Token::CONTROL_DISABLED_BORDER
                } else {
                    Token::CARD_BORDER
                };
                out.primitives
                    .push(primitive::outlined(side_r, 6.0, bg, border, 1.0, 0.0, 105));
                out.primitives
                    .push(primitive::outlined(main_r, 6.0, bg, border, 1.0, 0.0, 105));
                let nav = ["Explorer", "Components", "Settings"];
                for (idx, item) in nav.iter().enumerate() {
                    let y = side_r.origin.y + 10.0 + idx as f32 * 24.0;
                    if y + 18.0 > side_r.max().y - 6.0 {
                        break;
                    }
                    let (ng, _) = ctx.canvas.layout_text(
                        item,
                        Rect::new(
                            side_r.origin.x + 10.0,
                            y,
                            (side_r.size.x - 20.0).max(16.0),
                            20.0,
                        ),
                        11.5,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    primitive::glyphs(
                        &ng,
                        if disabled {
                            Token::TEXT_DISABLED
                        } else if idx == nav_idx {
                            Token::PRIMARY
                        } else {
                            Token::TEXT_SECONDARY
                        },
                        106,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
                let panel_text = format!("{} · {} ({})", nav[nav_idx], theme_label, caption_label);
                let (mg, _) = ctx.canvas.layout_text(
                    &panel_text,
                    main_r,
                    12.0,
                    AlignX::Center,
                    AlignY::Center,
                );
                primitive::glyphs(
                    &mg,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::TEXT_PRIMARY
                    },
                    106,
                    &mut out.primitives,
                    &mut out.payloads,
                );
            }
            out
        }

        _ => return false,
    };

    ctx.canvas.widget_output(id, node, &output);
    emit_interactive_stage_controls(ctx, id, stage);
    true
}

/// 在主控件 `WidgetOutput` 之后叠加交互工具条、子热区与独立演示窗口直达按钮，确保 Z 序高于背景。
fn emit_interactive_stage_controls(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId, stage: Rect) {
    let locale = ctx.state.locale;
    let bar_y = stage.max().y - 32.0;
    match id {
        WidgetCatalogId::SplitPane => {
            let ratio = ctx.state.sandbox.split_pane_ratio;
            let presets = [
                (50u16, "30 / 70", 0.30_f32),
                (51, "50 / 50", 0.50),
                (52, "70 / 30", 0.70),
            ];
            for (idx, (part, label, val)) in presets.iter().enumerate() {
                let r = Rect::new(stage.origin.x + idx as f32 * 84.0, bar_y, 76.0, 28.0);
                let active = (ratio - val).abs() < 0.05;
                let node = ctx.part(*part);
                widgets::button(
                    ctx.canvas,
                    node,
                    r,
                    label,
                    if active {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Subtle
                    },
                    true,
                );
            }
        }
        WidgetCatalogId::MultiSplit => {
            let preset = ctx.state.sandbox.multi_split_preset % 4;
            let presets = [
                (60u16, "Equal"),
                (61, "Focus"),
                (62, "Left 55%"),
                (63, "Right 55%"),
            ];
            for (idx, (part, label)) in presets.iter().enumerate() {
                let r = Rect::new(stage.origin.x + idx as f32 * 86.0, bar_y, 80.0, 28.0);
                let node = ctx.part(*part);
                widgets::button(
                    ctx.canvas,
                    node,
                    r,
                    label,
                    if idx == preset {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Subtle
                    },
                    true,
                );
            }
        }
        WidgetCatalogId::Dock => {
            let active_idx = ctx.state.sandbox.dock_active_tab.min(2);
            let split_right = ctx.state.sandbox.dock_split_right || ctx.knob_on(1);
            let preview_zone = ctx.state.sandbox.dock_preview_zone % 4;

            // 注册 3 个标签点击热区（位于 Dock 面板顶栏）。
            let pane_w = if split_right {
                stage.size.x * 0.5
            } else {
                stage.size.x
            };
            let tab_w = ((pane_w - 12.0) / 3.0).clamp(58.0, 104.0);
            let tab_titles = ["Explorer", "Search", "Outline"];
            for (idx, title) in tab_titles.iter().enumerate() {
                let tab_r = Rect::new(
                    stage.origin.x + 6.0 + idx as f32 * tab_w,
                    stage.origin.y + 4.0,
                    tab_w - 2.0,
                    28.0,
                );
                ctx.control(10 + idx as u16, tab_r, Role::Tab, title, idx == active_idx);
            }

            // 底部控制条：停靠方向预览 + 分屏开关 + 启动独立 Dock 窗口主按钮。
            let zones = [(30u16, "L"), (31, "R"), (32, "B"), (33, "C")];
            let mut x = stage.origin.x;
            for (idx, (part, label)) in zones.iter().enumerate() {
                let r = Rect::new(x, bar_y, 30.0, 28.0);
                let node = ctx.part(*part);
                widgets::button(
                    ctx.canvas,
                    node,
                    r,
                    label,
                    if idx == preview_zone {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Subtle
                    },
                    true,
                );
                x += 34.0;
            }
            let split_r = Rect::new(x + 2.0, bar_y, 68.0, 28.0);
            let split_node = ctx.part(34);
            widgets::button(
                ctx.canvas,
                split_node,
                split_r,
                locale.demo_pick("Split", "分屏"),
                if split_right {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Subtle
                },
                true,
            );

            let launch_w = 188.0_f32.min((stage.max().x - split_r.max().x - 8.0).max(110.0));
            let launch_r = Rect::new(stage.max().x - launch_w, bar_y, launch_w, 28.0);
            let launch_node = ctx
                .part(COMPONENT_PART_LAUNCH_DEMO_BASE + StandaloneDemoKind::Docking.index() as u16);
            widgets::button(
                ctx.canvas,
                launch_node,
                launch_r,
                locale.demo_pick("Launch Docking Demo", "启动独立 Dock 窗口"),
                ButtonVariant::Primary,
                true,
            );
        }
        WidgetCatalogId::AppWindow => {
            let win_stage_h = (stage.size.y - 38.0).max(96.0);
            let body_top = stage.origin.y + 62.0;
            let body_h = (stage.origin.y + win_stage_h - body_top - 12.0).max(0.0);
            if body_h >= 54.0 && stage.size.x >= 220.0 {
                let side_w = (stage.size.x * 0.28).clamp(84.0, 148.0);
                let nav = ["Explorer", "Components", "Settings"];
                let nav_idx = ctx.state.sandbox.app_window_nav_idx % 3;
                for (idx, item) in nav.iter().enumerate() {
                    let y = body_top + 10.0 + idx as f32 * 24.0;
                    if y + 18.0 > body_top + body_h - 6.0 {
                        break;
                    }
                    let row_r = Rect::new(stage.origin.x + 18.0, y, (side_w - 8.0).max(40.0), 22.0);
                    ctx.control(40 + idx as u16, row_r, Role::Tab, item, idx == nav_idx);
                }
            }

            let theme_r = Rect::new(stage.origin.x, bar_y, 78.0, 28.0);
            let theme_node = ctx.part(43);
            widgets::button(
                ctx.canvas,
                theme_node,
                theme_r,
                locale.demo_pick("Theme", "材质"),
                ButtonVariant::Secondary,
                true,
            );
            let cap_btns = [(44u16, "Min"), (45, "Max"), (46, "Close")];
            let mut x = theme_r.max().x + 6.0;
            for (part, label) in cap_btns {
                let r = Rect::new(x, bar_y, 48.0, 28.0);
                let node = ctx.part(part);
                widgets::button(ctx.canvas, node, r, label, ButtonVariant::Secondary, true);
                x += 52.0;
            }
            let launch_w = 196.0_f32.min((stage.max().x - x - 4.0).max(110.0));
            let launch_r = Rect::new(stage.max().x - launch_w, bar_y, launch_w, 28.0);
            let launch_node = ctx.part(
                COMPONENT_PART_LAUNCH_DEMO_BASE + StandaloneDemoKind::MultiWindow.index() as u16,
            );
            widgets::button(
                ctx.canvas,
                launch_node,
                launch_r,
                locale.demo_pick("Launch Multi-Window Demo", "启动多窗口协作演示"),
                ButtonVariant::Primary,
                true,
            );
        }
        _ => {}
    }
}
