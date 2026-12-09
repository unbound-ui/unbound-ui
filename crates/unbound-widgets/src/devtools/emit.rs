//! Chrome 风格可视化 UI 调试工具（DevTools）Direct-Rect 面板与画布高亮发射器。
//!
//! 本模块采用与 [`crate::performance_monitor`] 一致的纯函数 Direct-Rect 发射架构：
//! * 不依赖 `UiWorld` 或 Taffy 布局节点，帧末可直接将产出的图元与热区合入 `SceneCollector`；
//! * 严格遵守零私有图集不变式，所有文本塑形均通过外部传入的 `shaper` 回调完成；
//! * 面板所有热区强制落入 [`DEBUG_LAYER`]（`255`）与 [`super::DEVTOOLS_KEY_BASE`] 命名空间，
//!   树区与详情区热区同时通过 [`HitRegion::with_clip`] 裁剪，并通过
//!   [`DevToolsPanelOutput::tree_primitive_range`] 与
//!   [`DevToolsPanelOutput::detail_primitive_range`] 暴露图元范围供宿主绑定 `GpuClipNode`；
//! * 画布高亮覆盖层绘制深度严格位于 `65_000..=65_199`，且零热区、零闪烁动画（ADR-0071）。

use core::ops::Range;

use unbound_gpu::data::{
    BlendMode, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{ClipRect, CursorKind, DEBUG_LAYER, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphQuad, SpanColor};
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY};
use crate::primitive::{glyphs as emit_glyphs, glyphs_colored, instance, outlined, surface};
use crate::{IconDrawCommand, WidgetOutput};

use super::console_emit::{
    console_sub_toolbar_height, emit_console_sub_toolbar, emit_console_workspace,
};
use super::perf_emit::{PERF_SUB_TOOLBAR_HEIGHT, emit_perf_sub_toolbar, emit_perf_workspace};
use super::{
    BoxModelMetrics, DEVTOOLS_MAX_SPLIT_RATIO, DEVTOOLS_MIN_SPLIT_RATIO, DevToolsContextMenuState,
    DevToolsDockSide, DevToolsEventFilter, DevToolsNodeItem, DevToolsPanel, DevToolsSelectableSpan,
    DevToolsSelectedDetail, DevToolsSnapshot, DevToolsSpanSection, DevToolsState, DevToolsStrings,
    DevToolsTab, DevToolsTextSelection, PerformanceSubView, PseudoStateKind, StylePropertyGroup,
    ancestor_chain_indices, devtools_breadcrumb_node_key, devtools_clear_overrides_key,
    devtools_close_button_key, devtools_console_scroll_key, devtools_context_menu_item_key,
    devtools_context_menu_key, devtools_copy_source_key, devtools_copy_summary_key,
    devtools_detail_scroll_key, devtools_dock_menu_key, devtools_dock_option_key,
    devtools_dock_toggle_key, devtools_event_filter_key, devtools_event_jump_key,
    devtools_event_row_key, devtools_events_clear_key, devtools_events_pause_key,
    devtools_force_state_toggle_key, devtools_forced_pseudo_state_key, devtools_panel_key,
    devtools_panel_tab_key, devtools_perf_scroll_key, devtools_pick_button_key,
    devtools_resize_handle_key, devtools_search_box_key, devtools_search_clear_key,
    devtools_search_next_key, devtools_search_prev_key, devtools_selectable_span_key,
    devtools_splitter_handle_key, devtools_style_filter_box_key, devtools_tab_key,
    devtools_target_window_button_key, devtools_target_window_item_key,
    devtools_target_window_menu_key, devtools_toggle_box_model_key,
    devtools_toggle_hit_regions_key, devtools_toggle_layout_bounds_key,
    devtools_toggle_violations_key, devtools_tree_row_key, devtools_tree_scroll_key,
    devtools_tree_toggle_key, devtools_violation_row_key,
};

/// 画布高亮覆盖层基准深度（位于 `ZBand::TopMost` 最大值 `64_999` 之上，区间 `65_000..=65_199`）。
pub const DEVTOOLS_HIGHLIGHT_Z_BASE: u16 = 65_000;
/// 画布高亮覆盖层最大深度。
pub const DEVTOOLS_HIGHLIGHT_Z_MAX: u16 = 65_199;
/// DevTools 交互面板基准深度（位于高亮覆盖层之上，区间 `65_200..=65_535`）。
pub const DEVTOOLS_PANEL_Z_BASE: u16 = 65_200;
/// DevTools 交互面板最大深度。
pub const DEVTOOLS_PANEL_Z_MAX: u16 = 65_535;

/// 抽屉边缘拖拽缩放手柄厚度（逻辑像素）。
const RESIZE_HANDLE_THICKNESS: f32 = 6.0;
/// 顶部工具栏高度（逻辑像素）。
const TOOLBAR_HEIGHT: f32 = 36.0;
/// 内联过滤搜索栏高度（逻辑像素）。
const SEARCH_BAR_HEIGHT: f32 = 32.0;
/// 工具栏下拉菜单单行高度（逻辑像素）。
const DROPDOWN_ITEM_H: f32 = 28.0;
/// 工具栏下拉菜单上下内边距（逻辑像素）。
const DROPDOWN_PAD_Y: f32 = 4.0;
/// 树区与详情区之间的分隔拖拽条厚度（逻辑像素）。
const SPLITTER_THICKNESS: f32 = 6.0;
/// 详情区标签栏高度（逻辑像素）。
const TAB_BAR_HEIGHT: f32 = 28.0;
const BREADCRUMB_BAR_HEIGHT: f32 = 24.0;
/// Elements 树单行高度（逻辑像素）。
const TREE_ROW_HEIGHT: f32 = 24.0;
/// Elements 树区上下内边距（逻辑像素）。
const TREE_PADDING_Y: f32 = 4.0;
/// Elements 树每层缩进宽度（逻辑像素）。
const TREE_INDENT_STEP: f32 = 14.0;
/// 详情区通用内边距（逻辑像素）。
const DETAIL_PADDING: f32 = 8.0;
/// Styles 页签顶部过滤条高度（逻辑像素）。
const STYLE_FILTER_BAR_HEIGHT: f32 = 26.0;
/// Styles 页签 `:hov` 强制伪状态栏高度（逻辑像素）。
const FORCE_STATE_BAR_HEIGHT: f32 = 28.0;
/// 详情区盒模型示意图高度（逻辑像素）。
const BOX_MODEL_DIAGRAM_HEIGHT: f32 = 132.0;
/// 详情区源码位置行高度（逻辑像素）。
const SOURCE_ROW_HEIGHT: f32 = 26.0;
/// 详情区属性分组标题行高度（逻辑像素）。
const SECTION_HEADER_HEIGHT: f32 = 22.0;
/// 详情区单条键值行高度（逻辑像素）。
const DETAIL_ROW_HEIGHT: f32 = 22.0;
/// 违规条目卡片高度（逻辑像素）。
const VIOLATION_ROW_HEIGHT: f32 = 38.0;
/// 事件冒泡轨迹条目基础高度（逻辑像素）。
const EVENT_TRACE_ROW_HEIGHT: f32 = 34.0;
/// 事件卡片展开后追加高度（逻辑像素）。
const EVENT_TRACE_EXPANDED_EXTRA: f32 = 46.0;
/// Events 页签录制控制条高度（逻辑像素）。
const EVENTS_CONTROL_BAR_HEIGHT: f32 = 24.0;
/// Events 页签分类过滤胶囊条高度（逻辑像素）。
const EVENTS_FILTER_BAR_HEIGHT: f32 = 24.0;
/// Perf 页签实时帧耗时柱状图高度（逻辑像素）。
const PERF_CHART_HEIGHT: f32 = 96.0;
/// Rendering 叠层开关单行高度（逻辑像素）。
const OVERLAY_TOGGLE_ROW_HEIGHT: f32 = 24.0;
/// 布局边界与热区诊断叠层单帧最大绘制数量上限（防止超大型树导致卡顿）。
const MAX_DIAGNOSTIC_OVERLAY_RECTS: usize = 256;

// Chrome DevTools 风格四层盒模型与诊断覆盖层 RGBA8 色板。
const MARGIN_FILL_RGBA: [u8; 4] = [246, 178, 107, 92];
const MARGIN_BORDER_RGBA: [u8; 4] = [246, 178, 107, 224];
const BORDER_FILL_RGBA: [u8; 4] = [255, 229, 153, 96];
const BORDER_BORDER_RGBA: [u8; 4] = [255, 229, 153, 228];
const PADDING_FILL_RGBA: [u8; 4] = [147, 196, 125, 96];
const PADDING_BORDER_RGBA: [u8; 4] = [147, 196, 125, 228];
const CONTENT_FILL_RGBA: [u8; 4] = [111, 168, 220, 108];
const CONTENT_BORDER_RGBA: [u8; 4] = [111, 168, 220, 236];

const VIOLATION_HALO_FILL_RGBA: [u8; 4] = [239, 68, 68, 36];
const VIOLATION_HALO_BORDER_RGBA: [u8; 4] = [239, 68, 68, 118];
const VIOLATION_SOLID_BORDER_RGBA: [u8; 4] = [239, 68, 68, 245];
/// Rendering 叠层：全树布局边界淡青色 1px 线框。
const LAYOUT_BOUNDS_BORDER_RGBA: [u8; 4] = [56, 189, 248, 112];
/// Rendering 叠层：命中热区淡紫色 1px 线框。
const HIT_REGIONS_BORDER_RGBA: [u8; 4] = [192, 132, 252, 132];
/// Frame Capture 选中图元高亮填充与边框（青蓝色）。
const CAPTURE_PRIM_FILL_RGBA: [u8; 4] = [56, 189, 248, 56];
const CAPTURE_PRIM_BORDER_RGBA: [u8; 4] = [56, 189, 248, 245];
/// Elements 树行覆写指示圆点（琥珀橙）。
const OVERRIDE_DOT_RGBA: [u8; 4] = [245, 158, 11, 255];
/// 性能柱状图阈值色板（<=8.3ms 绿 / <=16.6ms 黄 / >16.6ms 红）及参考线。
const PERF_BAR_GOOD_RGBA: [u8; 4] = [34, 197, 94, 220];
const PERF_BAR_WARN_RGBA: [u8; 4] = [245, 158, 11, 225];
const PERF_BAR_BAD_RGBA: [u8; 4] = [239, 68, 68, 235];
const PERF_REF_60_RGBA: [u8; 4] = [245, 158, 11, 150];
const PERF_REF_120_RGBA: [u8; 4] = [34, 197, 94, 135];
/// 文本选区半透明蓝高亮背景（`rgba(56, 132, 255, 0.35)`）。
const SELECTION_HIGHLIGHT_RGBA: [u8; 4] = [56, 132, 255, 89];
/// Chrome DevTools 风格深色上下文/下拉菜单色板与几何常量。
const CONTEXT_MENU_BG_RGBA: [u8; 4] = [32, 33, 36, 248];
const CONTEXT_MENU_BORDER_RGBA: [u8; 4] = [72, 75, 82, 255];
const CONTEXT_MENU_HOVER_RGBA: [u8; 4] = [56, 132, 255, 72];
const CONTEXT_MENU_SEP_RGBA: [u8; 4] = [66, 69, 76, 200];
const CONTEXT_MENU_PAD_Y: f32 = 4.0;
const CONTEXT_MENU_ITEM_H: f32 = 24.0;
const CONTEXT_MENU_SEP_H: f32 = 7.0;

/// DevTools 面板确定性区域切分结果。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct DevToolsPanelLayout {
    /// 整个面板抽屉外边界矩形。
    pub panel_rect: Rect,
    /// 抽屉边缘尺寸拖拽手柄矩形（`Undocked` 模式下为 `Rect::ZERO`）。
    pub resize_handle_rect: Rect,
    /// 顶部工具栏矩形。
    pub toolbar_rect: Rect,
    /// 内联节点搜索框矩形。
    pub search_rect: Rect,
    /// Elements 节点树可视区矩形。
    pub tree_rect: Rect,
    /// 树区与详情区分隔拖拽条矩形。
    pub splitter_rect: Rect,
    /// 详情区标签栏矩形。
    pub tab_bar_rect: Rect,
    /// 详情区可滚动内容视口矩形。
    pub detail_rect: Rect,
    /// 底栏祖先面包屑路径条矩形。
    pub breadcrumb_rect: Rect,
}

/// DevTools 面板发射结果（附带显式裁剪矩形、图元切片范围与滚动内容高度）。
#[derive(Clone, Debug)]
pub struct DevToolsPanelOutput {
    /// 面板产出的 GPU 图元、载荷与 `DEBUG_LAYER` 交互热区。
    pub output: WidgetOutput,
    /// 面板各子区域确定性布局矩形。
    pub layout: DevToolsPanelLayout,
    /// Elements 树区裁剪矩形（供宿主压入 `GpuClipNode`）。
    pub tree_clip_rect: Rect,
    /// 详情区裁剪矩形（供宿主压入 `GpuClipNode`）。
    pub detail_clip_rect: Rect,
    /// `output.primitives` 中归属树区滚动内容的半开索引区间。
    pub tree_primitive_range: Range<usize>,
    /// `output.primitives` 中归属详情区滚动内容的半开索引区间。
    pub detail_primitive_range: Range<usize>,
    /// Elements 树区总内容高度（用于 `tree_scroll` 滚动范围钳制）。
    pub tree_content_height: f32,
    /// 详情区总内容高度（用于 `detail_scroll` 滚动范围钳制）。
    pub detail_content_height: f32,
    /// 本帧注册的全部可选中文本跨度列表。
    pub selectable_spans: Vec<DevToolsSelectableSpan>,
    /// 本帧渲染的独立右键菜单外框矩形（未打开时为 `Rect::ZERO`）。
    pub context_menu_rect: Rect,
    /// 本帧渲染的独立右键菜单各条目矩形列表。
    pub context_menu_item_rects: Vec<Rect>,
}

/// 计算 DevTools 面板的确定性区域切分。
///
/// * `Right` / `Left` 模式：顶部工具栏 + 搜索栏，下方按 `split_ratio` 上下切分为树区与详情区；
/// * `Bottom` / `Undocked` 模式：顶部工具栏，下方按 `split_ratio` 左右切分为（搜索栏 + 树区）与（标签栏 + 详情区）。
#[must_use]
pub fn compute_panel_layout(state: &DevToolsState, viewport: Vec2) -> DevToolsPanelLayout {
    let panel_rect = state.panel_rect(viewport);
    if panel_rect.size.x <= 1.0 || panel_rect.size.y <= 1.0 {
        return DevToolsPanelLayout {
            panel_rect,
            ..DevToolsPanelLayout::default()
        };
    }

    let split_ratio = if state.split_ratio.is_finite() {
        state
            .split_ratio
            .clamp(DEVTOOLS_MIN_SPLIT_RATIO, DEVTOOLS_MAX_SPLIT_RATIO)
    } else {
        0.52
    };

    if matches!(
        state.active_panel,
        DevToolsPanel::Performance | DevToolsPanel::Console
    ) {
        let (resize_handle_rect, inner_x, inner_y, inner_w, inner_h) = match state.dock {
            DevToolsDockSide::Right => {
                let handle_w = RESIZE_HANDLE_THICKNESS.min(panel_rect.size.x);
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
                let handle_w = RESIZE_HANDLE_THICKNESS.min(panel_rect.size.x);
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
                let handle_h = RESIZE_HANDLE_THICKNESS.min(panel_rect.size.y);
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
        let mut cursor_y = inner_y;
        let bottom_y = inner_y + inner_h;
        let toolbar_h = TOOLBAR_HEIGHT.min((bottom_y - cursor_y).max(0.0));
        let toolbar_rect = Rect::new(inner_x, cursor_y, inner_w, toolbar_h);
        cursor_y += toolbar_h;

        let raw_sub_h = if state.active_panel == DevToolsPanel::Console {
            console_sub_toolbar_height(inner_w)
        } else {
            PERF_SUB_TOOLBAR_HEIGHT
        };
        let sub_bar_h = raw_sub_h.min((bottom_y - cursor_y).max(0.0));
        let tab_bar_rect = Rect::new(inner_x, cursor_y, inner_w, sub_bar_h);
        cursor_y += sub_bar_h;

        let detail_rect = Rect::new(inner_x, cursor_y, inner_w, (bottom_y - cursor_y).max(0.0));
        return DevToolsPanelLayout {
            panel_rect,
            resize_handle_rect,
            toolbar_rect,
            search_rect: Rect::ZERO,
            tree_rect: Rect::ZERO,
            splitter_rect: Rect::ZERO,
            tab_bar_rect,
            detail_rect,
            breadcrumb_rect: Rect::ZERO,
        };
    }

    match state.dock {
        DevToolsDockSide::Right | DevToolsDockSide::Left => {
            let handle_w = RESIZE_HANDLE_THICKNESS.min(panel_rect.size.x);
            let (resize_handle_rect, inner_x, inner_w) = if state.dock == DevToolsDockSide::Right {
                (
                    Rect::new(
                        panel_rect.origin.x,
                        panel_rect.origin.y,
                        handle_w,
                        panel_rect.size.y,
                    ),
                    panel_rect.origin.x + handle_w,
                    (panel_rect.size.x - handle_w).max(0.0),
                )
            } else {
                let inner_w = (panel_rect.size.x - handle_w).max(0.0);
                (
                    Rect::new(
                        panel_rect.origin.x + inner_w,
                        panel_rect.origin.y,
                        handle_w,
                        panel_rect.size.y,
                    ),
                    panel_rect.origin.x,
                    inner_w,
                )
            };

            let mut cursor_y = panel_rect.origin.y;
            let bottom_y = panel_rect.max().y;

            let toolbar_h = TOOLBAR_HEIGHT.min((bottom_y - cursor_y).max(0.0));
            let toolbar_rect = Rect::new(inner_x, cursor_y, inner_w, toolbar_h);
            cursor_y += toolbar_h;

            let search_h = SEARCH_BAR_HEIGHT.min((bottom_y - cursor_y).max(0.0));
            let search_rect = Rect::new(inner_x, cursor_y, inner_w, search_h);
            cursor_y += search_h;

            let avail_after_search = (bottom_y - cursor_y).max(0.0);
            let breadcrumb_h = BREADCRUMB_BAR_HEIGHT.min(avail_after_search);
            let breadcrumb_rect =
                Rect::new(inner_x, bottom_y - breadcrumb_h, inner_w, breadcrumb_h);
            let body_h = (avail_after_search - breadcrumb_h).max(0.0);
            let splitter_h = SPLITTER_THICKNESS.min(body_h);
            let split_avail_h = (body_h - splitter_h).max(0.0);
            let tree_h = (split_avail_h * split_ratio)
                .round()
                .clamp(0.0, split_avail_h);
            let lower_h = (split_avail_h - tree_h).max(0.0);

            let tree_rect = Rect::new(inner_x, cursor_y, inner_w, tree_h);
            let splitter_rect = Rect::new(inner_x, cursor_y + tree_h, inner_w, splitter_h);

            let lower_y = splitter_rect.max().y;
            let tab_h = TAB_BAR_HEIGHT.min(lower_h);
            let tab_bar_rect = Rect::new(inner_x, lower_y, inner_w, tab_h);
            let detail_rect = Rect::new(
                inner_x,
                lower_y + tab_h,
                inner_w,
                (lower_h - tab_h).max(0.0),
            );

            DevToolsPanelLayout {
                panel_rect,
                resize_handle_rect,
                toolbar_rect,
                search_rect,
                tree_rect,
                splitter_rect,
                tab_bar_rect,
                detail_rect,
                breadcrumb_rect,
            }
        }
        DevToolsDockSide::Bottom | DevToolsDockSide::Undocked => {
            let (resize_handle_rect, handle_h) = if state.dock == DevToolsDockSide::Bottom {
                let h = RESIZE_HANDLE_THICKNESS.min(panel_rect.size.y);
                (
                    Rect::new(
                        panel_rect.origin.x,
                        panel_rect.origin.y,
                        panel_rect.size.x,
                        h,
                    ),
                    h,
                )
            } else {
                (Rect::ZERO, 0.0)
            };
            let mut cursor_y = panel_rect.origin.y + handle_h;
            let bottom_y = panel_rect.max().y;

            let toolbar_h = TOOLBAR_HEIGHT.min((bottom_y - cursor_y).max(0.0));
            let toolbar_rect =
                Rect::new(panel_rect.origin.x, cursor_y, panel_rect.size.x, toolbar_h);
            cursor_y += toolbar_h;

            let avail_after_toolbar = (bottom_y - cursor_y).max(0.0);
            let breadcrumb_h = BREADCRUMB_BAR_HEIGHT.min(avail_after_toolbar);
            let breadcrumb_rect = Rect::new(
                panel_rect.origin.x,
                bottom_y - breadcrumb_h,
                panel_rect.size.x,
                breadcrumb_h,
            );
            let body_h = (avail_after_toolbar - breadcrumb_h).max(0.0);
            let splitter_w = SPLITTER_THICKNESS.min(panel_rect.size.x);
            let split_avail_w = (panel_rect.size.x - splitter_w).max(0.0);
            let left_w = (split_avail_w * split_ratio)
                .round()
                .clamp(0.0, split_avail_w);
            let right_w = (split_avail_w - left_w).max(0.0);

            let left_x = panel_rect.origin.x;
            let search_h = SEARCH_BAR_HEIGHT.min(body_h);
            let search_rect = Rect::new(left_x, cursor_y, left_w, search_h);
            let tree_rect = Rect::new(
                left_x,
                cursor_y + search_h,
                left_w,
                (body_h - search_h).max(0.0),
            );

            let splitter_rect = Rect::new(left_x + left_w, cursor_y, splitter_w, body_h);

            let right_x = splitter_rect.max().x;
            let tab_h = TAB_BAR_HEIGHT.min(body_h);
            let tab_bar_rect = Rect::new(right_x, cursor_y, right_w, tab_h);
            let detail_rect = Rect::new(
                right_x,
                cursor_y + tab_h,
                right_w,
                (body_h - tab_h).max(0.0),
            );

            DevToolsPanelLayout {
                panel_rect,
                resize_handle_rect,
                toolbar_rect,
                search_rect,
                tree_rect,
                splitter_rect,
                tab_bar_rect,
                detail_rect,
                breadcrumb_rect,
            }
        }
    }
}

/// 计算 Elements 树区在给定可见行数下的总内容高度（逻辑像素）。
#[must_use]
pub fn compute_tree_content_height(visible_row_count: usize) -> f32 {
    TREE_PADDING_Y * 2.0 + (visible_row_count as f32) * TREE_ROW_HEIGHT
}

/// 按 `style_filter` 过滤选中节点的样式分组列表（保留标题或属性名/值匹配的非空分组）。
fn filter_style_groups<'a>(
    groups: &'a [StylePropertyGroup],
    style_filter: &str,
) -> Vec<(&'a str, Vec<&'a super::StyleProperty>)> {
    let needle = style_filter.trim().to_ascii_lowercase();
    let mut result = Vec::with_capacity(groups.len());
    for group in groups {
        if needle.is_empty() || group.title.to_ascii_lowercase().contains(&needle) {
            if !group.properties.is_empty() {
                result.push((group.title.as_str(), group.properties.iter().collect()));
            }
            continue;
        }
        let matched: Vec<_> = group
            .properties
            .iter()
            .filter(|prop| {
                prop.name.to_ascii_lowercase().contains(&needle)
                    || prop.value.to_ascii_lowercase().contains(&needle)
            })
            .collect();
        if !matched.is_empty() {
            result.push((group.title.as_str(), matched));
        }
    }
    result
}

/// 计算当前活动详情标签页的总内容高度（逻辑像素），用于详情区滚动范围钳制。
#[must_use]
pub fn compute_detail_content_height(snapshot: &DevToolsSnapshot, state: &DevToolsState) -> f32 {
    match state.active_tab {
        DevToolsTab::StylesAndLayout => {
            let Some(detail) = snapshot.selected.as_ref() else {
                return DETAIL_PADDING * 2.0 + DETAIL_ROW_HEIGHT;
            };
            let mut h = DETAIL_PADDING * 2.0 + STYLE_FILTER_BAR_HEIGHT + 6.0;
            if state.show_force_state_bar {
                h += FORCE_STATE_BAR_HEIGHT + 6.0;
            }
            h += BOX_MODEL_DIAGRAM_HEIGHT
                + 8.0
                + SOURCE_ROW_HEIGHT
                + 8.0
                + SECTION_HEADER_HEIGHT
                + 4.0
                + 4.0 * DETAIL_ROW_HEIGHT
                + 6.0;
            let filtered = filter_style_groups(&detail.style_groups, &state.style_filter);
            for (_, props) in filtered {
                h += SECTION_HEADER_HEIGHT + 4.0;
                h += (props.len() as f32) * DETAIL_ROW_HEIGHT;
                h += 6.0;
            }
            h
        }
        DevToolsTab::A11y => {
            let has_a11y = snapshot
                .selected
                .as_ref()
                .and_then(|s| s.a11y.as_ref())
                .is_some();
            if !has_a11y {
                return DETAIL_PADDING * 2.0 + DETAIL_ROW_HEIGHT;
            }
            DETAIL_PADDING * 2.0 + SECTION_HEADER_HEIGHT + 8.0 * DETAIL_ROW_HEIGHT + 8.0
        }
        DevToolsTab::EventsAndHealth => {
            let mut h = DETAIL_PADDING * 2.0
                + EVENTS_CONTROL_BAR_HEIGHT
                + 4.0
                + EVENTS_FILTER_BAR_HEIGHT
                + 6.0
                + SECTION_HEADER_HEIGHT
                + 4.0;
            let filtered_events = state.filtered_event_indices(&snapshot.event_trace);
            if filtered_events.is_empty() {
                h += DETAIL_ROW_HEIGHT;
            } else {
                for &orig_idx in &filtered_events {
                    let extra = if state.expanded_event_index == Some(orig_idx) {
                        EVENT_TRACE_EXPANDED_EXTRA
                    } else {
                        0.0
                    };
                    h += EVENT_TRACE_ROW_HEIGHT + extra + 4.0;
                }
            }
            h += 10.0 + SECTION_HEADER_HEIGHT + 4.0;
            if snapshot.violations.is_empty() {
                h += DETAIL_ROW_HEIGHT;
            } else {
                h += (snapshot.violations.len() as f32) * (VIOLATION_ROW_HEIGHT + 4.0);
            }
            h
        }
        DevToolsTab::Perf => {
            // 性能摘要标题 + 9 项指标 + 帧耗时图表标题 + 图表区 + Rendering 叠层标题 + 3 项叠层开关。
            DETAIL_PADDING * 2.0
                + SECTION_HEADER_HEIGHT
                + 6.0
                + 9.0 * (DETAIL_ROW_HEIGHT + 4.0)
                + 8.0
                + SECTION_HEADER_HEIGHT
                + 4.0
                + PERF_CHART_HEIGHT
                + 10.0
                + SECTION_HEADER_HEIGHT
                + 4.0
                + 3.0 * (OVERLAY_TOGGLE_ROW_HEIGHT + 4.0)
                + 10.0
                + 26.0
                + 8.0
        }
    }
}

/// 无头测试入口：使用空文本塑形器发射 DevTools 交互面板。
#[must_use]
pub fn emit_devtools_panel(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
) -> DevToolsPanelOutput {
    emit_devtools_panel_with_shaper(snapshot, state, |_, _, _, _, _, _| Vec::new())
}

/// 完整发射 DevTools 可交互面板（含工具栏、搜索框、虚拟化 Elements 树区与 4 个详情标签页）。
///
/// 所有热区均强制落入 [`DEBUG_LAYER`]（`255`）与 [`super::DEVTOOLS_KEY_BASE`] 命名空间，
/// 所有图元绘制深度严格位于 `65_200..=65_535`。
pub fn emit_devtools_panel_with_shaper<F>(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    shaper: F,
) -> DevToolsPanelOutput
where
    F: FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>,
{
    emit_devtools_panel_with_shaper_and_char_measurer(snapshot, state, shaper, |_, _, _| None)
}

/// 带精确字符 X 坐标度量回调的完整 DevTools 面板发射入口。
///
/// `char_measurer` 接收 `(text, font_size, weight)`，若返回 `Some(offsets)`（长度为 `char_count + 1`，
/// 相对文本左缘的像素偏移），选区命中与高亮框将直接使用精确字形度量；返回 `None` 时自动使用
/// [`compute_char_x_offsets`] 从真实 `GlyphQuad` 边界提取精确字符偏移。
pub fn emit_devtools_panel_with_shaper_and_char_measurer<F, M>(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    mut shaper: F,
    mut char_measurer: M,
) -> DevToolsPanelOutput
where
    F: FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>,
    M: FnMut(&str, f32, u16) -> Option<Vec<f32>>,
{
    let layout = compute_panel_layout(state, snapshot.viewport);
    let visible_indices = state.visible_tree_row_indices(&snapshot.nodes);
    let tree_content_height = compute_tree_content_height(visible_indices.len());
    let detail_content_height = compute_detail_content_height(snapshot, state);

    let mut out = WidgetOutput::default();
    if layout.panel_rect.size.x <= 1.0 || layout.panel_rect.size.y <= 1.0 {
        return DevToolsPanelOutput {
            output: out,
            layout,
            tree_clip_rect: layout.tree_rect,
            detail_clip_rect: layout.detail_rect,
            tree_primitive_range: 0..0,
            detail_primitive_range: 0..0,
            tree_content_height,
            detail_content_height,
            selectable_spans: Vec::new(),
            context_menu_rect: Rect::ZERO,
            context_menu_item_rects: Vec::new(),
        };
    }

    let z_bg = DEVTOOLS_PANEL_Z_BASE;
    let z_chrome = DEVTOOLS_PANEL_Z_BASE + 8;
    let z_chrome_text = DEVTOOLS_PANEL_Z_BASE + 12;
    let z_content = DEVTOOLS_PANEL_Z_BASE + 20;
    let z_content_text = DEVTOOLS_PANEL_Z_BASE + 24;
    let z_handle = DEVTOOLS_PANEL_Z_BASE + 36;

    // 1. 面板主背景卡片与外框，外加兜底容器热区拦截穿透点击。
    out.primitives.push(outlined(
        layout.panel_rect,
        0.0,
        Token::SURFACE,
        Token::CARD_BORDER,
        1.0,
        10.0,
        z_bg,
    ));
    out.hit = Some(
        HitRegion::new(
            devtools_panel_key(),
            DEBUG_LAYER,
            u32::from(z_bg),
            layout.panel_rect,
        )
        .with_cursor(CursorKind::Default),
    );

    let mut emitter = SpanTextEmitter {
        spans: Vec::new(),
        selection: state.text_selection,
        shaper: &mut shaper,
        char_measurer: &mut char_measurer,
    };

    // 2. 边缘拖拽调宽/调高手柄（Undocked 模式下不发射）。
    emit_resize_handle(&layout, state, z_handle, &mut out);

    // 3. 顶部工具栏（Pick + 顶层 Elements / Performance Tab + 右侧工具图标组 + Close）。
    let mut tooltip_targets: Vec<(u64, Rect, &'static str)> = Vec::new();
    let (dock_btn_rect, target_btn_rect) = emit_toolbar(
        &layout.toolbar_rect,
        snapshot,
        state,
        z_chrome,
        z_chrome_text,
        &mut out,
        &mut emitter,
        &mut tooltip_targets,
    );

    // Console 顶层面板独立主工作区路径。
    if state.active_panel == DevToolsPanel::Console {
        emit_console_sub_toolbar(
            &layout.tab_bar_rect,
            snapshot,
            state,
            z_chrome,
            z_chrome_text,
            &mut out,
            &mut emitter,
            &mut tooltip_targets,
        );
        if layout.detail_rect.size.x > 0.0 && layout.detail_rect.size.y > 0.0 {
            out.primitives
                .push(surface(layout.detail_rect, 0.0, Token::CODE_BG, z_bg + 2));
        }
        let console_start = out.primitives.len();
        let console_content_height = emit_console_workspace(
            &layout.detail_rect,
            snapshot,
            state,
            z_content,
            z_content_text,
            &mut out,
            &mut emitter,
        );
        let console_end = out.primitives.len();

        // 注册 Console 工作区显式瞬态滚动容器（ADR-0062）。
        out.scroll_areas.push(state.console_scrollable_area(
            devtools_console_scroll_key(),
            layout.detail_rect,
            console_content_height,
        ));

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
        }

        if !state.dock_menu_open
            && !state.target_menu_open
            && !state.context_menu.open
            && let Some(hovered_key) = state.hovered_key
            && let Some(&(_, anchor_rect, label)) =
                tooltip_targets.iter().find(|(k, _, _)| *k == hovered_key)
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

        return DevToolsPanelOutput {
            output: out,
            layout,
            tree_clip_rect: Rect::ZERO,
            detail_clip_rect: layout.detail_rect,
            tree_primitive_range: 0..0,
            detail_primitive_range: console_start..console_end,
            tree_content_height: 0.0,
            detail_content_height: console_content_height,
            selectable_spans: emitter.spans,
            context_menu_rect: Rect::ZERO,
            context_menu_item_rects: Vec::new(),
        };
    }

    // Performance 顶层面板独立主工作区路径。
    if state.active_panel == DevToolsPanel::Performance {
        emit_perf_sub_toolbar(
            &layout.tab_bar_rect,
            snapshot,
            state,
            z_chrome,
            z_chrome_text,
            &mut out,
            &mut emitter,
        );
        if layout.detail_rect.size.x > 0.0 && layout.detail_rect.size.y > 0.0 {
            out.primitives
                .push(surface(layout.detail_rect, 0.0, Token::SURFACE, z_bg + 2));
        }
        let perf_start = out.primitives.len();
        let perf_content_height = emit_perf_workspace(
            &layout.detail_rect,
            layout.panel_rect.size.x,
            snapshot,
            state,
            z_content,
            z_content_text,
            &mut out,
            &mut emitter,
        );
        let perf_end = out.primitives.len();

        // 注册 Performance 工作区显式瞬态滚动容器（ADR-0062）。
        out.scroll_areas.push(state.perf_scrollable_area(
            devtools_perf_scroll_key(),
            layout.detail_rect,
            perf_content_height,
        ));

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
        }

        if !state.dock_menu_open
            && !state.target_menu_open
            && !state.context_menu.open
            && let Some(hovered_key) = state.hovered_key
            && let Some(&(_, anchor_rect, label)) =
                tooltip_targets.iter().find(|(k, _, _)| *k == hovered_key)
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

        return DevToolsPanelOutput {
            output: out,
            layout,
            tree_clip_rect: Rect::ZERO,
            detail_clip_rect: layout.detail_rect,
            tree_primitive_range: 0..0,
            detail_primitive_range: perf_start..perf_end,
            tree_content_height: 0.0,
            detail_content_height: perf_content_height,
            selectable_spans: emitter.spans,
            context_menu_rect: Rect::ZERO,
            context_menu_item_rects: Vec::new(),
        };
    }

    // 注册显式瞬态滚动容器元数据（ADR-0062），树区与详情区使用独立静态子键。
    out.scroll_areas.push(state.tree_scrollable_area(
        devtools_tree_scroll_key(),
        layout.tree_rect,
        tree_content_height,
    ));
    out.scroll_areas.push(state.detail_scrollable_area(
        devtools_detail_scroll_key(),
        layout.detail_rect,
        detail_content_height,
    ));

    // 4. 内联节点过滤搜索框（前置搜索图标 + 匹配计数 + 上/下/清除 Subtle 图标按钮）。
    emit_search_bar(
        &layout.search_rect,
        snapshot,
        state,
        z_chrome,
        z_chrome_text,
        &mut out,
        &mut emitter,
        &mut tooltip_targets,
    );

    // 5. 树区背景底板（非滚动区本身）。
    if layout.tree_rect.size.x > 0.0 && layout.tree_rect.size.y > 0.0 {
        out.primitives.push(surface(
            layout.tree_rect,
            0.0,
            Token::SURFACE_SUNKEN,
            z_bg + 2,
        ));
    }

    // 6. Elements 树区虚拟化切片（记录 tree_primitive_range 供宿主压入 GpuClipNode）。
    let tree_start = out.primitives.len();
    emit_tree_pane(
        &layout.tree_rect,
        &visible_indices,
        snapshot,
        state,
        tree_content_height,
        z_content,
        z_content_text,
        &mut out,
        &mut emitter,
    );
    let tree_end = out.primitives.len();

    // 7. 树区与详情区分隔拖拽手柄。
    emit_splitter(&layout, state, z_handle, &mut out);

    // 8. 详情区 4 个 Tab 按钮。
    emit_tab_bar(
        &layout.tab_bar_rect,
        state,
        z_chrome,
        z_chrome_text,
        &mut out,
        &mut emitter,
    );

    // 9. 详情区背景底板。
    if layout.detail_rect.size.x > 0.0 && layout.detail_rect.size.y > 0.0 {
        out.primitives
            .push(surface(layout.detail_rect, 0.0, Token::SURFACE, z_bg + 2));
    }

    // 10. 详情区可滚动内容（记录 detail_primitive_range 供宿主压入 GpuClipNode）。
    let detail_start = out.primitives.len();
    emit_detail_pane(
        &layout.detail_rect,
        snapshot,
        state,
        detail_content_height,
        z_content,
        z_content_text,
        &mut out,
        &mut emitter,
    );
    let detail_end = out.primitives.len();

    // 11. 底栏祖先面包屑路径条（支持点击任意祖先节点快速切换选中，并注册可选中文本跨度）。
    emit_breadcrumb_bar(
        &layout.breadcrumb_rect,
        snapshot,
        state,
        z_chrome,
        z_chrome_text,
        &mut out,
        &mut emitter,
    );

    // 12. 工具栏停靠模式下拉菜单与多窗口目标选择器下拉菜单（z_handle + 14）。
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
    }

    // 13. DevTools 独立右键菜单（位于 DEBUG_LAYER 顶层 z_handle + 24，自动做视口边界夹紧）。
    let (context_menu_rect, context_menu_item_rects) =
        if state.context_menu.open && !state.context_menu.items.is_empty() {
            emit_context_menu(
                &state.context_menu,
                snapshot.viewport,
                z_handle + 24,
                &mut out,
                &mut emitter,
            )
        } else {
            (Rect::ZERO, Vec::new())
        };

    // 14. 轻量 Fluent 2 浮动 Tooltip（仅在无下拉/右键菜单展开且悬停顶栏或搜索栏图标按钮时显示）。
    if !state.dock_menu_open
        && !state.target_menu_open
        && !state.context_menu.open
        && let Some(hovered_key) = state.hovered_key
        && let Some(&(_, anchor_rect, label)) =
            tooltip_targets.iter().find(|(k, _, _)| *k == hovered_key)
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

    DevToolsPanelOutput {
        output: out,
        layout,
        tree_clip_rect: layout.tree_rect,
        detail_clip_rect: layout.detail_rect,
        tree_primitive_range: tree_start..tree_end,
        detail_primitive_range: detail_start..detail_end,
        tree_content_height,
        detail_content_height,
        selectable_spans: emitter.spans,
        context_menu_rect,
        context_menu_item_rects,
    }
}

/// 无头测试入口：使用空文本塑形器发射画布高亮覆盖层（四层盒模型 + 布局边界 + 热区线框 + 静态违规双层红框）。
#[must_use]
pub fn emit_devtools_highlight_overlay(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
) -> WidgetOutput {
    emit_devtools_highlight_overlay_with_shaper(snapshot, state, |_, _, _, _, _, _| Vec::new())
}

/// 完整发射画布高亮覆盖层（深度严格位于 `65_000..=65_199`，零热区、零闪烁动画）。
///
/// * 当 `state.show_layout_bounds` 为真时，对全树可见节点绘制淡青色 1px 布局边界线框（限量防止卡顿）；
/// * 当 `state.show_hit_regions` 为真时，对 `snapshot.hit_region_rects` 绘制淡紫色 1px 命中热区线框；
/// * 当 `state.show_violations` 为真时，对 `snapshot.violations` 绘制静态高对比双层红框；
/// * 当 `state.show_box_model` 为真且存在高亮目标时，绘制四层盒模型半透明彩色填充与浮动尺寸/源码标牌。
pub fn emit_devtools_highlight_overlay_with_shaper<F>(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    mut shaper: F,
) -> WidgetOutput
where
    F: FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>,
{
    let mut out = WidgetOutput::default();
    if snapshot.viewport.x <= 1.0 || snapshot.viewport.y <= 1.0 {
        return out;
    }

    // 1. 全树布局边界线框叠层（淡青色 1px，限量 256 个避免超大型树卡顿）。
    if state.show_layout_bounds {
        let mut drawn = 0usize;
        for node in &snapshot.nodes {
            if drawn >= MAX_DIAGNOSTIC_OVERLAY_RECTS {
                break;
            }
            if node.is_hidden || state.hidden_nodes.contains(&node.key) {
                continue;
            }
            let r = node.world_rect;
            if r.size.x <= 0.5 || r.size.y <= 0.5 {
                continue;
            }
            push_rgba_outline(
                &mut out.primitives,
                r,
                LAYOUT_BOUNDS_BORDER_RGBA,
                1.0,
                DEVTOOLS_HIGHLIGHT_Z_BASE + 3,
            );
            drawn += 1;
        }
    }

    // 2. 命中热区边界线框叠层（淡紫色 1px，限量 256 个）。
    if state.show_hit_regions {
        let mut drawn = 0usize;
        for &r in &snapshot.hit_region_rects {
            if drawn >= MAX_DIAGNOSTIC_OVERLAY_RECTS {
                break;
            }
            if r.size.x <= 0.5 || r.size.y <= 0.5 {
                continue;
            }
            push_rgba_outline(
                &mut out.primitives,
                r,
                HIT_REGIONS_BORDER_RGBA,
                1.0,
                DEVTOOLS_HIGHLIGHT_Z_BASE + 4,
            );
            drawn += 1;
        }
    }

    // 3. 静态高对比双层红框（零定时动画，满足 ADR-0071 空闲零自激重绘红线）。
    if state.show_violations {
        for violation in &snapshot.violations {
            let r = violation.rect;
            if r.size.x <= 0.0 || r.size.y <= 0.0 {
                continue;
            }
            let halo_rect = r.inflate(2.0);
            push_rgba_rect(
                &mut out.primitives,
                halo_rect,
                VIOLATION_HALO_FILL_RGBA,
                0.0,
                DEVTOOLS_HIGHLIGHT_Z_BASE,
            );
            push_rgba_outline(
                &mut out.primitives,
                halo_rect,
                VIOLATION_HALO_BORDER_RGBA,
                2.0,
                DEVTOOLS_HIGHLIGHT_Z_BASE + 1,
            );
            push_rgba_outline(
                &mut out.primitives,
                r,
                VIOLATION_SOLID_BORDER_RGBA,
                2.0,
                DEVTOOLS_HIGHLIGHT_Z_BASE + 2,
            );
        }
    }

    // 4. Frame Capture 选中图元包围盒高亮（位于 Performance -> Frame Capture 子视图时生效）。
    if state.active_panel == DevToolsPanel::Performance
        && state.active_perf_view == PerformanceSubView::FrameCapture
    {
        if let Some(prim_idx) = state.selected_capture_primitive {
            if let Some(prim) = snapshot
                .frame_capture
                .as_ref()
                .and_then(|fc| fc.primitives.iter().find(|p| p.index == prim_idx))
            {
                let r = Rect::new(
                    prim.bounds[0],
                    prim.bounds[1],
                    prim.bounds[2],
                    prim.bounds[3],
                );
                if r.size.x > 0.5 && r.size.y > 0.5 {
                    push_rgba_rect(
                        &mut out.primitives,
                        r,
                        CAPTURE_PRIM_FILL_RGBA,
                        0.0,
                        DEVTOOLS_HIGHLIGHT_Z_BASE + 16,
                    );
                    push_rgba_outline(
                        &mut out.primitives,
                        r,
                        CAPTURE_PRIM_BORDER_RGBA,
                        2.0,
                        DEVTOOLS_HIGHLIGHT_Z_BASE + 17,
                    );
                    let badge_text = format!(
                        "#{} {} [{}] {:.0}x{:.0}",
                        prim.index, prim.prim_type, prim.layer, r.size.x, r.size.y
                    );
                    let badge_w = (badge_text.chars().count() as f32 * 6.5 + 12.0)
                        .clamp(72.0, (snapshot.viewport.x - 16.0).max(72.0));
                    let badge_h = 20.0;
                    let badge_x = r
                        .origin
                        .x
                        .clamp(4.0, (snapshot.viewport.x - badge_w - 4.0).max(4.0));
                    let badge_y = if r.origin.y >= badge_h + 6.0 {
                        r.origin.y - badge_h - 4.0
                    } else {
                        (r.max().y + 4.0).min((snapshot.viewport.y - badge_h - 4.0).max(4.0))
                    };
                    let badge_rect = Rect::new(badge_x, badge_y, badge_w, badge_h);
                    out.primitives.push(outlined(
                        badge_rect,
                        4.0,
                        Token::SURFACE_RAISED,
                        Token::PRIMARY,
                        1.0,
                        4.0,
                        DEVTOOLS_HIGHLIGHT_Z_BASE + 18,
                    ));
                    let quads = shaper(
                        &badge_text,
                        badge_rect,
                        10.5,
                        600,
                        AlignX::Center,
                        AlignY::Middle,
                    );
                    emit_glyphs(
                        &quads,
                        Token::TEXT_PRIMARY,
                        DEVTOOLS_HIGHLIGHT_Z_BASE + 19,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
        }
    }

    // 5. 四层盒模型半透明彩色覆盖与浮动标签标牌。
    if state.show_box_model && state.active_panel == DevToolsPanel::Elements {
        if let Some(target) = resolve_highlight_target(snapshot, state) {
            emit_box_model_highlight(&target, snapshot.viewport, &mut out, &mut shaper);
        }
    }

    // 强制保证覆盖层零热区，不阻挡任何应用交互或拾取。
    out.hit = None;
    out.sub_hits.clear();
    out
}

/// 画布四层盒模型高亮目标元数据。
struct HighlightTarget<'a> {
    key: u64,
    tag: &'a str,
    label: &'a str,
    display_name: Option<&'a str>,
    semantic_id: Option<&'a str>,
    source_loc: &'a str,
    box_model: BoxModelMetrics,
}

/// 解析当前画布高亮目标：优先悬停节点（`state.hovered_tree_key` / `snapshot.hovered_node_key`），
/// 否则回退到当前选中节点（`snapshot.selected`）。
fn resolve_highlight_target<'a>(
    snapshot: &'a DevToolsSnapshot,
    state: &DevToolsState,
) -> Option<HighlightTarget<'a>> {
    let hovered_key = state.hovered_tree_key.or(snapshot.hovered_node_key);
    if let Some(key) = hovered_key {
        if let Some(selected) = snapshot.selected.as_ref() {
            if selected.key == key {
                return Some(HighlightTarget {
                    key: selected.key,
                    tag: selected.tag.as_str(),
                    label: selected.label.as_str(),
                    display_name: selected.display_name.as_deref(),
                    semantic_id: selected.semantic_id.as_deref(),
                    source_loc: selected.source_loc.as_str(),
                    box_model: selected.box_model,
                });
            }
        }
        if let Some(node) = snapshot.nodes.iter().find(|n| n.key == key) {
            return Some(HighlightTarget {
                key: node.key,
                tag: node.tag.as_str(),
                label: node.label.as_str(),
                display_name: node.display_name.as_deref(),
                semantic_id: node.semantic_id.as_deref(),
                source_loc: "",
                box_model: BoxModelMetrics::from_border_rect(
                    node.world_rect,
                    [0.0; 4],
                    [0.0; 4],
                    [0.0; 4],
                ),
            });
        }
    }

    snapshot.selected.as_ref().map(|selected| HighlightTarget {
        key: selected.key,
        tag: selected.tag.as_str(),
        label: selected.label.as_str(),
        display_name: selected.display_name.as_deref(),
        semantic_id: selected.semantic_id.as_deref(),
        source_loc: selected.source_loc.as_str(),
        box_model: selected.box_model,
    })
}

/// 在画布上发射四层盒模型非重叠色带、线框与视口钳制浮动标签标牌。
fn emit_box_model_highlight<F>(
    target: &HighlightTarget<'_>,
    viewport: Vec2,
    out: &mut WidgetOutput,
    shaper: &mut F,
) where
    F: FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>,
{
    let bm = target.box_model;
    let z_fill = DEVTOOLS_HIGHLIGHT_Z_BASE + 10;
    let z_line = DEVTOOLS_HIGHLIGHT_Z_BASE + 18;
    let z_tip = DEVTOOLS_HIGHLIGHT_Z_BASE + 30;

    push_rgba_ring(
        &mut out.primitives,
        bm.margin_rect,
        bm.border_rect,
        MARGIN_FILL_RGBA,
        z_fill,
    );
    push_rgba_ring(
        &mut out.primitives,
        bm.border_rect,
        bm.padding_rect,
        BORDER_FILL_RGBA,
        z_fill + 1,
    );
    push_rgba_ring(
        &mut out.primitives,
        bm.padding_rect,
        bm.content_rect,
        PADDING_FILL_RGBA,
        z_fill + 2,
    );
    if bm.content_rect.size.x > 0.0 && bm.content_rect.size.y > 0.0 {
        push_rgba_rect(
            &mut out.primitives,
            bm.content_rect,
            CONTENT_FILL_RGBA,
            0.0,
            z_fill + 3,
        );
    }

    if bm.margin_rect != bm.border_rect {
        push_rgba_outline(
            &mut out.primitives,
            bm.margin_rect,
            MARGIN_BORDER_RGBA,
            1.0,
            z_line,
        );
    }
    if bm.border_rect.size.x > 0.0 && bm.border_rect.size.y > 0.0 {
        push_rgba_outline(
            &mut out.primitives,
            bm.border_rect,
            BORDER_BORDER_RGBA,
            1.0,
            z_line + 1,
        );
    }
    if bm.padding_rect != bm.border_rect
        && bm.padding_rect.size.x > 0.0
        && bm.padding_rect.size.y > 0.0
    {
        push_rgba_outline(
            &mut out.primitives,
            bm.padding_rect,
            PADDING_BORDER_RGBA,
            1.0,
            z_line + 2,
        );
    }
    if bm.content_rect.size.x > 0.0 && bm.content_rect.size.y > 0.0 {
        push_rgba_outline(
            &mut out.primitives,
            bm.content_rect,
            CONTENT_BORDER_RGBA,
            1.0,
            z_line + 3,
        );
    }

    let display = target.display_name.map(str::trim).filter(|s| !s.is_empty());
    let semantic = target.semantic_id.map(str::trim).filter(|s| !s.is_empty());
    let identity = if let Some(name) = display {
        let short_name: String = name.chars().take(20).collect();
        if let Some(sem) = semantic {
            let short_sem: String = sem.chars().take(18).collect();
            format!("{short_name} <{}> #{short_sem}", target.tag)
        } else {
            format!("{short_name} <{}>", target.tag)
        }
    } else if let Some(sem) = semantic {
        let short_sem: String = sem.chars().take(20).collect();
        format!("<{}> #{short_sem}", target.tag)
    } else if !target.label.is_empty() {
        let short_name: String = target.label.chars().take(20).collect();
        format!("{} \"{}\"", target.tag, short_name)
    } else {
        format!("{}#{:x}", target.tag, target.key & 0xFFFF)
    };
    let size_text = format!(
        "{identity}  {:.0}x{:.0}",
        bm.border_rect.size.x, bm.border_rect.size.y
    );
    let label = if target.source_loc.is_empty() {
        size_text
    } else {
        let short_loc = shorten_source_loc(target.source_loc);
        format!("{size_text}  {short_loc}")
    };

    let tip_h = 22.0;
    let est_w = (label.len() as f32 * 6.5 + 16.0).clamp(84.0, (viewport.x - 8.0).max(84.0));
    let anchor = if bm.margin_rect.size.x > 0.0 || bm.margin_rect.size.y > 0.0 {
        bm.margin_rect
    } else {
        bm.border_rect
    };
    let max_x = (viewport.x - est_w - 4.0).max(4.0);
    let max_y = (viewport.y - tip_h - 4.0).max(4.0);
    let tip_x = anchor.origin.x.clamp(4.0, max_x);
    let preferred_y = anchor.origin.y - tip_h - 4.0;
    let tip_y = if preferred_y >= 4.0 {
        preferred_y.min(max_y)
    } else {
        (anchor.max().y + 4.0).clamp(4.0, max_y)
    };
    let tip_rect = Rect::new(tip_x, tip_y, est_w, tip_h);

    out.primitives.push(outlined(
        tip_rect,
        4.0,
        Token::HUD_BG,
        Token::OUTLINE_STRONG,
        1.0,
        4.0,
        z_tip,
    ));
    let text_rect = Rect::new(
        tip_rect.origin.x + 6.0,
        tip_rect.origin.y,
        (tip_rect.size.x - 12.0).max(0.0),
        tip_rect.size.y,
    );
    if text_rect.size.x > 2.0 {
        let quads = shaper(&label, text_rect, 11.0, 500, AlignX::Left, AlignY::Middle);
        emit_glyphs(
            &quads,
            Token::HUD_TEXT,
            z_tip + 2,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
}

/// 发射抽屉边缘缩放手柄及其视觉指示条（`Undocked` 模式下跳过）。
fn emit_resize_handle(
    layout: &DevToolsPanelLayout,
    state: &DevToolsState,
    z: u16,
    out: &mut WidgetOutput,
) {
    let rect = layout.resize_handle_rect;
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 || state.dock == DevToolsDockSide::Undocked {
        return;
    }
    let bar_token = if state.resizing {
        Token::PRIMARY
    } else {
        Token::DIVIDER
    };
    let (visual_rect, cursor) = match state.dock {
        DevToolsDockSide::Right => (
            Rect::new(
                rect.origin.x,
                rect.origin.y,
                2.0_f32.min(rect.size.x),
                rect.size.y,
            ),
            CursorKind::ResizeEastWest,
        ),
        DevToolsDockSide::Left => {
            let w = 2.0_f32.min(rect.size.x);
            (
                Rect::new(rect.max().x - w, rect.origin.y, w, rect.size.y),
                CursorKind::ResizeEastWest,
            )
        }
        DevToolsDockSide::Bottom => (
            Rect::new(
                rect.origin.x,
                rect.origin.y,
                rect.size.x,
                2.0_f32.min(rect.size.y),
            ),
            CursorKind::ResizeNorthSouth,
        ),
        DevToolsDockSide::Undocked => return,
    };
    out.primitives.push(surface(visual_rect, 0.0, bar_token, z));
    out.sub_hits.push(
        HitRegion::new(
            devtools_resize_handle_key(),
            DEBUG_LAYER,
            u32::from(z),
            rect,
        )
        .with_cursor(cursor),
    );
}

/// 向 `WidgetOutput::icons` 发射一枚按光学尺寸居中的 `FluentIcon` 延迟绘制指令。
pub(super) fn push_fluent_icon(
    out: &mut WidgetOutput,
    icon: FluentIcon,
    container_rect: Rect,
    optical_size: f32,
    color: Token,
    z: u16,
) {
    out.icons.push(IconDrawCommand::centered(
        IconSource::fluent(icon),
        container_rect,
        optical_size,
        IconRenderOptions::new(color).with_z(z),
    ));
}

/// 返回停靠方向对应的 Fluent 2 图标。
const fn dock_side_icon(side: DevToolsDockSide) -> FluentIcon {
    match side {
        DevToolsDockSide::Right => FluentIcon::PanelRight,
        DevToolsDockSide::Bottom => FluentIcon::PanelBottom,
        DevToolsDockSide::Left => FluentIcon::PanelLeft,
        DevToolsDockSide::Undocked => FluentIcon::Window,
    }
}

/// 发射一枚无边框 Fluent 2 Subtle 风格图标按钮，并注册热区与 Tooltip 锚点。
#[expect(clippy::too_many_arguments)]
fn emit_toolbar_icon_button(
    key: u64,
    rect: Rect,
    icon: FluentIcon,
    icon_size: f32,
    active: bool,
    menu_open: bool,
    hovered: bool,
    tooltip: &'static str,
    z_bg: u16,
    z_icon: u16,
    out: &mut WidgetOutput,
    tooltip_targets: &mut Vec<(u64, Rect, &'static str)>,
) {
    let icon_color = if active {
        out.primitives
            .push(surface(rect, 4.0, Token::PRIMARY_SOFT, z_bg + 2));
        Token::PRIMARY
    } else if menu_open || hovered {
        out.primitives
            .push(surface(rect, 4.0, Token::CONTROL_HOVER, z_bg + 2));
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    push_fluent_icon(out, icon, rect, icon_size, icon_color, z_icon);
    out.sub_hits.push(
        HitRegion::new(key, DEBUG_LAYER, u32::from(z_icon + 1), rect)
            .with_cursor(CursorKind::Pointer),
    );
    tooltip_targets.push((key, rect, tooltip));
}

/// 发射 Fluent 2 风格顶部工具栏（左侧 Pick + 顶层面板 Tab，右侧 Subtle 工具图标组 + Close）。
///
/// 返回 `(dock_btn_rect, target_btn_rect)` 供后续在顶层定位下拉菜单。
#[expect(clippy::too_many_arguments)]
fn emit_toolbar(
    toolbar_rect: &Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
    tooltip_targets: &mut Vec<(u64, Rect, &'static str)>,
) -> (Rect, Rect) {
    if toolbar_rect.size.x <= 2.0 || toolbar_rect.size.y <= 2.0 {
        return (Rect::ZERO, Rect::ZERO);
    }

    // 顶栏底板（SURFACE_RAISED）与底边 1px 分隔线。
    out.primitives
        .push(surface(*toolbar_rect, 0.0, Token::SURFACE_RAISED, z_bg));
    out.primitives.push(surface(
        Rect::new(
            toolbar_rect.origin.x,
            toolbar_rect.max().y - 1.0,
            toolbar_rect.size.x,
            1.0,
        ),
        0.0,
        Token::DIVIDER,
        z_bg + 1,
    ));

    let strings = DevToolsStrings::for_locale(state.locale);
    let ultra_narrow = toolbar_rect.size.x < 280.0;
    let pad_x = if ultra_narrow { 4.0 } else { 6.0 };
    let gap = if ultra_narrow { 2.0 } else { 3.0 };
    let icon_btn_w = if ultra_narrow { 22.0 } else { 26.0 };
    let icon_btn_h = (toolbar_rect.size.y - 10.0).clamp(20.0, 26.0);
    let btn_y = toolbar_rect.origin.y + (toolbar_rect.size.y - icon_btn_h) * 0.5;
    let is_hovered = |key: u64| state.hovered_key == Some(key);

    // ── 右侧工具图标组（自右向左紧凑排布，确保窄宽 240px 下零重叠、零丢弃） ──
    let mut right_cursor = toolbar_rect.max().x - pad_x;

    // 1. Close 关闭按钮（无边框 Subtle 图标按钮）。
    let close_rect = Rect::new(
        (right_cursor - icon_btn_w).max(toolbar_rect.origin.x),
        btn_y,
        icon_btn_w,
        icon_btn_h,
    );
    emit_toolbar_icon_button(
        devtools_close_button_key(),
        close_rect,
        FluentIcon::Close,
        14.0,
        false,
        false,
        is_hovered(devtools_close_button_key()),
        strings.tooltip_close,
        z_bg,
        z_text,
        out,
        tooltip_targets,
    );
    right_cursor = close_rect.origin.x - gap;

    // 2. Dock 停靠菜单按钮（当前停靠方向图标 + 小号 ChevronDown，彻底移除 ASCII " v"）。
    let show_dock_chevron = !ultra_narrow;
    let dock_w = if show_dock_chevron { 34.0 } else { 24.0 };
    let dock_btn_rect = Rect::new(
        (right_cursor - dock_w).max(toolbar_rect.origin.x),
        btn_y,
        dock_w,
        icon_btn_h,
    );
    let dock_key = devtools_dock_toggle_key();
    let dock_hovered = is_hovered(dock_key);
    let dock_fg = if state.dock_menu_open || dock_hovered {
        out.primitives
            .push(surface(dock_btn_rect, 4.0, Token::CONTROL_HOVER, z_bg + 2));
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    if show_dock_chevron {
        let main_icon_rect = Rect::new(
            dock_btn_rect.origin.x + 3.0,
            dock_btn_rect.origin.y,
            16.0,
            dock_btn_rect.size.y,
        );
        let chev_rect = Rect::new(
            dock_btn_rect.max().x - 13.0,
            dock_btn_rect.origin.y,
            11.0,
            dock_btn_rect.size.y,
        );
        push_fluent_icon(
            out,
            dock_side_icon(state.dock),
            main_icon_rect,
            14.0,
            dock_fg,
            z_text,
        );
        push_fluent_icon(
            out,
            FluentIcon::ChevronDown,
            chev_rect,
            10.0,
            dock_fg,
            z_text,
        );
    } else {
        push_fluent_icon(
            out,
            dock_side_icon(state.dock),
            dock_btn_rect,
            14.0,
            dock_fg,
            z_text,
        );
    }
    out.sub_hits.push(
        HitRegion::new(dock_key, DEBUG_LAYER, u32::from(z_text + 1), dock_btn_rect)
            .with_cursor(CursorKind::Pointer),
    );
    tooltip_targets.push((dock_key, dock_btn_rect, strings.tooltip_dock));
    right_cursor = dock_btn_rect.origin.x - gap;

    // 3. 多窗口 Target Window 按钮（窄态紧凑图标，宽态图标 + 短标签 + ChevronDown）。
    let show_target_selector =
        state.target_windows.len() > 1 || state.dock == DevToolsDockSide::Undocked;
    let mut target_btn_rect = Rect::ZERO;
    if show_target_selector {
        let target_key = devtools_target_window_button_key();
        let target_hovered = is_hovered(target_key);
        let wide_target = toolbar_rect.size.x >= 480.0;
        let target_label = if let Some(win) = state.active_target_window() {
            truncate_ascii_or_chars(&win.title, 12)
        } else {
            strings.target_window.to_owned()
        };
        let target_w = if wide_target {
            (target_label.chars().count() as f32 * 6.4 + 34.0).clamp(72.0, 142.0)
        } else if ultra_narrow {
            22.0
        } else {
            32.0
        };
        target_btn_rect = Rect::new(
            (right_cursor - target_w).max(toolbar_rect.origin.x),
            btn_y,
            target_w,
            icon_btn_h,
        );
        let target_fg = if state.target_menu_open || target_hovered {
            out.primitives.push(surface(
                target_btn_rect,
                4.0,
                Token::CONTROL_HOVER,
                z_bg + 2,
            ));
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        if wide_target {
            let icon_rect = Rect::new(
                target_btn_rect.origin.x + 5.0,
                target_btn_rect.origin.y,
                14.0,
                target_btn_rect.size.y,
            );
            let chev_rect = Rect::new(
                target_btn_rect.max().x - 14.0,
                target_btn_rect.origin.y,
                10.0,
                target_btn_rect.size.y,
            );
            let label_rect = Rect::new(
                icon_rect.max().x + 4.0,
                target_btn_rect.origin.y,
                (chev_rect.origin.x - icon_rect.max().x - 6.0).max(0.0),
                target_btn_rect.size.y,
            );
            push_fluent_icon(out, FluentIcon::Window, icon_rect, 13.0, target_fg, z_text);
            emitter.push_plain(
                out,
                &target_label,
                label_rect,
                11.0,
                500,
                AlignX::Left,
                AlignY::Middle,
                target_fg,
                z_text,
            );
            push_fluent_icon(
                out,
                FluentIcon::ChevronDown,
                chev_rect,
                10.0,
                target_fg,
                z_text,
            );
        } else if ultra_narrow {
            push_fluent_icon(
                out,
                FluentIcon::Window,
                target_btn_rect,
                14.0,
                target_fg,
                z_text,
            );
        } else {
            let icon_rect = Rect::new(
                target_btn_rect.origin.x + 3.0,
                target_btn_rect.origin.y,
                15.0,
                target_btn_rect.size.y,
            );
            let chev_rect = Rect::new(
                target_btn_rect.max().x - 12.0,
                target_btn_rect.origin.y,
                10.0,
                target_btn_rect.size.y,
            );
            push_fluent_icon(out, FluentIcon::Window, icon_rect, 14.0, target_fg, z_text);
            push_fluent_icon(
                out,
                FluentIcon::ChevronDown,
                chev_rect,
                10.0,
                target_fg,
                z_text,
            );
        }
        out.sub_hits.push(
            HitRegion::new(
                target_key,
                DEBUG_LAYER,
                u32::from(z_text + 1),
                target_btn_rect,
            )
            .with_cursor(CursorKind::Pointer),
        );
        tooltip_targets.push((target_key, target_btn_rect, strings.tooltip_target_window));
        right_cursor = target_btn_rect.origin.x - gap;
    }

    // 4. 仅在 Elements 面板下显示：竖向细分隔线 + 几何体检（带违规红点）+ 盒模型切换。
    if state.active_panel == DevToolsPanel::Elements {
        let div_margin = if ultra_narrow { 2.0 } else { 3.0 };
        let div_x = right_cursor - div_margin;
        let div_h = 14.0_f32.min(icon_btn_h);
        let div_y = toolbar_rect.origin.y + (toolbar_rect.size.y - div_h) * 0.5;
        out.primitives.push(surface(
            Rect::new(div_x, div_y, 1.0, div_h),
            0.0,
            Token::DIVIDER,
            z_bg + 2,
        ));
        right_cursor = div_x - div_margin;

        // Health / Audit 几何体检切换按钮。
        let health_key = devtools_toggle_violations_key();
        let health_rect = Rect::new(
            (right_cursor - icon_btn_w).max(toolbar_rect.origin.x),
            btn_y,
            icon_btn_w,
            icon_btn_h,
        );
        emit_toolbar_icon_button(
            health_key,
            health_rect,
            FluentIcon::Shield,
            15.0,
            state.show_violations,
            false,
            is_hovered(health_key),
            strings.tooltip_health,
            z_bg,
            z_text,
            out,
            tooltip_targets,
        );
        if !snapshot.violations.is_empty() {
            let dot = Rect::new(
                health_rect.max().x - 7.0,
                health_rect.origin.y + 2.0,
                6.0,
                6.0,
            );
            out.primitives
                .push(surface(dot, 3.0, Token::ERROR, z_text + 1));
        }
        right_cursor = health_rect.origin.x - gap;

        // Box Model 盒模型高亮切换按钮。
        let box_key = devtools_toggle_box_model_key();
        let box_rect = Rect::new(
            (right_cursor - icon_btn_w).max(toolbar_rect.origin.x),
            btn_y,
            icon_btn_w,
            icon_btn_h,
        );
        emit_toolbar_icon_button(
            box_key,
            box_rect,
            FluentIcon::Layers,
            15.0,
            state.show_box_model,
            false,
            is_hovered(box_key),
            strings.tooltip_box_model,
            z_bg,
            z_text,
            out,
            tooltip_targets,
        );
        right_cursor = box_rect.origin.x - gap;
    }

    // 5. 瞬态 Copied 提示胶囊（紧凑柔和主色，有足够弹性空间时显示）。
    if let Some((msg, ttl)) = state.copy_feedback.as_ref()
        && *ttl > 0
        && !msg.is_empty()
    {
        let pill_w = (msg.chars().count() as f32 * 6.8 + 14.0).clamp(44.0, 88.0);
        let pill_x = right_cursor - pill_w;
        if pill_x > toolbar_rect.origin.x + pad_x + 150.0 {
            let pill_h = (icon_btn_h - 4.0).max(16.0);
            let pill_y = toolbar_rect.origin.y + (toolbar_rect.size.y - pill_h) * 0.5;
            let pill_rect = Rect::new(pill_x, pill_y, pill_w, pill_h);
            out.primitives
                .push(surface(pill_rect, 4.0, Token::PRIMARY_SOFT, z_bg + 2));
            emitter.push_plain(
                out,
                msg,
                pill_rect,
                10.5,
                600,
                AlignX::Center,
                AlignY::Middle,
                Token::PRIMARY,
                z_text,
            );
            right_cursor = pill_rect.origin.x - gap;
        }
    }

    // ── 左侧主导航区：Pick 拾取按钮 + 竖分隔线 + 顶层面板 Tab（Elements / Performance） ──
    let left_limit = right_cursor.max(toolbar_rect.origin.x + pad_x);
    let mut cur_x = toolbar_rect.origin.x + pad_x;

    // 1. Pick 拾取图标按钮（FluentIcon::Inspect）。
    let pick_key = devtools_pick_button_key();
    let pick_rect = Rect::new(cur_x, btn_y, icon_btn_w, icon_btn_h);
    emit_toolbar_icon_button(
        pick_key,
        pick_rect,
        FluentIcon::Inspect,
        15.0,
        state.pick_mode,
        false,
        is_hovered(pick_key),
        strings.tooltip_pick,
        z_bg,
        z_text,
        out,
        tooltip_targets,
    );
    cur_x = pick_rect.max().x;

    // 2. 竖向细分隔线（1px × 16px）。
    let sep_pad = if ultra_narrow { 2.0 } else { 4.0 };
    if cur_x + sep_pad * 2.0 + 1.0 < left_limit {
        let sep_h = 16.0_f32.min(icon_btn_h);
        let sep_y = toolbar_rect.origin.y + (toolbar_rect.size.y - sep_h) * 0.5;
        out.primitives.push(surface(
            Rect::new(cur_x + sep_pad, sep_y, 1.0, sep_h),
            0.0,
            Token::DIVIDER,
            z_bg + 2,
        ));
        cur_x += sep_pad * 2.0 + 1.0;
    }

    // 3. Chrome / Fluent 2 无边框顶层面板 Tab（极窄 < 300px 自动省略图标，确保双 Tab 永不截断/丢弃）。
    let show_tab_icons = toolbar_rect.size.x >= 360.0;
    let tab_gap = 2.0;
    let avail_tabs = (left_limit - cur_x).max(0.0);
    let tab_count = DevToolsPanel::ALL.len();
    let desired_widths: Vec<f32> = DevToolsPanel::ALL
        .iter()
        .map(|panel| {
            let label = panel.localized_label(strings);
            let text_w = label.chars().count() as f32 * 6.8;
            if show_tab_icons {
                (text_w + 34.0).clamp(64.0, 118.0)
            } else {
                (text_w + 14.0).clamp(40.0, 82.0)
            }
        })
        .collect();
    let total_desired: f32 =
        desired_widths.iter().sum::<f32>() + tab_gap * (tab_count.saturating_sub(1)) as f32;
    let uniform_cap = if tab_count > 0 {
        ((avail_tabs - tab_gap * (tab_count.saturating_sub(1)) as f32) / tab_count as f32).max(20.0)
    } else {
        0.0
    };

    for (idx, panel) in DevToolsPanel::ALL.iter().copied().enumerate() {
        let label = panel.localized_label(strings);
        let desired_w = desired_widths[idx];
        let tab_w = if total_desired > avail_tabs {
            desired_w.min(uniform_cap)
        } else {
            desired_w
        }
        .min((left_limit - cur_x).max(0.0));
        if tab_w < 16.0 {
            break;
        }
        let tab_key = devtools_panel_tab_key(panel);
        let tab_rect = Rect::new(
            cur_x,
            toolbar_rect.origin.y + 1.0,
            tab_w,
            (toolbar_rect.size.y - 2.0).max(0.0),
        );
        let active = state.active_panel == panel;
        let hovered = is_hovered(tab_key);

        if hovered && !active {
            out.primitives.push(surface(
                Rect::new(tab_rect.origin.x, btn_y, tab_w, icon_btn_h),
                4.0,
                Token::CONTROL_HOVER,
                z_bg + 2,
            ));
        }
        if active {
            out.primitives.push(surface(
                Rect::new(
                    tab_rect.origin.x + 4.0,
                    toolbar_rect.max().y - 2.5,
                    (tab_w - 8.0).max(4.0),
                    2.0,
                ),
                1.0,
                Token::PRIMARY,
                z_bg + 3,
            ));
        }

        let text_color = if active || hovered {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        let icon_color = if active {
            Token::PRIMARY
        } else if hovered {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        let tab_icon = match panel {
            DevToolsPanel::Elements => FluentIcon::Code,
            DevToolsPanel::Console => FluentIcon::Terminal,
            DevToolsPanel::Performance => FluentIcon::Pulse,
        };

        if show_tab_icons && tab_w >= 54.0 {
            let icon_rect = Rect::new(
                tab_rect.origin.x + 8.0,
                tab_rect.origin.y,
                14.0,
                tab_rect.size.y,
            );
            let label_rect = Rect::new(
                icon_rect.max().x + 5.0,
                tab_rect.origin.y,
                (tab_rect.max().x - icon_rect.max().x - 10.0).max(0.0),
                tab_rect.size.y,
            );
            push_fluent_icon(out, tab_icon, icon_rect, 14.0, icon_color, z_text);
            emitter.push_plain(
                out,
                label,
                label_rect,
                11.5,
                if active { 600 } else { 500 },
                AlignX::Left,
                AlignY::Middle,
                text_color,
                z_text,
            );
        } else {
            emitter.push_plain(
                out,
                label,
                tab_rect,
                11.0,
                if active { 600 } else { 500 },
                AlignX::Center,
                AlignY::Middle,
                text_color,
                z_text,
            );
        }

        if panel == DevToolsPanel::Console {
            let unread_err = snapshot.console_stats.unread_error_count;
            let unread_warn = snapshot.console_stats.unread_warn_count;
            let badge_count = if unread_err > 0 {
                unread_err
            } else {
                unread_warn
            };
            if badge_count > 0 {
                let badge_fill = if unread_err > 0 {
                    Token::ERROR
                } else {
                    Token::WARNING
                };
                if toolbar_rect.size.x < 280.0 || tab_w < 54.0 {
                    let dot_rect = Rect::new(
                        (tab_rect.max().x - 8.0).max(tab_rect.origin.x),
                        tab_rect.origin.y + 4.0,
                        6.0,
                        6.0,
                    );
                    out.primitives
                        .push(surface(dot_rect, 3.0, badge_fill, z_text + 1));
                } else {
                    let badge_text = if badge_count > 99 {
                        "99+".to_owned()
                    } else {
                        badge_count.to_string()
                    };
                    let bw = (badge_text.len() as f32 * 5.8 + 8.0).clamp(16.0, 28.0);
                    let bh = 14.0;
                    let badge_rect = Rect::new(
                        (tab_rect.max().x - bw - 3.0).max(tab_rect.origin.x),
                        tab_rect.origin.y + (tab_rect.size.y - bh) * 0.5,
                        bw,
                        bh,
                    );
                    out.primitives
                        .push(surface(badge_rect, bh * 0.5, badge_fill, z_text));
                    emitter.push_plain(
                        out,
                        &badge_text,
                        badge_rect,
                        9.5,
                        700,
                        AlignX::Center,
                        AlignY::Middle,
                        Token::SURFACE,
                        z_text + 1,
                    );
                }
            }
        }
        out.sub_hits.push(
            HitRegion::new(tab_key, DEBUG_LAYER, u32::from(z_text + 1), tab_rect)
                .with_cursor(CursorKind::Pointer),
        );
        cur_x += tab_w + tab_gap;
    }

    (dock_btn_rect, target_btn_rect)
}

/// 发射工具栏停靠模式下拉菜单（Undock / Left / Bottom / Right，使用主题语义 Token 与矢量图标）。
fn emit_dock_dropdown_menu(
    state: &DevToolsState,
    anchor: Vec2,
    viewport: Vec2,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    let strings = DevToolsStrings::for_locale(state.locale);
    let items: Vec<(u64, String, bool, Option<FluentIcon>)> = DevToolsDockSide::ALL
        .iter()
        .copied()
        .map(|side| {
            let active = state.dock == side;
            (
                devtools_dock_option_key(side),
                side.menu_label(strings).to_owned(),
                active,
                Some(dock_side_icon(side)),
            )
        })
        .collect();
    emit_toolbar_dropdown_list(
        devtools_dock_menu_key(),
        &items,
        state.hovered_key,
        anchor,
        viewport,
        z_menu,
        out,
        emitter,
    );
}

/// 发射多窗口目标选择器下拉菜单（使用主题语义 Token 与矢量图标）。
fn emit_target_window_dropdown_menu(
    state: &DevToolsState,
    anchor: Vec2,
    viewport: Vec2,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    let strings = DevToolsStrings::for_locale(state.locale);
    let active_id = state.active_target_window().map(|w| w.id);
    let items: Vec<(u64, String, bool, Option<FluentIcon>)> = state
        .target_windows
        .iter()
        .enumerate()
        .map(|(idx, win)| {
            let selected = active_id == Some(win.id);
            let mut suffix = String::new();
            if win.is_active {
                suffix.push_str(&format!(" [{}]", strings.target_active_tag));
            }
            if win.is_ghost {
                suffix.push_str(&format!(" [{}]", strings.target_ghost_tag));
            }
            (
                devtools_target_window_item_key(idx),
                format!("{}{suffix}", win.title),
                selected,
                Some(FluentIcon::Window),
            )
        })
        .collect();
    emit_toolbar_dropdown_list(
        devtools_target_window_menu_key(),
        &items,
        state.hovered_key,
        anchor,
        viewport,
        z_menu,
        out,
        emitter,
    );
}

/// 通用 Fluent 2 工具栏下拉菜单发射器（自动适配明暗主题与视口边界夹紧）。
#[expect(clippy::too_many_arguments)]
fn emit_toolbar_dropdown_list(
    bg_key: u64,
    items: &[(u64, String, bool, Option<FluentIcon>)],
    hovered_key: Option<u64>,
    anchor: Vec2,
    viewport: Vec2,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    if items.is_empty() {
        return;
    }
    let vw = if viewport.x.is_finite() {
        viewport.x.max(120.0)
    } else {
        800.0
    };
    let vh = if viewport.y.is_finite() {
        viewport.y.max(80.0)
    } else {
        600.0
    };
    let max_chars = items
        .iter()
        .map(|(_, label, _, _)| label.chars().count())
        .max()
        .unwrap_or(14);
    let menu_w = (max_chars as f32 * 7.2 + 58.0)
        .clamp(184.0, 292.0)
        .min((vw - 8.0).max(120.0));
    let menu_h = DROPDOWN_PAD_Y * 2.0 + (items.len() as f32) * DROPDOWN_ITEM_H;
    let max_x = (vw - menu_w - 4.0).max(4.0);
    let max_y = (vh - menu_h - 4.0).max(4.0);
    let ax = if anchor.x.is_finite() { anchor.x } else { 4.0 };
    let ay = if anchor.y.is_finite() { anchor.y } else { 4.0 };
    let menu_rect = Rect::new(ax.clamp(4.0, max_x), ay.clamp(4.0, max_y), menu_w, menu_h);

    out.primitives.push(outlined(
        menu_rect,
        6.0,
        Token::OVERLAY_BG,
        Token::CARD_BORDER,
        1.0,
        8.0,
        z_menu,
    ));
    out.sub_hits.push(
        HitRegion::new(bg_key, DEBUG_LAYER, u32::from(z_menu), menu_rect)
            .with_cursor(CursorKind::Default),
    );

    let mut cur_y = menu_rect.origin.y + DROPDOWN_PAD_Y;
    for (item_key, label, active, icon) in items {
        let item_rect = Rect::new(
            menu_rect.origin.x + 4.0,
            cur_y,
            (menu_rect.size.x - 8.0).max(0.0),
            DROPDOWN_ITEM_H,
        );
        if hovered_key == Some(*item_key) {
            out.primitives
                .push(surface(item_rect, 4.0, Token::HOVER, z_menu + 2));
        }

        // 左侧选中勾选列（FluentIcon::Check）。
        let check_rect = Rect::new(
            item_rect.origin.x + 6.0,
            item_rect.origin.y,
            14.0,
            DROPDOWN_ITEM_H,
        );
        if *active {
            push_fluent_icon(
                out,
                FluentIcon::Check,
                check_rect,
                13.0,
                Token::PRIMARY,
                z_menu + 4,
            );
        }

        let mut text_x = check_rect.max().x + 6.0;
        if let Some(leading_icon) = *icon {
            let icon_rect = Rect::new(text_x, item_rect.origin.y, 16.0, DROPDOWN_ITEM_H);
            push_fluent_icon(
                out,
                leading_icon,
                icon_rect,
                14.0,
                if *active {
                    Token::PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                },
                z_menu + 4,
            );
            text_x = icon_rect.max().x + 6.0;
        }

        emitter.push_plain(
            out,
            label,
            Rect::new(
                text_x,
                item_rect.origin.y,
                (item_rect.max().x - text_x - 8.0).max(0.0),
                item_rect.size.y,
            ),
            11.5,
            if *active { 600 } else { 400 },
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_menu + 4,
        );
        out.sub_hits.push(
            HitRegion::new(*item_key, DEBUG_LAYER, u32::from(z_menu + 4), item_rect)
                .with_cursor(CursorKind::Pointer),
        );
        cur_y += DROPDOWN_ITEM_H;
    }
}

/// 发射轻量 Fluent 2 浮动 Tooltip（鼠标穿透，自动夹紧至面板边界内）。
fn emit_devtools_tooltip(
    anchor_rect: Rect,
    label: &str,
    bounds: Rect,
    z_tip: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    if label.is_empty() || anchor_rect.size.x <= 0.0 || anchor_rect.size.y <= 0.0 {
        return;
    }
    let char_w = label
        .chars()
        .map(|c| if c.is_ascii() { 6.6 } else { 11.5 })
        .sum::<f32>();
    let tip_w = (char_w + 16.0)
        .clamp(48.0, 240.0)
        .min((bounds.size.x - 8.0).max(48.0));
    let tip_h = 24.0;
    let min_x = bounds.origin.x + 4.0;
    let max_x = (bounds.max().x - tip_w - 4.0).max(min_x);
    let min_y = bounds.origin.y + 4.0;
    let max_y = (bounds.max().y - tip_h - 4.0).max(min_y);
    let raw_x = anchor_rect.center().x - tip_w * 0.5;
    let raw_y = anchor_rect.max().y + 4.0;
    let tip_rect = Rect::new(
        raw_x.clamp(min_x, max_x),
        raw_y.clamp(min_y, max_y),
        tip_w,
        tip_h,
    );

    out.primitives.push(outlined(
        tip_rect,
        4.0,
        Token::OVERLAY_BG,
        Token::CARD_BORDER,
        1.0,
        4.0,
        z_tip,
    ));
    emitter.push_plain(
        out,
        label,
        tip_rect,
        11.5,
        400,
        AlignX::Center,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_tip + 2,
    );
}

/// 发射 Fluent 2 内联搜索过滤栏（前置搜索图标 + 聚焦底边强调线 + Subtle 上/下/清除图标按钮）。
#[expect(clippy::too_many_arguments)]
fn emit_search_bar(
    search_rect: &Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
    tooltip_targets: &mut Vec<(u64, Rect, &'static str)>,
) {
    if search_rect.size.x <= 4.0 || search_rect.size.y <= 4.0 {
        return;
    }
    out.primitives
        .push(surface(*search_rect, 0.0, Token::SURFACE, z_bg));
    out.primitives.push(surface(
        Rect::new(
            search_rect.origin.x,
            search_rect.max().y - 1.0,
            search_rect.size.x,
            1.0,
        ),
        0.0,
        Token::DIVIDER,
        z_bg + 1,
    ));

    let pad_x = 8.0;
    let pad_y = 4.0;
    let input_rect = Rect::new(
        search_rect.origin.x + pad_x,
        search_rect.origin.y + pad_y,
        (search_rect.size.x - pad_x * 2.0).max(0.0),
        (search_rect.size.y - pad_y * 2.0).max(0.0),
    );
    if input_rect.size.x <= 2.0 || input_rect.size.y <= 2.0 {
        return;
    }

    let input_hovered = matches!(
        state.hovered_key,
        Some(k)
            if k == devtools_search_box_key()
                || k == devtools_search_prev_key()
                || k == devtools_search_next_key()
                || k == devtools_search_clear_key()
    );
    let border_token = if state.search_focused || input_hovered {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CONTROL_STROKE_SUBTLE
    };
    out.primitives.push(outlined(
        input_rect,
        4.0,
        Token::INPUT_BG,
        border_token,
        1.0,
        0.0,
        z_bg + 2,
    ));
    if state.search_focused {
        // Fluent 2 聚焦态底部 2px 强调底线。
        out.primitives.push(surface(
            Rect::new(
                input_rect.origin.x + 2.0,
                input_rect.max().y - 2.0,
                (input_rect.size.x - 4.0).max(0.0),
                2.0,
            ),
            1.0,
            Token::PRIMARY,
            z_bg + 3,
        ));
    }

    // 左侧前置搜索图标（FluentIcon::Search）。
    let search_icon_rect = Rect::new(
        input_rect.origin.x + 6.0,
        input_rect.origin.y,
        14.0,
        input_rect.size.y,
    );
    push_fluent_icon(
        out,
        FluentIcon::Search,
        search_icon_rect,
        13.0,
        if state.search_focused {
            Token::PRIMARY
        } else {
            Token::TEXT_SECONDARY
        },
        z_text,
    );

    let strings = DevToolsStrings::for_locale(state.locale);
    let has_query = !state.search_query.trim().is_empty();
    let mut right_edge = input_rect.max().x - 3.0;
    if has_query && input_rect.size.x > 110.0 {
        let btn_size = 20.0_f32.min((input_rect.size.y - 2.0).max(16.0));
        let btn_y = input_rect.origin.y + (input_rect.size.y - btn_size) * 0.5;
        let is_hovered = |key: u64| state.hovered_key == Some(key);

        let search_buttons = [
            (
                devtools_search_clear_key(),
                FluentIcon::Close,
                strings.tooltip_search_clear,
            ),
            (
                devtools_search_next_key(),
                FluentIcon::ChevronDown,
                strings.tooltip_search_next,
            ),
            (
                devtools_search_prev_key(),
                FluentIcon::ChevronUp,
                strings.tooltip_search_prev,
            ),
        ];

        for (btn_key, icon, tip) in search_buttons {
            let btn_rect = Rect::new(right_edge - btn_size, btn_y, btn_size, btn_size);
            let hovered = is_hovered(btn_key);
            if hovered {
                out.primitives
                    .push(surface(btn_rect, 4.0, Token::CONTROL_HOVER, z_bg + 3));
            }
            push_fluent_icon(
                out,
                icon,
                btn_rect,
                12.0,
                if hovered {
                    Token::TEXT_PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                },
                z_text + 1,
            );
            out.sub_hits.push(
                HitRegion::new(btn_key, DEBUG_LAYER, u32::from(z_text + 2), btn_rect)
                    .with_cursor(CursorKind::Pointer),
            );
            tooltip_targets.push((btn_key, btn_rect, tip));
            right_edge = btn_rect.origin.x - 2.0;
        }
        right_edge -= 2.0;

        // 实时匹配计数（例如 "2/15" 或 "0/0"）。
        let match_count = state.matching_node_indices(&snapshot.nodes).len();
        let count_label = if match_count == 0 {
            "0/0".to_owned()
        } else {
            let cur = state.search_match_index.min(match_count - 1) + 1;
            format!("{cur}/{match_count}")
        };
        let count_w = (count_label.len() as f32 * 6.4 + 6.0).clamp(28.0, 52.0);
        if right_edge - count_w > search_icon_rect.max().x + 28.0 {
            let count_rect = Rect::new(
                right_edge - count_w,
                input_rect.origin.y,
                count_w,
                input_rect.size.y,
            );
            emitter.push_plain(
                out,
                &count_label,
                count_rect,
                10.5,
                500,
                AlignX::Right,
                AlignY::Middle,
                if match_count == 0 {
                    Token::ERROR
                } else {
                    Token::TEXT_SECONDARY
                },
                z_text + 1,
            );
            right_edge = count_rect.origin.x - 4.0;
        }
    }

    let (display_text, color) = if state.search_query.is_empty() {
        (strings.search_placeholder, Token::TEXT_SECONDARY)
    } else {
        (state.search_query.as_str(), Token::TEXT_PRIMARY)
    };
    let text_x = search_icon_rect.max().x + 4.0;
    let text_rect = Rect::new(
        text_x,
        input_rect.origin.y,
        (right_edge - text_x).max(0.0),
        input_rect.size.y,
    );
    emitter.push_plain(
        out,
        display_text,
        text_rect,
        11.0,
        400,
        AlignX::Left,
        AlignY::Middle,
        color,
        z_text,
    );

    out.sub_hits.push(
        HitRegion::new(
            devtools_search_box_key(),
            DEBUG_LAYER,
            u32::from(z_text),
            input_rect,
        )
        .with_cursor(CursorKind::Text),
    );
}

/// 发射 Elements 节点树区的虚拟化可见切片（所有行热区与展开箭头热区均带 `tree_rect` 裁剪）。
#[expect(clippy::too_many_arguments)]
fn emit_tree_pane(
    tree_rect: &Rect,
    visible_indices: &[usize],
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    content_height: f32,
    z_row: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    if tree_rect.size.x <= 2.0 || tree_rect.size.y <= 2.0 {
        return;
    }

    if visible_indices.is_empty() {
        let empty_msg = if state.search_query.trim().is_empty() {
            "No UI nodes"
        } else {
            "No matching nodes"
        };
        emitter.push_plain(
            out,
            empty_msg,
            *tree_rect,
            11.0,
            400,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        return;
    }

    let max_scroll = (content_height - tree_rect.size.y).max(0.0);
    let raw_scroll = state.tree_scroll.offset().y;
    let scroll_y = if raw_scroll.is_finite() {
        raw_scroll.clamp(0.0, max_scroll)
    } else {
        0.0
    };

    let first_idx = ((scroll_y - TREE_PADDING_Y).max(0.0) / TREE_ROW_HEIGHT).floor() as usize;
    let last_idx = (((scroll_y + tree_rect.size.y - TREE_PADDING_Y).max(0.0)) / TREE_ROW_HEIGHT)
        .ceil() as usize;
    let start = first_idx.min(visible_indices.len());
    let end = last_idx.min(visible_indices.len());
    let clip = ClipRect::new(*tree_rect);
    let search_active = !state.search_query.trim().is_empty();
    let strings = DevToolsStrings::for_locale(state.locale);

    for (offset, &node_idx) in visible_indices[start..end].iter().enumerate() {
        let node = &snapshot.nodes[node_idx];
        let idx = start + offset;
        let row_y = tree_rect.origin.y + TREE_PADDING_Y + (idx as f32) * TREE_ROW_HEIGHT - scroll_y;
        if row_y + TREE_ROW_HEIGHT <= tree_rect.origin.y || row_y >= tree_rect.max().y {
            continue;
        }
        let row_rect = Rect::new(tree_rect.origin.x, row_y, tree_rect.size.x, TREE_ROW_HEIGHT);

        let is_selected = state.selected_key == Some(node.key);
        let is_hovered =
            state.hovered_tree_key == Some(node.key) || snapshot.hovered_node_key == Some(node.key);
        let is_hidden_override = state.hidden_nodes.contains(&node.key);
        let has_override = state.has_any_override_for(node.key);

        if is_selected {
            out.primitives
                .push(surface(row_rect, 2.0, Token::SELECTION, z_row));
        } else if is_hovered {
            out.primitives
                .push(surface(row_rect, 2.0, Token::HOVER, z_row));
        }

        let indent = f32::from(node.depth.min(12)) * TREE_INDENT_STEP;
        let toggle_x = tree_rect.origin.x + 6.0 + indent;
        let toggle_size = 16.0;

        if node.has_children {
            let toggle_rect = Rect::new(
                toggle_x,
                row_y + (TREE_ROW_HEIGHT - toggle_size) * 0.5,
                toggle_size,
                toggle_size,
            );
            let arrow = if search_active || state.is_node_expanded(node) {
                "v"
            } else {
                ">"
            };
            let arrow_color = if is_selected {
                Token::ON_SELECTION
            } else {
                Token::TEXT_SECONDARY
            };
            emitter.push_plain(
                out,
                arrow,
                toggle_rect,
                10.0,
                600,
                AlignX::Center,
                AlignY::Middle,
                arrow_color,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_tree_toggle_key(node_idx),
                    DEBUG_LAYER,
                    u32::from(z_text + 2),
                    toggle_rect,
                )
                .with_cursor(CursorKind::Pointer)
                .with_clip(clip),
            );
        }

        // 右侧图元数徽标、违规红点与实时覆写琥珀橙圆点。
        let mut right_cursor = tree_rect.max().x - 6.0;
        if node.has_violation {
            let dot_size = 6.0;
            let dot_rect = Rect::new(
                right_cursor - dot_size,
                row_y + (TREE_ROW_HEIGHT - dot_size) * 0.5,
                dot_size,
                dot_size,
            );
            out.primitives
                .push(surface(dot_rect, 3.0, Token::ERROR, z_row + 2));
            right_cursor -= dot_size + 6.0;
        }
        if has_override {
            let dot_size = 6.0;
            let dot_rect = Rect::new(
                right_cursor - dot_size,
                row_y + (TREE_ROW_HEIGHT - dot_size) * 0.5,
                dot_size,
                dot_size,
            );
            push_rgba_rect(
                &mut out.primitives,
                dot_rect,
                OVERRIDE_DOT_RGBA,
                3.0,
                z_row + 2,
            );
            right_cursor -= dot_size + 6.0;
        }

        let badge_text = format!("{}p", node.primitive_count);
        let badge_w = (badge_text.len() as f32 * 6.0 + 10.0).clamp(24.0, 48.0);
        if right_cursor - badge_w > toggle_x + 48.0 {
            let badge_rect = Rect::new(
                right_cursor - badge_w,
                row_y + 4.0,
                badge_w,
                TREE_ROW_HEIGHT - 8.0,
            );
            out.primitives.push(surface(
                badge_rect,
                3.0,
                if is_selected {
                    Token::PRIMARY
                } else {
                    Token::SURFACE_RAISED
                },
                z_row + 1,
            ));
            emitter.push_plain(
                out,
                &badge_text,
                badge_rect,
                9.5,
                500,
                AlignX::Center,
                AlignY::Middle,
                if is_selected {
                    Token::ON_PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                },
                z_text,
            );
            right_cursor -= badge_w + 6.0;
        }

        let text_x = toggle_x + toggle_size + 2.0;
        let text_w = (right_cursor - text_x).max(0.0);
        if text_w > 8.0 {
            let base_label = format_tree_row_label(node);
            let forced_labels = state.forced_state_for(node.key).active_labels();
            let mut row_label = base_label;
            if is_hidden_override {
                row_label.push(' ');
                row_label.push_str(strings.hidden_badge);
            }
            if !forced_labels.is_empty() {
                row_label.push_str(" [");
                row_label.push_str(&forced_labels.join(" "));
                row_label.push(']');
            }
            let text_color = if is_selected {
                Token::ON_SELECTION
            } else if node.is_hidden || is_hidden_override {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            emitter.push_selectable(
                out,
                &row_label,
                Rect::new(text_x, row_y, text_w, TREE_ROW_HEIGHT),
                11.0,
                if is_selected { 600 } else { 400 },
                AlignX::Left,
                AlignY::Middle,
                text_color,
                z_text,
                DevToolsSpanSection::TreeRow,
                Some(&node.tag),
                Some(&row_label),
                false,
                Some(clip),
            );
        }

        out.sub_hits.push(
            HitRegion::new(
                devtools_tree_row_key(node_idx),
                DEBUG_LAYER,
                u32::from(z_row + 1),
                row_rect,
            )
            .with_cursor(CursorKind::Pointer)
            .with_clip(clip),
        );
    }
}

/// 格式化 Elements 树单行展示文本：优先本地化 `display_name` + `<Tag>` + `#semantic_id` + `WxH`，
/// 无语义元数据时优雅回退至原有 `Tag "label"  WxH` 格式。
fn format_tree_row_label(node: &DevToolsNodeItem) -> String {
    let w = node.world_rect.size.x.round() as i32;
    let h = node.world_rect.size.y.round() as i32;
    let display = node
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let semantic = node
        .semantic_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(name) = display {
        let short_name = truncate_ascii_or_chars(name, 24);
        if let Some(sem) = semantic {
            let short_sem = truncate_ascii_or_chars(sem, 20);
            return format!("{short_name} <{}> #{short_sem}  {w}x{h}", node.tag);
        }
        return format!("{short_name} <{}>  {w}x{h}", node.tag);
    }
    if let Some(sem) = semantic {
        let short_sem = truncate_ascii_or_chars(sem, 24);
        return format!("<{}> #{short_sem}  {w}x{h}", node.tag);
    }
    if node.label.is_empty() {
        format!("{}  {}x{}", node.tag, w, h)
    } else {
        let short = truncate_ascii_or_chars(&node.label, 24);
        format!("{} \"{}\"  {}x{}", node.tag, short, w, h)
    }
}

/// 发射树区与详情区之间的分隔拖拽条。
fn emit_splitter(
    layout: &DevToolsPanelLayout,
    state: &DevToolsState,
    z: u16,
    out: &mut WidgetOutput,
) {
    let rect = layout.splitter_rect;
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
        return;
    }
    out.primitives.push(surface(rect, 0.0, Token::DIVIDER, z));

    let (grip_rect, cursor) = if !state.dock.is_horizontal_split() {
        let gw = 28.0_f32.min(rect.size.x * 0.5);
        let gh = 2.0_f32.min(rect.size.y);
        (
            Rect::new(
                rect.origin.x + (rect.size.x - gw) * 0.5,
                rect.origin.y + (rect.size.y - gh) * 0.5,
                gw,
                gh,
            ),
            CursorKind::ResizeNorthSouth,
        )
    } else {
        let gw = 2.0_f32.min(rect.size.x);
        let gh = 28.0_f32.min(rect.size.y * 0.5);
        (
            Rect::new(
                rect.origin.x + (rect.size.x - gw) * 0.5,
                rect.origin.y + (rect.size.y - gh) * 0.5,
                gw,
                gh,
            ),
            CursorKind::ResizeEastWest,
        )
    };
    out.primitives
        .push(surface(grip_rect, 1.0, Token::OUTLINE_STRONG, z + 1));
    out.sub_hits.push(
        HitRegion::new(
            devtools_splitter_handle_key(),
            DEBUG_LAYER,
            u32::from(z + 1),
            rect,
        )
        .with_cursor(cursor),
    );
}

/// 发射详情区 4 个标签页切换按钮（Styles / A11y / Events / Perf）。
fn emit_tab_bar(
    tab_bar_rect: &Rect,
    state: &DevToolsState,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    if tab_bar_rect.size.x <= 2.0 || tab_bar_rect.size.y <= 2.0 {
        return;
    }
    out.primitives
        .push(surface(*tab_bar_rect, 0.0, Token::HEADER_BG, z_bg));
    out.primitives.push(surface(
        Rect::new(
            tab_bar_rect.origin.x,
            tab_bar_rect.max().y - 1.0,
            tab_bar_rect.size.x,
            1.0,
        ),
        0.0,
        Token::DIVIDER,
        z_bg + 1,
    ));

    let count = DevToolsTab::ALL.len() as f32;
    let tab_w = tab_bar_rect.size.x / count;
    for (i, tab) in DevToolsTab::ALL.iter().copied().enumerate() {
        let x = tab_bar_rect.origin.x + (i as f32) * tab_w;
        let rect = Rect::new(x, tab_bar_rect.origin.y, tab_w, tab_bar_rect.size.y);
        let active = state.active_tab == tab;
        if active {
            out.primitives
                .push(surface(rect, 0.0, Token::PRIMARY_SOFT, z_bg + 1));
            out.primitives.push(surface(
                Rect::new(rect.origin.x, rect.max().y - 2.0, rect.size.x, 2.0),
                0.0,
                Token::PRIMARY,
                z_bg + 2,
            ));
        }

        let strings = DevToolsStrings::for_locale(state.locale);
        let short_label = match tab {
            DevToolsTab::StylesAndLayout => strings.tab_styles,
            DevToolsTab::A11y => strings.tab_a11y,
            DevToolsTab::EventsAndHealth => strings.tab_events,
            DevToolsTab::Perf => strings.tab_perf,
        };
        emitter.push_plain(
            out,
            short_label,
            rect,
            11.0,
            if active { 600 } else { 500 },
            AlignX::Center,
            AlignY::Middle,
            if active {
                Token::PRIMARY
            } else {
                Token::TEXT_SECONDARY
            },
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(devtools_tab_key(tab), DEBUG_LAYER, u32::from(z_text), rect)
                .with_cursor(CursorKind::Pointer),
        );
    }
}

/// 发射当前激活详情标签页的可滚动内容区。
#[expect(clippy::too_many_arguments)]
fn emit_detail_pane(
    detail_rect: &Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    content_height: f32,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    if detail_rect.size.x <= 4.0 || detail_rect.size.y <= 4.0 {
        return;
    }

    let max_scroll = (content_height - detail_rect.size.y).max(0.0);
    let raw_scroll = state.detail_scroll.offset().y;
    let scroll_y = if raw_scroll.is_finite() {
        raw_scroll.clamp(0.0, max_scroll)
    } else {
        0.0
    };
    let clip = ClipRect::new(*detail_rect);
    let content_x = detail_rect.origin.x + DETAIL_PADDING;
    let content_w = (detail_rect.size.x - DETAIL_PADDING * 2.0).max(0.0);
    let start_y = detail_rect.origin.y + DETAIL_PADDING - scroll_y;

    match state.active_tab {
        DevToolsTab::StylesAndLayout => emit_styles_tab(
            detail_rect,
            content_x,
            content_w,
            start_y,
            snapshot.selected.as_ref(),
            state,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        ),
        DevToolsTab::A11y => emit_a11y_tab(
            detail_rect,
            content_x,
            content_w,
            start_y,
            snapshot.selected.as_ref(),
            DevToolsStrings::for_locale(state.locale),
            clip,
            z_base,
            z_text,
            out,
            emitter,
        ),
        DevToolsTab::EventsAndHealth => emit_events_and_health_tab(
            detail_rect,
            content_x,
            content_w,
            start_y,
            snapshot,
            state,
            DevToolsStrings::for_locale(state.locale),
            clip,
            z_base,
            z_text,
            out,
            emitter,
        ),
        DevToolsTab::Perf => emit_perf_tab(
            detail_rect,
            content_x,
            content_w,
            start_y,
            snapshot,
            state,
            DevToolsStrings::for_locale(state.locale),
            clip,
            z_base,
            z_text,
            out,
            emitter,
        ),
    }
}

/// 发射 `Styles & Layout` 标签页：样式过滤条 + `:hov` 强制伪状态栏 + 清除覆写入口 + 四层盒模型示意图 + 源码位置 + 样式属性分组。
#[expect(clippy::too_many_arguments)]
fn emit_styles_tab(
    detail_rect: &Rect,
    x: f32,
    w: f32,
    mut y: f32,
    selected: Option<&DevToolsSelectedDetail>,
    state: &DevToolsState,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    let strings = DevToolsStrings::for_locale(state.locale);
    let Some(detail) = selected else {
        out.primitives.push(outlined(
            Rect::new(x, detail_rect.origin.y + DETAIL_PADDING, w, 28.0),
            4.0,
            Token::SURFACE_RAISED,
            Token::DIVIDER,
            1.0,
            0.0,
            z_base,
        ));
        emitter.push_plain(
            out,
            strings.select_node_hint,
            Rect::new(x, detail_rect.origin.y + DETAIL_PADDING, w, 28.0),
            11.0,
            400,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        return;
    };

    // 0. 顶部样式属性过滤框 + `:hov` 按钮 + 一键清除覆写按钮。
    let filter_bar_rect = Rect::new(x, y, w, STYLE_FILTER_BAR_HEIGHT);
    if rect_intersects_y(filter_bar_rect, *detail_rect) {
        let mut right_edge = x + w;
        let gap = 4.0;

        if state.has_any_overrides() {
            let reset_w = (strings.clear_overrides.chars().count() as f32 * 6.8 + 12.0)
                .clamp(46.0, 74.0)
                .min(w * 0.3);
            let reset_rect = Rect::new(
                (right_edge - reset_w).max(x),
                y + 1.0,
                reset_w,
                (STYLE_FILTER_BAR_HEIGHT - 2.0).max(12.0),
            );
            out.primitives.push(outlined(
                reset_rect,
                3.0,
                Token::ERROR_SOFT,
                Token::ERROR,
                1.0,
                0.0,
                z_base + 1,
            ));
            emitter.push_plain(
                out,
                strings.clear_overrides,
                reset_rect,
                10.0,
                600,
                AlignX::Center,
                AlignY::Middle,
                Token::ERROR,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_clear_overrides_key(),
                    DEBUG_LAYER,
                    u32::from(z_text + 1),
                    reset_rect,
                )
                .with_cursor(CursorKind::Pointer)
                .with_clip(clip),
            );
            right_edge = reset_rect.origin.x - gap;
        }

        let hov_w = 38.0_f32.min((w * 0.25).max(28.0));
        let hov_rect = Rect::new(
            (right_edge - hov_w).max(x),
            y + 1.0,
            hov_w,
            (STYLE_FILTER_BAR_HEIGHT - 2.0).max(12.0),
        );
        let forced = state.forced_state_for(detail.key);
        let hov_active = state.show_force_state_bar || forced.any();
        out.primitives.push(outlined(
            hov_rect,
            3.0,
            if hov_active {
                Token::PRIMARY
            } else {
                Token::SURFACE_RAISED
            },
            if hov_active {
                Token::PRIMARY
            } else {
                Token::OUTLINE
            },
            1.0,
            0.0,
            z_base + 1,
        ));
        emitter.push_plain(
            out,
            strings.force_state_btn,
            hov_rect,
            10.5,
            600,
            AlignX::Center,
            AlignY::Middle,
            if hov_active {
                Token::ON_PRIMARY
            } else {
                Token::TEXT_PRIMARY
            },
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_force_state_toggle_key(),
                DEBUG_LAYER,
                u32::from(z_text + 1),
                hov_rect,
            )
            .with_cursor(CursorKind::Pointer)
            .with_clip(clip),
        );
        right_edge = hov_rect.origin.x - gap;

        let filter_w = (right_edge - x).max(0.0);
        if filter_w > 24.0 {
            let filter_rect = Rect::new(
                x,
                y + 1.0,
                filter_w,
                (STYLE_FILTER_BAR_HEIGHT - 2.0).max(12.0),
            );
            let (border, bw) = if state.style_filter_focused {
                (Token::FOCUS_RING, 2.0)
            } else {
                (Token::OUTLINE, 1.0)
            };
            out.primitives.push(outlined(
                filter_rect,
                3.0,
                Token::SURFACE_SUNKEN,
                border,
                bw,
                0.0,
                z_base + 1,
            ));
            let (text, fg) = if state.style_filter.is_empty() {
                (strings.style_filter_placeholder, Token::TEXT_SECONDARY)
            } else {
                (state.style_filter.as_str(), Token::TEXT_PRIMARY)
            };
            emitter.push_plain(
                out,
                text,
                Rect::new(
                    filter_rect.origin.x + 6.0,
                    filter_rect.origin.y,
                    (filter_rect.size.x - 12.0).max(0.0),
                    filter_rect.size.y,
                ),
                10.5,
                400,
                AlignX::Left,
                AlignY::Middle,
                fg,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_style_filter_box_key(),
                    DEBUG_LAYER,
                    u32::from(z_text + 1),
                    filter_rect,
                )
                .with_cursor(CursorKind::Text)
                .with_clip(clip),
            );
        }
    }
    y += STYLE_FILTER_BAR_HEIGHT + 6.0;

    // 0.5 展开后的 `:hov` 强制伪状态复选开关栏（`:hover` / `:active` / `:focus` / `:disabled`）。
    if state.show_force_state_bar {
        let bar_rect = Rect::new(x, y, w, FORCE_STATE_BAR_HEIGHT);
        if rect_intersects_y(bar_rect, *detail_rect) {
            out.primitives.push(outlined(
                bar_rect,
                4.0,
                Token::SURFACE_RAISED,
                Token::DIVIDER,
                1.0,
                0.0,
                z_base,
            ));
            let forced = state.forced_state_for(detail.key);
            let count = PseudoStateKind::ALL.len() as f32;
            let gap = 4.0;
            let pad = 4.0;
            let pill_w = ((w - pad * 2.0 - gap * (count - 1.0)) / count).max(16.0);
            let pill_h = (FORCE_STATE_BAR_HEIGHT - 8.0).max(14.0);
            let pill_y = y + (FORCE_STATE_BAR_HEIGHT - pill_h) * 0.5;
            for (idx, kind) in PseudoStateKind::ALL.iter().copied().enumerate() {
                let px = x + pad + (idx as f32) * (pill_w + gap);
                let pill_rect = Rect::new(px, pill_y, pill_w, pill_h);
                let checked = forced.get(kind);
                out.primitives.push(outlined(
                    pill_rect,
                    3.0,
                    if checked {
                        Token::PRIMARY
                    } else {
                        Token::SURFACE_SUNKEN
                    },
                    if checked {
                        Token::PRIMARY
                    } else {
                        Token::OUTLINE
                    },
                    1.0,
                    0.0,
                    z_base + 1,
                ));
                let lbl = if checked {
                    format!("[x] {}", kind.label())
                } else {
                    kind.label().to_owned()
                };
                emitter.push_plain(
                    out,
                    &lbl,
                    pill_rect,
                    9.5,
                    if checked { 600 } else { 500 },
                    AlignX::Center,
                    AlignY::Middle,
                    if checked {
                        Token::ON_PRIMARY
                    } else {
                        Token::TEXT_PRIMARY
                    },
                    z_text,
                );
                out.sub_hits.push(
                    HitRegion::new(
                        devtools_forced_pseudo_state_key(kind),
                        DEBUG_LAYER,
                        u32::from(z_text + 1),
                        pill_rect,
                    )
                    .with_cursor(CursorKind::Pointer)
                    .with_clip(clip),
                );
            }
        }
        y += FORCE_STATE_BAR_HEIGHT + 6.0;
    }

    // 1. 四层盒模型嵌套矩形图。
    let diagram_rect = Rect::new(x, y, w, BOX_MODEL_DIAGRAM_HEIGHT);
    if rect_intersects_y(diagram_rect, *detail_rect) {
        emit_box_model_diagram(
            diagram_rect,
            &detail.box_model,
            clip,
            z_base,
            z_text,
            out,
            emitter,
        );
    }
    y += BOX_MODEL_DIAGRAM_HEIGHT + 8.0;

    // 2. 源码位置行 + Copy / Summary 按钮。
    let source_row = Rect::new(x, y, w, SOURCE_ROW_HEIGHT);
    if rect_intersects_y(source_row, *detail_rect) {
        out.primitives.push(outlined(
            source_row,
            4.0,
            Token::CODE_BG,
            Token::DIVIDER,
            1.0,
            0.0,
            z_base,
        ));
        let summary_w = 58.0_f32.min((w * 0.24).max(40.0));
        let copy_w = 46.0_f32.min((w * 0.2).max(34.0));
        let summary_rect = Rect::new(
            (source_row.max().x - summary_w - 3.0).max(source_row.origin.x),
            source_row.origin.y + 3.0,
            summary_w,
            (SOURCE_ROW_HEIGHT - 6.0).max(0.0),
        );
        let copy_rect = Rect::new(
            (summary_rect.origin.x - copy_w - 4.0).max(source_row.origin.x),
            source_row.origin.y + 3.0,
            copy_w,
            (SOURCE_ROW_HEIGHT - 6.0).max(0.0),
        );
        let loc_text = if detail.source_loc.is_empty() {
            strings.no_source_location
        } else {
            detail.source_loc.as_str()
        };
        let loc_rect = Rect::new(
            source_row.origin.x + 6.0,
            source_row.origin.y,
            (copy_rect.origin.x - source_row.origin.x - 8.0).max(0.0),
            source_row.size.y,
        );
        emitter.push_selectable(
            out,
            loc_text,
            loc_rect,
            10.5,
            400,
            AlignX::Left,
            AlignY::Middle,
            Token::CODE_TEXT,
            z_text,
            DevToolsSpanSection::StylesSource,
            Some("Source"),
            Some(loc_text),
            true,
            Some(clip),
        );

        let copied = !detail.source_loc.is_empty()
            && state.last_copied_source.as_deref() == Some(detail.source_loc.as_str());
        out.primitives.push(outlined(
            copy_rect,
            3.0,
            if copied {
                Token::SUCCESS_SOFT
            } else {
                Token::SURFACE_RAISED
            },
            Token::OUTLINE,
            1.0,
            0.0,
            z_base + 1,
        ));
        emitter.push_plain(
            out,
            if copied { strings.copied } else { strings.copy },
            copy_rect,
            10.0,
            600,
            AlignX::Center,
            AlignY::Middle,
            if copied {
                Token::SUCCESS
            } else {
                Token::TEXT_PRIMARY
            },
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_copy_source_key(),
                DEBUG_LAYER,
                u32::from(z_text + 1),
                copy_rect,
            )
            .with_cursor(CursorKind::Pointer)
            .with_clip(clip),
        );

        let summary_copied = state.last_copied_summary.is_some();
        out.primitives.push(outlined(
            summary_rect,
            3.0,
            if summary_copied {
                Token::SUCCESS_SOFT
            } else {
                Token::SURFACE_RAISED
            },
            Token::OUTLINE,
            1.0,
            0.0,
            z_base + 1,
        ));
        emitter.push_plain(
            out,
            if summary_copied {
                strings.copied
            } else {
                strings.summary
            },
            summary_rect,
            10.0,
            600,
            AlignX::Center,
            AlignY::Middle,
            if summary_copied {
                Token::SUCCESS
            } else {
                Token::TEXT_PRIMARY
            },
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_copy_summary_key(),
                DEBUG_LAYER,
                u32::from(z_text + 1),
                summary_rect,
            )
            .with_cursor(CursorKind::Pointer)
            .with_clip(clip),
        );
    }
    y += SOURCE_ROW_HEIGHT + 8.0;

    // 2.5 Identity / 语义标识区（展示 Display Name / Semantic ID / i18n Key / Tree Path）。
    let id_header = Rect::new(x, y, w, SECTION_HEADER_HEIGHT);
    if rect_intersects_y(id_header, *detail_rect) {
        out.primitives
            .push(surface(id_header, 3.0, Token::SURFACE_RAISED, z_base));
        emitter.push_plain(
            out,
            strings.identity_section,
            Rect::new(x + 6.0, y, (w - 12.0).max(0.0), SECTION_HEADER_HEIGHT),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
    }
    y += SECTION_HEADER_HEIGHT + 4.0;

    let display_val = detail
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| non_empty_or_dash(&detail.label));
    let semantic_val = detail
        .semantic_id
        .as_deref()
        .map(non_empty_or_dash)
        .unwrap_or("-");
    let i18n_val = detail
        .i18n_key
        .as_deref()
        .map(non_empty_or_dash)
        .unwrap_or("-");
    let path_val = non_empty_or_dash(&detail.tree_path);
    let identity_rows: [(&str, &str); 4] = [
        (strings.display_name, display_val),
        (strings.semantic_id, semantic_val),
        (strings.i18n_key, i18n_val),
        (strings.tree_path, path_val),
    ];
    for (label, value) in identity_rows {
        let row_rect = Rect::new(x, y, w, DETAIL_ROW_HEIGHT);
        if rect_intersects_y(row_rect, *detail_rect) {
            emit_kv_row(
                row_rect,
                label,
                value,
                DevToolsSpanSection::StylesIdentity,
                clip,
                z_text,
                out,
                emitter,
            );
        }
        y += DETAIL_ROW_HEIGHT;
    }
    y += 6.0;

    // 3. 按 `style_filter` 实时过滤后的样式属性分组列表（含 10x10 颜色小方块预览）。
    let filtered_groups = filter_style_groups(&detail.style_groups, &state.style_filter);
    for (group_title, props) in filtered_groups {
        let header_rect = Rect::new(x, y, w, SECTION_HEADER_HEIGHT);
        if rect_intersects_y(header_rect, *detail_rect) {
            out.primitives
                .push(surface(header_rect, 3.0, Token::SURFACE_RAISED, z_base));
            emitter.push_plain(
                out,
                group_title,
                Rect::new(x + 6.0, y, (w - 12.0).max(0.0), SECTION_HEADER_HEIGHT),
                11.0,
                600,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z_text,
            );
        }
        y += SECTION_HEADER_HEIGHT + 4.0;

        for prop in props {
            let row_rect = Rect::new(x, y, w, DETAIL_ROW_HEIGHT);
            if rect_intersects_y(row_rect, *detail_rect) {
                let name_w = (w * 0.42).clamp(64.0, 140.0);
                let name_rect = Rect::new(x + 6.0, y, (name_w - 6.0).max(0.0), DETAIL_ROW_HEIGHT);
                emitter.push_selectable(
                    out,
                    &prop.name,
                    name_rect,
                    10.5,
                    500,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_SECONDARY,
                    z_text,
                    DevToolsSpanSection::StylesProperty,
                    Some(&prop.name),
                    Some(&prop.value),
                    true,
                    Some(clip),
                );

                let mut val_x = x + name_w + 4.0;
                if let Some(rgba) = prop.swatch_rgba {
                    let swatch_rect =
                        Rect::new(val_x, y + (DETAIL_ROW_HEIGHT - 10.0) * 0.5, 10.0, 10.0);
                    push_rgba_rect(&mut out.primitives, swatch_rect, rgba, 2.0, z_base + 1);
                    out.primitives.push(outlined(
                        swatch_rect,
                        2.0,
                        Token::NONE,
                        Token::OUTLINE,
                        1.0,
                        0.0,
                        z_base + 2,
                    ));
                    val_x += 14.0;
                }
                let val_rect =
                    Rect::new(val_x, y, (x + w - val_x - 4.0).max(0.0), DETAIL_ROW_HEIGHT);
                emitter.push_selectable(
                    out,
                    &prop.value,
                    val_rect,
                    10.5,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_PRIMARY,
                    z_text,
                    DevToolsSpanSection::StylesProperty,
                    Some(&prop.name),
                    Some(&prop.value),
                    true,
                    Some(clip),
                );
            }
            y += DETAIL_ROW_HEIGHT;
        }
        y += 6.0;
    }
}

/// 在详情区绘制四层盒模型嵌套矩形图（Margin 橙 / Border 黄 / Padding 绿 / Content 蓝 + 四边数值）。
fn emit_box_model_diagram(
    rect: Rect,
    bm: &BoxModelMetrics,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    let margin_box = rect;
    let border_box = inset_uniform(margin_box, 18.0, 14.0);
    let padding_box = inset_uniform(border_box, 18.0, 14.0);
    let content_box = inset_uniform(padding_box, 18.0, 14.0);

    push_rgba_rect(
        &mut out.primitives,
        margin_box,
        MARGIN_FILL_RGBA,
        4.0,
        z_base,
    );
    push_rgba_outline(
        &mut out.primitives,
        margin_box,
        MARGIN_BORDER_RGBA,
        1.0,
        z_base + 1,
    );

    push_rgba_rect(
        &mut out.primitives,
        border_box,
        BORDER_FILL_RGBA,
        3.0,
        z_base + 1,
    );
    push_rgba_outline(
        &mut out.primitives,
        border_box,
        BORDER_BORDER_RGBA,
        1.0,
        z_base + 2,
    );

    push_rgba_rect(
        &mut out.primitives,
        padding_box,
        PADDING_FILL_RGBA,
        2.0,
        z_base + 2,
    );
    push_rgba_outline(
        &mut out.primitives,
        padding_box,
        PADDING_BORDER_RGBA,
        1.0,
        z_base + 3,
    );

    push_rgba_rect(
        &mut out.primitives,
        content_box,
        CONTENT_FILL_RGBA,
        2.0,
        z_base + 3,
    );
    push_rgba_outline(
        &mut out.primitives,
        content_box,
        CONTENT_BORDER_RGBA,
        1.0,
        z_base + 4,
    );

    emitter.push_plain(
        out,
        "margin",
        Rect::new(
            margin_box.origin.x + 4.0,
            margin_box.origin.y + 1.0,
            44.0,
            12.0,
        ),
        9.0,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
    );
    emitter.push_plain(
        out,
        "border",
        Rect::new(
            border_box.origin.x + 4.0,
            border_box.origin.y + 1.0,
            40.0,
            12.0,
        ),
        9.0,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
    );
    emitter.push_plain(
        out,
        "padding",
        Rect::new(
            padding_box.origin.x + 4.0,
            padding_box.origin.y + 1.0,
            46.0,
            12.0,
        ),
        9.0,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
    );

    emit_box_side_values(
        margin_box, "margin", bm.margin, 14.0, clip, z_text, out, emitter,
    );
    emit_box_side_values(
        border_box, "border", bm.border, 14.0, clip, z_text, out, emitter,
    );
    emit_box_side_values(
        padding_box,
        "padding",
        bm.padding,
        14.0,
        clip,
        z_text,
        out,
        emitter,
    );

    let content_label = format!(
        "{:.0} x {:.0}",
        bm.content_size.x.max(0.0),
        bm.content_size.y.max(0.0)
    );
    emitter.push_selectable(
        out,
        &content_label,
        content_box,
        10.5,
        600,
        AlignX::Center,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
        DevToolsSpanSection::StylesBoxModel,
        Some("content"),
        Some(&content_label),
        true,
        Some(clip),
    );
}

/// 在盒模型某一层的四边中点发射 `[top, right, bottom, left]` 可选中数值文本。
#[expect(clippy::too_many_arguments)]
fn emit_box_side_values(
    box_rect: Rect,
    layer_name: &str,
    sides: [f32; 4],
    band: f32,
    clip: ClipRect,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    let top_s = format_side_value(sides[0]);
    let right_s = format_side_value(sides[1]);
    let bottom_s = format_side_value(sides[2]);
    let left_s = format_side_value(sides[3]);
    let top_key = format!("{layer_name}-top");
    let right_key = format!("{layer_name}-right");
    let bottom_key = format!("{layer_name}-bottom");
    let left_key = format!("{layer_name}-left");

    let top_w = (box_rect.size.x - (band + 4.0) * 2.0).max(16.0);
    let top_x = box_rect.origin.x + (box_rect.size.x - top_w) * 0.5;
    emitter.push_selectable(
        out,
        &top_s,
        Rect::new(top_x, box_rect.origin.y, top_w, band),
        9.0,
        500,
        AlignX::Center,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
        DevToolsSpanSection::StylesBoxModel,
        Some(&top_key),
        Some(&top_s),
        true,
        Some(clip),
    );
    emitter.push_selectable(
        out,
        &bottom_s,
        Rect::new(top_x, box_rect.max().y - band, top_w, band),
        9.0,
        500,
        AlignX::Center,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
        DevToolsSpanSection::StylesBoxModel,
        Some(&bottom_key),
        Some(&bottom_s),
        true,
        Some(clip),
    );
    let side_h = (box_rect.size.y - band * 2.0).max(12.0);
    let side_y = box_rect.origin.y + (box_rect.size.y - side_h) * 0.5;
    emitter.push_selectable(
        out,
        &left_s,
        Rect::new(box_rect.origin.x, side_y, band + 4.0, side_h),
        9.0,
        500,
        AlignX::Center,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
        DevToolsSpanSection::StylesBoxModel,
        Some(&left_key),
        Some(&left_s),
        true,
        Some(clip),
    );
    emitter.push_selectable(
        out,
        &right_s,
        Rect::new(box_rect.max().x - (band + 4.0), side_y, band + 4.0, side_h),
        9.0,
        500,
        AlignX::Center,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
        DevToolsSpanSection::StylesBoxModel,
        Some(&right_key),
        Some(&right_s),
        true,
        Some(clip),
    );
}

/// 发射 `A11y` 标签页：直接展示 `A11yNodeInfo` 各字段（无数据时显示 `"No accessibility node"`）。
#[expect(clippy::too_many_arguments)]
fn emit_a11y_tab(
    detail_rect: &Rect,
    x: f32,
    w: f32,
    mut y: f32,
    selected: Option<&DevToolsSelectedDetail>,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    let a11y = selected.and_then(|s| s.a11y.as_ref());
    let Some(info) = a11y else {
        let box_rect = Rect::new(x, detail_rect.origin.y + DETAIL_PADDING, w, 28.0);
        out.primitives.push(outlined(
            box_rect,
            4.0,
            Token::SURFACE_RAISED,
            Token::DIVIDER,
            1.0,
            0.0,
            z_base,
        ));
        emitter.push_plain(
            out,
            strings.no_a11y_node,
            box_rect,
            11.0,
            400,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        return;
    };

    let header_rect = Rect::new(x, y, w, SECTION_HEADER_HEIGHT);
    if rect_intersects_y(header_rect, *detail_rect) {
        out.primitives
            .push(surface(header_rect, 3.0, Token::SURFACE_RAISED, z_base));
        emitter.push_plain(
            out,
            strings.a11y_section,
            Rect::new(x + 6.0, y, (w - 12.0).max(0.0), SECTION_HEADER_HEIGHT),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
    }
    y += SECTION_HEADER_HEIGHT + 4.0;

    let bounds_text = format!(
        "({:.0}, {:.0}) {:.0}x{:.0}",
        info.bounds.origin.x, info.bounds.origin.y, info.bounds.size.x, info.bounds.size.y
    );
    let states_text = if info.states.is_empty() {
        "-".to_owned()
    } else {
        info.states.join(", ")
    };
    let actions_text = if info.actions.is_empty() {
        "-".to_owned()
    } else {
        info.actions.join(", ")
    };

    let rows: [(&str, &str); 8] = [
        (strings.a11y_role, non_empty_or_dash(&info.role)),
        (strings.a11y_label, non_empty_or_dash(&info.label)),
        (strings.a11y_value, non_empty_or_dash(&info.value)),
        (
            strings.a11y_description,
            non_empty_or_dash(&info.description),
        ),
        (strings.a11y_bounds, bounds_text.as_str()),
        (strings.a11y_states, states_text.as_str()),
        (strings.a11y_actions, actions_text.as_str()),
        (
            strings.a11y_semantic_path,
            non_empty_or_dash(&info.semantic_path),
        ),
    ];

    for (label, value) in rows {
        let row_rect = Rect::new(x, y, w, DETAIL_ROW_HEIGHT);
        if rect_intersects_y(row_rect, *detail_rect) {
            emit_kv_row(
                row_rect,
                label,
                value,
                DevToolsSpanSection::A11y,
                clip,
                z_text,
                out,
                emitter,
            );
        }
        y += DETAIL_ROW_HEIGHT;
    }
}

/// 发射 `Events & Health` 标签页：Pause/Resume + Clear + 分类过滤胶囊 + 可展开事件冒泡轨迹 + 可点击跳转违规列表。
#[expect(clippy::too_many_arguments)]
fn emit_events_and_health_tab(
    detail_rect: &Rect,
    x: f32,
    w: f32,
    mut y: f32,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    // 0. 录制控制栏（Pause/Resume + Clear）。
    let ctrl_rect = Rect::new(x, y, w, EVENTS_CONTROL_BAR_HEIGHT);
    if rect_intersects_y(ctrl_rect, *detail_rect) {
        let pause_label = if state.events_paused {
            strings.events_resume
        } else {
            strings.events_pause
        };
        let pause_w = (pause_label.chars().count() as f32 * 7.0 + 16.0).clamp(52.0, 88.0);
        let pause_rect = Rect::new(x, y, pause_w.min(w * 0.45), EVENTS_CONTROL_BAR_HEIGHT);
        out.primitives.push(outlined(
            pause_rect,
            4.0,
            if state.events_paused {
                Token::WARNING
            } else {
                Token::SURFACE_RAISED
            },
            if state.events_paused {
                Token::WARNING
            } else {
                Token::OUTLINE
            },
            1.0,
            0.0,
            z_base + 1,
        ));
        emitter.push_plain(
            out,
            pause_label,
            pause_rect,
            10.5,
            600,
            AlignX::Center,
            AlignY::Middle,
            if state.events_paused {
                Token::ON_PRIMARY
            } else {
                Token::TEXT_PRIMARY
            },
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_events_pause_key(),
                DEBUG_LAYER,
                u32::from(z_text + 1),
                pause_rect,
            )
            .with_cursor(CursorKind::Pointer)
            .with_clip(clip),
        );

        let clear_w = (strings.events_clear.chars().count() as f32 * 7.0 + 16.0).clamp(48.0, 82.0);
        let clear_x = pause_rect.max().x + 6.0;
        let clear_w_clamped = clear_w.min((x + w - clear_x).max(0.0));
        if clear_w_clamped > 16.0 {
            let clear_rect = Rect::new(clear_x, y, clear_w_clamped, EVENTS_CONTROL_BAR_HEIGHT);
            out.primitives.push(outlined(
                clear_rect,
                4.0,
                Token::SURFACE_RAISED,
                Token::OUTLINE,
                1.0,
                0.0,
                z_base + 1,
            ));
            emitter.push_plain(
                out,
                strings.events_clear,
                clear_rect,
                10.5,
                500,
                AlignX::Center,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_events_clear_key(),
                    DEBUG_LAYER,
                    u32::from(z_text + 1),
                    clear_rect,
                )
                .with_cursor(CursorKind::Pointer)
                .with_clip(clip),
            );
        }
    }
    y += EVENTS_CONTROL_BAR_HEIGHT + 4.0;

    // 0.5 事件分类过滤胶囊栏（All / Pointer / Key / Focus / Scroll / Action）。
    let filter_bar_rect = Rect::new(x, y, w, EVENTS_FILTER_BAR_HEIGHT);
    if rect_intersects_y(filter_bar_rect, *detail_rect) {
        let count = DevToolsEventFilter::ALL.len() as f32;
        let gap = 3.0;
        let chip_w = ((w - gap * (count - 1.0)) / count).max(16.0);
        for (i, filter) in DevToolsEventFilter::ALL.iter().copied().enumerate() {
            let cx = x + (i as f32) * (chip_w + gap);
            let chip_rect = Rect::new(
                cx,
                y + 1.0,
                chip_w,
                (EVENTS_FILTER_BAR_HEIGHT - 2.0).max(14.0),
            );
            let active = state.event_filter == filter;
            out.primitives.push(outlined(
                chip_rect,
                8.0,
                if active {
                    Token::PRIMARY
                } else {
                    Token::SURFACE_RAISED
                },
                if active {
                    Token::PRIMARY
                } else {
                    Token::OUTLINE
                },
                1.0,
                0.0,
                z_base + 1,
            ));
            emitter.push_plain(
                out,
                filter.label(strings),
                chip_rect,
                9.5,
                if active { 600 } else { 500 },
                AlignX::Center,
                AlignY::Middle,
                if active {
                    Token::ON_PRIMARY
                } else {
                    Token::TEXT_SECONDARY
                },
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_event_filter_key(filter),
                    DEBUG_LAYER,
                    u32::from(z_text + 1),
                    chip_rect,
                )
                .with_cursor(CursorKind::Pointer)
                .with_clip(clip),
            );
        }
    }
    y += EVENTS_FILTER_BAR_HEIGHT + 6.0;

    // 1. Event Trace 区块。
    let filtered_indices = state.filtered_event_indices(&snapshot.event_trace);
    let trace_header = Rect::new(x, y, w, SECTION_HEADER_HEIGHT);
    if rect_intersects_y(trace_header, *detail_rect) {
        out.primitives
            .push(surface(trace_header, 3.0, Token::SURFACE_RAISED, z_base));
        emitter.push_plain(
            out,
            &format!(
                "{} ({}/{})",
                strings.event_trace,
                filtered_indices.len(),
                snapshot.event_trace.len()
            ),
            Rect::new(x + 6.0, y, (w - 12.0).max(0.0), SECTION_HEADER_HEIGHT),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
    }
    y += SECTION_HEADER_HEIGHT + 4.0;

    if filtered_indices.is_empty() {
        let empty_rect = Rect::new(x, y, w, DETAIL_ROW_HEIGHT);
        if rect_intersects_y(empty_rect, *detail_rect) {
            emitter.push_plain(
                out,
                strings.no_recent_events,
                empty_rect,
                10.5,
                400,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
        }
        y += DETAIL_ROW_HEIGHT;
    } else {
        for &orig_idx in &filtered_indices {
            let entry = &snapshot.event_trace[orig_idx];
            let expanded = state.expanded_event_index == Some(orig_idx);
            let card_h = EVENT_TRACE_ROW_HEIGHT
                + if expanded {
                    EVENT_TRACE_EXPANDED_EXTRA
                } else {
                    0.0
                };
            let card_rect = Rect::new(x, y, w, card_h);
            if rect_intersects_y(card_rect, *detail_rect) {
                let border = if expanded {
                    Token::PRIMARY
                } else if entry.stopped_at.is_some() {
                    Token::WARNING
                } else {
                    Token::DIVIDER
                };
                out.primitives.push(outlined(
                    card_rect,
                    4.0,
                    Token::CARD_BG,
                    border,
                    1.0,
                    0.0,
                    z_base,
                ));
                let chevron = if expanded { "v" } else { ">" };
                let top_line = format!("{chevron} {} -> #{}", entry.event_kind, entry.target_key);
                emitter.push_selectable(
                    out,
                    &top_line,
                    Rect::new(x + 6.0, y + 2.0, (w - 12.0).max(0.0), 15.0),
                    10.5,
                    600,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_PRIMARY,
                    z_text,
                    DevToolsSpanSection::EventsAndHealth,
                    Some(&entry.event_kind),
                    Some(&top_line),
                    false,
                    Some(clip),
                );

                let chain = entry
                    .path
                    .iter()
                    .map(|k| {
                        if entry.stopped_at == Some(*k) {
                            format!("[#{} STOP]", k)
                        } else {
                            format!("#{k}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" > ");
                let chain_color = if entry.stopped_at.is_some() {
                    Token::WARNING
                } else {
                    Token::TEXT_SECONDARY
                };
                emitter.push_selectable(
                    out,
                    &chain,
                    Rect::new(x + 6.0, y + 17.0, (w - 12.0).max(0.0), 15.0),
                    9.5,
                    if entry.stopped_at.is_some() { 600 } else { 400 },
                    AlignX::Left,
                    AlignY::Middle,
                    chain_color,
                    z_text,
                    DevToolsSpanSection::EventsAndHealth,
                    Some("Path"),
                    Some(&chain),
                    false,
                    Some(clip),
                );

                out.sub_hits.push(
                    HitRegion::new(
                        devtools_event_row_key(orig_idx),
                        DEBUG_LAYER,
                        u32::from(z_text),
                        card_rect,
                    )
                    .with_cursor(CursorKind::Pointer)
                    .with_clip(clip),
                );

                if expanded {
                    let stopped_str = match entry.stopped_at {
                        Some(k) => {
                            format!("{}: #{k} (hops={})", strings.stopped_at, entry.path.len())
                        }
                        None => format!("{}: - (hops={})", strings.stopped_at, entry.path.len()),
                    };
                    emitter.push_plain(
                        out,
                        &stopped_str,
                        Rect::new(x + 8.0, y + 34.0, (w - 16.0).max(0.0), 16.0),
                        9.5,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                        Token::TEXT_SECONDARY,
                        z_text,
                    );
                    let jump_w = (strings.inspect_target.chars().count() as f32 * 6.8 + 16.0)
                        .clamp(78.0, (w - 16.0).max(78.0));
                    let jump_rect = Rect::new(x + 8.0, y + 53.0, jump_w, 20.0);
                    out.primitives.push(outlined(
                        jump_rect,
                        3.0,
                        Token::PRIMARY_SOFT,
                        Token::PRIMARY,
                        1.0,
                        0.0,
                        z_base + 1,
                    ));
                    emitter.push_plain(
                        out,
                        strings.inspect_target,
                        jump_rect,
                        10.0,
                        600,
                        AlignX::Center,
                        AlignY::Middle,
                        Token::PRIMARY,
                        z_text + 1,
                    );
                    out.sub_hits.push(
                        HitRegion::new(
                            devtools_event_jump_key(orig_idx),
                            DEBUG_LAYER,
                            u32::from(z_text + 2),
                            jump_rect,
                        )
                        .with_cursor(CursorKind::Pointer)
                        .with_clip(clip),
                    );
                }
            }
            y += card_h + 4.0;
        }
    }

    y += 10.0;

    // 2. Layout Violations 区块（支持点击条目跳转选中节点）。
    let health_header = Rect::new(x, y, w, SECTION_HEADER_HEIGHT);
    if rect_intersects_y(health_header, *detail_rect) {
        out.primitives
            .push(surface(health_header, 3.0, Token::SURFACE_RAISED, z_base));
        emitter.push_plain(
            out,
            &format!("{} ({})", strings.violations, snapshot.violations.len()),
            Rect::new(x + 6.0, y, (w - 12.0).max(0.0), SECTION_HEADER_HEIGHT),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            if snapshot.violations.is_empty() {
                Token::SUCCESS
            } else {
                Token::ERROR
            },
            z_text,
        );
    }
    y += SECTION_HEADER_HEIGHT + 4.0;

    if snapshot.violations.is_empty() {
        let empty_rect = Rect::new(x, y, w, DETAIL_ROW_HEIGHT);
        if rect_intersects_y(empty_rect, *detail_rect) {
            emitter.push_plain(
                out,
                strings.no_layout_violations,
                empty_rect,
                10.5,
                400,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
        }
        return;
    }

    for (idx, violation) in snapshot.violations.iter().enumerate() {
        let row_rect = Rect::new(x, y, w, VIOLATION_ROW_HEIGHT);
        if rect_intersects_y(row_rect, *detail_rect) {
            out.primitives.push(outlined(
                row_rect,
                4.0,
                Token::ERROR_SOFT,
                Token::ERROR,
                1.0,
                0.0,
                z_base,
            ));
            let title = format!("{}  (#{})", violation.rule, violation.node_key);
            emitter.push_selectable(
                out,
                &title,
                Rect::new(x + 8.0, y + 3.0, (w - 16.0).max(0.0), 16.0),
                10.5,
                600,
                AlignX::Left,
                AlignY::Middle,
                Token::ERROR,
                z_text,
                DevToolsSpanSection::EventsAndHealth,
                Some(&violation.rule),
                Some(&title),
                false,
                Some(clip),
            );
            emitter.push_selectable(
                out,
                &violation.message,
                Rect::new(x + 8.0, y + 19.0, (w - 16.0).max(0.0), 16.0),
                10.0,
                400,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z_text,
                DevToolsSpanSection::EventsAndHealth,
                Some(&violation.rule),
                Some(&violation.message),
                false,
                Some(clip),
            );
            out.sub_hits.push(
                HitRegion::new(
                    devtools_violation_row_key(idx),
                    DEBUG_LAYER,
                    u32::from(z_text + 1),
                    row_rect,
                )
                .with_cursor(CursorKind::Pointer)
                .with_clip(clip),
            );
        }
        y += VIOLATION_ROW_HEIGHT + 4.0;
    }
}

/// 发射 `Perf` 标签页：9 项核心与扩展性能指标 + 120 帧柱状耗时图（含 16.6ms / 8.3ms 参考线）+ Rendering 诊断叠层开关组。
#[expect(clippy::too_many_arguments)]
fn emit_perf_tab(
    detail_rect: &Rect,
    x: f32,
    w: f32,
    mut y: f32,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    clip: ClipRect,
    z_base: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    let header_rect = Rect::new(x, y, w, SECTION_HEADER_HEIGHT);
    if rect_intersects_y(header_rect, *detail_rect) {
        out.primitives
            .push(surface(header_rect, 3.0, Token::SURFACE_RAISED, z_base));
        emitter.push_plain(
            out,
            strings.perf_summary,
            Rect::new(x + 6.0, y, (w - 12.0).max(0.0), SECTION_HEADER_HEIGHT),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
    }
    y += SECTION_HEADER_HEIGHT + 6.0;

    let perf = snapshot.perf;
    let stats = &state.perf_stats;
    let p95_max = format!("{:.2} / {:.2} ms", stats.p95_frame_ms, stats.max_frame_ms);
    let hit_count = if stats.hit_region_count > 0 {
        stats.hit_region_count
    } else {
        snapshot.hit_region_rects.len()
    };
    let metrics = [
        (strings.perf_fps, format!("{:.1}", perf.fps)),
        (strings.perf_frame_time, format!("{:.2} ms", perf.frame_ms)),
        (strings.perf_p95_max, p95_max),
        (strings.perf_layout_time, format!("{} us", perf.layout_us)),
        (
            strings.perf_render_time,
            format!("{} us", stats.last_render_us),
        ),
        (strings.perf_nodes, format!("{}", perf.node_count)),
        (strings.perf_primitives, format!("{}", perf.primitive_count)),
        (strings.perf_hit_regions, format!("{hit_count}")),
        (strings.perf_glyphs, format!("{}", stats.glyph_count)),
    ];

    for (label, value) in metrics {
        let row_rect = Rect::new(x, y, w, DETAIL_ROW_HEIGHT);
        if rect_intersects_y(row_rect, *detail_rect) {
            out.primitives.push(outlined(
                row_rect,
                4.0,
                Token::CARD_BG,
                Token::DIVIDER,
                1.0,
                0.0,
                z_base,
            ));
            emit_kv_row(
                row_rect,
                label,
                &value,
                DevToolsSpanSection::Perf,
                clip,
                z_text,
                out,
                emitter,
            );
        }
        y += DETAIL_ROW_HEIGHT + 4.0;
    }

    y += 8.0;

    // 2. 实时帧耗时垂直柱状图（120 帧滚动历史 + 16.6ms / 8.3ms 参考线）。
    let chart_header = Rect::new(x, y, w, SECTION_HEADER_HEIGHT);
    if rect_intersects_y(chart_header, *detail_rect) {
        out.primitives
            .push(surface(chart_header, 3.0, Token::SURFACE_RAISED, z_base));
        emitter.push_plain(
            out,
            strings.perf_frame_chart,
            Rect::new(x + 6.0, y, (w - 12.0).max(0.0), SECTION_HEADER_HEIGHT),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
    }
    y += SECTION_HEADER_HEIGHT + 4.0;

    let chart_rect = Rect::new(x, y, w, PERF_CHART_HEIGHT);
    if rect_intersects_y(chart_rect, *detail_rect) {
        out.primitives.push(outlined(
            chart_rect,
            4.0,
            Token::SURFACE_SUNKEN,
            Token::DIVIDER,
            1.0,
            0.0,
            z_base,
        ));
        let plot_pad = 4.0;
        let plot_x = chart_rect.origin.x + plot_pad;
        let plot_y = chart_rect.origin.y + plot_pad;
        let plot_w = (chart_rect.size.x - plot_pad * 2.0).max(0.0);
        let plot_h = (chart_rect.size.y - plot_pad * 2.0).max(0.0);
        if plot_w > 4.0 && plot_h > 4.0 {
            let max_scale = 33.3_f32.max(stats.max_frame_ms * 1.15);
            let samples: Vec<f32> = if stats.frame_time_history_ms.is_empty() {
                if perf.frame_ms > 0.0 {
                    vec![perf.frame_ms]
                } else {
                    Vec::new()
                }
            } else {
                stats.frame_time_history_ms.iter().copied().collect()
            };

            let capacity = super::DEVTOOLS_PERF_HISTORY_CAPACITY
                .max(samples.len())
                .max(1);
            let bar_slot_w = plot_w / (capacity as f32);
            let bar_w = (bar_slot_w * 0.78).max(1.0);
            let start_slot = capacity.saturating_sub(samples.len());
            for (idx, &ms) in samples.iter().enumerate() {
                let ratio = (ms / max_scale).clamp(0.0, 1.0);
                let bar_h = (plot_h * ratio).max(1.5);
                let bx = plot_x + ((start_slot + idx) as f32) * bar_slot_w;
                let by = plot_y + plot_h - bar_h;
                let rgba = if ms <= 8.3 {
                    PERF_BAR_GOOD_RGBA
                } else if ms <= 16.6 {
                    PERF_BAR_WARN_RGBA
                } else {
                    PERF_BAR_BAD_RGBA
                };
                push_rgba_rect(
                    &mut out.primitives,
                    Rect::new(bx, by, bar_w, bar_h),
                    rgba,
                    0.0,
                    z_base + 1,
                );
            }

            // 16.6ms (60fps) 与 8.3ms (120fps) 参考线。
            for (target_ms, rgba, tag) in [
                (16.6_f32, PERF_REF_60_RGBA, "16.6ms"),
                (8.3_f32, PERF_REF_120_RGBA, "8.3ms"),
            ] {
                let line_y = plot_y + plot_h * (1.0 - (target_ms / max_scale).clamp(0.0, 1.0));
                push_rgba_rect(
                    &mut out.primitives,
                    Rect::new(plot_x, line_y, plot_w, 1.0),
                    rgba,
                    0.0,
                    z_base + 2,
                );
                emitter.push_plain(
                    out,
                    tag,
                    Rect::new(plot_x + 2.0, (line_y - 12.0).max(plot_y), 44.0, 12.0),
                    8.5,
                    500,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_SECONDARY,
                    z_text,
                );
            }
        }
    }
    y += PERF_CHART_HEIGHT + 10.0;

    // 3. Rendering 诊断叠层复选开关组。
    let render_header = Rect::new(x, y, w, SECTION_HEADER_HEIGHT);
    if rect_intersects_y(render_header, *detail_rect) {
        out.primitives
            .push(surface(render_header, 3.0, Token::SURFACE_RAISED, z_base));
        emitter.push_plain(
            out,
            strings.rendering_overlays,
            Rect::new(x + 6.0, y, (w - 12.0).max(0.0), SECTION_HEADER_HEIGHT),
            11.0,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            z_text,
        );
    }
    y += SECTION_HEADER_HEIGHT + 4.0;

    let toggles = [
        (
            devtools_toggle_layout_bounds_key(),
            strings.overlay_layout_bounds,
            state.show_layout_bounds,
            LAYOUT_BOUNDS_BORDER_RGBA,
        ),
        (
            devtools_toggle_hit_regions_key(),
            strings.overlay_hit_regions,
            state.show_hit_regions,
            HIT_REGIONS_BORDER_RGBA,
        ),
        (
            devtools_toggle_violations_key(),
            strings.overlay_health_violations,
            state.show_violations,
            VIOLATION_SOLID_BORDER_RGBA,
        ),
    ];

    for (key, label, enabled, swatch) in toggles {
        let row_rect = Rect::new(x, y, w, OVERLAY_TOGGLE_ROW_HEIGHT);
        if rect_intersects_y(row_rect, *detail_rect) {
            out.primitives.push(outlined(
                row_rect,
                4.0,
                if enabled {
                    Token::PRIMARY_SOFT
                } else {
                    Token::CARD_BG
                },
                if enabled {
                    Token::PRIMARY
                } else {
                    Token::DIVIDER
                },
                1.0,
                0.0,
                z_base,
            ));
            let swatch_rect = Rect::new(
                x + 8.0,
                y + (OVERLAY_TOGGLE_ROW_HEIGHT - 10.0) * 0.5,
                10.0,
                10.0,
            );
            push_rgba_rect(&mut out.primitives, swatch_rect, swatch, 2.0, z_base + 1);
            let check_text = if enabled {
                format!("[x] {label}")
            } else {
                format!("[ ] {label}")
            };
            emitter.push_plain(
                out,
                &check_text,
                Rect::new(x + 24.0, y, (w - 30.0).max(0.0), OVERLAY_TOGGLE_ROW_HEIGHT),
                10.5,
                if enabled { 600 } else { 400 },
                AlignX::Left,
                AlignY::Middle,
                if enabled {
                    Token::PRIMARY
                } else {
                    Token::TEXT_PRIMARY
                },
                z_text,
            );
            out.sub_hits.push(
                HitRegion::new(key, DEBUG_LAYER, u32::from(z_text + 1), row_rect)
                    .with_cursor(CursorKind::Pointer)
                    .with_clip(clip),
            );
        }
        y += OVERLAY_TOGGLE_ROW_HEIGHT + 4.0;
    }

    // 4. 底部一键跳转至顶层 Performance 剖析面板按钮。
    y += 10.0;
    let jump_rect = Rect::new(x, y, w, 26.0);
    if rect_intersects_y(jump_rect, *detail_rect) {
        out.primitives.push(outlined(
            jump_rect,
            4.0,
            Token::PRIMARY_SOFT,
            Token::PRIMARY,
            1.0,
            0.0,
            z_base,
        ));
        emitter.push_plain(
            out,
            strings.open_performance_panel,
            jump_rect,
            10.5,
            600,
            AlignX::Center,
            AlignY::Middle,
            Token::PRIMARY,
            z_text,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_panel_tab_key(DevToolsPanel::Performance),
                DEBUG_LAYER,
                u32::from(z_text + 1),
                jump_rect,
            )
            .with_cursor(CursorKind::Pointer)
            .with_clip(clip),
        );
    }
}

/// 发射底栏祖先面包屑路径条（`Root > ... > Selected`），支持点击任意祖先节点切换选中并注册可选中跨度。
fn emit_breadcrumb_bar(
    rect: &Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    if rect.size.x <= 4.0 || rect.size.y <= 4.0 {
        return;
    }
    out.primitives
        .push(surface(*rect, 0.0, Token::SURFACE_RAISED, z_chrome));
    out.primitives.push(surface(
        Rect::new(rect.origin.x, rect.origin.y, rect.size.x, 1.0),
        0.0,
        Token::DIVIDER,
        z_chrome + 1,
    ));

    let selected_key = state
        .selected_key
        .or_else(|| snapshot.selected.as_ref().map(|d| d.key));
    let chain = ancestor_chain_indices(&snapshot.nodes, selected_key);
    if chain.is_empty() {
        emitter.push_plain(
            out,
            "No node selected",
            Rect::new(
                rect.origin.x + 8.0,
                rect.origin.y,
                (rect.size.x - 16.0).max(0.0),
                rect.size.y,
            ),
            10.5,
            400,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        return;
    }

    let max_items = ((rect.size.x / 68.0).floor() as usize).clamp(2, 8);
    let start_idx = chain.len().saturating_sub(max_items);
    let visible_chain = &chain[start_idx..];

    let mut x = rect.origin.x + 6.0;
    let right_limit = rect.max().x - 6.0;
    let btn_h = (rect.size.y - 4.0).max(12.0);
    let btn_y = rect.origin.y + (rect.size.y - btn_h) * 0.5;

    for (pos, &node_idx) in visible_chain.iter().enumerate() {
        if x >= right_limit {
            break;
        }
        if pos > 0 {
            let sep_w = 10.0;
            if x + sep_w >= right_limit {
                break;
            }
            emitter.push_plain(
                out,
                ">",
                Rect::new(x, rect.origin.y, sep_w, rect.size.y),
                10.0,
                400,
                AlignX::Center,
                AlignY::Middle,
                Token::TEXT_SECONDARY,
                z_text,
            );
            x += sep_w;
        }
        let node = &snapshot.nodes[node_idx];
        let is_selected = Some(node.key) == selected_key;
        let item_text = if node.label.is_empty() {
            node.tag.clone()
        } else {
            let short_lbl: String = node.label.chars().take(10).collect();
            format!("{}({})", node.tag, short_lbl)
        };
        let est_w = (item_text.len() as f32 * 6.0 + 12.0).clamp(32.0, 120.0);
        let avail_w = (right_limit - x).max(0.0);
        if avail_w < 24.0 {
            break;
        }
        let btn_w = est_w.min(avail_w);
        let btn_rect = Rect::new(x, btn_y, btn_w, btn_h);
        if is_selected {
            out.primitives.push(outlined(
                btn_rect,
                3.0,
                Token::ACCENT_SOFT,
                Token::ACCENT,
                1.0,
                0.0,
                z_chrome + 2,
            ));
        }
        emitter.push_selectable(
            out,
            &item_text,
            Rect::new(
                btn_rect.origin.x + 4.0,
                btn_rect.origin.y,
                (btn_rect.size.x - 8.0).max(0.0),
                btn_rect.size.y,
            ),
            10.5,
            if is_selected { 600 } else { 400 },
            AlignX::Left,
            AlignY::Middle,
            if is_selected {
                Token::ACCENT
            } else {
                Token::TEXT_SECONDARY
            },
            z_text,
            DevToolsSpanSection::Breadcrumb,
            Some("Breadcrumb"),
            Some(&node.tree_path),
            true,
            None,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_breadcrumb_node_key(node_idx),
                DEBUG_LAYER,
                u32::from(z_text + 1),
                btn_rect,
            )
            .with_cursor(CursorKind::Pointer),
        );
        x += btn_w + 2.0;
    }
}

/// 发射单条左键右值属性行，并为键名与键值分别登记可选中文本跨度与 I-beam 热区。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_kv_row(
    rect: Rect,
    key: &str,
    value: &str,
    section: DevToolsSpanSection,
    clip: ClipRect,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) {
    let key_w = (rect.size.x * 0.42).clamp(64.0, 140.0);
    emitter.push_selectable(
        out,
        key,
        Rect::new(
            rect.origin.x + 6.0,
            rect.origin.y,
            (key_w - 6.0).max(0.0),
            rect.size.y,
        ),
        10.5,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_SECONDARY,
        z_text,
        section,
        Some(key),
        Some(value),
        true,
        Some(clip),
    );
    emitter.push_selectable(
        out,
        value,
        Rect::new(
            rect.origin.x + key_w + 4.0,
            rect.origin.y,
            (rect.size.x - key_w - 10.0).max(0.0),
            rect.size.y,
        ),
        10.5,
        500,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
        section,
        Some(key),
        Some(value),
        true,
        Some(clip),
    );
}

/// DevTools 文本整形回调类型别名。
type TextShaperFn<'a> = &'a mut dyn FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>;
/// DevTools 可选精确字符 X 偏移度量回调类型别名。
type CharMeasurerFn<'a> = &'a mut dyn FnMut(&str, f32, u16) -> Option<Vec<f32>>;

/// 带可选中文本跨度登记与半透明蓝选区高亮的文本发射器。
pub(super) struct SpanTextEmitter<'a> {
    spans: Vec<DevToolsSelectableSpan>,
    selection: Option<DevToolsTextSelection>,
    shaper: TextShaperFn<'a>,
    char_measurer: CharMeasurerFn<'a>,
}

impl<'a> SpanTextEmitter<'a> {
    /// 构造文本发射器供独立子面板（如 `console_emit`）复用。
    pub(super) fn new(
        selection: Option<DevToolsTextSelection>,
        shaper: TextShaperFn<'a>,
        char_measurer: CharMeasurerFn<'a>,
    ) -> Self {
        Self {
            spans: Vec::new(),
            selection,
            shaper,
            char_measurer,
        }
    }

    /// 以 [`SpanColor`] 与不透明度发射单段彩色文本（支持 ANSI 16 色与 256/TrueColor RGBA8），
    /// 返回本次塑形字形的水平推进宽度（逻辑像素）。
    #[expect(clippy::too_many_arguments)]
    pub(super) fn push_colored(
        &mut self,
        out: &mut WidgetOutput,
        text: &str,
        rect: Rect,
        size: f32,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
        color: SpanColor,
        opacity: f32,
        z: u16,
    ) -> f32 {
        if rect.size.x <= 2.0 || rect.size.y <= 2.0 || text.is_empty() {
            return 0.0;
        }
        let quads = (self.shaper)(text, rect, size, weight, align_x, align_y);
        let max_x = quads
            .iter()
            .map(|q| q.rect.max().x)
            .fold(rect.origin.x, f32::max);
        glyphs_colored(
            &quads,
            color,
            opacity,
            z,
            &mut out.primitives,
            &mut out.payloads,
        );
        (max_x - rect.origin.x).max(0.0)
    }

    /// 发射普通非可选中文本（按钮、分组标题、占位文案、菜单项等）。
    #[expect(clippy::too_many_arguments)]
    pub(super) fn push_plain(
        &mut self,
        out: &mut WidgetOutput,
        text: &str,
        rect: Rect,
        size: f32,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
        color: Token,
        z: u16,
    ) {
        if rect.size.x <= 2.0 || rect.size.y <= 2.0 || text.is_empty() {
            return;
        }
        let quads = (self.shaper)(text, rect, size, weight, align_x, align_y);
        emit_glyphs(&quads, color, z, &mut out.primitives, &mut out.payloads);
    }

    /// 发射可选中文本跨度：计算每字符精确 X 坐标表、绘制选区高亮背景并按需发射 `CursorKind::Text` 热区。
    #[expect(clippy::too_many_arguments)]
    fn push_selectable(
        &mut self,
        out: &mut WidgetOutput,
        text: &str,
        rect: Rect,
        size: f32,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
        color: Token,
        z_text: u16,
        tab_section: DevToolsSpanSection,
        key_label: Option<&str>,
        value_text: Option<&str>,
        emit_hit: bool,
        clip: Option<ClipRect>,
    ) {
        if rect.size.x <= 2.0 || rect.size.y <= 2.0 || text.is_empty() {
            return;
        }
        let quads = (self.shaper)(text, rect, size, weight, align_x, align_y);
        let char_count = text.chars().count();
        let char_xs = if let Some(measured) = (self.char_measurer)(text, size, weight) {
            if measured.len() == char_count + 1 {
                let total_w = measured.last().copied().unwrap_or(0.0).max(0.0);
                let start_x = match align_x {
                    AlignX::Left => 0.0,
                    AlignX::Center => ((rect.size.x - total_w) * 0.5).max(0.0),
                    AlignX::Right => (rect.size.x - total_w).max(0.0),
                };
                measured.into_iter().map(|v| start_x + v.max(0.0)).collect()
            } else {
                compute_char_x_offsets(text, &quads, rect, size, align_x)
            }
        } else {
            compute_char_x_offsets(text, &quads, rect, size, align_x)
        };

        let span_id = self.spans.len() as u32;
        let span = DevToolsSelectableSpan {
            id: span_id,
            rect,
            text: text.to_owned(),
            key_label: key_label.map(str::to_owned),
            value_text: value_text.map(str::to_owned),
            tab_section,
            char_xs,
        };

        if let Some(sel) = self.selection {
            if sel.span_id == span_id && !sel.is_empty() {
                if let Some(sel_rect) = span.selection_rect(sel.anchor, sel.focus) {
                    push_rgba_rect(
                        &mut out.primitives,
                        sel_rect,
                        SELECTION_HIGHLIGHT_RGBA,
                        2.0,
                        z_text.saturating_sub(1),
                    );
                }
            }
        }

        emit_glyphs(
            &quads,
            color,
            z_text,
            &mut out.primitives,
            &mut out.payloads,
        );

        if emit_hit {
            let mut hit = HitRegion::new(
                devtools_selectable_span_key(span_id),
                DEBUG_LAYER,
                u32::from(z_text),
                rect,
            )
            .with_cursor(CursorKind::Text);
            if let Some(c) = clip {
                hit = hit.with_clip(c);
            }
            out.sub_hits.push(hit);
        }

        self.spans.push(span);
    }
}

/// 根据真实字形四元组（含空白字符跳过场景）或回退估算计算每个字符边界相对 `rect.origin.x` 的 X 坐标序列（长度 `char_count + 1`）。
///
/// 优先顺序：
/// 1. `quads.len() == char_count`：直接使用每个 `GlyphQuad` 的精确左右边界；
/// 2. `quads.len() == non_whitespace_char_count`（标准 shaper 跳过空格字形）：将每个可见字符对齐至其真实
///    `GlyphQuad`，相邻字形间的连续空白按真实间隙均匀插值，消除混合中英文 + 空格时的选区漂移；
/// 3. 其余场景（无头测试空 `quads` 或合字）：按字形总宽或字号比例优雅回退。
#[must_use]
pub fn compute_char_x_offsets(
    text: &str,
    quads: &[GlyphQuad],
    rect: Rect,
    font_size: f32,
    align_x: AlignX,
) -> Vec<f32> {
    let chars: Vec<char> = text.chars().collect();
    let char_count = chars.len();
    if char_count == 0 {
        return vec![0.0];
    }

    // 情况 1：每个字符都有独立 GlyphQuad。
    if quads.len() == char_count {
        let mut xs = Vec::with_capacity(char_count + 1);
        let mut prev = 0.0_f32;
        for q in quads {
            let x = (q.rect.origin.x - rect.origin.x).max(prev);
            xs.push(x);
            prev = x;
        }
        if let Some(last) = quads.last() {
            let end_x = (last.rect.max().x - rect.origin.x).max(prev);
            xs.push(end_x);
        }
        return xs;
    }

    // 情况 2：shaper 跳过了空白字符（混合中英文含空格的典型真实场景）。
    let non_ws_count = chars.iter().filter(|c| !c.is_whitespace()).count();
    if !quads.is_empty() && quads.len() == non_ws_count {
        let space_w = (font_size.max(6.0) * 0.28).max(2.0);
        let mut xs = vec![0.0_f32; char_count + 1];
        let mut q_idx = 0usize;
        let mut i = 0usize;
        let mut cursor_x = (quads[0].rect.origin.x - rect.origin.x).max(0.0);

        // 处理前导空白。
        let leading_ws = chars.iter().take_while(|c| c.is_whitespace()).count();
        if leading_ws > 0 {
            let lead_start = (cursor_x - (leading_ws as f32) * space_w).max(0.0);
            let step = (cursor_x - lead_start) / (leading_ws as f32);
            for (k, slot) in xs.iter_mut().enumerate().take(leading_ws) {
                *slot = lead_start + (k as f32) * step;
            }
            i = leading_ws;
        }

        while i < char_count {
            if !chars[i].is_whitespace() {
                let q = &quads[q_idx];
                let left = (q.rect.origin.x - rect.origin.x).max(cursor_x);
                let right = (q.rect.max().x - rect.origin.x).max(left);
                xs[i] = left;
                cursor_x = right;
                q_idx += 1;
                i += 1;
            } else {
                let ws_start = i;
                while i < char_count && chars[i].is_whitespace() {
                    i += 1;
                }
                let ws_len = i - ws_start;
                let end_x = if q_idx < quads.len() {
                    (quads[q_idx].rect.origin.x - rect.origin.x).max(cursor_x)
                } else {
                    cursor_x + (ws_len as f32) * space_w
                };
                let step = (end_x - cursor_x) / (ws_len as f32);
                for k in 0..ws_len {
                    xs[ws_start + k] = cursor_x + (k as f32) * step;
                }
                cursor_x = end_x;
            }
        }
        xs[char_count] = cursor_x;
        return xs;
    }

    // 情况 3：合字或无头测试空 quads 回退估算。
    let mut total_weight = 0.0_f32;
    for &ch in &chars {
        total_weight += if ch.is_ascii() { 0.58 } else { 1.0 };
    }
    let (start_x, total_w) = if let (Some(first), Some(last)) = (quads.first(), quads.last()) {
        (
            (first.rect.origin.x - rect.origin.x).max(0.0),
            (last.rect.max().x - first.rect.origin.x).max(0.0),
        )
    } else {
        let est_w = (total_weight * font_size.max(6.0)).min(rect.size.x.max(0.0));
        let sx = match align_x {
            AlignX::Left => 0.0,
            AlignX::Center => ((rect.size.x - est_w) * 0.5).max(0.0),
            AlignX::Right => (rect.size.x - est_w).max(0.0),
        };
        (sx, est_w)
    };

    let mut xs = Vec::with_capacity(char_count + 1);
    xs.push(start_x);
    let mut acc = 0.0_f32;
    for &ch in &chars {
        acc += if ch.is_ascii() { 0.58 } else { 1.0 };
        let frac = if total_weight > 0.0 {
            acc / total_weight
        } else {
            1.0
        };
        xs.push(start_x + total_w * frac);
    }
    xs
}

/// 在 `DEBUG_LAYER` 顶层发射 Chrome DevTools 风格深色上下文菜单，并自动执行视口边界夹紧。
fn emit_context_menu(
    menu: &DevToolsContextMenuState,
    viewport: Vec2,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_>,
) -> (Rect, Vec<Rect>) {
    let vw = if viewport.x.is_finite() {
        viewport.x.max(120.0)
    } else {
        800.0
    };
    let vh = if viewport.y.is_finite() {
        viewport.y.max(80.0)
    } else {
        600.0
    };
    let max_chars = menu
        .items
        .iter()
        .map(|item| item.label.chars().count())
        .max()
        .unwrap_or(12);
    let desired_w = (max_chars as f32 * 7.5 + 28.0).clamp(180.0, 280.0);
    let menu_w = desired_w.min((vw - 8.0).max(120.0));
    let sep_count = menu
        .items
        .iter()
        .enumerate()
        .filter(|(i, item)| *i > 0 && item.separator_before)
        .count();
    let menu_h = CONTEXT_MENU_PAD_Y * 2.0
        + (menu.items.len() as f32) * CONTEXT_MENU_ITEM_H
        + (sep_count as f32) * CONTEXT_MENU_SEP_H;

    let max_x = (vw - menu_w - 4.0).max(4.0);
    let max_y = (vh - menu_h - 4.0).max(4.0);
    let ax = if menu.anchor.x.is_finite() {
        menu.anchor.x
    } else {
        4.0
    };
    let ay = if menu.anchor.y.is_finite() {
        menu.anchor.y
    } else {
        4.0
    };
    let menu_rect = Rect::new(ax.clamp(4.0, max_x), ay.clamp(4.0, max_y), menu_w, menu_h);

    push_rgba_rect(
        &mut out.primitives,
        menu_rect,
        CONTEXT_MENU_BG_RGBA,
        6.0,
        z_menu,
    );
    push_rgba_outline(
        &mut out.primitives,
        menu_rect,
        CONTEXT_MENU_BORDER_RGBA,
        1.0,
        z_menu + 1,
    );
    out.sub_hits.push(
        HitRegion::new(
            devtools_context_menu_key(),
            DEBUG_LAYER,
            u32::from(z_menu),
            menu_rect,
        )
        .with_cursor(CursorKind::Default),
    );

    let mut item_rects = Vec::with_capacity(menu.items.len());
    let mut cur_y = menu_rect.origin.y + CONTEXT_MENU_PAD_Y;
    for (idx, item) in menu.items.iter().enumerate() {
        if idx > 0 && item.separator_before {
            let sep_y = cur_y + (CONTEXT_MENU_SEP_H - 1.0) * 0.5;
            push_rgba_rect(
                &mut out.primitives,
                Rect::new(
                    menu_rect.origin.x + 8.0,
                    sep_y,
                    (menu_rect.size.x - 16.0).max(0.0),
                    1.0,
                ),
                CONTEXT_MENU_SEP_RGBA,
                0.0,
                z_menu + 2,
            );
            cur_y += CONTEXT_MENU_SEP_H;
        }

        let item_rect = Rect::new(
            menu_rect.origin.x + 4.0,
            cur_y,
            (menu_rect.size.x - 8.0).max(0.0),
            CONTEXT_MENU_ITEM_H,
        );
        if item.enabled && menu.hovered_index == Some(idx) {
            push_rgba_rect(
                &mut out.primitives,
                item_rect,
                CONTEXT_MENU_HOVER_RGBA,
                4.0,
                z_menu + 2,
            );
        }
        let text_color = if item.enabled {
            Token::HUD_TEXT
        } else {
            Token::TEXT_DISABLED
        };
        emitter.push_plain(
            out,
            &item.label,
            Rect::new(
                item_rect.origin.x + 8.0,
                item_rect.origin.y,
                (item_rect.size.x - 16.0).max(0.0),
                item_rect.size.y,
            ),
            11.0,
            400,
            AlignX::Left,
            AlignY::Middle,
            text_color,
            z_menu + 4,
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_context_menu_item_key(idx),
                DEBUG_LAYER,
                u32::from(z_menu + 4),
                item_rect,
            )
            .with_cursor(if item.enabled {
                CursorKind::Pointer
            } else {
                CursorKind::Default
            }),
        );
        item_rects.push(item_rect);
        cur_y += CONTEXT_MENU_ITEM_H;
    }

    (menu_rect, item_rects)
}

/// 推入直接 RGBA8 填充圆角矩形图元（经 `PrimFlags::DIRECT_RGBA_FILL` 直传，无需修改主题 LUT）。
pub(super) fn push_rgba_rect(
    primitives: &mut Vec<GpuPrimitiveInstance>,
    rect: Rect,
    rgba: [u8; 4],
    radius: f32,
    z: u16,
) {
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 || rgba[3] == 0 {
        return;
    }
    let clamped_radius = if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    };
    let mut prim = instance(
        rect,
        [clamped_radius; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.fill_token_or_uv = pack_rgba8(rgba);
    prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits(),
    );
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, 1.0);
    primitives.push(prim);
}

/// 以 4 条无重叠边条绘制直接 RGBA8 矩形线框。
fn push_rgba_outline(
    primitives: &mut Vec<GpuPrimitiveInstance>,
    rect: Rect,
    rgba: [u8; 4],
    thickness: f32,
    z: u16,
) {
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 || thickness <= 0.0 || rgba[3] == 0 {
        return;
    }
    let t = thickness
        .min(rect.size.x * 0.5)
        .min(rect.size.y * 0.5)
        .max(0.5);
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

/// 绘制 `outer` 减去 `inner` 后的 4 条无重叠环形色带（用于四层盒模型避免半透明中心叠色）。
fn push_rgba_ring(
    primitives: &mut Vec<GpuPrimitiveInstance>,
    outer: Rect,
    inner: Rect,
    rgba: [u8; 4],
    z: u16,
) {
    if outer.size.x <= 0.0 || outer.size.y <= 0.0 || rgba[3] == 0 {
        return;
    }
    let top_h = (inner.origin.y - outer.origin.y).clamp(0.0, outer.size.y);
    let bottom_h = (outer.max().y - inner.max().y).clamp(0.0, (outer.size.y - top_h).max(0.0));
    let mid_y = outer.origin.y + top_h;
    let mid_h = (outer.size.y - top_h - bottom_h).max(0.0);
    let left_w = (inner.origin.x - outer.origin.x).clamp(0.0, outer.size.x);
    let right_w = (outer.max().x - inner.max().x).clamp(0.0, (outer.size.x - left_w).max(0.0));

    if top_h > 0.0 {
        push_rgba_rect(
            primitives,
            Rect::new(outer.origin.x, outer.origin.y, outer.size.x, top_h),
            rgba,
            0.0,
            z,
        );
    }
    if bottom_h > 0.0 {
        push_rgba_rect(
            primitives,
            Rect::new(
                outer.origin.x,
                outer.max().y - bottom_h,
                outer.size.x,
                bottom_h,
            ),
            rgba,
            0.0,
            z,
        );
    }
    if mid_h > 0.0 && left_w > 0.0 {
        push_rgba_rect(
            primitives,
            Rect::new(outer.origin.x, mid_y, left_w, mid_h),
            rgba,
            0.0,
            z,
        );
    }
    if mid_h > 0.0 && right_w > 0.0 {
        push_rgba_rect(
            primitives,
            Rect::new(outer.max().x - right_w, mid_y, right_w, mid_h),
            rgba,
            0.0,
            z,
        );
    }
}

/// 将矩形在水平与垂直方向分别向内均匀收缩，保持非负宽高。
fn inset_uniform(rect: Rect, dx: f32, dy: f32) -> Rect {
    let nx = rect.origin.x + dx.min(rect.size.x * 0.5);
    let ny = rect.origin.y + dy.min(rect.size.y * 0.5);
    let nw = (rect.size.x - dx * 2.0).max(0.0);
    let nh = (rect.size.y - dy * 2.0).max(0.0);
    Rect::new(nx, ny, nw, nh)
}

/// 判断子矩形在垂直方向上是否与裁剪视口相交。
pub(super) fn rect_intersects_y(item: Rect, clip: Rect) -> bool {
    item.max().y > clip.origin.y && item.origin.y < clip.max().y
}

/// 格式化盒模型单边数值（零值显示 `"0"`，整值不带小数点）。
fn format_side_value(v: f32) -> String {
    if !v.is_finite() || v.abs() < 0.05 {
        return "0".to_owned();
    }
    if (v - v.round()).abs() < 0.05 {
        format!("{}", v.round() as i32)
    } else {
        format!("{v:.1}")
    }
}

/// 空字符串回退为 `"-"`。
fn non_empty_or_dash(s: &str) -> &str {
    if s.is_empty() { "-" } else { s }
}

/// 截断过长文本（按字符边界安全截断并附加 `"..."`）。
pub(super) fn truncate_ascii_or_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}...")
    } else {
        collected
    }
}

/// 压缩源码路径，仅保留末级文件名与行列号，避免浮动标牌过宽。
fn shorten_source_loc(loc: &str) -> &str {
    loc.rsplit(['/', '\\']).next().unwrap_or(loc)
}

#[cfg(test)]
mod tests {
    use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags};
    use unbound_icons::{FluentIcon, IconSource};
    use unbound_input::DEBUG_LAYER;
    use unbound_math::{Rect, Vec2};
    use unbound_text::GlyphQuad;
    use unbound_theme::{ThemeKind, ThemeSet, Token};

    use super::{
        DEVTOOLS_HIGHLIGHT_Z_BASE, DEVTOOLS_HIGHLIGHT_Z_MAX, DEVTOOLS_PANEL_Z_BASE,
        DEVTOOLS_PANEL_Z_MAX, compute_char_x_offsets, compute_panel_layout,
        emit_devtools_highlight_overlay, emit_devtools_panel, emit_devtools_panel_with_shaper,
    };
    use crate::devtools::{
        A11yNodeInfo, BoxModelMetrics, DEVTOOLS_MIN_RIGHT_WIDTH, DevToolsDockSide,
        DevToolsEventFilter, DevToolsHitTarget, DevToolsLocale, DevToolsNodeItem, DevToolsPanel,
        DevToolsSelectedDetail, DevToolsSnapshot, DevToolsState, DevToolsStrings, DevToolsTab,
        DevToolsTargetWindow, EventTraceEntry, PerfSummary, PerformanceSubView, PseudoStateKind,
        StyleProperty, StylePropertyGroup, ViolationEntry, decode_devtools_key,
        devtools_close_button_key, devtools_dock_menu_key, devtools_dock_option_key,
        devtools_dock_toggle_key, devtools_panel_tab_key, devtools_pick_button_key,
        devtools_search_box_key, devtools_search_clear_key, devtools_search_next_key,
        devtools_search_prev_key, devtools_toggle_box_model_key, devtools_toggle_violations_key,
        is_devtools_key,
    };
    use crate::ergonomics::AlignX;

    fn make_node(
        key: u64,
        parent_key: Option<u64>,
        depth: u16,
        has_children: bool,
    ) -> DevToolsNodeItem {
        DevToolsNodeItem {
            key,
            parent_key,
            depth,
            has_children,
            tag: "Button".to_owned(),
            label: format!("Item {key}"),
            semantic_id: None,
            display_name: None,
            tree_path: String::new(),
            world_rect: Rect::new(20.0, 40.0 + (key as f32) * 2.0, 120.0, 32.0),
            primitive_count: 3,
            has_violation: key % 10 == 0,
            is_hidden: false,
            is_portal: false,
        }
    }

    fn make_rich_snapshot(node_count: usize) -> DevToolsSnapshot {
        let mut nodes = Vec::with_capacity(node_count);
        if node_count > 0 {
            nodes.push(make_node(1, None, 0, node_count > 1));
            for i in 2..=node_count {
                nodes.push(make_node(i as u64, Some(1), 1, false));
            }
        }
        let selected = DevToolsSelectedDetail {
            key: 2,
            tag: "Button".to_owned(),
            label: "Save".to_owned(),
            semantic_id: Some("SaveButton".to_owned()),
            i18n_key: None,
            display_name: Some("Save".to_owned()),
            tree_path: "Root > SaveButton".to_owned(),
            source_loc: "crates/unbound-app/src/demo.rs:88:12".to_owned(),
            box_model: BoxModelMetrics::from_border_rect(
                Rect::new(120.0, 100.0, 180.0, 44.0),
                [8.0, 8.0, 8.0, 8.0],
                [2.0, 2.0, 2.0, 2.0],
                [6.0, 12.0, 6.0, 12.0],
            ),
            style_groups: vec![
                StylePropertyGroup {
                    title: "Layout".to_owned(),
                    properties: vec![StyleProperty {
                        name: "size".to_owned(),
                        value: "180 x 44".to_owned(),
                        swatch_rgba: None,
                    }],
                },
                StylePropertyGroup {
                    title: "Paint".to_owned(),
                    properties: vec![StyleProperty {
                        name: "fill".to_owned(),
                        value: "Token::PRIMARY (#2563EBFF)".to_owned(),
                        swatch_rgba: Some([37, 99, 235, 255]),
                    }],
                },
            ],
            a11y: Some(A11yNodeInfo {
                role: "Button".to_owned(),
                label: "Save".to_owned(),
                value: String::new(),
                description: "Save active document".to_owned(),
                bounds: Rect::new(120.0, 100.0, 180.0, 44.0),
                states: vec!["focused".to_owned()],
                actions: vec!["click".to_owned()],
                semantic_path: "Window > Toolbar > Save".to_owned(),
            }),
            primitive_count: 4,
        };
        DevToolsSnapshot {
            viewport: Vec2::new(1280.0, 720.0),
            nodes,
            selected: Some(selected),
            hovered_node_key: None,
            event_trace: vec![EventTraceEntry {
                event_kind: "PointerDown".to_owned(),
                target_key: 2,
                path: vec![2, 1],
                stopped_at: Some(2),
            }],
            violations: vec![ViolationEntry {
                node_key: 2,
                rule: "clip_overflow".to_owned(),
                message: "Child extends past parent clip rect".to_owned(),
                rect: Rect::new(120.0, 100.0, 180.0, 44.0),
            }],
            hit_region_rects: vec![Rect::new(120.0, 100.0, 180.0, 44.0)],
            perf: PerfSummary {
                fps: 120.0,
                frame_ms: 4.2,
                layout_us: 320,
                node_count,
                primitive_count: 64,
            },
            total_nodes: node_count,
            total_primitives: 64,
            ..DevToolsSnapshot::default()
        }
    }

    #[test]
    fn panel_hits_use_debug_layer_and_devtools_namespace_in_all_four_dock_modes() {
        let snapshot = make_rich_snapshot(12);
        for dock in DevToolsDockSide::ALL {
            let mut state = DevToolsState::new();
            state.open = true;
            state.dock = dock;
            state.selected_key = Some(2);
            state.target_windows = vec![
                DevToolsTargetWindow {
                    id: 1,
                    title: "Main".to_owned(),
                    is_active: true,
                    is_ghost: false,
                },
                DevToolsTargetWindow {
                    id: 2,
                    title: "Popup".to_owned(),
                    is_active: false,
                    is_ghost: true,
                },
            ];

            let emitted = emit_devtools_panel(&snapshot, &state);
            let layout = compute_panel_layout(&state, snapshot.viewport);
            assert_eq!(emitted.layout, layout);
            assert!(layout.tree_rect.size.x > 0.0 && layout.tree_rect.size.y > 0.0);
            assert!(layout.detail_rect.size.x > 0.0 && layout.detail_rect.size.y > 0.0);

            let root_hit = emitted.output.hit.as_ref().expect("panel catch-all hit");
            assert_eq!(root_hit.layer, DEBUG_LAYER);
            assert!(is_devtools_key(root_hit.node));
            assert_eq!(
                decode_devtools_key(root_hit.node),
                Some(DevToolsHitTarget::Panel)
            );

            assert!(!emitted.output.sub_hits.is_empty());
            for hit in &emitted.output.sub_hits {
                assert_eq!(hit.layer, DEBUG_LAYER, "hit must stay on DEBUG_LAYER");
                assert!(
                    is_devtools_key(hit.node),
                    "hit node {:#x} must belong to DEVTOOLS_KEY_BASE",
                    hit.node
                );
            }

            assert!(!emitted.output.primitives.is_empty());
            for prim in &emitted.output.primitives {
                let z = prim.depth_u16();
                assert!(
                    (DEVTOOLS_PANEL_Z_BASE..=DEVTOOLS_PANEL_Z_MAX).contains(&z),
                    "panel primitive depth {z} out of range"
                );
            }
        }
    }

    #[test]
    fn tree_virtualizes_large_node_list_and_ranges_stay_in_bounds() {
        let snapshot = make_rich_snapshot(200);
        let mut state = DevToolsState::new();
        state.open = true;
        state.sync_default_roots(&snapshot.nodes);
        state.selected_key = Some(2);

        let emitted = emit_devtools_panel(&snapshot, &state);
        let total_prims = emitted.output.primitives.len();
        assert!(emitted.tree_primitive_range.start <= emitted.tree_primitive_range.end);
        assert!(emitted.tree_primitive_range.end <= total_prims);
        assert!(emitted.detail_primitive_range.start <= emitted.detail_primitive_range.end);
        assert!(emitted.detail_primitive_range.end <= total_prims);
        assert!(emitted.tree_primitive_range.end <= emitted.detail_primitive_range.start);

        let tree_row_hits: Vec<_> = emitted
            .output
            .sub_hits
            .iter()
            .filter(|h| {
                matches!(
                    decode_devtools_key(h.node),
                    Some(DevToolsHitTarget::TreeRow(_))
                )
            })
            .collect();
        assert!(!tree_row_hits.is_empty());
        assert!(
            tree_row_hits.len() < 40,
            "expected virtualized slice, got {} tree row hits",
            tree_row_hits.len()
        );
        for hit in tree_row_hits {
            assert!(
                hit.clip.is_some(),
                "tree row hit must carry ClipRect for tree_rect"
            );
        }
        assert!(emitted.tree_content_height > emitted.layout.tree_rect.size.y);
    }

    #[test]
    fn all_four_tabs_emit_primitives_and_upgraded_interactive_hits() {
        let snapshot = make_rich_snapshot(8);
        let mut state = DevToolsState::new();
        state.open = true;
        state.selected_key = Some(2);
        state.show_force_state_bar = true;
        state.expanded_event_index = Some(0);
        state.record_perf_frame(6.5, 250, 420, 12, 340);
        state.record_perf_frame(14.0, 310, 500, 12, 340);
        state.record_perf_frame(21.0, 450, 720, 12, 340);

        for tab in DevToolsTab::ALL {
            state.active_tab = tab;
            let emitted = emit_devtools_panel(&snapshot, &state);
            assert!(
                !emitted.detail_primitive_range.is_empty(),
                "tab {tab:?} should emit non-empty detail primitives"
            );
            assert!(emitted.detail_content_height > 0.0);

            if tab == DevToolsTab::StylesAndLayout {
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::StyleFilterBox)
                }));
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::ForceStateToggleButton)
                }));
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node)
                        == Some(DevToolsHitTarget::ForcedPseudoStateCheckbox(
                            PseudoStateKind::Hover,
                        ))
                }));
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::CopySourceButton)
                        && h.clip.is_some()
                }));
            }
            if tab == DevToolsTab::EventsAndHealth {
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::EventsPauseButton)
                }));
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::EventsClearButton)
                }));
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node)
                        == Some(DevToolsHitTarget::EventFilterChip(
                            DevToolsEventFilter::Pointer,
                        ))
                }));
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::EventJumpTargetButton(0))
                }));
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::ViolationRow(0))
                        && h.clip.is_some()
                }));
            }
            if tab == DevToolsTab::Perf {
                // 向下滚动以覆盖底部的 Rendering 叠层开关。
                state
                    .detail_scroll
                    .set_offset_unclamped(Vec2::new(0.0, 260.0));
                let scrolled_perf = emit_devtools_panel(&snapshot, &state);
                assert!(scrolled_perf.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::ToggleLayoutBoundsButton)
                }));
                assert!(scrolled_perf.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::ToggleHitRegionsButton)
                }));
                state.detail_scroll.set_offset_unclamped(Vec2::ZERO);
            }
        }
    }

    #[test]
    fn highlight_overlay_emits_layout_bounds_hit_regions_and_zero_hit_regions() {
        let snapshot = make_rich_snapshot(6);
        let mut state = DevToolsState::new();
        state.open = true;
        state.show_box_model = true;
        state.show_violations = true;
        state.show_layout_bounds = true;
        state.show_hit_regions = true;

        let overlay = emit_devtools_highlight_overlay(&snapshot, &state);
        assert!(overlay.hit.is_none());
        assert!(overlay.sub_hits.is_empty());
        assert!(!overlay.primitives.is_empty());

        for prim in &overlay.primitives {
            let z = prim.depth_u16();
            assert!(
                (DEVTOOLS_HIGHLIGHT_Z_BASE..=DEVTOOLS_HIGHLIGHT_Z_MAX).contains(&z),
                "highlight primitive depth {z} out of range 65_000..=65_199"
            );
        }
    }

    #[test]
    fn compute_char_x_offsets_aligns_mixed_cjk_ascii_with_skipped_space_quads() {
        let text = "A \u{4E2D} B";
        let rect = Rect::new(100.0, 20.0, 200.0, 20.0);
        let make_quad = |x: f32, w: f32| GlyphQuad {
            rect: Rect::new(rect.origin.x + x, 22.0, w, 14.0),
            uv: [0.0; 4],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        };
        // 仅 3 个非空白字符生成了 GlyphQuad（空格被 shaper 跳过）。
        let quads = vec![
            make_quad(0.0, 8.0),   // 'A' -> [0, 8]
            make_quad(12.0, 14.0), // '中' -> [12, 26]
            make_quad(30.0, 8.0),  // 'B' -> [30, 38]
        ];
        let xs = compute_char_x_offsets(text, &quads, rect, 12.0, AlignX::Left);
        assert_eq!(xs.len(), 6);
        assert_eq!(xs[0], 0.0);
        assert_eq!(xs[1], 8.0);
        assert_eq!(xs[2], 12.0);
        assert_eq!(xs[3], 26.0);
        assert_eq!(xs[4], 30.0);
        assert_eq!(xs[5], 38.0);
    }

    #[test]
    fn panel_emits_selectable_spans_selection_highlight_and_clamped_context_menu() {
        use crate::devtools::{DevToolsSpanSection, DevToolsTextSelection};
        use unbound_input::CursorKind;

        let snapshot = make_rich_snapshot(6);
        let mut state = DevToolsState::new();
        state.open = true;
        state.selected_key = Some(2);
        state.sync_default_roots(&snapshot.nodes);

        let first = emit_devtools_panel(&snapshot, &state);
        assert!(!first.selectable_spans.is_empty());
        assert!(
            first
                .selectable_spans
                .iter()
                .any(|s| s.tab_section == DevToolsSpanSection::TreeRow)
        );
        assert!(
            first
                .selectable_spans
                .iter()
                .any(|s| s.tab_section == DevToolsSpanSection::StylesSource)
        );
        assert!(
            first
                .selectable_spans
                .iter()
                .any(|s| s.tab_section == DevToolsSpanSection::StylesBoxModel)
        );
        assert!(
            first
                .selectable_spans
                .iter()
                .any(|s| s.tab_section == DevToolsSpanSection::Breadcrumb)
        );

        state
            .detail_scroll
            .set_offset_unclamped(Vec2::new(0.0, 240.0));
        let scrolled = emit_devtools_panel(&snapshot, &state);
        assert!(
            scrolled
                .selectable_spans
                .iter()
                .any(|s| s.tab_section == DevToolsSpanSection::StylesIdentity)
        );
        assert!(
            scrolled
                .selectable_spans
                .iter()
                .any(|s| s.tab_section == DevToolsSpanSection::StylesProperty)
        );
        state.detail_scroll.set_offset_unclamped(Vec2::ZERO);

        let has_text_cursor_hit = first.output.sub_hits.iter().any(|h| {
            matches!(
                decode_devtools_key(h.node),
                Some(DevToolsHitTarget::SelectableSpan(_))
            ) && h.cursor == Some(CursorKind::Text)
        });
        assert!(has_text_cursor_hit);

        let src_span = first
            .selectable_spans
            .iter()
            .find(|s| s.tab_section == DevToolsSpanSection::StylesSource && s.char_count() >= 4)
            .expect("source selectable span");
        state.selectable_spans = first.selectable_spans.clone();
        state.text_selection = Some(DevToolsTextSelection {
            span_id: src_span.id,
            anchor: 0,
            focus: 4,
            dragging: false,
        });
        state.open_tree_context_menu(&snapshot, 1, Vec2::new(1275.0, 715.0));

        let second = emit_devtools_panel(&snapshot, &state);
        assert!(second.context_menu_rect.size.x >= 120.0);
        assert!(second.context_menu_rect.max().x <= snapshot.viewport.x);
        assert!(second.context_menu_rect.max().y <= snapshot.viewport.y);
        assert_eq!(
            second.context_menu_item_rects.len(),
            state.context_menu.items.len()
        );
        assert!(second.output.sub_hits.iter().any(|h| {
            decode_devtools_key(h.node) == Some(DevToolsHitTarget::ContextMenu)
                && h.layer == DEBUG_LAYER
        }));
        assert!(second.output.sub_hits.iter().any(|h| {
            decode_devtools_key(h.node) == Some(DevToolsHitTarget::ContextMenuItem(0))
                && h.layer == DEBUG_LAYER
        }));
    }

    #[test]
    fn performance_panel_emits_wide_and_narrow_layouts_tlsf_grid_and_unavailable_reasons() {
        use crate::performance_monitor::{
            CapturedPass, CapturedPrimitive, CapturedResourcePreview, FrameCaptureSnapshot,
            MetricAvailability, OverdrawSummary, RamLedger, TelemetryMode, VramLedgerSnapshot,
        };
        use crate::scroll::ScrollPersistence;
        use unbound_gpu::{TlsfBlockSegment, TlsfBlockState, TlsfTopologySnapshot};

        let mut snapshot = make_rich_snapshot(6);
        snapshot.telemetry_mode = TelemetryMode::Live;
        snapshot.ram_ledger = Some(RamLedger {
            process_availability: MetricAvailability::unavailable("unsupported_platform"),
            ui_world_bytes: 4096,
            layout_cache_bytes: 8192,
            ..RamLedger::default()
        });
        snapshot.vram_ledger = Some(VramLedgerSnapshot {
            availability: MetricAvailability::unavailable("software_rasterizer"),
            is_software_rasterizer: true,
            ..VramLedgerSnapshot::default()
        });
        snapshot.tlsf_topology = Some(TlsfTopologySnapshot {
            generation: 3,
            capacity_bytes: 1024,
            used_bytes: 512,
            quarantined_bytes: 256,
            free_bytes: 256,
            largest_free_bytes: 128,
            block_count: 4,
            free_block_count: 2,
            fragmentation_ratio: 0.5,
            segments: vec![
                TlsfBlockSegment {
                    offset: 0,
                    size: 512,
                    state: TlsfBlockState::Allocated,
                },
                TlsfBlockSegment {
                    offset: 512,
                    size: 256,
                    state: TlsfBlockState::Quarantined,
                },
                TlsfBlockSegment {
                    offset: 768,
                    size: 256,
                    state: TlsfBlockState::Free,
                },
            ],
        });
        snapshot.frame_capture = Some(FrameCaptureSnapshot {
            frame_id: 10,
            viewport: [1280.0, 720.0],
            cpu_total_ms: 3.4,
            gpu_total_ms: Some(1.2),
            incremental_upload: true,
            total_primitives: 2,
            visible_primitives: 1,
            culled_primitives: 1,
            recorded_draw_calls: 2,
            indirect_draw_runs: 1,
            passes: vec![CapturedPass {
                name: "Ui".to_owned(),
                layer: "Ui".to_owned(),
                primitive_count: 2,
                draw_calls: 2,
                gpu_ms: Some(1.2),
            }],
            primitives: vec![
                CapturedPrimitive {
                    index: 0,
                    prim_type: "RoundedRect".to_owned(),
                    layer: "Ui".to_owned(),
                    bounds: [40.0, 50.0, 120.0, 44.0],
                    node_key: Some(2),
                    source_location: None,
                    culled: false,
                },
                CapturedPrimitive {
                    index: 1,
                    prim_type: "Glyph".to_owned(),
                    layer: "Ui".to_owned(),
                    bounds: [0.0, 0.0, 0.0, 0.0],
                    node_key: None,
                    source_location: None,
                    culled: true,
                },
            ],
            truncated: false,
            overdraw: OverdrawSummary {
                avg_overdraw: 1.5,
                max_overdraw: 3,
                ..OverdrawSummary::default()
            },
            resources: vec![CapturedResourcePreview {
                name: "glyph_atlas".to_owned(),
                category: "atlas".to_owned(),
                width: 2048,
                height: 2048,
                bytes: 4 * 1024 * 1024,
            }],
        });

        let mut state = DevToolsState::new();
        state.open = true;
        state.active_panel = DevToolsPanel::Performance;
        state.dock = DevToolsDockSide::Undocked;

        // 1. 宽屏（1280px）三大子视图与显式 Unavailable 渲染验证。
        for view in PerformanceSubView::ALL {
            state.active_perf_view = view;
            let mut texts = Vec::new();
            let emitted = emit_devtools_panel_with_shaper(&snapshot, &state, |t, _, _, _, _, _| {
                texts.push(t.to_owned());
                Vec::new()
            });
            assert!(!emitted.detail_primitive_range.is_empty());
            assert_eq!(emitted.output.scroll_areas.len(), 1);
            assert_eq!(
                emitted.output.scroll_areas[0].persistence,
                ScrollPersistence::Ephemeral
            );
            assert!(emitted.output.sub_hits.iter().any(|h| {
                decode_devtools_key(h.node)
                    == Some(DevToolsHitTarget::PanelTab(DevToolsPanel::Performance))
            }));
            assert!(emitted.output.sub_hits.iter().any(|h| {
                decode_devtools_key(h.node) == Some(DevToolsHitTarget::PerfSubViewTab(view))
            }));
            if view == PerformanceSubView::MemoryVram {
                assert!(
                    texts
                        .iter()
                        .any(|t| t.contains("Unavailable (unsupported_platform)")),
                    "must render explicit RAM unavailable reason, got: {texts:?}"
                );
                assert!(
                    texts
                        .iter()
                        .any(|t| t.contains("Unavailable (software_rasterizer)")),
                    "must render explicit VRAM unavailable reason, got: {texts:?}"
                );
                // 宽屏 TLSF 格子图至少发射 128 个单元格图元。
                assert!(
                    emitted.detail_primitive_range.len() >= 128,
                    "wide TLSF grid should emit >= 128 bucket primitives, got {}",
                    emitted.detail_primitive_range.len()
                );
            }
            if view == PerformanceSubView::FrameCapture {
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::CapturePassRow(0))
                }));
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::CapturePrimitiveRow(0))
                }));
                assert!(emitted.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node)
                        == Some(DevToolsHitTarget::CapturePrimitiveJumpButton(0))
                }));
            }
        }

        // 2. 窄停靠栏（Right 380px）堆叠流式布局与 48 格紧凑 TLSF 色带。
        state.dock = DevToolsDockSide::Right;
        state.panel_size = 380.0;
        state.active_perf_view = PerformanceSubView::MemoryVram;
        let narrow_mem = emit_devtools_panel(&snapshot, &state);
        assert!(narrow_mem.detail_primitive_range.len() >= 48);
        assert!(narrow_mem.detail_content_height > 200.0);

        // 3. Frame Capture 选中图元时，画布高亮覆盖层必须绘制其 bounds 包围盒。
        state.active_perf_view = PerformanceSubView::FrameCapture;
        state.selected_capture_primitive = Some(0);
        state.show_box_model = false;
        state.show_violations = false;
        let hl = emit_devtools_highlight_overlay(&snapshot, &state);
        assert!(
            !hl.primitives.is_empty(),
            "selected CapturedPrimitive should emit canvas highlight bounds"
        );
        assert!(hl.hit.is_none());
        assert!(hl.sub_hits.is_empty());
    }

    fn rect_inside(inner: Rect, outer: Rect) -> bool {
        const EPS: f32 = 1e-3;
        inner.origin.x >= outer.origin.x - EPS
            && inner.origin.y >= outer.origin.y - EPS
            && inner.max().x <= outer.max().x + EPS
            && inner.max().y <= outer.max().y + EPS
    }

    fn prim_rect(prim: &GpuPrimitiveInstance) -> Rect {
        Rect::new(
            prim.local_pos[0],
            prim.local_pos[1],
            prim.size[0],
            prim.size[1],
        )
    }

    fn prim_matches_rect(prim: &GpuPrimitiveInstance, rect: Rect) -> bool {
        const EPS: f32 = 0.5;
        (prim.local_pos[0] - rect.origin.x).abs() < EPS
            && (prim.local_pos[1] - rect.origin.y).abs() < EPS
            && (prim.size[0] - rect.size.x).abs() < EPS
            && (prim.size[1] - rect.size.y).abs() < EPS
    }

    fn prim_has_direct_rgba_fill(prim: &GpuPrimitiveInstance) -> bool {
        let (_, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
        PrimFlags(flags).contains(PrimFlags::DIRECT_RGBA_FILL)
    }

    fn fluent_icon_of(source: &IconSource) -> Option<FluentIcon> {
        match source {
            IconSource::Fluent { icon, .. } => Some(*icon),
            _ => None,
        }
    }

    fn find_hit_rect(emitted: &super::DevToolsPanelOutput, key: u64) -> Rect {
        emitted
            .output
            .sub_hits
            .iter()
            .find(|h| h.node == key)
            .map(|h| h.bounds)
            .unwrap_or_else(|| panic!("expected hit region for key {key:#x}"))
    }

    #[test]
    fn toolbar_and_search_emit_vector_icons_within_panel_z_and_without_ascii_dropdown_markers() {
        let snapshot = make_rich_snapshot(8);
        let target_windows = vec![
            DevToolsTargetWindow {
                id: 1,
                title: "Main".to_owned(),
                is_active: true,
                is_ghost: false,
            },
            DevToolsTargetWindow {
                id: 2,
                title: "InspectorTarget".to_owned(),
                is_active: false,
                is_ghost: false,
            },
        ];

        for panel in DevToolsPanel::ALL {
            let mut state = DevToolsState::new();
            state.open = true;
            state.active_panel = panel;
            state.dock = DevToolsDockSide::Right;
            state.panel_size = 520.0;
            state.search_query = "Item".to_owned();
            state.dock_menu_open = true;
            state.target_windows = target_windows.clone();

            let mut texts = Vec::new();
            let emitted = emit_devtools_panel_with_shaper(&snapshot, &state, |t, _, _, _, _, _| {
                texts.push(t.to_owned());
                Vec::new()
            });

            assert!(
                !emitted.output.icons.is_empty(),
                "panel {panel:?} must emit vector icon commands"
            );
            for icon_cmd in &emitted.output.icons {
                assert!(
                    (DEVTOOLS_PANEL_Z_BASE..=DEVTOOLS_PANEL_Z_MAX).contains(&icon_cmd.options.z),
                    "icon z={} in {panel:?} must stay within DEVTOOLS_PANEL_Z_BASE..=MAX",
                    icon_cmd.options.z
                );
                assert!(
                    icon_cmd.rect.size.x > 0.0 && icon_cmd.rect.size.y > 0.0,
                    "icon rect {:?} in {panel:?} must have positive dimensions",
                    icon_cmd.rect
                );
            }

            // 严禁残留旧版 ASCII 下拉箭头 " v" 或星号前缀 "* "。
            for text in &texts {
                assert!(
                    !text.ends_with(" v"),
                    "panel {panel:?} emitted legacy ASCII dropdown marker in {text:?}"
                );
                assert!(
                    !text.starts_with("* "),
                    "panel {panel:?} emitted legacy ASCII check prefix in {text:?}"
                );
            }

            let emitted_icons: Vec<FluentIcon> = emitted
                .output
                .icons
                .iter()
                .filter_map(|cmd| fluent_icon_of(&cmd.source))
                .collect();
            assert!(emitted_icons.contains(&FluentIcon::Inspect));
            assert!(emitted_icons.contains(&FluentIcon::Close));
            match panel {
                DevToolsPanel::Elements => {
                    assert!(emitted_icons.contains(&FluentIcon::Search));
                    assert!(emitted_icons.contains(&FluentIcon::Layers));
                    assert!(emitted_icons.contains(&FluentIcon::Shield));
                }
                DevToolsPanel::Console => {
                    assert!(emitted_icons.contains(&FluentIcon::Terminal));
                }
                DevToolsPanel::Performance => {
                    assert!(emitted_icons.contains(&FluentIcon::Dot));
                    assert!(emitted_icons.contains(&FluentIcon::Image));
                    assert!(emitted_icons.contains(&FluentIcon::Refresh));
                }
            }
        }
    }

    #[test]
    fn toolbar_narrow_240px_preserves_all_seven_core_hits_without_overlap_or_clipping() {
        let snapshot = make_rich_snapshot(6);
        let mut state = DevToolsState::new();
        state.open = true;
        state.dock = DevToolsDockSide::Right;
        state.panel_size = DEVTOOLS_MIN_RIGHT_WIDTH;
        state.active_panel = DevToolsPanel::Elements;

        let emitted = emit_devtools_panel(&snapshot, &state);
        let toolbar = emitted.layout.toolbar_rect;
        assert!(
            toolbar.size.x <= DEVTOOLS_MIN_RIGHT_WIDTH + 1e-3,
            "toolbar width {} should not exceed DEVTOOLS_MIN_RIGHT_WIDTH",
            toolbar.size.x
        );

        let core_keys = [
            ("pick", devtools_pick_button_key()),
            (
                "elements_tab",
                devtools_panel_tab_key(DevToolsPanel::Elements),
            ),
            (
                "performance_tab",
                devtools_panel_tab_key(DevToolsPanel::Performance),
            ),
            ("box_model", devtools_toggle_box_model_key()),
            ("violations", devtools_toggle_violations_key()),
            ("dock", devtools_dock_toggle_key()),
            ("close", devtools_close_button_key()),
        ];

        let mut rects: Vec<(&str, Rect)> = Vec::with_capacity(core_keys.len());
        for (name, key) in core_keys {
            let rect = find_hit_rect(&emitted, key);
            assert!(
                rect.size.x >= 18.0,
                "narrow 240px toolbar hit '{name}' width {} must be >= 18.0",
                rect.size.x
            );
            assert!(
                rect_inside(rect, toolbar),
                "narrow 240px toolbar hit '{name}' ({rect:?}) must stay inside toolbar {toolbar:?}"
            );
            rects.push((name, rect));
        }

        // 按水平起点排序并断言所有相邻热区水平区间零重叠。
        rects.sort_by(|a, b| a.1.origin.x.total_cmp(&b.1.origin.x));
        for pair in rects.windows(2) {
            let (left_name, left_rect) = pair[0];
            let (right_name, right_rect) = pair[1];
            assert!(
                left_rect.max().x <= right_rect.origin.x + 1e-3,
                "hits '{left_name}' and '{right_name}' overlap: {left_rect:?} / {right_rect:?}"
            );
        }
    }

    #[test]
    fn toolbar_active_states_use_soft_primary_fill_and_violation_dot_indicator() {
        let snapshot = make_rich_snapshot(6);
        let mut state = DevToolsState::new();
        state.open = true;
        state.dock = DevToolsDockSide::Right;
        state.panel_size = 420.0;
        state.pick_mode = true;
        state.show_box_model = true;
        state.show_violations = true;

        let emitted = emit_devtools_panel(&snapshot, &state);
        let primary_raw = u32::from(Token::PRIMARY.raw());
        let primary_soft_raw = u32::from(Token::PRIMARY_SOFT.raw());
        let error_raw = u32::from(Token::ERROR.raw());

        for (name, key) in [
            ("pick", devtools_pick_button_key()),
            ("box_model", devtools_toggle_box_model_key()),
            ("violations", devtools_toggle_violations_key()),
        ] {
            let rect = find_hit_rect(&emitted, key);
            let bg_prims: Vec<&GpuPrimitiveInstance> = emitted
                .output
                .primitives
                .iter()
                .filter(|p| prim_matches_rect(p, rect) && !prim_has_direct_rgba_fill(p))
                .collect();
            assert!(
                !bg_prims.iter().any(|p| p.fill_token_or_uv == primary_raw),
                "active toolbar button '{name}' must not use solid Token::PRIMARY background"
            );
            assert!(
                bg_prims
                    .iter()
                    .any(|p| p.fill_token_or_uv == primary_soft_raw),
                "active toolbar button '{name}' must use Token::PRIMARY_SOFT soft highlight"
            );
        }

        // 存在违规项时，体检按钮右上角必须发射 Token::ERROR 提示圆点。
        let health_rect = find_hit_rect(&emitted, devtools_toggle_violations_key());
        let has_error_dot = emitted.output.primitives.iter().any(|p| {
            !prim_has_direct_rgba_fill(p)
                && p.fill_token_or_uv == error_raw
                && p.size[0] <= 8.0
                && p.size[1] <= 8.0
                && rect_inside(prim_rect(p), health_rect)
        });
        assert!(
            has_error_dot,
            "violations button must show an error indicator dot when violations exist"
        );

        // 清空违规项后不应再发射错误提示圆点。
        let mut clean_snapshot = snapshot;
        clean_snapshot.violations.clear();
        let clean_emitted = emit_devtools_panel(&clean_snapshot, &state);
        let clean_health_rect = find_hit_rect(&clean_emitted, devtools_toggle_violations_key());
        let clean_has_dot = clean_emitted.output.primitives.iter().any(|p| {
            !prim_has_direct_rgba_fill(p)
                && p.fill_token_or_uv == error_raw
                && p.size[0] <= 8.0
                && p.size[1] <= 8.0
                && rect_inside(prim_rect(p), clean_health_rect)
        });
        assert!(
            !clean_has_dot,
            "violations button must omit error dot when no violations exist"
        );
    }

    #[test]
    fn dock_dropdown_menu_adapts_to_theme_overlay_bg_and_emits_check_and_side_icons() {
        let snapshot = make_rich_snapshot(4);
        let mut state = DevToolsState::new();
        state.open = true;
        state.dock = DevToolsDockSide::Right;
        state.dock_menu_open = true;

        let emitted = emit_devtools_panel(&snapshot, &state);
        let menu_rect = find_hit_rect(&emitted, devtools_dock_menu_key());

        let menu_bg = emitted
            .output
            .primitives
            .iter()
            .find(|p| prim_matches_rect(p, menu_rect))
            .expect("dock dropdown must emit background surface primitive");
        assert!(
            !prim_has_direct_rgba_fill(menu_bg),
            "dock dropdown background must use semantic theme token instead of hardcoded RGBA"
        );
        assert_eq!(
            menu_bg.fill_token_or_uv,
            u32::from(Token::OVERLAY_BG.raw()),
            "dock dropdown background must bind to Token::OVERLAY_BG"
        );

        // 明/暗两套主题解析 Token::OVERLAY_BG 必须产出不同底色。
        let theme_set = ThemeSet::default_set();
        let light_bg = theme_set.palette(ThemeKind::Light).color(Token::OVERLAY_BG);
        let dark_bg = theme_set.palette(ThemeKind::Dark).color(Token::OVERLAY_BG);
        assert_ne!(
            light_bg, dark_bg,
            "Token::OVERLAY_BG must resolve to distinct colors in Light and Dark themes"
        );

        // 四项停靠热区全部位于菜单内。
        for side in DevToolsDockSide::ALL {
            let item_rect = find_hit_rect(&emitted, devtools_dock_option_key(side));
            assert!(
                rect_inside(item_rect, menu_rect),
                "dock menu option {side:?} ({item_rect:?}) must lie inside menu {menu_rect:?}"
            );
        }

        // 菜单内发射 1 枚当前选中 Check 图标与 4 枚停靠方向图标。
        let menu_icons: Vec<FluentIcon> = emitted
            .output
            .icons
            .iter()
            .filter(|cmd| rect_inside(cmd.rect, menu_rect))
            .filter_map(|cmd| fluent_icon_of(&cmd.source))
            .collect();
        let check_count = menu_icons
            .iter()
            .filter(|&&icon| icon == FluentIcon::Check)
            .count();
        assert_eq!(
            check_count, 1,
            "active dock side must emit exactly 1 Check icon"
        );
        assert!(menu_icons.contains(&FluentIcon::Window));
        assert!(menu_icons.contains(&FluentIcon::PanelLeft));
        assert!(menu_icons.contains(&FluentIcon::PanelBottom));
        assert!(menu_icons.contains(&FluentIcon::PanelRight));
    }

    #[test]
    fn toolbar_and_search_tooltips_follow_hover_locale_bounds_and_suppress_when_menu_open() {
        let snapshot = make_rich_snapshot(6);

        let emit_texts = |state: &DevToolsState| -> (Rect, Vec<(String, Rect)>) {
            let mut texts = Vec::new();
            let emitted =
                emit_devtools_panel_with_shaper(&snapshot, state, |t, rect, _, _, _, _| {
                    texts.push((t.to_owned(), rect));
                    Vec::new()
                });
            (emitted.layout.panel_rect, texts)
        };

        for locale in [DevToolsLocale::EnUs, DevToolsLocale::ZhCn] {
            let strings = DevToolsStrings::for_locale(locale);
            let hover_cases = [
                (devtools_pick_button_key(), strings.tooltip_pick),
                (devtools_dock_toggle_key(), strings.tooltip_dock),
                (devtools_close_button_key(), strings.tooltip_close),
                (devtools_search_clear_key(), strings.tooltip_search_clear),
            ];

            for (target_key, expected_tip) in hover_cases {
                let mut state = DevToolsState::new();
                state.open = true;
                state.locale = locale;
                state.search_query = "Item".to_owned();
                state.hovered_key = Some(target_key);

                let (panel_rect, texts) = emit_texts(&state);
                let tip_rect = texts
                    .iter()
                    .find(|(text, _)| text == expected_tip)
                    .map(|(_, rect)| *rect)
                    .unwrap_or_else(|| {
                        panic!("expected tooltip {expected_tip:?} for locale {locale:?}")
                    });
                assert!(
                    rect_inside(tip_rect, panel_rect),
                    "tooltip {expected_tip:?} rect {tip_rect:?} must stay inside {panel_rect:?}"
                );
            }
        }

        // 下拉菜单展开时自动抑制 Tooltip。
        let mut dock_open_state = DevToolsState::new();
        dock_open_state.open = true;
        dock_open_state.dock_menu_open = true;
        dock_open_state.hovered_key = Some(devtools_pick_button_key());
        let en = DevToolsStrings::for_locale(DevToolsLocale::EnUs);
        let (_, dock_texts) = emit_texts(&dock_open_state);
        assert!(
            !dock_texts.iter().any(|(t, _)| t == en.tooltip_pick),
            "tooltip must be suppressed while dock_menu_open is true"
        );

        // 右键菜单展开时自动抑制 Tooltip。
        let mut ctx_open_state = DevToolsState::new();
        ctx_open_state.open = true;
        ctx_open_state.context_menu.open = true;
        ctx_open_state.hovered_key = Some(devtools_pick_button_key());
        let (_, ctx_texts) = emit_texts(&ctx_open_state);
        assert!(
            !ctx_texts.iter().any(|(t, _)| t == en.tooltip_pick),
            "tooltip must be suppressed while context_menu.open is true"
        );
    }

    #[test]
    fn search_bar_toggles_navigation_buttons_by_query_presence() {
        let snapshot = make_rich_snapshot(8);

        // 1. 无查询词（空串或纯空白）时仅发射搜索框与前置 Search 图标，不发射 prev/next/clear。
        for empty_query in ["", "   "] {
            let mut state = DevToolsState::new();
            state.open = true;
            state.search_query = empty_query.to_owned();
            let emitted = emit_devtools_panel(&snapshot, &state);
            let search_rect = emitted.layout.search_rect;

            assert!(
                emitted
                    .output
                    .sub_hits
                    .iter()
                    .any(|h| h.node == devtools_search_box_key()),
                "search box hit must be present when query is {empty_query:?}"
            );
            for hidden_key in [
                devtools_search_prev_key(),
                devtools_search_next_key(),
                devtools_search_clear_key(),
            ] {
                assert!(
                    !emitted.output.sub_hits.iter().any(|h| h.node == hidden_key),
                    "search hit {hidden_key:#x} must be omitted for query {empty_query:?}"
                );
            }
            assert!(
                emitted.output.icons.iter().any(|cmd| {
                    rect_inside(cmd.rect, search_rect)
                        && fluent_icon_of(&cmd.source) == Some(FluentIcon::Search)
                }),
                "leading Search icon must always be emitted in search bar"
            );
        }

        // 2. 有查询词时发射前置 Search 图标与右侧 prev/next/clear 3 枚按钮热区及矢量图标。
        let mut active_state = DevToolsState::new();
        active_state.open = true;
        active_state.search_query = "Item".to_owned();
        let emitted = emit_devtools_panel(&snapshot, &active_state);
        let search_rect = emitted.layout.search_rect;

        for expected_key in [
            devtools_search_box_key(),
            devtools_search_prev_key(),
            devtools_search_next_key(),
            devtools_search_clear_key(),
        ] {
            let hit_rect = find_hit_rect(&emitted, expected_key);
            assert!(
                rect_inside(hit_rect, search_rect),
                "search hit {expected_key:#x} ({hit_rect:?}) must stay inside {search_rect:?}"
            );
        }

        let search_icons: Vec<FluentIcon> = emitted
            .output
            .icons
            .iter()
            .filter(|cmd| rect_inside(cmd.rect, search_rect))
            .filter_map(|cmd| fluent_icon_of(&cmd.source))
            .collect();
        assert!(search_icons.contains(&FluentIcon::Search));
        assert!(search_icons.contains(&FluentIcon::ChevronUp));
        assert!(search_icons.contains(&FluentIcon::ChevronDown));
        assert!(search_icons.contains(&FluentIcon::Close));
    }
}
