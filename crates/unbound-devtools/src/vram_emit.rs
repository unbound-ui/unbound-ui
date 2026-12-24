//! DevTools `VRAM` 顶层面板发射器、响应式布局与显存摘要格式化。
//!
//! 严格遵守单向隔离约束：本模块仅依赖 `unbound-gpu` 只读盘点类型、`unbound-math`、
//! `unbound-icons` 与 `unbound-widgets` 内部工具，绝不依赖 `unbound-app` 或执行任何磁盘 I/O。

use std::cmp::Ordering;

use unbound_anim::{LayoutItemSnapshot, LayoutTransitionAxis};
use unbound_gpu::data::{ExternalTextureFilter, GpuPrimitiveInstance};
use unbound_gpu::device::VramBudgetAvailability;
use unbound_gpu::{
    GpuVramInventorySnapshot, VramCategory, VramResourceKind, VramResourceSummary, VramSubItem,
    VramUnsampleableReason, vram_format_is_single_channel_r8, vram_format_needs_linear_source,
};
use unbound_icons::FluentIcon;
use unbound_input::{
    ActivationPolicy, ClipRect, CursorKind, DEBUG_LAYER, FocusId, FocusNode, FocusScope, HitRegion,
    RovingOrientation, RovingPolicy, TabNavigationMode,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::layout_transition::{
    ReorderSuppressionSignal, WidgetLayoutTransitionSnapshot, to_container_local_rect,
};

use super::list_transitions::{apply_flip_rect_offset, vram_row_stable_key};
use unbound_text::search::{SearchField, SearchMatcher};
use unbound_theme::Token;

use super::emit::{
    DevToolsPanelLayout, DevToolsPanelOutput, DevToolsZLayer, SpanTextEmitter, TOOLBAR_HEIGHT,
    ToolbarEmitAnchors, emit_dock_resize_splitter, emit_internal_splitter, emit_kv_row,
    emit_native_badge, emit_native_button, emit_native_button_with_tokens, emit_native_text_input,
    emit_native_toast, emit_native_toggle_button, emit_native_tooltip,
    emit_toolbar_active_dropdown, emit_toolbar_dropdown_list_with_enabled, push_fluent_icon,
    push_rgba_rect, soft_primary_button_tokens,
};
use super::i18n::DevToolsStrings;
use super::perf_emit::{emit_tlsf_block_map, format_bytes};
use super::texture_inspector::{
    TextureInspectorCaps, TextureInspectorKeys, TextureInspectorSource, TextureInspectorState,
    emit_texture_inspector,
};
use super::tree_bridge::{
    build_vram_tree_forest, vram_tree_category_key, vram_tree_empty_category_key,
    vram_tree_resource_key, vram_tree_show_all_key, vram_tree_sub_item_key,
};
use super::widget_adapter::{DevToolsTreeRowSpec, DevToolsWidgetAdapter, ellipsize_text_line};
use super::{
    DEVTOOLS_MAX_SPLIT_RATIO, DEVTOOLS_MIN_SPLIT_RATIO, DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO,
    DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO, DEVTOOLS_VRAM_LIST_FOCUS_ID,
    DEVTOOLS_VRAM_LIST_LANDMARK_SCOPE_ID, DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID,
    DEVTOOLS_VRAM_PREVIEW_LANDMARK_SCOPE_ID, DEVTOOLS_VRAM_PROPS_FOCUS_ID,
    DEVTOOLS_VRAM_PROPS_LANDMARK_SCOPE_ID, DEVTOOLS_VRAM_TOOLBAR_SCOPE_ID, DevToolsDockSide,
    DevToolsSpanSection, DevToolsState, VramChannelFilter, VramExportFormat, VramExportState,
    VramInspectorState, VramSelection, VramSortBy, VramSortOrder, VramViewMode,
    devtools_resize_handle_key, devtools_splitter_handle_key, devtools_vram_category_clear_key,
    devtools_vram_category_dropdown_key, devtools_vram_category_menu_key,
    devtools_vram_category_option_key, devtools_vram_channel_dropdown_key,
    devtools_vram_channel_key, devtools_vram_channel_menu_key, devtools_vram_checkerboard_key,
    devtools_vram_copy_summary_key, devtools_vram_delta_info_key, devtools_vram_export_png_key,
    devtools_vram_freeze_key, devtools_vram_list_scroll_key, devtools_vram_overlay_bounds_key,
    devtools_vram_preview_canvas_key, devtools_vram_preview_fit_key,
    devtools_vram_preview_one_to_one_key, devtools_vram_preview_resolve_key,
    devtools_vram_props_area_key, devtools_vram_props_copy_key, devtools_vram_props_scroll_key,
    devtools_vram_refresh_key, devtools_vram_row_key, devtools_vram_row_toggle_key,
    devtools_vram_search_box_key, devtools_vram_search_clear_key, devtools_vram_sort_column_key,
    devtools_vram_sort_dropdown_key, devtools_vram_sort_menu_key,
    devtools_vram_stacked_segment_key, devtools_vram_subitem_overlay_key, devtools_vram_toast_key,
    devtools_vram_view_mode_key,
};
use unbound_widgets::alert::Severity;
use unbound_widgets::badge::BadgeVariant;
use unbound_widgets::button::ButtonVariant;
use unbound_widgets::ergonomics::{AlignX, AlignY};
use unbound_widgets::primitive::{outlined, surface};
use unbound_widgets::scroll::{ScrollAxis, ScrollPersistence, ScrollableArea};
use unbound_widgets::toast::ToastSpring;
use unbound_widgets::{
    BadgeDesc, ButtonDesc, ControlState, FocusEmit, FocusVisualMargin, FocusVisualSpec,
    PointerPhase, SPLIT_HANDLE, TextInputDesc, TextInputVisual, ToastEntry, ToggleButtonDesc,
    TreeRowBadge, TreeRowIcon, TreeRowOptions, TreeViewTokens, WidgetOutput,
};

/// 12 类显存资源标准调色板（按 [`VramCategory::ALL`] 索引顺序一一对应）。
pub const VRAM_CATEGORY_COLORS: [[u8; 4]; 12] = [
    [56, 189, 248, 235],  // 0 GlyphAtlas (Sky)
    [59, 130, 246, 235],  // 1 ImageAtlas (Blue)
    [99, 102, 241, 235],  // 2 TileAtlas (Indigo)
    [139, 92, 246, 235],  // 3 Bc7Atlas (Violet)
    [168, 85, 247, 235],  // 4 ExternalTexture (Purple)
    [236, 72, 153, 235],  // 5 VideoSurface (Pink)
    [244, 63, 94, 235],   // 6 CustomViewport (Rose)
    [249, 115, 22, 235],  // 7 BackdropBlur (Orange)
    [245, 158, 11, 235],  // 8 Swapchain (Amber)
    [34, 197, 94, 235],   // 9 PersistentPool (Green)
    [20, 184, 166, 235],  // 10 TransientRing (Teal)
    [148, 163, 184, 235], // 11 Staging (Slate)
];

/// VRAM 树/列表单行固定高度（逻辑像素，用于 `O(visible rows)` 虚拟滚动）。
pub const VRAM_ROW_HEIGHT: f32 = 24.0;
/// 虚拟滚动上下额外缓冲行数。
pub const VRAM_VIRTUAL_OVERSCAN: usize = 4;
/// 单页图集装箱子项默认显示软上限（超过后展示内联计分条与「Show all」按钮）。
pub const VRAM_PAGE_SOFT_CAP: usize = 512;
/// 预览区图集子项叠加框线每帧发射硬上限（超限后显示溢出角标提示）。
pub const VRAM_MAX_OVERLAY_BOUNDS: usize = 512;

const VRAM_RESPONSIVE_BREAKPOINT: f32 = 720.0;
const VRAM_OVERVIEW_WRAP_WIDTH: f32 = 540.0;
const VRAM_CONTROLS_WRAP_WIDTH: f32 = 620.0;
const VRAM_OVERVIEW_HEIGHT_WIDE: f32 = 56.0;
const VRAM_OVERVIEW_HEIGHT_NARROW: f32 = 72.0;
const VRAM_CONTROLS_HEIGHT_WIDE: f32 = 32.0;
const VRAM_CONTROLS_HEIGHT_NARROW: f32 = 64.0;
const VRAM_PROPS_HEIGHT_WIDE: f32 = 168.0;
const VRAM_PROPS_HEIGHT_NARROW: f32 = 128.0;
const VRAM_LIST_HEADER_HEIGHT: f32 = 24.0;

const SELECTED_ROW_BG_RGBA: [u8; 4] = [56, 132, 255, 64];
const HOVERED_ROW_BG_RGBA: [u8; 4] = [255, 255, 255, 16];
const SUBITEM_BOX_RGBA: [u8; 4] = [148, 163, 184, 150];
const SUBITEM_HOVER_BOX_RGBA: [u8; 4] = [56, 189, 248, 240];
const SUBITEM_SELECTED_BOX_RGBA: [u8; 4] = [245, 158, 11, 255];
const BUDGET_WARN_RGBA: [u8; 4] = [245, 158, 11, 235];
const BUDGET_CRIT_RGBA: [u8; 4] = [239, 68, 68, 235];
const BUDGET_OK_RGBA: [u8; 4] = [34, 197, 94, 235];

/// VRAM 预览画布向宿主传递的零拷贝纹理绑定逻辑描述符。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct VramPreviewBinding {
    /// 目标资源 ID。
    pub resource_id: u64,
    /// 物理资源细分类别（宿主据此区分 `AtlasR8` / `AtlasRgba8` / `ExternalSlot`）。
    pub kind: VramResourceKind,
    /// 外部纹理绑定的 Bindless 槽位（若适用）。
    pub bindless_slot: Option<u32>,
    /// 内部 `AtlasSet` 图集页层索引（若适用）。
    pub layer_index: Option<u32>,
    /// 预览画布中纹理绘制的目标矩形（逻辑像素）。
    pub dest_rect: Rect,
    /// 当前可视区域归一化 UV 起点。
    pub uv_min: [f32; 2],
    /// 当前可视区域归一化 UV 终点。
    pub uv_max: [f32; 2],
    /// 当前 7 态通道过滤模式。
    pub channel: VramChannelFilter,
    /// 当前采样滤波模式（缩放 `>= 2.0x` 自动切换为 `Nearest`）。
    pub filter: ExternalTextureFilter,
    /// 是否属于线性源格式（置位 `IMAGE_FLAG_LINEAR_SOURCE`）。
    pub linear_source: bool,
}

/// VRAM 树/列表可见行解析结果（供宿主点击热区 `VramRow(idx)` / `VramRowToggle(idx)` 映射到业务目标）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum VramVisibleRowKind {
    /// 12 类显存分类行。
    Category(VramCategory),
    /// 单资源或图集页行（携带 `VramResourceSummary::id`）。
    Resource(u64),
    /// 展开图集页下的子项行。
    SubItem {
        /// 所属图集页资源 ID。
        resource_id: u64,
        /// 子项下标。
        sub_item_index: u32,
    },
    /// 「Show all」放开 `512` 软上限按钮行（携带所属图集页资源 ID）。
    UncapPage(u64),
    /// 空分类占位行。
    EmptyCategory,
}

/// 解析当前筛选/排序/搜索状态下的全部可见行目标，与发射期 `VramRow(idx)` 下标严格一致。
#[must_use]
pub fn resolve_vram_visible_rows(
    snapshot: &super::DevToolsSnapshot,
    state: &DevToolsState,
) -> Vec<VramVisibleRowKind> {
    let Some(inv) = snapshot.vram_inventory.as_ref() else {
        return Vec::new();
    };
    let strings = &DevToolsStrings::for_locale(state.locale);
    let ctx = VramRowsContext {
        snapshot: inv,
        sub_items_map: &snapshot.vram_sub_items,
    };
    build_visible_rows_with_subs(&ctx, state, strings)
        .into_iter()
        .map(|row| match row {
            VramVisibleRow::Category { category, .. } => VramVisibleRowKind::Category(category),
            VramVisibleRow::Resource { resource_index, .. } => {
                VramVisibleRowKind::Resource(inv.resources[resource_index].id)
            }
            VramVisibleRow::SubItem {
                resource_id,
                sub_item_index,
                ..
            } => VramVisibleRowKind::SubItem {
                resource_id,
                sub_item_index,
            },
            VramVisibleRow::SubItemShowAll { resource_id, .. } => {
                VramVisibleRowKind::UncapPage(resource_id)
            }
            VramVisibleRow::EmptyCategory { .. } => VramVisibleRowKind::EmptyCategory,
        })
        .collect()
}

/// 计算 VRAM 面板右下角紧凑属性卡区域矩形（供滚轮滚动命中判定）。
#[must_use]
pub fn vram_props_area_rect(layout: &DevToolsPanelLayout) -> Rect {
    let rect = layout.detail_rect;
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 {
        return Rect::ZERO;
    }
    let props_h = if layout.panel_rect.size.x >= VRAM_RESPONSIVE_BREAKPOINT {
        VRAM_PROPS_HEIGHT_WIDE
    } else {
        VRAM_PROPS_HEIGHT_NARROW
    }
    .min((rect.size.y * 0.45).max(0.0));
    let preview_h = (rect.size.y - props_h).max(0.0);
    Rect::new(
        rect.origin.x,
        rect.origin.y + preview_h,
        rect.size.x,
        props_h,
    )
}

/// 计算 VRAM 面板右下角属性卡可滚动正文区矩形（扣除了 24px 标题栏与复制按钮）。
#[must_use]
pub fn vram_props_body_rect(layout: &DevToolsPanelLayout) -> Rect {
    let area = vram_props_area_rect(layout);
    if area.size.x <= 4.0 || area.size.y <= 4.0 {
        return Rect::ZERO;
    }
    let hdr_h = 24.0_f32.min(area.size.y);
    Rect::new(
        area.origin.x,
        area.origin.y + hdr_h,
        area.size.x,
        (area.size.y - hdr_h).max(0.0),
    )
}

/// 返回 12 类显存分类的本地化显示名称。
#[must_use]
pub const fn vram_category_label(
    category: VramCategory,
    strings: &DevToolsStrings,
) -> &'static str {
    match category {
        VramCategory::GlyphAtlas => strings.vram_cat_glyph_atlas,
        VramCategory::ImageAtlas => strings.vram_cat_image_atlas,
        VramCategory::TileAtlas => strings.vram_cat_tile_atlas,
        VramCategory::Bc7Atlas => strings.vram_cat_bc7_atlas,
        VramCategory::ExternalTexture => strings.vram_cat_external_texture,
        VramCategory::VideoSurface => strings.vram_cat_video_surface,
        VramCategory::CustomViewport => strings.vram_cat_custom_viewport,
        VramCategory::BackdropBlur => strings.vram_cat_backdrop_blur,
        VramCategory::Swapchain => strings.vram_cat_swapchain,
        VramCategory::PersistentPool => strings.vram_cat_persistent_pool,
        VramCategory::TransientRing => strings.vram_cat_transient_ring,
        VramCategory::Staging => strings.vram_cat_staging,
    }
}

/// 生成显存资源的本地化显示名称（`debug_label` 非空优先，缺失时按类别与尺寸/ID 合成）。
#[must_use]
pub fn format_vram_resource_display_name(
    res: &VramResourceSummary,
    strings: &DevToolsStrings,
) -> String {
    if let Some(label) = res.debug_label.as_deref() {
        let trimmed = label.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    let cat = vram_category_label(res.category, strings);
    if let Some(layer) = res.layer_index {
        if res.width > 0 && res.height > 0 {
            format!("{cat} #{layer} ({}x{})", res.width, res.height)
        } else {
            format!("{cat} #{layer}")
        }
    } else if res.width > 0 && res.height > 0 {
        format!("{cat} ({}x{})", res.width, res.height)
    } else {
        format!("{cat} #{}", res.id)
    }
}

/// 返回显存资源在树视图中的优先图标：先判 `VideoSurface` 返回 `Video`，再判可预览返回 `Image`，否则 `Cpu`。
#[must_use]
pub const fn vram_resource_icon(res: &VramResourceSummary) -> FluentIcon {
    if matches!(res.category, VramCategory::VideoSurface) {
        FluentIcon::Video
    } else if res.previewable {
        FluentIcon::Image
    } else {
        FluentIcon::Cpu
    }
}

/// 生成分类过滤下拉「全部 (N)」标签（展示真实追踪资源总数）。
#[must_use]
fn format_vram_all_categories_label(strings: &DevToolsStrings, total_resources: usize) -> String {
    format!("{} ({total_resources})", strings.vram_category_all)
}

/// 导出当前筛选/排序后的显存账本摘要为全量本地化 Markdown 表格（中文界面输出中文，英文界面输出英文）。
#[must_use]
pub fn format_vram_summary_markdown(
    snapshot: &GpuVramInventorySnapshot,
    state: &VramInspectorState,
    strings: &DevToolsStrings,
) -> String {
    let mut out = String::new();
    let total = snapshot.budget.tracked_total_bytes;
    out.push_str(&format!("# {}\n\n", strings.vram_md_title));
    out.push_str(&format!(
        "- {}: {} ({} {})\n",
        strings.vram_tracked_total,
        format_bytes(total),
        total,
        strings.vram_md_bytes_unit
    ));
    out.push_str(&format!(
        "- {}: {} ({} {})\n",
        strings.vram_md_pipeline_internal,
        format_bytes(snapshot.pipeline_internal_bytes),
        snapshot.pipeline_internal_bytes,
        strings.vram_md_bytes_unit
    ));
    if let (Some(usage), Some(budget)) = (
        snapshot.budget.driver_usage_bytes,
        snapshot.budget.driver_budget_bytes,
    ) {
        out.push_str(&format!(
            "- {}: {} / {}\n",
            strings.vram_md_driver_usage_budget,
            format_bytes(usage),
            format_bytes(budget)
        ));
    }
    if let Some(delta) = snapshot.budget.uncategorized_delta_bytes
        && delta > 0
    {
        out.push_str(&format!(
            "- {}: {}\n",
            strings.vram_md_uncategorized_delta,
            format_bytes(delta)
        ));
    }

    out.push_str(&format!("\n## {}\n\n", strings.vram_md_section_categories));
    out.push_str(&format!(
        "| {} | {} | {} |\n",
        strings.vram_col_category, strings.vram_col_bytes, strings.vram_md_col_share
    ));
    out.push_str("| --- | ---: | ---: |\n");
    for cat in VramCategory::ALL {
        let bytes = snapshot.bytes_for(cat);
        let pct = if total > 0 {
            (bytes as f64 / total as f64) * 100.0
        } else {
            0.0
        };
        out.push_str(&format!(
            "| {} | {} | {:.1}% |\n",
            vram_category_label(cat, strings),
            format_bytes(bytes),
            pct
        ));
    }

    let indices = filtered_sorted_resource_indices(snapshot, state, strings);
    out.push_str(&format!("\n## {}\n\n", strings.vram_md_section_resources));
    out.push_str(&format!(
        "| {} | {} | {} | {} | {} | {} |\n",
        strings.vram_col_name,
        strings.vram_col_category,
        strings.vram_props_format,
        strings.vram_md_col_size,
        strings.vram_col_bytes,
        strings.vram_md_col_previewable
    ));
    out.push_str("| --- | --- | --- | --- | ---: | --- |\n");
    for idx in indices {
        let res = &snapshot.resources[idx];
        let name = format_vram_resource_display_name(res, strings);
        let size_str = if res.width > 0 && res.height > 0 {
            format!("{}x{}", res.width, res.height)
        } else {
            "-".to_owned()
        };
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n",
            name.replace('|', "\\|"),
            vram_category_label(res.category, strings),
            res.format,
            size_str,
            format_bytes(res.allocation_bytes),
            if res.previewable {
                strings.vram_props_preview_yes
            } else {
                strings.vram_props_preview_no
            }
        ));
    }
    out
}

/// 导出当前筛选/排序后的显存账本摘要为 JSON（保持稳定英文键名）。
#[must_use]
pub fn format_vram_summary_json(
    snapshot: &GpuVramInventorySnapshot,
    state: &VramInspectorState,
    strings: &DevToolsStrings,
) -> String {
    let mut out = String::from("{\n");
    out.push_str(&format!(
        "  \"tracked_total_bytes\": {},\n",
        snapshot.budget.tracked_total_bytes
    ));
    out.push_str(&format!(
        "  \"pipeline_internal_bytes\": {},\n",
        snapshot.pipeline_internal_bytes
    ));
    match snapshot.budget.driver_usage_bytes {
        Some(v) => out.push_str(&format!("  \"driver_usage_bytes\": {v},\n")),
        None => out.push_str("  \"driver_usage_bytes\": null,\n"),
    }
    match snapshot.budget.driver_budget_bytes {
        Some(v) => out.push_str(&format!("  \"driver_budget_bytes\": {v},\n")),
        None => out.push_str("  \"driver_budget_bytes\": null,\n"),
    }
    match snapshot.budget.uncategorized_delta_bytes {
        Some(v) => out.push_str(&format!("  \"uncategorized_delta_bytes\": {v},\n")),
        None => out.push_str("  \"uncategorized_delta_bytes\": null,\n"),
    }
    out.push_str(&format!(
        "  \"is_software_rasterizer\": {},\n",
        snapshot.budget.is_software_rasterizer
    ));

    out.push_str("  \"categories\": [\n");
    for (i, cat) in VramCategory::ALL.iter().enumerate() {
        let comma = if i + 1 < VramCategory::ALL.len() {
            ","
        } else {
            ""
        };
        out.push_str(&format!(
            "    {{\"category\": \"{}\", \"bytes\": {}}}{comma}\n",
            vram_category_stable_key(*cat),
            snapshot.bytes_for(*cat)
        ));
    }
    out.push_str("  ],\n");

    let indices = filtered_sorted_resource_indices(snapshot, state, strings);
    out.push_str("  \"resources\": [\n");
    for (pos, idx) in indices.iter().enumerate() {
        let res = &snapshot.resources[*idx];
        let name = format_vram_resource_display_name(res, strings);
        let comma = if pos + 1 < indices.len() { "," } else { "" };
        out.push_str("    {");
        out.push_str(&format!("\"id\": {}, ", res.id));
        out.push_str(&format!("\"name\": \"{}\", ", escape_json_str(&name)));
        out.push_str(&format!(
            "\"category\": \"{}\", ",
            vram_category_stable_key(res.category)
        ));
        out.push_str(&format!(
            "\"format\": \"{}\", ",
            escape_json_str(&res.format)
        ));
        out.push_str(&format!(
            "\"width\": {}, \"height\": {}, ",
            res.width, res.height
        ));
        out.push_str(&format!(
            "\"allocation_bytes\": {}, \"estimated_bytes\": {}, ",
            res.allocation_bytes, res.estimated_bytes
        ));
        out.push_str(&format!("\"previewable\": {}", res.previewable));
        out.push_str(&format!("}}{comma}\n"));
    }
    out.push_str("  ]\n}\n");
    out
}

/// 格式化当前选中项的属性卡紧凑文本摘要（供一键复制）。
#[must_use]
pub fn format_vram_selected_props_summary(
    snapshot: &GpuVramInventorySnapshot,
    sub_items: Option<&[VramSubItem]>,
    state: &DevToolsState,
    strings: &DevToolsStrings,
) -> String {
    match state.vram.selection {
        Some(VramSelection::Category(cat)) => {
            let bytes = snapshot.bytes_for(cat);
            let count = snapshot
                .resources
                .iter()
                .filter(|r| r.category == cat)
                .count();
            format!(
                "Category: {}\nBytes: {} ({} bytes)\nResources: {count}",
                vram_category_stable_key(cat),
                format_bytes(bytes),
                bytes
            )
        }
        Some(VramSelection::Resource(res_id) | VramSelection::UncapPage(res_id)) => {
            let Some(res) = snapshot.resources.iter().find(|r| r.id == res_id) else {
                return String::new();
            };
            format_resource_props_text(res, strings)
        }
        Some(VramSelection::SubItem {
            resource_id,
            sub_item_index,
        }) => {
            let mut out = if let Some(res) = snapshot.resources.iter().find(|r| r.id == resource_id)
            {
                format_resource_props_text(res, strings)
            } else {
                format!("Resource ID: #{resource_id}")
            };
            if let Some(item) = sub_items.and_then(|list| list.get(sub_item_index as usize)) {
                out.push_str(&format!(
                    "\n{}{sub_item_index}: {}\nPixel Rect: ({}, {}, {}x{})\nBytes: {}\nMeta: {}",
                    strings.vram_props_sub_item_prefix,
                    item.label,
                    item.pixel_rect.x,
                    item.pixel_rect.y,
                    item.pixel_rect.width,
                    item.pixel_rect.height,
                    format_bytes(item.bytes),
                    item.meta
                ));
            }
            out
        }
        None => String::new(),
    }
}

fn format_resource_props_text(res: &VramResourceSummary, strings: &DevToolsStrings) -> String {
    let name = format_vram_resource_display_name(res, strings);
    let dims = if res.width > 0 && res.height > 0 {
        format!("{}x{}", res.width, res.height)
    } else {
        "-".to_owned()
    };
    let occ = res
        .occupancy_ratio
        .map_or_else(|| "-".to_owned(), |r| format!("{:.1}%", r * 100.0));
    format!(
        "Name: {name}\nCategory: {}\nResource ID: #{}\nFormat: {}\nDimensions: {dims}\nBytes: {} ({} bytes)\nPreviewable: {}\nOccupancy: {occ}",
        vram_category_stable_key(res.category),
        res.id,
        res.format,
        format_bytes(res.allocation_bytes),
        res.allocation_bytes,
        res.previewable
    )
}

pub(crate) const fn vram_category_stable_key(cat: VramCategory) -> &'static str {
    match cat {
        VramCategory::GlyphAtlas => "GlyphAtlas",
        VramCategory::ImageAtlas => "ImageAtlas",
        VramCategory::TileAtlas => "TileAtlas",
        VramCategory::Bc7Atlas => "Bc7Atlas",
        VramCategory::ExternalTexture => "ExternalTexture",
        VramCategory::VideoSurface => "VideoSurface",
        VramCategory::CustomViewport => "CustomViewport",
        VramCategory::BackdropBlur => "BackdropBlur",
        VramCategory::Swapchain => "Swapchain",
        VramCategory::PersistentPool => "PersistentPool",
        VramCategory::TransientRing => "TransientRing",
        VramCategory::Staging => "Staging",
    }
}

fn escape_json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// 计算 `DevToolsPanel::Vram` 的响应式几何切分（`720px` 宽/窄断点）。
#[must_use]
pub(super) fn compute_vram_panel_layout(
    state: &DevToolsState,
    viewport: Vec2,
) -> DevToolsPanelLayout {
    let panel_rect = state.panel_rect(viewport);
    if panel_rect.size.x <= 1.0 || panel_rect.size.y <= 1.0 {
        return DevToolsPanelLayout {
            panel_rect,
            ..DevToolsPanelLayout::default()
        };
    }

    let (resize_handle_rect, inner_x, inner_y, inner_w, inner_h) = match state.dock {
        DevToolsDockSide::Right => {
            let handle_w = SPLIT_HANDLE.min(panel_rect.size.x);
            (
                Rect::new(
                    panel_rect.origin.x,
                    panel_rect.origin.y,
                    handle_w,
                    panel_rect.size.y,
                ),
                panel_rect.origin.x + handle_w,
                panel_rect.origin.y,
                (panel_rect.size.x - handle_w).max(0.0),
                panel_rect.size.y,
            )
        }
        DevToolsDockSide::Left => {
            let handle_w = SPLIT_HANDLE.min(panel_rect.size.x);
            let inner_w = (panel_rect.size.x - handle_w).max(0.0);
            (
                Rect::new(
                    panel_rect.origin.x + inner_w,
                    panel_rect.origin.y,
                    handle_w,
                    panel_rect.size.y,
                ),
                panel_rect.origin.x,
                panel_rect.origin.y,
                inner_w,
                panel_rect.size.y,
            )
        }
        DevToolsDockSide::Bottom => {
            let handle_h = SPLIT_HANDLE.min(panel_rect.size.y);
            (
                Rect::new(
                    panel_rect.origin.x,
                    panel_rect.origin.y,
                    panel_rect.size.x,
                    handle_h,
                ),
                panel_rect.origin.x,
                panel_rect.origin.y + handle_h,
                panel_rect.size.x,
                (panel_rect.size.y - handle_h).max(0.0),
            )
        }
        DevToolsDockSide::Undocked => (
            Rect::ZERO,
            panel_rect.origin.x,
            panel_rect.origin.y,
            panel_rect.size.x,
            panel_rect.size.y,
        ),
    };

    let toolbar_h = TOOLBAR_HEIGHT.min(inner_h);
    let toolbar_rect = Rect::new(inner_x, inner_y, inner_w, toolbar_h);
    let mut cur_y = inner_y + toolbar_h;
    let mut rem_h = (inner_h - toolbar_h).max(0.0);

    let overview_h = if inner_w >= VRAM_OVERVIEW_WRAP_WIDTH {
        VRAM_OVERVIEW_HEIGHT_WIDE
    } else {
        VRAM_OVERVIEW_HEIGHT_NARROW
    };
    let controls_h = if inner_w >= VRAM_CONTROLS_WRAP_WIDTH {
        VRAM_CONTROLS_HEIGHT_WIDE
    } else {
        VRAM_CONTROLS_HEIGHT_NARROW
    };
    let header_h = (overview_h + controls_h).min(rem_h);
    let search_rect = Rect::new(inner_x, cur_y, inner_w, header_h);
    cur_y += header_h;
    rem_h = (rem_h - header_h).max(0.0);

    let split_ratio = if state.vram.split_ratio.is_finite() {
        state
            .vram
            .split_ratio
            .clamp(DEVTOOLS_MIN_SPLIT_RATIO, DEVTOOLS_MAX_SPLIT_RATIO)
    } else {
        DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO
    };

    let (tree_rect, splitter_rect, detail_rect) = if inner_w >= VRAM_RESPONSIVE_BREAKPOINT {
        let split_w = SPLIT_HANDLE.min(inner_w);
        let avail_w = (inner_w - split_w).max(0.0);
        let left_w = (avail_w * split_ratio).round().clamp(0.0, avail_w);
        let right_w = (avail_w - left_w).max(0.0);
        (
            Rect::new(inner_x, cur_y, left_w, rem_h),
            Rect::new(inner_x + left_w, cur_y, split_w, rem_h),
            Rect::new(inner_x + left_w + split_w, cur_y, right_w, rem_h),
        )
    } else {
        let split_h = SPLIT_HANDLE.min(rem_h);
        let avail_h = (rem_h - split_h).max(0.0);
        let top_h = (avail_h * split_ratio).round().clamp(0.0, avail_h);
        let bot_h = (avail_h - top_h).max(0.0);
        (
            Rect::new(inner_x, cur_y, inner_w, top_h),
            Rect::new(inner_x, cur_y + top_h, inner_w, split_h),
            Rect::new(inner_x, cur_y + top_h + split_h, inner_w, bot_h),
        )
    };

    DevToolsPanelLayout {
        panel_rect,
        resize_handle_rect,
        toolbar_rect,
        search_rect,
        tree_rect,
        splitter_rect,
        tab_bar_rect: Rect::ZERO,
        detail_rect,
        breadcrumb_rect: Rect::ZERO,
    }
}

/// 树/列表可见行模型。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum VramVisibleRow {
    Category {
        category: VramCategory,
        total_bytes: u64,
        resource_count: usize,
        expanded: bool,
    },
    Resource {
        resource_index: usize,
        depth: u16,
        expanded: bool,
        has_children: bool,
    },
    SubItem {
        resource_id: u64,
        sub_item_index: u32,
        depth: u16,
    },
    SubItemShowAll {
        resource_id: u64,
        shown: usize,
        total: usize,
        depth: u16,
    },
    EmptyCategory {
        depth: u16,
    },
}

fn sub_item_matches_query(matcher: &SearchMatcher, item: &VramSubItem, query: &str) -> bool {
    let fields = [
        SearchField::new(&item.label, 100),
        SearchField::new(&item.meta, 80),
    ];
    matcher.match_fields(&fields, query).is_some()
}

fn resource_matches_query(
    matcher: &SearchMatcher,
    res: &VramResourceSummary,
    query: &str,
    sub_items: Option<&[VramSubItem]>,
    strings: &DevToolsStrings,
) -> bool {
    if query.is_empty() {
        return true;
    }
    let display = format_vram_resource_display_name(res, strings);
    let mut id_buf = [0u8; 21];
    let id_str = crate::format_hash_u64(res.id, &mut id_buf);
    let fields = [
        SearchField::new(res.debug_label.as_deref().unwrap_or(""), 100),
        SearchField::new(&display, 90),
        SearchField::new(&res.format, 70),
        SearchField::new(id_str, 60),
    ];
    if matcher.match_fields(&fields, query).is_some() {
        return true;
    }
    if let Some(items) = sub_items {
        for item in items {
            if sub_item_matches_query(matcher, item, query) {
                return true;
            }
        }
    }
    false
}

fn compare_resources(
    a: &VramResourceSummary,
    b: &VramResourceSummary,
    by: VramSortBy,
    order: VramSortOrder,
    strings: &DevToolsStrings,
) -> Ordering {
    let base = match by {
        VramSortBy::Bytes => a.allocation_bytes.cmp(&b.allocation_bytes),
        VramSortBy::Name => {
            let na = format_vram_resource_display_name(a, strings);
            let nb = format_vram_resource_display_name(b, strings);
            crate::cmp_ascii_ignore_case(&na, &nb)
        }
        VramSortBy::Format => a.format.cmp(&b.format),
        VramSortBy::Category => a.category.index().cmp(&b.category.index()),
    };
    let ordered = match order {
        VramSortOrder::Asc => base,
        VramSortOrder::Desc => base.reverse(),
    };
    ordered.then_with(|| a.id.cmp(&b.id))
}

fn filtered_sorted_resource_indices(
    snapshot: &GpuVramInventorySnapshot,
    state: &VramInspectorState,
    strings: &DevToolsStrings,
) -> Vec<usize> {
    let query = state.search_query().trim();
    let matcher = SearchMatcher::new();
    let mut indices: Vec<usize> = snapshot
        .resources
        .iter()
        .enumerate()
        .filter(|(_, res)| {
            if let Some(cat) = state.category_filter
                && res.category != cat
            {
                return false;
            }
            resource_matches_query(&matcher, res, query, None, strings)
        })
        .map(|(i, _)| i)
        .collect();

    if state.sort_by == VramSortBy::Name {
        // 按名称排序时仅预格式化一次展示名（O(N) 替代 O(N log N) 次格式化与小写化）。
        let mut keyed: Vec<(usize, String)> = indices
            .into_iter()
            .map(|i| {
                (
                    i,
                    format_vram_resource_display_name(&snapshot.resources[i], strings),
                )
            })
            .collect();
        keyed.sort_by(|(ia, na), (ib, nb)| {
            let base = crate::cmp_ascii_ignore_case(na, nb);
            let ordered = match state.sort_order {
                VramSortOrder::Asc => base,
                VramSortOrder::Desc => base.reverse(),
            };
            ordered.then_with(|| snapshot.resources[*ia].id.cmp(&snapshot.resources[*ib].id))
        });
        return keyed.into_iter().map(|(i, _)| i).collect();
    }

    indices.sort_by(|&ia, &ib| {
        compare_resources(
            &snapshot.resources[ia],
            &snapshot.resources[ib],
            state.sort_by,
            state.sort_order,
            strings,
        )
    });
    indices
}

fn build_visible_rows(
    snapshot: &GpuVramInventorySnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
) -> Vec<VramVisibleRow> {
    let query = state.vram.search_query().trim();
    let search_active = !query.is_empty();
    let matcher = SearchMatcher::new();

    if state.vram.view_mode == VramViewMode::List {
        let mut indices: Vec<usize> = snapshot
            .resources
            .iter()
            .enumerate()
            .filter(|(_, res)| {
                if let Some(cat) = state.vram.category_filter
                    && res.category != cat
                {
                    return false;
                }
                let subs = snapshot.vram_sub_items_slice(res.id);
                resource_matches_query(&matcher, res, query, subs, strings)
            })
            .map(|(i, _)| i)
            .collect();

        indices.sort_by(|&ia, &ib| {
            compare_resources(
                &snapshot.resources[ia],
                &snapshot.resources[ib],
                state.vram.sort_by,
                state.vram.sort_order,
                strings,
            )
        });

        return indices
            .into_iter()
            .map(|resource_index| VramVisibleRow::Resource {
                resource_index,
                depth: 0,
                expanded: false,
                has_children: false,
            })
            .collect();
    }

    let mut rows = Vec::new();
    for cat in VramCategory::ALL {
        if let Some(filter_cat) = state.vram.category_filter
            && cat != filter_cat
        {
            continue;
        }
        let mut cat_resources: Vec<usize> = snapshot
            .resources
            .iter()
            .enumerate()
            .filter(|(_, r)| r.category == cat)
            .filter(|(_, r)| {
                resource_matches_query(
                    &matcher,
                    r,
                    query,
                    snapshot.vram_sub_items_slice(r.id),
                    strings,
                )
            })
            .map(|(i, _)| i)
            .collect();

        if search_active && cat_resources.is_empty() {
            continue;
        }

        cat_resources.sort_by(|&ia, &ib| {
            compare_resources(
                &snapshot.resources[ia],
                &snapshot.resources[ib],
                state.vram.sort_by,
                state.vram.sort_order,
                strings,
            )
        });

        let total_bytes: u64 = if search_active {
            cat_resources
                .iter()
                .map(|&idx| snapshot.resources[idx].allocation_bytes)
                .sum()
        } else {
            snapshot.bytes_for(cat)
        };
        let expanded = search_active
            || state.vram.expanded_categories.contains(&cat)
            || (total_bytes > 0 && !state.vram.initialized_categories.contains(&cat));

        rows.push(VramVisibleRow::Category {
            category: cat,
            total_bytes,
            resource_count: cat_resources.len(),
            expanded,
        });

        if !expanded {
            continue;
        }
        if cat_resources.is_empty() {
            rows.push(VramVisibleRow::EmptyCategory { depth: 1 });
            continue;
        }

        for res_idx in cat_resources {
            let res = &snapshot.resources[res_idx];
            let has_children = res.sub_item_count > 0;
            let page_expanded = state.vram.expanded_pages.contains(&res.id);
            rows.push(VramVisibleRow::Resource {
                resource_index: res_idx,
                depth: 1,
                expanded: page_expanded,
                has_children,
            });

            if page_expanded && has_children {
                let Some(subs) = snapshot.vram_sub_items_slice(res.id) else {
                    continue;
                };
                let matching: Vec<u32> = if search_active {
                    subs.iter()
                        .enumerate()
                        .filter(|(_, item)| sub_item_matches_query(&matcher, item, query))
                        .map(|(i, _)| i as u32)
                        .collect()
                } else {
                    (0..subs.len() as u32).collect()
                };

                let total = matching.len();
                let uncapped = state.vram.uncapped_pages.contains(&res.id);
                let shown = if uncapped {
                    total
                } else {
                    total.min(VRAM_PAGE_SOFT_CAP)
                };

                for &sub_idx in matching.iter().take(shown) {
                    rows.push(VramVisibleRow::SubItem {
                        resource_id: res.id,
                        sub_item_index: sub_idx,
                        depth: 2,
                    });
                }
                if shown < total {
                    rows.push(VramVisibleRow::SubItemShowAll {
                        resource_id: res.id,
                        shown,
                        total,
                        depth: 2,
                    });
                }
            }
        }
    }
    rows
}

trait VramSnapshotExt {
    fn vram_sub_items_slice(&self, _resource_id: u64) -> Option<&[VramSubItem]> {
        None
    }
}

impl VramSnapshotExt for GpuVramInventorySnapshot {}

pub(super) struct VramRowsContext<'a> {
    pub(super) snapshot: &'a GpuVramInventorySnapshot,
    pub(super) sub_items_map: &'a rustc_hash::FxHashMap<u64, std::sync::Arc<[VramSubItem]>>,
}

pub(super) fn build_visible_rows_with_subs(
    ctx: &VramRowsContext<'_>,
    state: &DevToolsState,
    strings: &DevToolsStrings,
) -> Vec<VramVisibleRow> {
    let query = state.vram.search_query().trim();
    let search_active = !query.is_empty();
    let matcher = SearchMatcher::new();

    if state.vram.view_mode == VramViewMode::List {
        let mut indices: Vec<usize> = ctx
            .snapshot
            .resources
            .iter()
            .enumerate()
            .filter(|(_, res)| {
                if let Some(cat) = state.vram.category_filter
                    && res.category != cat
                {
                    return false;
                }
                let subs = ctx.sub_items_map.get(&res.id).map(|s| s.as_ref());
                resource_matches_query(&matcher, res, query, subs, strings)
            })
            .map(|(i, _)| i)
            .collect();

        indices.sort_by(|&ia, &ib| {
            compare_resources(
                &ctx.snapshot.resources[ia],
                &ctx.snapshot.resources[ib],
                state.vram.sort_by,
                state.vram.sort_order,
                strings,
            )
        });

        return indices
            .into_iter()
            .map(|resource_index| VramVisibleRow::Resource {
                resource_index,
                depth: 0,
                expanded: false,
                has_children: false,
            })
            .collect();
    }

    let mut rows = Vec::new();
    for cat in VramCategory::ALL {
        if let Some(filter_cat) = state.vram.category_filter
            && cat != filter_cat
        {
            continue;
        }
        let mut cat_resources: Vec<usize> = ctx
            .snapshot
            .resources
            .iter()
            .enumerate()
            .filter(|(_, r)| r.category == cat)
            .filter(|(_, r)| {
                let subs = ctx.sub_items_map.get(&r.id).map(|s| s.as_ref());
                resource_matches_query(&matcher, r, query, subs, strings)
            })
            .map(|(i, _)| i)
            .collect();

        if search_active && cat_resources.is_empty() {
            continue;
        }

        cat_resources.sort_by(|&ia, &ib| {
            compare_resources(
                &ctx.snapshot.resources[ia],
                &ctx.snapshot.resources[ib],
                state.vram.sort_by,
                state.vram.sort_order,
                strings,
            )
        });

        let total_bytes: u64 = if search_active {
            cat_resources
                .iter()
                .map(|&idx| ctx.snapshot.resources[idx].allocation_bytes)
                .sum()
        } else {
            ctx.snapshot.bytes_for(cat)
        };
        let expanded = search_active
            || state.vram.expanded_categories.contains(&cat)
            || (total_bytes > 0 && !state.vram.initialized_categories.contains(&cat));

        rows.push(VramVisibleRow::Category {
            category: cat,
            total_bytes,
            resource_count: cat_resources.len(),
            expanded,
        });

        if !expanded {
            continue;
        }
        if cat_resources.is_empty() {
            rows.push(VramVisibleRow::EmptyCategory { depth: 1 });
            continue;
        }

        for res_idx in cat_resources {
            let res = &ctx.snapshot.resources[res_idx];
            let has_children = res.sub_item_count > 0;
            let page_expanded = state.vram.expanded_pages.contains(&res.id);
            rows.push(VramVisibleRow::Resource {
                resource_index: res_idx,
                depth: 1,
                expanded: page_expanded,
                has_children,
            });

            if page_expanded && has_children {
                let Some(subs) = ctx.sub_items_map.get(&res.id) else {
                    continue;
                };
                let matching: Vec<u32> = if search_active {
                    subs.iter()
                        .enumerate()
                        .filter(|(_, item)| sub_item_matches_query(&matcher, item, query))
                        .map(|(i, _)| i as u32)
                        .collect()
                } else {
                    (0..subs.len() as u32).collect()
                };

                let total = matching.len();
                let uncapped = state.vram.uncapped_pages.contains(&res.id);
                let shown = if uncapped {
                    total
                } else {
                    total.min(VRAM_PAGE_SOFT_CAP)
                };

                for &sub_idx in matching.iter().take(shown) {
                    rows.push(VramVisibleRow::SubItem {
                        resource_id: res.id,
                        sub_item_index: sub_idx,
                        depth: 2,
                    });
                }
                if shown < total {
                    rows.push(VramVisibleRow::SubItemShowAll {
                        resource_id: res.id,
                        shown,
                        total,
                        depth: 2,
                    });
                }
            }
        }
    }
    rows
}

/// 发射完整的 `DevToolsPanel::Vram` 主工作区。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_vram_panel(
    layout: &DevToolsPanelLayout,
    toolbar_anchors: ToolbarEmitAnchors,
    snapshot: &super::DevToolsSnapshot,
    state: &DevToolsState,
    z_bg: u16,
    z_chrome: u16,
    z_chrome_text: u16,
    z_content: u16,
    z_content_text: u16,
    z_handle: u16,
    mut out: WidgetOutput,
    mut emitter: SpanTextEmitter<'_, '_>,
    toolbar_tooltips: &[(u64, Rect, &'static str)],
) -> DevToolsPanelOutput {
    let strings = &DevToolsStrings::for_locale(state.locale);
    let mut local_tooltips: Vec<(u64, Rect, &'static str)> = toolbar_tooltips.to_vec();

    // 兜底补齐 VRAM 面板停靠外边缘拖拽热区与视觉条（若调用方尚未提前发射）。
    let resize_key = devtools_resize_handle_key();
    if !out.sub_hits.iter().any(|h| h.node == resize_key) {
        emit_dock_resize_splitter(layout, state, z_handle, &mut out, &mut emitter);
    }

    // 1. 顶部总览区 + VRAM 工具栏。
    let overview_h = if layout.panel_rect.size.x >= VRAM_OVERVIEW_WRAP_WIDTH {
        VRAM_OVERVIEW_HEIGHT_WIDE
    } else {
        VRAM_OVERVIEW_HEIGHT_NARROW
    };
    let overview_rect = Rect::new(
        layout.search_rect.origin.x,
        layout.search_rect.origin.y,
        layout.search_rect.size.x,
        overview_h.min(layout.search_rect.size.y),
    );
    let controls_rect = Rect::new(
        layout.search_rect.origin.x,
        overview_rect.max().y,
        layout.search_rect.size.x,
        (layout.search_rect.size.y - overview_rect.size.y).max(0.0),
    );

    if let Some(inv) = snapshot.vram_inventory.as_ref() {
        emit_vram_overview_strip(
            overview_rect,
            inv,
            state,
            strings,
            z_chrome,
            z_chrome_text,
            &mut out,
            &mut emitter,
            &mut local_tooltips,
        );
    } else {
        out.primitives.push(outlined(
            overview_rect,
            0.0,
            Token::SURFACE_RAISED,
            Token::DIVIDER,
            1.0,
            0.0,
            z_chrome,
        ));
        emitter.push_plain(
            &mut out,
            strings.vram_no_snapshot,
            overview_rect,
            11.0,
            500,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_chrome_text,
        );
    }

    let total_resource_count = snapshot
        .vram_inventory
        .as_ref()
        .map_or(0, |inv| inv.resources.len());
    let (cat_btn_rect, sort_btn_rect) = emit_vram_controls_bar(
        controls_rect,
        total_resource_count,
        state,
        strings,
        z_chrome,
        z_chrome_text,
        &mut out,
        &mut emitter,
        &mut local_tooltips,
    );

    // 2. 左侧/上方：Tree / List 虚拟滚动区（F6 地标分区 + 容器级单 FocusNode）。
    let has_list_landmark = layout.tree_rect.size.x > 4.0 && layout.tree_rect.size.y > 4.0;
    if has_list_landmark {
        emitter
            .focus_payload
            .begin_scope(FocusScope::new(DEVTOOLS_VRAM_LIST_LANDMARK_SCOPE_ID).with_landmark(true));
        emitter.focus_payload.push_node(
            FocusNode::new(DEVTOOLS_VRAM_LIST_FOCUS_ID).with_activation(ActivationPolicy::Custom),
        );
        emitter.focus_payload.push_visual(
            DEVTOOLS_VRAM_LIST_FOCUS_ID,
            FocusVisualSpec::new(layout.tree_rect, 2.0),
            None,
        );
    }
    if layout.tree_rect.size.x > 0.0 && layout.tree_rect.size.y > 0.0 {
        out.primitives.push(surface(
            layout.tree_rect,
            0.0,
            Token::SURFACE_SUNKEN,
            z_bg + 2,
        ));
    }

    let (tree_content_height, tree_content_width, list_viewport, tree_start) =
        if let Some(inv) = snapshot.vram_inventory.as_ref() {
            let ctx = VramRowsContext {
                snapshot: inv,
                sub_items_map: &snapshot.vram_sub_items,
            };
            let rows = build_visible_rows_with_subs(&ctx, state, strings);
            emit_vram_list_pane(
                layout.tree_rect,
                &rows,
                inv,
                snapshot,
                state,
                strings,
                z_content,
                z_content_text,
                &mut out,
                &mut emitter,
            )
        } else {
            let start = out.primitives.len();
            emitter.push_plain(
                &mut out,
                strings.vram_no_snapshot,
                layout.tree_rect,
                11.0,
                500,
                AlignX::Center,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_content_text,
            );
            (0.0, layout.tree_rect.size.x, layout.tree_rect, start)
        };
    let tree_end = out.primitives.len();
    if has_list_landmark {
        emitter.focus_payload.end_scope();
    }

    // 显式声明 ScrollPersistence::Ephemeral（ADR-0062）：
    // Tree 模式已由 `TreeView` 发射垂直+水平滚动条，此处注册双向滚动容器；List 模式保持垂直表格滚动。
    if state.vram.view_mode == VramViewMode::Tree && snapshot.vram_inventory.is_some() {
        out.scroll_areas.push(ScrollableArea::both(
            devtools_vram_list_scroll_key(),
            list_viewport,
            Vec2::new(
                tree_content_width.max(list_viewport.size.x),
                tree_content_height.max(list_viewport.size.y),
            ),
            ScrollPersistence::Ephemeral,
        ));
    } else {
        out.scroll_areas.push(state.vram_list_scrollable_area(
            devtools_vram_list_scroll_key(),
            list_viewport,
            tree_content_height,
        ));
        emitter
            .focus_payload
            .extend(super::emit::emit_devtools_vertical_scrollbar(
                &mut out,
                devtools_vram_list_scroll_key(),
                list_viewport,
                tree_content_height,
                state.vram.list_scroll.offset().y,
                state.hovered_key,
                z_content_text + 6,
            ));
    }

    // 3. 内部分割条（列表/预览区，统一经 emit_splitter_bar 渲染）。
    if layout.splitter_rect.size.x > 0.0 && layout.splitter_rect.size.y > 0.0 {
        let axis = if layout.splitter_rect.size.x <= layout.splitter_rect.size.y {
            ScrollAxis::Horizontal
        } else {
            ScrollAxis::Vertical
        };
        let split_ratio = if state.vram.split_ratio.is_finite() {
            state
                .vram
                .split_ratio
                .clamp(DEVTOOLS_MIN_SPLIT_RATIO, DEVTOOLS_MAX_SPLIT_RATIO)
        } else {
            DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO
        };
        emit_internal_splitter(
            devtools_splitter_handle_key(),
            layout.splitter_rect,
            axis,
            state.hovered_key == Some(devtools_splitter_handle_key()),
            state.splitting,
            "VRAM list and preview splitter",
            (
                f64::from(split_ratio * 100.0),
                f64::from(DEVTOOLS_MIN_SPLIT_RATIO * 100.0),
                f64::from(DEVTOOLS_MAX_SPLIT_RATIO * 100.0),
                Some(f64::from(DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO * 100.0)),
            ),
            z_handle,
            &mut out,
            &mut emitter,
        );
    }

    // 4. 右侧/下方：预览区 + 底部紧凑属性卡。
    if layout.detail_rect.size.x > 0.0 && layout.detail_rect.size.y > 0.0 {
        out.primitives
            .push(surface(layout.detail_rect, 0.0, Token::SURFACE, z_bg + 2));
    }

    let (
        props_viewport,
        props_content_height,
        props_start,
        ch_btn_rect,
        preview_canvas_rect,
        preview_binding,
        preview_prim_idx,
    ) = emit_vram_right_pane(
        layout.detail_rect,
        layout.panel_rect.size.x,
        snapshot,
        state,
        strings,
        z_content,
        z_content_text,
        z_chrome,
        z_chrome_text,
        &mut out,
        &mut emitter,
        &mut local_tooltips,
    );
    let detail_start = props_start;
    let detail_end = out.primitives.len();

    out.scroll_areas.push(state.vram_props_scrollable_area(
        devtools_vram_props_scroll_key(),
        props_viewport,
        props_content_height,
    ));
    emitter
        .focus_payload
        .extend(super::emit::emit_devtools_vertical_scrollbar(
            &mut out,
            devtools_vram_props_scroll_key(),
            props_viewport,
            props_content_height,
            state.vram.props_scroll.offset().y,
            state.hovered_key,
            z_content_text + 6,
        ));

    // 5. 顶栏与 VRAM 下拉菜单。
    if state.dock_menu_open || state.target_menu_open || state.panel_add_menu_open {
        emit_toolbar_active_dropdown(
            state,
            toolbar_anchors,
            snapshot.viewport,
            DevToolsZLayer::ToolbarDropdown.z(),
            &mut out,
            &mut emitter,
        );
    } else if state.vram.category_dropdown_open {
        let anchor = Vec2::new(cat_btn_rect.origin.x, cat_btn_rect.max().y + 2.0);
        emit_vram_category_dropdown(
            anchor,
            snapshot.viewport,
            state.vram.category_filter,
            total_resource_count,
            state.hovered_key,
            strings,
            DevToolsZLayer::SubDropdown.z(),
            &mut out,
            &mut emitter,
        );
    } else if state.vram.sort_dropdown_open {
        let anchor = Vec2::new(sort_btn_rect.origin.x, sort_btn_rect.max().y + 2.0);
        emit_vram_sort_dropdown(
            anchor,
            snapshot.viewport,
            state.vram.sort_by,
            state.hovered_key,
            strings,
            DevToolsZLayer::SubDropdown.z(),
            &mut out,
            &mut emitter,
        );
    } else if state.vram.channel_dropdown_open {
        let anchor = Vec2::new(ch_btn_rect.origin.x, ch_btn_rect.max().y + 2.0);
        let selected_is_r8 = find_selected_resource(snapshot, state)
            .is_some_and(|r| vram_format_is_single_channel_r8(&r.format));
        emit_vram_channel_dropdown(
            anchor,
            snapshot.viewport,
            state.vram.channel,
            selected_is_r8,
            state.hovered_key,
            DevToolsZLayer::SubDropdown.z(),
            &mut out,
            &mut emitter,
        );
    }

    // 5.5 VRAM 上下文菜单（资源行 / 纹理预览画布 / 属性卡右键或 Shift+F10/Menu 唤起）。
    let (
        context_menu_rect,
        context_menu_item_rects,
        context_submenu_rect,
        context_submenu_item_rects,
    ) = if state.context_menu.open && !state.context_menu.items.is_empty() {
        super::emit::emit_context_menu(
            &state.context_menu,
            snapshot.viewport,
            DevToolsZLayer::ContextMenu.z(),
            &mut out,
            &mut emitter,
        )
    } else {
        (Rect::ZERO, Vec::new(), None, Vec::new())
    };

    // 6. 轻量原生 Toast（导出反馈或复制反馈，严格锚定在右侧预览画布区内，绝不遮挡属性面板或越入左侧资源树）。
    let toast_bounds = if preview_canvas_rect.size.x >= 80.0 && preview_canvas_rect.size.y >= 36.0 {
        preview_canvas_rect
    } else {
        layout.detail_rect
    };
    emit_vram_toast(
        toast_bounds,
        state,
        DevToolsZLayer::Toast.z(),
        &mut out,
        &mut emitter,
    );

    // 7. 悬停 Tooltip（含堆叠条悬停分段 Tooltip）。
    if !state.dock_menu_open
        && !state.target_menu_open
        && !state.panel_add_menu_open
        && !state.vram.category_dropdown_open
        && !state.vram.sort_dropdown_open
        && !state.vram.channel_dropdown_open
        && !state.context_menu.open
        && let Some(hovered_key) = state.hovered_key
        && let Some(&(_, anchor_rect, label)) =
            local_tooltips.iter().find(|(k, _, _)| *k == hovered_key)
    {
        emit_native_tooltip(
            hovered_key,
            anchor_rect,
            label,
            layout.panel_rect,
            DevToolsZLayer::Tooltip.z(),
            &mut out,
            &mut emitter,
        );
    }

    let _ = build_visible_rows;

    let preview_slot_0 = preview_binding.as_ref().map(|b| {
        let res_meta = snapshot
            .vram_inventory
            .as_ref()
            .and_then(|inv| inv.resources.iter().find(|r| r.id == b.resource_id));
        unbound_gpu::PreviewSlotBinding {
            slot_index: 0,
            source: unbound_gpu::PreviewSlotSource::VramResource {
                resource_id: b.resource_id,
            },
            bindless_slot: res_meta.and_then(|r| r.bindless_slot.or(r.layer_index)),
            extent: res_meta.map_or((0, 0), |r| (r.width, r.height)),
            is_depth: false,
            uv_min: b.uv_min,
            uv_max: b.uv_max,
        }
    });

    let focus_payload =
        super::emit::finalize_devtools_focus_payload(layout, state, &out, emitter.focus_payload);
    DevToolsPanelOutput {
        output: out,
        layout: *layout,
        tree_clip_rect: list_viewport,
        detail_clip_rect: props_viewport,
        tree_primitive_range: tree_start..tree_end,
        detail_primitive_range: detail_start..detail_end,
        tree_content_height,
        detail_content_height: props_content_height,
        selectable_spans: emitter.spans,
        context_menu_rect,
        context_menu_item_rects,
        context_submenu_rect,
        context_submenu_item_rects,
        vram_preview_binding: preview_binding,
        vram_preview_primitive_index: preview_prim_idx,
        preview_slots: [preview_slot_0, None],
        preview_primitive_indices: [preview_prim_idx, None],
        frame_events_content_height: 0.0,
        frame_inspector_content_height: 0.0,
        frame_layout: None,
        focus_payload,
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_overview_strip(
    rect: Rect,
    inv: &GpuVramInventorySnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltips: &mut Vec<(u64, Rect, &'static str)>,
) {
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 {
        return;
    }
    out.primitives.push(outlined(
        rect,
        0.0,
        Token::SURFACE_RAISED,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome,
    ));

    let pad_x = 10.0;
    let inner_x = rect.origin.x + pad_x;
    let inner_w = (rect.size.x - pad_x * 2.0).max(0.0);
    let top_y = rect.origin.y + 6.0;

    // 左侧指标行：Tracked Total + Driver Usage/Budget + Delta + SW Badge。
    let mut cur_x = inner_x;
    let tracked_str = format!(
        "{}: {}",
        strings.vram_tracked_total,
        format_bytes(inv.budget.tracked_total_bytes)
    );
    let tracked_w = (emitter.measure_width(&tracked_str, 11.0, 600) + 8.0).min(inner_w * 0.45);
    emitter.push_plain(
        out,
        &tracked_str,
        Rect::new(cur_x, top_y, tracked_w, 18.0),
        11.0,
        600,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
    );
    cur_x += tracked_w + 8.0;

    if inv.budget.availability == VramBudgetAvailability::Available
        && let (Some(usage), Some(budget)) = (
            inv.budget.driver_usage_bytes,
            inv.budget.driver_budget_bytes,
        )
    {
        let ratio = if budget > 0 {
            usage as f32 / budget as f32
        } else {
            0.0
        };
        let badge_rgba = if ratio >= 0.95 {
            BUDGET_CRIT_RGBA
        } else if ratio >= 0.85 {
            BUDGET_WARN_RGBA
        } else {
            BUDGET_OK_RGBA
        };
        let driver_str = format!(
            "{}: {} / {}",
            strings.vram_driver_label,
            format_bytes(usage),
            format_bytes(budget)
        );
        let dw = (emitter.measure_width(&driver_str, 10.5, 500) + 16.0).min(inner_w * 0.42);
        if cur_x + dw <= rect.max().x - pad_x {
            let dot_rect = Rect::new(cur_x, top_y + 5.0, 8.0, 8.0);
            push_rgba_rect(&mut out.primitives, dot_rect, badge_rgba, 4.0, z_chrome + 2);
            emitter.push_plain(
                out,
                &driver_str,
                Rect::new(cur_x + 12.0, top_y, (dw - 12.0).max(0.0), 18.0),
                10.5,
                500,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
            cur_x += dw + 8.0;
        }
    }

    if let Some(delta) = inv.budget.uncategorized_delta_bytes
        && delta > 0
    {
        let delta_str = format!(
            "{}: {}",
            strings.vram_uncategorized_label,
            format_bytes(delta)
        );
        let dw = (emitter.measure_width(&delta_str, 10.0, 500) + 22.0).min(inner_w * 0.35);
        if cur_x + dw <= rect.max().x - pad_x {
            emitter.push_plain(
                out,
                &delta_str,
                Rect::new(cur_x, top_y, (dw - 18.0).max(0.0), 18.0),
                10.0,
                500,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
            let info_rect = Rect::new(cur_x + dw - 16.0, top_y + 1.0, 16.0, 16.0);
            push_fluent_icon(
                out,
                FluentIcon::Info,
                info_rect,
                12.0,
                Token::TEXT_SECONDARY,
                z_text,
            );
            let info_key = devtools_vram_delta_info_key();
            out.sub_hits.push(
                HitRegion::new(info_key, DEBUG_LAYER, u32::from(z_chrome + 4), info_rect)
                    .with_cursor(CursorKind::Pointer),
            );
            tooltips.push((info_key, info_rect, strings.vram_uncategorized_tooltip));
            cur_x += dw + 6.0;
        }
    }

    if inv.budget.is_software_rasterizer {
        let sw_w = (emitter.measure_width(strings.vram_sw_rasterizer_badge, 10.0, 600) + 18.0)
            .ceil()
            .max(52.0);
        if cur_x + sw_w <= rect.max().x - pad_x {
            let sw_rect = Rect::new(cur_x, top_y, sw_w, 18.0);
            let badge_desc = BadgeDesc::new(sw_rect, strings.vram_sw_rasterizer_badge)
                .variant(BadgeVariant::Warning);
            emit_native_badge(
                out,
                emitter,
                &badge_desc,
                strings.vram_sw_rasterizer_badge,
                10.0,
                600,
                z_chrome + 1,
            );
        }
    }

    // 12 类彩色堆叠占比条（极小非零段保底 3px）。
    let bar_y = rect.max().y - 18.0;
    let bar_rect = Rect::new(inner_x, bar_y, inner_w, 10.0);
    out.primitives.push(outlined(
        bar_rect,
        3.0,
        Token::SURFACE_SUNKEN,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome + 1,
    ));

    let total = inv.category_sum();
    if total > 0 && inner_w > 6.0 {
        let non_zero: Vec<(VramCategory, u64)> = VramCategory::ALL
            .iter()
            .copied()
            .filter_map(|cat| {
                let b = inv.bytes_for(cat);
                (b > 0).then_some((cat, b))
            })
            .collect();

        if !non_zero.is_empty() {
            let gap = 1.0_f32;
            let total_gaps = gap * ((non_zero.len().saturating_sub(1)) as f32);
            let usable_w = (inner_w - 2.0 - total_gaps).max(1.0);
            let min_seg = 3.0_f32.min(usable_w / (non_zero.len() as f32));

            let mut seg_widths: Vec<f32> = non_zero
                .iter()
                .map(|(_, b)| ((*b as f64 / total as f64) as f32 * usable_w).max(min_seg))
                .collect();
            let sum_w: f32 = seg_widths.iter().sum();
            if sum_w > usable_w && sum_w > 0.0 {
                let scale = usable_w / sum_w;
                for w in &mut seg_widths {
                    *w = (*w * scale).max(1.0);
                }
            }

            let mut sx = inner_x + 1.0;
            for ((cat, _), sw) in non_zero.iter().zip(seg_widths.iter().copied()) {
                let seg_rect = Rect::new(sx, bar_y + 1.0, sw, 8.0);
                let mut rgba = VRAM_CATEGORY_COLORS[cat.index()];
                if let Some(active) = state.vram.category_filter
                    && active != *cat
                {
                    rgba[3] = 85;
                }
                push_rgba_rect(&mut out.primitives, seg_rect, rgba, 1.5, z_chrome + 2);
                if state.vram.category_filter == Some(*cat)
                    || state.vram.hovered_category == Some(*cat)
                {
                    out.primitives.push(outlined(
                        seg_rect,
                        1.5,
                        Token::NONE,
                        Token::PRIMARY,
                        1.0,
                        0.0,
                        z_chrome + 3,
                    ));
                }
                let seg_key = devtools_vram_stacked_segment_key(*cat);
                out.sub_hits.push(
                    HitRegion::new(seg_key, DEBUG_LAYER, u32::from(z_chrome + 4), seg_rect)
                        .with_cursor(CursorKind::Pointer),
                );
                tooltips.push((seg_key, seg_rect, vram_category_label(*cat, strings)));
                sx += sw + gap;
            }
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_controls_bar(
    rect: Rect,
    total_resource_count: usize,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltips: &mut Vec<(u64, Rect, &'static str)>,
) -> (Rect, Rect) {
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 {
        return (Rect::ZERO, Rect::ZERO);
    }
    out.primitives.push(outlined(
        rect,
        0.0,
        Token::SURFACE,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome,
    ));

    let wrapped = rect.size.x < VRAM_CONTROLS_WRAP_WIDTH;
    let row1_y = rect.origin.y + 4.0;
    let row2_y = if wrapped {
        rect.origin.y + 34.0
    } else {
        row1_y
    };
    let btn_h = 22.0;

    emitter.focus_payload.begin_scope(
        FocusScope::new(DEVTOOLS_VRAM_TOOLBAR_SCOPE_ID)
            .with_navigation(TabNavigationMode::Once)
            .with_roving(RovingPolicy::linear(RovingOrientation::Horizontal, true)),
    );

    let mut x = rect.origin.x + 8.0;
    // Tree / List 原生切换按钮组。
    for mode in VramViewMode::ALL {
        let label = match mode {
            VramViewMode::Tree => strings.vram_view_tree,
            VramViewMode::List => strings.vram_view_list,
        };
        let active = state.vram.view_mode == mode;
        let key = devtools_vram_view_mode_key(mode);
        let hovered = state.hovered_key == Some(key);
        let bw = (emitter.measure_width(label, 10.5, 500) + 16.0)
            .ceil()
            .clamp(44.0, 76.0);
        let b_rect = Rect::new(x, row1_y, bw, btn_h);
        let mut toggle_desc = ToggleButtonDesc::new(b_rect, label, active);
        toggle_desc.radius = 4.0;
        emit_native_toggle_button(
            out,
            emitter,
            key,
            &toggle_desc,
            active,
            ControlState {
                phase: if hovered {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            label,
            10.5,
            if active { 600 } else { 500 },
            z_chrome + 1,
            None,
        );
        x += bw + 4.0;
    }

    // 原生 TextInput 搜索框 + 搜索图标 + Subtle 清除按钮。
    let right_reserve = if wrapped { 12.0 } else { 318.0 };
    let search_w = ((rect.max().x - right_reserve) - x).clamp(72.0, 200.0);
    let search_rect = Rect::new(x, row1_y, search_w, btn_h);
    let search_key = devtools_vram_search_box_key();
    let has_query = !state.vram.search_query().is_empty();
    let clear_reserve = if has_query { 20.0 } else { 4.0 };
    let edit_text = state.vram.search_edit.text();
    let search_text = if edit_text.is_empty() {
        strings.vram_search_placeholder
    } else {
        edit_text
    };
    let search_text_rect = Rect::new(
        search_rect.origin.x + 22.0,
        row1_y,
        (search_w - 22.0 - clear_reserve).max(0.0),
        btn_h,
    );
    let search_desc =
        TextInputDesc::new(search_rect).with_placeholder(strings.vram_search_placeholder);
    emit_native_text_input(
        out,
        emitter,
        search_key,
        &search_desc,
        ControlState {
            phase: if state.hovered_key == Some(search_key) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            focused: state.vram.search_focused,
            ..ControlState::default()
        },
        &state.vram.search_edit,
        &TextInputVisual::default(),
        search_text,
        search_text_rect,
        10.5,
        400,
        z_chrome + 1,
        None,
    );
    // 搜索框已由 `finalize_devtools_focus_payload` 以 `DEVTOOLS_VRAM_SEARCH_FOCUS_ID` 作为独立 Tab 停点声明，
    // 此处移除其底层热区键对应的重复 FocusNode，避免并入工具栏 Roving 作用域。
    let search_hit_fid = FocusId::new(search_key);
    emitter
        .focus_payload
        .focus_emits
        .retain(|emit| !matches!(emit, FocusEmit::Node(n) if n.id == search_hit_fid));
    let search_icon_rect = Rect::new(search_rect.origin.x + 4.0, row1_y + 3.0, 16.0, 16.0);
    push_fluent_icon(
        out,
        FluentIcon::Search,
        search_icon_rect,
        12.0,
        Token::TEXT_SECONDARY,
        z_text + 1,
    );
    if has_query {
        let clear_key = devtools_vram_search_clear_key();
        let clr_rect = Rect::new(search_rect.max().x - 20.0, row1_y + 2.0, 18.0, 18.0);
        let clear_desc = ButtonDesc::new(clr_rect, "")
            .with_variant(ButtonVariant::Subtle)
            .with_shell_icon(FluentIcon::Close)
            .with_icon_size(10.0)
            .with_radius(4.0);
        emit_native_button(
            out,
            emitter,
            clear_key,
            &clear_desc,
            ControlState {
                phase: if state.hovered_key == Some(clear_key) {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            "",
            10.0,
            500,
            z_text + 2,
            None,
        );
    }

    let mut x2 = if wrapped {
        rect.origin.x + 8.0
    } else {
        search_rect.max().x + 6.0
    };

    // 原生分类过滤下拉按钮（未筛选时显示「全部 (N)」真实资源总数）。
    let all_cat_label = format_vram_all_categories_label(strings, total_resource_count);
    let cat_label = state
        .vram
        .category_filter
        .map_or(all_cat_label.as_str(), |c| vram_category_label(c, strings));
    let cat_w = (emitter.measure_width(cat_label, 10.0, 500) + 28.0)
        .ceil()
        .clamp(72.0, 144.0);
    let cat_btn_rect = Rect::new(x2, row2_y, cat_w, btn_h);
    let cat_key = devtools_vram_category_dropdown_key();
    let cat_hovered = state.hovered_key == Some(cat_key);
    let cat_display = ellipsize_text_line(
        emitter.text_ctx_mut(),
        cat_label,
        10.0,
        500,
        (cat_w - 24.0).max(0.0),
    );
    let cat_desc = ButtonDesc::new(cat_btn_rect, &cat_display)
        .with_variant(ButtonVariant::Secondary)
        .with_radius(4.0);
    let cat_ctrl = ControlState {
        phase: if cat_hovered {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        },
        ..ControlState::default()
    };
    if state.vram.category_filter.is_some() {
        let mut tokens = soft_primary_button_tokens();
        tokens.border = Token::PRIMARY;
        emit_native_button_with_tokens(
            out,
            emitter,
            cat_key,
            &cat_desc,
            cat_ctrl,
            tokens,
            "",
            10.0,
            500,
            z_chrome + 1,
            None,
        );
    } else {
        emit_native_button(
            out,
            emitter,
            cat_key,
            &cat_desc,
            cat_ctrl,
            "",
            10.0,
            500,
            z_chrome + 1,
            None,
        );
    }
    emitter.push_plain(
        out,
        &cat_display,
        Rect::new(x2 + 6.0, row2_y, (cat_w - 22.0).max(0.0), btn_h),
        10.0,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text + 1,
    );
    push_fluent_icon(
        out,
        FluentIcon::ChevronDown,
        Rect::new(cat_btn_rect.max().x - 16.0, row2_y + 3.0, 14.0, 16.0),
        10.0,
        Token::TEXT_SECONDARY,
        z_text + 1,
    );
    x2 += cat_w + 4.0;

    if state.vram.category_filter.is_some() {
        let clr_key = devtools_vram_category_clear_key();
        let clr_rect = Rect::new(x2, row2_y + 2.0, 18.0, 18.0);
        let clr_desc = ButtonDesc::new(clr_rect, "")
            .with_variant(ButtonVariant::Subtle)
            .with_shell_icon(FluentIcon::Close)
            .with_icon_size(10.0)
            .with_radius(4.0);
        emit_native_button(
            out,
            emitter,
            clr_key,
            &clr_desc,
            ControlState {
                phase: if state.hovered_key == Some(clr_key) {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            "",
            10.0,
            500,
            z_chrome + 1,
            None,
        );
        x2 += 20.0;
    }

    // 原生排序下拉按钮。
    let sort_field = match state.vram.sort_by {
        VramSortBy::Bytes => strings.vram_sort_bytes,
        VramSortBy::Name => strings.vram_sort_name,
        VramSortBy::Format => strings.vram_sort_format,
        VramSortBy::Category => strings.vram_sort_category,
    };
    let sort_label = format!("{}{sort_field}", strings.vram_sort_prefix);
    let sort_w = (emitter.measure_width(&sort_label, 10.0, 500) + 26.0)
        .ceil()
        .clamp(68.0, 128.0);
    let sort_btn_rect = Rect::new(x2, row2_y, sort_w, btn_h);
    let sort_key = devtools_vram_sort_dropdown_key();
    let sort_display = ellipsize_text_line(
        emitter.text_ctx_mut(),
        &sort_label,
        10.0,
        500,
        (sort_w - 22.0).max(0.0),
    );
    let sort_desc = ButtonDesc::new(sort_btn_rect, &sort_display)
        .with_variant(ButtonVariant::Secondary)
        .with_radius(4.0);
    emit_native_button(
        out,
        emitter,
        sort_key,
        &sort_desc,
        ControlState {
            phase: if state.hovered_key == Some(sort_key) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            ..ControlState::default()
        },
        "",
        10.0,
        500,
        z_chrome + 1,
        None,
    );
    emitter.push_plain(
        out,
        &sort_display,
        Rect::new(x2 + 6.0, row2_y, (sort_w - 20.0).max(0.0), btn_h),
        10.0,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text + 1,
    );
    push_fluent_icon(
        out,
        if state.vram.sort_order == VramSortOrder::Desc {
            FluentIcon::SortDesc
        } else {
            FluentIcon::SortAsc
        },
        Rect::new(sort_btn_rect.max().x - 16.0, row2_y + 3.0, 14.0, 16.0),
        11.0,
        Token::TEXT_SECONDARY,
        z_text + 1,
    );
    x2 += sort_w + 6.0;

    // 原生刷新按钮。
    let refresh_rect = Rect::new(x2, row2_y, 24.0, btn_h);
    let refresh_key = devtools_vram_refresh_key();
    let refresh_desc = ButtonDesc::new(refresh_rect, "")
        .with_variant(ButtonVariant::Secondary)
        .with_shell_icon(FluentIcon::Refresh)
        .with_icon_size(12.0)
        .with_radius(4.0);
    emit_native_button(
        out,
        emitter,
        refresh_key,
        &refresh_desc,
        ControlState {
            phase: if state.hovered_key == Some(refresh_key) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            ..ControlState::default()
        },
        "",
        10.0,
        500,
        z_chrome + 1,
        None,
    );
    tooltips.push((refresh_key, refresh_rect, strings.vram_refresh_tooltip));
    x2 += 28.0;

    // 原生 Live/Frozen 切换按钮。
    let freeze_label = if state.vram.frozen {
        strings.vram_frozen
    } else {
        strings.vram_live
    };
    let freeze_w = (emitter.measure_width(freeze_label, 10.0, 600) + 28.0)
        .ceil()
        .clamp(56.0, 92.0);
    let freeze_rect = Rect::new(x2, row2_y, freeze_w, btn_h);
    let freeze_key = devtools_vram_freeze_key();
    let freeze_icon = if state.vram.frozen {
        FluentIcon::Play
    } else {
        FluentIcon::Pause
    };
    let freeze_desc = ButtonDesc::new(freeze_rect, freeze_label)
        .with_variant(ButtonVariant::Secondary)
        .with_shell_icon(freeze_icon)
        .with_icon_size(10.5)
        .with_radius(4.0);
    let freeze_ctrl = ControlState {
        phase: if state.hovered_key == Some(freeze_key) {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        },
        ..ControlState::default()
    };
    if state.vram.frozen {
        let mut tokens = soft_primary_button_tokens();
        tokens.border = Token::PRIMARY;
        emit_native_button_with_tokens(
            out,
            emitter,
            freeze_key,
            &freeze_desc,
            freeze_ctrl,
            tokens,
            freeze_label,
            10.0,
            600,
            z_chrome + 1,
            None,
        );
    } else {
        emit_native_button(
            out,
            emitter,
            freeze_key,
            &freeze_desc,
            freeze_ctrl,
            freeze_label,
            10.0,
            600,
            z_chrome + 1,
            None,
        );
    }
    tooltips.push((freeze_key, freeze_rect, strings.vram_freeze_tooltip));
    x2 += freeze_w + 4.0;

    // 原生 Copy MD / JSON 按钮。
    for (fmt, label) in [
        (VramExportFormat::Markdown, strings.vram_copy_md),
        (VramExportFormat::Json, strings.vram_copy_json),
    ] {
        let bw = (emitter.measure_width(label, 10.0, 500) + 16.0)
            .ceil()
            .clamp(48.0, 84.0);
        if x2 + bw <= rect.max().x - 4.0 {
            let b_rect = Rect::new(x2, row2_y, bw, btn_h);
            let key = devtools_vram_copy_summary_key(fmt);
            let b_desc = ButtonDesc::new(b_rect, label)
                .with_variant(ButtonVariant::Secondary)
                .with_radius(4.0);
            emit_native_button(
                out,
                emitter,
                key,
                &b_desc,
                ControlState {
                    phase: if state.hovered_key == Some(key) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                },
                label,
                9.5,
                500,
                z_chrome + 1,
                None,
            );
            x2 += bw + 4.0;
        }
    }

    emitter.focus_payload.end_scope();
    (cat_btn_rect, sort_btn_rect)
}

/// 构建 VRAM 列表视图（过滤与排序）的 ADR-0129 FLIP 布局快照（使用 `resource.id` 作为稳定业务键）。
pub(crate) fn build_vram_list_layout_snapshot(
    rect: Rect,
    snapshot: &super::DevToolsSnapshot,
    state: &DevToolsState,
) -> Option<(u64, WidgetLayoutTransitionSnapshot)> {
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 || state.vram.view_mode != VramViewMode::List {
        return None;
    }
    let inv = snapshot.vram_inventory.as_ref()?;
    let header_h = VRAM_LIST_HEADER_HEIGHT.min(rect.size.y);
    let list_viewport = Rect::new(
        rect.origin.x,
        rect.origin.y + header_h,
        rect.size.x,
        (rect.size.y - header_h).max(0.0),
    );
    let strings = &DevToolsStrings::for_locale(state.locale);
    let ctx = VramRowsContext {
        snapshot: inv,
        sub_items_map: &snapshot.vram_sub_items,
    };
    let rows = build_visible_rows_with_subs(&ctx, state, strings);
    let scroll_y = state.vram.list_scroll.offset().y.max(0.0);
    let scroll_offset = Vec2::new(0.0, scroll_y);
    let start_idx =
        ((scroll_y / VRAM_ROW_HEIGHT).floor() as usize).saturating_sub(VRAM_VIRTUAL_OVERSCAN);
    let visible_count =
        (list_viewport.size.y / VRAM_ROW_HEIGHT).ceil() as usize + VRAM_VIRTUAL_OVERSCAN * 2 + 2;
    let end_idx = (start_idx + visible_count).min(rows.len());

    let mut items = Vec::with_capacity(end_idx.saturating_sub(start_idx));
    for (vis_idx, row) in rows.iter().enumerate().take(end_idx).skip(start_idx) {
        let row_y = list_viewport.origin.y + (vis_idx as f32) * VRAM_ROW_HEIGHT - scroll_y;
        let layout_row_rect = Rect::new(
            list_viewport.origin.x,
            row_y,
            list_viewport.size.x,
            VRAM_ROW_HEIGHT,
        );
        if layout_row_rect.max().y < list_viewport.origin.y
            || layout_row_rect.origin.y > list_viewport.max().y
        {
            continue;
        }
        let row_rect = apply_flip_rect_offset(
            layout_row_rect,
            state
                .list_transitions
                .vram_list
                .item_transform(vram_row_stable_key(row, inv)),
        );
        items.push(LayoutItemSnapshot::new(
            vram_row_stable_key(row, inv),
            to_container_local_rect(row_rect, list_viewport.origin, scroll_offset),
            true,
        ));
    }

    Some((
        state.vram.view_mode as u64,
        WidgetLayoutTransitionSnapshot {
            viewport_rect: list_viewport,
            scroll_offset,
            axis: LayoutTransitionAxis::Vertical,
            items,
            suppression: ReorderSuppressionSignal::none(),
        },
    ))
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_list_pane(
    rect: Rect,
    rows: &[VramVisibleRow],
    inv: &GpuVramInventorySnapshot,
    snapshot: &super::DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_content: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> (f32, f32, Rect, usize) {
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 {
        return (0.0, rect.size.x, rect, out.primitives.len());
    }

    let is_list = state.vram.view_mode == VramViewMode::List;
    let list_viewport = if is_list {
        let header_h = VRAM_LIST_HEADER_HEIGHT.min(rect.size.y);
        let header_rect = Rect::new(rect.origin.x, rect.origin.y, rect.size.x, header_h);
        emit_vram_list_header(
            header_rect,
            state,
            strings,
            z_content + 2,
            z_text,
            out,
            emitter,
        );
        Rect::new(
            rect.origin.x,
            rect.origin.y + header_h,
            rect.size.x,
            (rect.size.y - header_h).max(0.0),
        )
    } else {
        rect
    };

    // 表头在裁剪区之外发射，仅列表正文图元纳入 tree_primitive_range，避免表头被 list_viewport 裁掉。
    let body_start = out.primitives.len();

    if rows.is_empty() {
        let msg = if state.vram.search_query().trim().is_empty() {
            strings.vram_no_allocated_resources
        } else {
            strings.vram_no_matching_resources
        };
        emitter.push_plain(
            out,
            msg,
            list_viewport,
            11.0,
            500,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        return (0.0, list_viewport.size.x, list_viewport, body_start);
    }

    let content_height = (rows.len() as f32) * VRAM_ROW_HEIGHT;
    let scroll_y = state.vram.list_scroll.offset().y.max(0.0);

    // Tree 视图迁移至通用 `unbound-widgets::TreeView`（保留 List 表格视图不变）。
    if !is_list {
        let desc = super::tree_bridge::vram_tree_desc(list_viewport, z_content);
        let (forest, _, _) = build_vram_tree_forest(snapshot, state);
        let mut view_state = state.vram.resource_tree.clone();
        view_state.set_viewport_height(list_viewport.size.y);
        view_state.set_viewport_width(list_viewport.size.x);
        let mut expanded = rustc_hash::FxHashSet::default();
        for &cat in &state.vram.expanded_categories {
            expanded.insert(vram_tree_category_key(cat));
        }
        for &res_id in &state.vram.expanded_pages {
            expanded.insert(vram_tree_resource_key(res_id));
        }
        view_state.sync_expanded(&expanded);
        view_state.rebuild(&forest.roots, |pid| forest.children_of(pid));

        let mut key_to_row = rustc_hash::FxHashMap::default();
        let font_size = desc.font_size();
        let mut current_cat = VramCategory::GlyphAtlas;
        for (vis_idx, row) in rows.iter().enumerate() {
            let (key, text_w) = match *row {
                VramVisibleRow::Category {
                    category,
                    total_bytes: cat_bytes,
                    resource_count,
                    ..
                } => {
                    current_cat = category;
                    let label = format!(
                        "{} ({resource_count} {})",
                        vram_category_label(category, strings),
                        strings.vram_items_unit
                    );
                    let w = emitter.measure_width(&label, font_size, 600)
                        + emitter.measure_width(&format_bytes(cat_bytes), font_size, 600)
                        + 44.0;
                    (vram_tree_category_key(category), w)
                }
                VramVisibleRow::Resource { resource_index, .. } => {
                    let res = &inv.resources[resource_index];
                    let name = format_vram_resource_display_name(res, strings);
                    let w = emitter.measure_width(&name, font_size, 500)
                        + emitter.measure_width(
                            &format_bytes(res.allocation_bytes),
                            font_size,
                            500,
                        )
                        + 44.0;
                    (vram_tree_resource_key(res.id), w)
                }
                VramVisibleRow::SubItem {
                    resource_id,
                    sub_item_index,
                    ..
                } => {
                    let w = snapshot
                        .vram_sub_items
                        .get(&resource_id)
                        .and_then(|s| s.get(sub_item_index as usize))
                        .map_or(140.0, |item| {
                            let title = format!(
                                "{} ({}x{})",
                                item.label, item.pixel_rect.width, item.pixel_rect.height
                            );
                            emitter.measure_width(&title, font_size, 400)
                                + emitter.measure_width(&format_bytes(item.bytes), font_size, 400)
                                + 40.0
                        });
                    (vram_tree_sub_item_key(resource_id, sub_item_index), w)
                }
                VramVisibleRow::SubItemShowAll {
                    resource_id,
                    shown,
                    total,
                    ..
                } => {
                    let info = format!("{} {shown} / {total}", strings.vram_showing_word);
                    let w = emitter.measure_width(&info, font_size, 500)
                        + emitter.measure_width(strings.vram_show_all, font_size, 600)
                        + 48.0;
                    (vram_tree_show_all_key(resource_id), w)
                }
                VramVisibleRow::EmptyCategory { .. } => {
                    let w =
                        emitter.measure_width(strings.vram_no_allocated_resources, font_size, 400)
                            + 36.0;
                    (vram_tree_empty_category_key(current_cat), w)
                }
            };
            key_to_row.insert(key, vis_idx);
            view_state.set_row_width(key, text_w);
        }

        let content_width = view_state.content_width_for_desc(&desc);
        view_state.set_content_width(content_width);
        let max_scroll_y = (content_height - list_viewport.size.y).max(0.0);
        view_state.set_scroll_offset(scroll_y.clamp(0.0, max_scroll_y));
        let visible_rows = view_state.visible_rows(&desc);
        let tokens = TreeViewTokens {
            background: Token::SURFACE_SUNKEN,
            ..TreeViewTokens::standard()
        };

        let build_vram_row = |trow: &unbound_widgets::TreeViewRow| {
            let &vis_idx = key_to_row.get(&trow.row.id)?;
            let row = &rows[vis_idx];
            let row_key = devtools_vram_row_key(vis_idx);
            let toggle_key = devtools_vram_row_toggle_key(vis_idx);
            let hovered = state.hovered_key == Some(row_key);
            match *row {
                VramVisibleRow::Category {
                    category,
                    total_bytes: cat_bytes,
                    resource_count,
                    ..
                } => {
                    let selected = state.vram.is_selected(VramSelection::Category(category));
                    let label = format!(
                        "{} ({resource_count} {})",
                        vram_category_label(category, strings),
                        strings.vram_items_unit
                    );
                    let options = TreeRowOptions::default()
                        .with_label(label.clone())
                        .with_secondary_text(Some(format_bytes(cat_bytes)), None);
                    Some(DevToolsTreeRowSpec {
                        row_key,
                        toggle_key,
                        icon: TreeRowIcon::None,
                        plain_label: label,
                        options,
                        selected,
                        control: ControlState {
                            phase: if hovered {
                                PointerPhase::Hovered
                            } else {
                                PointerPhase::Idle
                            },
                            selected,
                            ..ControlState::default()
                        },
                    })
                }
                VramVisibleRow::Resource { resource_index, .. } => {
                    let res = &inv.resources[resource_index];
                    let selected = state.vram.is_selected(VramSelection::Resource(res.id));
                    let name = format_vram_resource_display_name(res, strings);
                    let icon = if res.previewable
                        && let Some(slot) = res.bindless_slot.or(res.layer_index)
                    {
                        TreeRowIcon::external_texture(u64::from(slot))
                    } else {
                        TreeRowIcon::fluent(vram_resource_icon(res))
                    };
                    let options = TreeRowOptions::default()
                        .with_label(name.clone())
                        .with_secondary_text(Some(format_bytes(res.allocation_bytes)), None);
                    Some(DevToolsTreeRowSpec {
                        row_key,
                        toggle_key,
                        icon,
                        plain_label: name,
                        options,
                        selected,
                        control: ControlState {
                            phase: if hovered {
                                PointerPhase::Hovered
                            } else {
                                PointerPhase::Idle
                            },
                            selected,
                            ..ControlState::default()
                        },
                    })
                }
                VramVisibleRow::SubItem {
                    resource_id,
                    sub_item_index,
                    ..
                } => {
                    let selected = state.vram.is_selected(VramSelection::SubItem {
                        resource_id,
                        sub_item_index,
                    });
                    let (title, bytes_str) = snapshot
                        .vram_sub_items
                        .get(&resource_id)
                        .and_then(|s| s.get(sub_item_index as usize))
                        .map_or_else(
                            || (format!("#{sub_item_index}"), String::new()),
                            |item| {
                                (
                                    format!(
                                        "{} ({}x{})",
                                        item.label, item.pixel_rect.width, item.pixel_rect.height
                                    ),
                                    format_bytes(item.bytes),
                                )
                            },
                        );
                    let options = TreeRowOptions::default()
                        .with_label(title.clone())
                        .with_secondary_text(Some(bytes_str), None);
                    Some(DevToolsTreeRowSpec {
                        row_key,
                        toggle_key,
                        icon: TreeRowIcon::fluent(FluentIcon::Image),
                        plain_label: title,
                        options,
                        selected,
                        control: ControlState {
                            phase: if hovered {
                                PointerPhase::Hovered
                            } else {
                                PointerPhase::Idle
                            },
                            selected,
                            ..ControlState::default()
                        },
                    })
                }
                VramVisibleRow::SubItemShowAll {
                    resource_id,
                    shown,
                    total,
                    ..
                } => {
                    let selected = state
                        .vram
                        .is_selected(VramSelection::UncapPage(resource_id));
                    let info = format!("{} {shown} / {total}", strings.vram_showing_word);
                    let options = TreeRowOptions::default()
                        .with_label(info.clone())
                        .with_trailing_badge(Some(TreeRowBadge::new(
                            strings.vram_show_all,
                            Token::PRIMARY,
                            Token::SURFACE_RAISED,
                        )));
                    Some(DevToolsTreeRowSpec {
                        row_key,
                        toggle_key,
                        icon: TreeRowIcon::fluent(FluentIcon::MoreHorizontal),
                        plain_label: info,
                        options,
                        selected,
                        control: ControlState {
                            phase: if hovered {
                                PointerPhase::Hovered
                            } else {
                                PointerPhase::Idle
                            },
                            selected,
                            ..ControlState::default()
                        },
                    })
                }
                VramVisibleRow::EmptyCategory { .. } => {
                    let label = strings.vram_no_allocated_resources.to_owned();
                    let options = TreeRowOptions::default()
                        .with_label(label.clone())
                        .with_opacity(0.6);
                    Some(DevToolsTreeRowSpec {
                        row_key,
                        toggle_key,
                        icon: TreeRowIcon::None,
                        plain_label: label,
                        options,
                        selected: false,
                        control: ControlState {
                            disabled: true,
                            ..ControlState::default()
                        },
                    })
                }
            }
        };
        let surface_ctx = emitter.surface_context();
        let tree_fp = if let Some(ctx) = emitter.text_ctx_mut() {
            let mut adapter = DevToolsWidgetAdapter::new(out, Some(ctx), surface_ctx);
            adapter.emit_tree_view(
                devtools_vram_list_scroll_key(),
                &desc,
                &view_state,
                &visible_rows,
                tokens,
                z_content,
                state.hovered_key,
                build_vram_row,
            )
        } else {
            let mut adapter = DevToolsWidgetAdapter::new(out, None, surface_ctx);
            adapter.emit_tree_view_with_shaper(
                devtools_vram_list_scroll_key(),
                &desc,
                &view_state,
                &visible_rows,
                tokens,
                z_content,
                state.hovered_key,
                build_vram_row,
                |text, rect, fs, w, ax, ay| emitter.shape_line(text, rect, fs, w, ax, ay),
            )
        };
        emitter.focus_payload.extend(tree_fp);
        return (content_height, content_width, list_viewport, body_start);
    }
    let start_idx =
        ((scroll_y / VRAM_ROW_HEIGHT).floor() as usize).saturating_sub(VRAM_VIRTUAL_OVERSCAN);
    let visible_count =
        (list_viewport.size.y / VRAM_ROW_HEIGHT).ceil() as usize + VRAM_VIRTUAL_OVERSCAN * 2 + 2;
    let end_idx = (start_idx + visible_count).min(rows.len());

    let total_bytes = inv.budget.tracked_total_bytes.max(1);

    for (vis_idx, row) in rows.iter().enumerate().take(end_idx).skip(start_idx) {
        let row_y = list_viewport.origin.y + (vis_idx as f32) * VRAM_ROW_HEIGHT - scroll_y;
        let row_rect = Rect::new(
            list_viewport.origin.x,
            row_y,
            list_viewport.size.x,
            VRAM_ROW_HEIGHT,
        );
        if row_rect.max().y < list_viewport.origin.y || row_rect.origin.y > list_viewport.max().y {
            continue;
        }

        let row_key = devtools_vram_row_key(vis_idx);
        let hovered = state.hovered_key == Some(row_key);

        match *row {
            VramVisibleRow::Category {
                category,
                total_bytes: cat_bytes,
                resource_count,
                expanded,
            } => {
                let selected = state.vram.is_selected(VramSelection::Category(category));
                if selected {
                    push_rgba_rect(
                        &mut out.primitives,
                        row_rect,
                        SELECTED_ROW_BG_RGBA,
                        0.0,
                        z_content,
                    );
                } else if hovered {
                    push_rgba_rect(
                        &mut out.primitives,
                        row_rect,
                        HOVERED_ROW_BG_RGBA,
                        0.0,
                        z_content,
                    );
                }

                let toggle_rect = Rect::new(row_rect.origin.x + 6.0, row_y + 2.0, 20.0, 20.0);
                push_fluent_icon(
                    out,
                    if expanded {
                        FluentIcon::ChevronDown
                    } else {
                        FluentIcon::ChevronRight
                    },
                    toggle_rect,
                    11.0,
                    Token::TEXT_SECONDARY,
                    z_text,
                );
                out.sub_hits.push(
                    HitRegion::new(
                        devtools_vram_row_toggle_key(vis_idx),
                        DEBUG_LAYER,
                        u32::from(z_content + 2),
                        toggle_rect,
                    )
                    .with_cursor(CursorKind::Pointer),
                );

                let swatch_rect = Rect::new(row_rect.origin.x + 28.0, row_y + 7.0, 10.0, 10.0);
                push_rgba_rect(
                    &mut out.primitives,
                    swatch_rect,
                    VRAM_CATEGORY_COLORS[category.index()],
                    2.0,
                    z_content + 1,
                );

                let label = format!(
                    "{} ({resource_count} {})",
                    vram_category_label(category, strings),
                    strings.vram_items_unit
                );
                let right_w = 88.0_f32.min(row_rect.size.x * 0.35);
                emitter.push_plain(
                    out,
                    &label,
                    Rect::new(
                        row_rect.origin.x + 44.0,
                        row_y,
                        (row_rect.size.x - 48.0 - right_w).max(0.0),
                        VRAM_ROW_HEIGHT,
                    ),
                    11.0,
                    600,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_PRIMARY,
                    z_text,
                );
                emitter.push_plain(
                    out,
                    &format_bytes(cat_bytes),
                    Rect::new(
                        row_rect.max().x - right_w - 8.0,
                        row_y,
                        right_w,
                        VRAM_ROW_HEIGHT,
                    ),
                    10.5,
                    600,
                    AlignX::Right,
                    AlignY::Middle,
                    Token::TEXT_SECONDARY,
                    z_text,
                );
                out.sub_hits.push(
                    HitRegion::new(row_key, DEBUG_LAYER, u32::from(z_content + 1), row_rect)
                        .with_cursor(CursorKind::Pointer),
                );
            }
            VramVisibleRow::Resource {
                resource_index,
                depth,
                expanded,
                has_children,
            } => {
                let res = &inv.resources[resource_index];
                let selected = state.vram.is_selected(VramSelection::Resource(res.id));
                if selected {
                    push_rgba_rect(
                        &mut out.primitives,
                        row_rect,
                        SELECTED_ROW_BG_RGBA,
                        0.0,
                        z_content,
                    );
                } else if hovered {
                    push_rgba_rect(
                        &mut out.primitives,
                        row_rect,
                        HOVERED_ROW_BG_RGBA,
                        0.0,
                        z_content,
                    );
                }

                if is_list {
                    emit_vram_list_cells(row_rect, res, total_bytes, strings, z_text, out, emitter);
                } else {
                    let indent = (depth as f32) * 16.0 + 6.0;
                    if has_children {
                        let toggle_rect =
                            Rect::new(row_rect.origin.x + indent, row_y + 2.0, 20.0, 20.0);
                        push_fluent_icon(
                            out,
                            if expanded {
                                FluentIcon::ChevronDown
                            } else {
                                FluentIcon::ChevronRight
                            },
                            toggle_rect,
                            10.0,
                            Token::TEXT_SECONDARY,
                            z_text,
                        );
                        out.sub_hits.push(
                            HitRegion::new(
                                devtools_vram_row_toggle_key(vis_idx),
                                DEBUG_LAYER,
                                u32::from(z_content + 2),
                                toggle_rect,
                            )
                            .with_cursor(CursorKind::Pointer),
                        );
                    }
                    let icon = vram_resource_icon(res);
                    let icon_rect =
                        Rect::new(row_rect.origin.x + indent + 20.0, row_y + 4.0, 16.0, 16.0);
                    push_fluent_icon(
                        out,
                        icon,
                        icon_rect,
                        12.0,
                        if res.previewable {
                            Token::PRIMARY
                        } else {
                            Token::TEXT_SECONDARY
                        },
                        z_text,
                    );

                    let name = format_vram_resource_display_name(res, strings);
                    let right_w = 90.0_f32.min(row_rect.size.x * 0.35);
                    emitter.push_plain(
                        out,
                        &name,
                        Rect::new(
                            row_rect.origin.x + indent + 40.0,
                            row_y,
                            (row_rect.size.x - indent - 44.0 - right_w).max(0.0),
                            VRAM_ROW_HEIGHT,
                        ),
                        10.5,
                        500,
                        AlignX::Left,
                        AlignY::Middle,
                        Token::TEXT_PRIMARY,
                        z_text,
                    );
                    emitter.push_plain(
                        out,
                        &format_bytes(res.allocation_bytes),
                        Rect::new(
                            row_rect.max().x - right_w - 8.0,
                            row_y,
                            right_w,
                            VRAM_ROW_HEIGHT,
                        ),
                        10.0,
                        500,
                        AlignX::Right,
                        AlignY::Middle,
                        Token::TEXT_SECONDARY,
                        z_text,
                    );
                }

                out.sub_hits.push(
                    HitRegion::new(row_key, DEBUG_LAYER, u32::from(z_content + 1), row_rect)
                        .with_cursor(CursorKind::Pointer),
                );
            }
            VramVisibleRow::SubItem {
                resource_id,
                sub_item_index,
                depth,
            } => {
                let selected = state.vram.is_selected(VramSelection::SubItem {
                    resource_id,
                    sub_item_index,
                });
                if selected {
                    push_rgba_rect(
                        &mut out.primitives,
                        row_rect,
                        SELECTED_ROW_BG_RGBA,
                        0.0,
                        z_content,
                    );
                } else if hovered {
                    push_rgba_rect(
                        &mut out.primitives,
                        row_rect,
                        HOVERED_ROW_BG_RGBA,
                        0.0,
                        z_content,
                    );
                }
                let indent = (depth as f32) * 16.0 + 18.0;
                if let Some(item) = snapshot
                    .vram_sub_items
                    .get(&resource_id)
                    .and_then(|s| s.get(sub_item_index as usize))
                {
                    let right_w = 72.0_f32.min(row_rect.size.x * 0.30);
                    let title = format!(
                        "{} ({}x{})",
                        item.label, item.pixel_rect.width, item.pixel_rect.height
                    );
                    emitter.push_plain(
                        out,
                        &title,
                        Rect::new(
                            row_rect.origin.x + indent,
                            row_y,
                            (row_rect.size.x - indent - right_w - 8.0).max(0.0),
                            VRAM_ROW_HEIGHT,
                        ),
                        10.0,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                        Token::TEXT_PRIMARY,
                        z_text,
                    );
                    emitter.push_plain(
                        out,
                        &format_bytes(item.bytes),
                        Rect::new(
                            row_rect.max().x - right_w - 8.0,
                            row_y,
                            right_w,
                            VRAM_ROW_HEIGHT,
                        ),
                        9.5,
                        400,
                        AlignX::Right,
                        AlignY::Middle,
                        Token::TEXT_SECONDARY,
                        z_text,
                    );
                }
                out.sub_hits.push(
                    HitRegion::new(row_key, DEBUG_LAYER, u32::from(z_content + 1), row_rect)
                        .with_cursor(CursorKind::Pointer),
                );
            }
            VramVisibleRow::SubItemShowAll {
                resource_id,
                shown,
                total,
                depth,
            } => {
                let selected = state
                    .vram
                    .is_selected(VramSelection::UncapPage(resource_id));
                if selected {
                    push_rgba_rect(
                        &mut out.primitives,
                        row_rect,
                        SELECTED_ROW_BG_RGBA,
                        0.0,
                        z_content,
                    );
                } else if hovered {
                    push_rgba_rect(
                        &mut out.primitives,
                        row_rect,
                        HOVERED_ROW_BG_RGBA,
                        0.0,
                        z_content,
                    );
                }
                let indent = (depth as f32) * 16.0 + 18.0;
                let info_str = format!("{} {shown} / {total}", strings.vram_showing_word);
                let btn_w = 78.0_f32.min((row_rect.size.x * 0.35).max(48.0));
                emitter.push_plain(
                    out,
                    &info_str,
                    Rect::new(
                        row_rect.origin.x + indent,
                        row_y,
                        (row_rect.size.x - indent - btn_w - 14.0).max(0.0),
                        VRAM_ROW_HEIGHT,
                    ),
                    10.0,
                    500,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_SECONDARY,
                    z_text,
                );
                let btn_rect = Rect::new(row_rect.max().x - btn_w - 8.0, row_y + 3.0, btn_w, 18.0);
                let toggle_key = devtools_vram_row_toggle_key(vis_idx);
                let btn_desc = ButtonDesc::new(btn_rect, strings.vram_show_all)
                    .with_variant(ButtonVariant::Secondary)
                    .with_radius(4.0);
                let mut tokens = soft_primary_button_tokens();
                tokens.border = Token::CONTROL_STROKE_SUBTLE;
                emit_native_button_with_tokens(
                    out,
                    emitter,
                    toggle_key,
                    &btn_desc,
                    ControlState {
                        phase: if state.hovered_key == Some(toggle_key) {
                            PointerPhase::Hovered
                        } else {
                            PointerPhase::Idle
                        },
                        ..ControlState::default()
                    },
                    tokens,
                    strings.vram_show_all,
                    9.5,
                    600,
                    z_content + 1,
                    None,
                );
            }
            VramVisibleRow::EmptyCategory { depth } => {
                let indent = (depth as f32) * 16.0 + 22.0;
                emitter.push_plain(
                    out,
                    strings.vram_no_allocated_resources,
                    Rect::new(
                        row_rect.origin.x + indent,
                        row_y,
                        (row_rect.size.x - indent - 8.0).max(0.0),
                        VRAM_ROW_HEIGHT,
                    ),
                    10.0,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_DISABLED,
                    z_text,
                );
            }
        }
    }

    (
        content_height,
        list_viewport.size.x,
        list_viewport,
        body_start,
    )
}

/// 按可用宽度自适应分配 VRAM 列表视图 4 列（名称 / 分类 / 格式与尺寸 / 显存占用），保证任意宽度下零重叠。
#[must_use]
pub fn compute_vram_list_columns(rect: Rect) -> [(f32, f32); 4] {
    let pad_left = 6.0_f32;
    let pad_right = 14.0_f32;
    let gap = 6.0_f32;
    let avail = (rect.size.x - pad_left - pad_right - gap * 3.0).max(0.0);
    if avail <= 1.0 {
        return [(rect.origin.x, 0.0); 4];
    }

    let mut bytes_w = (avail * 0.17).clamp(54.0, 92.0);
    let mut cat_w = (avail * 0.22).clamp(60.0, 124.0);
    let mut fmt_w = (avail * 0.27).clamp(72.0, 180.0);
    let mut name_w = (avail - bytes_w - cat_w - fmt_w).max(avail * 0.34);

    let sum = name_w + cat_w + fmt_w + bytes_w;
    if sum > avail && sum > 0.0 {
        let scale = avail / sum;
        name_w *= scale;
        cat_w *= scale;
        fmt_w *= scale;
        bytes_w *= scale;
    }

    let x0 = rect.origin.x + pad_left;
    let x1 = x0 + name_w + gap;
    let x2 = x1 + cat_w + gap;
    let x3 = x2 + fmt_w + gap;
    [(x0, name_w), (x1, cat_w), (x2, fmt_w), (x3, bytes_w)]
}

fn emit_vram_list_header(
    rect: Rect,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 {
        return;
    }
    out.primitives.push(outlined(
        rect,
        0.0,
        Token::SURFACE_RAISED,
        Token::DIVIDER,
        1.0,
        0.0,
        z_bg,
    ));
    let col_bounds = compute_vram_list_columns(rect);
    let cols: [(&str, VramSortBy, AlignX); 4] = [
        (strings.vram_col_name, VramSortBy::Name, AlignX::Left),
        (
            strings.vram_col_category,
            VramSortBy::Category,
            AlignX::Left,
        ),
        (strings.vram_col_format, VramSortBy::Format, AlignX::Left),
        (strings.vram_col_bytes, VramSortBy::Bytes, AlignX::Right),
    ];
    for (idx, ((title, sort_by, align_x), (cx, cw))) in cols.into_iter().zip(col_bounds).enumerate()
    {
        if cw <= 2.0 {
            continue;
        }
        let c_rect = Rect::new(cx, rect.origin.y, cw, rect.size.y);
        let active = sort_by == state.vram.sort_by;
        let weight = if active { 700 } else { 600 };
        let sort_icon_reserve = if active && cw >= 32.0 { 14.0 } else { 0.0 };
        let right_pad = if idx == 0 { 10.0 } else { 2.0 };
        let text_w = (cw - 2.0 - right_pad - sort_icon_reserve).max(0.0);
        let display = ellipsize_text_line(emitter.text_ctx_mut(), title, 9.5, weight, text_w);
        let text_x = cx + 2.0;
        emitter.push_plain(
            out,
            &display,
            Rect::new(text_x, rect.origin.y, text_w, rect.size.y),
            9.5,
            weight,
            align_x,
            AlignY::Middle,
            if active {
                Token::PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            z_text,
        );
        if active && sort_icon_reserve > 0.0 {
            push_fluent_icon(
                out,
                if state.vram.sort_order == VramSortOrder::Desc {
                    FluentIcon::SortDesc
                } else {
                    FluentIcon::SortAsc
                },
                Rect::new(cx + cw - 13.0, rect.origin.y + 4.0, 12.0, 16.0),
                10.0,
                Token::PRIMARY,
                z_text,
            );
        }
        if idx > 0 {
            out.primitives.push(surface(
                Rect::new(
                    cx - 3.0,
                    rect.origin.y + 4.0,
                    1.0,
                    (rect.size.y - 8.0).max(0.0),
                ),
                0.0,
                Token::DIVIDER,
                z_bg + 1,
            ));
        }
        out.sub_hits.push(
            HitRegion::new(
                devtools_vram_sort_column_key(sort_by),
                DEBUG_LAYER,
                u32::from(z_bg + 1),
                c_rect,
            )
            .with_cursor(CursorKind::Pointer),
        );
    }
}

fn emit_vram_list_cells(
    rect: Rect,
    res: &VramResourceSummary,
    _total_bytes: u64,
    strings: &DevToolsStrings,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let col_bounds = compute_vram_list_columns(rect);
    let name = format_vram_resource_display_name(res, strings);
    let cat = vram_category_label(res.category, strings);
    let fmt_size = if res.width > 0 && res.height > 0 {
        format!("{} {}x{}", res.format, res.width, res.height)
    } else {
        res.format.clone()
    };
    let bytes_s = format_bytes(res.allocation_bytes);

    let vals: [(&str, AlignX, u16, Token); 4] = [
        (name.as_str(), AlignX::Left, 500, Token::TEXT_PRIMARY),
        (cat, AlignX::Left, 400, Token::TEXT_SECONDARY),
        (fmt_size.as_str(), AlignX::Left, 400, Token::TEXT_SECONDARY),
        (bytes_s.as_str(), AlignX::Right, 500, Token::TEXT_PRIMARY),
    ];
    for (idx, ((val, align_x, weight, token), (cx, cw))) in
        vals.into_iter().zip(col_bounds).enumerate()
    {
        if cw <= 2.0 {
            continue;
        }
        // 第 1 列（名称）右侧保留 >= 10px 截断安全留白，防止长名称紧贴第 2 列。
        let right_pad = if idx == 0 { 10.0 } else { 2.0 };
        let text_w = (cw - 2.0 - right_pad).max(0.0);
        let display = ellipsize_text_line(emitter.text_ctx_mut(), val, 9.5, weight, text_w);
        emitter.push_plain(
            out,
            &display,
            Rect::new(cx + 2.0, rect.origin.y, text_w, rect.size.y),
            9.5,
            weight,
            align_x,
            AlignY::Middle,
            token,
            z_text,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_right_pane(
    rect: Rect,
    panel_width: f32,
    snapshot: &super::DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_content: u16,
    z_text: u16,
    z_chrome: u16,
    z_chrome_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltips: &mut Vec<(u64, Rect, &'static str)>,
) -> (
    Rect,
    f32,
    usize,
    Rect,
    Rect,
    Option<VramPreviewBinding>,
    Option<usize>,
) {
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 {
        return (
            Rect::ZERO,
            0.0,
            out.primitives.len(),
            Rect::ZERO,
            Rect::ZERO,
            None,
            None,
        );
    }

    let props_h = if panel_width >= VRAM_RESPONSIVE_BREAKPOINT {
        VRAM_PROPS_HEIGHT_WIDE
    } else {
        VRAM_PROPS_HEIGHT_NARROW
    }
    .min((rect.size.y * 0.45).max(0.0));

    let preview_h = (rect.size.y - props_h).max(0.0);
    let preview_area = Rect::new(rect.origin.x, rect.origin.y, rect.size.x, preview_h);
    let props_area = Rect::new(
        rect.origin.x,
        rect.origin.y + preview_h,
        rect.size.x,
        props_h,
    );

    let selected_res = find_selected_resource(snapshot, state);

    // 右上纹理预览画布 F6 地标分区：画布焦点节点声明 ActivationPolicy::Custom 并排在首位，
    // 采用外扩 FocusVisualMargin::Standard 避免焦点环遮挡纹理像素。
    let has_preview_landmark = preview_area.size.x > 4.0 && preview_area.size.y > 4.0;
    if has_preview_landmark {
        emitter.focus_payload.begin_scope(
            FocusScope::new(DEVTOOLS_VRAM_PREVIEW_LANDMARK_SCOPE_ID).with_landmark(true),
        );
        emitter.focus_payload.push_node(
            FocusNode::new(DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID)
                .with_activation(ActivationPolicy::Custom),
        );
    }
    let (ch_btn_rect, preview_canvas_rect, binding, preview_prim_idx) =
        if let Some(res) = selected_res {
            if res.previewable {
                emit_vram_preview_area(
                    preview_area,
                    res,
                    snapshot,
                    state,
                    strings,
                    z_content,
                    z_text,
                    z_chrome,
                    z_chrome_text,
                    out,
                    emitter,
                    tooltips,
                )
            } else {
                emit_vram_degraded_view(
                    preview_area,
                    res,
                    snapshot,
                    state,
                    strings,
                    z_content,
                    z_text,
                    out,
                    emitter,
                );
                out.sub_hits.push(
                    HitRegion::new(
                        devtools_vram_preview_canvas_key(),
                        DEBUG_LAYER,
                        u32::from(z_content),
                        preview_area,
                    )
                    .with_cursor(CursorKind::Default),
                );
                (Rect::ZERO, preview_area, None, None)
            }
        } else {
            emitter.push_plain(
                out,
                strings.vram_preview_select_hint,
                preview_area,
                11.0,
                500,
                AlignX::Center,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_vram_preview_canvas_key(),
                    DEBUG_LAYER,
                    u32::from(z_content),
                    preview_area,
                )
                .with_cursor(CursorKind::Default),
            );
            (Rect::ZERO, preview_area, None, None)
        };
    if has_preview_landmark {
        let visual_rect = if preview_canvas_rect.size.x > 4.0 && preview_canvas_rect.size.y > 4.0 {
            preview_canvas_rect
        } else {
            preview_area
        };
        emitter.focus_payload.push_visual(
            DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID,
            FocusVisualSpec::new(visual_rect, 2.0).with_margin(FocusVisualMargin::Standard),
            None,
        );
        emitter.focus_payload.end_scope();
    }

    // 右下属性卡 F6 地标分区。
    let has_props_landmark = props_area.size.x > 4.0 && props_area.size.y > 4.0;
    if has_props_landmark {
        emitter.focus_payload.begin_scope(
            FocusScope::new(DEVTOOLS_VRAM_PROPS_LANDMARK_SCOPE_ID).with_landmark(true),
        );
        emitter
            .focus_payload
            .push_node(FocusNode::new(DEVTOOLS_VRAM_PROPS_FOCUS_ID));
        emitter.focus_payload.push_visual(
            DEVTOOLS_VRAM_PROPS_FOCUS_ID,
            FocusVisualSpec::new(props_area, 2.0),
            None,
        );
    }
    let (props_viewport, props_content_h, props_start) = emit_vram_properties_card(
        props_area,
        selected_res,
        snapshot,
        state,
        strings,
        z_content,
        z_text,
        out,
        emitter,
    );
    if has_props_landmark {
        emitter.focus_payload.end_scope();
    }

    (
        props_viewport,
        props_content_h,
        props_start,
        ch_btn_rect,
        preview_canvas_rect,
        binding,
        preview_prim_idx,
    )
}

fn find_selected_resource<'a>(
    snapshot: &'a super::DevToolsSnapshot,
    state: &DevToolsState,
) -> Option<&'a VramResourceSummary> {
    let inv = snapshot.vram_inventory.as_ref()?;
    match state.vram.selection? {
        VramSelection::Category(_) => None,
        VramSelection::Resource(id) | VramSelection::UncapPage(id) => {
            inv.resources.iter().find(|r| r.id == id)
        }
        VramSelection::SubItem { resource_id, .. } => {
            inv.resources.iter().find(|r| r.id == resource_id)
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_preview_area(
    area: Rect,
    res: &VramResourceSummary,
    snapshot: &super::DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_content: u16,
    _z_text: u16,
    z_chrome: u16,
    z_chrome_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltips: &mut Vec<(u64, Rect, &'static str)>,
) -> (Rect, Rect, Option<VramPreviewBinding>, Option<usize>) {
    let tex_w = (res.width.max(1)) as f32;
    let tex_h = (res.height.max(1)) as f32;
    let linear_source = vram_format_needs_linear_source(&res.format);

    let mut tex_state = TextureInspectorState::new();
    tex_state.zoom = state.vram.zoom;
    tex_state.fit_mode = state.vram.fit_mode;
    tex_state.pan = state.vram.pan;
    tex_state.channel = state.vram.channel;
    tex_state.channel_dropdown_open = state.vram.channel_dropdown_open;
    tex_state.checkerboard = state.vram.checkerboard;
    tex_state.overlay_bounds = state.vram.overlay_bounds;
    tex_state.export_state = state.vram.export_state.clone();

    let source = TextureInspectorSource::VramResource {
        resource_id: res.id,
        bindless_slot: res.bindless_slot.or(res.layer_index),
        extent: (res.width.max(1), res.height.max(1)),
        is_linear: linear_source,
        is_single_channel_r8: vram_format_is_single_channel_r8(&res.format),
        uv_min: [0.0, 0.0],
        uv_max: [1.0, 1.0],
    };
    let tex_keys = TextureInspectorKeys {
        canvas: devtools_vram_preview_canvas_key(),
        zoom_fit: devtools_vram_preview_fit_key(),
        zoom_one_to_one: devtools_vram_preview_one_to_one_key(),
        channel_key: devtools_vram_channel_key,
        channel_dropdown: devtools_vram_channel_dropdown_key(),
        checkerboard: devtools_vram_checkerboard_key(),
        export_png: devtools_vram_export_png_key(),
        overlay_bounds: Some(devtools_vram_overlay_bounds_key()),
        depth_remap: None,
        hdr_tonemap: None,
        compare_toggle: None,
        compare_handle: None,
        diagnostic_mode: None,
        diagnostic_surface: None,
        crosshair_toggle: None,
        more_menu: None,
        compare_slot_b: None,
        depth_min_dec: None,
        depth_min_inc: None,
        depth_max_dec: None,
        depth_max_inc: None,
        depth_reset: None,
        hdr_ev_dec: None,
        hdr_ev_inc: None,
        hdr_gamma_dec: None,
        hdr_gamma_inc: None,
        hdr_reset: None,
        hdr_tonemap_op_key: None,
    };

    let tex_res = emit_texture_inspector(
        area,
        TextureInspectorCaps::VRAM,
        &tex_state,
        Some(&source),
        None,
        &tex_keys,
        None,
        state.hovered_key,
        strings,
        z_chrome,
        z_content,
        z_chrome_text,
        out,
        emitter,
        tooltips,
    );
    let ch_btn_rect = tex_res.channel_dropdown_btn_rect;
    let canvas_rect = tex_res.canvas_rect;
    let Some(preview_prim_idx) = tex_res.preview_primitive_indices[0] else {
        return (ch_btn_rect, canvas_rect, None, None);
    };

    let effective_zoom =
        tex_state.effective_zoom(canvas_rect, (res.width.max(1), res.height.max(1)));
    let filter = if effective_zoom >= 2.0 {
        ExternalTextureFilter::Nearest
    } else {
        ExternalTextureFilter::Bilinear
    };
    let draw_w = tex_w * effective_zoom;
    let draw_h = tex_h * effective_zoom;
    let cx = canvas_rect.origin.x + canvas_rect.size.x * 0.5 + state.vram.pan.x;
    let cy = canvas_rect.origin.y + canvas_rect.size.y * 0.5 + state.vram.pan.y;
    let full_tex_rect = Rect::new(cx - draw_w * 0.5, cy - draw_h * 0.5, draw_w, draw_h);
    let clip_x0 = full_tex_rect.origin.x.max(canvas_rect.origin.x);
    let clip_y0 = full_tex_rect.origin.y.max(canvas_rect.origin.y);
    let clip_x1 = full_tex_rect.max().x.min(canvas_rect.max().x);
    let clip_y1 = full_tex_rect.max().y.min(canvas_rect.max().y);
    let vis_rect = Rect::new(
        clip_x0,
        clip_y0,
        (clip_x1 - clip_x0).max(0.0),
        (clip_y1 - clip_y0).max(0.0),
    );
    let uv_min = [
        ((clip_x0 - full_tex_rect.origin.x) / draw_w).clamp(0.0, 1.0),
        ((clip_y0 - full_tex_rect.origin.y) / draw_h).clamp(0.0, 1.0),
    ];
    let uv_max = [
        ((clip_x1 - full_tex_rect.origin.x) / draw_w).clamp(0.0, 1.0),
        ((clip_y1 - full_tex_rect.origin.y) / draw_h).clamp(0.0, 1.0),
    ];

    // 图集子项框线叠加（按可见 UV 裁剪 + 512 硬上限）。
    if state.vram.overlay_bounds
        && let Some(subs) = snapshot.vram_sub_items.get(&res.id)
    {
        let mut drawn = 0usize;
        let mut overflowed = false;
        let selected_sub = match state.vram.selection {
            Some(VramSelection::SubItem {
                resource_id,
                sub_item_index,
            }) if resource_id == res.id => Some(sub_item_index),
            _ => None,
        };

        for (idx, item) in subs.iter().enumerate() {
            let [u0, v0, u1, v1] = item.uv_rect;
            if u1 < uv_min[0] || u0 > uv_max[0] || v1 < uv_min[1] || v0 > uv_max[1] {
                continue;
            }
            if drawn >= VRAM_MAX_OVERLAY_BOUNDS {
                overflowed = true;
                break;
            }
            let bx = full_tex_rect.origin.x + u0 * draw_w;
            let by = full_tex_rect.origin.y + v0 * draw_h;
            let bw = ((u1 - u0) * draw_w).max(2.0);
            let bh = ((v1 - v0) * draw_h).max(2.0);
            let box_rect = Rect::new(
                bx.max(canvas_rect.origin.x),
                by.max(canvas_rect.origin.y),
                (bx + bw).min(canvas_rect.max().x) - bx.max(canvas_rect.origin.x),
                (by + bh).min(canvas_rect.max().y) - by.max(canvas_rect.origin.y),
            );
            if box_rect.size.x <= 1.0 || box_rect.size.y <= 1.0 {
                continue;
            }
            let idx_u32 = idx as u32;
            let is_sel = selected_sub == Some(idx_u32);
            let is_hov = state.vram.hovered_sub_item == Some(idx_u32);
            let color = if is_sel {
                SUBITEM_SELECTED_BOX_RGBA
            } else if is_hov {
                SUBITEM_HOVER_BOX_RGBA
            } else {
                SUBITEM_BOX_RGBA
            };
            let thickness = if is_sel || is_hov { 2.0 } else { 1.0 };
            emit_rgba_outline(
                &mut out.primitives,
                box_rect,
                color,
                thickness,
                z_content + 4,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_vram_subitem_overlay_key(idx_u32),
                    DEBUG_LAYER,
                    u32::from(z_content + 5),
                    box_rect,
                )
                .with_cursor(CursorKind::Pointer),
            );
            drawn += 1;
        }

        if overflowed {
            let badge_w = (emitter.measure_width(strings.vram_preview_bounds_capped, 9.0, 600)
                + 16.0)
                .ceil()
                .max(64.0);
            let badge_rect = Rect::new(
                canvas_rect.max().x - badge_w - 6.0,
                canvas_rect.origin.y + 6.0,
                badge_w,
                18.0,
            );
            let badge_desc = BadgeDesc::new(badge_rect, strings.vram_preview_bounds_capped)
                .variant(BadgeVariant::Warning);
            emit_native_badge(
                out,
                emitter,
                &badge_desc,
                strings.vram_preview_bounds_capped,
                9.0,
                600,
                z_content + 6,
            );
        }
    }

    let binding = VramPreviewBinding {
        resource_id: res.id,
        kind: res.kind,
        bindless_slot: res.bindless_slot,
        layer_index: res.layer_index,
        dest_rect: vis_rect,
        uv_min,
        uv_max,
        channel: state.vram.channel,
        filter,
        linear_source,
    };
    (
        ch_btn_rect,
        canvas_rect,
        Some(binding),
        Some(preview_prim_idx),
    )
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_degraded_view(
    area: Rect,
    res: &VramResourceSummary,
    snapshot: &super::DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_content: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    if area.size.x <= 12.0 || area.size.y <= 12.0 {
        return;
    }
    let card = Rect::new(
        area.origin.x + 12.0,
        area.origin.y + 12.0,
        (area.size.x - 24.0).max(0.0),
        (area.size.y - 24.0).max(0.0),
    );
    out.primitives.push(outlined(
        card,
        6.0,
        Token::SURFACE_RAISED,
        Token::DIVIDER,
        1.0,
        0.0,
        z_content,
    ));

    let inner_x = card.origin.x + 14.0;
    let inner_w = (card.size.x - 28.0).max(0.0);
    let mut y = card.origin.y + 14.0;

    let title = format_vram_resource_display_name(res, strings);
    emitter.push_plain(
        out,
        &title,
        Rect::new(inner_x, y, inner_w, 22.0),
        12.5,
        600,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
    );
    y += 26.0;

    if state.vram.frozen {
        emitter.push_plain(
            out,
            strings.vram_preview_frozen_fallback,
            Rect::new(inner_x, y, inner_w, 20.0),
            10.5,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::PRIMARY,
            z_text,
        );
        y += 24.0;
    }

    if let Some(reason) = res.unsampleable_reason {
        let reason_text = match reason {
            VramUnsampleableReason::DepthOrMsaaNoSampledUsage => strings.vram_reason_depth_msaa,
            VramUnsampleableReason::SwapchainPresentOnly => strings.vram_reason_swapchain,
            VramUnsampleableReason::BackdropScratchActiveTarget => {
                strings.vram_reason_backdrop_scratch
            }
            VramUnsampleableReason::BlurTargetGeneralLayout => strings.vram_reason_blur_general,
            VramUnsampleableReason::VideoYuvPlanarSource => strings.vram_reason_video_yuv,
            VramUnsampleableReason::NonTextureBuffer => strings.vram_reason_non_texture,
        };
        emitter.push_plain(
            out,
            reason_text,
            Rect::new(inner_x, y, inner_w, 22.0),
            10.5,
            400,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        y += 28.0;
    }

    let Some(inv) = snapshot.vram_inventory.as_ref() else {
        return;
    };

    match res.category {
        VramCategory::PersistentPool => {
            if let Some(tlsf) = snapshot.tlsf_topology.as_ref() {
                let wide = inner_w >= 420.0;
                emit_tlsf_block_map(
                    inner_x,
                    y,
                    inner_w,
                    wide,
                    tlsf,
                    strings,
                    DevToolsSpanSection::VramProperties,
                    ClipRect::new(card),
                    z_content + 1,
                    z_text,
                    out,
                    emitter,
                );
            }
        }
        VramCategory::TransientRing => {
            let ring = &inv.transient_ring;
            let cap = ring.slot_capacity_bytes.max(1);
            let slots = ring.frames_in_flight.clamp(1, 6);
            for slot in 0..slots {
                if y + 20.0 > card.max().y - 12.0 {
                    break;
                }
                let used = if slot == 0 { ring.frame_used_bytes } else { 0 };
                let ratio = (used as f32 / cap as f32).clamp(0.0, 1.0);
                let label = format!("{} #{slot}", strings.vram_transient_slot);
                emitter.push_plain(
                    out,
                    &label,
                    Rect::new(inner_x, y, 76.0, 16.0),
                    10.0,
                    500,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_SECONDARY,
                    z_text,
                );
                let bar_rect =
                    Rect::new(inner_x + 80.0, y + 3.0, (inner_w - 150.0).max(20.0), 10.0);
                out.primitives.push(outlined(
                    bar_rect,
                    3.0,
                    Token::SURFACE_SUNKEN,
                    Token::DIVIDER,
                    1.0,
                    0.0,
                    z_content + 1,
                ));
                if ratio > 0.0 {
                    let fill_rect = Rect::new(
                        bar_rect.origin.x + 1.0,
                        bar_rect.origin.y + 1.0,
                        ((bar_rect.size.x - 2.0) * ratio).max(3.0),
                        8.0,
                    );
                    push_rgba_rect(
                        &mut out.primitives,
                        fill_rect,
                        VRAM_CATEGORY_COLORS[VramCategory::TransientRing.index()],
                        2.0,
                        z_content + 2,
                    );
                }
                emitter.push_plain(
                    out,
                    &format_bytes(u64::from(used)),
                    Rect::new(bar_rect.max().x + 6.0, y, 64.0, 16.0),
                    9.5,
                    500,
                    AlignX::Right,
                    AlignY::Middle,
                    Token::TEXT_PRIMARY,
                    z_text,
                );
                y += 20.0;
            }
            if y + 20.0 <= card.max().y - 8.0 {
                let stats = format!(
                    "{}: {} | {}: {}",
                    strings.vram_transient_high_water,
                    format_bytes(u64::from(ring.high_water_bytes)),
                    strings.vram_transient_overflows,
                    ring.overflows
                );
                emitter.push_plain(
                    out,
                    &stats,
                    Rect::new(inner_x, y + 4.0, inner_w, 18.0),
                    10.0,
                    500,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_SECONDARY,
                    z_text,
                );
            }
        }
        VramCategory::Staging => {
            let st = &inv.staging_breakdown;
            let lanes = [
                (strings.vram_staging_core, st.core_staging_bytes),
                (strings.vram_staging_tile, st.tile_atlas_staging_bytes),
                (strings.vram_staging_bc7, st.bc7_atlas_staging_bytes),
                (strings.vram_staging_video, st.video_staging_bytes),
                (strings.vram_staging_atlas, st.atlas_staging_bytes),
                (strings.vram_staging_deferred, st.deferred_staging_bytes),
            ];
            let clip = ClipRect::new(card);
            for (k, v) in lanes {
                if y + 18.0 > card.max().y - 8.0 {
                    break;
                }
                let val_str = format_bytes(v);
                emit_kv_row(
                    Rect::new(inner_x, y, inner_w, 18.0),
                    k,
                    &val_str,
                    DevToolsSpanSection::VramProperties,
                    clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 19.0;
            }
        }
        VramCategory::CustomViewport => {
            let btn_w = (emitter.measure_width(strings.vram_preview_resolve_btn, 10.5, 600) + 24.0)
                .clamp(120.0, inner_w.max(120.0));
            let btn_rect = Rect::new(inner_x, y, btn_w, 26.0);
            let res_key = devtools_vram_preview_resolve_key();
            let res_desc = ButtonDesc::new(btn_rect, strings.vram_preview_resolve_btn)
                .with_variant(ButtonVariant::Secondary)
                .with_radius(4.0);
            let mut tokens = soft_primary_button_tokens();
            tokens.border = Token::PRIMARY;
            emit_native_button_with_tokens(
                out,
                emitter,
                res_key,
                &res_desc,
                ControlState {
                    phase: if state.hovered_key == Some(res_key) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                },
                tokens,
                strings.vram_preview_resolve_btn,
                10.5,
                600,
                z_content + 1,
                None,
            );
        }
        _ => {}
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_properties_card(
    area: Rect,
    selected_res: Option<&VramResourceSummary>,
    snapshot: &super::DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_content: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> (Rect, f32, usize) {
    if area.size.x <= 4.0 || area.size.y <= 4.0 {
        return (area, 0.0, out.primitives.len());
    }
    out.primitives.push(outlined(
        area,
        0.0,
        Token::SURFACE,
        Token::DIVIDER,
        1.0,
        0.0,
        z_content,
    ));
    out.sub_hits.push(
        HitRegion::new(
            devtools_vram_props_area_key(),
            DEBUG_LAYER,
            u32::from(z_content),
            area,
        )
        .with_cursor(CursorKind::Default),
    );

    let hdr_h = 24.0_f32.min(area.size.y);
    let hdr_rect = Rect::new(area.origin.x, area.origin.y, area.size.x, hdr_h);
    out.primitives.push(outlined(
        hdr_rect,
        0.0,
        Token::SURFACE_RAISED,
        Token::DIVIDER,
        1.0,
        0.0,
        z_content + 1,
    ));
    let copy_w = (emitter.measure_width(strings.vram_props_copy_summary, 9.5, 500) + 18.0)
        .ceil()
        .clamp(72.0, 136.0);
    let title_max_w = (hdr_rect.size.x - copy_w - 24.0).max(0.0);
    if title_max_w >= 24.0 && hdr_h >= 14.0 {
        let title = ellipsize_text_line(
            emitter.text_ctx_mut(),
            strings.vram_props_title,
            10.0,
            600,
            title_max_w,
        );
        emitter.push_plain(
            out,
            &title,
            Rect::new(
                hdr_rect.origin.x + 8.0,
                hdr_rect.origin.y,
                title_max_w,
                hdr_h,
            ),
            10.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
    }
    if area.size.x > copy_w + 16.0 && hdr_h >= 18.0 {
        let copy_rect = Rect::new(
            hdr_rect.max().x - copy_w - 8.0,
            hdr_rect.origin.y + (hdr_h - 18.0) * 0.5,
            copy_w,
            18.0,
        );
        let copy_key = devtools_vram_props_copy_key();
        let copy_desc = ButtonDesc::new(copy_rect, strings.vram_props_copy_summary)
            .with_variant(ButtonVariant::Secondary)
            .with_radius(4.0);
        emit_native_button(
            out,
            emitter,
            copy_key,
            &copy_desc,
            ControlState {
                phase: if state.hovered_key == Some(copy_key) {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            strings.vram_props_copy_summary,
            9.5,
            500,
            z_content + 2,
            None,
        );
        // BG-09: 显式关闭预览 / 取消选中按钮。
        if state.vram.selection.is_some() {
            let close_lbl = strings.vram_close_preview;
            let close_w = (emitter.measure_width(close_lbl, 9.5, 500) + 12.0).max(48.0);
            if copy_rect.origin.x - 6.0 - close_w > hdr_rect.origin.x + 64.0 {
                let close_rect = Rect::new(
                    copy_rect.origin.x - 6.0 - close_w,
                    hdr_rect.origin.y + (hdr_h - 18.0) * 0.5,
                    close_w,
                    18.0,
                );
                let close_key = crate::devtools_vram_close_preview_key();
                let close_desc = ButtonDesc::new(close_rect, close_lbl)
                    .with_variant(ButtonVariant::Subtle)
                    .with_radius(4.0);
                emit_native_button(
                    out,
                    emitter,
                    close_key,
                    &close_desc,
                    ControlState {
                        phase: if state.hovered_key == Some(close_key) {
                            PointerPhase::Hovered
                        } else {
                            PointerPhase::Idle
                        },
                        ..ControlState::default()
                    },
                    close_lbl,
                    9.5,
                    500,
                    z_content + 2,
                    None,
                );
            }
        }
    }

    let body_rect = Rect::new(
        area.origin.x,
        area.origin.y + hdr_h,
        area.size.x,
        (area.size.y - hdr_h).max(0.0),
    );
    // 仅从属性正文行开始纳入裁剪区，避免 24px 标题栏与 Copy Summary 按钮被 body_rect 裁掉。
    let body_prim_start = out.primitives.len();
    let Some(res) = selected_res else {
        return (body_rect, 0.0, body_prim_start);
    };

    let mut rows: Vec<(String, String)> = Vec::with_capacity(8);
    let display_name = format_vram_resource_display_name(res, strings);
    rows.push((strings.vram_props_display_name.to_owned(), display_name));
    rows.push((
        strings.vram_props_debug_label.to_owned(),
        res.debug_label
            .clone()
            .unwrap_or_else(|| strings.vram_props_default_fallback.to_owned()),
    ));
    let id_val = if let Some(slot) = res.bindless_slot {
        format!("#{} ({}: {slot})", res.id, strings.vram_props_bindless_slot)
    } else {
        format!("#{}", res.id)
    };
    rows.push((strings.vram_props_resource_id.to_owned(), id_val));
    rows.push((strings.vram_props_format.to_owned(), res.format.clone()));
    let dims = if res.width > 0 && res.height > 0 {
        format!("{} x {}", res.width, res.height)
    } else {
        format_bytes(res.allocation_bytes)
    };
    rows.push((strings.vram_props_dimensions.to_owned(), dims));

    let bytes_val = if res.is_estimated_only {
        format!(
            "{} ({})",
            format_bytes(res.allocation_bytes),
            strings.vram_props_estimated_only
        )
    } else {
        format!(
            "{} {} / {} {}",
            format_bytes(res.allocation_bytes),
            strings.vram_props_driver_unit,
            format_bytes(res.estimated_bytes),
            strings.vram_props_est_unit
        )
    };
    rows.push((strings.vram_props_bytes.to_owned(), bytes_val));

    let usage_val = if res.previewable {
        strings.vram_props_preview_yes.to_owned()
    } else {
        strings.vram_props_preview_no.to_owned()
    };
    rows.push((strings.vram_props_usage_preview.to_owned(), usage_val));

    if let Some(occ) = res.occupancy_ratio {
        rows.push((
            strings.vram_props_occupancy.to_owned(),
            format!("{:.1}%", occ * 100.0),
        ));
    }

    if let Some(VramSelection::SubItem {
        resource_id,
        sub_item_index,
    }) = state.vram.selection
        && resource_id == res.id
        && let Some(item) = snapshot
            .vram_sub_items
            .get(&resource_id)
            .and_then(|s| s.get(sub_item_index as usize))
    {
        rows.push((
            format!("{}{sub_item_index}", strings.vram_props_sub_item_prefix),
            format!(
                "{} ({}, {}, {}x{})",
                item.label,
                item.pixel_rect.x,
                item.pixel_rect.y,
                item.pixel_rect.width,
                item.pixel_rect.height
            ),
        ));
    }

    let row_h = 18.0;
    let content_height = (rows.len() as f32) * row_h + 8.0;
    let scroll_y = state.vram.props_scroll.offset().y.max(0.0);
    let clip = ClipRect::new(body_rect);
    let mut y = body_rect.origin.y + 4.0 - scroll_y;
    for (k, v) in &rows {
        if y + row_h >= body_rect.origin.y && y <= body_rect.max().y {
            emit_kv_row(
                Rect::new(
                    body_rect.origin.x + 6.0,
                    y,
                    (body_rect.size.x - 12.0).max(0.0),
                    row_h,
                ),
                k,
                v,
                DevToolsSpanSection::VramProperties,
                clip,
                z_text,
                out,
                emitter,
            );
        }
        y += row_h;
    }

    (body_rect, content_height, body_prim_start)
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_category_dropdown(
    anchor: Vec2,
    viewport: Vec2,
    current: Option<VramCategory>,
    total_resource_count: usize,
    hovered_key: Option<u64>,
    strings: &DevToolsStrings,
    z: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let mut items: Vec<(u64, String, bool, bool, Option<FluentIcon>)> =
        Vec::with_capacity(1 + VramCategory::ALL.len());
    items.push((
        devtools_vram_category_option_key(None),
        format_vram_all_categories_label(strings, total_resource_count),
        current.is_none(),
        true,
        None,
    ));
    for cat in VramCategory::ALL {
        items.push((
            devtools_vram_category_option_key(Some(cat)),
            vram_category_label(cat, strings).to_owned(),
            current == Some(cat),
            true,
            None,
        ));
    }
    emit_toolbar_dropdown_list_with_enabled(
        devtools_vram_category_menu_key(),
        &items,
        hovered_key,
        anchor,
        viewport,
        184.0,
        z,
        out,
        emitter,
    );
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_sort_dropdown(
    anchor: Vec2,
    viewport: Vec2,
    current: VramSortBy,
    hovered_key: Option<u64>,
    strings: &DevToolsStrings,
    z: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let items: Vec<(u64, String, bool, bool, Option<FluentIcon>)> = VramSortBy::ALL
        .iter()
        .copied()
        .map(|by| {
            let label = match by {
                VramSortBy::Bytes => strings.vram_sort_bytes,
                VramSortBy::Name => strings.vram_sort_name,
                VramSortBy::Format => strings.vram_sort_format,
                VramSortBy::Category => strings.vram_sort_category,
            };
            (
                devtools_vram_sort_column_key(by),
                label.to_owned(),
                current == by,
                true,
                None,
            )
        })
        .collect();
    emit_toolbar_dropdown_list_with_enabled(
        devtools_vram_sort_menu_key(),
        &items,
        hovered_key,
        anchor,
        viewport,
        140.0,
        z,
        out,
        emitter,
    );
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_channel_dropdown(
    anchor: Vec2,
    viewport: Vec2,
    current: VramChannelFilter,
    is_r8: bool,
    hovered_key: Option<u64>,
    z: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let items: Vec<(u64, String, bool, bool, Option<FluentIcon>)> = VramChannelFilter::ALL
        .iter()
        .copied()
        .map(|ch| {
            let enabled = !(is_r8
                && matches!(
                    ch,
                    VramChannelFilter::Green | VramChannelFilter::Blue | VramChannelFilter::Alpha
                ));
            (
                devtools_vram_channel_key(ch),
                ch.label().to_owned(),
                current == ch,
                enabled,
                None,
            )
        })
        .collect();
    emit_toolbar_dropdown_list_with_enabled(
        devtools_vram_channel_menu_key(),
        &items,
        hovered_key,
        anchor,
        viewport,
        96.0,
        z,
        out,
        emitter,
    );
}

fn emit_vram_toast(
    preview_bounds: Rect,
    state: &DevToolsState,
    z: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let (msg, severity) = match &state.vram.export_state {
        VramExportState::Completed {
            message,
            frames_remaining,
        } if *frames_remaining > 0 => (Some(message.as_str()), Severity::Success),
        VramExportState::Failed {
            message,
            frames_remaining,
        } if *frames_remaining > 0 => (Some(message.as_str()), Severity::Error),
        _ => (
            state
                .copy_feedback
                .as_ref()
                .filter(|(_, rem)| *rem > 0)
                .map(|(m, _)| m.as_str()),
            Severity::Info,
        ),
    };
    let Some(text) = msg else {
        return;
    };
    let margin = 8.0_f32;
    let max_w = (preview_bounds.size.x - margin * 2.0).max(0.0);
    let max_h = (preview_bounds.size.y - margin * 2.0).max(0.0);
    if text.is_empty() || max_w < 64.0 || max_h < 22.0 {
        return;
    }
    let w = (emitter.measure_width(text, 10.5, 500) + 60.0)
        .ceil()
        .clamp(64.0_f32.min(max_w), max_w);
    let h = 28.0_f32.min(max_h);
    let rect = Rect::new(
        (preview_bounds.max().x - w - margin).max(preview_bounds.origin.x + margin),
        (preview_bounds.max().y - h - margin).max(preview_bounds.origin.y + margin),
        w,
        h,
    );
    // 与 emit_native_toast 保持一致：预留 12px 左内边距 + 32px 关闭按钮区 + 12px 安全留白（>= 10px）。
    let display = ellipsize_text_line(
        emitter.text_ctx_mut(),
        text,
        10.5,
        500,
        (rect.size.x - 56.0).max(0.0),
    );
    let mut entry = ToastEntry::new(devtools_vram_toast_key(), &display, severity);
    entry.copyable = false;
    entry.y_spring = ToastSpring::new(0.0);
    entry.opacity_spring = ToastSpring::new(1.0);
    emit_native_toast(
        out,
        emitter,
        devtools_vram_toast_key(),
        &entry,
        rect,
        &display,
        10.5,
        500,
        z,
    );
}

fn emit_rgba_outline(
    primitives: &mut Vec<GpuPrimitiveInstance>,
    rect: Rect,
    rgba: [u8; 4],
    thickness: f32,
    z: u16,
) {
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 || thickness <= 0.0 || rgba[3] == 0 {
        return;
    }
    let t = thickness.min(rect.size.x * 0.5).min(rect.size.y * 0.5);
    push_rgba_rect(
        primitives,
        Rect::new(rect.origin.x, rect.origin.y, rect.size.x, t),
        rgba,
        0.0,
        z,
    );
    push_rgba_rect(
        primitives,
        Rect::new(rect.origin.x, rect.max().y - t, rect.size.x, t),
        rgba,
        0.0,
        z,
    );
    let mid_h = (rect.size.y - t * 2.0).max(0.0);
    if mid_h > 0.0 {
        push_rgba_rect(
            primitives,
            Rect::new(rect.origin.x, rect.origin.y + t, t, mid_h),
            rgba,
            0.0,
            z,
        );
        push_rgba_rect(
            primitives,
            Rect::new(rect.max().x - t, rect.origin.y + t, t, mid_h),
            rgba,
            0.0,
            z,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rustc_hash::FxHashMap;
    use unbound_gpu::device::VramBudgetAvailability;
    use unbound_gpu::frame::GpuMemoryLedger;
    use unbound_gpu::{
        GpuVramInventorySnapshot, TransientRingInventoryInfo, VramBudgetSummary, VramCategory,
        VramResourceKind, VramResourceSummary, VramStagingBreakdown, VramSubItem, VramSubItemRect,
    };

    use super::*;
    use crate::{
        DevToolsAction, DevToolsDockSide, DevToolsHitTarget, DevToolsPanel, DevToolsSnapshot,
        DevToolsState, decode_devtools_key, emit_devtools_panel, encode_devtools_key,
    };
    use unbound_i18n::Locale;
    use unbound_widgets::scroll::ScrollPersistence;

    fn make_mock_snapshot(sub_item_count: usize) -> DevToolsSnapshot {
        let mut category_bytes = [0u64; 12];
        category_bytes[VramCategory::ImageAtlas.index()] = 16 * 1024 * 1024;
        category_bytes[VramCategory::GlyphAtlas.index()] = 4 * 1024 * 1024;

        let resources = vec![
            VramResourceSummary {
                id: 1,
                kind: VramResourceKind::ImageAtlasPage,
                category: VramCategory::ImageAtlas,
                debug_label: Some("Main Image Atlas".to_owned()),
                format: "R8G8B8A8_SRGB".to_owned(),
                width: 2048,
                height: 2048,
                allocation_bytes: 16 * 1024 * 1024,
                estimated_bytes: 16 * 1024 * 1024,
                is_estimated_only: false,
                bindless_slot: Some(48),
                layer_index: Some(0),
                occupancy_ratio: Some(0.75),
                sub_item_count: sub_item_count as u32,
                previewable: true,
                unsampleable_reason: None,
                generation: 1,
            },
            VramResourceSummary {
                id: 2,
                kind: VramResourceKind::GlyphAtlasPage,
                category: VramCategory::GlyphAtlas,
                debug_label: None,
                format: "R8_UNORM".to_owned(),
                width: 1024,
                height: 1024,
                allocation_bytes: 4 * 1024 * 1024,
                estimated_bytes: 1024 * 1024,
                is_estimated_only: false,
                bindless_slot: None,
                layer_index: Some(0),
                occupancy_ratio: Some(0.5),
                sub_item_count: 0,
                previewable: true,
                unsampleable_reason: None,
                generation: 1,
            },
        ];

        let mut sub_items_vec = Vec::with_capacity(sub_item_count);
        for i in 0..sub_item_count {
            let col = (i % 64) as u32;
            let row = (i / 64) as u32;
            sub_items_vec.push(VramSubItem {
                label: format!("icon_{i}"),
                pixel_rect: VramSubItemRect {
                    x: col * 32,
                    y: row * 32,
                    width: 32,
                    height: 32,
                },
                uv_rect: [
                    (col * 32) as f32 / 2048.0,
                    (row * 32) as f32 / 2048.0,
                    ((col + 1) * 32) as f32 / 2048.0,
                    ((row + 1) * 32) as f32 / 2048.0,
                ],
                bytes: 4096,
                meta: "RGBA8".to_owned(),
            });
        }
        let mut vram_sub_items = FxHashMap::default();
        vram_sub_items.insert(1, Arc::from(sub_items_vec));

        DevToolsSnapshot {
            viewport: Vec2::new(1280.0, 800.0),
            vram_inventory: Some(GpuVramInventorySnapshot {
                ledger: GpuMemoryLedger::default(),
                category_bytes,
                pipeline_internal_bytes: 512 * 1024,
                staging_breakdown: VramStagingBreakdown::default(),
                budget: VramBudgetSummary {
                    tracked_total_bytes: 20 * 1024 * 1024,
                    pipeline_internal_bytes: 512 * 1024,
                    suballocator_slack_bytes: 0,
                    driver_usage_bytes: Some(24 * 1024 * 1024),
                    driver_budget_bytes: Some(1024 * 1024 * 1024),
                    uncategorized_delta_bytes: Some(4 * 1024 * 1024),
                    is_software_rasterizer: false,
                    availability: VramBudgetAvailability::Available,
                },
                transient_ring: TransientRingInventoryInfo::default(),
                resources,
            }),
            vram_sub_items,
            ..DevToolsSnapshot::default()
        }
    }

    #[test]
    fn virtual_scrolling_5000_sub_items_emits_o_visible_rows() {
        let snapshot = make_mock_snapshot(5_000);
        let mut state = DevToolsState::new();
        state.open = true;
        state.dock = DevToolsDockSide::Undocked;
        state.active_panel = DevToolsPanel::Vram;
        state
            .vram
            .expanded_categories
            .insert(VramCategory::ImageAtlas);
        state.vram.expanded_pages.insert(1);
        state.vram.uncapped_pages.insert(1);

        let panel_out = emit_devtools_panel(&snapshot, &state);
        assert!(
            panel_out.tree_content_height > 5_000.0 * VRAM_ROW_HEIGHT,
            "5000 sub-items should yield full virtual scroll height"
        );
        let tree_prim_count = panel_out.tree_primitive_range.len();
        assert!(
            tree_prim_count < 300,
            "virtualized tree primitive count should be O(visible rows), got {tree_prim_count}"
        );
    }

    #[test]
    fn vram_scroll_areas_are_explicitly_ephemeral() {
        let snapshot = make_mock_snapshot(10);
        let mut state = DevToolsState::new();
        state.open = true;
        state.dock = DevToolsDockSide::Undocked;
        state.active_panel = DevToolsPanel::Vram;
        state.vram.selection = Some(VramSelection::Resource(1));

        let panel_out = emit_devtools_panel(&snapshot, &state);
        assert!(panel_out.output.scroll_areas.len() >= 2);
        for area in &panel_out.output.scroll_areas {
            assert_eq!(area.persistence, ScrollPersistence::Ephemeral);
        }
    }

    #[test]
    fn vram_hit_target_keys_round_trip() {
        let mut targets = vec![
            DevToolsHitTarget::PanelTab(DevToolsPanel::Vram),
            DevToolsHitTarget::PerfOpenVramInspectorButton,
            DevToolsHitTarget::VramDeltaInfoIcon,
            DevToolsHitTarget::VramViewModeButton(VramViewMode::Tree),
            DevToolsHitTarget::VramViewModeButton(VramViewMode::List),
            DevToolsHitTarget::VramSearchBox,
            DevToolsHitTarget::VramSearchClearButton,
            DevToolsHitTarget::VramCategoryDropdownButton,
            DevToolsHitTarget::VramCategoryClearButton,
            DevToolsHitTarget::VramCategoryOption(None),
            DevToolsHitTarget::VramSortDropdownButton,
            DevToolsHitTarget::VramRefreshButton,
            DevToolsHitTarget::VramFreezeButton,
            DevToolsHitTarget::VramCopySummaryButton(VramExportFormat::Markdown),
            DevToolsHitTarget::VramCopySummaryButton(VramExportFormat::Json),
            DevToolsHitTarget::VramRow(42),
            DevToolsHitTarget::VramRowToggle(7),
            DevToolsHitTarget::VramPreviewFitButton,
            DevToolsHitTarget::VramPreviewOneToOneButton,
            DevToolsHitTarget::VramChannelDropdownButton,
            DevToolsHitTarget::VramCheckerboardToggle,
            DevToolsHitTarget::VramOverlayBoundsToggle,
            DevToolsHitTarget::VramExportPngButton,
            DevToolsHitTarget::VramPreviewCanvas,
            DevToolsHitTarget::VramSubItemOverlay(123),
            DevToolsHitTarget::VramPreviewResolveButton,
            DevToolsHitTarget::VramPropsCopySummaryButton,
        ];
        for cat in VramCategory::ALL {
            targets.push(DevToolsHitTarget::VramStackedBarSegment(cat));
            targets.push(DevToolsHitTarget::VramCategoryOption(Some(cat)));
        }
        for sort_by in VramSortBy::ALL {
            targets.push(DevToolsHitTarget::VramSortColumnHeader(sort_by));
        }
        for ch in VramChannelFilter::ALL {
            targets.push(DevToolsHitTarget::VramChannelButton(ch));
        }

        for target in targets {
            let key = encode_devtools_key(target);
            assert_eq!(decode_devtools_key(key), Some(target));
        }
    }

    #[test]
    fn responsive_breakpoints_produce_non_negative_geometry() {
        let viewports = [
            (DevToolsDockSide::Undocked, Vec2::new(1280.0, 800.0), true),
            (DevToolsDockSide::Right, Vec2::new(1280.0, 800.0), false),
            (DevToolsDockSide::Bottom, Vec2::new(1280.0, 800.0), false),
            (DevToolsDockSide::Undocked, Vec2::new(380.0, 720.0), false),
            (DevToolsDockSide::Undocked, Vec2::new(280.0, 600.0), false),
        ];

        for (dock, vp, expect_horizontal) in viewports {
            let mut snapshot = make_mock_snapshot(8);
            snapshot.viewport = vp;
            let mut state = DevToolsState::new();
            state.open = true;
            state.dock = dock;
            state.panel_size = 380.0;
            state.active_panel = DevToolsPanel::Vram;
            state.vram.selection = Some(VramSelection::Resource(1));

            let panel_out = emit_devtools_panel(&snapshot, &state);
            let l = panel_out.layout;
            for r in [
                l.panel_rect,
                l.toolbar_rect,
                l.search_rect,
                l.tree_rect,
                l.splitter_rect,
                l.detail_rect,
            ] {
                assert!(r.size.x >= 0.0 && r.size.y >= 0.0, "negative size in {r:?}");
            }
            if expect_horizontal {
                assert!(l.detail_rect.origin.x > l.tree_rect.origin.x);
            }
        }
    }

    #[test]
    fn localization_and_export_summaries_work_for_en_and_zh() {
        let snapshot = make_mock_snapshot(2);
        let inv = snapshot.vram_inventory.as_ref().expect("vram inventory");

        for locale in [Locale::EnUs, Locale::ZhCn] {
            let strings = &DevToolsStrings::for_locale(locale);
            assert!(!DevToolsPanel::Vram.localized_label(strings).is_empty());

            let named = format_vram_resource_display_name(&inv.resources[0], strings);
            assert_eq!(named, "Main Image Atlas");
            let fallback = format_vram_resource_display_name(&inv.resources[1], strings);
            assert!(fallback.contains("1024x1024"));

            let mut state = DevToolsState::new();
            state.locale = locale;
            state.apply_action(
                DevToolsAction::OpenVramInspector {
                    focus_category: Some(VramCategory::ImageAtlas),
                    focus_resource_id: None,
                },
                snapshot.viewport,
            );
            assert_eq!(state.active_panel, DevToolsPanel::Vram);
            assert_eq!(state.vram.category_filter, Some(VramCategory::ImageAtlas));

            let md = format_vram_summary_markdown(inv, &state.vram, strings);
            match locale {
                Locale::EnUs => {
                    assert!(md.contains("# VRAM Inventory Summary"));
                    assert!(md.contains("Image Atlas"));
                }
                Locale::ZhCn => {
                    assert!(!strings.vram_md_title.is_ascii());
                    assert!(md.contains(&format!("# {}", strings.vram_md_title)));
                    assert!(md.contains(vram_category_label(VramCategory::ImageAtlas, strings)));
                    assert!(!md.contains("# VRAM Inventory Summary"));
                    assert!(!md.contains("Tracked Total"));
                    assert!(!md.contains("| Image Atlas |"));
                }
                _ => {
                    assert!(md.contains(&format!("# {}", strings.vram_md_title)));
                    assert!(md.contains(vram_category_label(VramCategory::ImageAtlas, strings)));
                }
            }

            let json = format_vram_summary_json(inv, &state.vram, strings);
            assert!(json.contains("\"tracked_total_bytes\""));
            assert!(json.contains("\"ImageAtlas\""));
        }
    }

    #[test]
    fn search_filter_recomputes_category_group_bytes_and_dropdown_shows_real_total() {
        let mut snapshot = make_mock_snapshot(5);
        // 资源 0（Main Image Atlas）为 4 MiB，资源 1（ImageAtlas）为 4 MiB，资源 2..5 为其他分类
        let inv = snapshot.vram_inventory.as_mut().expect("vram inventory");
        inv.resources[0].allocation_bytes = 2 * 1024 * 1024;
        inv.resources[1].allocation_bytes = 6 * 1024 * 1024;
        inv.category_bytes[VramCategory::ImageAtlas.index()] = 8 * 1024 * 1024;
        let total_resources = inv.resources.len();
        assert_eq!(total_resources, 2);

        let mut state = DevToolsState::new();
        state.open = true;
        state.locale = Locale::EnUs;
        state.active_panel = DevToolsPanel::Vram;
        state.vram.search_edit.set_text("Main Image Atlas");

        let mut emitted_texts: Vec<String> = Vec::new();
        let _ = crate::emit::emit_devtools_panel_with_shaper(
            &snapshot,
            &state,
            |text, _rect, _fs, _w, _ax, _ay| {
                emitted_texts.push(text.to_string());
                Vec::new()
            },
        );

        // S2 #11：搜索过滤后，ImageAtlas 分组标题右侧必须显示过滤后子项字节（2.00 MiB），
        // 绝不能继续显示未过滤全量值（8.00 MiB）。
        assert!(
            emitted_texts.iter().any(|t| t == "2.00 MiB"),
            "filtered category group must display recomputed 2.00 MiB, got: {emitted_texts:?}"
        );
        assert!(
            !emitted_texts.iter().any(|t| t == "8.00 MiB"),
            "filtered category group must not display unfiltered 8.00 MiB, got: {emitted_texts:?}"
        );

        // S2 #12：分类下拉按钮在未选过滤时必须显示真实追踪资源总数 `All (5)`，绝不是硬编码 `All (12)`。
        assert!(
            emitted_texts.iter().any(|t| t == "All (2)"),
            "category filter button must show real tracked resource count All (2), got: {emitted_texts:?}"
        );
        assert!(
            !emitted_texts.iter().any(|t| t.contains("(12)")),
            "category filter button must never show hardcoded (12), got: {emitted_texts:?}"
        );

        // 中文模式下分类下拉菜单展开项同样显示真实资源总数而非 12。
        state.locale = Locale::ZhCn;
        state.vram.category_dropdown_open = true;
        let strings_zh = &DevToolsStrings::for_locale(Locale::ZhCn);
        let expected_zh = format!("{} ({total_resources})", strings_zh.vram_category_all);
        let mut zh_texts: Vec<String> = Vec::new();
        let _ = crate::emit::emit_devtools_panel_with_shaper(
            &snapshot,
            &state,
            |text, _rect, _fs, _w, _ax, _ay| {
                zh_texts.push(text.to_string());
                Vec::new()
            },
        );
        assert!(
            zh_texts.iter().any(|t| t == &expected_zh),
            "zh category filter must show `{expected_zh}`, got: {zh_texts:?}"
        );
        assert!(
            !zh_texts.iter().any(|t| t.contains("(12)")),
            "zh category filter must never show hardcoded (12), got: {zh_texts:?}"
        );
    }
    #[test]
    fn list_view_header_glyphs_are_emitted_outside_tree_clip_range_and_col0_has_10px_gap() {
        let mut snapshot = make_mock_snapshot(2);
        let inv = snapshot.vram_inventory.as_mut().expect("vram inventory");
        inv.resources[0].debug_label =
            Some("VeryLongResourceNameThatWouldCrowdSecondColumnWithoutMargin".to_string());

        let mut state = DevToolsState::new();
        state.open = true;
        state.active_panel = crate::DevToolsPanel::Vram;
        state.dock = crate::DevToolsDockSide::Undocked;
        state.locale = Locale::ZhCn;
        state.vram.view_mode = VramViewMode::List;

        let strings = &DevToolsStrings::for_locale(Locale::ZhCn);
        let mut shaped_calls: Vec<(String, Rect)> = Vec::new();
        let emitted = crate::emit::emit_devtools_panel_with_shaper(
            &snapshot,
            &state,
            |text, rect, _fs, _w, _ax, _ay| {
                shaped_calls.push((text.to_string(), rect));
                if text.is_empty() {
                    return Vec::new();
                }
                vec![unbound_text::GlyphQuad {
                    rect: Rect::new(
                        rect.origin.x,
                        rect.origin.y,
                        rect.size.x.max(1.0),
                        rect.size.y.max(1.0),
                    ),
                    uv: [0.0; 4],
                    layer: 0,
                    color: false,
                    msdf: false,
                    phase: 0,
                }]
            },
        );

        let header_bottom = emitted.tree_clip_rect.origin.y;
        assert!(
            header_bottom > emitted.layout.tree_rect.origin.y + 18.0,
            "list view tree_clip_rect ({:?}) must start below 22px header in tree_rect ({:?})",
            emitted.tree_clip_rect,
            emitted.layout.tree_rect
        );

        // QA-1：全部 4 个列表列标题均已塑形并发射在 tree_primitive_range 之前，绝不被 tree_clip_rect 裁掉。
        for expected_col in [
            strings.vram_col_name,
            strings.vram_col_category,
            strings.vram_col_format,
            strings.vram_col_bytes,
        ] {
            assert!(
                shaped_calls.iter().any(|(t, r)| t == expected_col
                    && r.origin.y >= emitted.layout.tree_rect.origin.y - 0.5
                    && r.max().y <= header_bottom + 0.5),
                "list header title `{expected_col}` must be shaped inside header band"
            );
        }

        let header_glyphs_unclipped = emitted.output.primitives
            [..emitted.tree_primitive_range.start]
            .iter()
            .filter(|p| {
                p.prim_type() == unbound_gpu::PrimType::Glyph
                    && p.local_pos[1] >= emitted.layout.tree_rect.origin.y - 0.5
                    && p.local_pos[1] < header_bottom - 0.5
            })
            .count();
        assert!(
            header_glyphs_unclipped >= 4,
            "all 4 list header title glyphs must sit before tree_primitive_range.start (got {header_glyphs_unclipped})"
        );
        let header_glyphs_inside_clip_range = emitted.output.primitives
            [emitted.tree_primitive_range.clone()]
        .iter()
        .filter(|p| {
            p.prim_type() == unbound_gpu::PrimType::Glyph
                && p.local_pos[1] >= emitted.layout.tree_rect.origin.y - 0.5
                && p.local_pos[1] < header_bottom - 0.5
        })
        .count();
        assert_eq!(
            header_glyphs_inside_clip_range, 0,
            "no list header glyph may be placed inside clipped tree_primitive_range"
        );

        // QA-2：第 1 列（名称）单元格文本右侧至少保留 10px 截断安全留白，防止紧贴第 2 列。
        let cols = compute_vram_list_columns(emitted.layout.tree_rect);
        let col0_right = cols[0].0 + cols[0].1;
        let name_cell_rect = shaped_calls
            .iter()
            .find(|(t, r)| t.starts_with("VeryLongResource") && r.origin.y >= header_bottom - 0.5)
            .map(|(_, r)| *r)
            .expect("expected shaped name cell rect in list body");
        assert!(
            col0_right - name_cell_rect.max().x >= 10.0 - 0.1,
            "column 0 name cell ({name_cell_rect:?}) must reserve >= 10px before col0 right {col0_right}"
        );
    }

    #[test]
    fn export_png_toast_reserves_at_least_10px_gap_before_close_button() {
        let snapshot = make_mock_snapshot(2);
        let first_id = snapshot
            .vram_inventory
            .as_ref()
            .expect("vram inventory")
            .resources[0]
            .id;

        let mut state = DevToolsState::new();
        state.open = true;
        state.active_panel = crate::DevToolsPanel::Vram;
        state.dock = crate::DevToolsDockSide::Undocked;
        state.vram.selection = Some(VramSelection::Resource(first_id));
        state.vram.export_state = crate::VramExportState::Completed {
            message: "Exported PNG to C:/Users/dev/AppData/Local/Temp/unbound_vram_export_very_long_filename_2026.png".to_string(),
            frames_remaining: 60,
        };

        let mut toast_text_rect: Option<Rect> = None;
        let emitted = crate::emit::emit_devtools_panel_with_shaper(
            &snapshot,
            &state,
            |text, rect, _fs, _w, _ax, _ay| {
                if text.starts_with("Exported PNG to") {
                    toast_text_rect = Some(rect);
                }
                Vec::new()
            },
        );

        let toast_bg = emitted
            .output
            .overlays
            .iter()
            .flat_map(|ov| ov.primitives.iter())
            .find(|p| {
                p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                    && (p.opacity() - 1.0).abs() < 0.01
                    && p.size[0] >= 80.0
                    && p.size[1] >= 24.0
            })
            .expect("expected native Toast background");
        let toast_right = toast_bg.local_pos[0] + toast_bg.size[0];
        let close_btn_left = toast_right - 32.0; // TOAST_CLOSE_SIZE(24) + 8px right inset
        let text_rect = toast_text_rect.expect("expected shaped toast text rect");
        assert!(
            close_btn_left - text_rect.max().x >= 10.0 - 0.1,
            "toast text rect ({text_rect:?}) must leave >= 10px before close button x={close_btn_left}"
        );
    }
}
