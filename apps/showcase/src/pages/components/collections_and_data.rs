//! `collections_and_data` 分类组件的真实交互示例、专属旋钮与 API 代码片段。
//! lang-allow: bilingual showcase labels and widget API snippets

use unbound_icons::FluentIcon;
use unbound_input::{HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::adaptive_grid_view::{
    AdaptiveGridViewDesc, emit_adaptive_grid_view_with_shaper,
};
use unbound_widgets::carousel::{CarouselDesc, emit_carousel};
use unbound_widgets::chart::{ChartDesc, ChartSeries, ChartState, emit_chart};
use unbound_widgets::chart_wasdk::{ChartWasdkDesc, emit_chart_wasdk_with_shaper};
use unbound_widgets::data_grid::{DataGridDesc, emit_data_grid};
use unbound_widgets::data_table_panel::{
    DataTableColumn, DataTablePanelDesc, emit_data_table_panel_with_shaper,
};
use unbound_widgets::excel_column_filter_table::{
    ExcelColumnFilterTableDesc, ExcelFilterColumn, emit_excel_column_filter_table_with_shaper,
};
use unbound_widgets::generic_data_table::{
    DataColumnSpec, GenericDataTableDesc, GenericDataTableState, SortDirection,
    emit_generic_data_table,
};
use unbound_widgets::grid_view::{GridViewDesc, emit_grid_view};
use unbound_widgets::headered_items_control::{
    HeaderedItemsControlDesc, emit_headered_items_control_with_shaper,
};
use unbound_widgets::headered_tree_view::{
    HeaderedTreeItem, HeaderedTreeViewDesc, emit_headered_tree_view_with_shaper,
};
use unbound_widgets::items_control::{ItemsControlDesc, emit_items_control_with_shaper};
use unbound_widgets::items_repeater::{ItemsRepeaterDesc, emit_items_repeater_with_shaper};
use unbound_widgets::items_view::{ItemsViewDesc, emit_items_view};
use unbound_widgets::list_box::{ListBoxDesc, emit_list_box};
use unbound_widgets::livecharts_suite::{
    LiveChartKind, LiveChartsSuiteDesc, emit_livecharts_suite_with_shaper,
};
use unbound_widgets::masonry::{MasonryDesc, MasonryItem, emit_masonry, layout_masonry};
use unbound_widgets::orbit_view::{OrbitViewDesc, emit_orbit_view};
use unbound_widgets::pipeline_view::{
    PipelineStageItem, PipelineStageStatus, PipelineViewDesc, emit_pipeline_view,
};
use unbound_widgets::primitive::glyphs as push_glyphs;
use unbound_widgets::semantic_zoom::{
    SemanticZoomDesc, SemanticZoomView, emit_semantic_zoom_with_shaper,
};
use unbound_widgets::staggered_layout::{
    StaggeredLayoutDesc, StaggeredLayoutItem, emit_staggered_layout_with_shaper,
};
use unbound_widgets::table::{ColumnSpec, SortDir, TableDesc, TableRow, TableState, emit_table};
use unbound_widgets::table_view_wasdk::{TableViewWasdkDesc, emit_table_view_wasdk_with_shaper};
use unbound_widgets::timeline::{TimelineDesc, TimelineItem, emit_timeline};
use unbound_widgets::tree_table::{
    TREE_TABLE_HEADER_HEIGHT, TREE_TABLE_ROW_HEIGHT, TreeTableDesc, TreeTableRow, TreeTableState,
    emit_tree_table_with_glyphs,
};
use unbound_widgets::tree_view::{
    TreeRowIcon, TreeRowOptions, TreeViewDensity, TreeViewDesc, TreeViewRow, TreeViewState,
    TreeViewTokens, emit_tree_background, emit_tree_row_divider, emit_tree_row_with_icon,
    emit_tree_row_with_options, emit_tree_scrollbar,
};
use unbound_widgets::virtual_masonry::{
    VirtualMasonryDesc, VirtualMasonryState, emit_virtual_masonry,
};
use unbound_widgets::virtual_views::{VirtualRowTokens, emit_virtual_row};
use unbound_widgets::{Severity, WidgetCatalogId, WidgetOutput};
use unbound_world::virtualize::TreeRow;

use crate::canvas::{AlignX, AlignY};
use crate::pages::{DemoCtx, KnobSpec};

// ----------------------------------------------------------------------------
// 专属属性旋钮定义（每个旋钮均在 `render` 中 100% 驱动真实 `Desc` / `State`）
// ----------------------------------------------------------------------------

const KNOBS_LIST_VIEW: &[KnobSpec] = &[
    KnobSpec::segmented("Density", &["Comfort", "Normal", "Dense"], 1),
    KnobSpec::slider("Items", 4.0, 8.0, 1.0, 6.0, ""),
    KnobSpec::toggle("Highlight Selected", true),
];

const KNOBS_GRID_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Columns", 2.0, 4.0, 1.0, 3.0, ""),
    KnobSpec::slider("Gap", 4.0, 16.0, 2.0, 8.0, "px"),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_LIST_BOX: &[KnobSpec] = &[
    KnobSpec::segmented("Density", &["Comfort", "Normal", "Dense"], 1),
    KnobSpec::segmented("Selection", &["Single", "None"], 0),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_ITEMS_VIEW: &[KnobSpec] = &[
    KnobSpec::segmented("Mode", &["List", "Grid"], 1),
    KnobSpec::slider("Columns", 2.0, 4.0, 1.0, 3.0, ""),
    KnobSpec::slider("Items", 4.0, 9.0, 1.0, 6.0, ""),
];

const KNOBS_TREE_VIEW: &[KnobSpec] = &[
    KnobSpec::segmented("Density", &["Compact", "Standard"], 1),
    KnobSpec::toggle("Indent Guides", true),
    KnobSpec::toggle("Nav Pane Style", false),
    KnobSpec::toggle("Expand Subfolders", true),
];

const KNOBS_TREE_TABLE: &[KnobSpec] = &[
    KnobSpec::toggle("Expand Children", true),
    KnobSpec::segmented("Sort", &["None", "Asc", "Desc"], 0),
    KnobSpec::slider("Corner radius", 0.0, 12.0, 2.0, 4.0, "px"),
];

const KNOBS_TABLE: &[KnobSpec] = &[
    KnobSpec::toggle("Striped", true),
    KnobSpec::toggle("Bordered", true),
    KnobSpec::segmented("Sort", &["None", "Asc", "Desc"], 0),
    KnobSpec::slider("Row Height", 28.0, 44.0, 4.0, 36.0, "px"),
];

const KNOBS_DATA_GRID: &[KnobSpec] = &[
    KnobSpec::toggle("Editing", false),
    KnobSpec::slider("Active Row", 1.0, 5.0, 1.0, 2.0, ""),
    KnobSpec::slider("Active Col", 0.0, 3.0, 1.0, 1.0, ""),
];

const KNOBS_GENERIC_DATA_TABLE: &[KnobSpec] = &[
    KnobSpec::toggle("Summary Footer", true),
    KnobSpec::segmented("Sort", &["None", "Asc", "Desc"], 0),
    KnobSpec::slider("Row Height", 28.0, 40.0, 2.0, 34.0, "px"),
];

const KNOBS_MASONRY: &[KnobSpec] = &[
    KnobSpec::slider("Columns", 2.0, 4.0, 1.0, 3.0, ""),
    KnobSpec::slider("Gap", 4.0, 16.0, 2.0, 8.0, "px"),
    KnobSpec::toggle("Show Frame", true),
];

const KNOBS_VIRTUAL_MASONRY: &[KnobSpec] = &[
    KnobSpec::slider("Columns", 2.0, 4.0, 1.0, 3.0, ""),
    KnobSpec::slider("Gap", 6.0, 18.0, 2.0, 10.0, "px"),
    KnobSpec::slider("Items", 12.0, 48.0, 6.0, 24.0, ""),
];

const KNOBS_FLIP_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Slides", 2.0, 5.0, 1.0, 4.0, ""),
    KnobSpec::slider("Active Slide", 0.0, 4.0, 1.0, 0.0, ""),
];

const KNOBS_CHART: &[KnobSpec] = &[
    KnobSpec::segmented("Series", &["Line", "Area", "Bar"], 0),
    KnobSpec::toggle("Grid", true),
    KnobSpec::slider("Divisions", 2.0, 8.0, 1.0, 4.0, ""),
    KnobSpec::toggle("Crosshair", true),
];

const KNOBS_TIMELINE: &[KnobSpec] = &[
    KnobSpec::slider("Events", 2.0, 4.0, 1.0, 4.0, ""),
    KnobSpec::toggle("Include Warning", false),
];

const KNOBS_ORBIT_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Nodes", 3.0, 10.0, 1.0, 6.0, ""),
    KnobSpec::toggle("Disabled", false),
];

const KNOBS_PIPELINE_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Pass Load", 0.2, 2.0, 0.2, 0.8, "ms"),
    KnobSpec::toggle("Error State", false),
    KnobSpec::toggle("Logs Expanded", true),
];

const KNOBS_ITEMS_CONTROL: &[KnobSpec] = &[KnobSpec::slider("Items", 2.0, 6.0, 1.0, 5.0, "")];

const KNOBS_ITEMS_REPEATER: &[KnobSpec] = &[
    KnobSpec::slider("Items", 2.0, 6.0, 1.0, 5.0, ""),
    KnobSpec::slider("Spacing", 0.0, 14.0, 2.0, 6.0, "px"),
];

const KNOBS_SEMANTIC_ZOOM: &[KnobSpec] = &[
    KnobSpec::segmented("View", &["ZoomedIn", "ZoomedOut"], 0),
    KnobSpec::slider("Items", 2.0, 6.0, 1.0, 5.0, ""),
];

const KNOBS_TABLE_VIEW_WASDK: &[KnobSpec] = &[
    KnobSpec::slider("Selected Row", 0.0, 5.0, 1.0, 1.0, ""),
    KnobSpec::segmented("Sort", &["None", "Asc", "Desc"], 0),
];

const KNOBS_CHART_WASDK: &[KnobSpec] = &[
    KnobSpec::slider("Peak Scale", 0.3, 1.0, 0.1, 0.9, ""),
    KnobSpec::slider("Points", 4.0, 10.0, 1.0, 8.0, ""),
];

const KNOBS_HEADERED_ITEMS_CONTROL: &[KnobSpec] = &[
    KnobSpec::toggle("Chrome", true),
    KnobSpec::slider("Items", 2.0, 6.0, 1.0, 5.0, ""),
];

const KNOBS_HEADERED_TREE_VIEW: &[KnobSpec] = &[
    KnobSpec::toggle("Chrome", true),
    KnobSpec::toggle("Expanded", true),
];

const KNOBS_STAGGERED_LAYOUT: &[KnobSpec] = &[
    KnobSpec::slider("Column Width", 80.0, 150.0, 10.0, 120.0, "px"),
    KnobSpec::slider("Gap", 4.0, 16.0, 2.0, 8.0, "px"),
];

const KNOBS_DATA_TABLE_PANEL: &[KnobSpec] = &[
    KnobSpec::slider("Col 1 Weight", 0.5, 2.5, 0.25, 1.5, "x"),
    KnobSpec::slider("Rows", 3.0, 7.0, 1.0, 6.0, ""),
];

const KNOBS_ADAPTIVE_GRID_VIEW: &[KnobSpec] = &[
    KnobSpec::slider("Desired Width", 72.0, 144.0, 8.0, 104.0, "px"),
    KnobSpec::slider("Item Height", 36.0, 60.0, 4.0, 48.0, "px"),
    KnobSpec::slider("Spacing", 4.0, 14.0, 2.0, 8.0, "px"),
];

const KNOBS_EXCEL_COLUMN_FILTER_TABLE: &[KnobSpec] = &[
    KnobSpec::segmented("Sort", &["None", "Asc", "Desc"], 1),
    KnobSpec::toggle("Active Only", false),
];

const KNOBS_LIVE_CHARTS_SUITE: &[KnobSpec] = &[
    KnobSpec::segmented("Chart Kind", &["Cartesian", "Polar", "Pie"], 0),
    KnobSpec::slider("Peak Scale", 0.4, 1.0, 0.1, 0.85, ""),
];

/// 返回该分类下各组件的专属属性旋钮；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn knobs_for(id: WidgetCatalogId) -> Option<&'static [KnobSpec]> {
    match id {
        WidgetCatalogId::ListView => Some(KNOBS_LIST_VIEW),
        WidgetCatalogId::GridView => Some(KNOBS_GRID_VIEW),
        WidgetCatalogId::ListBox => Some(KNOBS_LIST_BOX),
        WidgetCatalogId::ItemsView => Some(KNOBS_ITEMS_VIEW),
        WidgetCatalogId::TreeView => Some(KNOBS_TREE_VIEW),
        WidgetCatalogId::TreeTable => Some(KNOBS_TREE_TABLE),
        WidgetCatalogId::Table => Some(KNOBS_TABLE),
        WidgetCatalogId::DataGrid => Some(KNOBS_DATA_GRID),
        WidgetCatalogId::GenericDataTable => Some(KNOBS_GENERIC_DATA_TABLE),
        WidgetCatalogId::Masonry => Some(KNOBS_MASONRY),
        WidgetCatalogId::VirtualMasonry => Some(KNOBS_VIRTUAL_MASONRY),
        WidgetCatalogId::FlipView => Some(KNOBS_FLIP_VIEW),
        WidgetCatalogId::Chart => Some(KNOBS_CHART),
        WidgetCatalogId::Timeline => Some(KNOBS_TIMELINE),
        WidgetCatalogId::OrbitView => Some(KNOBS_ORBIT_VIEW),
        WidgetCatalogId::PipelineView => Some(KNOBS_PIPELINE_VIEW),
        WidgetCatalogId::ItemsControl => Some(KNOBS_ITEMS_CONTROL),
        WidgetCatalogId::ItemsRepeater => Some(KNOBS_ITEMS_REPEATER),
        WidgetCatalogId::SemanticZoom => Some(KNOBS_SEMANTIC_ZOOM),
        WidgetCatalogId::TableViewWasdk => Some(KNOBS_TABLE_VIEW_WASDK),
        WidgetCatalogId::ChartWasdk => Some(KNOBS_CHART_WASDK),
        WidgetCatalogId::HeaderedItemsControl => Some(KNOBS_HEADERED_ITEMS_CONTROL),
        WidgetCatalogId::HeaderedTreeView => Some(KNOBS_HEADERED_TREE_VIEW),
        WidgetCatalogId::StaggeredLayout => Some(KNOBS_STAGGERED_LAYOUT),
        WidgetCatalogId::DataTablePanel => Some(KNOBS_DATA_TABLE_PANEL),
        WidgetCatalogId::AdaptiveGridView => Some(KNOBS_ADAPTIVE_GRID_VIEW),
        WidgetCatalogId::ExcelColumnFilterTable => Some(KNOBS_EXCEL_COLUMN_FILTER_TABLE),
        WidgetCatalogId::LiveChartsSuite => Some(KNOBS_LIVE_CHARTS_SUITE),
        _ => None,
    }
}

/// 返回该分类下各组件的真实 API 示例代码；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn code_for(id: WidgetCatalogId) -> Option<&'static str> {
    match id {
        WidgetCatalogId::ListView => Some(
            "let out = emit_virtual_row(\n    row_rect,\n    &glyphs,\n    selected,\n    hovered,\n    VirtualRowTokens::standard(),\n    100,\n);",
        ),
        WidgetCatalogId::GridView => Some(
            "let mut desc = GridViewDesc::new(rect, 3, 3).selected(0).disabled(false);\ndesc.gap = 8.0;\nlet out = emit_grid_view(node, &desc, state, &mut cell_glyphs);",
        ),
        WidgetCatalogId::ListBox => Some(
            "let desc = ListBoxDesc::new(rect, [\"Backlog\", \"Triaged\", \"In Progress\", \"Code Review\"])\n    .with_row_height(34.0)\n    .selected(0);\nlet out = emit_list_box(node, &desc, state, &mut glyphs);",
        ),
        WidgetCatalogId::ItemsView => Some(
            "let desc = ItemsViewDesc::new(rect, 6).grid(3).selected(0);\nlet out = emit_items_view(node, &desc, state, &mut item_glyphs);",
        ),
        WidgetCatalogId::TreeView => Some(
            "let desc = TreeViewDesc::new(rect)\n    .with_density(TreeViewDensity::Standard)\n    .with_indent_guides(true);\nlet out = emit_tree_row_with_icon(&desc, &row, TreeRowIcon::fluent(FluentIcon::FolderOpen), selected, state, &glyphs, TreeViewTokens::standard());",
        ),
        WidgetCatalogId::TreeTable => Some(
            "let desc = TreeTableDesc::new(rect, cols).with_rows(rows);\nlet mut s = TreeTableState::new();\ns.toggle_expand(0);\nlet out = emit_tree_table_with_glyphs(node, &desc, &s, state, &glyphs);",
        ),
        WidgetCatalogId::Table => Some(
            "let mut desc = TableDesc::new(rect, vec![ColumnSpec::new(\"Crate\", 180.0), ColumnSpec::new(\"Binary\", 100.0).right_aligned()]);\ndesc.striped = true;\ndesc.show_border = true;\nlet out = emit_table(node, &desc, &table_state, &rows, &header_glyphs, state);",
        ),
        WidgetCatalogId::DataGrid => Some(
            "let mut desc = DataGridDesc::new(rect, (2, 1), false)\n    .with_columns(cols)\n    .with_cells(cells);\ndesc.header_height = Some(34.0);\ndesc.row_height = Some(38.0);\ndesc.gutter_width = 18.0;\nlet out = emit_data_grid(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::GenericDataTable => Some(
            "let desc = GenericDataTableDesc::new(rect, cols, 6)\n    .with_rows(rows)\n    .with_summary(\"6 assets · 13.4 MB VRAM\")\n    .with_footer(true);\nlet out = emit_generic_data_table(node, &desc, &dt_state, state, &glyphs);",
        ),
        WidgetCatalogId::Masonry => Some(
            "let mut desc = MasonryDesc::new(rect, 3, items);\ndesc.gap = 8.0;\nlet out = emit_masonry(node, &desc, state);",
        ),
        WidgetCatalogId::VirtualMasonry => Some(
            "let desc = VirtualMasonryDesc::new(rect, 3).gap(10.0).item_count(24);\nlet out = emit_virtual_masonry(node, &desc, &vm_state, state);",
        ),
        WidgetCatalogId::FlipView => Some(
            "let desc = CarouselDesc::new(rect, 4, active);\nlet out = emit_carousel(node, &desc, state, &label_glyphs);",
        ),
        WidgetCatalogId::Chart => Some(
            "let mut desc = ChartDesc::new(rect).with_series(vec![ChartSeries::line(points, Token::PRIMARY)]);\ndesc.show_grid = true;\ndesc.divisions = 4;\nlet mut cs = ChartState::new();\ncs.hover(desc.map_point(peak));\nlet out = emit_chart(node, &desc, &cs, &tooltip_glyphs, state).output;",
        ),
        WidgetCatalogId::Timeline => Some(
            "let desc = TimelineDesc::new(rect, items);\nlet out = emit_timeline(node, &desc, state, &label_glyphs);",
        ),
        WidgetCatalogId::OrbitView => Some(
            "let desc = OrbitViewDesc::new(rect).with_nodes(6).selected(0);\nlet out = emit_orbit_view(node, &desc, state, &mut label_glyphs);",
        ),
        WidgetCatalogId::PipelineView => Some(
            "let desc = PipelineViewDesc::new(rect, stages).with_selected_stage(Some(2));\nlet out = emit_pipeline_view(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::ItemsControl => Some(
            "let desc = ItemsControlDesc::new(rect, items);\nlet out = emit_items_control_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::ItemsRepeater => Some(
            "let desc = ItemsRepeaterDesc::new(rect, items).with_spacing(6.0);\nlet out = emit_items_repeater_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::SemanticZoom => Some(
            "let desc = SemanticZoomDesc::new(rect, \"A — Core Modules\", items).with_view(SemanticZoomView::ZoomedIn);\nlet out = emit_semantic_zoom_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::TableViewWasdk => Some(
            "let desc = TableViewWasdkDesc::new(rect, cols, rows).with_selected_row(1);\nlet out = emit_table_view_wasdk_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::ChartWasdk => Some(
            "let desc = ChartWasdkDesc::new(rect, \"GPU Frame Throughput\", values);\nlet out = emit_chart_wasdk_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::HeaderedItemsControl => Some(
            "let desc = HeaderedItemsControlDesc::new(rect, \"Active Build Targets\", items).with_chrome(true);\nlet out = emit_headered_items_control_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::HeaderedTreeView => Some(
            "let desc = HeaderedTreeViewDesc::new(rect, \"Workspace Explorer\", items).with_chrome(true);\nlet out = emit_headered_tree_view_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::StaggeredLayout => Some(
            "let desc = StaggeredLayoutDesc::new(rect, items)\n    .with_desired_column_width(120.0)\n    .with_spacing(8.0, 8.0);\nlet out = emit_staggered_layout_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::DataTablePanel => Some(
            "let desc = DataTablePanelDesc::new(rect, cols, rows);\nlet out = emit_data_table_panel_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::AdaptiveGridView => Some(
            "let desc = AdaptiveGridViewDesc::new(rect, items)\n    .with_desired_width(104.0)\n    .with_item_height(48.0)\n    .with_spacing(8.0);\nlet out = emit_adaptive_grid_view_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::ExcelColumnFilterTable => Some(
            "let desc = ExcelColumnFilterTableDesc::new(rect)\n    .with_columns(vec![ExcelFilterColumn::new(\"Service\").with_sort_order(1), ExcelFilterColumn::new(\"Status\").with_filtered(false)])\n    .with_rows(rows);\nlet out = emit_excel_column_filter_table_with_shaper(node, &desc, state, shaper);",
        ),
        WidgetCatalogId::LiveChartsSuite => Some(
            "let desc = LiveChartsSuiteDesc::new(rect, LiveChartKind::Cartesian)\n    .with_values(values)\n    .with_crosshair_label(\"Peak 77% · 8 pts\");\nlet out = emit_livecharts_suite_with_shaper(node, &desc, state, shaper);",
        ),
        _ => None,
    }
}

/// 渲染该分类下组件的真实交互舞台；已处理返回 `true`，否则返回 `false` 走默认回退。
pub fn render(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> bool {
    if knobs_for(id).is_none() {
        return false;
    }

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
        rect.origin.x + 24.0,
        rect.origin.y + 42.0,
        (rect.size.x - 48.0).max(40.0),
        (rect.size.y - 66.0).max(40.0),
    );
    ctx.state.sandbox.set_stage_rect(id, stage);

    let node = ctx.part(1);
    let selected_idx = ctx.state.sandbox.get_selected(id);
    let mut state = ctx.canvas.control_state(node, false, false);
    let o = stage.origin;

    let mut out = match id {
        WidgetCatalogId::ListView => {
            let density = ctx.knob(0).round().clamp(0.0, 2.0) as usize;
            let row_h = match density {
                0 => 44.0,
                1 => 36.0,
                _ => 28.0,
            };
            let count = (ctx.knob(1).round() as usize).clamp(4, 8);
            let highlight_selected = ctx.knob_on(2);
            let max_visible = ((stage.size.y / row_h).floor() as usize).max(1);
            let visible_count = count.min(max_visible);
            let list_h = row_h * visible_count as f32;
            let list_rect = Rect::new(o.x, o.y, stage.size.x.min(480.0), list_h);
            let mut combined = WidgetOutput::default();
            let rows_data = [
                ("Shader Pipeline", "1.42 ms"),
                ("Glyph Atlas", "2.8 MB"),
                ("Hit Tree Cache", "12,480 nodes"),
                ("Virtual Fenwick", "O(log n)"),
                ("Input Router", "240 Hz"),
                ("Scene Collector", "842 draws"),
                ("Text Shaper", "HarfBuzz"),
                ("Frame Pacer", "120 FPS"),
            ];
            let active_row = selected_idx % visible_count;
            for (idx, (label, meta)) in rows_data.iter().take(visible_count).enumerate() {
                let row_r = Rect::new(
                    list_rect.origin.x,
                    list_rect.origin.y + idx as f32 * row_h,
                    list_rect.size.x,
                    row_h,
                );
                let row_node = ctx.part(1000 + idx as u16);
                let is_selected = highlight_selected && active_row == idx;
                let is_hovered = ctx.canvas.hovered(row_node);
                let (mut g, _) = ctx.canvas.layout_text(
                    label,
                    Rect::new(
                        row_r.origin.x + 14.0,
                        row_r.origin.y,
                        (row_r.size.x - 130.0).max(40.0),
                        row_h,
                    ),
                    13.0,
                    AlignX::Start,
                    AlignY::Center,
                );
                let (meta_g, _) = ctx.canvas.layout_text(
                    meta,
                    Rect::new(row_r.max().x - 116.0, row_r.origin.y, 102.0, row_h),
                    11.5,
                    AlignX::End,
                    AlignY::Center,
                );
                g.extend(meta_g);
                let row_out = emit_virtual_row(
                    row_r,
                    &g,
                    is_selected,
                    is_hovered,
                    VirtualRowTokens::standard(),
                    100 + idx as u16,
                );
                combined.sub_hits.push(HitRegion::new(
                    row_node,
                    HitLayer::Flow,
                    120 + idx as u32,
                    row_r,
                ));
                combined.append_child_primitives(row_out);
            }
            combined.hit = Some(HitRegion::new(node, HitLayer::Flow, 0, list_rect));
            combined
        }
        WidgetCatalogId::GridView => {
            let cols = (ctx.knob(0).round() as usize).clamp(2, 4);
            let gap = ctx.knob(1).clamp(4.0, 16.0);
            let disabled = ctx.knob_on(2);
            state.disabled = disabled;
            let gv_r = Rect::new(o.x, o.y, stage.size.x.min(520.0), stage.size.y.min(248.0));
            let rows = 3usize;
            let total = cols * rows;
            let hovered_cell = (0..total).find(|&i| ctx.canvas.hovered(ctx.part(1000 + i as u16)));
            let mut desc = GridViewDesc::new(gv_r, cols, rows)
                .selected(selected_idx % total)
                .disabled(disabled);
            desc.hovered = hovered_cell;
            desc.gap = gap;
            let tile_names = [
                "Albedo",
                "Normal",
                "Roughness",
                "Metallic",
                "AO Map",
                "Emissive",
                "Height",
                "Lightmap",
                "Env HDR",
                "LUT 3D",
                "Noise",
                "Mask",
            ];
            let mut glyphs = Vec::new();
            let mut sub_hits = Vec::with_capacity(total);
            for index in 0..desc.cell_count() {
                if let Some(cell) = desc.cell_rect(index) {
                    let label = tile_names[index % tile_names.len()];
                    let (q, _) =
                        ctx.canvas
                            .layout_text(label, cell, 12.5, AlignX::Center, AlignY::Center);
                    glyphs.extend(q);
                    if !disabled {
                        sub_hits.push(HitRegion::new(
                            ctx.part(1000 + index as u16),
                            HitLayer::Flow,
                            u32::from(desc.z) + 5,
                            cell,
                        ));
                    }
                }
            }
            let mut gv_out = emit_grid_view(node, &desc, state, &mut glyphs);
            gv_out.sub_hits.extend(sub_hits);
            gv_out
        }
        WidgetCatalogId::ListBox => {
            let density = ctx.knob(0).round().clamp(0.0, 2.0) as usize;
            let row_h = match density {
                0 => 40.0,
                1 => 34.0,
                _ => 26.0,
            };
            let allow_selection = ctx.knob(1).round() as usize == 0;
            let disabled = ctx.knob_on(2);
            state.disabled = disabled;
            let items = [
                "Backlog",
                "Triaged",
                "In Progress",
                "Code Review",
                "QA Verified",
                "Shipped",
            ];
            let lb_r = Rect::new(
                o.x,
                o.y,
                stage.size.x.min(360.0),
                (row_h * items.len() as f32).min(stage.size.y),
            );
            let hovered_row =
                (0..items.len()).find(|&i| ctx.canvas.hovered(ctx.part(1000 + i as u16)));
            let mut desc = ListBoxDesc::new(lb_r, items)
                .with_row_height(row_h)
                .disabled(disabled);
            desc.selected = allow_selection.then_some(selected_idx % items.len());
            desc.hovered = hovered_row;
            let mut glyphs = Vec::new();
            let mut sub_hits = Vec::with_capacity(items.len());
            for (index, item) in desc.items.iter().enumerate() {
                if let Some(row) = desc.row_rect(index) {
                    let text_r = Rect::new(
                        row.origin.x + 14.0,
                        row.origin.y,
                        (row.size.x - 24.0).max(1.0),
                        row.size.y,
                    );
                    let (q, _) =
                        ctx.canvas
                            .layout_text(item, text_r, 13.0, AlignX::Start, AlignY::Center);
                    glyphs.extend(q);
                    if !disabled {
                        sub_hits.push(HitRegion::new(
                            ctx.part(1000 + index as u16),
                            HitLayer::Flow,
                            u32::from(desc.z) + 5,
                            row,
                        ));
                    }
                }
            }
            let mut lb_out = emit_list_box(node, &desc, state, &mut glyphs);
            lb_out.sub_hits.extend(sub_hits);
            lb_out
        }
        WidgetCatalogId::ItemsView => {
            let is_grid = ctx.knob(0).round() as usize == 1;
            let cols = (ctx.knob(1).round() as usize).clamp(2, 4);
            let count = (ctx.knob(2).round() as usize).clamp(4, 9);
            let iv_r = Rect::new(o.x, o.y, stage.size.x.min(520.0), stage.size.y.min(256.0));
            let base = ItemsViewDesc::new(iv_r, count).selected(selected_idx % count);
            let desc = if is_grid { base.grid(cols) } else { base };
            let labels = [
                "Shaders", "Textures", "Meshes", "Fonts", "Icons", "Audio", "Scenes", "Prefabs",
                "Scripts",
            ];
            let mut glyphs = Vec::new();
            let mut sub_hits = Vec::with_capacity(count);
            for index in 0..desc.items {
                if let Some(item) = desc.item_rect(index) {
                    let lbl = labels[index % labels.len()];
                    let text_r = if is_grid {
                        item
                    } else {
                        Rect::new(
                            item.origin.x + 12.0,
                            item.origin.y,
                            (item.size.x - 24.0).max(1.0),
                            item.size.y,
                        )
                    };
                    let align_x = if is_grid {
                        AlignX::Center
                    } else {
                        AlignX::Start
                    };
                    let (q, _) = ctx
                        .canvas
                        .layout_text(lbl, text_r, 12.0, align_x, AlignY::Center);
                    glyphs.extend(q);
                    sub_hits.push(HitRegion::new(
                        ctx.part(1000 + index as u16),
                        HitLayer::Flow,
                        u32::from(desc.z) + 5,
                        item,
                    ));
                }
            }
            let mut iv_out = emit_items_view(node, &desc, state, &mut glyphs);
            iv_out.sub_hits.extend(sub_hits);
            iv_out
        }
        WidgetCatalogId::TreeView => {
            let density = if ctx.knob(0).round() as usize == 0 {
                TreeViewDensity::Compact
            } else {
                TreeViewDensity::Standard
            };
            let guides = ctx.knob_on(1);
            let nav_pane = ctx.knob_on(2);
            let expand_subfolders = ctx.knob_on(3);
            let tv_r = Rect::new(o.x, o.y, stage.size.x.min(440.0), stage.size.y.min(336.0));
            let desc = TreeViewDesc::new(tv_r)
                .with_density(density)
                .with_navigation_pane(nav_pane)
                .with_indent_guides(guides);
            let tokens = if nav_pane {
                TreeViewTokens::navigation_pane()
            } else {
                TreeViewTokens::standard()
            };
            let rh = desc.row_height;
            let mut entries: Vec<(TreeRow, &str, TreeRowIcon, Option<FluentIcon>)> = vec![
                (
                    TreeRow::new(1, 0, true).with_expanded(true),
                    "src/",
                    TreeRowIcon::fluent(FluentIcon::FolderOpen),
                    None,
                ),
                (
                    TreeRow::new(2, 1, true).with_expanded(expand_subfolders),
                    "render/",
                    TreeRowIcon::fluent(if expand_subfolders {
                        FluentIcon::FolderOpen
                    } else {
                        FluentIcon::Folder
                    }),
                    None,
                ),
            ];
            if expand_subfolders {
                entries.push((
                    TreeRow::new(3, 2, false),
                    "pipeline.rs",
                    TreeRowIcon::fluent(FluentIcon::Documents),
                    Some(FluentIcon::Pin),
                ));
                entries.push((
                    TreeRow::new(4, 2, false),
                    "atlas.rs",
                    TreeRowIcon::fluent(FluentIcon::Documents),
                    None,
                ));
            }
            entries.push((
                TreeRow::new(5, 1, true).with_expanded(expand_subfolders),
                "widgets/",
                TreeRowIcon::fluent(if expand_subfolders {
                    FluentIcon::FolderOpen
                } else {
                    FluentIcon::Folder
                }),
                None,
            ));
            if expand_subfolders {
                entries.push((
                    TreeRow::new(6, 2, false),
                    "table.rs",
                    TreeRowIcon::fluent(FluentIcon::Documents),
                    None,
                ));
                entries.push((
                    TreeRow::new(7, 2, false),
                    "tree_view.rs",
                    TreeRowIcon::fluent(FluentIcon::Documents),
                    None,
                ));
            }
            entries.push((
                TreeRow::new(8, 0, false),
                "Cargo.toml",
                TreeRowIcon::fluent(FluentIcon::Documents),
                None,
            ));

            let max_rows = ((tv_r.size.y / rh).floor() as usize).max(1);
            let visible_len = entries.len().min(max_rows);
            let active_row = selected_idx % visible_len;
            let mut tree_out = emit_tree_background(&desc, tokens);
            let mut divider_row = None;
            for (idx, (trow, label, icon, trailing)) in entries.iter().take(visible_len).enumerate()
            {
                let row_rect = Rect::new(
                    tv_r.origin.x,
                    tv_r.origin.y + idx as f32 * rh,
                    tv_r.size.x,
                    rh,
                );
                let tv_row = TreeViewRow {
                    row: *trow,
                    item: idx,
                    rect: row_rect,
                };
                if trow.id == 8 {
                    divider_row = Some(tv_row);
                }
                let row_node = ctx.part(1000 + idx as u16);
                let row_state = ctx.canvas.control_state(row_node, false, active_row == idx);
                let text_x = row_rect.origin.x + 32.0 + f32::from(trow.depth) * desc.indent;
                let (g, _) = ctx.canvas.layout_text(
                    label,
                    Rect::new(
                        text_x,
                        row_rect.origin.y,
                        (row_rect.max().x - text_x - 32.0).max(20.0),
                        rh,
                    ),
                    13.0,
                    AlignX::Start,
                    AlignY::Center,
                );
                let is_sel = active_row == idx;
                let row_out = if trailing.is_some() {
                    emit_tree_row_with_options(
                        &desc,
                        &tv_row,
                        icon.clone(),
                        TreeRowOptions::new().with_trailing_icon(*trailing),
                        is_sel,
                        row_state,
                        &g,
                        tokens,
                    )
                } else {
                    emit_tree_row_with_icon(
                        &desc,
                        &tv_row,
                        icon.clone(),
                        is_sel,
                        row_state,
                        &g,
                        tokens,
                    )
                };
                tree_out.sub_hits.push(HitRegion::new(
                    row_node,
                    HitLayer::Flow,
                    u32::from(desc.z) + 5,
                    row_rect,
                ));
                tree_out.append_child_primitives(row_out);
            }
            if let Some(div_row) = divider_row {
                tree_out.append_child_primitives(emit_tree_row_divider(&desc, &div_row, tokens));
            }
            let tree_state = TreeViewState::new(rh);
            let sb = emit_tree_scrollbar(node, &desc, &tree_state, state).output;
            tree_out.append_child_primitives(sb);
            tree_out.hit = Some(HitRegion::new(node, HitLayer::Flow, 0, tv_r));
            tree_out
        }
        WidgetCatalogId::TreeTable => {
            let expand_children = ctx.knob_on(0);
            let sort_mode = ctx.knob(1).round().clamp(0.0, 2.0) as usize;
            let radius = ctx.knob(2).clamp(0.0, 12.0);
            // `emit_tree_table_with_glyphs` 固定输出 4 行可见槽位，按精确表头+4 行高度贴合避免留白。
            let ideal_h = TREE_TABLE_HEADER_HEIGHT + TREE_TABLE_ROW_HEIGHT * 4.0 + 2.0;
            let tt_r = Rect::new(o.x, o.y, stage.size.x.min(560.0), ideal_h.min(stage.size.y));
            let col0_w = (tt_r.size.x * 0.48).max(140.0);
            let col1_w = (tt_r.size.x * 0.28).max(96.0);
            let col2_w = (tt_r.size.x - col0_w - col1_w).max(80.0);

            let mut children = vec![
                TreeTableRow {
                    id: 1,
                    depth: 1,
                    has_children: false,
                    cells: vec![
                        "pipeline.rs".to_owned(),
                        "Rust Source".to_owned(),
                        "38.2 KB".to_owned(),
                    ],
                },
                TreeTableRow {
                    id: 2,
                    depth: 1,
                    has_children: false,
                    cells: vec![
                        "layout.rs".to_owned(),
                        "Rust Source".to_owned(),
                        "24.8 KB".to_owned(),
                    ],
                },
                TreeTableRow {
                    id: 3,
                    depth: 1,
                    has_children: false,
                    cells: vec![
                        "widgets.rs".to_owned(),
                        "Rust Source".to_owned(),
                        "23.4 KB".to_owned(),
                    ],
                },
            ];
            match sort_mode {
                1 => children.sort_by(|a, b| a.cells[0].cmp(&b.cells[0])),
                2 => children.sort_by(|a, b| b.cells[0].cmp(&a.cells[0])),
                _ => {}
            }

            let mut rows = vec![TreeTableRow {
                id: 0,
                depth: 0,
                has_children: true,
                cells: vec![
                    "src/".to_owned(),
                    "Directory".to_owned(),
                    "86.4 KB".to_owned(),
                ],
            }];
            if expand_children {
                rows.extend(children);
            } else {
                rows.push(TreeTableRow {
                    id: 4,
                    depth: 0,
                    has_children: true,
                    cells: vec![
                        "assets/".to_owned(),
                        "Directory".to_owned(),
                        "14.2 MB".to_owned(),
                    ],
                });
            }

            let mut desc = TreeTableDesc::new(
                tt_r,
                vec![
                    ColumnSpec::new("Name", col0_w),
                    ColumnSpec::new("Kind", col1_w),
                    ColumnSpec::new("Size", col2_w).right_aligned(),
                ],
            )
            .with_rows(rows);
            desc.radius = radius;

            let mut s = TreeTableState::new();
            if expand_children {
                s.toggle_expand(0);
            }
            s.sort_column = match sort_mode {
                1 => Some((0, SortDir::Ascending)),
                2 => Some((0, SortDir::Descending)),
                _ => None,
            };
            let visible_count = desc.rows.len().min(4);
            let active_row_id = desc.rows[selected_idx % visible_count].id;
            s.selected = Some(active_row_id);

            let header_h = TREE_TABLE_HEADER_HEIGHT.min(tt_r.height());
            let body_h = (tt_r.height() - header_h).max(0.0);
            let row_h = TREE_TABLE_ROW_HEIGHT.min(body_h / 4.0);
            let mut glyphs = Vec::new();
            let header_label_0 = match sort_mode {
                1 => "Name ▲",
                2 => "Name ▼",
                _ => "Name",
            };
            let col_xs = [
                tt_r.origin.x,
                tt_r.origin.x + col0_w,
                tt_r.origin.x + col0_w + col1_w,
            ];
            let col_ws = [col0_w, col1_w, col2_w];
            let header_titles = [header_label_0, "Kind", "Size"];
            for c_idx in 0..3 {
                let align_x = if c_idx == 2 {
                    AlignX::End
                } else {
                    AlignX::Start
                };
                let hr = Rect::new(
                    col_xs[c_idx] + 12.0,
                    tt_r.origin.y,
                    (col_ws[c_idx] - 24.0).max(1.0),
                    header_h,
                );
                let (q, _) =
                    ctx.canvas
                        .layout_text(header_titles[c_idx], hr, 12.0, align_x, AlignY::Center);
                glyphs.extend(q);
            }
            let mut sub_hits = Vec::with_capacity(visible_count);
            for (row_idx, row) in desc.rows.iter().take(4).enumerate() {
                let ry = tt_r.origin.y + header_h + row_idx as f32 * row_h;
                let indent = 24.0 + row.depth as f32 * 16.0;
                for (c_idx, cell) in row.cells.iter().take(3).enumerate() {
                    let left_pad = if c_idx == 0 { indent } else { 12.0 };
                    let align_x = if c_idx == 2 {
                        AlignX::End
                    } else {
                        AlignX::Start
                    };
                    let cr = Rect::new(
                        col_xs[c_idx] + left_pad,
                        ry,
                        (col_ws[c_idx] - left_pad - 12.0).max(1.0),
                        row_h,
                    );
                    let (q, _) = ctx
                        .canvas
                        .layout_text(cell, cr, 12.0, align_x, AlignY::Center);
                    glyphs.extend(q);
                }
                sub_hits.push(HitRegion::new(
                    ctx.part(1000 + row_idx as u16),
                    HitLayer::Flow,
                    708,
                    Rect::new(tt_r.origin.x, ry, tt_r.width(), row_h),
                ));
            }
            let mut tt_out = emit_tree_table_with_glyphs(node, &desc, &s, state, &glyphs);
            tt_out.sub_hits.extend(sub_hits);
            tt_out
        }
        WidgetCatalogId::Table => {
            let striped = ctx.knob_on(0);
            let bordered = ctx.knob_on(1);
            let sort_mode = ctx.knob(2).round().clamp(0.0, 2.0) as usize;
            let row_h = ctx.knob(3).clamp(28.0, 44.0);
            let mut row_data = [
                ("unbound-gpu", "Render", "Stable", "412 KB"),
                ("unbound-widgets", "UI Kit", "Active", "628 KB"),
                ("unbound-text", "Typography", "Stable", "284 KB"),
                ("unbound-layout", "Layout", "Stable", "146 KB"),
                ("unbound-input", "Input", "Stable", "118 KB"),
                ("unbound-theme", "Design", "Stable", "94 KB"),
                ("unbound-anim", "Motion", "Beta", "108 KB"),
            ];
            match sort_mode {
                1 => row_data.sort_by(|a, b| a.0.cmp(b.0)),
                2 => row_data.sort_by(|a, b| b.0.cmp(a.0)),
                _ => {}
            }
            let header_h = 34.0;
            let max_rows = (((stage.size.y - header_h) / row_h).floor() as usize).max(1);
            let visible_rows = row_data.len().min(max_rows);
            let tbl_r = Rect::new(
                o.x,
                o.y,
                stage.size.x.min(580.0),
                (header_h + row_h * visible_rows as f32).min(stage.size.y),
            );
            let col_w = [
                (tbl_r.size.x * 0.36).max(120.0),
                (tbl_r.size.x * 0.24).max(80.0),
                (tbl_r.size.x * 0.20).max(68.0),
                0.0,
            ];
            let col3_w = (tbl_r.size.x - col_w[0] - col_w[1] - col_w[2]).max(72.0);
            let col_widths = [col_w[0], col_w[1], col_w[2], col3_w];
            let mut desc = TableDesc::new(
                tbl_r,
                vec![
                    ColumnSpec::new("Crate", col_widths[0]),
                    ColumnSpec::new("Owner", col_widths[1]),
                    ColumnSpec::new("Status", col_widths[2]),
                    ColumnSpec::new("Binary", col_widths[3]).right_aligned(),
                ],
            )
            .with_label("Workspace Crates");
            desc.header_height = header_h;
            desc.striped = striped;
            desc.show_border = bordered;
            desc.row_height = row_h;

            let mut table_state = TableState::new();
            table_state.select_row(selected_idx % visible_rows);
            let col_xs = [
                tbl_r.origin.x,
                tbl_r.origin.x + col_widths[0],
                tbl_r.origin.x + col_widths[0] + col_widths[1],
                tbl_r.origin.x + col_widths[0] + col_widths[1] + col_widths[2],
            ];

            let mut row_glyphs = Vec::with_capacity(visible_rows);
            for (idx, (crate_name, owner, status, size)) in
                row_data.iter().take(visible_rows).enumerate()
            {
                let ry = tbl_r.origin.y + header_h + idx as f32 * row_h;
                let cells = [*crate_name, *owner, *status, *size];
                let mut g = Vec::new();
                for c_idx in 0..4 {
                    let align_x = if c_idx == 3 {
                        AlignX::End
                    } else {
                        AlignX::Start
                    };
                    let cr = Rect::new(
                        col_xs[c_idx] + 12.0,
                        ry,
                        (col_widths[c_idx] - 24.0).max(1.0),
                        row_h,
                    );
                    let (q, _) =
                        ctx.canvas
                            .layout_text(cells[c_idx], cr, 12.0, align_x, AlignY::Center);
                    g.extend(q);
                }
                row_glyphs.push(g);
            }
            let rows: Vec<TableRow<'_>> = row_glyphs
                .iter()
                .enumerate()
                .map(|(index, glyphs)| TableRow { index, glyphs })
                .collect();

            let hdr0 = match sort_mode {
                1 => "Crate ▲",
                2 => "Crate ▼",
                _ => "Crate",
            };
            let hdr_titles = [hdr0, "Owner", "Status", "Binary"];
            let mut hdr_g = Vec::new();
            for c_idx in 0..4 {
                let align_x = if c_idx == 3 {
                    AlignX::End
                } else {
                    AlignX::Start
                };
                let hr = Rect::new(
                    col_xs[c_idx] + 12.0,
                    tbl_r.origin.y,
                    (col_widths[c_idx] - 24.0).max(1.0),
                    header_h,
                );
                let (q, _) =
                    ctx.canvas
                        .layout_text(hdr_titles[c_idx], hr, 12.0, align_x, AlignY::Center);
                hdr_g.extend(q);
            }
            emit_table(node, &desc, &table_state, &rows, &hdr_g, state)
        }
        WidgetCatalogId::DataGrid => {
            let editing = ctx.knob_on(0);
            let active_row = (ctx.knob(1).round() as usize).clamp(1, 5);
            let active_col = (ctx.knob(2).round() as usize).min(3);
            let header_h = 34.0;
            let row_h = 38.0;
            let total_rows = 6usize; // 1 表头 + 5 数据行
            let dg_h = (header_h + row_h * (total_rows - 1) as f32).min(stage.size.y);
            let dg_r = Rect::new(o.x, o.y, stage.size.x.min(580.0), dg_h);
            let gutter_w = 18.0;
            let body_w = (dg_r.size.x - gutter_w).max(200.0);
            let col_widths = [body_w * 0.32, body_w * 0.22, body_w * 0.23, body_w * 0.23];
            let columns = vec![
                ColumnSpec::new("Service", col_widths[0]),
                ColumnSpec::new("Region", col_widths[1]),
                ColumnSpec::new("P99 Latency", col_widths[2]).right_aligned(),
                ColumnSpec::new("Throughput", col_widths[3]).right_aligned(),
            ];
            let cells: Vec<Vec<String>> = [
                ["Service", "Region", "P99 Latency", "Throughput"],
                ["auth-edge", "us-west-2", "4.2 ms", "18.4k/s"],
                ["billing-api", "eu-central", "11.8 ms", "6.2k/s"],
                ["asset-cdn", "ap-east-1", "2.9 ms", "42.1k/s"],
                ["search-idx", "us-east-1", "8.6 ms", "14.7k/s"],
                ["telemetry", "ap-east-1", "6.1 ms", "29.3k/s"],
            ]
            .into_iter()
            .map(|r| r.into_iter().map(str::to_owned).collect())
            .collect();

            let mut desc = DataGridDesc::new(dg_r, (active_row, active_col), editing)
                .with_columns(columns)
                .with_cells(cells);
            desc.gutter_width = gutter_w;
            desc.header_height = Some(header_h);
            desc.row_height = Some(row_h);
            // 始终以聚焦态绘制，确保右侧 Active Row / Active Col 旋钮立即高亮当前激活单元格。
            state.focused = true;

            let mut glyphs = Vec::new();
            for (r, row) in desc.cells.iter().enumerate() {
                for (c, txt) in row.iter().enumerate() {
                    let cell = desc.cell_rect(r, c);
                    let align_x = if c >= 2 { AlignX::End } else { AlignX::Start };
                    let text_r = Rect::new(
                        cell.origin.x + 10.0,
                        cell.origin.y,
                        (cell.size.x - 20.0).max(1.0),
                        cell.size.y,
                    );
                    let display = if editing && r == active_row && c == active_col {
                        format!("{txt}|")
                    } else {
                        txt.clone()
                    };
                    let (q, _) =
                        ctx.canvas
                            .layout_text(&display, text_r, 12.0, align_x, AlignY::Center);
                    glyphs.extend(q);
                }
            }
            emit_data_grid(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::GenericDataTable => {
            let show_footer = ctx.knob_on(0);
            let sort_mode = ctx.knob(1).round().clamp(0.0, 2.0) as usize;
            let row_h = ctx.knob(2).clamp(28.0, 40.0);

            let mut sample_rows = [
                ["shader_uber.spv", "SPIR-V", "1", "128 KB"],
                ["material_pbr.mat", "Material", "—", "64 KB"],
                ["env_studio.ktx2", "BC6H", "8", "4.2 MB"],
                ["atlas_glyphs.r8", "R8Unorm", "1", "2.0 MB"],
                ["mesh_hero.glb", "glTF 2.0", "—", "6.8 MB"],
                ["lut_aces.cube", "3D LUT", "1", "256 KB"],
            ];
            match sort_mode {
                1 => sample_rows.sort_by(|a, b| a[0].cmp(b[0])),
                2 => sample_rows.sort_by(|a, b| b[0].cmp(a[0])),
                _ => {}
            }

            let footer_h = if show_footer { 28.0 } else { 0.0 };
            let header_h = 33.0;
            let max_slots =
                (((stage.size.y - header_h - footer_h - 4.0) / row_h).floor() as usize).max(1);
            let visible_slots = sample_rows.len().min(max_slots);
            let dt_h = (header_h + visible_slots as f32 * row_h + footer_h + 2.0).min(stage.size.y);
            let dt_r = Rect::new(o.x, o.y, stage.size.x.min(580.0), dt_h);

            let col0_title = match sort_mode {
                1 => "Asset Name ▲",
                2 => "Asset Name ▼",
                _ => "Asset Name",
            };
            let cols = vec![
                DataColumnSpec::new("asset", col0_title, (dt_r.size.x * 0.42).max(120.0)),
                DataColumnSpec::new("format", "Format", (dt_r.size.x * 0.22).max(68.0)),
                DataColumnSpec::new("mips", "Mipmaps", (dt_r.size.x * 0.16).max(56.0)),
                DataColumnSpec::new("size", "VRAM", (dt_r.size.x * 0.20).max(68.0)),
            ];
            let rows_owned: Vec<Vec<String>> = sample_rows
                .iter()
                .take(visible_slots)
                .map(|r| r.iter().map(|s| (*s).to_owned()).collect())
                .collect();
            let mut desc = GenericDataTableDesc::new(dt_r, cols, visible_slots)
                .with_rows(rows_owned)
                .with_summary(format!("{visible_slots} assets · 13.4 MB VRAM"))
                .with_footer(show_footer);
            desc.row_height = row_h;

            let mut dt_state = GenericDataTableState::new();
            dt_state.selected_rows = vec![selected_idx % visible_slots];
            dt_state.sort_column = match sort_mode {
                1 => Some((0, SortDirection::Ascending)),
                2 => Some((0, SortDirection::Descending)),
                _ => None,
            };

            let col_widths = desc.effective_column_widths(dt_r.size.x);
            let mut glyphs = Vec::new();
            let mut hx = dt_r.origin.x;
            for (c_idx, (col, &cw)) in desc.columns.iter().zip(col_widths.iter()).enumerate() {
                let align_x = if c_idx >= 2 {
                    AlignX::End
                } else {
                    AlignX::Start
                };
                let hr = Rect::new(hx + 10.0, dt_r.origin.y + 1.0, (cw - 20.0).max(1.0), 32.0);
                let (q, _) = ctx
                    .canvas
                    .layout_text(&col.title, hr, 12.0, align_x, AlignY::Center);
                glyphs.extend(q);
                hx += cw;
            }
            let mut sub_hits = Vec::with_capacity(visible_slots);
            for (r_idx, row) in sample_rows.iter().take(visible_slots).enumerate() {
                let ry = dt_r.origin.y + header_h + r_idx as f32 * desc.row_height;
                let mut cx = dt_r.origin.x;
                for (c_idx, (&cell_txt, &cw)) in row.iter().zip(col_widths.iter()).enumerate() {
                    let align_x = if c_idx >= 2 {
                        AlignX::End
                    } else {
                        AlignX::Start
                    };
                    let cr = Rect::new(cx + 10.0, ry, (cw - 20.0).max(1.0), desc.row_height);
                    let (q, _) =
                        ctx.canvas
                            .layout_text(cell_txt, cr, 11.5, align_x, AlignY::Center);
                    glyphs.extend(q);
                    cx += cw;
                }
                sub_hits.push(HitRegion::new(
                    ctx.part(1000 + r_idx as u16),
                    HitLayer::Flow,
                    u32::from(desc.z) + 5,
                    Rect::new(
                        dt_r.origin.x + 2.0,
                        ry,
                        (dt_r.size.x - 4.0).max(1.0),
                        desc.row_height,
                    ),
                ));
            }
            if show_footer {
                let footer_r = Rect::new(
                    dt_r.origin.x + 10.0,
                    dt_r.max().y - 27.0,
                    (dt_r.size.x - 20.0).max(1.0),
                    26.0,
                );
                let (q, _) = ctx.canvas.layout_text(
                    &desc.summary_text,
                    footer_r,
                    11.0,
                    AlignX::Start,
                    AlignY::Center,
                );
                glyphs.extend(q);
            }
            let mut dt_out = emit_generic_data_table(node, &desc, &dt_state, state, &glyphs);
            dt_out.sub_hits.extend(sub_hits);
            dt_out
        }
        WidgetCatalogId::Masonry => {
            let cols = (ctx.knob(0).round() as usize).clamp(2, 4);
            let gap = ctx.knob(1).clamp(4.0, 16.0);
            let show_frame = ctx.knob_on(2);
            let msn_r = Rect::new(o.x, o.y, stage.size.x.min(540.0), stage.size.y.min(260.0));
            let card_specs = [
                ("Hero Banner", 64.0),
                ("Color Swatch", 46.0),
                ("Typography", 78.0),
                ("Icon Grid", 52.0),
                ("Motion Curve", 60.0),
                ("Elevation", 48.0),
                ("Glass Blur", 70.0),
                ("Layout Spec", 50.0),
            ];
            let items: Vec<MasonryItem> = card_specs
                .iter()
                .map(|(_, h)| MasonryItem { height: *h })
                .collect();
            let mut desc = MasonryDesc::new(msn_r, cols, items);
            desc.gap = gap;
            desc.show_frame = show_frame;
            let mut msn_out = emit_masonry(node, &desc, state);
            for (idx, tile_r) in layout_masonry(&desc).into_iter().enumerate() {
                if tile_r.max().y > msn_r.max().y + 1.0 {
                    continue;
                }
                let lbl = card_specs[idx % card_specs.len()].0;
                let (g, _) =
                    ctx.canvas
                        .layout_text(lbl, tile_r, 11.5, AlignX::Center, AlignY::Center);
                push_glyphs(
                    &g,
                    Token::TEXT_PRIMARY,
                    desc.z + 2,
                    &mut msn_out.primitives,
                    &mut msn_out.payloads,
                );
            }
            msn_out
        }
        WidgetCatalogId::VirtualMasonry => {
            let cols = (ctx.knob(0).round() as usize).clamp(2, 4);
            let gap = ctx.knob(1).clamp(6.0, 18.0);
            let count = (ctx.knob(2).round() as usize).clamp(12, 48);
            let vm_r = Rect::new(o.x, o.y, stage.size.x.min(540.0), stage.size.y.min(256.0));
            let desc = VirtualMasonryDesc::new(vm_r, cols)
                .gap(gap)
                .item_count(count);
            let s = VirtualMasonryState::new();
            let mut vm_out = emit_virtual_masonry(node, &desc, &s, state);

            // 与 `emit_virtual_masonry` 保持完全一致的 6 槽位交错几何，确保标签精准居中。
            let pad = 8.0;
            let inner_w = (vm_r.width() - pad * 2.0).max(20.0);
            let col_w = ((inner_w - gap * (cols as f32 - 1.0)) / cols as f32).max(12.0);
            let rows = 6_usize.div_ceil(cols);
            let max_cell_h = ((vm_r.height() - pad * 2.0 - gap * (rows.saturating_sub(1)) as f32)
                / rows.max(1) as f32)
                .max(8.0);
            let heights = [0.78_f32, 1.0, 0.85, 0.96, 0.72, 0.90];
            let titles = [
                "Shot #01 · 16:9",
                "Shot #02 · 4:5",
                "Shot #03 · 1:1",
                "Shot #04 · 3:4",
                "Shot #05 · 16:9",
                "Shot #06 · 4:3",
            ];
            let mut col_y = [vm_r.origin.y + pad; 4];
            for (i, &height_scale) in heights.iter().enumerate() {
                let col = i % cols;
                let x = vm_r.origin.x + pad + col as f32 * (col_w + gap);
                let y = col_y[col].min(vm_r.max().y - pad - 4.0);
                let h = (max_cell_h * height_scale).min((vm_r.max().y - pad - y).max(4.0));
                let item_rect = Rect::new(x, y, col_w, h);
                col_y[col] = y + h + gap;
                let (g, _) = ctx.canvas.layout_text(
                    titles[i],
                    item_rect,
                    11.5,
                    AlignX::Center,
                    AlignY::Center,
                );
                push_glyphs(
                    &g,
                    Token::TEXT_PRIMARY,
                    708,
                    &mut vm_out.primitives,
                    &mut vm_out.payloads,
                );
            }
            vm_out
        }
        WidgetCatalogId::FlipView => {
            let slides = (ctx.knob(0).round() as usize).clamp(2, 5);
            let knob_active = ctx.knob(1).round().max(0.0) as usize;
            let active = (selected_idx + knob_active) % slides;
            let car_r = Rect::new(o.x, o.y, stage.size.x.min(500.0), stage.size.y.min(236.0));
            let desc = CarouselDesc::new(car_r, slides, active);
            let slide_titles = [
                "Vulkan Render Graph",
                "Subpixel Glyph Atlas",
                "Virtualized Data Tables",
                "Fluent Acrylic Backdrop",
                "Zero-Copy Staging Ring",
            ];
            let title = format!(
                "{:02} / {:02}  ·  {}",
                active + 1,
                slides,
                slide_titles[active % slide_titles.len()]
            );
            let (glyphs, _) =
                ctx.canvas
                    .layout_text(&title, car_r, 14.0, AlignX::Center, AlignY::Center);
            emit_carousel(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Chart => {
            let series_kind = ctx.knob(0).round().clamp(0.0, 2.0) as usize;
            let show_grid = ctx.knob_on(1);
            let divisions = (ctx.knob(2).round() as u32).clamp(2, 8);
            let show_crosshair = ctx.knob_on(3);

            ctx.canvas.text(
                "GPU Frame Time (ms) · 120 FPS Budget",
                Rect::new(o.x, o.y, stage.size.x.min(580.0), 20.0),
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Top,
            );
            let ch_r = Rect::new(
                o.x,
                o.y + 24.0,
                stage.size.x.min(580.0),
                (stage.size.y - 28.0).clamp(120.0, 310.0),
            );
            let points = vec![
                Vec2::new(0.0, 1.8),
                Vec2::new(1.0, 2.4),
                Vec2::new(2.0, 2.1),
                Vec2::new(3.0, 3.6),
                Vec2::new(4.0, 2.9),
                Vec2::new(5.0, 4.2),
                Vec2::new(6.0, 3.1),
                Vec2::new(7.0, 2.5),
                Vec2::new(8.0, 3.8),
                Vec2::new(9.0, 2.2),
            ];
            let peak_point = Vec2::new(5.0, 4.2);
            let series = match series_kind {
                1 => ChartSeries::area(points, Token::PRIMARY),
                2 => ChartSeries::bars(points, Token::PRIMARY),
                _ => ChartSeries::line(points, Token::PRIMARY),
            };
            let mut desc = ChartDesc::new(ch_r).with_series(vec![series]);
            desc.show_grid = show_grid;
            desc.divisions = divisions;
            let mut chart_state = ChartState::new();
            let mut tooltip_glyphs = Vec::new();
            if show_crosshair {
                let mapped = desc.map_point(peak_point);
                chart_state.hover(mapped);
                let plot = desc.plot_rect();
                let bubble = Rect::new(
                    (mapped.x + 10.0)
                        .min(plot.max().x - 108.0)
                        .max(plot.origin.x),
                    (mapped.y - 26.0 - 8.0).max(plot.origin.y),
                    108.0,
                    26.0,
                );
                let (q, _) = ctx.canvas.layout_text(
                    "Peak: 4.2 ms",
                    bubble,
                    11.5,
                    AlignX::Center,
                    AlignY::Center,
                );
                tooltip_glyphs = q;
            }
            emit_chart(node, &desc, &chart_state, &tooltip_glyphs, state).output
        }
        WidgetCatalogId::Timeline => {
            let count = (ctx.knob(0).round() as usize).clamp(2, 4);
            let include_warning = ctx.knob_on(1);
            let tl_r = Rect::new(o.x, o.y, stage.size.x.min(540.0), stage.size.y.min(252.0));
            let all_items = [
                TimelineItem {
                    title: "Build Workspace Artifacts".to_owned(),
                    timestamp: "10:00:12".to_owned(),
                    severity: Severity::Success,
                },
                TimelineItem {
                    title: "Precompile SPIR-V Shaders".to_owned(),
                    timestamp: "10:02:45".to_owned(),
                    severity: Severity::Info,
                },
                TimelineItem {
                    title: "Run Visual Parity Diff".to_owned(),
                    timestamp: "10:05:18".to_owned(),
                    severity: if include_warning {
                        Severity::Warning
                    } else {
                        Severity::Info
                    },
                },
                TimelineItem {
                    title: "Publish Release Bundle".to_owned(),
                    timestamp: "10:08:03".to_owned(),
                    severity: Severity::Success,
                },
            ];
            let items: Vec<TimelineItem> = all_items.into_iter().take(count).collect();
            // 与 `emit_timeline` 保持完全一致的 4 槽位垂直步进，避免文本偏移出卡片。
            let row_h = ((tl_r.height() - 16.0) / 4.0).max(14.0);
            let mut glyphs = Vec::new();
            for (idx, item) in items.iter().enumerate() {
                let y = tl_r.origin.y + 8.0 + idx as f32 * row_h;
                let card_r = Rect::new(
                    tl_r.origin.x + 38.0,
                    y,
                    (tl_r.width() - 54.0).max(20.0),
                    (row_h - 4.0).max(12.0),
                );
                let (title_g, _) = ctx.canvas.layout_text(
                    &item.title,
                    Rect::new(
                        card_r.origin.x,
                        card_r.origin.y,
                        (card_r.size.x - 84.0).max(20.0),
                        card_r.size.y,
                    ),
                    12.5,
                    AlignX::Start,
                    AlignY::Center,
                );
                let (ts_g, _) = ctx.canvas.layout_text(
                    &item.timestamp,
                    Rect::new(card_r.max().x - 80.0, card_r.origin.y, 80.0, card_r.size.y),
                    11.5,
                    AlignX::End,
                    AlignY::Center,
                );
                glyphs.extend(title_g);
                glyphs.extend(ts_g);
            }
            let desc = TimelineDesc::new(tl_r, items);
            emit_timeline(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::OrbitView => {
            let nodes = (ctx.knob(0).round() as usize).clamp(3, 10);
            let disabled = ctx.knob_on(1);
            state.disabled = disabled;
            let side = stage.size.x.min(stage.size.y).min(260.0);
            let ov_x = o.x + ((stage.size.x.min(520.0) - side) * 0.5).max(0.0);
            let ov_r = Rect::new(ov_x, o.y, side, side);
            let active_node = selected_idx % nodes;
            let desc = OrbitViewDesc::new(ov_r)
                .with_nodes(nodes)
                .selected(active_node)
                .disabled(disabled);
            let center_label = format!("Node {}/{}", active_node + 1, nodes);
            let (mut glyphs, _) = ctx.canvas.layout_text(
                &center_label,
                Rect::new(ov_r.center().x - 56.0, ov_r.center().y - 10.0, 112.0, 20.0),
                12.0,
                AlignX::Center,
                AlignY::Center,
            );
            let mut sub_hits = Vec::with_capacity(nodes);
            for i in 0..nodes {
                let nr = desc.node_rect(i);
                let lbl = format!("{}", i + 1);
                let (q, _) = ctx
                    .canvas
                    .layout_text(&lbl, nr, 10.5, AlignX::Center, AlignY::Center);
                glyphs.extend(q);
                if !disabled {
                    sub_hits.push(HitRegion::new(
                        ctx.part(1000 + i as u16),
                        HitLayer::Flow,
                        u32::from(desc.z) + 5,
                        nr,
                    ));
                }
            }
            let mut ov_out = emit_orbit_view(node, &desc, state, &mut glyphs);
            ov_out.sub_hits.extend(sub_hits);
            ov_out
        }
        WidgetCatalogId::PipelineView => {
            let pass_load = ctx.knob(0).clamp(0.2, 2.0);
            let has_error = ctx.knob_on(1);
            let logs_expanded = ctx.knob_on(2);
            let pv_r = Rect::new(o.x, o.y, stage.size.x.min(560.0), 124.0);
            let active_idx = selected_idx % 4;
            let mut uber = PipelineStageItem::new("Uber Pass", pass_load, active_idx == 2)
                .with_status(if has_error {
                    PipelineStageStatus::Failed
                } else {
                    PipelineStageStatus::Running
                });
            uber.has_error = has_error;
            let stages = vec![
                PipelineStageItem::new("Shadow", 0.34, active_idx == 0)
                    .with_status(PipelineStageStatus::Succeeded),
                PipelineStageItem::new("GBuffer", 0.52, active_idx == 1)
                    .with_status(PipelineStageStatus::Succeeded),
                uber,
                PipelineStageItem::new("Present", 0.14, active_idx == 3)
                    .with_status(PipelineStageStatus::Pending),
            ];
            let mut desc =
                PipelineViewDesc::new(pv_r, stages).with_selected_stage(Some(active_idx));
            desc.logs_expanded = logs_expanded;

            let mut glyphs = Vec::new();
            let mut sub_hits = Vec::with_capacity(desc.stages.len());
            for (idx, stg) in desc.stages.iter().enumerate() {
                if let Some(sr) = desc.stage_rect(idx) {
                    let title_r = Rect::new(
                        sr.origin.x + 8.0,
                        sr.origin.y + 8.0,
                        (sr.size.x - 16.0).max(1.0),
                        20.0,
                    );
                    let dur_r = Rect::new(
                        sr.origin.x + 8.0,
                        sr.origin.y + 30.0,
                        (sr.size.x - 16.0).max(1.0),
                        18.0,
                    );
                    let status_r = Rect::new(
                        sr.origin.x + 8.0,
                        sr.origin.y + 50.0,
                        (sr.size.x - 16.0).max(1.0),
                        18.0,
                    );
                    let status_txt = match stg.status {
                        PipelineStageStatus::Succeeded => "Succeeded",
                        PipelineStageStatus::Running => "Running",
                        PipelineStageStatus::Failed => "Failed",
                        PipelineStageStatus::Pending => "Queued",
                    };
                    let (q1, _) = ctx.canvas.layout_text(
                        &stg.name,
                        title_r,
                        12.0,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    let (q2, _) = ctx.canvas.layout_text(
                        &format!("{:.2} ms", stg.duration_ms),
                        dur_r,
                        11.5,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    let (q3, _) = ctx.canvas.layout_text(
                        status_txt,
                        status_r,
                        10.5,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    glyphs.extend(q1);
                    glyphs.extend(q2);
                    glyphs.extend(q3);
                    sub_hits.push(HitRegion::new(
                        ctx.part(1000 + idx as u16),
                        HitLayer::Flow,
                        u32::from(desc.z) + 5,
                        sr,
                    ));
                }
            }
            if logs_expanded {
                let sel = &desc.stages[active_idx];
                let log_line = if sel.has_error {
                    format!(
                        "[ERROR] {} exceeded budget ({:.2} ms) — check shader barrier",
                        sel.name, sel.duration_ms
                    )
                } else {
                    format!(
                        "[INFO] {} completed pass in {:.2} ms · 0 validation warnings",
                        sel.name, sel.duration_ms
                    )
                };
                ctx.canvas.text(
                    &log_line,
                    Rect::new(o.x + 4.0, pv_r.max().y + 12.0, pv_r.size.x - 8.0, 22.0),
                    12.0,
                    if sel.has_error {
                        palette.text
                    } else {
                        palette.text_muted
                    },
                    AlignX::Start,
                    AlignY::Center,
                );
            }
            let mut pv_out = emit_pipeline_view(node, &desc, state, &glyphs);
            pv_out.sub_hits.extend(sub_hits);
            pv_out
        }
        WidgetCatalogId::ItemsControl => {
            let count = (ctx.knob(0).round() as usize).clamp(2, 6);
            let pool = [
                "Vulkan 1.3 Backend",
                "HarfBuzz Text Shaper",
                "Taffy Flexbox Layout",
                "AccessKit Semantics",
                "Fluent Dark Tokens",
                "Frame Pacer 120Hz",
            ];
            let items: Vec<String> = pool.into_iter().take(count).map(str::to_owned).collect();
            let ic_r = Rect::new(
                o.x,
                o.y,
                stage.size.x.min(420.0),
                (count as f32 * 32.0 + 12.0).min(stage.size.y),
            );
            let desc = ItemsControlDesc::new(ic_r, items);
            emit_items_control_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::ItemsRepeater => {
            let count = (ctx.knob(0).round() as usize).clamp(2, 6);
            let spacing = ctx.knob(1).clamp(0.0, 14.0);
            let pool = [
                "Commit #4821 · Fix atlas upload",
                "Commit #4820 · Add tree guides",
                "Commit #4819 · Table right-align",
                "Commit #4818 · Chart crosshair",
                "Commit #4817 · Masonry spacing",
                "Commit #4816 · Orbit hit region",
            ];
            let items: Vec<String> = pool.into_iter().take(count).map(str::to_owned).collect();
            let ir_r = Rect::new(
                o.x,
                o.y,
                stage.size.x.min(440.0),
                (count as f32 * 30.0 + (count.saturating_sub(1)) as f32 * spacing + 12.0)
                    .min(stage.size.y),
            );
            let desc = ItemsRepeaterDesc::new(ir_r, items).with_spacing(spacing);
            emit_items_repeater_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::SemanticZoom => {
            let zoomed_out = ctx.knob(0).round() as usize == 1;
            let count = (ctx.knob(1).round() as usize).clamp(2, 6);
            let items: Vec<String> = [
                "Animation Engine",
                "Asset Staging Ring",
                "Atlas Allocator",
                "Audio Mixer",
                "Accessibility Tree",
                "App Lifecycle",
            ]
            .into_iter()
            .take(count)
            .map(str::to_owned)
            .collect();
            let view = if zoomed_out {
                SemanticZoomView::ZoomedOut
            } else {
                SemanticZoomView::ZoomedIn
            };
            let sz_r = Rect::new(o.x, o.y, stage.size.x.min(440.0), stage.size.y.min(256.0));
            let desc = SemanticZoomDesc::new(sz_r, "A — Core Modules", items).with_view(view);
            emit_semantic_zoom_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::TableViewWasdk => {
            let row = (ctx.knob(0).round() as usize).min(5);
            let sort_mode = ctx.knob(1).round().clamp(0.0, 2.0) as usize;
            let mut rows: Vec<Vec<String>> = [
                ["auth-edge", "us-west-2", "99.98%", "Healthy"],
                ["billing-api", "eu-central", "99.94%", "Healthy"],
                ["asset-cdn", "ap-east-1", "99.99%", "Healthy"],
                ["search-idx", "us-east-1", "99.82%", "Degraded"],
                ["telemetry", "ap-east-1", "99.95%", "Healthy"],
                ["webhooks", "eu-west-1", "99.91%", "Healthy"],
            ]
            .into_iter()
            .map(|r| r.into_iter().map(str::to_owned).collect())
            .collect();
            match sort_mode {
                1 => rows.sort_by(|a, b| a[0].cmp(&b[0])),
                2 => rows.sort_by(|a, b| b[0].cmp(&a[0])),
                _ => {}
            }
            let col0 = match sort_mode {
                1 => "Service ▲",
                2 => "Service ▼",
                _ => "Service",
            };
            let tvw_r = Rect::new(o.x, o.y, stage.size.x.min(560.0), stage.size.y.min(276.0));
            let desc = TableViewWasdkDesc::new(
                tvw_r,
                vec![
                    col0.to_owned(),
                    "Region".to_owned(),
                    "Uptime".to_owned(),
                    "Status".to_owned(),
                ],
                rows,
            )
            .with_selected_row(row);
            emit_table_view_wasdk_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::ChartWasdk => {
            let scale = ctx.knob(0).clamp(0.3, 1.0);
            let count = (ctx.knob(1).round() as usize).clamp(4, 10);
            let chw_r = Rect::new(o.x, o.y, stage.size.x.min(560.0), stage.size.y.min(300.0));
            let base_vals = [0.32, 0.58, 0.45, 0.78, 0.64, 0.92, 0.71, 0.84, 0.60, 0.88];
            let values: Vec<f32> = base_vals.iter().take(count).map(|v| v * scale).collect();
            let desc = ChartWasdkDesc::new(chw_r, "GPU Frame Throughput (Normalized)", values);
            emit_chart_wasdk_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::HeaderedItemsControl => {
            let chrome = ctx.knob_on(0);
            let count = (ctx.knob(1).round() as usize).clamp(2, 6);
            let targets = [
                "x86_64-unknown-linux-gnu",
                "x86_64-pc-windows-msvc",
                "aarch64-apple-darwin",
                "wasm32-unknown-unknown",
                "aarch64-unknown-linux-gnu",
                "x86_64-apple-darwin",
            ];
            let items: Vec<String> = targets.into_iter().take(count).map(str::to_owned).collect();
            let hic_r = Rect::new(o.x, o.y, stage.size.x.min(420.0), stage.size.y.min(204.0));
            let desc = HeaderedItemsControlDesc::new(hic_r, "Active Build Targets", items)
                .with_chrome(chrome);
            emit_headered_items_control_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::HeaderedTreeView => {
            let chrome = ctx.knob_on(0);
            let expanded = ctx.knob_on(1);
            let mut items = vec![HeaderedTreeItem::new("unbound-ui/", 0, true, expanded)];
            if expanded {
                items.push(HeaderedTreeItem::new("crates/", 1, true, true));
                items.push(HeaderedTreeItem::new("unbound-gpu", 2, false, false));
                items.push(HeaderedTreeItem::new("unbound-widgets", 2, false, false));
                items.push(HeaderedTreeItem::new("apps/", 1, true, true));
                items.push(HeaderedTreeItem::new("showcase", 2, false, false));
                items.push(HeaderedTreeItem::new("Cargo.toml", 1, false, false));
            } else {
                items.push(HeaderedTreeItem::new("docs/", 0, true, false));
                items.push(HeaderedTreeItem::new("Cargo.toml", 0, false, false));
            }
            let htv_r = Rect::new(o.x, o.y, stage.size.x.min(420.0), stage.size.y.min(248.0));
            let desc =
                HeaderedTreeViewDesc::new(htv_r, "Workspace Explorer", items).with_chrome(chrome);
            emit_headered_tree_view_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::StaggeredLayout => {
            let col_w = ctx.knob(0).clamp(80.0, 150.0);
            let gap = ctx.knob(1).clamp(4.0, 16.0);
            let sl_r = Rect::new(o.x, o.y, stage.size.x.min(540.0), stage.size.y.min(256.0));
            let desc = StaggeredLayoutDesc::new(
                sl_r,
                vec![
                    StaggeredLayoutItem::new("Hero Card", 54.0),
                    StaggeredLayoutItem::new("Metrics", 72.0),
                    StaggeredLayoutItem::new("Alerts", 46.0),
                    StaggeredLayoutItem::new("Palette", 62.0),
                    StaggeredLayoutItem::new("Timeline", 50.0),
                    StaggeredLayoutItem::new("Notes", 64.0),
                ],
            )
            .with_desired_column_width(col_w)
            .with_spacing(gap, gap);
            emit_staggered_layout_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::DataTablePanel => {
            let col1_w = ctx.knob(0).clamp(0.5, 2.5);
            let count = (ctx.knob(1).round() as usize).clamp(3, 7);
            let all_rows = [
                ["Alice Chen", "Staff Engineer", "Rendering"],
                ["Bob Rivera", "Design Lead", "Fluent Tokens"],
                ["Clara Lin", "Core Systems", "Layout"],
                ["David Kim", "QA Architect", "Parity"],
                ["Elena Novak", "Graphics Eng", "Shaders"],
                ["Frank Wu", "A11y Specialist", "AccessKit"],
                ["Grace Patel", "Release Eng", "Build CI"],
            ];
            let rows: Vec<Vec<String>> = all_rows
                .into_iter()
                .take(count)
                .map(|r| r.into_iter().map(str::to_owned).collect())
                .collect();
            let dtp_r = Rect::new(
                o.x,
                o.y,
                stage.size.x.min(560.0),
                (34.0 + count as f32 * 40.0).min(stage.size.y),
            );
            let desc = DataTablePanelDesc::new(
                dtp_r,
                vec![
                    DataTableColumn::new("Member", col1_w),
                    DataTableColumn::new("Role", 1.1),
                    DataTableColumn::new("Team", 1.0),
                ],
                rows,
            );
            emit_data_table_panel_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::AdaptiveGridView => {
            let desired_w = ctx.knob(0).clamp(72.0, 144.0);
            let item_h = ctx.knob(1).clamp(36.0, 60.0);
            let spacing = ctx.knob(2).clamp(4.0, 14.0);
            let agv_r = Rect::new(o.x, o.y, stage.size.x.min(540.0), stage.size.y.min(256.0));
            let items: Vec<String> = [
                "Buttons", "Inputs", "Tables", "Charts", "Trees", "Dialogs", "Menus", "Canvas",
                "Motion",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
            let desc = AdaptiveGridViewDesc::new(agv_r, items)
                .with_desired_width(desired_w)
                .with_item_height(item_h)
                .with_spacing(spacing);
            emit_adaptive_grid_view_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::ExcelColumnFilterTable => {
            let sort_idx = ctx
                .state
                .sandbox
                .selected_indices
                .get(&(id as u8))
                .copied()
                .unwrap_or_else(|| ctx.knob(0).round().clamp(0.0, 2.0) as usize);
            let sort_order = match sort_idx % 3 {
                1 => 1_i8,
                2 => -1_i8,
                _ => 0_i8,
            };
            let active_only = ctx
                .state
                .sandbox
                .toggles
                .get(&(id as u8))
                .copied()
                .unwrap_or_else(|| ctx.knob_on(1));
            let mut rows: Vec<Vec<String>> = [
                ["Auth Gateway", "us-west-2", "18.4k/s", "Active"],
                ["Billing Core", "eu-central", "6.2k/s", "Active"],
                ["Cache Relay", "ap-east-1", "0.0/s", "Paused"],
                ["Event Bus", "us-east-1", "29.3k/s", "Active"],
                ["Image Proxy", "eu-west-1", "11.5k/s", "Active"],
                ["Legacy Sync", "us-west-2", "0.0/s", "Paused"],
            ]
            .into_iter()
            .filter(|r| !active_only || r[3] == "Active")
            .map(|r| r.into_iter().map(str::to_owned).collect())
            .collect();
            match sort_order {
                1 => rows.sort_by(|a, b| a[0].cmp(&b[0])),
                -1 => rows.sort_by(|a, b| b[0].cmp(&a[0])),
                _ => {}
            }
            let ecft_h = (34.0 + rows.len() as f32 * 42.0).min(stage.size.y);
            let ecft_r = Rect::new(o.x, o.y, stage.size.x.min(560.0), ecft_h);
            let desc = ExcelColumnFilterTableDesc::new(ecft_r)
                .with_columns(vec![
                    ExcelFilterColumn::new("Service").with_sort_order(sort_order),
                    ExcelFilterColumn::new("Region"),
                    ExcelFilterColumn::new("Traffic"),
                    ExcelFilterColumn::new("Status").with_filtered(active_only),
                ])
                .with_rows(rows);
            emit_excel_column_filter_table_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        WidgetCatalogId::LiveChartsSuite => {
            let kind = match ctx.knob(0).round().clamp(0.0, 2.0) as usize {
                1 => LiveChartKind::Polar,
                2 => LiveChartKind::Pie,
                _ => LiveChartKind::Cartesian,
            };
            let scale = ctx.knob(1).clamp(0.4, 1.0);
            let lch_r = Rect::new(o.x, o.y, stage.size.x.min(560.0), stage.size.y.min(300.0));
            let base = [0.35_f32, 0.62, 0.48, 0.85, 0.72, 0.56, 0.91, 0.68];
            let vals: Vec<f32> = base.iter().map(|v| v * scale).collect();
            let peak_pct = (0.91 * scale * 100.0).round() as u32;
            let desc = LiveChartsSuiteDesc::new(lch_r, kind)
                .with_values(vals)
                .with_crosshair_label(format!("Peak {peak_pct}% · 8 pts"));
            emit_livecharts_suite_with_shaper(node, &desc, state, |t, origin, size| {
                ctx.canvas.shape(t, origin, size)
            })
        }
        _ => return false,
    };

    if out.hit.is_none() {
        out.hit = Some(HitRegion::new(node, HitLayer::Flow, 0, stage));
    }
    ctx.canvas.widget_output(id, node, &out);
    true
}
