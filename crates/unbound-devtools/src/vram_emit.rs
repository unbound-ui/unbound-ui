//! DevTools `VRAM` 顶层面板发射器、响应式布局与显存摘要格式化。
//!
//! 严格遵守单向隔离约束：本模块仅依赖 `unbound-gpu` 只读盘点类型、`unbound-math`、
//! `unbound-icons` 与 `unbound-widgets` 内部工具，绝不依赖 `unbound-app` 或执行任何磁盘 I/O。

use std::cmp::Ordering;

use unbound_gpu::data::{
    BlendMode, ExternalTextureFilter, GpuPayload, GpuPrimitiveInstance, IMAGE_FLAG_LINEAR_SOURCE,
    PrimFlags, PrimType, SubElement,
};
use unbound_gpu::device::VramBudgetAvailability;
use unbound_gpu::{
    GpuVramInventorySnapshot, VramCategory, VramResourceKind, VramResourceSummary, VramSubItem,
    VramUnsampleableReason,
};
use unbound_icons::FluentIcon;
use unbound_input::{ClipRect, CursorKind, DEBUG_LAYER, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use super::emit::{
    DevToolsPanelLayout, DevToolsPanelOutput, SpanTextEmitter, emit_devtools_tooltip,
    emit_dock_dropdown_menu, emit_kv_row, emit_target_window_dropdown_menu, push_fluent_icon,
    push_rgba_rect, truncate_ascii_or_chars,
};
use super::i18n::DevToolsStrings;
use super::perf_emit::{emit_tlsf_block_map, format_bytes};
use super::{
    DEVTOOLS_MAX_SPLIT_RATIO, DEVTOOLS_MIN_SPLIT_RATIO, DevToolsDockSide, DevToolsSpanSection,
    DevToolsState, VramChannelFilter, VramExportFormat, VramExportState, VramInspectorState,
    VramSelection, VramSortBy, VramSortOrder, VramViewMode, devtools_splitter_handle_key,
    devtools_vram_category_clear_key, devtools_vram_category_dropdown_key,
    devtools_vram_category_option_key, devtools_vram_channel_dropdown_key,
    devtools_vram_channel_key, devtools_vram_checkerboard_key, devtools_vram_copy_summary_key,
    devtools_vram_delta_info_key, devtools_vram_export_png_key, devtools_vram_freeze_key,
    devtools_vram_list_scroll_key, devtools_vram_overlay_bounds_key,
    devtools_vram_preview_canvas_key, devtools_vram_preview_fit_key,
    devtools_vram_preview_one_to_one_key, devtools_vram_preview_resolve_key,
    devtools_vram_props_copy_key, devtools_vram_props_scroll_key, devtools_vram_refresh_key,
    devtools_vram_row_key, devtools_vram_row_toggle_key, devtools_vram_search_box_key,
    devtools_vram_search_clear_key, devtools_vram_sort_column_key, devtools_vram_sort_dropdown_key,
    devtools_vram_stacked_segment_key, devtools_vram_subitem_overlay_key,
    devtools_vram_view_mode_key,
};
use unbound_widgets::WidgetOutput;
use unbound_widgets::ergonomics::{AlignX, AlignY};
use unbound_widgets::primitive::{instance, outlined, surface};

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

const VRAM_TOOLBAR_HEIGHT: f32 = 28.0;
const VRAM_RESIZE_HANDLE_THICKNESS: f32 = 4.0;
const VRAM_SPLITTER_THICKNESS: f32 = 4.0;
const VRAM_RESPONSIVE_BREAKPOINT: f32 = 720.0;
const VRAM_OVERVIEW_WRAP_WIDTH: f32 = 540.0;
const VRAM_CONTROLS_WRAP_WIDTH: f32 = 620.0;
const VRAM_OVERVIEW_HEIGHT_WIDE: f32 = 56.0;
const VRAM_OVERVIEW_HEIGHT_NARROW: f32 = 72.0;
const VRAM_CONTROLS_HEIGHT_WIDE: f32 = 32.0;
const VRAM_CONTROLS_HEIGHT_NARROW: f32 = 64.0;
const VRAM_PREVIEW_CTRL_HEIGHT: f32 = 28.0;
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
const CHECKER_A_RGBA: [u8; 4] = [44, 46, 52, 255];
const CHECKER_B_RGBA: [u8; 4] = [60, 63, 70, 255];
const DROPDOWN_BG_RGBA: [u8; 4] = [32, 33, 36, 248];
const DROPDOWN_BORDER_RGBA: [u8; 4] = [72, 75, 82, 255];
const TOAST_BG_RGBA: [u8; 4] = [24, 28, 34, 235];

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
    let strings = DevToolsStrings::for_locale(state.locale);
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

/// 导出当前筛选/排序后的显存账本摘要为 Markdown 表格（保持稳定英文键名）。
#[must_use]
pub fn format_vram_summary_markdown(
    snapshot: &GpuVramInventorySnapshot,
    state: &VramInspectorState,
    strings: &DevToolsStrings,
) -> String {
    let mut out = String::new();
    let total = snapshot.budget.tracked_total_bytes;
    out.push_str("# VRAM Inventory Summary\n\n");
    out.push_str(&format!(
        "- Tracked Total: {} ({} bytes)\n",
        format_bytes(total),
        total
    ));
    out.push_str(&format!(
        "- Pipeline Internal: {} ({} bytes)\n",
        format_bytes(snapshot.pipeline_internal_bytes),
        snapshot.pipeline_internal_bytes
    ));
    if let (Some(usage), Some(budget)) = (
        snapshot.budget.driver_usage_bytes,
        snapshot.budget.driver_budget_bytes,
    ) {
        out.push_str(&format!(
            "- Driver Usage / Budget: {} / {}\n",
            format_bytes(usage),
            format_bytes(budget)
        ));
    }
    if let Some(delta) = snapshot.budget.uncategorized_delta_bytes
        && delta > 0
    {
        out.push_str(&format!("- Uncategorized Delta: {}\n", format_bytes(delta)));
    }

    out.push_str("\n## Categories\n\n");
    out.push_str("| Category | Bytes | Share |\n");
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
            vram_category_stable_key(cat),
            format_bytes(bytes),
            pct
        ));
    }

    let indices = filtered_sorted_resource_indices(snapshot, state, strings);
    out.push_str("\n## Resources\n\n");
    out.push_str("| Name | Category | Format | Size | Bytes | Previewable |\n");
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
            vram_category_stable_key(res.category),
            res.format,
            size_str,
            format_bytes(res.allocation_bytes),
            if res.previewable { "yes" } else { "no" }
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
        Some(VramSelection::Resource(res_id)) => {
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

const fn vram_category_stable_key(cat: VramCategory) -> &'static str {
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
            let handle_w = VRAM_RESIZE_HANDLE_THICKNESS.min(panel_rect.size.x);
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
            let handle_w = VRAM_RESIZE_HANDLE_THICKNESS.min(panel_rect.size.x);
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
            let handle_h = VRAM_RESIZE_HANDLE_THICKNESS.min(panel_rect.size.y);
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

    let toolbar_h = VRAM_TOOLBAR_HEIGHT.min(inner_h);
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
        0.48
    };

    let (tree_rect, splitter_rect, detail_rect) = if inner_w >= VRAM_RESPONSIVE_BREAKPOINT {
        let split_w = VRAM_SPLITTER_THICKNESS.min(inner_w);
        let avail_w = (inner_w - split_w).max(0.0);
        let left_w = (avail_w * split_ratio).round().clamp(0.0, avail_w);
        let right_w = (avail_w - left_w).max(0.0);
        (
            Rect::new(inner_x, cur_y, left_w, rem_h),
            Rect::new(inner_x + left_w, cur_y, split_w, rem_h),
            Rect::new(inner_x + left_w + split_w, cur_y, right_w, rem_h),
        )
    } else {
        let split_h = VRAM_SPLITTER_THICKNESS.min(rem_h);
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
enum VramVisibleRow {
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

fn resource_matches_query(
    res: &VramResourceSummary,
    query_lower: &str,
    sub_items: Option<&[VramSubItem]>,
    strings: &DevToolsStrings,
) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    if let Some(lbl) = res.debug_label.as_deref()
        && lbl.to_ascii_lowercase().contains(query_lower)
    {
        return true;
    }
    let display = format_vram_resource_display_name(res, strings);
    if display.to_ascii_lowercase().contains(query_lower) {
        return true;
    }
    if res.format.to_ascii_lowercase().contains(query_lower) {
        return true;
    }
    let id_str = format!("#{}", res.id);
    if id_str.contains(query_lower) {
        return true;
    }
    if let Some(items) = sub_items {
        for item in items {
            if item.label.to_ascii_lowercase().contains(query_lower)
                || item.meta.to_ascii_lowercase().contains(query_lower)
            {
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
            na.to_ascii_lowercase().cmp(&nb.to_ascii_lowercase())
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
    let query_lower = state.search_query.trim().to_ascii_lowercase();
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
            resource_matches_query(res, &query_lower, None, strings)
        })
        .map(|(i, _)| i)
        .collect();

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
    let query_lower = state.vram.search_query.trim().to_ascii_lowercase();
    let search_active = !query_lower.is_empty();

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
                resource_matches_query(res, &query_lower, subs, strings)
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
                    r,
                    &query_lower,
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

        let total_bytes = snapshot.bytes_for(cat);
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
                        .filter(|(_, item)| {
                            item.label.to_ascii_lowercase().contains(&query_lower)
                                || item.meta.to_ascii_lowercase().contains(&query_lower)
                        })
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

struct VramRowsContext<'a> {
    snapshot: &'a GpuVramInventorySnapshot,
    sub_items_map: &'a rustc_hash::FxHashMap<u64, std::sync::Arc<[VramSubItem]>>,
}

fn build_visible_rows_with_subs(
    ctx: &VramRowsContext<'_>,
    state: &DevToolsState,
    strings: &DevToolsStrings,
) -> Vec<VramVisibleRow> {
    let query_lower = state.vram.search_query.trim().to_ascii_lowercase();
    let search_active = !query_lower.is_empty();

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
                resource_matches_query(res, &query_lower, subs, strings)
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
                resource_matches_query(r, &query_lower, subs, strings)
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

        let total_bytes = ctx.snapshot.bytes_for(cat);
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
                        .filter(|(_, item)| {
                            item.label.to_ascii_lowercase().contains(&query_lower)
                                || item.meta.to_ascii_lowercase().contains(&query_lower)
                        })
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
    dock_btn_rect: Rect,
    target_btn_rect: Rect,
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
    let strings = DevToolsStrings::for_locale(state.locale);
    let mut local_tooltips: Vec<(u64, Rect, &'static str)> = toolbar_tooltips.to_vec();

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

    let (cat_btn_rect, sort_btn_rect) = emit_vram_controls_bar(
        controls_rect,
        state,
        strings,
        z_chrome,
        z_chrome_text,
        &mut out,
        &mut emitter,
        &mut local_tooltips,
    );

    // 2. 左侧/上方：Tree / List 虚拟滚动区。
    if layout.tree_rect.size.x > 0.0 && layout.tree_rect.size.y > 0.0 {
        out.primitives.push(surface(
            layout.tree_rect,
            0.0,
            Token::SURFACE_SUNKEN,
            z_bg + 2,
        ));
    }

    let tree_start = out.primitives.len();
    let (tree_content_height, list_viewport) = if let Some(inv) = snapshot.vram_inventory.as_ref() {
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
        (0.0, layout.tree_rect)
    };
    let tree_end = out.primitives.len();

    // 显式声明 ScrollPersistence::Ephemeral（ADR-0062）并发射原生叠加滚动条。
    out.scroll_areas.push(state.vram_list_scrollable_area(
        devtools_vram_list_scroll_key(),
        list_viewport,
        tree_content_height,
    ));
    super::emit::emit_devtools_vertical_scrollbar(
        &mut out,
        devtools_vram_list_scroll_key(),
        list_viewport,
        tree_content_height,
        state.vram.list_scroll.offset().y,
        state.hovered_key,
        z_content_text + 6,
    );

    // 3. 分隔条。
    if layout.splitter_rect.size.x > 0.0 && layout.splitter_rect.size.y > 0.0 {
        out.primitives
            .push(surface(layout.splitter_rect, 0.0, Token::DIVIDER, z_handle));
        let cursor = if layout.panel_rect.size.x >= VRAM_RESPONSIVE_BREAKPOINT {
            CursorKind::ResizeEastWest
        } else {
            CursorKind::ResizeNorthSouth
        };
        out.sub_hits.push(
            HitRegion::new(
                devtools_splitter_handle_key(),
                DEBUG_LAYER,
                u32::from(z_handle),
                layout.splitter_rect,
            )
            .with_cursor(cursor),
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
    super::emit::emit_devtools_vertical_scrollbar(
        &mut out,
        devtools_vram_props_scroll_key(),
        props_viewport,
        props_content_height,
        state.vram.props_scroll.offset().y,
        state.hovered_key,
        z_content_text + 6,
    );

    // 5. 顶栏与 VRAM 下拉菜单。
    if state.dock_menu_open {
        let anchor = Vec2::new(dock_btn_rect.origin.x, dock_btn_rect.max().y + 2.0);
        emit_dock_dropdown_menu(
            state,
            anchor,
            snapshot.viewport,
            z_handle + 14,
            &mut out,
            &mut emitter,
        );
    } else if state.target_menu_open && !state.target_windows.is_empty() {
        let anchor = Vec2::new(target_btn_rect.origin.x, target_btn_rect.max().y + 2.0);
        emit_target_window_dropdown_menu(
            state,
            anchor,
            snapshot.viewport,
            z_handle + 14,
            &mut out,
            &mut emitter,
        );
    } else if state.vram.category_dropdown_open {
        let anchor = Vec2::new(cat_btn_rect.origin.x, cat_btn_rect.max().y + 2.0);
        emit_vram_category_dropdown(
            anchor,
            snapshot.viewport,
            state.vram.category_filter,
            state.hovered_key,
            strings,
            z_handle + 14,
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
            z_handle + 14,
            &mut out,
            &mut emitter,
        );
    } else if state.vram.channel_dropdown_open {
        let anchor = Vec2::new(ch_btn_rect.origin.x, ch_btn_rect.max().y + 2.0);
        emit_vram_channel_dropdown(
            anchor,
            snapshot.viewport,
            state.vram.channel,
            state.hovered_key,
            z_handle + 14,
            &mut out,
            &mut emitter,
        );
    }

    // 6. 轻量 Toast（导出反馈或复制反馈）。
    emit_vram_toast(
        layout.panel_rect,
        state,
        z_handle + 28,
        &mut out,
        &mut emitter,
    );

    // 7. 悬停 Tooltip（含堆叠条悬停分段 Tooltip）。
    if !state.dock_menu_open
        && !state.target_menu_open
        && !state.vram.category_dropdown_open
        && !state.vram.sort_dropdown_open
        && !state.vram.channel_dropdown_open
        && !state.context_menu.open
        && let Some(hovered_key) = state.hovered_key
        && let Some(&(_, anchor_rect, label)) =
            local_tooltips.iter().find(|(k, _, _)| *k == hovered_key)
    {
        emit_devtools_tooltip(
            anchor_rect,
            label,
            layout.panel_rect,
            z_handle + 30,
            &mut out,
            &mut emitter,
        );
    }

    let _ = build_visible_rows;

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
        context_menu_rect: Rect::ZERO,
        context_menu_item_rects: Vec::new(),
        vram_preview_binding: preview_binding,
        vram_preview_primitive_index: preview_prim_idx,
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
        let sw_w =
            (emitter.measure_width(strings.vram_sw_rasterizer_badge, 9.5, 600) + 12.0).min(110.0);
        if cur_x + sw_w <= rect.max().x - pad_x {
            let sw_rect = Rect::new(cur_x, top_y + 1.0, sw_w, 16.0);
            push_rgba_rect(
                &mut out.primitives,
                sw_rect,
                [245, 158, 11, 45],
                4.0,
                z_chrome + 1,
            );
            emitter.push_plain(
                out,
                strings.vram_sw_rasterizer_badge,
                sw_rect,
                9.5,
                600,
                AlignX::Center,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z_text,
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

    let mut x = rect.origin.x + 8.0;
    // Tree / List 切换按钮组。
    for mode in VramViewMode::ALL {
        let label = match mode {
            VramViewMode::Tree => strings.vram_view_tree,
            VramViewMode::List => strings.vram_view_list,
        };
        let active = state.vram.view_mode == mode;
        let key = devtools_vram_view_mode_key(mode);
        let hovered = state.hovered_key == Some(key);
        let bw = (emitter.measure_width(label, 10.5, 500) + 16.0).clamp(44.0, 68.0);
        let b_rect = Rect::new(x, row1_y, bw, btn_h);
        let bg = if active {
            Token::PRIMARY_SOFT
        } else if hovered {
            Token::CONTROL_HOVER
        } else {
            Token::SURFACE_RAISED
        };
        out.primitives.push(outlined(
            b_rect,
            4.0,
            bg,
            if active {
                Token::PRIMARY
            } else {
                Token::DIVIDER
            },
            1.0,
            0.0,
            z_chrome + 1,
        ));
        emitter.push_plain(
            out,
            label,
            b_rect,
            10.5,
            if active { 600 } else { 500 },
            AlignX::Center,
            AlignY::Middle,
            if active {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(key, DEBUG_LAYER, u32::from(z_chrome + 2), b_rect)
                .with_cursor(CursorKind::Pointer),
        );
        x += bw + 4.0;
    }

    // 搜索框。
    let right_reserve = if wrapped { 12.0 } else { 310.0 };
    let search_w = ((rect.max().x - right_reserve) - x).clamp(72.0, 200.0);
    let search_rect = Rect::new(x, row1_y, search_w, btn_h);
    let search_key = devtools_vram_search_box_key();
    out.primitives.push(outlined(
        search_rect,
        4.0,
        Token::SURFACE_SUNKEN,
        if state.vram.search_focused {
            Token::PRIMARY
        } else {
            Token::DIVIDER
        },
        1.0,
        0.0,
        z_chrome + 1,
    ));
    let search_icon_rect = Rect::new(search_rect.origin.x + 4.0, row1_y + 3.0, 16.0, 16.0);
    push_fluent_icon(
        out,
        FluentIcon::Search,
        search_icon_rect,
        12.0,
        Token::TEXT_SECONDARY,
        z_text,
    );
    let search_text = if state.vram.search_query.is_empty() {
        strings.vram_search_placeholder
    } else {
        state.vram.search_query.as_str()
    };
    let text_color = if state.vram.search_query.is_empty() {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    emitter.push_plain(
        out,
        search_text,
        Rect::new(
            search_rect.origin.x + 22.0,
            row1_y,
            (search_w - 40.0).max(0.0),
            btn_h,
        ),
        10.5,
        400,
        AlignX::Left,
        AlignY::Middle,
        text_color,
        z_text,
    );
    out.sub_hits.push(
        HitRegion::new(
            search_key,
            DEBUG_LAYER,
            u32::from(z_chrome + 2),
            search_rect,
        )
        .with_cursor(CursorKind::Text),
    );
    if !state.vram.search_query.is_empty() {
        let clr_rect = Rect::new(search_rect.max().x - 20.0, row1_y + 2.0, 18.0, 18.0);
        push_fluent_icon(
            out,
            FluentIcon::Close,
            clr_rect,
            10.0,
            Token::TEXT_SECONDARY,
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_vram_search_clear_key(),
                DEBUG_LAYER,
                u32::from(z_chrome + 3),
                clr_rect,
            )
            .with_cursor(CursorKind::Pointer),
        );
    }

    let mut x2 = if wrapped {
        rect.origin.x + 8.0
    } else {
        search_rect.max().x + 6.0
    };

    // 分类下拉按钮。
    let cat_label = state
        .vram
        .category_filter
        .map_or(strings.vram_category_all, |c| {
            vram_category_label(c, strings)
        });
    let cat_w = (emitter.measure_width(cat_label, 10.0, 500) + 24.0).clamp(70.0, 128.0);
    let cat_btn_rect = Rect::new(x2, row2_y, cat_w, btn_h);
    let cat_key = devtools_vram_category_dropdown_key();
    out.primitives.push(outlined(
        cat_btn_rect,
        4.0,
        if state.vram.category_filter.is_some() {
            Token::PRIMARY_SOFT
        } else {
            Token::SURFACE_RAISED
        },
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome + 1,
    ));
    emitter.push_plain(
        out,
        &truncate_ascii_or_chars(cat_label, 14),
        Rect::new(x2 + 6.0, row2_y, (cat_w - 22.0).max(0.0), btn_h),
        10.0,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
    );
    push_fluent_icon(
        out,
        FluentIcon::ChevronDown,
        Rect::new(cat_btn_rect.max().x - 16.0, row2_y + 3.0, 14.0, 16.0),
        10.0,
        Token::TEXT_SECONDARY,
        z_text,
    );
    out.sub_hits.push(
        HitRegion::new(cat_key, DEBUG_LAYER, u32::from(z_chrome + 2), cat_btn_rect)
            .with_cursor(CursorKind::Pointer),
    );
    x2 += cat_w + 4.0;

    if state.vram.category_filter.is_some() {
        let clr_rect = Rect::new(x2, row2_y + 2.0, 18.0, 18.0);
        push_fluent_icon(
            out,
            FluentIcon::Close,
            clr_rect,
            10.0,
            Token::TEXT_SECONDARY,
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_vram_category_clear_key(),
                DEBUG_LAYER,
                u32::from(z_chrome + 2),
                clr_rect,
            )
            .with_cursor(CursorKind::Pointer),
        );
        x2 += 20.0;
    }

    // 排序下拉按钮。
    let sort_field = match state.vram.sort_by {
        VramSortBy::Bytes => strings.vram_sort_bytes,
        VramSortBy::Name => strings.vram_sort_name,
        VramSortBy::Format => strings.vram_sort_format,
        VramSortBy::Category => strings.vram_sort_category,
    };
    let sort_label = format!("{}{sort_field}", strings.vram_sort_prefix);
    let sort_w = (emitter.measure_width(&sort_label, 10.0, 500) + 22.0).clamp(64.0, 118.0);
    let sort_btn_rect = Rect::new(x2, row2_y, sort_w, btn_h);
    let sort_key = devtools_vram_sort_dropdown_key();
    out.primitives.push(outlined(
        sort_btn_rect,
        4.0,
        Token::SURFACE_RAISED,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome + 1,
    ));
    emitter.push_plain(
        out,
        &truncate_ascii_or_chars(&sort_label, 14),
        Rect::new(x2 + 6.0, row2_y, (sort_w - 20.0).max(0.0), btn_h),
        10.0,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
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
        z_text,
    );
    out.sub_hits.push(
        HitRegion::new(
            sort_key,
            DEBUG_LAYER,
            u32::from(z_chrome + 2),
            sort_btn_rect,
        )
        .with_cursor(CursorKind::Pointer),
    );
    x2 += sort_w + 6.0;

    // 刷新 + Live/Frozen + Copy MD / JSON。
    let refresh_rect = Rect::new(x2, row2_y, 24.0, btn_h);
    let refresh_key = devtools_vram_refresh_key();
    out.primitives.push(outlined(
        refresh_rect,
        4.0,
        if state.hovered_key == Some(refresh_key) {
            Token::CONTROL_HOVER
        } else {
            Token::SURFACE_RAISED
        },
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome + 1,
    ));
    push_fluent_icon(
        out,
        FluentIcon::Refresh,
        refresh_rect,
        12.0,
        Token::TEXT_PRIMARY,
        z_text,
    );
    out.sub_hits.push(
        HitRegion::new(
            refresh_key,
            DEBUG_LAYER,
            u32::from(z_chrome + 2),
            refresh_rect,
        )
        .with_cursor(CursorKind::Pointer),
    );
    tooltips.push((refresh_key, refresh_rect, strings.vram_refresh_tooltip));
    x2 += 28.0;

    let freeze_label = if state.vram.frozen {
        strings.vram_frozen
    } else {
        strings.vram_live
    };
    let freeze_w = (emitter.measure_width(freeze_label, 10.0, 500) + 22.0).clamp(54.0, 82.0);
    let freeze_rect = Rect::new(x2, row2_y, freeze_w, btn_h);
    let freeze_key = devtools_vram_freeze_key();
    out.primitives.push(outlined(
        freeze_rect,
        4.0,
        if state.vram.frozen {
            Token::PRIMARY_SOFT
        } else {
            Token::SURFACE_RAISED
        },
        if state.vram.frozen {
            Token::PRIMARY
        } else {
            Token::DIVIDER
        },
        1.0,
        0.0,
        z_chrome + 1,
    ));
    push_fluent_icon(
        out,
        if state.vram.frozen {
            FluentIcon::Play
        } else {
            FluentIcon::Pause
        },
        Rect::new(x2 + 4.0, row2_y + 3.0, 14.0, 16.0),
        10.0,
        Token::TEXT_PRIMARY,
        z_text,
    );
    emitter.push_plain(
        out,
        freeze_label,
        Rect::new(x2 + 18.0, row2_y, (freeze_w - 20.0).max(0.0), btn_h),
        10.0,
        600,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
    );
    out.sub_hits.push(
        HitRegion::new(
            freeze_key,
            DEBUG_LAYER,
            u32::from(z_chrome + 2),
            freeze_rect,
        )
        .with_cursor(CursorKind::Pointer),
    );
    tooltips.push((freeze_key, freeze_rect, strings.vram_freeze_tooltip));
    x2 += freeze_w + 4.0;

    for (fmt, label) in [
        (VramExportFormat::Markdown, strings.vram_copy_md),
        (VramExportFormat::Json, strings.vram_copy_json),
    ] {
        let bw = (emitter.measure_width(label, 10.0, 500) + 12.0).clamp(48.0, 76.0);
        if x2 + bw <= rect.max().x - 4.0 {
            let b_rect = Rect::new(x2, row2_y, bw, btn_h);
            let key = devtools_vram_copy_summary_key(fmt);
            out.primitives.push(outlined(
                b_rect,
                4.0,
                if state.hovered_key == Some(key) {
                    Token::CONTROL_HOVER
                } else {
                    Token::SURFACE_RAISED
                },
                Token::DIVIDER,
                1.0,
                0.0,
                z_chrome + 1,
            ));
            emitter.push_plain(
                out,
                label,
                b_rect,
                9.5,
                500,
                AlignX::Center,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(key, DEBUG_LAYER, u32::from(z_chrome + 2), b_rect)
                    .with_cursor(CursorKind::Pointer),
            );
            x2 += bw + 4.0;
        }
    }

    (cat_btn_rect, sort_btn_rect)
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
) -> (f32, Rect) {
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 {
        return (0.0, rect);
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

    if rows.is_empty() {
        let msg = if state.vram.search_query.trim().is_empty() {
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
        return (0.0, list_viewport);
    }

    let content_height = (rows.len() as f32) * VRAM_ROW_HEIGHT;
    let scroll_y = state.vram.list_scroll.offset().y.max(0.0);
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
                let selected = state.vram.selection == Some(VramSelection::Category(category));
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
                let selected = state.vram.selection == Some(VramSelection::Resource(res.id));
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
                    let icon = if res.previewable {
                        FluentIcon::Image
                    } else if res.category == VramCategory::VideoSurface {
                        FluentIcon::Video
                    } else {
                        FluentIcon::Cpu
                    };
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
                let selected = state.vram.selection
                    == Some(VramSelection::SubItem {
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
                shown,
                total,
                depth,
                ..
            } => {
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
                out.primitives.push(outlined(
                    btn_rect,
                    3.0,
                    Token::PRIMARY_SOFT,
                    Token::PRIMARY,
                    1.0,
                    0.0,
                    z_content + 1,
                ));
                emitter.push_plain(
                    out,
                    strings.vram_show_all,
                    btn_rect,
                    9.5,
                    600,
                    AlignX::Center,
                    AlignY::Middle,
                    Token::TEXT_PRIMARY,
                    z_text,
                );
                out.sub_hits.push(
                    HitRegion::new(
                        devtools_vram_row_toggle_key(vis_idx),
                        DEBUG_LAYER,
                        u32::from(z_content + 2),
                        btn_rect,
                    )
                    .with_cursor(CursorKind::Pointer),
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

    (content_height, list_viewport)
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
    let w = rect.size.x;
    let cols: [(&str, f32, Option<VramSortBy>); 6] = [
        (strings.vram_col_name, 0.30, Some(VramSortBy::Name)),
        (strings.vram_col_category, 0.20, Some(VramSortBy::Category)),
        (strings.vram_col_format, 0.20, Some(VramSortBy::Format)),
        (strings.vram_col_bytes, 0.14, Some(VramSortBy::Bytes)),
        (strings.vram_col_percent, 0.08, None),
        (strings.vram_col_preview, 0.08, None),
    ];
    let mut cx = rect.origin.x;
    for (title, frac, sort_by) in cols {
        let cw = (w * frac).max(0.0);
        let c_rect = Rect::new(cx, rect.origin.y, cw, rect.size.y);
        let active = sort_by == Some(state.vram.sort_by);
        emitter.push_plain(
            out,
            title,
            Rect::new(cx + 4.0, rect.origin.y, (cw - 8.0).max(0.0), rect.size.y),
            9.5,
            if active { 700 } else { 600 },
            AlignX::Left,
            AlignY::Middle,
            if active {
                Token::PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            z_text,
        );
        if let Some(sb) = sort_by {
            out.sub_hits.push(
                HitRegion::new(
                    devtools_vram_sort_column_key(sb),
                    DEBUG_LAYER,
                    u32::from(z_bg + 1),
                    c_rect,
                )
                .with_cursor(CursorKind::Pointer),
            );
        }
        cx += cw;
    }
}

fn emit_vram_list_cells(
    rect: Rect,
    res: &VramResourceSummary,
    total_bytes: u64,
    strings: &DevToolsStrings,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let w = rect.size.x;
    let fracs = [0.30, 0.20, 0.20, 0.14, 0.08, 0.08];
    let name = format_vram_resource_display_name(res, strings);
    let cat = vram_category_label(res.category, strings);
    let fmt_size = if res.width > 0 && res.height > 0 {
        format!("{} {}x{}", res.format, res.width, res.height)
    } else {
        res.format.clone()
    };
    let bytes_s = format_bytes(res.allocation_bytes);
    let pct_s = format!(
        "{:.1}%",
        (res.allocation_bytes as f64 / total_bytes as f64) * 100.0
    );
    let prev_s = if res.previewable { "OK" } else { "-" };

    let vals = [
        name.as_str(),
        cat,
        fmt_size.as_str(),
        bytes_s.as_str(),
        pct_s.as_str(),
        prev_s,
    ];
    let mut cx = rect.origin.x;
    for (idx, (val, frac)) in vals.iter().zip(fracs.iter()).enumerate() {
        let cw = (w * frac).max(0.0);
        emitter.push_plain(
            out,
            val,
            Rect::new(cx + 4.0, rect.origin.y, (cw - 8.0).max(0.0), rect.size.y),
            9.5,
            if idx == 0 { 500 } else { 400 },
            AlignX::Left,
            AlignY::Middle,
            if idx == 0 {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            z_text,
        );
        cx += cw;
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
    Option<VramPreviewBinding>,
    Option<usize>,
) {
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 {
        return (
            Rect::ZERO,
            0.0,
            out.primitives.len(),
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
    let (ch_btn_rect, binding, preview_prim_idx) = if let Some(res) = selected_res {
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
            (Rect::ZERO, None, None)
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
        (Rect::ZERO, None, None)
    };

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

    (
        props_viewport,
        props_content_h,
        props_start,
        ch_btn_rect,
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
        VramSelection::Resource(id) => inv.resources.iter().find(|r| r.id == id),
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
    z_text: u16,
    z_chrome: u16,
    z_chrome_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltips: &mut Vec<(u64, Rect, &'static str)>,
) -> (Rect, Option<VramPreviewBinding>, Option<usize>) {
    let ctrl_h = VRAM_PREVIEW_CTRL_HEIGHT.min(area.size.y);
    let ctrl_rect = Rect::new(area.origin.x, area.origin.y, area.size.x, ctrl_h);
    let canvas_rect = Rect::new(
        area.origin.x,
        area.origin.y + ctrl_h,
        area.size.x,
        (area.size.y - ctrl_h).max(0.0),
    );

    // 计算当前缩放系数（Fit 模式自动适配画布）。
    let tex_w = (res.width.max(1)) as f32;
    let tex_h = (res.height.max(1)) as f32;
    let fit_zoom = if canvas_rect.size.x > 8.0 && canvas_rect.size.y > 8.0 {
        let zx = (canvas_rect.size.x - 16.0) / tex_w;
        let zy = (canvas_rect.size.y - 16.0) / tex_h;
        zx.min(zy).clamp(0.1, 32.0)
    } else {
        1.0
    };
    let effective_zoom = if state.vram.fit_mode {
        fit_zoom
    } else {
        state.vram.zoom.clamp(0.1, 32.0)
    };
    let use_nearest = effective_zoom >= 2.0;

    let ch_btn_rect = emit_vram_preview_controls(
        ctrl_rect,
        res,
        effective_zoom,
        use_nearest,
        state,
        strings,
        z_chrome,
        z_chrome_text,
        out,
        emitter,
        tooltips,
    );

    if canvas_rect.size.x <= 4.0 || canvas_rect.size.y <= 4.0 {
        return (ch_btn_rect, None, None);
    }

    out.primitives.push(outlined(
        canvas_rect,
        0.0,
        Token::SURFACE_SUNKEN,
        Token::DIVIDER,
        1.0,
        0.0,
        z_content,
    ));
    out.sub_hits.push(
        HitRegion::new(
            devtools_vram_preview_canvas_key(),
            DEBUG_LAYER,
            u32::from(z_content + 1),
            canvas_rect,
        )
        .with_cursor(CursorKind::Move),
    );

    let draw_w = tex_w * effective_zoom;
    let draw_h = tex_h * effective_zoom;
    let cx = canvas_rect.origin.x + canvas_rect.size.x * 0.5 + state.vram.pan.x;
    let cy = canvas_rect.origin.y + canvas_rect.size.y * 0.5 + state.vram.pan.y;
    let full_tex_rect = Rect::new(cx - draw_w * 0.5, cy - draw_h * 0.5, draw_w, draw_h);

    // 裁剪至画布视口。
    let clip_x0 = full_tex_rect.origin.x.max(canvas_rect.origin.x);
    let clip_y0 = full_tex_rect.origin.y.max(canvas_rect.origin.y);
    let clip_x1 = full_tex_rect.max().x.min(canvas_rect.max().x);
    let clip_y1 = full_tex_rect.max().y.min(canvas_rect.max().y);
    let vis_w = (clip_x1 - clip_x0).max(0.0);
    let vis_h = (clip_y1 - clip_y0).max(0.0);
    if vis_w <= 1.0 || vis_h <= 1.0 {
        return (ch_btn_rect, None, None);
    }
    let vis_rect = Rect::new(clip_x0, clip_y0, vis_w, vis_h);

    let uv_min = [
        ((clip_x0 - full_tex_rect.origin.x) / draw_w).clamp(0.0, 1.0),
        ((clip_y0 - full_tex_rect.origin.y) / draw_h).clamp(0.0, 1.0),
    ];
    let uv_max = [
        ((clip_x1 - full_tex_rect.origin.x) / draw_w).clamp(0.0, 1.0),
        ((clip_y1 - full_tex_rect.origin.y) / draw_h).clamp(0.0, 1.0),
    ];

    if state.vram.checkerboard {
        let cb_payload_idx = out.payloads.len() as u32;
        out.payloads.push(GpuPayload::checkerboard(
            [vis_rect.origin.x, vis_rect.origin.y],
            8.0,
            CHECKER_A_RGBA,
            CHECKER_B_RGBA,
        ));
        let mut cb_prim = instance(
            vis_rect,
            [0.0; 4],
            Token::NONE,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            z_content + 2,
        );
        cb_prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::CHECKERBOARD).bits(),
        );
        cb_prim.extra_payload_idx = cb_payload_idx;
        out.primitives.push(cb_prim);
    }

    let (channel_mask, enable_alpha) = state.vram.channel.to_shader_params();
    let filter = if use_nearest {
        ExternalTextureFilter::Nearest
    } else {
        ExternalTextureFilter::Bilinear
    };
    let linear_source = res.format.contains("UNORM") && !res.format.contains("SRGB");
    let mut img_payload =
        GpuPayload::image_sampled(uv_min, uv_max, channel_mask, enable_alpha, filter, false);
    if linear_source {
        img_payload.flags |= IMAGE_FLAG_LINEAR_SOURCE;
    }
    let img_payload_idx = out.payloads.len() as u32;
    out.payloads.push(img_payload);

    let mut img_prim = instance(
        vis_rect,
        [0.0; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Image,
        SubElement::Content,
        z_content + 3,
    );
    img_prim.border_token_or_tex = res.bindless_slot.or(res.layer_index).unwrap_or(0);
    img_prim.extra_payload_idx = img_payload_idx;
    let preview_prim_idx = out.primitives.len();
    out.primitives.push(img_prim);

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
            let badge_rect = Rect::new(
                canvas_rect.max().x - 86.0,
                canvas_rect.origin.y + 6.0,
                80.0,
                18.0,
            );
            push_rgba_rect(
                &mut out.primitives,
                badge_rect,
                TOAST_BG_RGBA,
                4.0,
                z_content + 6,
            );
            emitter.push_plain(
                out,
                strings.vram_preview_bounds_capped,
                badge_rect,
                9.0,
                600,
                AlignX::Center,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z_text + 6,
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
    (ch_btn_rect, Some(binding), Some(preview_prim_idx))
}

#[expect(clippy::too_many_arguments)]
fn emit_vram_preview_controls(
    rect: Rect,
    res: &VramResourceSummary,
    zoom: f32,
    use_nearest: bool,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltips: &mut Vec<(u64, Rect, &'static str)>,
) -> Rect {
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 {
        return Rect::ZERO;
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

    let y = rect.origin.y + 3.0;
    let h = 22.0;
    let mut x = rect.origin.x + 6.0;

    // Fit 与 1:1 按钮。
    for (key, label, active) in [
        (
            devtools_vram_preview_fit_key(),
            strings.vram_preview_fit,
            state.vram.fit_mode,
        ),
        (
            devtools_vram_preview_one_to_one_key(),
            strings.vram_preview_one_to_one,
            !state.vram.fit_mode && (zoom - 1.0).abs() < 0.01,
        ),
    ] {
        let bw = (emitter.measure_width(label, 10.0, 500) + 12.0).clamp(32.0, 56.0);
        let br = Rect::new(x, y, bw, h);
        out.primitives.push(outlined(
            br,
            3.0,
            if active {
                Token::PRIMARY_SOFT
            } else {
                Token::SURFACE_RAISED
            },
            if active {
                Token::PRIMARY
            } else {
                Token::DIVIDER
            },
            1.0,
            0.0,
            z_chrome + 1,
        ));
        emitter.push_plain(
            out,
            label,
            br,
            9.5,
            600,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(key, DEBUG_LAYER, u32::from(z_chrome + 2), br)
                .with_cursor(CursorKind::Pointer),
        );
        x += bw + 4.0;
    }

    let zoom_txt = if use_nearest {
        format!("{:.0}% NN", zoom * 100.0)
    } else {
        format!("{:.0}%", zoom * 100.0)
    };
    let zw = 62.0;
    emitter.push_plain(
        out,
        &zoom_txt,
        Rect::new(x, y, zw, h),
        9.5,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_SECONDARY,
        z_text,
    );
    x += zw + 4.0;

    // 7 态通道切换（宽屏展开 / < 420px 折叠为下拉）。
    let is_r8 = res.format.starts_with("R8");
    let mut ch_btn_rect = Rect::ZERO;
    if rect.size.x >= 420.0 {
        for ch in VramChannelFilter::ALL {
            let disabled = is_r8
                && matches!(
                    ch,
                    VramChannelFilter::Green | VramChannelFilter::Blue | VramChannelFilter::Alpha
                );
            let active = state.vram.channel == ch;
            let label = ch.label();
            let bw = (emitter.measure_width(label, 10.0, 600) + 10.0).clamp(22.0, 44.0);
            if x + bw > rect.max().x - 130.0 {
                break;
            }
            let br = Rect::new(x, y, bw, h);
            out.primitives.push(outlined(
                br,
                3.0,
                if active {
                    Token::PRIMARY_SOFT
                } else {
                    Token::SURFACE_RAISED
                },
                if active {
                    Token::PRIMARY
                } else {
                    Token::DIVIDER
                },
                1.0,
                0.0,
                z_chrome + 1,
            ));
            emitter.push_plain(
                out,
                label,
                br,
                9.5,
                if active { 600 } else { 500 },
                AlignX::Center,
                AlignY::Middle,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_PRIMARY
                },
                z_text,
            );
            if !disabled {
                out.sub_hits.push(
                    HitRegion::new(
                        devtools_vram_channel_key(ch),
                        DEBUG_LAYER,
                        u32::from(z_chrome + 2),
                        br,
                    )
                    .with_cursor(CursorKind::Pointer),
                );
            }
            x += bw + 2.0;
        }
    } else {
        let bw = 56.0;
        ch_btn_rect = Rect::new(x, y, bw, h);
        out.primitives.push(outlined(
            ch_btn_rect,
            3.0,
            Token::SURFACE_RAISED,
            Token::DIVIDER,
            1.0,
            0.0,
            z_chrome + 1,
        ));
        emitter.push_plain(
            out,
            state.vram.channel.label(),
            ch_btn_rect,
            9.5,
            600,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_vram_channel_dropdown_key(),
                DEBUG_LAYER,
                u32::from(z_chrome + 2),
                ch_btn_rect,
            )
            .with_cursor(CursorKind::Pointer),
        );
    }

    // 右对齐操作组：棋盘格、Overlay Bounds、Export PNG。
    let mut rx = rect.max().x - 6.0;
    let exporting = matches!(
        state.vram.export_state,
        VramExportState::InProgress { resource_id } if resource_id == res.id
    );
    let exp_label = if exporting {
        strings.vram_preview_exporting
    } else {
        strings.vram_preview_export_png
    };
    let exp_w = (emitter.measure_width(exp_label, 10.0, 500) + 18.0).clamp(64.0, 96.0);
    rx -= exp_w;
    if rx >= rect.origin.x + 120.0 {
        let exp_rect = Rect::new(rx, y, exp_w, h);
        out.primitives.push(outlined(
            exp_rect,
            3.0,
            Token::SURFACE_RAISED,
            Token::DIVIDER,
            1.0,
            0.0,
            z_chrome + 1,
        ));
        emitter.push_plain(
            out,
            exp_label,
            exp_rect,
            9.5,
            500,
            AlignX::Center,
            AlignY::Middle,
            if exporting {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            },
            z_text,
        );
        if !exporting {
            out.sub_hits.push(
                HitRegion::new(
                    devtools_vram_export_png_key(),
                    DEBUG_LAYER,
                    u32::from(z_chrome + 2),
                    exp_rect,
                )
                .with_cursor(CursorKind::Pointer),
            );
        }
        rx -= 4.0;
    }

    if res.sub_item_count > 0 {
        let ov_w = (emitter.measure_width(strings.vram_preview_bounds, 10.0, 500) + 14.0)
            .clamp(48.0, 74.0);
        rx -= ov_w;
        if rx >= rect.origin.x + 100.0 {
            let ov_rect = Rect::new(rx, y, ov_w, h);
            out.primitives.push(outlined(
                ov_rect,
                3.0,
                if state.vram.overlay_bounds {
                    Token::PRIMARY_SOFT
                } else {
                    Token::SURFACE_RAISED
                },
                if state.vram.overlay_bounds {
                    Token::PRIMARY
                } else {
                    Token::DIVIDER
                },
                1.0,
                0.0,
                z_chrome + 1,
            ));
            emitter.push_plain(
                out,
                strings.vram_preview_bounds,
                ov_rect,
                9.5,
                500,
                AlignX::Center,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_vram_overlay_bounds_key(),
                    DEBUG_LAYER,
                    u32::from(z_chrome + 2),
                    ov_rect,
                )
                .with_cursor(CursorKind::Pointer),
            );
            rx -= 4.0;
        }
    }

    rx -= 24.0;
    if rx >= rect.origin.x + 90.0 {
        let cb_rect = Rect::new(rx, y, 22.0, h);
        let cb_key = devtools_vram_checkerboard_key();
        out.primitives.push(outlined(
            cb_rect,
            3.0,
            if state.vram.checkerboard {
                Token::PRIMARY_SOFT
            } else {
                Token::SURFACE_RAISED
            },
            if state.vram.checkerboard {
                Token::PRIMARY
            } else {
                Token::DIVIDER
            },
            1.0,
            0.0,
            z_chrome + 1,
        ));
        push_fluent_icon(
            out,
            FluentIcon::Grid,
            cb_rect,
            11.0,
            Token::TEXT_PRIMARY,
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(cb_key, DEBUG_LAYER, u32::from(z_chrome + 2), cb_rect)
                .with_cursor(CursorKind::Pointer),
        );
        tooltips.push((cb_key, cb_rect, strings.vram_preview_checkerboard_tooltip));
    }

    ch_btn_rect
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
            out.primitives.push(outlined(
                btn_rect,
                4.0,
                Token::PRIMARY_SOFT,
                Token::PRIMARY,
                1.0,
                0.0,
                z_content + 1,
            ));
            emitter.push_plain(
                out,
                strings.vram_preview_resolve_btn,
                btn_rect,
                10.5,
                600,
                AlignX::Center,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_vram_preview_resolve_key(),
                    DEBUG_LAYER,
                    u32::from(z_content + 2),
                    btn_rect,
                )
                .with_cursor(CursorKind::Pointer),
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

    let hdr_h = 24.0_f32.min(area.size.y);
    let hdr_rect = Rect::new(area.origin.x, area.origin.y, area.size.x, hdr_h);
    let copy_w = (emitter.measure_width(strings.vram_props_copy_summary, 9.5, 500) + 18.0)
        .clamp(72.0, 130.0);
    if area.size.x > copy_w + 24.0 && hdr_h >= 18.0 {
        let copy_rect = Rect::new(
            hdr_rect.max().x - copy_w - 8.0,
            hdr_rect.origin.y + 3.0,
            copy_w,
            18.0,
        );
        out.primitives.push(outlined(
            copy_rect,
            3.0,
            Token::SURFACE_RAISED,
            Token::DIVIDER,
            1.0,
            0.0,
            z_content + 1,
        ));
        emitter.push_plain(
            out,
            strings.vram_props_copy_summary,
            copy_rect,
            9.5,
            500,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_vram_props_copy_key(),
                DEBUG_LAYER,
                u32::from(z_content + 2),
                copy_rect,
            )
            .with_cursor(CursorKind::Pointer),
        );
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
    hovered_key: Option<u64>,
    strings: &DevToolsStrings,
    z: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let item_h = 22.0;
    let menu_w = 188.0;
    let count = 1 + VramCategory::ALL.len();
    let menu_h = (count as f32) * item_h + 8.0;
    let x = anchor.x.min((viewport.x - menu_w - 4.0).max(0.0)).max(0.0);
    let y = anchor.y.min((viewport.y - menu_h - 4.0).max(0.0)).max(0.0);
    let menu_rect = Rect::new(x, y, menu_w, menu_h);

    push_rgba_rect(&mut out.primitives, menu_rect, DROPDOWN_BG_RGBA, 6.0, z);
    emit_rgba_outline(
        &mut out.primitives,
        menu_rect,
        DROPDOWN_BORDER_RGBA,
        1.0,
        z + 1,
    );

    let mut cy = y + 4.0;
    for idx in 0..count {
        let opt = if idx == 0 {
            None
        } else {
            Some(VramCategory::ALL[idx - 1])
        };
        let label = opt.map_or(strings.vram_category_all, |c| {
            vram_category_label(c, strings)
        });
        let key = devtools_vram_category_option_key(opt);
        let item_rect = Rect::new(x + 4.0, cy, menu_w - 8.0, item_h);
        if current == opt || hovered_key == Some(key) {
            push_rgba_rect(
                &mut out.primitives,
                item_rect,
                [56, 132, 255, if current == opt { 80 } else { 44 }],
                4.0,
                z + 1,
            );
        }
        emitter.push_plain(
            out,
            label,
            Rect::new(
                item_rect.origin.x + 8.0,
                cy,
                item_rect.size.x - 16.0,
                item_h,
            ),
            10.5,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z + 2,
        );
        out.sub_hits.push(
            HitRegion::new(key, DEBUG_LAYER, u32::from(z + 3), item_rect)
                .with_cursor(CursorKind::Pointer),
        );
        cy += item_h;
    }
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
    let item_h = 22.0;
    let menu_w = 140.0;
    let menu_h = (VramSortBy::ALL.len() as f32) * item_h + 8.0;
    let x = anchor.x.min((viewport.x - menu_w - 4.0).max(0.0)).max(0.0);
    let y = anchor.y.min((viewport.y - menu_h - 4.0).max(0.0)).max(0.0);
    let menu_rect = Rect::new(x, y, menu_w, menu_h);

    push_rgba_rect(&mut out.primitives, menu_rect, DROPDOWN_BG_RGBA, 6.0, z);
    emit_rgba_outline(
        &mut out.primitives,
        menu_rect,
        DROPDOWN_BORDER_RGBA,
        1.0,
        z + 1,
    );

    let mut cy = y + 4.0;
    for by in VramSortBy::ALL {
        let label = match by {
            VramSortBy::Bytes => strings.vram_sort_bytes,
            VramSortBy::Name => strings.vram_sort_name,
            VramSortBy::Format => strings.vram_sort_format,
            VramSortBy::Category => strings.vram_sort_category,
        };
        let key = devtools_vram_sort_column_key(by);
        let item_rect = Rect::new(x + 4.0, cy, menu_w - 8.0, item_h);
        if current == by || hovered_key == Some(key) {
            push_rgba_rect(
                &mut out.primitives,
                item_rect,
                [56, 132, 255, if current == by { 80 } else { 44 }],
                4.0,
                z + 1,
            );
        }
        emitter.push_plain(
            out,
            label,
            Rect::new(
                item_rect.origin.x + 8.0,
                cy,
                item_rect.size.x - 16.0,
                item_h,
            ),
            10.5,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z + 2,
        );
        out.sub_hits.push(
            HitRegion::new(key, DEBUG_LAYER, u32::from(z + 3), item_rect)
                .with_cursor(CursorKind::Pointer),
        );
        cy += item_h;
    }
}

fn emit_vram_channel_dropdown(
    anchor: Vec2,
    viewport: Vec2,
    current: VramChannelFilter,
    hovered_key: Option<u64>,
    z: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let item_h = 22.0;
    let menu_w = 88.0;
    let menu_h = (VramChannelFilter::ALL.len() as f32) * item_h + 8.0;
    let x = anchor.x.min((viewport.x - menu_w - 4.0).max(0.0)).max(0.0);
    let y = anchor.y.min((viewport.y - menu_h - 4.0).max(0.0)).max(0.0);
    let menu_rect = Rect::new(x, y, menu_w, menu_h);

    push_rgba_rect(&mut out.primitives, menu_rect, DROPDOWN_BG_RGBA, 6.0, z);
    emit_rgba_outline(
        &mut out.primitives,
        menu_rect,
        DROPDOWN_BORDER_RGBA,
        1.0,
        z + 1,
    );

    let mut cy = y + 4.0;
    for ch in VramChannelFilter::ALL {
        let key = devtools_vram_channel_key(ch);
        let item_rect = Rect::new(x + 4.0, cy, menu_w - 8.0, item_h);
        if current == ch || hovered_key == Some(key) {
            push_rgba_rect(
                &mut out.primitives,
                item_rect,
                [56, 132, 255, if current == ch { 80 } else { 44 }],
                4.0,
                z + 1,
            );
        }
        emitter.push_plain(
            out,
            ch.label(),
            Rect::new(
                item_rect.origin.x + 8.0,
                cy,
                item_rect.size.x - 16.0,
                item_h,
            ),
            10.5,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z + 2,
        );
        out.sub_hits.push(
            HitRegion::new(key, DEBUG_LAYER, u32::from(z + 3), item_rect)
                .with_cursor(CursorKind::Pointer),
        );
        cy += item_h;
    }
}

fn emit_vram_toast(
    panel_rect: Rect,
    state: &DevToolsState,
    z: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let msg = match &state.vram.export_state {
        VramExportState::Completed {
            message,
            frames_remaining,
        }
        | VramExportState::Failed {
            message,
            frames_remaining,
        } if *frames_remaining > 0 => Some(message.as_str()),
        _ => state
            .copy_feedback
            .as_ref()
            .filter(|(_, rem)| *rem > 0)
            .map(|(m, _)| m.as_str()),
    };
    let Some(text) = msg else {
        return;
    };
    if text.is_empty() || panel_rect.size.x < 80.0 || panel_rect.size.y < 60.0 {
        return;
    }
    let w = (emitter.measure_width(text, 10.5, 500) + 24.0).clamp(80.0, panel_rect.size.x - 24.0);
    let h = 26.0;
    let rect = Rect::new(
        panel_rect.max().x - w - 12.0,
        panel_rect.max().y - h - 12.0,
        w,
        h,
    );
    push_rgba_rect(&mut out.primitives, rect, TOAST_BG_RGBA, 6.0, z);
    emit_rgba_outline(&mut out.primitives, rect, DROPDOWN_BORDER_RGBA, 1.0, z + 1);
    emitter.push_plain(
        out,
        text,
        rect,
        10.5,
        500,
        AlignX::Center,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z + 2,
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
        DevToolsAction, DevToolsDockSide, DevToolsHitTarget, DevToolsLocale, DevToolsPanel,
        DevToolsSnapshot, DevToolsState, decode_devtools_key, emit_devtools_panel,
        encode_devtools_key,
    };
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

        for locale in [DevToolsLocale::EnUs, DevToolsLocale::ZhCn] {
            let strings = DevToolsStrings::for_locale(locale);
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
                },
                snapshot.viewport,
            );
            assert_eq!(state.active_panel, DevToolsPanel::Vram);
            assert_eq!(state.vram.category_filter, Some(VramCategory::ImageAtlas));

            let md = format_vram_summary_markdown(inv, &state.vram, strings);
            assert!(md.contains("# VRAM Inventory Summary"));
            assert!(md.contains("ImageAtlas"));

            let json = format_vram_summary_json(inv, &state.vram, strings);
            assert!(json.contains("\"tracked_total_bytes\""));
            assert!(json.contains("\"ImageAtlas\""));
        }
    }
}
