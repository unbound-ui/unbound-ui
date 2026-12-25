//! Chrome 风格可视化 UI 调试工具（DevTools）纯数据只读快照与状态机模型。
//!
//! 本模块仅依赖 `unbound-widgets` 既有底层基础能力（`unbound-math`、`rustc-hash` 与
//! [`unbound_widgets::scroll`]），严禁反向依赖 `unbound-app`、`unbound-world` 或 `unbound-layout`。
//!
//! 关键架构契约：
//! * **高位保留键命名空间**：所有面板交互部件的热区键均落在 [`DEVTOOLS_KEY_BASE`]
//!   （高 32 位 `0xDEAD_7001`）内，便于运行时在事件入口最前段快速拦截并短路。
//! * **显式瞬态滚动（ADR-0062）**：树区与详情区的滚动状态均强制标注
//!   [`ScrollPersistence::Ephemeral`]，绝不进入跨重启持久化快照或引入磁盘 I/O。
//! * **无损搜索过滤**：输入过滤词时按 `tag` / `label` / `display_name` / `semantic_id` /
//!   `#key` 忽略大小写匹配并自动保留全部祖先路径，不破坏用户原有的 `expanded_keys` 展开集合；
//!   清空搜索词后无损恢复。
//! * **顶层视口切分与四态停靠**：支持 `Right` / `Bottom` / `Left` / `Undocked` 四态停靠，
//!   停靠面板从 `y = 0.0` 起占据宿主最高层级分栏，并通过 [`DevToolsState::content_viewport`]
//!   为宿主应用计算安全非重叠的内容视口。

use std::collections::VecDeque;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use unbound_gpu::data::ImageChannelMask;
use unbound_gpu::{GpuVramInventorySnapshot, TlsfTopologySnapshot, VramCategory, VramSubItem};
use unbound_math::{Rect, Vec2};
use unbound_text::ansi::AnsiSpan;
use unbound_text::search::{SearchField, SearchMatcher};

use unbound_widgets::TextEditState;
use unbound_widgets::performance_monitor::{
    CpuStageTiming, FrameCaptureSnapshot, GpuStageTiming, PerformanceRecordingSummary, RamLedger,
    TelemetryMode, VramLedgerSnapshot,
};
use unbound_widgets::scroll::{ScrollPersistence, ScrollState, ScrollableArea};

mod console_emit;
mod emit;
mod exploded_hud;
mod frame_emit;
mod i18n;
mod list_transitions;
mod perf_emit;
mod texture_inspector;
mod tree_bridge;
mod vram_emit;
pub mod widget_adapter;

pub use frame_emit::{
    FRAME_MEDIUM_BREAKPOINT, FRAME_WIDE_BREAKPOINT, FrameLayoutTier, FramePanelLayout,
    build_compare_slot_b_options, capture_has_warnings, compute_frame_panel_layout,
    compute_frame_shell_layout, frame_texture_inspector_keys, resolve_frame_texture_source,
    resolve_visible_frame_events,
};
pub use i18n::DevToolsStrings;
pub use texture_inspector::{
    TEXTURE_INSPECTOR_CHANNEL_FOLD_WIDTH, TEXTURE_INSPECTOR_CTRL_HEIGHT,
    TEXTURE_INSPECTOR_MAX_ZOOM, TEXTURE_INSPECTOR_MIN_ZOOM, TextureInspectorCaps,
    TextureInspectorEmitResult, TextureInspectorKeys, TextureInspectorSource,
    TextureInspectorState, diagnostic_mode_label, format_compare_resolution_mismatch_badge,
    format_compare_resolution_mismatch_compact,
};
pub use tree_bridge::*;
pub use unbound_gpu::VramCategory as DevToolsVramCategory;
use unbound_i18n::Locale;
pub use vram_emit::{
    VRAM_CATEGORY_COLORS, VRAM_MAX_OVERLAY_BOUNDS, VRAM_PAGE_SOFT_CAP, VRAM_ROW_HEIGHT,
    VRAM_VIRTUAL_OVERSCAN, VramPreviewBinding, VramVisibleRowKind, compute_vram_list_columns,
    format_vram_resource_display_name, format_vram_selected_props_summary,
    format_vram_summary_json, format_vram_summary_markdown, resolve_vram_visible_rows,
    vram_category_label, vram_props_area_rect, vram_props_body_rect, vram_resource_icon,
};

pub use console_emit::{
    CONSOLE_ROW_HEIGHT, CONSOLE_SUB_TOOLBAR_HEIGHT, compute_console_content_height,
    emit_console_panel_standalone,
};
pub use emit::{
    DEVTOOLS_HIGHLIGHT_Z_BASE, DEVTOOLS_HIGHLIGHT_Z_MAX, DEVTOOLS_PANEL_Z_BASE,
    DEVTOOLS_PANEL_Z_MAX, DEVTOOLS_TOOLBAR_HEIGHT, DevToolsPanelLayout, DevToolsPanelOutput,
    DevToolsZLayer, ExplodedHighlightOutput, ExplodedHighlightProjection, ExplodedWorldHighlights,
    build_panel_tabs_desc, compute_char_x_offsets, compute_detail_content_height,
    compute_panel_layout, compute_tree_content_height, emit_devtools_exploded_highlight_overlay,
    emit_devtools_exploded_highlight_overlay_with_text_ctx, emit_devtools_highlight_overlay,
    emit_devtools_highlight_overlay_with_text_ctx, emit_devtools_panel,
    emit_devtools_panel_with_surface_context, emit_devtools_panel_with_text_ctx,
    estimate_panel_tabs_rect, project_exploded_box_screen_aabb,
};
pub use exploded_hud::{
    EXPLODED_HUD_BOTTOM_HEIGHT, EXPLODED_HUD_BOTTOM_SCOPE_ID, EXPLODED_HUD_FILTER_MENU_SCOPE_ID,
    EXPLODED_HUD_FOCUS_SCOPE_ID, EXPLODED_HUD_KEY_BASE, EXPLODED_HUD_KEY_MASK,
    EXPLODED_HUD_NARROW_BREAKPOINT, EXPLODED_HUD_OVERFLOW_MENU_SCOPE_ID, EXPLODED_HUD_TOP_HEIGHT,
    EXPLODED_HUD_TOP_SCOPE_ID, EXPLODED_HUD_Z_BASE, EXPLODED_HUD_Z_MAX, EXPLODED_VIEWPORT_FOCUS_ID,
    EXPLODED_Z_SPACING_FINE_STEP, EXPLODED_Z_SPACING_MAX, EXPLODED_Z_SPACING_MIN,
    EXPLODED_Z_SPACING_STEP, ExplodedCameraPreset, ExplodedGroupingMode, ExplodedHudControl,
    ExplodedHudLayerRow, ExplodedHudLayout, ExplodedHudOutput, ExplodedHudState,
    ExplodedProjectionMode, decode_exploded_hud_key, emit_exploded_hud,
    emit_exploded_hud_with_surface_context, emit_exploded_hud_with_text_ctx,
    exploded_filter_menu_controls, exploded_overflow_menu_controls, is_exploded_hud_focus_id,
    is_exploded_hud_key, z_spacing_from_slider_x,
};
pub use widget_adapter::{
    DevToolsFocusVisualEntry, DevToolsWidgetAdapter, FocusPayload, ellipsize_text_line,
    estimate_headless_text_width, is_cjk_wide_char, measure_text_line,
};

/// Elements 元素树单行高度（像素，与 `emit.rs::TREE_ROW_HEIGHT` 保持一致）。
pub const DEVTOOLS_TREE_ROW_HEIGHT: f32 = 24.0;

/// DevTools 面板顶层焦点作用域与各面板搜索/过滤输入框的稳定焦点标识。
pub const DEVTOOLS_FOCUS_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0001);
/// DevTools 面板容器自身焦点标识（与 [`DEVTOOLS_FOCUS_SCOPE_ID`] 同源）。
pub const DEVTOOLS_PANEL_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0001);
/// Elements 面板搜索框焦点标识。
pub const DEVTOOLS_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0002);
/// Elements Styles 子页签样式过滤框焦点标识。
pub const DEVTOOLS_STYLE_FILTER_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0003);
/// Console 面板日志搜索框焦点标识。
pub const DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0004);
/// VRAM 面板显存搜索框焦点标识。
pub const DEVTOOLS_VRAM_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0005);
/// Elements 元素树地标焦点作用域。
pub const DEVTOOLS_ELEMENTS_TREE_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0010);
/// Elements 虚拟化元素树容器级单焦点标识（配合 `ActiveDescendant` + `BringIntoView`）。
pub const DEVTOOLS_ELEMENTS_TREE_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0010);
/// Elements 详情区地标焦点作用域（涵盖子 Tab、伪状态、盒模型与事件列表）。
pub const DEVTOOLS_ELEMENTS_DETAIL_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0011);
/// Elements 详情子 Tab 条水平 `Roving` 焦点作用域。
pub const DEVTOOLS_ELEMENTS_TABS_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0012);
/// Elements Styles 页签四层盒模型图示焦点标识。
pub const DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0013);
/// Elements Events & Health 页签事件列表容器级单焦点标识。
pub const DEVTOOLS_ELEMENTS_EVENTS_LIST_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0014);
/// Performance 子视图 Tab 条水平 `Roving` 焦点作用域。
pub const DEVTOOLS_PERF_TABS_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0020);
/// Performance 主工作区/Pass/图元列表地标焦点作用域。
pub const DEVTOOLS_PERF_LIST_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0021);
/// Performance 主工作区/Pass/图元列表容器级单焦点标识。
pub const DEVTOOLS_PERF_LIST_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0021);
/// Console 级别与来源筛选芯片水平 `Roving` 焦点作用域。
pub const DEVTOOLS_CONSOLE_CHIPS_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0030);
/// Console 日志列表地标焦点作用域。
pub const DEVTOOLS_CONSOLE_LIST_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0031);
/// Console 虚拟化日志列表容器级单焦点标识（配合 `ActiveDescendant` + `BringIntoView`）。
pub const DEVTOOLS_CONSOLE_LIST_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0031);
/// VRAM 顶部工具栏 `FocusScope.roving` 单停点作用域标识。
pub const DEVTOOLS_VRAM_TOOLBAR_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0101);
/// VRAM 左栏资源树表 `F6` 地标作用域标识。
pub const DEVTOOLS_VRAM_LIST_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0110);
/// VRAM 左栏资源树表容器级单 `FocusNode` 标识（驱动 `ActiveDescendant` 与 `BringIntoView`）。
pub const DEVTOOLS_VRAM_LIST_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0111);
/// VRAM 右上纹理预览画布 `F6` 地标作用域标识。
pub const DEVTOOLS_VRAM_PREVIEW_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0120);
/// VRAM 右上纹理预览画布焦点标识（声明 `ActivationPolicy::Custom` 与外扩 `FocusVisualMargin`）。
pub const DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0121);
/// VRAM 右下属性卡 `F6` 地标作用域标识。
pub const DEVTOOLS_VRAM_PROPS_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0130);
/// VRAM 右下属性卡焦点标识。
pub const DEVTOOLS_VRAM_PROPS_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0131);

/// 判断指定焦点标识是否归属 DevTools 面板或其任一子控件。
#[must_use]
pub const fn is_devtools_focus_id(id: unbound_input::FocusId) -> bool {
    let raw = id.raw();
    matches!(
        id,
        DEVTOOLS_PANEL_FOCUS_ID
            | DEVTOOLS_SEARCH_FOCUS_ID
            | DEVTOOLS_STYLE_FILTER_FOCUS_ID
            | DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID
            | DEVTOOLS_VRAM_SEARCH_FOCUS_ID
            | DEVTOOLS_VRAM_LIST_FOCUS_ID
            | DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID
            | DEVTOOLS_VRAM_PROPS_FOCUS_ID
            | DEVTOOLS_FRAME_SEARCH_FOCUS_ID
            | DEVTOOLS_FRAME_EVENTS_FOCUS_ID
            | DEVTOOLS_FRAME_CANVAS_FOCUS_ID
            | DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID
            | DEVTOOLS_ELEMENTS_TREE_FOCUS_ID
            | DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID
            | DEVTOOLS_ELEMENTS_EVENTS_LIST_FOCUS_ID
            | DEVTOOLS_PERF_LIST_FOCUS_ID
            | DEVTOOLS_CONSOLE_LIST_FOCUS_ID
    ) || ((raw & DEVTOOLS_KEY_MASK) == DEVTOOLS_KEY_BASE)
}

/// 判断指定焦点标识是否为 DevTools 5 个搜索/过滤文本输入框之一。
#[must_use]
pub const fn is_devtools_text_input_focus_id(id: unbound_input::FocusId) -> bool {
    matches!(
        id,
        DEVTOOLS_SEARCH_FOCUS_ID
            | DEVTOOLS_STYLE_FILTER_FOCUS_ID
            | DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID
            | DEVTOOLS_VRAM_SEARCH_FOCUS_ID
            | DEVTOOLS_FRAME_SEARCH_FOCUS_ID
    )
}

/// DevTools 面板热区高位保留键命名空间基址（高 32 位固定为 `0xDEAD_7001`）。
pub const DEVTOOLS_KEY_BASE: u64 = 0xDEAD_7001_0000_0000;
/// DevTools 面板热区命名空间高 32 位掩码。
pub const DEVTOOLS_KEY_MASK: u64 = 0xFFFF_FFFF_0000_0000;
/// DevTools 键低 32 位中的类型标签掩码（bit 24..32）。
pub const DEVTOOLS_KEY_KIND_MASK: u64 = 0x0000_0000_FF00_0000;
/// DevTools 键低 24 位载荷掩码（用于携带节点快照下标、事件索引或违规行索引）。
pub const DEVTOOLS_KEY_PAYLOAD_MASK: u64 = 0x0000_0000_00FF_FFFF;

const KIND_STATIC: u64 = 0x0000_0000_0000_0000;
const KIND_TREE_ROW: u64 = 0x0000_0000_1000_0000;
const KIND_TREE_TOGGLE: u64 = 0x0000_0000_2000_0000;
const KIND_VIOLATION_ROW: u64 = 0x0000_0000_3000_0000;
const KIND_BREADCRUMB_NODE: u64 = 0x0000_0000_4000_0000;
const KIND_SELECTABLE_SPAN: u64 = 0x0000_0000_5000_0000;
const KIND_CONTEXT_MENU_ITEM: u64 = 0x0000_0000_6000_0000;
const KIND_TARGET_WINDOW_ITEM: u64 = 0x0000_0000_7000_0000;
const KIND_EVENT_ROW: u64 = 0x0000_0000_8000_0000;
const KIND_EVENT_JUMP_TARGET: u64 = 0x0000_0000_9000_0000;
const KIND_CAPTURE_PASS: u64 = 0x0000_0000_A000_0000;
const KIND_CAPTURE_PRIMITIVE: u64 = 0x0000_0000_B000_0000;
const KIND_CAPTURE_PRIMITIVE_JUMP: u64 = 0x0000_0000_C000_0000;
const KIND_CONSOLE_ROW: u64 = 0x0000_0000_D000_0000;
const KIND_VRAM_ROW: u64 = 0x0000_0000_E000_0000;
const KIND_VRAM_ROW_TOGGLE: u64 = 0x0000_0000_F000_0000;
const KIND_VRAM_SUBITEM_OVERLAY: u64 = 0x0000_0000_1100_0000;
const KIND_FRAME_EVENT_ROW: u64 = 0x0000_0000_1200_0000;
const KIND_FRAME_EVENT_TOGGLE: u64 = 0x0000_0000_1300_0000;
const KIND_FRAME_HISTORY_OPTION: u64 = 0x0000_0000_1400_0000;
const KIND_FRAME_RT_SNAPSHOT: u64 = 0x0000_0000_1500_0000;
const KIND_FRAME_JUMP_ELEMENT: u64 = 0x0000_0000_1600_0000;
const KIND_FRAME_JUMP_VRAM: u64 = 0x0000_0000_1700_0000;
const KIND_FRAME_COMPARE_B_OPTION: u64 = 0x0000_0000_1800_0000;
const KIND_CONTEXT_SUBMENU_ITEM: u64 = 0x0000_0000_1900_0000;
const KIND_FRAME_HISTORY_DELETE: u64 = 0x0000_0000_1A00_0000;

/// 统一上下文菜单自动注入的「Inspect Element」保留项语义标识符。
pub const DEVTOOLS_INSPECT_CONTEXT_MENU_ID: &str = "devtools.inspect_element";
/// 统一上下文菜单自动注入的「Copy Screenshot」保留项语义标识符。
pub const BUILTIN_COPY_SCREENSHOT_MENU_ID: &str = "builtin.copy_screenshot";

/// `Frame` 面板事件搜索框的稳定焦点标识（与宿主 `DEVTOOLS_*_FOCUS_ID` 命名空间对齐）。
pub const DEVTOOLS_FRAME_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0006);
/// `Frame` 面板左栏事件树 `F6` 地标作用域标识。
pub const DEVTOOLS_FRAME_EVENTS_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0140);
/// `Frame` 面板左栏事件树容器焦点标识。
pub const DEVTOOLS_FRAME_EVENTS_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0141);
/// `Frame` 面板中栏画布 `F6` 地标作用域标识。
pub const DEVTOOLS_FRAME_CANVAS_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0142);
/// `Frame` 面板中栏画布容器焦点标识。
pub const DEVTOOLS_FRAME_CANVAS_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0143);
/// `Frame` 面板右栏检查器 `F6` 地标作用域标识。
pub const DEVTOOLS_FRAME_INSPECTOR_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0144);
/// `Frame` 面板右栏检查器容器焦点标识。
pub const DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0145);

const STATIC_PANEL: u64 = 0x0001;
const STATIC_PICK_BUTTON: u64 = 0x0002;
const STATIC_DOCK_TOGGLE: u64 = 0x0003;
const STATIC_TOGGLE_BOX_MODEL: u64 = 0x0004;
const STATIC_TOGGLE_VIOLATIONS: u64 = 0x0005;
const STATIC_CLOSE_BUTTON: u64 = 0x0006;
const STATIC_SEARCH_BOX: u64 = 0x0007;
const STATIC_RESIZE_HANDLE: u64 = 0x0008;
const STATIC_SPLITTER_HANDLE: u64 = 0x0009;
const STATIC_TAB_STYLES_AND_LAYOUT: u64 = 0x000A;
const STATIC_TAB_A11Y: u64 = 0x000B;
const STATIC_TAB_EVENTS_AND_HEALTH: u64 = 0x000C;
const STATIC_COPY_SOURCE: u64 = 0x000E;
const STATIC_TREE_SCROLL: u64 = 0x000F;
const STATIC_DETAIL_SCROLL: u64 = 0x0010;
const STATIC_COPY_SUMMARY: u64 = 0x0011;
const STATIC_CONTEXT_MENU: u64 = 0x0012;
const STATIC_SEARCH_PREV: u64 = 0x0013;
const STATIC_SEARCH_NEXT: u64 = 0x0014;
const STATIC_SEARCH_CLEAR: u64 = 0x0015;
const STATIC_DOCK_OPT_RIGHT: u64 = 0x0016;
const STATIC_DOCK_OPT_BOTTOM: u64 = 0x0017;
const STATIC_DOCK_OPT_LEFT: u64 = 0x0018;
const STATIC_DOCK_OPT_UNDOCKED: u64 = 0x0019;
const STATIC_TARGET_WINDOW_BUTTON: u64 = 0x001A;
const STATIC_STYLE_FILTER_BOX: u64 = 0x001B;
const STATIC_FORCE_STATE_TOGGLE: u64 = 0x001C;
const STATIC_FORCE_HOVER: u64 = 0x001D;
const STATIC_FORCE_ACTIVE: u64 = 0x001E;
const STATIC_FORCE_FOCUS: u64 = 0x001F;
const STATIC_FORCE_DISABLED: u64 = 0x0020;
const STATIC_CLEAR_OVERRIDES: u64 = 0x0021;
const STATIC_TOGGLE_LAYOUT_BOUNDS: u64 = 0x0022;
const STATIC_TOGGLE_HIT_REGIONS: u64 = 0x0023;
const STATIC_EVENTS_PAUSE: u64 = 0x0024;
const STATIC_EVENTS_CLEAR: u64 = 0x0025;
const STATIC_EVENT_FILTER_ALL: u64 = 0x0026;
const STATIC_EVENT_FILTER_POINTER: u64 = 0x0027;
const STATIC_EVENT_FILTER_KEY: u64 = 0x0028;
const STATIC_EVENT_FILTER_FOCUS: u64 = 0x0029;
const STATIC_EVENT_FILTER_SCROLL: u64 = 0x002A;
const STATIC_EVENT_FILTER_ACTION: u64 = 0x002B;
const STATIC_DOCK_MENU_BG: u64 = 0x002C;
const STATIC_TARGET_MENU_BG: u64 = 0x002D;
const STATIC_PANEL_ELEMENTS: u64 = 0x002E;
const STATIC_PANEL_PERFORMANCE: u64 = 0x002F;
const STATIC_PERF_SUBVIEW_TIMELINE: u64 = 0x0030;
const STATIC_PERF_SUBVIEW_MEMORY_VRAM: u64 = 0x0031;
const STATIC_PERF_RECORD_TOGGLE: u64 = 0x0033;
const STATIC_PERF_CAPTURE_FRAME: u64 = 0x0034;
const STATIC_PERF_REFRESH_TLSF: u64 = 0x0035;
const STATIC_PERF_SCROLL: u64 = 0x0036;
const STATIC_PANEL_CONSOLE: u64 = 0x0037;
const STATIC_CONSOLE_CLEAR: u64 = 0x0038;
const STATIC_CONSOLE_FOLLOW_TAIL: u64 = 0x0039;
const STATIC_CONSOLE_WRAP: u64 = 0x003A;
const STATIC_CONSOLE_TIMESTAMPS: u64 = 0x003B;
const STATIC_CONSOLE_SEARCH_BOX: u64 = 0x003C;
const STATIC_CONSOLE_SEARCH_CLEAR: u64 = 0x003D;
const STATIC_CONSOLE_COPY_ALL: u64 = 0x003E;
const STATIC_CONSOLE_SCROLL: u64 = 0x003F;
const STATIC_CONSOLE_LEVEL_TRACE: u64 = 0x0040;
const STATIC_CONSOLE_LEVEL_DEBUG: u64 = 0x0041;
const STATIC_CONSOLE_LEVEL_INFO: u64 = 0x0042;
const STATIC_CONSOLE_LEVEL_WARN: u64 = 0x0043;
const STATIC_CONSOLE_LEVEL_ERROR: u64 = 0x0044;
const STATIC_CONSOLE_SOURCE_ALL: u64 = 0x0045;
const STATIC_CONSOLE_SOURCE_STDOUT: u64 = 0x0046;
const STATIC_CONSOLE_SOURCE_STDERR: u64 = 0x0047;
const STATIC_CONSOLE_SOURCE_LOG: u64 = 0x0048;
const STATIC_CONSOLE_SOURCE_TRACING: u64 = 0x0049;
const STATIC_PANEL_VRAM: u64 = 0x0050;
const STATIC_PERF_OPEN_VRAM_INSPECTOR: u64 = 0x0051;
const STATIC_VRAM_STACKED_SEG_BASE: u64 = 0x0052; // 0x0052..=0x005D (12 类)
const STATIC_VRAM_VIEW_TREE: u64 = 0x005E;
const STATIC_VRAM_VIEW_LIST: u64 = 0x005F;
const STATIC_VRAM_SEARCH_BOX: u64 = 0x0060;
const STATIC_VRAM_SEARCH_CLEAR: u64 = 0x0061;
const STATIC_VRAM_CAT_DROPDOWN: u64 = 0x0062;
const STATIC_VRAM_CAT_CLEAR: u64 = 0x0063;
const STATIC_VRAM_CAT_OPT_ALL: u64 = 0x0064;
const STATIC_VRAM_CAT_OPT_BASE: u64 = 0x0065; // 0x0065..=0x0070 (12 类)
const STATIC_VRAM_SORT_DROPDOWN: u64 = 0x0071;
const STATIC_VRAM_SORT_COL_BASE: u64 = 0x0072; // 0x0072..=0x0075 (4 字段)
const STATIC_VRAM_REFRESH: u64 = 0x0076;
const STATIC_VRAM_FREEZE: u64 = 0x0077;
const STATIC_VRAM_COPY_MD: u64 = 0x0078;
const STATIC_VRAM_COPY_JSON: u64 = 0x0079;
const STATIC_VRAM_PREVIEW_CANVAS: u64 = 0x007A;
const STATIC_VRAM_ZOOM_FIT: u64 = 0x007B;
const STATIC_VRAM_ZOOM_1_1: u64 = 0x007C;
const STATIC_VRAM_CH_BASE: u64 = 0x007D; // 0x007D..=0x0083 (7 通道)
const STATIC_VRAM_CH_DROPDOWN: u64 = 0x0084;
const STATIC_VRAM_CHECKERBOARD: u64 = 0x0085;
const STATIC_VRAM_OVERLAY_BOUNDS: u64 = 0x0086;
const STATIC_VRAM_EXPORT_PNG: u64 = 0x0087;
const STATIC_VRAM_PROPS_COPY: u64 = 0x0088;
const STATIC_VRAM_LIST_SCROLL: u64 = 0x0089;
const STATIC_VRAM_PROPS_SCROLL: u64 = 0x008A;
const STATIC_VRAM_PREVIEW_RESOLVE: u64 = 0x008B;
const STATIC_VRAM_DELTA_INFO: u64 = 0x008C;
const STATIC_VRAM_CAT_MENU: u64 = 0x008D;
const STATIC_VRAM_SORT_MENU: u64 = 0x008E;
const STATIC_VRAM_CH_MENU: u64 = 0x008F;
const STATIC_VRAM_TOAST: u64 = 0x0090;
const STATIC_PANEL_FRAME: u64 = 0x0091;
const STATIC_FRAME_CAPTURE_INSPECT: u64 = 0x0092;
const STATIC_FRAME_CAPTURE_TIMING: u64 = 0x0093;
const STATIC_FRAME_HISTORY_DROPDOWN: u64 = 0x0094;
const STATIC_FRAME_HISTORY_MENU: u64 = 0x0095;
const STATIC_FRAME_PICK_PIXEL: u64 = 0x0096;
const STATIC_FRAME_STEP_PREV: u64 = 0x0097;
const STATIC_FRAME_STEP_NEXT: u64 = 0x0098;
const STATIC_FRAME_SEARCH_BOX: u64 = 0x0099;
const STATIC_FRAME_SEARCH_CLEAR: u64 = 0x009A;
const STATIC_FRAME_EVENTS_SCROLL: u64 = 0x009B;
const STATIC_FRAME_INSPECTOR_SCROLL: u64 = 0x009C;
const STATIC_FRAME_LEFT_SPLITTER: u64 = 0x009D;
const STATIC_FRAME_RIGHT_SPLITTER: u64 = 0x009E;
const STATIC_FRAME_TAB_PIPELINE: u64 = 0x009F;
const STATIC_FRAME_TAB_RESOURCES: u64 = 0x00A0;
const STATIC_FRAME_TAB_PIXEL: u64 = 0x00A1;
const STATIC_FRAME_NARROW_EVENTS: u64 = 0x00A2;
const STATIC_FRAME_NARROW_PIPELINE: u64 = 0x00A3;
const STATIC_FRAME_NARROW_RESOURCES: u64 = 0x00A4;
const STATIC_FRAME_NARROW_PIXEL: u64 = 0x00A5;
const STATIC_FRAME_TEX_CANVAS: u64 = 0x00A6;
const STATIC_FRAME_TEX_FIT: u64 = 0x00A7;
const STATIC_FRAME_TEX_ONE_TO_ONE: u64 = 0x00A8;
const STATIC_FRAME_CH_BASE: u64 = 0x00A9; // 0x00A9..=0x00AF (7 通道)
const STATIC_FRAME_CH_DROPDOWN: u64 = 0x00B0;
const STATIC_FRAME_CH_MENU: u64 = 0x00B1;
const STATIC_FRAME_CHECKERBOARD: u64 = 0x00B2;
const STATIC_FRAME_EXPORT_PNG: u64 = 0x00B3;
const STATIC_FRAME_DEPTH_REMAP: u64 = 0x00B4;
const STATIC_FRAME_HDR_TONEMAP: u64 = 0x00B5;
const STATIC_FRAME_COMPARE_TOGGLE: u64 = 0x00B6;
const STATIC_FRAME_COMPARE_HANDLE: u64 = 0x00B7;
const STATIC_FRAME_DIAG_MODE: u64 = 0x00B8;
const STATIC_FRAME_DIAG_SURFACE: u64 = 0x00B9;
const STATIC_FRAME_CROSSHAIR_TOGGLE: u64 = 0x00BA;
const STATIC_FRAME_TOAST: u64 = 0x00BB;
const STATIC_TOGGLE_EXPLODED_VIEW: u64 = 0x00BC;
const STATIC_TOGGLE_INSPECT_INTERCEPT: u64 = 0x00EC;
const STATIC_VRAM_PROPS_AREA: u64 = 0x00BD;
const STATIC_FRAME_REPLAY_STAGE: u64 = 0x00BE;
const STATIC_FRAME_PIPELINE_INDIRECT: u64 = 0x00BF;
const STATIC_FRAME_UNPIN_RT: u64 = 0x00C0;
const STATIC_FRAME_TEX_MORE_MENU: u64 = 0x00C1;
const STATIC_FRAME_TEX_MORE_POPUP: u64 = 0x00C2;
const STATIC_FRAME_COMPARE_SLOT_B_BTN: u64 = 0x00C3;
const STATIC_FRAME_COMPARE_SLOT_B_MENU: u64 = 0x00C4;
const STATIC_FRAME_DEPTH_MIN_DEC: u64 = 0x00C5;
const STATIC_FRAME_DEPTH_MIN_INC: u64 = 0x00C6;
const STATIC_FRAME_DEPTH_MAX_DEC: u64 = 0x00C7;
const STATIC_FRAME_DEPTH_MAX_INC: u64 = 0x00C8;
const STATIC_FRAME_DEPTH_RESET: u64 = 0x00C9;
const STATIC_FRAME_HDR_EV_DEC: u64 = 0x00CA;
const STATIC_FRAME_HDR_EV_INC: u64 = 0x00CB;
const STATIC_FRAME_HDR_GAMMA_DEC: u64 = 0x00CC;
const STATIC_FRAME_HDR_GAMMA_INC: u64 = 0x00CD;
const STATIC_CONTEXT_SUBMENU: u64 = 0x00CE;
const STATIC_PANEL_TABS_STRIP: u64 = 0x00CF;
const STATIC_PANEL_ADD_BUTTON: u64 = 0x00D0;
const STATIC_PANEL_ADD_MENU: u64 = 0x00D1;
const STATIC_PANEL_CLOSE_BASE: u64 = 0x00D2; // 0x00D2..=0x00D6 (5 面板关闭按钮)
const STATIC_PANEL_ADD_ITEM_BASE: u64 = 0x00D7; // 0x00D7..=0x00DB (5 面板加号菜单项)
const STATIC_COPY_SCREENSHOT: u64 = 0x00DC;
const STATIC_STYLE_FILTER_CLEAR: u64 = 0x00DD;
const STATIC_CONSOLE_RESTORE_LEVELS: u64 = 0x00DE;
const STATIC_PERF_CLEAR: u64 = 0x00DF;
const STATIC_PERF_RESET_ZOOM: u64 = 0x00E0;
const STATIC_FRAME_HISTORY_CLEAR: u64 = 0x00E1;
const STATIC_FRAME_HDR_RESET: u64 = 0x00E2;
const STATIC_VRAM_CLOSE_PREVIEW: u64 = 0x00E3;
const STATIC_UNDO_OVERRIDES: u64 = 0x00E4;
const STATIC_UNDO_CONSOLE: u64 = 0x00E5;
const STATIC_UNDO_FRAME_HISTORY: u64 = 0x00E6;
const STATIC_FRAME_HDR_TONEMAP_OP_BASE: u64 = 0x00E7; // 0x00E7..=0x00EB (5 HDR tone map ops)

/// 右侧停靠默认抽屉宽度（逻辑像素）。
pub const DEVTOOLS_DEFAULT_RIGHT_WIDTH: f32 = 380.0;
/// 左侧停靠默认抽屉宽度（逻辑像素）。
pub const DEVTOOLS_DEFAULT_LEFT_WIDTH: f32 = DEVTOOLS_DEFAULT_RIGHT_WIDTH;
/// 底部停靠默认抽屉高度（逻辑像素）。
pub const DEVTOOLS_DEFAULT_BOTTOM_HEIGHT: f32 = 280.0;
/// 右侧停靠最小抽屉宽度（逻辑像素）。
pub const DEVTOOLS_MIN_RIGHT_WIDTH: f32 = 240.0;
/// 左侧停靠最小抽屉宽度（逻辑像素）。
pub const DEVTOOLS_MIN_LEFT_WIDTH: f32 = DEVTOOLS_MIN_RIGHT_WIDTH;
/// 底部停靠最小抽屉高度（逻辑像素）。
pub const DEVTOOLS_MIN_BOTTOM_HEIGHT: f32 = 180.0;
/// 顶层视口切分时为宿主应用保留的最小宽度（逻辑像素）。
pub const DEVTOOLS_MIN_HOST_WIDTH: f32 = 240.0;
/// 顶层视口切分时为宿主应用保留的最小高度（逻辑像素）。
pub const DEVTOOLS_MIN_HOST_HEIGHT: f32 = 180.0;
/// 抽屉尺寸占视口对应维度的最大比例。
pub const DEVTOOLS_MAX_VIEWPORT_RATIO: f32 = 0.7;
/// Elements 树区与详情区默认分割比例。
pub const DEVTOOLS_DEFAULT_SPLIT_RATIO: f32 = 0.52;
/// 分割比例下限。
pub const DEVTOOLS_MIN_SPLIT_RATIO: f32 = 0.2;
/// 分割比例上限。
pub const DEVTOOLS_MAX_SPLIT_RATIO: f32 = 0.8;
/// VRAM 列表与预览区默认分割比例。
pub const DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO: f32 = 0.48;
/// Frame 面板左分割条（Event 树 / 画布）默认比例。
pub const DEVTOOLS_FRAME_DEFAULT_LEFT_SPLIT_RATIO: f32 = 0.26;
/// Frame 面板右分割条（画布 / 检查器）默认比例。
pub const DEVTOOLS_FRAME_DEFAULT_RIGHT_SPLIT_RATIO: f32 = 0.28;
/// Frame 面板左分割条最小比例。
pub const DEVTOOLS_FRAME_MIN_LEFT_SPLIT_RATIO: f32 = 0.18;
/// Frame 面板左分割条最大比例。
pub const DEVTOOLS_FRAME_MAX_LEFT_SPLIT_RATIO: f32 = 0.45;
/// Frame 面板右分割条最小比例。
pub const DEVTOOLS_FRAME_MIN_RIGHT_SPLIT_RATIO: f32 = 0.22;
/// Frame 面板右分割条最大比例。
pub const DEVTOOLS_FRAME_MAX_RIGHT_SPLIT_RATIO: f32 = 0.50;
/// 抽屉外边缘键盘/无障碍单次调节步长（逻辑像素）。
pub const DEVTOOLS_RESIZE_KEYBOARD_STEP_PX: f32 = 24.0;
/// 抽屉外边缘 Shift 细调步长（逻辑像素）。
pub const DEVTOOLS_RESIZE_KEYBOARD_FINE_STEP_PX: f32 = 8.0;
/// 内部分割条键盘/无障碍单次调节比例步长。
pub const DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO: f32 = 0.04;
/// 内部分割条 Shift 细调比例步长。
pub const DEVTOOLS_SPLITTER_KEYBOARD_FINE_STEP_RATIO: f32 = 0.01;
/// 性能页签环形历史默认保留帧数。
pub const DEVTOOLS_PERF_HISTORY_CAPACITY: usize = 120;

/// UI DevTools 内置启用策略（由宿主或应用设置按需配置）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsPolicy {
    /// 完整启用（框架默认）：热键、所有上下文菜单自动追加 Inspect Element 与空白区右键兜底均开启。
    #[default]
    Enabled,
    /// 仅热键启用：随时可按 `F12` / `Ctrl+Shift+I` / `Ctrl+Shift+C` 开启或切换 DevTools，
    /// 但不向普通业务上下文菜单注入条目，也不拦截 `Shift+右键`，避免干扰应用的鼠标修饰键交互。
    HotkeyOnly,
    /// 完全禁用：热键、上下文菜单注入与 `Shift+右键` 均不生效。
    Disabled,
}

impl DevToolsPolicy {
    /// 是否允许通过全局热键（`F12` / `Ctrl+Shift+I` / `Ctrl+Shift+C`）开启或切换 DevTools。
    #[must_use]
    pub const fn allows_hotkeys(self) -> bool {
        matches!(self, Self::Enabled | Self::HotkeyOnly)
    }

    /// 是否允许通过 `Shift+右键` 强制直达目标元素检查（仅 `Enabled` 策略开启）。
    #[must_use]
    pub const fn allows_shift_right_click(self) -> bool {
        matches!(self, Self::Enabled)
    }

    /// 是否向常规上下文菜单自动追加分隔线与「Inspect Element」项。
    #[must_use]
    pub const fn injects_context_menu_item(self) -> bool {
        matches!(self, Self::Enabled)
    }

    /// 是否允许在无业务菜单的空白区域普通右键弹出兜底检查菜单。
    #[must_use]
    pub const fn allows_blank_right_click(self) -> bool {
        matches!(self, Self::Enabled)
    }

    /// 当前策略是否为完全禁用。
    #[must_use]
    pub const fn is_disabled(self) -> bool {
        matches!(self, Self::Disabled)
    }
}

/// DevTools 面板四态停靠方向（仿 Chrome DevTools）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsDockSide {
    /// 停靠在视口右侧。
    #[default]
    Right,
    /// 停靠在视口底部。
    Bottom,
    /// 停靠在视口左侧。
    Left,
    /// 独立窗口模式（填满独立 DevTools 窗口全视口，不切割宿主视口）。
    Undocked,
}

pub use unbound_widgets::{
    DockShellConfig, DockShellDesc, DockShellFocusHandoff, DockShellFocusPolicy, DockShellLayout,
    DockShellMode, DockShellState, DockShellTransition, emit_dock_shell_chrome,
    plan_dock_shell_focus_handoff,
};

/// 面向 DevTools 与其它工具面板复用的停靠/独立窗复合容器别名（默认原地托管 [`DevToolsState`]）。
pub type DevToolsDockShell<T = DevToolsState> = unbound_widgets::DockShellState<T>;

impl From<DevToolsDockSide> for DockShellMode {
    fn from(side: DevToolsDockSide) -> Self {
        match side {
            DevToolsDockSide::Right => Self::Right,
            DevToolsDockSide::Bottom => Self::Bottom,
            DevToolsDockSide::Left => Self::Left,
            DevToolsDockSide::Undocked => Self::Undocked,
        }
    }
}

impl From<DockShellMode> for DevToolsDockSide {
    fn from(mode: DockShellMode) -> Self {
        match mode {
            DockShellMode::Right => Self::Right,
            DockShellMode::Bottom => Self::Bottom,
            DockShellMode::Left => Self::Left,
            DockShellMode::Undocked => Self::Undocked,
        }
    }
}

impl DevToolsDockSide {
    /// 全部四态停靠模式，按 Chrome DevTools 停靠菜单顺序排列。
    pub const ALL: [Self; 4] = [Self::Undocked, Self::Left, Self::Bottom, Self::Right];

    /// 返回该停靠方向下的默认面板尺寸（逻辑像素）。
    #[must_use]
    pub const fn default_size(self) -> f32 {
        match self {
            Self::Right => DEVTOOLS_DEFAULT_RIGHT_WIDTH,
            Self::Left => DEVTOOLS_DEFAULT_LEFT_WIDTH,
            Self::Bottom => DEVTOOLS_DEFAULT_BOTTOM_HEIGHT,
            Self::Undocked => DEVTOOLS_DEFAULT_RIGHT_WIDTH,
        }
    }

    /// 返回该停靠方向下的最小面板尺寸（逻辑像素）。
    #[must_use]
    pub const fn min_size(self) -> f32 {
        match self {
            Self::Right => DEVTOOLS_MIN_RIGHT_WIDTH,
            Self::Left => DEVTOOLS_MIN_LEFT_WIDTH,
            Self::Bottom => DEVTOOLS_MIN_BOTTOM_HEIGHT,
            Self::Undocked => DEVTOOLS_MIN_RIGHT_WIDTH,
        }
    }

    /// 返回快捷切换后的停靠方向（兼容旧 `ToggleDock`：`Right <-> Bottom`，其余回到 `Right`）。
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Right => Self::Bottom,
            Self::Bottom | Self::Left | Self::Undocked => Self::Right,
        }
    }

    /// 判断当前是否处于宿主内嵌停靠状态（非独立窗口）。
    #[must_use]
    pub const fn is_docked(self) -> bool {
        !matches!(self, Self::Undocked)
    }

    /// 判断树区与详情区是否采用左右水平分栏（`Bottom` 与 `Undocked` 为左右分栏，`Left`/`Right` 为上下分栏）。
    #[must_use]
    pub const fn is_horizontal_split(self) -> bool {
        matches!(self, Self::Bottom | Self::Undocked)
    }

    /// 返回工具栏紧凑显示标签。
    #[must_use]
    pub const fn short_label(self, strings: &DevToolsStrings) -> &'static str {
        match self {
            Self::Right => strings.dock_right,
            Self::Bottom => strings.dock_bottom,
            Self::Left => strings.dock_left,
            Self::Undocked => strings.dock_undocked,
        }
    }

    /// 返回停靠下拉菜单中的完整选项文案。
    #[must_use]
    pub const fn menu_label(self, strings: &DevToolsStrings) -> &'static str {
        match self {
            Self::Undocked => strings.dock_menu_undock,
            Self::Left => strings.dock_menu_left,
            Self::Bottom => strings.dock_menu_bottom,
            Self::Right => strings.dock_menu_right,
        }
    }
}

/// 多窗口宿主中的可检查目标窗口摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevToolsTargetWindow {
    /// 宿主窗口唯一标识符。
    pub id: u64,
    /// 窗口标题（用于工具栏下拉选择器展示）。
    pub title: String,
    /// 是否为当前获得操作系统焦点的活跃窗口。
    pub is_active: bool,
    /// 是否为幽灵/后台未聚焦窗口。
    pub is_ghost: bool,
}

/// DevTools 布局与诊断叠层持久化快照（供宿主存入用户偏好并在重启后恢复）。
#[derive(Debug, Clone, PartialEq)]
pub struct DevToolsLayoutSnapshot {
    /// 停靠方向。
    pub dock_side: DevToolsDockSide,
    /// 停靠面板主维度尺寸（逻辑像素）。
    pub panel_size: f32,
    /// 树区与详情区分隔比例。
    pub split_ratio: f32,
    /// 当前活动详情页签。
    pub active_tab: DevToolsTab,
    /// 是否显示画布四层盒模型高亮。
    pub show_box_model: bool,
    /// 是否显示全树布局边界线框叠层。
    pub show_layout_bounds: bool,
    /// 是否显示命中热区线框叠层。
    pub show_hit_regions: bool,
    /// 是否显示几何体检违规红框叠层。
    pub show_health_overlay: bool,
    /// 顶部标签栏当前已打开的面板列表（按展示顺序，至少保留 1 项；遵循 ADR-0062 零磁盘 I/O）。
    pub open_panels: Vec<DevToolsPanel>,
    /// 当前激活的顶层面板。
    pub active_panel: DevToolsPanel,
}

impl Default for DevToolsLayoutSnapshot {
    fn default() -> Self {
        Self {
            dock_side: DevToolsDockSide::Right,
            panel_size: DEVTOOLS_DEFAULT_RIGHT_WIDTH,
            split_ratio: DEVTOOLS_DEFAULT_SPLIT_RATIO,
            active_tab: DevToolsTab::StylesAndLayout,
            show_box_model: true,
            show_layout_bounds: false,
            show_hit_regions: false,
            show_health_overlay: true,
            open_panels: DevToolsPanel::ALL.to_vec(),
            active_panel: DevToolsPanel::Elements,
        }
    }
}

/// 可强制覆写的四种元素交互伪状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PseudoStateKind {
    /// `:hover` 悬停伪状态。
    Hover,
    /// `:active` 按下伪状态。
    Active,
    /// `:focus` 聚焦伪状态。
    Focus,
    /// `:disabled` 禁用伪状态。
    Disabled,
}

impl PseudoStateKind {
    /// 全部四种伪状态，按 `:hov` 面板展示顺序排列。
    pub const ALL: [Self; 4] = [Self::Hover, Self::Active, Self::Focus, Self::Disabled];

    /// 返回 CSS 风格伪状态标签。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hover => ":hover",
            Self::Active => ":active",
            Self::Focus => ":focus",
            Self::Disabled => ":disabled",
        }
    }
}

/// 单个 UI 节点的强制伪状态覆写位集合。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForcedPseudoStates {
    /// 强制 `:hover`。
    pub hover: bool,
    /// 强制 `:active`。
    pub active: bool,
    /// 强制 `:focus`。
    pub focus: bool,
    /// 强制 `:disabled`。
    pub disabled: bool,
}

impl ForcedPseudoStates {
    /// 是否存在任意已开启的强制伪状态。
    #[must_use]
    pub const fn any(&self) -> bool {
        self.hover || self.active || self.focus || self.disabled
    }

    /// 读取指定伪状态的当前开关值。
    #[must_use]
    pub const fn get(&self, kind: PseudoStateKind) -> bool {
        match kind {
            PseudoStateKind::Hover => self.hover,
            PseudoStateKind::Active => self.active,
            PseudoStateKind::Focus => self.focus,
            PseudoStateKind::Disabled => self.disabled,
        }
    }

    /// 切换指定伪状态并返回新值。
    pub fn toggle(&mut self, kind: PseudoStateKind) -> bool {
        let slot = match kind {
            PseudoStateKind::Hover => &mut self.hover,
            PseudoStateKind::Active => &mut self.active,
            PseudoStateKind::Focus => &mut self.focus,
            PseudoStateKind::Disabled => &mut self.disabled,
        };
        *slot = !*slot;
        *slot
    }

    /// 返回当前已开启的伪状态标签列表。
    #[must_use]
    pub fn active_labels(&self) -> Vec<&'static str> {
        let mut out = Vec::with_capacity(4);
        for kind in PseudoStateKind::ALL {
            if self.get(kind) {
                out.push(kind.label());
            }
        }
        out
    }
}

/// Events & Health 页签的事件分类过滤器。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsEventFilter {
    /// 显示全部事件。
    #[default]
    All,
    /// 指针/鼠标/点击/拖拽/悬停事件。
    Pointer,
    /// 键盘/字符/快捷键/输入法事件。
    Key,
    /// 焦点获取与失焦事件。
    Focus,
    /// 滚轮与平移滚动事件。
    Scroll,
    /// 语义动作与命令事件。
    Action,
}

impl DevToolsEventFilter {
    /// 全部过滤分类，按胶囊按钮顺序排列。
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Pointer,
        Self::Key,
        Self::Focus,
        Self::Scroll,
        Self::Action,
    ];

    /// 判断给定事件类型名是否匹配当前过滤器（零堆分配 ASCII 大小写不敏感匹配）。
    #[must_use]
    pub fn matches_event_kind(self, event_kind: &str) -> bool {
        if self == Self::All {
            return true;
        }
        let has = |needle: &str| contains_ascii_ignore_case(event_kind, needle);
        let is_scroll = has("scroll") || has("wheel") || has("pan");
        let is_pointer = !is_scroll
            && (has("pointer")
                || has("mouse")
                || has("click")
                || has("drag")
                || has("hover")
                || has("tap"));
        let is_key = has("key") || has("char") || has("text") || has("ime") || has("shortcut");
        let is_focus = has("focus") || has("blur");
        match self {
            Self::All => true,
            Self::Pointer => is_pointer,
            Self::Key => is_key,
            Self::Focus => is_focus,
            Self::Scroll => is_scroll,
            Self::Action => {
                has("action")
                    || has("command")
                    || has("menu")
                    || has("submit")
                    || has("change")
                    || has("toggle")
                    || (!is_pointer && !is_key && !is_focus && !is_scroll)
            }
        }
    }

    /// 返回当前过滤分类的本地化标签。
    #[must_use]
    pub const fn label(self, strings: &DevToolsStrings) -> &'static str {
        match self {
            Self::All => strings.filter_all,
            Self::Pointer => strings.filter_pointer,
            Self::Key => strings.filter_key,
            Self::Focus => strings.filter_focus,
            Self::Scroll => strings.filter_scroll,
            Self::Action => strings.filter_action,
        }
    }
}

/// DevTools 滚动帧性能环形历史与扩展统计（默认保留最近 120 帧）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevToolsPerfStats {
    /// 最近最多 120 帧总耗时历史（毫秒）。
    pub frame_time_history_ms: VecDeque<f32>,
    /// 最近最多 120 帧布局耗时历史（微秒）。
    pub layout_time_history_us: VecDeque<u64>,
    /// 最近最多 120 帧渲染耗时历史（微秒）。
    pub render_time_history_us: VecDeque<u64>,
    /// 最近一帧渲染提交耗时（微秒）。
    pub last_render_us: u64,
    /// 最近一帧场景命中热区总数。
    pub hit_region_count: usize,
    /// 最近一帧场景字形总数。
    pub glyph_count: usize,
    /// 滚动窗口内 P95 帧耗时（毫秒）。
    pub p95_frame_ms: f32,
    /// 滚动窗口内最大帧耗时（毫秒）。
    pub max_frame_ms: f32,
    /// 滚动窗口内平均帧耗时（毫秒）。
    pub avg_frame_ms: f32,
    /// 滚动窗口内有效活跃帧 1% Low 帧率（FPS）。
    pub fps_1_percent_low: f32,
    /// 目标单帧时间预算（毫秒）。
    pub budget_ms: f32,
    /// 最近一帧 CPU 5 阶段耗时拆解。
    pub cpu_timing: CpuStageTiming,
    /// 最近一帧可选 GPU 5 阶段耗时拆解。
    pub gpu_timing: Option<GpuStageTiming>,
}

impl DevToolsPerfStats {
    /// 环形历史最大保留帧数。
    pub const MAX_HISTORY_FRAMES: usize = DEVTOOLS_PERF_HISTORY_CAPACITY;

    /// 推入一帧性能采样并自动维护 120 帧上限及 P95 / Max / Avg 统计值。
    pub fn record_frame(
        &mut self,
        frame_ms: f32,
        layout_us: u64,
        render_us: u64,
        hit_region_count: usize,
        glyph_count: usize,
    ) {
        let safe_ms = sanitize_non_negative_f32(frame_ms);
        while self.frame_time_history_ms.len() >= Self::MAX_HISTORY_FRAMES {
            self.frame_time_history_ms.pop_front();
        }
        self.frame_time_history_ms.push_back(safe_ms);

        while self.layout_time_history_us.len() >= Self::MAX_HISTORY_FRAMES {
            self.layout_time_history_us.pop_front();
        }
        self.layout_time_history_us.push_back(layout_us);

        while self.render_time_history_us.len() >= Self::MAX_HISTORY_FRAMES {
            self.render_time_history_us.pop_front();
        }
        self.render_time_history_us.push_back(render_us);

        self.last_render_us = render_us;
        self.hit_region_count = hit_region_count;
        self.glyph_count = glyph_count;
        self.recompute_summary();
    }

    /// 从 [`unbound_widgets::PerformanceSnapshot`] 单一事实源投影同步历史与汇总统计。
    ///
    /// 当快照已含采集器滑动历史时，直接投影过滤空闲唤醒后的工作耗时序列及 P95/Avg/Max，
    /// 彻底消除 `DevToolsPerfStats` 与 `PerformanceCollector` 的重复统计与口径分叉；
    /// 当处于无头单元测试尚未推入采集器历史时，安全回退为单帧记录以兼容既有测试。
    pub fn sync_from_snapshot(
        &mut self,
        snapshot: &unbound_widgets::PerformanceSnapshot,
        layout_us: u64,
        render_us: u64,
        hit_region_count: usize,
        glyph_count: usize,
    ) {
        self.fps_1_percent_low = sanitize_non_negative_f32(snapshot.fps_1_percent_low);
        self.budget_ms = sanitize_non_negative_f32(snapshot.budget_ms);
        self.cpu_timing = sanitize_cpu_timing(snapshot.cpu);
        self.gpu_timing = snapshot.gpu.map(sanitize_gpu_timing);
        if snapshot.history.is_empty() {
            self.record_frame(
                snapshot.frame_ms,
                layout_us,
                render_us,
                hit_region_count,
                glyph_count,
            );
            return;
        }
        self.frame_time_history_ms.clear();
        let skip = snapshot
            .history
            .len()
            .saturating_sub(Self::MAX_HISTORY_FRAMES);
        let mut max_work = 0.0_f32;
        for sample in snapshot.history.iter().skip(skip) {
            let safe_ms = sanitize_non_negative_f32(sample.work_ms);
            self.frame_time_history_ms.push_back(safe_ms);
            if !sample.is_idle_wake && safe_ms > max_work {
                max_work = safe_ms;
            }
        }
        while self.layout_time_history_us.len() >= Self::MAX_HISTORY_FRAMES {
            self.layout_time_history_us.pop_front();
        }
        self.layout_time_history_us.push_back(layout_us);
        while self.render_time_history_us.len() >= Self::MAX_HISTORY_FRAMES {
            self.render_time_history_us.pop_front();
        }
        self.render_time_history_us.push_back(render_us);
        self.last_render_us = render_us;
        self.hit_region_count = hit_region_count;
        self.glyph_count = glyph_count;
        let safe_avg = sanitize_non_negative_f32(snapshot.frame_ms_avg);
        let safe_p95 = sanitize_non_negative_f32(snapshot.frame_ms_p95);
        self.avg_frame_ms = safe_avg;
        self.p95_frame_ms = safe_p95;
        self.max_frame_ms = max_work.max(safe_p95);
    }

    /// 清空全部帧耗时历史与统计缓存。
    pub fn clear(&mut self) {
        self.frame_time_history_ms.clear();
        self.layout_time_history_us.clear();
        self.render_time_history_us.clear();
        self.last_render_us = 0;
        self.hit_region_count = 0;
        self.glyph_count = 0;
        self.p95_frame_ms = 0.0;
        self.max_frame_ms = 0.0;
        self.avg_frame_ms = 0.0;
        self.fps_1_percent_low = 0.0;
        self.budget_ms = 0.0;
        self.cpu_timing = CpuStageTiming::default();
        self.gpu_timing = None;
    }

    fn recompute_summary(&mut self) {
        let len = self.frame_time_history_ms.len();
        if len == 0 {
            self.p95_frame_ms = 0.0;
            self.max_frame_ms = 0.0;
            self.avg_frame_ms = 0.0;
            return;
        }
        // 热路径：常规长度（<= 120）在栈上原地排序，零堆分配，并清洗外部可能直接写入的非有限值。
        let mut stack_buf = [0.0_f32; Self::MAX_HISTORY_FRAMES];
        let mut heap_buf: Vec<f32> = Vec::new();
        let sorted: &mut [f32] = if len <= Self::MAX_HISTORY_FRAMES {
            for (slot, &val) in stack_buf[..len]
                .iter_mut()
                .zip(self.frame_time_history_ms.iter())
            {
                *slot = sanitize_non_negative_f32(val);
            }
            &mut stack_buf[..len]
        } else {
            heap_buf.reserve(len);
            heap_buf.extend(
                self.frame_time_history_ms
                    .iter()
                    .map(|&v| sanitize_non_negative_f32(v)),
            );
            &mut heap_buf
        };
        sorted.sort_by(f32::total_cmp);
        let sum: f64 = sorted.iter().map(|&v| f64::from(v)).sum();
        self.avg_frame_ms = sanitize_non_negative_f32((sum / (len as f64)) as f32);
        self.max_frame_ms = sorted.last().copied().unwrap_or(0.0);
        let p95_idx = ((len as f32 * 0.95).ceil() as usize)
            .saturating_sub(1)
            .min(len - 1);
        self.p95_frame_ms = sorted[p95_idx];
    }
}

/// DevTools 顶层面板枚举（仿 Chrome DevTools 顶层 Tab）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsPanel {
    /// 元素树与样式/布局/无障碍/事件检查器。
    #[default]
    Elements,
    /// 实时控制台日志流（`stdout` / `stderr` / `log` / `tracing`，支持 ANSI、级别与来源过滤）。
    Console,
    /// 性能剖析面板（时间线、内存与显存拓扑）。
    Performance,
    /// 顶层渲染管线帧调试器面板（Pass/Draw 事件树、共享纹理检视器、管线与像素历史）。
    Frame,
    /// 显存检查器面板（12 类显存盘点、图集装箱明细与零拷贝纹理预览）。
    Vram,
}

impl DevToolsPanel {
    /// 全部顶层面板，按顶部工具栏展示顺序排列（Elements | Console | Performance | Frame | VRAM）。
    pub const ALL: [Self; 5] = [
        Self::Elements,
        Self::Console,
        Self::Performance,
        Self::Frame,
        Self::Vram,
    ];

    /// 返回用于界面展示的英文面板名。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Elements => "Elements",
            Self::Console => "Console",
            Self::Performance => "Performance",
            Self::Frame => "Frame",
            Self::Vram => "VRAM",
        }
    }

    /// 根据本地化词表返回当前语言对应的面板标签。
    #[must_use]
    pub const fn localized_label(self, strings: &DevToolsStrings) -> &'static str {
        match self {
            Self::Elements => strings.panel_elements,
            Self::Console => strings.panel_console,
            Self::Performance => strings.panel_performance,
            Self::Frame => strings.panel_frame,
            Self::Vram => strings.panel_vram,
        }
    }

    /// 返回该面板在 [`Self::ALL`] 中的规范下标（`0..5`）。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Elements => 0,
            Self::Console => 1,
            Self::Performance => 2,
            Self::Frame => 3,
            Self::Vram => 4,
        }
    }

    /// 按 [`Self::ALL`] 规范下标反查顶层面板。
    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Elements),
            1 => Some(Self::Console),
            2 => Some(Self::Performance),
            3 => Some(Self::Frame),
            4 => Some(Self::Vram),
            _ => None,
        }
    }

    /// 返回该面板对应的单色 Fluent 图标（用于顶部 Tab 栏与 `+` 面板勾选菜单，遵循 ADR-0078）。
    #[must_use]
    pub const fn icon(self) -> unbound_widgets::FluentIcon {
        match self {
            Self::Elements => unbound_widgets::FluentIcon::Code,
            Self::Console => unbound_widgets::FluentIcon::Terminal,
            Self::Performance => unbound_widgets::FluentIcon::Pulse,
            Self::Frame => unbound_widgets::FluentIcon::Layers,
            Self::Vram => unbound_widgets::FluentIcon::GpuChip,
        }
    }
}

/// DevTools 全局互斥画布拾取模式（元素拾取与物理像素拾取严格互斥）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsPickMode {
    /// 关闭拾取模式。
    #[default]
    Off,
    /// 主视口 UI 元素拾取模式。
    Element,
    /// 主视口物理像素拾取模式（联动 `Frame` 面板 Pixel History）。
    Pixel,
}

impl DevToolsPickMode {
    /// 是否处于任意拾取模式。
    #[must_use]
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::Off)
    }

    /// 是否处于元素拾取模式。
    #[must_use]
    pub const fn is_element(self) -> bool {
        matches!(self, Self::Element)
    }

    /// 是否处于物理像素拾取模式。
    #[must_use]
    pub const fn is_pixel(self) -> bool {
        matches!(self, Self::Pixel)
    }
}

/// `Frame` 面板宽屏/中屏右侧检查器 3 标签页。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameInspectorTab {
    /// 渲染管线状态、Indirect 计数与着色器信息。
    #[default]
    Pipeline,
    /// 当前事件关联的锚点 RT 快照与资源跳转。
    Resources,
    /// 指定物理像素的确定性混合前后 RGBA 与剔除历史。
    Pixel,
}

impl FrameInspectorTab {
    /// 宽屏/中屏检查器全部标签页顺序。
    pub const ALL: [Self; 3] = [Self::Pipeline, Self::Resources, Self::Pixel];
}

/// `Frame` 面板窄屏（`< 640px`）底部抽屉 4 标签页。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameNarrowDrawerTab {
    /// 事件树列表。
    #[default]
    Events,
    /// 渲染管线状态。
    Pipeline,
    /// 资源与锚点 RT 列表。
    Resources,
    /// 像素历史。
    Pixel,
}

impl FrameNarrowDrawerTab {
    /// 窄屏底部抽屉全部标签页顺序。
    pub const ALL: [Self; 4] = [Self::Events, Self::Pipeline, Self::Resources, Self::Pixel];
}

/// `Frame` 面板历史帧下拉项摘要（由宿主 `RenderCaptureStore` 投影提供）。
#[derive(Clone, Debug, PartialEq)]
pub struct FrameHistorySummary {
    /// 单调递增抓帧 ID。
    pub capture_id: u64,
    /// 捕获时的帧序号。
    pub frame_index: u64,
    /// 捕获时的物理视口尺寸 `(width, height)`。
    pub viewport_extent: (u32, u32),
    /// 总 GPU 耗时（毫秒，`None` 表示当前环境无 GPU 时间戳）。
    pub total_gpu_ms: Option<f32>,
    /// 是否被当前 F12 面板锁定（仅豁免 300s TTL，不豁免 128 MiB 硬顶）。
    pub pinned: bool,
    /// 捕获模式（`TimingOnly` / `Inspect`）。
    pub mode: unbound_gpu::CaptureMode,
}

/// `Frame` 面板卷帘对比 B 槽目标选择。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameCompareTarget {
    /// 自动匹配（事件重放时对比 FinalColor，RT 快照时对比下一快照）。
    #[default]
    Auto,
    /// 对比当前抓帧的最终合成颜色目标（FinalColor）。
    FinalColor,
    /// 对比当前选中事件的前一事件（Before Event）。
    PreviousEvent,
    /// 对比当前抓帧的指定下标锚点 RT 快照。
    RtSnapshot(usize),
    /// 对比另一历史抓帧（capture_id）。
    HistoryCapture(u64),
}

/// `Frame` 顶层面板独立交互状态（纯内存瞬态，严格遵守 ADR-0062）。
#[derive(Clone, Debug)]
pub struct FrameInspectorState {
    /// 宽屏/中屏检查器当前激活标签页。
    pub active_tab: FrameInspectorTab,
    /// 窄屏底部抽屉当前激活标签页。
    pub narrow_drawer_tab: FrameNarrowDrawerTab,
    /// 当前选中的历史抓帧 ID（`None` 时跟随最新抓帧）。
    pub selected_capture_id: Option<u64>,
    /// 当前选中的渲染事件 ID。
    pub selected_event_id: Option<u32>,
    /// 当前选中的锚点 RT 快照下标。
    pub selected_rt_snapshot: Option<usize>,
    /// 当前锁定的宿主物理像素坐标 `[px, py]`。
    pub selected_pixel: Option<[u32; 2]>,
    /// 已折叠的父事件 ID 集合。
    pub collapsed_event_ids: FxHashSet<u32>,
    /// 事件树搜索过滤词（与 `search_edit` 同步，兼容只读访问）。
    pub search_query: String,
    /// 事件树搜索框无头编辑状态（单源真相，BG-02）。
    pub search_edit: TextEditState,
    /// 事件搜索框是否聚焦。
    pub search_focused: bool,
    /// 历史帧下拉菜单是否展开。
    pub history_dropdown_open: bool,
    /// 宽屏左栏（Event 树）占比（`0.18..=0.45`）。
    pub left_split_ratio: f32,
    /// 宽屏/中屏右栏（Inspector）占比（`0.22..=0.50`）。
    pub right_split_ratio: f32,
    /// Event 树通用 `TreeViewState`（无深度截断、支持水平滚动与 `reveal_node`）。
    pub events_tree: crate::tree_bridge::DevToolsTreeState,
    /// 待延迟定位的事件 ID（首帧布局未就绪时暂存）。
    pub pending_reveal_event_id: Option<u32>,
    /// Event 树垂直滚动状态。
    pub events_scroll: ScrollState,
    /// Event 树显式滚动持久化策略（ADR-0062 强制 `Ephemeral`）。
    pub events_scroll_persistence: ScrollPersistence,
    /// Inspector 检查器垂直滚动状态。
    pub inspector_scroll: ScrollState,
    /// Inspector 检查器显式滚动持久化策略（ADR-0062 强制 `Ephemeral`）。
    pub inspector_scroll_persistence: ScrollPersistence,
    /// 共享零拷贝纹理检视器交互状态。
    pub texture: TextureInspectorState,
    /// 单步事件重放是否切换为事件执行前（Before）状态。
    pub replay_before_event: bool,
    /// 卷帘对比 B 槽目标选择。
    pub compare_target_b: FrameCompareTarget,
    /// 卷帘对比 B 槽下拉菜单是否展开。
    pub compare_slot_b_menu_open: bool,
    /// Pipeline 页签 Indirect/Draw 明细是否展开。
    pub pipeline_indirect_expanded: bool,
    /// 非阻断轻提示（文案与剩余展示帧数）。
    pub toast: Option<(String, u8)>,
}

impl Default for FrameInspectorState {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameInspectorState {
    /// 创建默认 `Frame` 面板状态。
    #[must_use]
    pub fn new() -> Self {
        Self {
            active_tab: FrameInspectorTab::Pipeline,
            narrow_drawer_tab: FrameNarrowDrawerTab::Events,
            selected_capture_id: None,
            selected_event_id: None,
            selected_rt_snapshot: None,
            selected_pixel: None,
            collapsed_event_ids: FxHashSet::default(),
            search_query: String::new(),
            search_edit: TextEditState::new(),
            search_focused: false,
            history_dropdown_open: false,
            left_split_ratio: 0.26,
            right_split_ratio: 0.28,
            events_tree: crate::tree_bridge::DevToolsTreeState::default(),
            pending_reveal_event_id: None,
            events_scroll: ScrollState::new(),
            events_scroll_persistence: ScrollPersistence::Ephemeral,
            inspector_scroll: ScrollState::new(),
            inspector_scroll_persistence: ScrollPersistence::Ephemeral,
            texture: TextureInspectorState::new(),
            replay_before_event: false,
            compare_target_b: FrameCompareTarget::Auto,
            compare_slot_b_menu_open: false,
            pipeline_indirect_expanded: false,
            toast: None,
        }
    }

    /// 构造 Event 树显式瞬态滚动容器描述符（ADR-0062）。
    #[must_use]
    pub fn events_scrollable_area(
        &self,
        key: u64,
        viewport: Rect,
        content_height: f32,
    ) -> ScrollableArea {
        ScrollableArea::vertical(
            key,
            viewport,
            content_height.max(viewport.size.y),
            self.events_scroll_persistence.clone(),
        )
    }

    /// 构造 Inspector 显式瞬态滚动容器描述符（ADR-0062）。
    #[must_use]
    pub fn inspector_scrollable_area(
        &self,
        key: u64,
        viewport: Rect,
        content_height: f32,
    ) -> ScrollableArea {
        ScrollableArea::vertical(
            key,
            viewport,
            content_height.max(viewport.size.y),
            self.inspector_scroll_persistence.clone(),
        )
    }
}

/// 显存检查器视图模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum VramViewMode {
    /// 三层折叠树视图（`Category -> Resource/Page -> Packed Sub-Item`）。
    #[default]
    Tree,
    /// 6 列可排序扁平列表视图。
    List,
}

impl VramViewMode {
    /// 全部视图模式。
    pub const ALL: [Self; 2] = [Self::Tree, Self::List];
}

/// 显存检查器排序字段。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum VramSortBy {
    /// 按分配/估算字节数排序。
    #[default]
    Bytes,
    /// 按资源名称/标签排序。
    Name,
    /// 按像素/缓冲格式排序。
    Format,
    /// 按 12 类显存分类排序。
    Category,
}

impl VramSortBy {
    /// 全部可排序字段。
    pub const ALL: [Self; 4] = [Self::Bytes, Self::Name, Self::Format, Self::Category];

    /// 返回对应的下标（`0..4`）。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Bytes => 0,
            Self::Name => 1,
            Self::Format => 2,
            Self::Category => 3,
        }
    }

    /// 从下标恢复排序字段。
    #[must_use]
    pub const fn from_index(idx: usize) -> Option<Self> {
        match idx {
            0 => Some(Self::Bytes),
            1 => Some(Self::Name),
            2 => Some(Self::Format),
            3 => Some(Self::Category),
            _ => None,
        }
    }
}

/// 显存检查器排序方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum VramSortOrder {
    /// 降序（默认）。
    #[default]
    Desc,
    /// 升序。
    Asc,
}

impl VramSortOrder {
    /// 切换升/降序。
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Desc => Self::Asc,
            Self::Asc => Self::Desc,
        }
    }
}

/// 纹理预览 7 态通道过滤模式（1-to-1 映射 `uber.frag` `ImageChannelMask` + `IMAGE_FLAG_DISABLE_ALPHA`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum VramChannelFilter {
    /// 标准 RGBA 四通道混合预览。
    #[default]
    Rgba,
    /// 忽略 Alpha 通道（置位 `IMAGE_FLAG_DISABLE_ALPHA`）。
    Rgb,
    /// 仅预览 R 通道（灰度广播）。
    Red,
    /// 仅预览 G 通道（灰度广播）。
    Green,
    /// 仅预览 B 通道（灰度广播）。
    Blue,
    /// 仅预览 A 通道（灰度广播）。
    Alpha,
    /// 预览 Rec.709 感知亮度。
    Luma,
}

impl VramChannelFilter {
    /// 全部 7 态通道过滤模式。
    pub const ALL: [Self; 7] = [
        Self::Rgba,
        Self::Rgb,
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::Alpha,
        Self::Luma,
    ];

    /// 返回对应的下标（`0..7`）。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Rgba => 0,
            Self::Rgb => 1,
            Self::Red => 2,
            Self::Green => 3,
            Self::Blue => 4,
            Self::Alpha => 5,
            Self::Luma => 6,
        }
    }

    /// 从下标恢复通道过滤模式。
    #[must_use]
    pub const fn from_index(idx: usize) -> Option<Self> {
        match idx {
            0 => Some(Self::Rgba),
            1 => Some(Self::Rgb),
            2 => Some(Self::Red),
            3 => Some(Self::Green),
            4 => Some(Self::Blue),
            5 => Some(Self::Alpha),
            6 => Some(Self::Luma),
            _ => None,
        }
    }

    /// 返回控制条按钮短标签（英文稳定技术标识符）。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rgba => "RGBA",
            Self::Rgb => "RGB",
            Self::Red => "R",
            Self::Green => "G",
            Self::Blue => "B",
            Self::Alpha => "A",
            Self::Luma => "Luma",
        }
    }

    /// 转换为着色器 [`ImageChannelMask`] 与是否启用 Alpha 混合（`false` 时置位 `IMAGE_FLAG_DISABLE_ALPHA`）。
    #[must_use]
    pub const fn to_shader_params(self) -> (ImageChannelMask, bool) {
        match self {
            Self::Rgba => (ImageChannelMask::Rgba, true),
            Self::Rgb => (ImageChannelMask::Rgba, false),
            Self::Red => (ImageChannelMask::Red, false),
            Self::Green => (ImageChannelMask::Green, false),
            Self::Blue => (ImageChannelMask::Blue, false),
            Self::Alpha => (ImageChannelMask::Alpha, false),
            Self::Luma => (ImageChannelMask::Luma, false),
        }
    }
}

/// 显存摘要剪贴板导出格式。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VramExportFormat {
    /// 结构化 Markdown 表格与账本。
    Markdown,
    /// 稳定英文键名 JSON。
    Json,
}

/// 显存检查器当前选中目标。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VramSelection {
    /// 选中 12 类聚合节点。
    Category(VramCategory),
    /// 选中单个显存资源或图集页。
    Resource(u64),
    /// 选中图集页内的具体装箱子项。
    SubItem {
        /// 所属图集页资源 ID。
        resource_id: u64,
        /// 子项在 `vram_sub_items` 中的下标。
        sub_item_index: u32,
    },
    /// 选中图集页子项软上限之后的“显示全部”展开行（支持键盘焦点停靠与 `Enter`/`Space` 激活）。
    UncapPage(u64),
}

/// 异步 PNG 导出状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum VramExportState {
    /// 空闲态。
    #[default]
    Idle,
    /// 离屏读回与编码进行中（禁用导出按钮防止重复提交）。
    InProgress {
        /// 正在导出的资源 ID。
        resource_id: u64,
    },
    /// 导出成功（浮现 90 帧自动消隐 Toast）。
    Completed {
        /// 反馈消息。
        message: String,
        /// 剩余显示帧数。
        frames_remaining: u8,
    },
    /// 导出失败（浮现 90 帧自动消隐 Toast）。
    Failed {
        /// 错误消息。
        message: String,
        /// 剩余显示帧数。
        frames_remaining: u8,
    },
}

/// 显存检查器纯交互状态（挂载于 `DevToolsState::vram`）。
#[derive(Clone, Debug)]
pub struct VramInspectorState {
    /// 当前视图模式（树视图 / 列表视图）。
    pub view_mode: VramViewMode,
    /// 当前排序字段。
    pub sort_by: VramSortBy,
    /// 当前排序方向。
    pub sort_order: VramSortOrder,
    /// 当前分类过滤器（`None` 表示全部 12 类）。
    pub category_filter: Option<VramCategory>,
    /// 搜索过滤输入框无头编辑状态（单源真相，支持光标/选区/撤销/IME Preedit）。
    pub search_edit: TextEditState,
    /// 搜索输入框是否聚焦。
    pub search_focused: bool,
    /// 分类筛选下拉菜单是否展开。
    pub category_dropdown_open: bool,
    /// 排序选择下拉菜单是否展开。
    pub sort_dropdown_open: bool,
    /// 窄屏（`< 420px`）通道下拉菜单是否展开。
    pub channel_dropdown_open: bool,
    /// 是否冻结快照自动刷新。
    pub frozen: bool,
    /// 左右/上下分割比例（默认 `0.48`，宽屏 `0.28..=0.72`，窄屏 `0.25..=0.75`）。
    pub split_ratio: f32,
    /// 树视图已展开的分类集合。
    pub expanded_categories: FxHashSet<VramCategory>,
    /// 已执行首次非空默认展开的分类集合（防止手动折叠后被重复自动展开）。
    pub initialized_categories: FxHashSet<VramCategory>,
    /// 树视图已展开的资源/图集页集合（默认全折叠）。
    pub expanded_pages: FxHashSet<u64>,
    /// 已放开 `512` 软上限限制的图集页集合。
    pub uncapped_pages: FxHashSet<u64>,
    /// 当前主选中项（活动光标项）。
    pub selection: Option<VramSelection>,
    /// 多选集合（支持 `Shift` 连续范围多选与 `PrimaryMod` 离散多选）。
    pub multi_selection: FxHashSet<VramSelection>,
    /// `Shift` 范围多选锚点。
    pub selection_anchor: Option<VramSelection>,
    /// 顶部堆叠条悬停的分类。
    pub hovered_category: Option<VramCategory>,
    /// 预览区悬停的图集子项下标。
    pub hovered_sub_item: Option<u32>,
    /// 预览区缩放倍率（`0.1..=32.0`）。
    pub zoom: f32,
    /// 是否处于自动 Fit 适配画布模式。
    pub fit_mode: bool,
    /// 预览画布平移偏移（相对画布中心的逻辑像素）。
    pub pan: Vec2,
    /// 是否正在左键拖拽平移预览画布。
    pub panning: bool,
    /// 当前通道过滤模式。
    pub channel: VramChannelFilter,
    /// 是否绘制透明棋盘格底纹。
    pub checkerboard: bool,
    /// 是否在图集页预览上叠加子项框线。
    pub overlay_bounds: bool,
    /// 从左侧树/列表点击子项时是否自动居中并适度放大。
    pub auto_center_sub_item: bool,
    /// 预览画布上次左键点击时间戳（用于 350ms 双击重置 Fit）。
    pub last_canvas_click_ms: Option<u64>,
    /// 异步 PNG 导出状态。
    pub export_state: VramExportState,
    /// 标志位：下次发射时将当前选中项滚动至左侧列表可视区中部。
    pub pending_scroll_to_selection: bool,
    /// 左侧树模式通用 `TreeViewState`（支持 3 层结构、水平滚动与 `reveal_node`）。
    pub resource_tree: crate::tree_bridge::DevToolsTreeState,
    /// 左侧树/列表主区滚动状态。
    pub list_scroll: ScrollState,
    /// 左侧树/列表显式滚动持久化策略（强制 [`ScrollPersistence::Ephemeral`]，ADR-0062）。
    pub list_scroll_persistence: ScrollPersistence,
    /// 右侧底部属性卡滚动状态。
    pub props_scroll: ScrollState,
    /// 右侧底部属性卡显式滚动持久化策略（强制 [`ScrollPersistence::Ephemeral`]，ADR-0062）。
    pub props_scroll_persistence: ScrollPersistence,
}

impl Default for VramInspectorState {
    fn default() -> Self {
        Self::new()
    }
}

impl VramInspectorState {
    /// 创建默认显存检查器交互状态。
    #[must_use]
    pub fn new() -> Self {
        Self {
            view_mode: VramViewMode::Tree,
            sort_by: VramSortBy::Bytes,
            sort_order: VramSortOrder::Desc,
            category_filter: None,
            search_edit: TextEditState::new(),
            search_focused: false,
            category_dropdown_open: false,
            sort_dropdown_open: false,
            channel_dropdown_open: false,
            frozen: false,
            split_ratio: 0.48,
            expanded_categories: FxHashSet::default(),
            initialized_categories: FxHashSet::default(),
            expanded_pages: FxHashSet::default(),
            uncapped_pages: FxHashSet::default(),
            selection: None,
            multi_selection: FxHashSet::default(),
            selection_anchor: None,
            hovered_category: None,
            hovered_sub_item: None,
            zoom: 1.0,
            fit_mode: true,
            pan: Vec2::ZERO,
            panning: false,
            channel: VramChannelFilter::Rgba,
            checkerboard: true,
            overlay_bounds: true,
            auto_center_sub_item: true,
            last_canvas_click_ms: None,
            export_state: VramExportState::Idle,
            pending_scroll_to_selection: false,
            resource_tree: crate::tree_bridge::DevToolsTreeState::default(),
            list_scroll: ScrollState::new(),
            list_scroll_persistence: ScrollPersistence::Ephemeral,
            props_scroll: ScrollState::new(),
            props_scroll_persistence: ScrollPersistence::Ephemeral,
        }
    }

    /// 只读访问 VRAM 搜索过滤关键词（零双写镜像，直接投影无头 `TextEditState`）。
    #[must_use]
    pub fn search_query(&self) -> &str {
        self.search_edit.committed_text()
    }

    /// 判断目标项是否处于当前选中或多选集合中。
    #[must_use]
    pub fn is_selected(&self, target: VramSelection) -> bool {
        self.selection == Some(target) || self.multi_selection.contains(&target)
    }

    /// 单选目标项（重置多选集合与 `Shift` 锚点）。
    pub fn select_single(&mut self, target: VramSelection) {
        self.selection = Some(target);
        self.selection_anchor = Some(target);
        self.multi_selection.clear();
        self.multi_selection.insert(target);
    }

    /// `PrimaryMod` 离散多选切换目标项。
    pub fn toggle_multi_selection(&mut self, target: VramSelection) {
        if let Some(cur) = self.selection {
            self.multi_selection.insert(cur);
        }
        if self.multi_selection.contains(&target) {
            self.multi_selection.remove(&target);
            if self.selection == Some(target) {
                self.selection = self.multi_selection.iter().next().copied();
            }
        } else {
            self.multi_selection.insert(target);
            self.selection = Some(target);
            self.selection_anchor = Some(target);
        }
    }

    /// `Shift` 连续范围多选：按当前可见行顺序选中锚点与目标下标闭区间内的所有可选行。
    pub fn select_range_from_rows(&mut self, rows: &[VramVisibleRowKind], target_idx: usize) {
        let row_to_sel = |kind: VramVisibleRowKind| -> Option<VramSelection> {
            match kind {
                VramVisibleRowKind::Category(cat) => Some(VramSelection::Category(cat)),
                VramVisibleRowKind::Resource(id) => Some(VramSelection::Resource(id)),
                VramVisibleRowKind::SubItem {
                    resource_id,
                    sub_item_index,
                } => Some(VramSelection::SubItem {
                    resource_id,
                    sub_item_index,
                }),
                VramVisibleRowKind::UncapPage(id) => Some(VramSelection::UncapPage(id)),
                VramVisibleRowKind::EmptyCategory => None,
            }
        };
        let Some(&target_kind) = rows.get(target_idx) else {
            return;
        };
        let Some(target_sel) = row_to_sel(target_kind) else {
            return;
        };
        let anchor_sel = self
            .selection_anchor
            .or(self.selection)
            .unwrap_or(target_sel);
        let anchor_idx = rows
            .iter()
            .position(|&k| row_to_sel(k) == Some(anchor_sel))
            .unwrap_or(target_idx);
        let (lo, hi) = if anchor_idx <= target_idx {
            (anchor_idx, target_idx)
        } else {
            (target_idx, anchor_idx)
        };
        self.multi_selection.clear();
        for &kind in &rows[lo..=hi] {
            if let Some(sel) = row_to_sel(kind)
                && !matches!(sel, VramSelection::UncapPage(_))
            {
                self.multi_selection.insert(sel);
            }
        }
        self.selection = Some(target_sel);
        self.selection_anchor = Some(anchor_sel);
    }

    /// 首次见到非空分类时自动展开其 Level 0 行，同时允许用户后续手动折叠。
    pub fn sync_default_categories(&mut self, snapshot: &GpuVramInventorySnapshot) {
        for cat in VramCategory::ALL {
            if snapshot.bytes_for(cat) > 0 && self.initialized_categories.insert(cat) {
                self.expanded_categories.insert(cat);
            }
        }
    }
}

/// 控制台日志严重级别（纯数据，供 `ConsoleLogStore` 与 `DevToolsPanel::Console` 共享）。
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ConsoleLevel {
    /// 追踪级详细日志。
    Trace,
    /// 调试级日志。
    Debug,
    /// 常规信息日志（默认）。
    #[default]
    Info,
    /// 警告级日志。
    Warn,
    /// 错误级日志。
    Error,
}

impl ConsoleLevel {
    /// 级别过滤位掩码：Trace。
    pub const BIT_TRACE: u8 = 1 << 0;
    /// 级别过滤位掩码：Debug。
    pub const BIT_DEBUG: u8 = 1 << 1;
    /// 级别过滤位掩码：Info。
    pub const BIT_INFO: u8 = 1 << 2;
    /// 级别过滤位掩码：Warn。
    pub const BIT_WARN: u8 = 1 << 3;
    /// 级别过滤位掩码：Error。
    pub const BIT_ERROR: u8 = 1 << 4;
    /// 全级别开启掩码。
    pub const MASK_ALL: u8 =
        Self::BIT_TRACE | Self::BIT_DEBUG | Self::BIT_INFO | Self::BIT_WARN | Self::BIT_ERROR;
    /// 默认开启掩码（Debug + Info + Warn + Error）。
    pub const MASK_DEFAULT: u8 =
        Self::BIT_DEBUG | Self::BIT_INFO | Self::BIT_WARN | Self::BIT_ERROR;
    /// 全部级别枚举顺序（按工具栏展示从高到低排列）。
    pub const ALL: [Self; 5] = [
        Self::Error,
        Self::Warn,
        Self::Info,
        Self::Debug,
        Self::Trace,
    ];

    /// 返回当前级别对应的单个掩码位。
    #[must_use]
    pub const fn bit(self) -> u8 {
        match self {
            Self::Trace => Self::BIT_TRACE,
            Self::Debug => Self::BIT_DEBUG,
            Self::Info => Self::BIT_INFO,
            Self::Warn => Self::BIT_WARN,
            Self::Error => Self::BIT_ERROR,
        }
    }

    /// 返回规范小写级别名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }

    /// 返回紧凑单字符级别标签（`E` / `W` / `I` / `D` / `T`）。
    #[must_use]
    pub const fn short_tag(self) -> &'static str {
        match self {
            Self::Trace => "T",
            Self::Debug => "D",
            Self::Info => "I",
            Self::Warn => "W",
            Self::Error => "E",
        }
    }

    /// 宽松解析级别字符串（忽略大小写）。
    #[must_use]
    pub fn from_str_loose(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "trace" | "t" => Some(Self::Trace),
            "debug" | "d" => Some(Self::Debug),
            "info" | "i" => Some(Self::Info),
            "warn" | "warning" | "w" => Some(Self::Warn),
            "error" | "err" | "e" => Some(Self::Error),
            _ => None,
        }
    }
}

/// 控制台日志来源通道。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsoleSource {
    /// 进程标准输出流（`stdout`）。
    Stdout,
    /// 进程标准错误流（`stderr`）。
    Stderr,
    /// `log` crate 全局日志桥接器。
    Log,
    /// `tracing` 写入器或订阅器。
    Tracing,
}

impl ConsoleSource {
    /// 返回用于固定数组索引的通道序号（`0..4`）。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Stdout => 0,
            Self::Stderr => 1,
            Self::Log => 2,
            Self::Tracing => 3,
        }
    }

    /// 返回规范小写来源名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
            Self::Log => "log",
            Self::Tracing => "tracing",
        }
    }

    /// 宽松解析来源名称（忽略大小写）。
    #[must_use]
    pub fn from_str_loose(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "stdout" | "out" => Some(Self::Stdout),
            "stderr" | "err" => Some(Self::Stderr),
            "log" => Some(Self::Log),
            "tracing" | "trace" => Some(Self::Tracing),
            _ => None,
        }
    }
}

/// Console 面板来源过滤器。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsoleSourceFilter {
    /// 全部来源。
    #[default]
    All,
    /// 仅标准输出。
    Stdout,
    /// 仅标准错误。
    Stderr,
    /// 仅 `log` 桥接器。
    Log,
    /// 仅 `tracing` 通道。
    Tracing,
}

impl ConsoleSourceFilter {
    /// 全部来源过滤胶囊按工具栏展示顺序排列。
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Stdout,
        Self::Stderr,
        Self::Log,
        Self::Tracing,
    ];

    /// 判断给定日志来源是否匹配当前过滤器。
    #[must_use]
    pub const fn matches(self, source: ConsoleSource) -> bool {
        match self {
            Self::All => true,
            Self::Stdout => matches!(source, ConsoleSource::Stdout),
            Self::Stderr => matches!(source, ConsoleSource::Stderr),
            Self::Log => matches!(source, ConsoleSource::Log),
            Self::Tracing => matches!(source, ConsoleSource::Tracing),
        }
    }

    /// 返回当前语言对应的来源过滤胶囊标签。
    #[must_use]
    pub const fn localized_label(self, strings: &DevToolsStrings) -> &'static str {
        match self {
            Self::All => strings.console_source_all,
            Self::Stdout => strings.console_source_stdout,
            Self::Stderr => strings.console_source_stderr,
            Self::Log => strings.console_source_log,
            Self::Tracing => strings.console_source_tracing,
        }
    }
}

/// 供 `DevToolsSnapshot` 与 Console 渲染器消费的单条只读日志记录。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevToolsConsoleEntry {
    /// 全局单调递增日志序列号。
    pub seq: u64,
    /// 相对捕获初始化时刻的毫秒时间戳。
    pub timestamp_ms: u64,
    /// 日志来源通道。
    pub source: ConsoleSource,
    /// 日志严重级别。
    pub level: ConsoleLevel,
    /// 可选模块目标（如 `unbound_app::gpu`）。
    pub target: String,
    /// 含原始 ANSI 控制序列的文本。
    pub raw_text: String,
    /// 已剥离 ANSI 控制序列的纯文本（与 `spans` 字节范围一一对应）。
    pub plain_text: String,
    /// 预解析完成的 ANSI 样式片段列表。
    pub spans: Vec<AnsiSpan>,
}

/// 轻量 O(1) 控制台统计摘要（全面板常驻零拷贝注入，用于 Console Tab 未读错误/警告徽标）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevToolsConsoleStats {
    /// 当前环形缓冲内保留的日志条数。
    pub total_entries: usize,
    /// 因容量或字节预算上限而被淘汰的历史日志条数。
    pub dropped_entries: u64,
    /// 最新一条日志的序列号（空缓冲为 `0`）。
    pub latest_seq: u64,
    /// 当前缓冲内 Error 级日志条数。
    pub error_count: u32,
    /// 当前缓冲内 Warn 级日志条数。
    pub warn_count: u32,
    /// 自上次在 Console 面板查看以来新增的未读 Error 级日志数。
    pub unread_error_count: u32,
    /// 自上次在 Console 面板查看以来新增的未读 Warn 级日志数。
    pub unread_warn_count: u32,
    /// 进程级控制台捕获是否已安装。
    pub capture_active: bool,
}

/// Performance 顶层面板的二级子视图（单帧抓帧已升格为顶层 `DevToolsPanel::Frame`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PerformanceSubView {
    /// 帧时间线、FPS / 1% Low / P95 指标与 CPU/GPU 分阶段拆解。
    #[default]
    Timeline,
    /// 进程 RAM 账本、GPU VRAM 分类账与 TLSF 显存块级格子图。
    MemoryVram,
}

impl PerformanceSubView {
    /// 全部二级子视图，按 Performance 子工具条展示顺序排列。
    pub const ALL: [Self; 2] = [Self::Timeline, Self::MemoryVram];

    /// 返回用于界面展示的英文子视图名。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Timeline => "Timeline",
            Self::MemoryVram => "Memory & VRAM",
        }
    }

    /// 根据本地化词表返回当前语言对应的子视图标签。
    #[must_use]
    pub const fn localized_label(self, strings: &DevToolsStrings) -> &'static str {
        match self {
            Self::Timeline => strings.perf_subview_timeline,
            Self::MemoryVram => strings.perf_subview_memory_vram,
        }
    }
}

/// DevTools 详情区标签页。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsTab {
    /// 样式、四层盒模型与源码位置。
    #[default]
    StylesAndLayout,
    /// 无障碍语义树投影。
    A11y,
    /// 事件冒泡追踪、几何体检违规列表与渲染诊断叠层开关。
    EventsAndHealth,
}

impl DevToolsTab {
    /// 全部标签页，按工具栏展示顺序排列。
    pub const ALL: [Self; 3] = [Self::StylesAndLayout, Self::A11y, Self::EventsAndHealth];

    /// 返回用于界面展示的英文标签名。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::StylesAndLayout => "Styles & Layout",
            Self::A11y => "A11y",
            Self::EventsAndHealth => "Events & Health",
        }
    }
}

/// DevTools 面板可交互热区的语义解码目标。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DevToolsHitTarget {
    /// 面板背景容器（用于拦截穿透点击）。
    Panel,
    /// 工具栏 Pick Element 切换按钮。
    PickButton,
    /// 工具栏 3D 爆炸视图开关按钮。
    ToggleExplodedViewButton,
    /// 工具栏审查拦截锁开关按钮。
    ToggleInspectInterceptButton,
    /// 工具栏停靠模式切换/下拉菜单触发按钮。
    DockToggleButton,
    /// 停靠下拉菜单背景容器。
    DockMenu,
    /// 停靠下拉菜单中的指定停靠方向选项。
    DockMenuOption(DevToolsDockSide),
    /// 多窗口目标选择器按钮。
    TargetWindowButton,
    /// 多窗口目标下拉菜单背景容器。
    TargetWindowMenu,
    /// 多窗口目标下拉菜单条目（携带 `target_windows` 下标）。
    TargetWindowItem(usize),
    /// 工具栏盒模型高亮开关按钮。
    ToggleBoxModelButton,
    /// 工具栏违规红框开关按钮。
    ToggleViolationsButton,
    /// 工具栏关闭按钮。
    CloseButton,
    /// 内联节点过滤搜索框。
    SearchBox,
    /// 搜索栏：跳转至上一匹配项（`▲`）。
    SearchPrevButton,
    /// 搜索栏：跳转至下一匹配项（`▼`）。
    SearchNextButton,
    /// 搜索栏：清空搜索词（`×`）。
    SearchClearButton,
    /// 抽屉外边缘尺寸拖拽手柄。
    ResizeHandle,
    /// 树区与详情区之间的分割拖拽手柄。
    SplitterHandle,
    /// 详情区标签页按钮。
    Tab(DevToolsTab),
    /// Styles 页签：样式属性过滤输入框。
    StyleFilterBox,
    /// Styles 页签：样式属性过滤一键清空按钮（`×`，BG-06）。
    StyleFilterClearButton,
    /// Console 空态：全关日志级别时一键恢复全部级别按钮（BG-05）。
    ConsoleRestoreLevelsButton,
    /// Performance 工具条：清空录制数据按钮（BG-04）。
    PerfClearButton,
    /// Performance 工具条：重置时间轴缩放按钮（BG-04）。
    PerfResetZoomButton,
    /// Frame 历史下拉：清空全部帧捕获历史按钮（BG-03）。
    FrameHistoryClearButton,
    /// Frame 历史下拉：单条删除帧捕获历史按钮（携带下标，BG-03）。
    FrameHistoryDeleteOption(usize),
    /// Frame HDR 调试行：一键重置曝光/Gamma 按钮（BG-08）。
    FrameTexHdrReset,
    /// Frame HDR 调试行：显式色调映射算子选择按钮（BG-08）。
    FrameTexHdrToneMapOption(unbound_gpu::HdrToneMapOp),
    /// VRAM 预览控制条：关闭预览/取消选中按钮（BG-09）。
    VramClosePreviewButton,
    /// Elements 覆写清除撤销按钮（BG-07）。
    UndoOverridesButton,
    /// Console 清空撤销按钮（BG-05）。
    UndoConsoleButton,
    /// Frame 帧历史清空撤销按钮（BG-03）。
    UndoFrameHistoryButton,
    /// Styles 页签：`:hov` 强制伪状态面板切换按钮。
    ForceStateToggleButton,
    /// Styles 页签：单个伪状态强制开关复选框。
    ForcedPseudoStateCheckbox(PseudoStateKind),
    /// Styles 页签：一键清除全部实时调试覆写按钮。
    ClearOverridesButton,
    /// Events & Health 页签：布局边界线框叠层开关。
    ToggleLayoutBoundsButton,
    /// Events & Health 页签：命中热区线框叠层开关。
    ToggleHitRegionsButton,
    /// Events 页签：暂停/继续事件录制按钮。
    EventsPauseButton,
    /// Events 页签：清空事件轨迹按钮。
    EventsClearButton,
    /// Events 页签：事件分类过滤胶囊按钮。
    EventFilterChip(DevToolsEventFilter),
    /// Events 页签：单条事件记录卡片（携带 `snapshot.event_trace` 原始下标）。
    EventRow(usize),
    /// Events 页签：展开事件详情内的目标节点跳转按钮（携带 `snapshot.event_trace` 原始下标）。
    EventJumpTargetButton(usize),
    /// 源码位置一键复制按钮。
    CopySourceButton,
    /// 紧凑诊断摘要一键复制按钮。
    CopySummaryButton,
    /// 当前选中节点区域截图复制按钮。
    CopyScreenshotButton,
    /// Elements 树单行（携带 `snapshot.nodes` 下标索引）。
    TreeRow(usize),
    /// Elements 树行展开/折叠箭头（携带 `snapshot.nodes` 下标索引）。
    TreeToggle(usize),
    /// 违规列表单行（携带违规列表索引）。
    ViolationRow(usize),
    /// 底栏祖先面包屑节点按钮（携带 `snapshot.nodes` 下标索引）。
    BreadcrumbNode(usize),
    /// 可选中文本跨度（携带当帧 `DevToolsSelectableSpan::id`）。
    SelectableSpan(u32),
    /// DevTools 独立右键菜单背景容器。
    ContextMenu,
    /// DevTools 独立右键菜单条目（携带 `DevToolsContextMenuState::items` 下标）。
    ContextMenuItem(usize),
    /// DevTools 独立右键级联二级子菜单背景容器。
    ContextSubmenu,
    /// DevTools 独立右键级联二级子菜单条目（携带父项下标与子项下标）。
    ContextSubmenuItem {
        /// 根菜单父项逻辑下标。
        parent_index: usize,
        /// 二级子菜单条目逻辑下标。
        child_index: usize,
    },
    /// 顶部工具栏顶层面板 Tab 容器（仅用于焦点作用域与 A11y `TabList`，不发兜底热区）。
    PanelTabsStrip,
    /// 顶部工具栏顶层面板 Tab（`Elements` / `Console` / `Performance` / `Frame` / `VRAM`）。
    PanelTab(DevToolsPanel),
    /// 顶部工具栏单个顶层面板 Tab 关闭按钮（`×`）。
    PanelTabClose(DevToolsPanel),
    /// 顶部工具栏末位 `+` 面板管理菜单触发按钮。
    PanelAddButton,
    /// 顶部工具栏 `+` 面板勾选菜单背景容器。
    PanelAddMenu,
    /// 顶部工具栏 `+` 面板勾选菜单条目。
    PanelAddMenuItem(DevToolsPanel),
    /// Performance 面板二级子视图 Tab（`Timeline` / `Memory & VRAM` / `Frame Capture`）。
    PerfSubViewTab(PerformanceSubView),
    /// Performance 工具条录制启停按钮（`Record` / `Stop`）。
    PerfRecordButton,
    /// Performance 工具条单帧捕获按钮（`Capture Frame`）。
    PerfCaptureFrameButton,
    /// Performance 工具条刷新 TLSF 显存拓扑按钮（`Refresh VRAM`）。
    PerfRefreshTlsfButton,
    /// Frame Capture 子视图：单条 Pass 筛选行（携带 `frame_capture.passes` 下标）。
    CapturePassRow(usize),
    /// Frame Capture 子视图：单条捕获图元行（携带 `CapturedPrimitive::index`）。
    CapturePrimitiveRow(u32),
    /// Frame Capture 子视图：从捕获图元跳转至 Elements 的按钮（携带 `CapturedPrimitive::index`）。
    CapturePrimitiveJumpButton(u32),
    /// Console 工具条：清空日志按钮。
    ConsoleClearButton,
    /// Console 工具条：跟随底部自动滚动开关。
    ConsoleFollowTailButton,
    /// Console 工具条：自动折行开关。
    ConsoleWrapButton,
    /// Console 工具条：时间戳显示开关。
    ConsoleTimestampsButton,
    /// Console 工具条：日志过滤搜索框。
    ConsoleSearchBox,
    /// Console 工具条：清空搜索词按钮。
    ConsoleSearchClearButton,
    /// Console 工具条：复制全部过滤后日志按钮。
    ConsoleCopyAllButton,
    /// Console 工具条：级别过滤胶囊按钮。
    ConsoleLevelChip(ConsoleLevel),
    /// Console 工具条：来源过滤胶囊按钮。
    ConsoleSourceChip(ConsoleSourceFilter),
    /// Console 虚拟化日志视口单行（携带当前过滤列表下标）。
    ConsoleRow(usize),
    /// Performance VRAM 卡片：跳转至显存检查器按钮。
    PerfOpenVramInspectorButton,
    /// VRAM 总览：12 类彩色堆叠条单段。
    VramStackedBarSegment(VramCategory),
    /// VRAM 总览：未分类差值说明图标。
    VramDeltaInfoIcon,
    /// VRAM 工具栏：视图模式切换按钮（Tree / List）。
    VramViewModeButton(VramViewMode),
    /// VRAM 工具栏：搜索过滤框。
    VramSearchBox,
    /// VRAM 工具栏：清空搜索按钮。
    VramSearchClearButton,
    /// VRAM 工具栏：分类筛选下拉触发按钮。
    VramCategoryDropdownButton,
    /// VRAM 工具栏：清除分类筛选按钮。
    VramCategoryClearButton,
    /// VRAM 工具栏：分类筛选下拉菜单条目。
    VramCategoryOption(Option<VramCategory>),
    /// VRAM 工具栏：排序下拉触发按钮。
    VramSortDropdownButton,
    /// VRAM 工具栏/List 表头：指定排序字段列头或菜单项。
    VramSortColumnHeader(VramSortBy),
    /// VRAM 工具栏：单次刷新快照按钮。
    VramRefreshButton,
    /// VRAM 工具栏：Live / Frozen 冻结开关按钮。
    VramFreezeButton,
    /// VRAM 工具栏：复制摘要按钮（Markdown / JSON）。
    VramCopySummaryButton(VramExportFormat),
    /// VRAM 树/列表：可见行（携带可见列表下标）。
    VramRow(usize),
    /// VRAM 树/列表：行展开箭头或「Show all」按钮（携带可见列表下标）。
    VramRowToggle(usize),
    /// VRAM 预览控制条：Fit 适配画布按钮。
    VramPreviewFitButton,
    /// VRAM 预览控制条：1:1 像素按钮。
    VramPreviewOneToOneButton,
    /// VRAM 预览控制条：7 态通道切换按钮。
    VramChannelButton(VramChannelFilter),
    /// VRAM 预览控制条：窄屏通道下拉按钮。
    VramChannelDropdownButton,
    /// VRAM 预览控制条：棋盘格底纹开关按钮。
    VramCheckerboardToggle,
    /// VRAM 预览控制条：图集子项框线叠加开关按钮。
    VramOverlayBoundsToggle,
    /// VRAM 预览控制条：导出 PNG 按钮。
    VramExportPngButton,
    /// VRAM 预览区：2D 纹理交互画布。
    VramPreviewCanvas,
    /// VRAM 预览区：叠加子项热区（携带 `sub_item_index`）。
    VramSubItemOverlay(u32),
    /// VRAM 降级视图：CustomViewport 跳转预览 Resolve 目标按钮。
    VramPreviewResolveButton,
    /// VRAM 属性卡：一键复制摘要按钮。
    VramPropsCopySummaryButton,
    /// VRAM 右下属性卡区域热区（用于点击聚焦与右键上下文菜单）。
    VramPropertiesArea,
    /// Frame 顶栏：完整抓帧（Inspect）按钮。
    FrameCaptureInspectButton,
    /// Frame 顶栏：仅计时抓帧（Timing Only）按钮。
    FrameCaptureTimingButton,
    /// Frame 顶栏：历史帧下拉触发按钮。
    FrameHistoryDropdownButton,
    /// Frame 历史帧下拉菜单条目（携带下标）。
    FrameHistoryOption(usize),
    /// Frame 顶栏：像素拾取（Pick Pixel）切换按钮。
    FramePickPixelButton,
    /// Frame 窄屏步进条：上一事件按钮。
    FrameStepPrevButton,
    /// Frame 窄屏步进条：下一事件按钮。
    FrameStepNextButton,
    /// Frame 事件树：搜索输入框。
    FrameSearchBox,
    /// Frame 事件树：清空搜索按钮。
    FrameSearchClearButton,
    /// Frame 宽屏左栏拖拽分隔条。
    FrameLeftSplitter,
    /// Frame 宽屏/中屏右栏拖拽分隔条。
    FrameRightSplitter,
    /// Frame 事件树单行（携带 `event_id`）。
    FrameEventRow(u32),
    /// Frame 事件树展开/折叠箭头（携带 `event_id`）。
    FrameEventToggle(u32),
    /// Frame 宽屏/中屏检查器标签页。
    FrameInspectorTabButton(FrameInspectorTab),
    /// Frame 窄屏底部抽屉标签页。
    FrameNarrowTabButton(FrameNarrowDrawerTab),
    /// Frame 资源列表中的锚点 RT 快照行（携带下标）。
    FrameRtSnapshotRow(usize),
    /// Frame 像素历史跳转至 Elements 按钮（携带像素历史条目下标）。
    FrameJumpElementButton(usize),
    /// Frame 资源列表跳转至 VRAM 检查器按钮（携带 RT 快照下标）。
    FrameJumpVramButton(usize),
    /// Frame 共享纹理检视器：画布热区。
    FrameTexCanvas,
    /// Frame 共享纹理检视器：Fit 按钮。
    FrameTexFitButton,
    /// Frame 共享纹理检视器：1:1 按钮。
    FrameTexOneToOneButton,
    /// Frame 共享纹理检视器：7 态通道按钮。
    FrameTexChannelButton(VramChannelFilter),
    /// Frame 共享纹理检视器：窄屏通道下拉按钮。
    FrameTexChannelDropdownButton,
    /// Frame 共享纹理检视器：棋盘格底纹开关。
    FrameTexCheckerboardToggle,
    /// Frame 共享纹理检视器：导出 PNG 按钮。
    FrameTexExportPngButton,
    /// Frame 共享纹理检视器：深度重映射开关。
    FrameTexDepthRemapToggle,
    /// Frame 共享纹理检视器：HDR 色调映射循环按钮。
    FrameTexHdrToneMapButton,
    /// Frame 共享纹理检视器：双槽卷帘对比开关。
    FrameTexCompareToggle,
    /// Frame 共享纹理检视器：卷帘分割线拖拽手柄。
    FrameTexCompareHandle,
    /// Frame 共享纹理检视器：诊断视图循环按钮。
    FrameTexDiagnosticModeButton,
    /// Frame 共享纹理检视器：诊断作用面（冻结/实时）切换按钮。
    FrameTexDiagnosticSurfaceButton,
    /// Frame 共享纹理检视器：像素十字准星开关。
    FrameTexCrosshairToggle,
    /// Frame 单步重放 Before/After 阶段切换按钮。
    FrameReplayStageToggle,
    /// Frame Pipeline 页签 Indirect/Draw 明细折叠开关。
    FramePipelineIndirectToggle,
    /// Frame Resources 页签取消钉选 RT 并跟随事件重放按钮。
    FrameUnpinRtButton,
    /// Frame 共享纹理检视器：窄屏工具栏溢出“更多”按钮。
    FrameTexMoreMenuButton,
    /// Frame 共享纹理检视器：卷帘对比 B 槽选择按钮。
    FrameTexCompareSlotBButton,
    /// Frame 共享纹理检视器：卷帘对比 B 槽下拉选项（携带菜单项索引）。
    FrameTexCompareSlotBOption(usize),
    /// Frame 共享纹理检视器：深度下限减小。
    FrameTexDepthMinDec,
    /// Frame 共享纹理检视器：深度下限增大。
    FrameTexDepthMinInc,
    /// Frame 共享纹理检视器：深度上限减小。
    FrameTexDepthMaxDec,
    /// Frame 共享纹理检视器：深度上限增大。
    FrameTexDepthMaxInc,
    /// Frame 共享纹理检视器：重置深度区间。
    FrameTexDepthReset,
    /// Frame 共享纹理检视器：HDR 曝光 EV 减小。
    FrameTexHdrEvDec,
    /// Frame 共享纹理检视器：HDR 曝光 EV 增大。
    FrameTexHdrEvInc,
    /// Frame 共享纹理检视器：HDR Gamma 减小。
    FrameTexHdrGammaDec,
    /// Frame 共享纹理检视器：HDR Gamma 增大。
    FrameTexHdrGammaInc,
}

/// 解码由 `unbound-widgets::scroll::emit_scrollbar` 衍生的 DevTools 滚动条滑块/轨道热区键，
/// 返回 `(owner_scroll_key, axis, is_thumb)`。
#[must_use]
pub const fn decode_devtools_scrollbar_key(
    key: u64,
) -> Option<(u64, unbound_widgets::scroll::ScrollbarAxis, bool)> {
    use unbound_widgets::scroll::{
        SCROLLBAR_HORIZONTAL_THUMB_HIT_MASK, SCROLLBAR_HORIZONTAL_TRACK_HIT_MASK,
        SCROLLBAR_VERTICAL_THUMB_HIT_MASK, SCROLLBAR_VERTICAL_TRACK_HIT_MASK, ScrollbarAxis,
    };
    let v_thumb = key ^ SCROLLBAR_VERTICAL_THUMB_HIT_MASK;
    if (v_thumb & DEVTOOLS_KEY_MASK) == DEVTOOLS_KEY_BASE {
        return Some((v_thumb, ScrollbarAxis::Vertical, true));
    }
    let v_track = key ^ SCROLLBAR_VERTICAL_TRACK_HIT_MASK;
    if (v_track & DEVTOOLS_KEY_MASK) == DEVTOOLS_KEY_BASE {
        return Some((v_track, ScrollbarAxis::Vertical, false));
    }
    let h_thumb = key ^ SCROLLBAR_HORIZONTAL_THUMB_HIT_MASK;
    if (h_thumb & DEVTOOLS_KEY_MASK) == DEVTOOLS_KEY_BASE {
        return Some((h_thumb, ScrollbarAxis::Horizontal, true));
    }
    let h_track = key ^ SCROLLBAR_HORIZONTAL_TRACK_HIT_MASK;
    if (h_track & DEVTOOLS_KEY_MASK) == DEVTOOLS_KEY_BASE {
        return Some((h_track, ScrollbarAxis::Horizontal, false));
    }
    None
}

/// 判断给定 `u64` 节点键是否属于 DevTools 高位保留命名空间（含滚动条滑块与轨道衍生键）。
#[must_use]
pub const fn is_devtools_key(key: u64) -> bool {
    (key & DEVTOOLS_KEY_MASK) == DEVTOOLS_KEY_BASE || decode_devtools_scrollbar_key(key).is_some()
}

/// 构造面板容器背景热区键。
#[must_use]
pub const fn devtools_panel_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PANEL
}

/// 构造工具栏 Pick 按钮热区键。
#[must_use]
pub const fn devtools_pick_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PICK_BUTTON
}

/// 构造工具栏 3D 爆炸视图开关按钮热区键。
#[must_use]
pub const fn devtools_exploded_view_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_EXPLODED_VIEW
}

/// 构造工具栏审查拦截锁开关按钮热区键。
#[must_use]
pub const fn devtools_inspect_intercept_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_INSPECT_INTERCEPT
}

/// 构造工具栏停靠切换/下拉菜单触发按钮热区键。
#[must_use]
pub const fn devtools_dock_toggle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_DOCK_TOGGLE
}

/// 构造停靠下拉菜单背景热区键。
#[must_use]
pub const fn devtools_dock_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_DOCK_MENU_BG
}

/// 构造停靠下拉菜单指定选项热区键。
#[must_use]
pub const fn devtools_dock_option_key(side: DevToolsDockSide) -> u64 {
    let code = match side {
        DevToolsDockSide::Right => STATIC_DOCK_OPT_RIGHT,
        DevToolsDockSide::Bottom => STATIC_DOCK_OPT_BOTTOM,
        DevToolsDockSide::Left => STATIC_DOCK_OPT_LEFT,
        DevToolsDockSide::Undocked => STATIC_DOCK_OPT_UNDOCKED,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造多窗口目标选择器按钮热区键。
#[must_use]
pub const fn devtools_target_window_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TARGET_WINDOW_BUTTON
}

/// 构造多窗口目标下拉菜单背景热区键。
#[must_use]
pub const fn devtools_target_window_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TARGET_MENU_BG
}

/// 构造多窗口目标下拉菜单条目热区键。
#[must_use]
pub const fn devtools_target_window_item_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_TARGET_WINDOW_ITEM | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造工具栏盒模型高亮开关按钮热区键。
#[must_use]
pub const fn devtools_toggle_box_model_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_BOX_MODEL
}

/// 构造工具栏违规红框开关按钮热区键。
#[must_use]
pub const fn devtools_toggle_violations_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_VIOLATIONS
}

/// 构造工具栏关闭按钮热区键。
#[must_use]
pub const fn devtools_close_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CLOSE_BUTTON
}

/// 构造搜索输入框热区键。
#[must_use]
pub const fn devtools_search_box_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_SEARCH_BOX
}

/// 构造搜索栏上一匹配项按钮热区键。
#[must_use]
pub const fn devtools_search_prev_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_SEARCH_PREV
}

/// 构造搜索栏下一匹配项按钮热区键。
#[must_use]
pub const fn devtools_search_next_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_SEARCH_NEXT
}

/// 构造搜索栏清空按钮热区键。
#[must_use]
pub const fn devtools_search_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_SEARCH_CLEAR
}

/// 构造抽屉边缘缩放拖拽手柄热区键。
#[must_use]
pub const fn devtools_resize_handle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_RESIZE_HANDLE
}

/// 构造树区与详情区分隔拖拽手柄热区键。
#[must_use]
pub const fn devtools_splitter_handle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_SPLITTER_HANDLE
}

/// 构造详情区指定 Tab 按钮热区键。
#[must_use]
pub const fn devtools_tab_key(tab: DevToolsTab) -> u64 {
    let code = match tab {
        DevToolsTab::StylesAndLayout => STATIC_TAB_STYLES_AND_LAYOUT,
        DevToolsTab::A11y => STATIC_TAB_A11Y,
        DevToolsTab::EventsAndHealth => STATIC_TAB_EVENTS_AND_HEALTH,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 Styles 页签样式过滤输入框热区键。
#[must_use]
pub const fn devtools_style_filter_box_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_STYLE_FILTER_BOX
}

/// 返回 Styles 页签样式过滤一键清空按钮的稳定热区键（BG-06）。
#[must_use]
pub const fn devtools_style_filter_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_STYLE_FILTER_CLEAR
}

/// 返回 Console 空态「恢复全部级别」按钮的稳定热区键（BG-05）。
#[must_use]
pub const fn devtools_console_restore_levels_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_RESTORE_LEVELS
}

/// 返回 Performance 工具条「清空」按钮的稳定热区键（BG-04）。
#[must_use]
pub const fn devtools_perf_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_CLEAR
}

/// 返回 Performance 工具条「重置缩放」按钮的稳定热区键（BG-04）。
#[must_use]
pub const fn devtools_perf_reset_zoom_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_RESET_ZOOM
}

/// 返回 Frame 历史下拉「清空历史」按钮的稳定热区键（BG-03）。
#[must_use]
pub const fn devtools_frame_history_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HISTORY_CLEAR
}

/// 返回 Frame 历史下拉单条删除按钮的稳定热区键（BG-03）。
#[must_use]
pub const fn devtools_frame_history_delete_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_HISTORY_DELETE | ((index as u64) & 0x00FF_FFFF)
}

/// 返回 Frame HDR 参数重置按钮的稳定热区键（BG-08）。
#[must_use]
pub const fn devtools_frame_hdr_reset_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_RESET
}

/// 返回指定 HDR 色调映射算子显式选择按钮的稳定热区键（BG-08）。
#[must_use]
pub const fn devtools_frame_hdr_tonemap_op_key(op: unbound_gpu::HdrToneMapOp) -> u64 {
    let idx = match op {
        unbound_gpu::HdrToneMapOp::Linear => 0,
        unbound_gpu::HdrToneMapOp::AcesFilmic => 1,
        unbound_gpu::HdrToneMapOp::AgX => 2,
        unbound_gpu::HdrToneMapOp::KhronosPbrNeutral => 3,
        unbound_gpu::HdrToneMapOp::ReinhardExtended => 4,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_FRAME_HDR_TONEMAP_OP_BASE + idx)
}

/// 返回 VRAM 预览区「关闭预览」按钮的稳定热区键（BG-09）。
#[must_use]
pub const fn devtools_vram_close_preview_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CLOSE_PREVIEW
}

/// 返回 Elements 覆写清除撤销按钮的稳定热区键（BG-07）。
#[must_use]
pub const fn devtools_undo_overrides_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_UNDO_OVERRIDES
}

/// 返回 Console 清空撤销按钮的稳定热区键（BG-05）。
#[must_use]
pub const fn devtools_undo_console_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_UNDO_CONSOLE
}

/// 返回 Frame 历史清空撤销按钮的稳定热区键（BG-03）。
#[must_use]
pub const fn devtools_undo_frame_history_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_UNDO_FRAME_HISTORY
}

/// 构造 Styles 页签 `:hov` 强制伪状态面板切换按钮热区键。
#[must_use]
pub const fn devtools_force_state_toggle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FORCE_STATE_TOGGLE
}

/// 构造 Styles 页签指定伪状态强制开关热区键。
#[must_use]
pub const fn devtools_forced_pseudo_state_key(kind: PseudoStateKind) -> u64 {
    let code = match kind {
        PseudoStateKind::Hover => STATIC_FORCE_HOVER,
        PseudoStateKind::Active => STATIC_FORCE_ACTIVE,
        PseudoStateKind::Focus => STATIC_FORCE_FOCUS,
        PseudoStateKind::Disabled => STATIC_FORCE_DISABLED,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 Styles 页签一键清除全部实时覆写按钮热区键。
#[must_use]
pub const fn devtools_clear_overrides_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CLEAR_OVERRIDES
}

/// 构造 Events & Health 页签布局边界线框叠层开关热区键。
#[must_use]
pub const fn devtools_toggle_layout_bounds_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_LAYOUT_BOUNDS
}

/// 构造 Events & Health 页签命中热区线框叠层开关热区键。
#[must_use]
pub const fn devtools_toggle_hit_regions_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_HIT_REGIONS
}

/// 构造 Events 页签暂停/继续事件录制按钮热区键。
#[must_use]
pub const fn devtools_events_pause_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_EVENTS_PAUSE
}

/// 构造 Events 页签清空事件按钮热区键。
#[must_use]
pub const fn devtools_events_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_EVENTS_CLEAR
}

/// 构造 Events 页签分类过滤胶囊按钮热区键。
#[must_use]
pub const fn devtools_event_filter_key(filter: DevToolsEventFilter) -> u64 {
    let code = match filter {
        DevToolsEventFilter::All => STATIC_EVENT_FILTER_ALL,
        DevToolsEventFilter::Pointer => STATIC_EVENT_FILTER_POINTER,
        DevToolsEventFilter::Key => STATIC_EVENT_FILTER_KEY,
        DevToolsEventFilter::Focus => STATIC_EVENT_FILTER_FOCUS,
        DevToolsEventFilter::Scroll => STATIC_EVENT_FILTER_SCROLL,
        DevToolsEventFilter::Action => STATIC_EVENT_FILTER_ACTION,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 Events 页签单条事件卡片热区键（嵌入 `snapshot.event_trace` 原始下标）。
#[must_use]
pub const fn devtools_event_row_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_EVENT_ROW | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 Events 页签展开详情目标节点跳转按钮热区键（嵌入 `snapshot.event_trace` 原始下标）。
#[must_use]
pub const fn devtools_event_jump_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_EVENT_JUMP_TARGET | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造源码位置复制按钮热区键。
#[must_use]
pub const fn devtools_copy_source_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_COPY_SOURCE
}

/// 构造诊断摘要复制按钮热区键。
#[must_use]
pub const fn devtools_copy_summary_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_COPY_SUMMARY
}

/// 构造当前选中节点区域截图复制按钮热区键。
#[must_use]
pub const fn devtools_copy_screenshot_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_COPY_SCREENSHOT
}

/// 构造 Elements 树区滚动容器静态子键。
#[must_use]
pub const fn devtools_tree_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TREE_SCROLL
}

/// 构造详情区滚动容器静态子键。
#[must_use]
pub const fn devtools_detail_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_DETAIL_SCROLL
}

/// 构造 Elements 树行热区键（嵌入 `snapshot.nodes` 下标索引的低 28 位载荷）。
#[must_use]
pub const fn devtools_tree_row_key(node_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_TREE_ROW | ((node_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 Elements 树行展开/折叠箭头热区键（嵌入 `snapshot.nodes` 下标索引的低 28 位载荷）。
#[must_use]
pub const fn devtools_tree_toggle_key(node_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_TREE_TOGGLE | ((node_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造违规列表行热区键（嵌入列表下标低 28 位）。
#[must_use]
pub const fn devtools_violation_row_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_VIOLATION_ROW | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造底栏祖先面包屑节点热区键（嵌入 `snapshot.nodes` 下标索引的低 28 位载荷）。
#[must_use]
pub const fn devtools_breadcrumb_node_key(node_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_BREADCRUMB_NODE | ((node_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造可选中文本跨度热区键（嵌入 `span_id` 低 28 位载荷）。
#[must_use]
pub const fn devtools_selectable_span_key(span_id: u32) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_SELECTABLE_SPAN | ((span_id as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 DevTools 独立右键菜单背景热区键。
#[must_use]
pub const fn devtools_context_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONTEXT_MENU
}

/// 构造 DevTools 独立右键菜单条目热区键（嵌入条目索引低 28 位载荷）。
#[must_use]
pub const fn devtools_context_menu_item_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_CONTEXT_MENU_ITEM | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 DevTools 独立右键级联二级子菜单背景热区键。
#[must_use]
pub const fn devtools_context_submenu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONTEXT_SUBMENU
}

/// 构造 DevTools 独立右键级联二级子菜单条目热区键（高 12 位父下标 + 低 12 位子下标）。
#[must_use]
pub const fn devtools_context_submenu_item_key(parent_index: usize, child_index: usize) -> u64 {
    let packed = (((parent_index as u64) & 0x0FFF) << 12) | ((child_index as u64) & 0x0FFF);
    DEVTOOLS_KEY_BASE | KIND_CONTEXT_SUBMENU_ITEM | (packed & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造顶部工具栏顶层面板 Tab 容器键（供 `Tabs` 焦点作用域与 `TabList` A11y 复用）。
#[must_use]
pub const fn devtools_panel_tabs_strip_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PANEL_TABS_STRIP
}

/// 构造顶部工具栏顶层面板 Tab 热区键。
#[must_use]
pub const fn devtools_panel_tab_key(panel: DevToolsPanel) -> u64 {
    let code = match panel {
        DevToolsPanel::Elements => STATIC_PANEL_ELEMENTS,
        DevToolsPanel::Console => STATIC_PANEL_CONSOLE,
        DevToolsPanel::Performance => STATIC_PANEL_PERFORMANCE,
        DevToolsPanel::Frame => STATIC_PANEL_FRAME,
        DevToolsPanel::Vram => STATIC_PANEL_VRAM,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造顶部工具栏单个顶层面板 Tab 关闭按钮（`×`）热区键。
#[must_use]
pub const fn devtools_panel_tab_close_key(panel: DevToolsPanel) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_PANEL_CLOSE_BASE + panel.index() as u64)
}

/// 构造顶部工具栏末位 `+` 面板勾选菜单触发按钮热区键。
#[must_use]
pub const fn devtools_panel_add_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PANEL_ADD_BUTTON
}

/// 构造顶部工具栏 `+` 面板勾选菜单背景热区键。
#[must_use]
pub const fn devtools_panel_add_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PANEL_ADD_MENU
}

/// 构造顶部工具栏 `+` 面板勾选菜单单个条目热区键。
#[must_use]
pub const fn devtools_panel_add_menu_item_key(panel: DevToolsPanel) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_PANEL_ADD_ITEM_BASE + panel.index() as u64)
}

/// 构造 Console 清空按钮热区键。
#[must_use]
pub const fn devtools_console_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_CLEAR
}

/// 构造 Console 跟随底部开关热区键。
#[must_use]
pub const fn devtools_console_follow_tail_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_FOLLOW_TAIL
}

/// 构造 Console 自动折行开关热区键。
#[must_use]
pub const fn devtools_console_wrap_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_WRAP
}

/// 构造 Console 时间戳开关热区键。
#[must_use]
pub const fn devtools_console_timestamps_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_TIMESTAMPS
}

/// 构造 Console 搜索框热区键。
#[must_use]
pub const fn devtools_console_search_box_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_SEARCH_BOX
}

/// 构造 Console 搜索清空按钮热区键。
#[must_use]
pub const fn devtools_console_search_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_SEARCH_CLEAR
}

/// 构造 Console 复制全部按钮热区键。
#[must_use]
pub const fn devtools_console_copy_all_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_COPY_ALL
}

/// 构造 Console 虚拟化滚动容器静态子键。
#[must_use]
pub const fn devtools_console_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_SCROLL
}

/// 构造 Console 级别过滤胶囊热区键。
#[must_use]
pub const fn devtools_console_level_chip_key(level: ConsoleLevel) -> u64 {
    let code = match level {
        ConsoleLevel::Trace => STATIC_CONSOLE_LEVEL_TRACE,
        ConsoleLevel::Debug => STATIC_CONSOLE_LEVEL_DEBUG,
        ConsoleLevel::Info => STATIC_CONSOLE_LEVEL_INFO,
        ConsoleLevel::Warn => STATIC_CONSOLE_LEVEL_WARN,
        ConsoleLevel::Error => STATIC_CONSOLE_LEVEL_ERROR,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 Console 来源过滤胶囊热区键。
#[must_use]
pub const fn devtools_console_source_chip_key(filter: ConsoleSourceFilter) -> u64 {
    let code = match filter {
        ConsoleSourceFilter::All => STATIC_CONSOLE_SOURCE_ALL,
        ConsoleSourceFilter::Stdout => STATIC_CONSOLE_SOURCE_STDOUT,
        ConsoleSourceFilter::Stderr => STATIC_CONSOLE_SOURCE_STDERR,
        ConsoleSourceFilter::Log => STATIC_CONSOLE_SOURCE_LOG,
        ConsoleSourceFilter::Tracing => STATIC_CONSOLE_SOURCE_TRACING,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 Console 日志单行热区键（嵌入当前过滤视图下标）。
#[must_use]
pub const fn devtools_console_row_key(filtered_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_CONSOLE_ROW | ((filtered_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 Performance 二级子视图 Tab 热区键。
#[must_use]
pub const fn devtools_perf_subview_key(view: PerformanceSubView) -> u64 {
    let code = match view {
        PerformanceSubView::Timeline => STATIC_PERF_SUBVIEW_TIMELINE,
        PerformanceSubView::MemoryVram => STATIC_PERF_SUBVIEW_MEMORY_VRAM,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 Performance 工具条录制启停按钮热区键。
#[must_use]
pub const fn devtools_perf_record_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_RECORD_TOGGLE
}

/// 构造 Performance 工具条单帧捕获按钮热区键。
#[must_use]
pub const fn devtools_perf_capture_frame_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_CAPTURE_FRAME
}

/// 构造 Performance 工具条刷新 TLSF 显存拓扑按钮热区键。
#[must_use]
pub const fn devtools_perf_refresh_tlsf_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_REFRESH_TLSF
}

/// 构造 Performance 主工作区滚动容器静态子键。
#[must_use]
pub const fn devtools_perf_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_SCROLL
}

/// 构造 Frame Capture Pass 列表行热区键（嵌入 `frame_capture.passes` 下标）。
#[must_use]
pub const fn devtools_capture_pass_row_key(pass_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_CAPTURE_PASS | ((pass_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 Frame Capture 图元列表行热区键（嵌入 `CapturedPrimitive::index`）。
#[must_use]
pub const fn devtools_capture_primitive_row_key(prim_index: u32) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_CAPTURE_PRIMITIVE | ((prim_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 Frame Capture 图元跳转 Elements 按钮热区键（嵌入 `CapturedPrimitive::index`）。
#[must_use]
pub const fn devtools_capture_primitive_jump_key(prim_index: u32) -> u64 {
    DEVTOOLS_KEY_BASE
        | KIND_CAPTURE_PRIMITIVE_JUMP
        | ((prim_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 Performance VRAM 卡片跳转显存检查器按钮热区键。
#[must_use]
pub const fn devtools_perf_open_vram_inspector_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_OPEN_VRAM_INSPECTOR
}

/// 构造 VRAM 堆叠占比条指定分类分段热区键。
#[must_use]
pub const fn devtools_vram_stacked_segment_key(category: VramCategory) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_VRAM_STACKED_SEG_BASE + category as u64)
}

/// 构造 VRAM 未分类差值说明图标热区键。
#[must_use]
pub const fn devtools_vram_delta_info_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_DELTA_INFO
}

/// 构造 VRAM 分类下拉菜单背景热区键。
#[must_use]
pub const fn devtools_vram_category_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CAT_MENU
}

/// 构造 VRAM 排序下拉菜单背景热区键。
#[must_use]
pub const fn devtools_vram_sort_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_SORT_MENU
}

/// 构造 VRAM 通道下拉菜单背景热区键。
#[must_use]
pub const fn devtools_vram_channel_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CH_MENU
}

/// 构造 VRAM 导出/复制反馈 Toast 节点键。
#[must_use]
pub const fn devtools_vram_toast_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_TOAST
}

/// 构造 VRAM 视图模式切换按钮热区键。
#[must_use]
pub const fn devtools_vram_view_mode_key(mode: VramViewMode) -> u64 {
    let code = match mode {
        VramViewMode::Tree => STATIC_VRAM_VIEW_TREE,
        VramViewMode::List => STATIC_VRAM_VIEW_LIST,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 VRAM 搜索过滤框热区键。
#[must_use]
pub const fn devtools_vram_search_box_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_SEARCH_BOX
}

/// 构造 VRAM 清空搜索按钮热区键。
#[must_use]
pub const fn devtools_vram_search_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_SEARCH_CLEAR
}

/// 构造 VRAM 分类筛选下拉触发按钮热区键。
#[must_use]
pub const fn devtools_vram_category_dropdown_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CAT_DROPDOWN
}

/// 构造 VRAM 清除分类筛选按钮热区键。
#[must_use]
pub const fn devtools_vram_category_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CAT_CLEAR
}

/// 构造 VRAM 分类筛选下拉条目热区键。
#[must_use]
pub const fn devtools_vram_category_option_key(category: Option<VramCategory>) -> u64 {
    let code = match category {
        None => STATIC_VRAM_CAT_OPT_ALL,
        Some(cat) => STATIC_VRAM_CAT_OPT_BASE + cat as u64,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 VRAM 排序下拉触发按钮热区键。
#[must_use]
pub const fn devtools_vram_sort_dropdown_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_SORT_DROPDOWN
}

/// 构造 VRAM 排序字段列头或下拉条目热区键。
#[must_use]
pub const fn devtools_vram_sort_column_key(sort_by: VramSortBy) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_VRAM_SORT_COL_BASE + sort_by.index() as u64)
}

/// 构造 VRAM 刷新快照按钮热区键。
#[must_use]
pub const fn devtools_vram_refresh_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_REFRESH
}

/// 构造 VRAM Live / Frozen 冻结开关按钮热区键。
#[must_use]
pub const fn devtools_vram_freeze_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_FREEZE
}

/// 构造 VRAM 剪贴板摘要复制按钮热区键。
#[must_use]
pub const fn devtools_vram_copy_summary_key(format: VramExportFormat) -> u64 {
    let code = match format {
        VramExportFormat::Markdown => STATIC_VRAM_COPY_MD,
        VramExportFormat::Json => STATIC_VRAM_COPY_JSON,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 VRAM 树/列表可见行热区键（携带可见行下标）。
#[must_use]
pub const fn devtools_vram_row_key(visible_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_VRAM_ROW | ((visible_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 VRAM 树行展开箭头或「Show all」按钮热区键（携带可见行下标）。
#[must_use]
pub const fn devtools_vram_row_toggle_key(visible_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_VRAM_ROW_TOGGLE | ((visible_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 VRAM 预览画布 Fit 按钮热区键。
#[must_use]
pub const fn devtools_vram_preview_fit_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_ZOOM_FIT
}

/// 构造 VRAM 预览画布 1:1 按钮热区键。
#[must_use]
pub const fn devtools_vram_preview_one_to_one_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_ZOOM_1_1
}

/// 构造 VRAM 预览通道切换按钮热区键。
#[must_use]
pub const fn devtools_vram_channel_key(channel: VramChannelFilter) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_VRAM_CH_BASE + channel.index() as u64)
}

/// 构造 VRAM 窄屏通道下拉触发按钮热区键。
#[must_use]
pub const fn devtools_vram_channel_dropdown_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CH_DROPDOWN
}

/// 构造 VRAM 预览棋盘格开关按钮热区键。
#[must_use]
pub const fn devtools_vram_checkerboard_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CHECKERBOARD
}

/// 构造 VRAM 预览图集子项框线叠加开关按钮热区键。
#[must_use]
pub const fn devtools_vram_overlay_bounds_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_OVERLAY_BOUNDS
}

/// 构造 VRAM 预览导出 PNG 按钮热区键。
#[must_use]
pub const fn devtools_vram_export_png_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_EXPORT_PNG
}

/// 构造 VRAM 预览 2D 画布热区键。
#[must_use]
pub const fn devtools_vram_preview_canvas_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_PREVIEW_CANVAS
}

/// 构造 VRAM 预览图集子项叠加框热区键。
#[must_use]
pub const fn devtools_vram_subitem_overlay_key(sub_item_index: u32) -> u64 {
    DEVTOOLS_KEY_BASE
        | KIND_VRAM_SUBITEM_OVERLAY
        | ((sub_item_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 VRAM CustomViewport 跳转预览 Resolve 目标按钮热区键。
#[must_use]
pub const fn devtools_vram_preview_resolve_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_PREVIEW_RESOLVE
}

/// 构造 VRAM 属性卡一键复制摘要按钮热区键。
#[must_use]
pub const fn devtools_vram_props_copy_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_PROPS_COPY
}

/// 构造 VRAM 树/列表主区滚动容器静态子键。
#[must_use]
pub const fn devtools_vram_list_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_LIST_SCROLL
}

/// 构造 VRAM 底部属性卡滚动容器静态子键。
#[must_use]
pub const fn devtools_vram_props_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_PROPS_SCROLL
}

/// 构造 VRAM 右下属性卡区域热区稳定键。
#[must_use]
pub const fn devtools_vram_props_area_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_PROPS_AREA
}

/// 构造 `Frame` 面板完整抓帧（Inspect）按钮热区键。
#[must_use]
pub const fn devtools_frame_capture_inspect_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CAPTURE_INSPECT
}

/// 构造 `Frame` 面板仅计时抓帧（Timing Only）按钮热区键。
#[must_use]
pub const fn devtools_frame_capture_timing_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CAPTURE_TIMING
}

/// 构造 `Frame` 面板历史帧下拉按钮热区键。
#[must_use]
pub const fn devtools_frame_history_dropdown_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HISTORY_DROPDOWN
}

/// 构造 `Frame` 面板历史帧下拉菜单外框键。
#[must_use]
pub const fn devtools_frame_history_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HISTORY_MENU
}

/// 构造 `Frame` 面板历史帧下拉项热区键。
#[must_use]
pub const fn devtools_frame_history_option_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_HISTORY_OPTION | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 `Frame` 面板像素拾取切换按钮热区键。
#[must_use]
pub const fn devtools_frame_pick_pixel_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_PICK_PIXEL
}

/// 构造 `Frame` 面板窄屏上一事件步进按钮热区键。
#[must_use]
pub const fn devtools_frame_step_prev_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_STEP_PREV
}

/// 构造 `Frame` 面板窄屏下一事件步进按钮热区键。
#[must_use]
pub const fn devtools_frame_step_next_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_STEP_NEXT
}

/// 构造 `Frame` 面板事件搜索输入框热区键。
#[must_use]
pub const fn devtools_frame_search_box_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_SEARCH_BOX
}

/// 构造 `Frame` 面板事件搜索清空按钮热区键。
#[must_use]
pub const fn devtools_frame_search_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_SEARCH_CLEAR
}

/// 构造 `Frame` 面板事件树滚动容器键。
#[must_use]
pub const fn devtools_frame_events_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_EVENTS_SCROLL
}

/// 构造 `Frame` 面板属性检查器滚动容器键。
#[must_use]
pub const fn devtools_frame_inspector_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_INSPECTOR_SCROLL
}

/// 构造 `Frame` 面板宽屏左栏拖拽分隔条热区键。
#[must_use]
pub const fn devtools_frame_left_splitter_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_LEFT_SPLITTER
}

/// 构造 `Frame` 面板宽屏/中屏右栏拖拽分隔条热区键。
#[must_use]
pub const fn devtools_frame_right_splitter_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_RIGHT_SPLITTER
}

/// 构造 `Frame` 面板宽屏/中屏检查器标签页热区键。
#[must_use]
pub const fn devtools_frame_inspector_tab_key(tab: FrameInspectorTab) -> u64 {
    let code = match tab {
        FrameInspectorTab::Pipeline => STATIC_FRAME_TAB_PIPELINE,
        FrameInspectorTab::Resources => STATIC_FRAME_TAB_RESOURCES,
        FrameInspectorTab::Pixel => STATIC_FRAME_TAB_PIXEL,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 `Frame` 面板窄屏底部抽屉标签页热区键。
#[must_use]
pub const fn devtools_frame_narrow_tab_key(tab: FrameNarrowDrawerTab) -> u64 {
    let code = match tab {
        FrameNarrowDrawerTab::Events => STATIC_FRAME_NARROW_EVENTS,
        FrameNarrowDrawerTab::Pipeline => STATIC_FRAME_NARROW_PIPELINE,
        FrameNarrowDrawerTab::Resources => STATIC_FRAME_NARROW_RESOURCES,
        FrameNarrowDrawerTab::Pixel => STATIC_FRAME_NARROW_PIXEL,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

/// 构造 `Frame` 面板事件树单行热区键。
#[must_use]
pub const fn devtools_frame_event_row_key(event_id: u32) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_EVENT_ROW | (event_id as u64 & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 `Frame` 面板事件树折叠/展开箭头热区键。
#[must_use]
pub const fn devtools_frame_event_toggle_key(event_id: u32) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_EVENT_TOGGLE | (event_id as u64 & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 `Frame` 面板资源页签锚点 RT 快照行热区键。
#[must_use]
pub const fn devtools_frame_rt_snapshot_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_RT_SNAPSHOT | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 `Frame` 面板像素历史跳转至 `Elements` 按钮热区键。
#[must_use]
pub const fn devtools_frame_jump_element_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_JUMP_ELEMENT | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 `Frame` 面板资源页签跳转至 `VRAM` 检查器按钮热区键。
#[must_use]
pub const fn devtools_frame_jump_vram_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_JUMP_VRAM | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 构造 `Frame` 面板共享纹理检视器画布热区键。
#[must_use]
pub const fn devtools_frame_tex_canvas_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TEX_CANVAS
}

/// 构造 `Frame` 面板共享纹理检视器 Fit 按钮热区键。
#[must_use]
pub const fn devtools_frame_tex_fit_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TEX_FIT
}

/// 构造 `Frame` 面板共享纹理检视器 1:1 按钮热区键。
#[must_use]
pub const fn devtools_frame_tex_one_to_one_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TEX_ONE_TO_ONE
}

/// 构造 `Frame` 面板共享纹理检视器 7 态通道按钮热区键。
#[must_use]
pub const fn devtools_frame_channel_key(channel: VramChannelFilter) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_FRAME_CH_BASE + channel.index() as u64)
}

/// 构造 `Frame` 面板共享纹理检视器窄屏通道下拉按钮热区键。
#[must_use]
pub const fn devtools_frame_channel_dropdown_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CH_DROPDOWN
}

/// 构造 `Frame` 面板共享纹理检视器通道下拉菜单外框键。
#[must_use]
pub const fn devtools_frame_channel_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CH_MENU
}

/// 构造 `Frame` 面板共享纹理检视器棋盘格开关热区键。
#[must_use]
pub const fn devtools_frame_checkerboard_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CHECKERBOARD
}

/// 构造 `Frame` 面板共享纹理检视器导出 PNG 按钮热区键。
#[must_use]
pub const fn devtools_frame_export_png_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_EXPORT_PNG
}

/// 构造 `Frame` 面板共享纹理检视器深度重映射开关热区键。
#[must_use]
pub const fn devtools_frame_depth_remap_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_REMAP
}

/// 构造 `Frame` 面板共享纹理检视器 HDR 色调映射按钮热区键。
#[must_use]
pub const fn devtools_frame_hdr_tonemap_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_TONEMAP
}

/// 构造 `Frame` 面板共享纹理检视器卷帘对比开关热区键。
#[must_use]
pub const fn devtools_frame_compare_toggle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_COMPARE_TOGGLE
}

/// 构造 `Frame` 面板共享纹理检视器卷帘分割线手柄热区键。
#[must_use]
pub const fn devtools_frame_compare_handle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_COMPARE_HANDLE
}

/// 构造 `Frame` 面板共享纹理检视器诊断视图切换按钮热区键。
#[must_use]
pub const fn devtools_frame_diag_mode_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DIAG_MODE
}

/// 构造 `Frame` 面板共享纹理检视器诊断作用面切换按钮热区键。
#[must_use]
pub const fn devtools_frame_diag_surface_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DIAG_SURFACE
}

/// 构造 `Frame` 面板共享纹理检视器像素十字准星开关热区键。
#[must_use]
pub const fn devtools_frame_crosshair_toggle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CROSSHAIR_TOGGLE
}

/// 构造 `Frame` 面板非阻断 Toast 轻提示键。
#[must_use]
pub const fn devtools_frame_toast_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TOAST
}

/// 返回 `Frame` 面板单步重放 Before/After 切换热区键。
#[must_use]
pub const fn devtools_frame_replay_stage_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_REPLAY_STAGE
}

/// 返回 `Frame` 面板 Pipeline 页签 Indirect/Draw 折叠开关热区键。
#[must_use]
pub const fn devtools_frame_pipeline_indirect_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_PIPELINE_INDIRECT
}

/// 返回 `Frame` 面板 Resources 页签取消钉选 RT 按钮热区键。
#[must_use]
pub const fn devtools_frame_unpin_rt_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_UNPIN_RT
}

/// 返回 `Frame` 面板纹理工具栏溢出“更多”菜单按钮热区键。
#[must_use]
pub const fn devtools_frame_tex_more_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TEX_MORE_MENU
}

/// 返回 `Frame` 面板纹理工具栏溢出“更多”菜单浮层容器键。
#[must_use]
pub const fn devtools_frame_tex_more_popup_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TEX_MORE_POPUP
}

/// 返回 `Frame` 面板卷帘对比 B 槽选择按钮热区键。
#[must_use]
pub const fn devtools_frame_compare_slot_b_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_COMPARE_SLOT_B_BTN
}

/// 返回 `Frame` 面板卷帘对比 B 槽下拉菜单容器键。
#[must_use]
pub const fn devtools_frame_compare_slot_b_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_COMPARE_SLOT_B_MENU
}

/// 返回 `Frame` 面板卷帘对比 B 槽下拉选项热区键。
#[must_use]
pub const fn devtools_frame_compare_slot_b_option_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_COMPARE_B_OPTION | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

/// 返回 `Frame` 面板深度下限减小按钮热区键。
#[must_use]
pub const fn devtools_frame_depth_min_dec_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_MIN_DEC
}

/// 返回 `Frame` 面板深度下限增大按钮热区键。
#[must_use]
pub const fn devtools_frame_depth_min_inc_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_MIN_INC
}

/// 返回 `Frame` 面板深度上限减小按钮热区键。
#[must_use]
pub const fn devtools_frame_depth_max_dec_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_MAX_DEC
}

/// 返回 `Frame` 面板深度上限增大按钮热区键。
#[must_use]
pub const fn devtools_frame_depth_max_inc_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_MAX_INC
}

/// 返回 `Frame` 面板重置深度区间按钮热区键。
#[must_use]
pub const fn devtools_frame_depth_reset_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_RESET
}

/// 返回 `Frame` 面板 HDR 曝光 EV 减小按钮热区键。
#[must_use]
pub const fn devtools_frame_hdr_ev_dec_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_EV_DEC
}

/// 返回 `Frame` 面板 HDR 曝光 EV 增大按钮热区键。
#[must_use]
pub const fn devtools_frame_hdr_ev_inc_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_EV_INC
}

/// 返回 `Frame` 面板 HDR Gamma 减小按钮热区键。
#[must_use]
pub const fn devtools_frame_hdr_gamma_dec_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_GAMMA_DEC
}

/// 返回 `Frame` 面板 HDR Gamma 增大按钮热区键。
#[must_use]
pub const fn devtools_frame_hdr_gamma_inc_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_GAMMA_INC
}

/// 将 [`DevToolsHitTarget`] 编码为确定性 `u64` 热区键。
#[must_use]
pub const fn encode_devtools_key(target: DevToolsHitTarget) -> u64 {
    match target {
        DevToolsHitTarget::Panel => devtools_panel_key(),
        DevToolsHitTarget::PickButton => devtools_pick_button_key(),
        DevToolsHitTarget::ToggleExplodedViewButton => devtools_exploded_view_button_key(),
        DevToolsHitTarget::ToggleInspectInterceptButton => devtools_inspect_intercept_button_key(),
        DevToolsHitTarget::DockToggleButton => devtools_dock_toggle_key(),
        DevToolsHitTarget::DockMenu => devtools_dock_menu_key(),
        DevToolsHitTarget::DockMenuOption(side) => devtools_dock_option_key(side),
        DevToolsHitTarget::TargetWindowButton => devtools_target_window_button_key(),
        DevToolsHitTarget::TargetWindowMenu => devtools_target_window_menu_key(),
        DevToolsHitTarget::TargetWindowItem(idx) => devtools_target_window_item_key(idx),
        DevToolsHitTarget::ToggleBoxModelButton => devtools_toggle_box_model_key(),
        DevToolsHitTarget::ToggleViolationsButton => devtools_toggle_violations_key(),
        DevToolsHitTarget::CloseButton => devtools_close_button_key(),
        DevToolsHitTarget::SearchBox => devtools_search_box_key(),
        DevToolsHitTarget::SearchPrevButton => devtools_search_prev_key(),
        DevToolsHitTarget::SearchNextButton => devtools_search_next_key(),
        DevToolsHitTarget::SearchClearButton => devtools_search_clear_key(),
        DevToolsHitTarget::ResizeHandle => devtools_resize_handle_key(),
        DevToolsHitTarget::SplitterHandle => devtools_splitter_handle_key(),
        DevToolsHitTarget::Tab(tab) => devtools_tab_key(tab),
        DevToolsHitTarget::StyleFilterBox => devtools_style_filter_box_key(),
        DevToolsHitTarget::StyleFilterClearButton => devtools_style_filter_clear_key(),
        DevToolsHitTarget::ConsoleRestoreLevelsButton => devtools_console_restore_levels_key(),
        DevToolsHitTarget::PerfClearButton => devtools_perf_clear_key(),
        DevToolsHitTarget::PerfResetZoomButton => devtools_perf_reset_zoom_key(),
        DevToolsHitTarget::FrameHistoryClearButton => devtools_frame_history_clear_key(),
        DevToolsHitTarget::FrameHistoryDeleteOption(idx) => devtools_frame_history_delete_key(idx),
        DevToolsHitTarget::FrameTexHdrReset => devtools_frame_hdr_reset_key(),
        DevToolsHitTarget::FrameTexHdrToneMapOption(op) => devtools_frame_hdr_tonemap_op_key(op),
        DevToolsHitTarget::VramClosePreviewButton => devtools_vram_close_preview_key(),
        DevToolsHitTarget::UndoOverridesButton => devtools_undo_overrides_key(),
        DevToolsHitTarget::UndoConsoleButton => devtools_undo_console_key(),
        DevToolsHitTarget::UndoFrameHistoryButton => devtools_undo_frame_history_key(),
        DevToolsHitTarget::ForceStateToggleButton => devtools_force_state_toggle_key(),
        DevToolsHitTarget::ForcedPseudoStateCheckbox(kind) => {
            devtools_forced_pseudo_state_key(kind)
        }
        DevToolsHitTarget::ClearOverridesButton => devtools_clear_overrides_key(),
        DevToolsHitTarget::ToggleLayoutBoundsButton => devtools_toggle_layout_bounds_key(),
        DevToolsHitTarget::ToggleHitRegionsButton => devtools_toggle_hit_regions_key(),
        DevToolsHitTarget::EventsPauseButton => devtools_events_pause_key(),
        DevToolsHitTarget::EventsClearButton => devtools_events_clear_key(),
        DevToolsHitTarget::EventFilterChip(filter) => devtools_event_filter_key(filter),
        DevToolsHitTarget::EventRow(idx) => devtools_event_row_key(idx),
        DevToolsHitTarget::EventJumpTargetButton(idx) => devtools_event_jump_key(idx),
        DevToolsHitTarget::CopySourceButton => devtools_copy_source_key(),
        DevToolsHitTarget::CopySummaryButton => devtools_copy_summary_key(),
        DevToolsHitTarget::CopyScreenshotButton => devtools_copy_screenshot_key(),
        DevToolsHitTarget::TreeRow(node_index) => devtools_tree_row_key(node_index),
        DevToolsHitTarget::TreeToggle(node_index) => devtools_tree_toggle_key(node_index),
        DevToolsHitTarget::ViolationRow(index) => devtools_violation_row_key(index),
        DevToolsHitTarget::BreadcrumbNode(node_index) => devtools_breadcrumb_node_key(node_index),
        DevToolsHitTarget::SelectableSpan(span_id) => devtools_selectable_span_key(span_id),
        DevToolsHitTarget::ContextMenu => devtools_context_menu_key(),
        DevToolsHitTarget::ContextMenuItem(index) => devtools_context_menu_item_key(index),
        DevToolsHitTarget::ContextSubmenu => devtools_context_submenu_key(),
        DevToolsHitTarget::ContextSubmenuItem {
            parent_index,
            child_index,
        } => devtools_context_submenu_item_key(parent_index, child_index),
        DevToolsHitTarget::PanelTabsStrip => devtools_panel_tabs_strip_key(),
        DevToolsHitTarget::PanelTab(panel) => devtools_panel_tab_key(panel),
        DevToolsHitTarget::PanelTabClose(panel) => devtools_panel_tab_close_key(panel),
        DevToolsHitTarget::PanelAddButton => devtools_panel_add_button_key(),
        DevToolsHitTarget::PanelAddMenu => devtools_panel_add_menu_key(),
        DevToolsHitTarget::PanelAddMenuItem(panel) => devtools_panel_add_menu_item_key(panel),
        DevToolsHitTarget::PerfSubViewTab(view) => devtools_perf_subview_key(view),
        DevToolsHitTarget::PerfRecordButton => devtools_perf_record_key(),
        DevToolsHitTarget::PerfCaptureFrameButton => devtools_perf_capture_frame_key(),
        DevToolsHitTarget::PerfRefreshTlsfButton => devtools_perf_refresh_tlsf_key(),
        DevToolsHitTarget::CapturePassRow(idx) => devtools_capture_pass_row_key(idx),
        DevToolsHitTarget::CapturePrimitiveRow(idx) => devtools_capture_primitive_row_key(idx),
        DevToolsHitTarget::CapturePrimitiveJumpButton(idx) => {
            devtools_capture_primitive_jump_key(idx)
        }
        DevToolsHitTarget::ConsoleClearButton => devtools_console_clear_key(),
        DevToolsHitTarget::ConsoleFollowTailButton => devtools_console_follow_tail_key(),
        DevToolsHitTarget::ConsoleWrapButton => devtools_console_wrap_key(),
        DevToolsHitTarget::ConsoleTimestampsButton => devtools_console_timestamps_key(),
        DevToolsHitTarget::ConsoleSearchBox => devtools_console_search_box_key(),
        DevToolsHitTarget::ConsoleSearchClearButton => devtools_console_search_clear_key(),
        DevToolsHitTarget::ConsoleCopyAllButton => devtools_console_copy_all_key(),
        DevToolsHitTarget::ConsoleLevelChip(level) => devtools_console_level_chip_key(level),
        DevToolsHitTarget::ConsoleSourceChip(filter) => devtools_console_source_chip_key(filter),
        DevToolsHitTarget::ConsoleRow(idx) => devtools_console_row_key(idx),
        DevToolsHitTarget::PerfOpenVramInspectorButton => devtools_perf_open_vram_inspector_key(),
        DevToolsHitTarget::VramStackedBarSegment(cat) => devtools_vram_stacked_segment_key(cat),
        DevToolsHitTarget::VramDeltaInfoIcon => devtools_vram_delta_info_key(),
        DevToolsHitTarget::VramViewModeButton(mode) => devtools_vram_view_mode_key(mode),
        DevToolsHitTarget::VramSearchBox => devtools_vram_search_box_key(),
        DevToolsHitTarget::VramSearchClearButton => devtools_vram_search_clear_key(),
        DevToolsHitTarget::VramCategoryDropdownButton => devtools_vram_category_dropdown_key(),
        DevToolsHitTarget::VramCategoryClearButton => devtools_vram_category_clear_key(),
        DevToolsHitTarget::VramCategoryOption(cat) => devtools_vram_category_option_key(cat),
        DevToolsHitTarget::VramSortDropdownButton => devtools_vram_sort_dropdown_key(),
        DevToolsHitTarget::VramSortColumnHeader(by) => devtools_vram_sort_column_key(by),
        DevToolsHitTarget::VramRefreshButton => devtools_vram_refresh_key(),
        DevToolsHitTarget::VramFreezeButton => devtools_vram_freeze_key(),
        DevToolsHitTarget::VramCopySummaryButton(fmt) => devtools_vram_copy_summary_key(fmt),
        DevToolsHitTarget::VramRow(idx) => devtools_vram_row_key(idx),
        DevToolsHitTarget::VramRowToggle(idx) => devtools_vram_row_toggle_key(idx),
        DevToolsHitTarget::VramPreviewFitButton => devtools_vram_preview_fit_key(),
        DevToolsHitTarget::VramPreviewOneToOneButton => devtools_vram_preview_one_to_one_key(),
        DevToolsHitTarget::VramChannelButton(ch) => devtools_vram_channel_key(ch),
        DevToolsHitTarget::VramChannelDropdownButton => devtools_vram_channel_dropdown_key(),
        DevToolsHitTarget::VramCheckerboardToggle => devtools_vram_checkerboard_key(),
        DevToolsHitTarget::VramOverlayBoundsToggle => devtools_vram_overlay_bounds_key(),
        DevToolsHitTarget::VramExportPngButton => devtools_vram_export_png_key(),
        DevToolsHitTarget::VramPreviewCanvas => devtools_vram_preview_canvas_key(),
        DevToolsHitTarget::VramSubItemOverlay(idx) => devtools_vram_subitem_overlay_key(idx),
        DevToolsHitTarget::VramPreviewResolveButton => devtools_vram_preview_resolve_key(),
        DevToolsHitTarget::VramPropsCopySummaryButton => devtools_vram_props_copy_key(),
        DevToolsHitTarget::VramPropertiesArea => devtools_vram_props_area_key(),
        DevToolsHitTarget::FrameCaptureInspectButton => devtools_frame_capture_inspect_key(),
        DevToolsHitTarget::FrameCaptureTimingButton => devtools_frame_capture_timing_key(),
        DevToolsHitTarget::FrameHistoryDropdownButton => devtools_frame_history_dropdown_key(),
        DevToolsHitTarget::FrameHistoryOption(idx) => devtools_frame_history_option_key(idx),
        DevToolsHitTarget::FramePickPixelButton => devtools_frame_pick_pixel_key(),
        DevToolsHitTarget::FrameStepPrevButton => devtools_frame_step_prev_key(),
        DevToolsHitTarget::FrameStepNextButton => devtools_frame_step_next_key(),
        DevToolsHitTarget::FrameSearchBox => devtools_frame_search_box_key(),
        DevToolsHitTarget::FrameSearchClearButton => devtools_frame_search_clear_key(),
        DevToolsHitTarget::FrameLeftSplitter => devtools_frame_left_splitter_key(),
        DevToolsHitTarget::FrameRightSplitter => devtools_frame_right_splitter_key(),
        DevToolsHitTarget::FrameEventRow(id) => devtools_frame_event_row_key(id),
        DevToolsHitTarget::FrameEventToggle(id) => devtools_frame_event_toggle_key(id),
        DevToolsHitTarget::FrameInspectorTabButton(tab) => devtools_frame_inspector_tab_key(tab),
        DevToolsHitTarget::FrameNarrowTabButton(tab) => devtools_frame_narrow_tab_key(tab),
        DevToolsHitTarget::FrameRtSnapshotRow(idx) => devtools_frame_rt_snapshot_key(idx),
        DevToolsHitTarget::FrameJumpElementButton(idx) => devtools_frame_jump_element_key(idx),
        DevToolsHitTarget::FrameJumpVramButton(idx) => devtools_frame_jump_vram_key(idx),
        DevToolsHitTarget::FrameTexCanvas => devtools_frame_tex_canvas_key(),
        DevToolsHitTarget::FrameTexFitButton => devtools_frame_tex_fit_key(),
        DevToolsHitTarget::FrameTexOneToOneButton => devtools_frame_tex_one_to_one_key(),
        DevToolsHitTarget::FrameTexChannelButton(ch) => devtools_frame_channel_key(ch),
        DevToolsHitTarget::FrameTexChannelDropdownButton => devtools_frame_channel_dropdown_key(),
        DevToolsHitTarget::FrameTexCheckerboardToggle => devtools_frame_checkerboard_key(),
        DevToolsHitTarget::FrameTexExportPngButton => devtools_frame_export_png_key(),
        DevToolsHitTarget::FrameTexDepthRemapToggle => devtools_frame_depth_remap_key(),
        DevToolsHitTarget::FrameTexHdrToneMapButton => devtools_frame_hdr_tonemap_key(),
        DevToolsHitTarget::FrameTexCompareToggle => devtools_frame_compare_toggle_key(),
        DevToolsHitTarget::FrameTexCompareHandle => devtools_frame_compare_handle_key(),
        DevToolsHitTarget::FrameTexDiagnosticModeButton => devtools_frame_diag_mode_key(),
        DevToolsHitTarget::FrameTexDiagnosticSurfaceButton => devtools_frame_diag_surface_key(),
        DevToolsHitTarget::FrameTexCrosshairToggle => devtools_frame_crosshair_toggle_key(),
        DevToolsHitTarget::FrameReplayStageToggle => devtools_frame_replay_stage_key(),
        DevToolsHitTarget::FramePipelineIndirectToggle => devtools_frame_pipeline_indirect_key(),
        DevToolsHitTarget::FrameUnpinRtButton => devtools_frame_unpin_rt_key(),
        DevToolsHitTarget::FrameTexMoreMenuButton => devtools_frame_tex_more_menu_key(),
        DevToolsHitTarget::FrameTexCompareSlotBButton => devtools_frame_compare_slot_b_key(),
        DevToolsHitTarget::FrameTexCompareSlotBOption(idx) => {
            devtools_frame_compare_slot_b_option_key(idx)
        }
        DevToolsHitTarget::FrameTexDepthMinDec => devtools_frame_depth_min_dec_key(),
        DevToolsHitTarget::FrameTexDepthMinInc => devtools_frame_depth_min_inc_key(),
        DevToolsHitTarget::FrameTexDepthMaxDec => devtools_frame_depth_max_dec_key(),
        DevToolsHitTarget::FrameTexDepthMaxInc => devtools_frame_depth_max_inc_key(),
        DevToolsHitTarget::FrameTexDepthReset => devtools_frame_depth_reset_key(),
        DevToolsHitTarget::FrameTexHdrEvDec => devtools_frame_hdr_ev_dec_key(),
        DevToolsHitTarget::FrameTexHdrEvInc => devtools_frame_hdr_ev_inc_key(),
        DevToolsHitTarget::FrameTexHdrGammaDec => devtools_frame_hdr_gamma_dec_key(),
        DevToolsHitTarget::FrameTexHdrGammaInc => devtools_frame_hdr_gamma_inc_key(),
    }
}

/// 将高位保留键反向解析为 [`DevToolsHitTarget`]；非 DevTools 键或未知静态编码返回 `None`。
#[must_use]
pub const fn decode_devtools_key(key: u64) -> Option<DevToolsHitTarget> {
    if !is_devtools_key(key) {
        return None;
    }
    let kind = key & DEVTOOLS_KEY_KIND_MASK;
    let payload = key & DEVTOOLS_KEY_PAYLOAD_MASK;
    match kind {
        KIND_STATIC => match payload {
            STATIC_PANEL => Some(DevToolsHitTarget::Panel),
            STATIC_PICK_BUTTON => Some(DevToolsHitTarget::PickButton),
            STATIC_TOGGLE_EXPLODED_VIEW => Some(DevToolsHitTarget::ToggleExplodedViewButton),
            STATIC_TOGGLE_INSPECT_INTERCEPT => {
                Some(DevToolsHitTarget::ToggleInspectInterceptButton)
            }
            STATIC_DOCK_TOGGLE => Some(DevToolsHitTarget::DockToggleButton),
            STATIC_DOCK_MENU_BG => Some(DevToolsHitTarget::DockMenu),
            STATIC_DOCK_OPT_RIGHT => {
                Some(DevToolsHitTarget::DockMenuOption(DevToolsDockSide::Right))
            }
            STATIC_DOCK_OPT_BOTTOM => {
                Some(DevToolsHitTarget::DockMenuOption(DevToolsDockSide::Bottom))
            }
            STATIC_DOCK_OPT_LEFT => Some(DevToolsHitTarget::DockMenuOption(DevToolsDockSide::Left)),
            STATIC_DOCK_OPT_UNDOCKED => Some(DevToolsHitTarget::DockMenuOption(
                DevToolsDockSide::Undocked,
            )),
            STATIC_TARGET_WINDOW_BUTTON => Some(DevToolsHitTarget::TargetWindowButton),
            STATIC_TARGET_MENU_BG => Some(DevToolsHitTarget::TargetWindowMenu),
            STATIC_TOGGLE_BOX_MODEL => Some(DevToolsHitTarget::ToggleBoxModelButton),
            STATIC_TOGGLE_VIOLATIONS => Some(DevToolsHitTarget::ToggleViolationsButton),
            STATIC_CLOSE_BUTTON => Some(DevToolsHitTarget::CloseButton),
            STATIC_SEARCH_BOX => Some(DevToolsHitTarget::SearchBox),
            STATIC_SEARCH_PREV => Some(DevToolsHitTarget::SearchPrevButton),
            STATIC_SEARCH_NEXT => Some(DevToolsHitTarget::SearchNextButton),
            STATIC_SEARCH_CLEAR => Some(DevToolsHitTarget::SearchClearButton),
            STATIC_RESIZE_HANDLE => Some(DevToolsHitTarget::ResizeHandle),
            STATIC_SPLITTER_HANDLE => Some(DevToolsHitTarget::SplitterHandle),
            STATIC_TAB_STYLES_AND_LAYOUT => {
                Some(DevToolsHitTarget::Tab(DevToolsTab::StylesAndLayout))
            }
            STATIC_TAB_A11Y => Some(DevToolsHitTarget::Tab(DevToolsTab::A11y)),
            STATIC_TAB_EVENTS_AND_HEALTH => {
                Some(DevToolsHitTarget::Tab(DevToolsTab::EventsAndHealth))
            }
            STATIC_STYLE_FILTER_BOX => Some(DevToolsHitTarget::StyleFilterBox),
            STATIC_STYLE_FILTER_CLEAR => Some(DevToolsHitTarget::StyleFilterClearButton),
            STATIC_CONSOLE_RESTORE_LEVELS => Some(DevToolsHitTarget::ConsoleRestoreLevelsButton),
            STATIC_PERF_CLEAR => Some(DevToolsHitTarget::PerfClearButton),
            STATIC_PERF_RESET_ZOOM => Some(DevToolsHitTarget::PerfResetZoomButton),
            STATIC_FRAME_HISTORY_CLEAR => Some(DevToolsHitTarget::FrameHistoryClearButton),
            STATIC_FRAME_HDR_RESET => Some(DevToolsHitTarget::FrameTexHdrReset),
            STATIC_VRAM_CLOSE_PREVIEW => Some(DevToolsHitTarget::VramClosePreviewButton),
            STATIC_UNDO_OVERRIDES => Some(DevToolsHitTarget::UndoOverridesButton),
            STATIC_UNDO_CONSOLE => Some(DevToolsHitTarget::UndoConsoleButton),
            STATIC_UNDO_FRAME_HISTORY => Some(DevToolsHitTarget::UndoFrameHistoryButton),
            p if p >= STATIC_FRAME_HDR_TONEMAP_OP_BASE
                && p < STATIC_FRAME_HDR_TONEMAP_OP_BASE + 5 =>
            {
                let op = match p - STATIC_FRAME_HDR_TONEMAP_OP_BASE {
                    0 => unbound_gpu::HdrToneMapOp::Linear,
                    1 => unbound_gpu::HdrToneMapOp::AcesFilmic,
                    2 => unbound_gpu::HdrToneMapOp::AgX,
                    3 => unbound_gpu::HdrToneMapOp::KhronosPbrNeutral,
                    _ => unbound_gpu::HdrToneMapOp::ReinhardExtended,
                };
                Some(DevToolsHitTarget::FrameTexHdrToneMapOption(op))
            }
            STATIC_FORCE_STATE_TOGGLE => Some(DevToolsHitTarget::ForceStateToggleButton),
            STATIC_FORCE_HOVER => Some(DevToolsHitTarget::ForcedPseudoStateCheckbox(
                PseudoStateKind::Hover,
            )),
            STATIC_FORCE_ACTIVE => Some(DevToolsHitTarget::ForcedPseudoStateCheckbox(
                PseudoStateKind::Active,
            )),
            STATIC_FORCE_FOCUS => Some(DevToolsHitTarget::ForcedPseudoStateCheckbox(
                PseudoStateKind::Focus,
            )),
            STATIC_FORCE_DISABLED => Some(DevToolsHitTarget::ForcedPseudoStateCheckbox(
                PseudoStateKind::Disabled,
            )),
            STATIC_CLEAR_OVERRIDES => Some(DevToolsHitTarget::ClearOverridesButton),
            STATIC_TOGGLE_LAYOUT_BOUNDS => Some(DevToolsHitTarget::ToggleLayoutBoundsButton),
            STATIC_TOGGLE_HIT_REGIONS => Some(DevToolsHitTarget::ToggleHitRegionsButton),
            STATIC_EVENTS_PAUSE => Some(DevToolsHitTarget::EventsPauseButton),
            STATIC_EVENTS_CLEAR => Some(DevToolsHitTarget::EventsClearButton),
            STATIC_EVENT_FILTER_ALL => {
                Some(DevToolsHitTarget::EventFilterChip(DevToolsEventFilter::All))
            }
            STATIC_EVENT_FILTER_POINTER => Some(DevToolsHitTarget::EventFilterChip(
                DevToolsEventFilter::Pointer,
            )),
            STATIC_EVENT_FILTER_KEY => {
                Some(DevToolsHitTarget::EventFilterChip(DevToolsEventFilter::Key))
            }
            STATIC_EVENT_FILTER_FOCUS => Some(DevToolsHitTarget::EventFilterChip(
                DevToolsEventFilter::Focus,
            )),
            STATIC_EVENT_FILTER_SCROLL => Some(DevToolsHitTarget::EventFilterChip(
                DevToolsEventFilter::Scroll,
            )),
            STATIC_EVENT_FILTER_ACTION => Some(DevToolsHitTarget::EventFilterChip(
                DevToolsEventFilter::Action,
            )),
            STATIC_COPY_SOURCE => Some(DevToolsHitTarget::CopySourceButton),
            STATIC_COPY_SUMMARY => Some(DevToolsHitTarget::CopySummaryButton),
            STATIC_COPY_SCREENSHOT => Some(DevToolsHitTarget::CopyScreenshotButton),
            STATIC_CONTEXT_MENU => Some(DevToolsHitTarget::ContextMenu),
            STATIC_PANEL_ELEMENTS => Some(DevToolsHitTarget::PanelTab(DevToolsPanel::Elements)),
            STATIC_PANEL_CONSOLE => Some(DevToolsHitTarget::PanelTab(DevToolsPanel::Console)),
            STATIC_PANEL_PERFORMANCE => {
                Some(DevToolsHitTarget::PanelTab(DevToolsPanel::Performance))
            }
            STATIC_CONSOLE_CLEAR => Some(DevToolsHitTarget::ConsoleClearButton),
            STATIC_CONSOLE_FOLLOW_TAIL => Some(DevToolsHitTarget::ConsoleFollowTailButton),
            STATIC_CONSOLE_WRAP => Some(DevToolsHitTarget::ConsoleWrapButton),
            STATIC_CONSOLE_TIMESTAMPS => Some(DevToolsHitTarget::ConsoleTimestampsButton),
            STATIC_CONSOLE_SEARCH_BOX => Some(DevToolsHitTarget::ConsoleSearchBox),
            STATIC_CONSOLE_SEARCH_CLEAR => Some(DevToolsHitTarget::ConsoleSearchClearButton),
            STATIC_CONSOLE_COPY_ALL => Some(DevToolsHitTarget::ConsoleCopyAllButton),
            STATIC_CONSOLE_LEVEL_TRACE => {
                Some(DevToolsHitTarget::ConsoleLevelChip(ConsoleLevel::Trace))
            }
            STATIC_CONSOLE_LEVEL_DEBUG => {
                Some(DevToolsHitTarget::ConsoleLevelChip(ConsoleLevel::Debug))
            }
            STATIC_CONSOLE_LEVEL_INFO => {
                Some(DevToolsHitTarget::ConsoleLevelChip(ConsoleLevel::Info))
            }
            STATIC_CONSOLE_LEVEL_WARN => {
                Some(DevToolsHitTarget::ConsoleLevelChip(ConsoleLevel::Warn))
            }
            STATIC_CONSOLE_LEVEL_ERROR => {
                Some(DevToolsHitTarget::ConsoleLevelChip(ConsoleLevel::Error))
            }
            STATIC_CONSOLE_SOURCE_ALL => Some(DevToolsHitTarget::ConsoleSourceChip(
                ConsoleSourceFilter::All,
            )),
            STATIC_CONSOLE_SOURCE_STDOUT => Some(DevToolsHitTarget::ConsoleSourceChip(
                ConsoleSourceFilter::Stdout,
            )),
            STATIC_CONSOLE_SOURCE_STDERR => Some(DevToolsHitTarget::ConsoleSourceChip(
                ConsoleSourceFilter::Stderr,
            )),
            STATIC_CONSOLE_SOURCE_LOG => Some(DevToolsHitTarget::ConsoleSourceChip(
                ConsoleSourceFilter::Log,
            )),
            STATIC_CONSOLE_SOURCE_TRACING => Some(DevToolsHitTarget::ConsoleSourceChip(
                ConsoleSourceFilter::Tracing,
            )),
            STATIC_PERF_SUBVIEW_TIMELINE => Some(DevToolsHitTarget::PerfSubViewTab(
                PerformanceSubView::Timeline,
            )),
            STATIC_PERF_SUBVIEW_MEMORY_VRAM => Some(DevToolsHitTarget::PerfSubViewTab(
                PerformanceSubView::MemoryVram,
            )),
            STATIC_PERF_RECORD_TOGGLE => Some(DevToolsHitTarget::PerfRecordButton),
            STATIC_PERF_CAPTURE_FRAME => Some(DevToolsHitTarget::PerfCaptureFrameButton),
            STATIC_PERF_REFRESH_TLSF => Some(DevToolsHitTarget::PerfRefreshTlsfButton),
            STATIC_PANEL_FRAME => Some(DevToolsHitTarget::PanelTab(DevToolsPanel::Frame)),
            STATIC_PANEL_VRAM => Some(DevToolsHitTarget::PanelTab(DevToolsPanel::Vram)),
            STATIC_PERF_OPEN_VRAM_INSPECTOR => Some(DevToolsHitTarget::PerfOpenVramInspectorButton),
            STATIC_VRAM_VIEW_TREE => {
                Some(DevToolsHitTarget::VramViewModeButton(VramViewMode::Tree))
            }
            STATIC_VRAM_VIEW_LIST => {
                Some(DevToolsHitTarget::VramViewModeButton(VramViewMode::List))
            }
            STATIC_VRAM_SEARCH_BOX => Some(DevToolsHitTarget::VramSearchBox),
            STATIC_VRAM_SEARCH_CLEAR => Some(DevToolsHitTarget::VramSearchClearButton),
            STATIC_VRAM_CAT_DROPDOWN => Some(DevToolsHitTarget::VramCategoryDropdownButton),
            STATIC_VRAM_CAT_CLEAR => Some(DevToolsHitTarget::VramCategoryClearButton),
            STATIC_VRAM_CAT_OPT_ALL => Some(DevToolsHitTarget::VramCategoryOption(None)),
            STATIC_VRAM_SORT_DROPDOWN => Some(DevToolsHitTarget::VramSortDropdownButton),
            STATIC_VRAM_REFRESH => Some(DevToolsHitTarget::VramRefreshButton),
            STATIC_VRAM_FREEZE => Some(DevToolsHitTarget::VramFreezeButton),
            STATIC_VRAM_COPY_MD => Some(DevToolsHitTarget::VramCopySummaryButton(
                VramExportFormat::Markdown,
            )),
            STATIC_VRAM_COPY_JSON => Some(DevToolsHitTarget::VramCopySummaryButton(
                VramExportFormat::Json,
            )),
            STATIC_VRAM_PREVIEW_CANVAS => Some(DevToolsHitTarget::VramPreviewCanvas),
            STATIC_VRAM_ZOOM_FIT => Some(DevToolsHitTarget::VramPreviewFitButton),
            STATIC_VRAM_ZOOM_1_1 => Some(DevToolsHitTarget::VramPreviewOneToOneButton),
            STATIC_VRAM_CH_DROPDOWN => Some(DevToolsHitTarget::VramChannelDropdownButton),
            STATIC_VRAM_CHECKERBOARD => Some(DevToolsHitTarget::VramCheckerboardToggle),
            STATIC_VRAM_OVERLAY_BOUNDS => Some(DevToolsHitTarget::VramOverlayBoundsToggle),
            STATIC_VRAM_EXPORT_PNG => Some(DevToolsHitTarget::VramExportPngButton),
            STATIC_VRAM_PROPS_COPY => Some(DevToolsHitTarget::VramPropsCopySummaryButton),
            STATIC_VRAM_PROPS_AREA => Some(DevToolsHitTarget::VramPropertiesArea),
            STATIC_VRAM_PREVIEW_RESOLVE => Some(DevToolsHitTarget::VramPreviewResolveButton),
            STATIC_VRAM_DELTA_INFO => Some(DevToolsHitTarget::VramDeltaInfoIcon),
            p if p >= STATIC_VRAM_STACKED_SEG_BASE && p < STATIC_VRAM_STACKED_SEG_BASE + 12 => {
                let idx = (p - STATIC_VRAM_STACKED_SEG_BASE) as usize;
                Some(DevToolsHitTarget::VramStackedBarSegment(
                    VramCategory::ALL[idx],
                ))
            }
            p if p >= STATIC_VRAM_CAT_OPT_BASE && p < STATIC_VRAM_CAT_OPT_BASE + 12 => {
                let idx = (p - STATIC_VRAM_CAT_OPT_BASE) as usize;
                Some(DevToolsHitTarget::VramCategoryOption(Some(
                    VramCategory::ALL[idx],
                )))
            }
            p if p >= STATIC_VRAM_SORT_COL_BASE && p < STATIC_VRAM_SORT_COL_BASE + 4 => {
                let idx = (p - STATIC_VRAM_SORT_COL_BASE) as usize;
                match VramSortBy::from_index(idx) {
                    Some(v) => Some(DevToolsHitTarget::VramSortColumnHeader(v)),
                    None => None,
                }
            }
            p if p >= STATIC_VRAM_CH_BASE && p < STATIC_VRAM_CH_BASE + 7 => {
                let idx = (p - STATIC_VRAM_CH_BASE) as usize;
                match VramChannelFilter::from_index(idx) {
                    Some(v) => Some(DevToolsHitTarget::VramChannelButton(v)),
                    None => None,
                }
            }
            STATIC_FRAME_CAPTURE_INSPECT => Some(DevToolsHitTarget::FrameCaptureInspectButton),
            STATIC_FRAME_CAPTURE_TIMING => Some(DevToolsHitTarget::FrameCaptureTimingButton),
            STATIC_FRAME_HISTORY_DROPDOWN => Some(DevToolsHitTarget::FrameHistoryDropdownButton),
            STATIC_FRAME_PICK_PIXEL => Some(DevToolsHitTarget::FramePickPixelButton),
            STATIC_FRAME_STEP_PREV => Some(DevToolsHitTarget::FrameStepPrevButton),
            STATIC_FRAME_STEP_NEXT => Some(DevToolsHitTarget::FrameStepNextButton),
            STATIC_FRAME_SEARCH_BOX => Some(DevToolsHitTarget::FrameSearchBox),
            STATIC_FRAME_SEARCH_CLEAR => Some(DevToolsHitTarget::FrameSearchClearButton),
            STATIC_FRAME_LEFT_SPLITTER => Some(DevToolsHitTarget::FrameLeftSplitter),
            STATIC_FRAME_RIGHT_SPLITTER => Some(DevToolsHitTarget::FrameRightSplitter),
            STATIC_FRAME_TAB_PIPELINE => Some(DevToolsHitTarget::FrameInspectorTabButton(
                FrameInspectorTab::Pipeline,
            )),
            STATIC_FRAME_TAB_RESOURCES => Some(DevToolsHitTarget::FrameInspectorTabButton(
                FrameInspectorTab::Resources,
            )),
            STATIC_FRAME_TAB_PIXEL => Some(DevToolsHitTarget::FrameInspectorTabButton(
                FrameInspectorTab::Pixel,
            )),
            STATIC_FRAME_NARROW_EVENTS => Some(DevToolsHitTarget::FrameNarrowTabButton(
                FrameNarrowDrawerTab::Events,
            )),
            STATIC_FRAME_NARROW_PIPELINE => Some(DevToolsHitTarget::FrameNarrowTabButton(
                FrameNarrowDrawerTab::Pipeline,
            )),
            STATIC_FRAME_NARROW_RESOURCES => Some(DevToolsHitTarget::FrameNarrowTabButton(
                FrameNarrowDrawerTab::Resources,
            )),
            STATIC_FRAME_NARROW_PIXEL => Some(DevToolsHitTarget::FrameNarrowTabButton(
                FrameNarrowDrawerTab::Pixel,
            )),
            STATIC_FRAME_TEX_CANVAS => Some(DevToolsHitTarget::FrameTexCanvas),
            STATIC_FRAME_TEX_FIT => Some(DevToolsHitTarget::FrameTexFitButton),
            STATIC_FRAME_TEX_ONE_TO_ONE => Some(DevToolsHitTarget::FrameTexOneToOneButton),
            STATIC_FRAME_CH_DROPDOWN => Some(DevToolsHitTarget::FrameTexChannelDropdownButton),
            STATIC_FRAME_CHECKERBOARD => Some(DevToolsHitTarget::FrameTexCheckerboardToggle),
            STATIC_FRAME_EXPORT_PNG => Some(DevToolsHitTarget::FrameTexExportPngButton),
            STATIC_FRAME_DEPTH_REMAP => Some(DevToolsHitTarget::FrameTexDepthRemapToggle),
            STATIC_FRAME_HDR_TONEMAP => Some(DevToolsHitTarget::FrameTexHdrToneMapButton),
            STATIC_FRAME_COMPARE_TOGGLE => Some(DevToolsHitTarget::FrameTexCompareToggle),
            STATIC_FRAME_COMPARE_HANDLE => Some(DevToolsHitTarget::FrameTexCompareHandle),
            STATIC_FRAME_DIAG_MODE => Some(DevToolsHitTarget::FrameTexDiagnosticModeButton),
            STATIC_FRAME_DIAG_SURFACE => Some(DevToolsHitTarget::FrameTexDiagnosticSurfaceButton),
            STATIC_FRAME_CROSSHAIR_TOGGLE => Some(DevToolsHitTarget::FrameTexCrosshairToggle),
            STATIC_FRAME_REPLAY_STAGE => Some(DevToolsHitTarget::FrameReplayStageToggle),
            STATIC_FRAME_PIPELINE_INDIRECT => Some(DevToolsHitTarget::FramePipelineIndirectToggle),
            STATIC_FRAME_UNPIN_RT => Some(DevToolsHitTarget::FrameUnpinRtButton),
            STATIC_FRAME_TEX_MORE_MENU => Some(DevToolsHitTarget::FrameTexMoreMenuButton),
            STATIC_FRAME_COMPARE_SLOT_B_BTN => Some(DevToolsHitTarget::FrameTexCompareSlotBButton),
            STATIC_FRAME_DEPTH_MIN_DEC => Some(DevToolsHitTarget::FrameTexDepthMinDec),
            STATIC_FRAME_DEPTH_MIN_INC => Some(DevToolsHitTarget::FrameTexDepthMinInc),
            STATIC_FRAME_DEPTH_MAX_DEC => Some(DevToolsHitTarget::FrameTexDepthMaxDec),
            STATIC_FRAME_DEPTH_MAX_INC => Some(DevToolsHitTarget::FrameTexDepthMaxInc),
            STATIC_FRAME_DEPTH_RESET => Some(DevToolsHitTarget::FrameTexDepthReset),
            STATIC_FRAME_HDR_EV_DEC => Some(DevToolsHitTarget::FrameTexHdrEvDec),
            STATIC_FRAME_HDR_EV_INC => Some(DevToolsHitTarget::FrameTexHdrEvInc),
            STATIC_FRAME_HDR_GAMMA_DEC => Some(DevToolsHitTarget::FrameTexHdrGammaDec),
            STATIC_FRAME_HDR_GAMMA_INC => Some(DevToolsHitTarget::FrameTexHdrGammaInc),
            STATIC_CONTEXT_SUBMENU => Some(DevToolsHitTarget::ContextSubmenu),
            STATIC_PANEL_TABS_STRIP => Some(DevToolsHitTarget::PanelTabsStrip),
            STATIC_PANEL_ADD_BUTTON => Some(DevToolsHitTarget::PanelAddButton),
            STATIC_PANEL_ADD_MENU => Some(DevToolsHitTarget::PanelAddMenu),
            p if p >= STATIC_PANEL_CLOSE_BASE && p < STATIC_PANEL_CLOSE_BASE + 5 => {
                match DevToolsPanel::from_index((p - STATIC_PANEL_CLOSE_BASE) as usize) {
                    Some(panel) => Some(DevToolsHitTarget::PanelTabClose(panel)),
                    None => None,
                }
            }
            p if p >= STATIC_PANEL_ADD_ITEM_BASE && p < STATIC_PANEL_ADD_ITEM_BASE + 5 => {
                match DevToolsPanel::from_index((p - STATIC_PANEL_ADD_ITEM_BASE) as usize) {
                    Some(panel) => Some(DevToolsHitTarget::PanelAddMenuItem(panel)),
                    None => None,
                }
            }
            p if p >= STATIC_FRAME_CH_BASE && p < STATIC_FRAME_CH_BASE + 7 => {
                let idx = (p - STATIC_FRAME_CH_BASE) as usize;
                match VramChannelFilter::from_index(idx) {
                    Some(v) => Some(DevToolsHitTarget::FrameTexChannelButton(v)),
                    None => None,
                }
            }
            _ => None,
        },
        KIND_TREE_ROW => Some(DevToolsHitTarget::TreeRow(payload as usize)),
        KIND_TREE_TOGGLE => Some(DevToolsHitTarget::TreeToggle(payload as usize)),
        KIND_VIOLATION_ROW => Some(DevToolsHitTarget::ViolationRow(payload as usize)),
        KIND_BREADCRUMB_NODE => Some(DevToolsHitTarget::BreadcrumbNode(payload as usize)),
        KIND_SELECTABLE_SPAN => Some(DevToolsHitTarget::SelectableSpan(payload as u32)),
        KIND_CONTEXT_MENU_ITEM => Some(DevToolsHitTarget::ContextMenuItem(payload as usize)),
        KIND_TARGET_WINDOW_ITEM => Some(DevToolsHitTarget::TargetWindowItem(payload as usize)),
        KIND_EVENT_ROW => Some(DevToolsHitTarget::EventRow(payload as usize)),
        KIND_EVENT_JUMP_TARGET => Some(DevToolsHitTarget::EventJumpTargetButton(payload as usize)),
        KIND_CAPTURE_PASS => Some(DevToolsHitTarget::CapturePassRow(payload as usize)),
        KIND_CAPTURE_PRIMITIVE => Some(DevToolsHitTarget::CapturePrimitiveRow(payload as u32)),
        KIND_CAPTURE_PRIMITIVE_JUMP => Some(DevToolsHitTarget::CapturePrimitiveJumpButton(
            payload as u32,
        )),
        KIND_CONSOLE_ROW => Some(DevToolsHitTarget::ConsoleRow(payload as usize)),
        KIND_VRAM_ROW => Some(DevToolsHitTarget::VramRow(payload as usize)),
        KIND_VRAM_ROW_TOGGLE => Some(DevToolsHitTarget::VramRowToggle(payload as usize)),
        KIND_VRAM_SUBITEM_OVERLAY => Some(DevToolsHitTarget::VramSubItemOverlay(payload as u32)),
        KIND_FRAME_EVENT_ROW => Some(DevToolsHitTarget::FrameEventRow(payload as u32)),
        KIND_FRAME_EVENT_TOGGLE => Some(DevToolsHitTarget::FrameEventToggle(payload as u32)),
        KIND_FRAME_HISTORY_OPTION => Some(DevToolsHitTarget::FrameHistoryOption(payload as usize)),
        KIND_FRAME_RT_SNAPSHOT => Some(DevToolsHitTarget::FrameRtSnapshotRow(payload as usize)),
        KIND_FRAME_JUMP_ELEMENT => {
            Some(DevToolsHitTarget::FrameJumpElementButton(payload as usize))
        }
        KIND_FRAME_JUMP_VRAM => Some(DevToolsHitTarget::FrameJumpVramButton(payload as usize)),
        KIND_FRAME_COMPARE_B_OPTION => Some(DevToolsHitTarget::FrameTexCompareSlotBOption(
            payload as usize,
        )),
        KIND_CONTEXT_SUBMENU_ITEM => Some(DevToolsHitTarget::ContextSubmenuItem {
            parent_index: ((payload >> 12) & 0x0FFF) as usize,
            child_index: (payload & 0x0FFF) as usize,
        }),
        KIND_FRAME_HISTORY_DELETE => Some(DevToolsHitTarget::FrameHistoryDeleteOption(
            payload as usize,
        )),
        _ => None,
    }
}

/// 爆炸视图五段式绘制深度分区（与 `unbound-abi::LayerTier` 一一对应）。
#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum ExplodedZBand {
    /// 常规流层（`0..=999`）。
    #[default]
    Flow,
    /// 窗口内容覆盖层（`1_000..=9_999`）。
    WindowOverlay,
    /// 锚定浮层 / 菜单 / 弹板层（`10_000..=49_999`）。
    Popup,
    /// 模态对话框与抽屉层（`50_000..=59_999`）。
    Modal,
    /// 全局顶层提示与拖拽反馈层（`60_000..=64_999`）。
    TopMost,
}

impl ExplodedZBand {
    /// 从权威 [`unbound_widgets::LayerTier`] 映射到开发者工具分层分区。
    #[inline]
    #[must_use]
    pub const fn from_layer_tier(tier: unbound_widgets::LayerTier) -> Self {
        match tier {
            unbound_widgets::LayerTier::Flow => Self::Flow,
            unbound_widgets::LayerTier::PageChrome | unbound_widgets::LayerTier::ImmersiveStage => {
                Self::WindowOverlay
            }
            unbound_widgets::LayerTier::GlobalIsland
            | unbound_widgets::LayerTier::TransientPopup => Self::Popup,
            unbound_widgets::LayerTier::GlobalNotice | unbound_widgets::LayerTier::TopMost => {
                Self::TopMost
            }
            unbound_widgets::LayerTier::ModalStack => Self::Modal,
        }
    }

    /// 转换为权威 [`unbound_widgets::LayerTier`]。
    #[inline]
    #[must_use]
    pub const fn to_layer_tier(self) -> unbound_widgets::LayerTier {
        match self {
            Self::Flow => unbound_widgets::LayerTier::Flow,
            Self::WindowOverlay => unbound_widgets::LayerTier::PageChrome,
            Self::Popup => unbound_widgets::LayerTier::TransientPopup,
            Self::Modal => unbound_widgets::LayerTier::ModalStack,
            Self::TopMost => unbound_widgets::LayerTier::TopMost,
        }
    }

    /// 按 [`unbound_widgets::LayerTier`] 单一真值源将原始 `u16` 绘制深度归类为对应分区。
    #[inline]
    #[must_use]
    pub const fn from_z(z: u16) -> Self {
        Self::from_layer_tier(unbound_widgets::LayerTier::classify(z))
    }

    /// 返回用于 2D 投影标签展示的分区短名（英文）。
    #[inline]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Flow => "Flow",
            Self::WindowOverlay => "WindowOverlay",
            Self::Popup => "Popup",
            Self::Modal => "Modal",
            Self::TopMost => "TopMost",
        }
    }
}

impl From<unbound_widgets::LayerTier> for ExplodedZBand {
    #[inline]
    fn from(tier: unbound_widgets::LayerTier) -> Self {
        Self::from_layer_tier(tier)
    }
}

impl From<ExplodedZBand> for unbound_widgets::LayerTier {
    #[inline]
    fn from(band: ExplodedZBand) -> Self {
        band.to_layer_tier()
    }
}

/// Elements 树中的单个节点只读摘要项（扁平先序排列）。
#[derive(Clone, Debug, PartialEq)]
pub struct DevToolsNodeItem {
    /// 节点唯一稳定键。
    pub key: u64,
    /// 父节点键；根节点为 `None`。
    pub parent_key: Option<u64>,
    /// 树中嵌套深度（根节点为 `0`）。
    pub depth: u16,
    /// 是否存在子节点（决定是否渲染展开/折叠箭头）。
    pub has_children: bool,
    /// 节点类型标签或控件角色名（英文，例如 `"Button"` / `"Box"`）。
    pub tag: String,
    /// 可读标识文本（优先 A11y label，其次文本内容截断，否则为空串）。
    pub label: String,
    /// 节点稳定语义标识符（来自 `NodeDebugMeta::semantic_id`）。
    pub semantic_id: Option<String>,
    /// 解析后的本地化展示名称（优先 `i18n_key` → `display_name` → A11y `label` → 文本内容）。
    pub display_name: Option<String>,
    /// 从根到当前节点的祖先语义路径（如 `"WindowRoot > FileBrowser > ContentGrid"`）。
    pub tree_path: String,
    /// 节点在已滚动屏幕坐标系中的最终包围盒（左侧停靠时已加宿主偏移）。
    pub world_rect: Rect,
    /// 节点沿非 Portal 滚动/裁剪祖先链求交得到的可见裁剪框；`None` 表示无祖先裁剪约束，空矩形表示已完全滚出视口。
    pub clip_rect: Option<Rect>,
    /// 该节点发射的 GPU 图元数量。
    pub primitive_count: u32,
    /// 是否存在几何体检违规。
    pub has_violation: bool,
    /// 节点是否处于隐藏或零尺寸不可见状态。
    pub is_hidden: bool,
    /// 节点是否位于 Portal 浮层子树内。
    pub is_portal: bool,
    /// 节点在 3D 爆炸视图中的压实逻辑层号（常规 2D 模式默认为 `0`）。
    pub exploded_layer: u16,
    /// 节点所属的五段式绘制深度分区。
    pub z_band: ExplodedZBand,
}

/// 选中节点的四层盒模型度量（顺序统一为 `[top, right, bottom, left]`）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct BoxModelMetrics {
    /// 外边距 `[top, right, bottom, left]`。
    pub margin: [f32; 4],
    /// 边框厚度 `[top, right, bottom, left]`。
    pub border: [f32; 4],
    /// 内边距 `[top, right, bottom, left]`。
    pub padding: [f32; 4],
    /// 内容区逻辑尺寸。
    pub content_size: Vec2,
    /// 外边距盒（最外层）世界矩形。
    pub margin_rect: Rect,
    /// 边框盒（布局世界矩形）世界矩形。
    pub border_rect: Rect,
    /// 内边距盒世界矩形。
    pub padding_rect: Rect,
    /// 内容盒（最内层）世界矩形。
    pub content_rect: Rect,
}

impl BoxModelMetrics {
    /// 根据边框盒世界矩形与三组边厚 `[top, right, bottom, left]` 反算四层盒模型几何。
    ///
    /// 内缩计算对宽高执行非负钳制，确保零尺寸或边框/内边距超出容器尺寸时不会出现负宽高。
    #[must_use]
    pub fn from_border_rect(
        border_rect: Rect,
        margin: [f32; 4],
        border: [f32; 4],
        padding: [f32; 4],
    ) -> Self {
        let margin_rect = Rect::new(
            border_rect.origin.x - margin[3],
            border_rect.origin.y - margin[0],
            (border_rect.size.x + margin[1] + margin[3]).max(0.0),
            (border_rect.size.y + margin[0] + margin[2]).max(0.0),
        );
        let padding_rect = inset_rect_clamped(border_rect, border);
        let content_rect = inset_rect_clamped(padding_rect, padding);
        Self {
            margin,
            border,
            padding,
            content_size: content_rect.size,
            margin_rect,
            border_rect,
            padding_rect,
            content_rect,
        }
    }
}

/// 将矩形按 `[top, right, bottom, left]` 内缩并保持非负尺寸。
fn inset_rect_clamped(rect: Rect, inset: [f32; 4]) -> Rect {
    let top = inset[0].max(0.0);
    let right = inset[1].max(0.0);
    let bottom = inset[2].max(0.0);
    let left = inset[3].max(0.0);
    let width = (rect.size.x - left - right).max(0.0);
    let height = (rect.size.y - top - bottom).max(0.0);
    let x = rect.origin.x + left.min(rect.size.x.max(0.0));
    let y = rect.origin.y + top.min(rect.size.y.max(0.0));
    Rect::new(x, y, width, height)
}

/// 样式面板中的单条属性键值对。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleProperty {
    /// 属性名（英文，例如 `"fill"` / `"padding"`）。
    pub name: String,
    /// 属性展示值（英文，例如 `"Token::SURFACE (#1F1F1FFF)"`）。
    pub value: String,
    /// 可选色块预览（8 位 sRGB RGBA）。
    pub swatch_rgba: Option<[u8; 4]>,
}

/// 样式面板中的属性分组。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StylePropertyGroup {
    /// 分组标题（英文，例如 `"Layout"` / `"Box Model"` / `"Appearance"` / `"Computed"` / `"Flags"`）。
    pub title: String,
    /// 分组下的属性列表。
    pub properties: Vec<StyleProperty>,
}

/// 无障碍语义节点只读投影（直接映射 `unbound-a11y::Semantics`）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct A11yNodeInfo {
    /// 无障碍角色名（例如 `"Button"`）。
    pub role: String,
    /// 无障碍标签。
    pub label: String,
    /// 当前值文本。
    pub value: String,
    /// 辅助描述文本。
    pub description: String,
    /// 语义包围盒。
    pub bounds: Rect,
    /// 当前状态列表（例如 `["focused", "checked"]`）。
    pub states: Vec<String>,
    /// 支持的交互动作列表（例如 `["click", "focus"]`）。
    pub actions: Vec<String>,
    /// 语义路径（例如 `"Window > Main > Button"`）。
    pub semantic_path: String,
}

/// 可交互或可聚焦节点缺失无障碍语义节点的诊断原因。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum A11yGapKind {
    /// 节点声明了 `NodeFlags::INTERACTIVE` 但未在 `Semantics` 中注册语义节点。
    Interactive,
    /// 节点声明了 `NodeFlags::FOCUSABLE` 但未在 `Semantics` 中注册语义节点。
    Focusable,
    /// 节点同时声明了 `NodeFlags::INTERACTIVE` 与 `NodeFlags::FOCUSABLE` 但缺失语义节点。
    InteractiveAndFocusable,
}

/// 当前选中节点的完整只读检视详情。
#[derive(Clone, Debug, PartialEq)]
pub struct DevToolsSelectedDetail {
    /// 选中节点唯一键。
    pub key: u64,
    /// 节点类型标签。
    pub tag: String,
    /// 节点可读标识。
    pub label: String,
    /// 节点稳定语义标识符（来自 `NodeDebugMeta::semantic_id`）。
    pub semantic_id: Option<String>,
    /// 节点关联的 i18n 词条键（来自 `NodeDebugMeta::i18n_key`）。
    pub i18n_key: Option<String>,
    /// 解析后的本地化展示名称。
    pub display_name: Option<String>,
    /// 从根到当前节点的祖先语义路径。
    pub tree_path: String,
    /// 声明源码位置（例如 `"crates/app/src/main.rs:42:9"`）。
    pub source_loc: String,
    /// 四层盒模型度量（已滚动屏幕坐标，左侧停靠时已加宿主偏移）。
    pub box_model: BoxModelMetrics,
    /// 选中节点沿非 Portal 滚动/裁剪祖先链求交得到的可见裁剪框；`None` 表示无祖先裁剪约束，空矩形表示已完全滚出视口。
    pub clip_rect: Option<Rect>,
    /// 布局与绘制样式属性分组。
    pub style_groups: Vec<StylePropertyGroup>,
    /// 无障碍语义投影（若节点存在语义信息）。
    pub a11y: Option<A11yNodeInfo>,
    /// 若节点可交互/可聚焦却缺失语义节点，记录缺口原因供 A11y 页签标红告警。
    pub missing_a11y_reason: Option<A11yGapKind>,
    /// 该节点发射的 GPU 图元数量。
    pub primitive_count: u32,
    /// 节点在 3D 爆炸视图中的压实逻辑层号（常规 2D 模式默认为 `0`）。
    pub exploded_layer: u16,
    /// 节点所属的五段式绘制深度分区。
    pub z_band: ExplodedZBand,
}

/// 单条输入事件冒泡轨迹记录。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventTraceEntry {
    /// 事件类型名称（英文，例如 `"PointerDown"`）。
    pub event_kind: String,
    /// 最初命中的目标节点键。
    pub target_key: u64,
    /// 从目标向根冒泡经过的节点键序列。
    pub path: Vec<u64>,
    /// 若冒泡被消费并停止，记录停止处的节点键。
    pub stopped_at: Option<u64>,
}

/// 单条布局/几何体检违规记录。
#[derive(Clone, Debug, PartialEq)]
pub struct ViolationEntry {
    /// 违规节点键。
    pub node_key: u64,
    /// 违规规则标识符（英文，例如 `"clip_overflow"`）。
    pub rule: String,
    /// 违规诊断信息（英文）。
    pub message: String,
    /// 违规节点世界矩形。
    pub rect: Rect,
}

/// 当前帧只读性能摘要。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct PerfSummary {
    /// 当前估算帧率（FPS）。
    pub fps: f32,
    /// 最近一帧总耗时（毫秒）。
    pub frame_ms: f32,
    /// 最近一帧布局求解耗时（微秒）。
    pub layout_us: u64,
    /// 当前 UI 树节点总数。
    pub node_count: usize,
    /// 当前场景图元总数。
    pub primitive_count: usize,
}

/// DevTools 单帧只读数据快照（由宿主从 `UiWorld` / `Semantics` / `SceneCollector` / `Theme` 融合采集）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevToolsSnapshot {
    /// 当前窗口逻辑视口尺寸。
    pub viewport: Vec2,
    /// 扁平先序节点树列表。
    pub nodes: Vec<DevToolsNodeItem>,
    /// 当前选中节点的完整详情（若已选中）。
    pub selected: Option<DevToolsSelectedDetail>,
    /// 当前在画布或树中悬停高亮的节点键。
    pub hovered_node_key: Option<u64>,
    /// 近期输入事件冒泡轨迹。
    pub event_trace: Vec<EventTraceEntry>,
    /// 当前帧几何体检违规列表。
    pub violations: Vec<ViolationEntry>,
    /// 当前帧命中热区矩形列表（供 Rendering `Hit Regions` 诊断叠层绘制）。
    pub hit_region_rects: Vec<Rect>,
    /// 当前帧性能摘要。
    pub perf: PerfSummary,
    /// UI 树节点总数。
    pub total_nodes: usize,
    /// 当前帧 GPU 图元总数。
    pub total_primitives: usize,
    /// 当前三档按需性能采集模式（`Off` / `Live` / `Recording`）。
    pub telemetry_mode: TelemetryMode,
    /// 当前是否处于性能录制状态。
    pub is_recording: bool,
    /// 最近一次采样的跨平台进程 RAM 与框架子系统账本。
    pub ram_ledger: Option<RamLedger>,
    /// 最近一次采样的 GPU VRAM 分类账与驱动预算快照。
    pub vram_ledger: Option<VramLedgerSnapshot>,
    /// 最近一次按需导出的 TLSF 持久显存池块级拓扑快照。
    pub tlsf_topology: Option<TlsfTopologySnapshot>,
    /// 最近一次按需采集的单帧渲染解剖快照。
    pub frame_capture: Option<FrameCaptureSnapshot>,
    /// 最近一次已完成的性能录制摘要报告。
    pub last_recording: Option<PerformanceRecordingSummary>,
    /// 当前 Console 面板日志条目列表（仅 `active_panel == DevToolsPanel::Console` 时填充）。
    pub console_entries: Vec<Arc<DevToolsConsoleEntry>>,
    /// 轻量 O(1) 控制台统计摘要（全面板常驻填充，用于 Console Tab 未读错误/警告徽标）。
    pub console_stats: DevToolsConsoleStats,
    /// 最近一次采样的 L1 显存资源只读盘点快照。
    pub vram_inventory: Option<GpuVramInventorySnapshot>,
    /// 按需采集的 L2 图集装箱子项明细映射（`resource_id -> Arc<[VramSubItem]>`）。
    pub vram_sub_items: FxHashMap<u64, Arc<[VramSubItem]>>,
    /// 当前 `Frame` 面板激活的历史抓帧 ID。
    pub active_capture_id: Option<u64>,
    /// 当前 `Frame` 面板激活的真实 GPU 单帧捕获快照。
    pub active_frame_capture: Option<unbound_gpu::RenderFrameCapture>,
    /// 宿主 `RenderCaptureStore` 中全部存活抓帧的轻量摘要列表（供历史下拉选择器使用）。
    pub frame_history: Vec<FrameHistorySummary>,
    /// 当前选定像素的确定性 Pixel History 条目列表。
    pub active_pixel_history: Vec<unbound_gpu::PixelHistoryEntry>,
    /// `Frame` 面板双预览槽位对应的外部 Bindless 纹理槽位（`[0]` 主槽，`[1]` 对比副槽）。
    pub frame_preview_slots: [Option<u32>; 2],
}

/// DevTools 交互动作枚举（由面板点击、快捷键或拖拽事件翻译而来）。
#[derive(Clone, Debug, PartialEq)]
pub enum DevToolsAction {
    /// 切换 Pick Element 拾取模式。
    TogglePick,
    /// 切换 3D 爆炸视图开关态（供顶栏按钮与右键菜单状态联动）。
    ToggleExplodedView,
    /// 切换审查拦截锁模式（开启时视口内鼠标事件与调试右键由 DevTools 独立吸收，零穿透至宿主）。
    ToggleInspectInterceptMode,
    /// 切换停靠方向（`Right` <-> `Bottom`）。
    ToggleDock,
    /// 显式设置四态停靠方向（`Right` / `Bottom` / `Left` / `Undocked`）。
    SetDockSide(DevToolsDockSide),
    /// 展开或收起工具栏停靠模式下拉菜单。
    ToggleDockMenu,
    /// 展开或收起多窗口目标选择器下拉菜单。
    ToggleTargetMenu,
    /// 选择要检查的多窗口目标窗口 ID。
    SelectTargetWindow(u64),
    /// 切换画布四层盒模型高亮覆盖层。
    ToggleBoxModel,
    /// 切换画布几何违规红框覆盖层。
    ToggleViolations,
    /// 切换画布全树布局边界线框叠层。
    ToggleLayoutBounds,
    /// 切换画布命中热区线框叠层。
    ToggleHitRegions,
    /// 关闭 DevTools 面板并退出瞬态交互。
    Close,
    /// 选中指定节点并退出 Pick 模式。
    SelectNode(u64),
    /// 更新树行悬停节点键（用于反向高亮画布元素）。
    HoverNode(Option<u64>),
    /// 展开或折叠指定树节点。
    ToggleExpand(u64),
    /// 切换详情区活动标签页。
    SelectTab(DevToolsTab),
    /// 设置搜索输入框聚焦状态。
    FocusSearch(bool),
    /// 更新节点树搜索过滤词。
    SetSearchQuery(String),
    /// 跳转至下一个搜索匹配项。
    SearchNext,
    /// 跳转至上一个搜索匹配项。
    SearchPrev,
    /// 清空搜索过滤词并重置匹配游标。
    ClearSearch,
    /// 切换指定节点的实时隐藏覆写（对应 `H` 键）。
    ToggleHideNode(u64),
    /// 展开或收起 Styles 页签的 `:hov` 强制伪状态栏。
    ToggleForceStateBar,
    /// 切换指定节点的某个强制伪状态覆写。
    ToggleForcedPseudoState(u64, PseudoStateKind),
    /// 一键清除全部实时隐藏与伪状态覆写。
    ClearAllOverrides,
    /// 设置 Styles 页签样式过滤输入框聚焦状态。
    FocusStyleFilter(bool),
    /// 更新 Styles 页签样式属性过滤词。
    SetStyleFilter(String),
    /// 一键清空 Styles 页签样式属性过滤词（BG-06）。
    ClearStyleFilter,
    /// 撤销最近一次「清除全部覆写」（BG-07）。
    UndoClearOverrides,
    /// 清空 Performance 当前录制数据与统计环形历史（BG-04）。
    PerfClearData,
    /// 重置 Performance 时间轴缩放与滚动位置（BG-04）。
    PerfResetZoom,
    /// 恢复 Console 全部日志级别过滤（BG-05）。
    ConsoleRestoreAllLevels,
    /// 撤销最近一次「清空控制台」（BG-05）。
    UndoClearConsole,
    /// 删除 Frame 面板历史列表中的指定抓帧记录（BG-03）。
    FrameDeleteCapture(u64),
    /// 清空 Frame 面板全部帧捕获历史（BG-03）。
    FrameClearHistory,
    /// 撤销最近一次「清空帧捕获历史」（BG-03）。
    UndoFrameClearHistory,
    /// 重置 Frame HDR 曝光 EV 与 Gamma 至默认值（BG-08）。
    FrameTexHdrReset,
    /// 显式设置 Frame HDR 色调映射算子（BG-08，替代循环点击）。
    FrameTexSetHdrToneMap(unbound_gpu::HdrToneMapOp),
    /// 清除 VRAM 当前选中资源并关闭纹理预览（BG-09）。
    VramClearSelection,
    /// 暂停或恢复 Events 页签的事件录制。
    ToggleEventsPaused,
    /// 清空事件轨迹（宿主响应后清空采集缓冲）。
    ClearEvents,
    /// 切换 Events 页签的事件分类过滤器。
    SetEventFilter(DevToolsEventFilter),
    /// 展开或收起指定事件卡片详情。
    ToggleEventExpanded(usize),
    /// 从事件详情跳转并选中目标节点。
    JumpToEventTarget(u64),
    /// 请求复制当前选中节点的源码位置。
    CopySourceLoc,
    /// 请求复制当前选中节点的紧凑诊断摘要。
    CopySummary,
    /// 请求将当前选中节点的区域渲染结果复制到剪贴板（由宿主发起两帧隔离异步捕获）。
    CopySelectedScreenshot,
    /// 从违规条目跳转并选中目标节点。
    JumpToViolation(u64),
    /// 按逻辑像素增量调整抽屉宽度（Right/Left）或高度（Bottom）。
    ResizeDelta(f32),
    /// 切换顶层面板（`Elements` / `Console` / `Performance` / `Frame` / `VRAM`）。
    SelectPanel(DevToolsPanel),
    /// 关闭顶部标签栏中的单个面板（至少保留 1 个可见面板；关闭激活项时自动切换至相邻存活项）。
    ClosePanel(DevToolsPanel),
    /// 展开或收起顶栏末位 `+` 面板勾选菜单。
    TogglePanelAddMenu,
    /// 显式关闭顶栏末位 `+` 面板勾选菜单。
    ClosePanelAddMenu,
    /// 在 `+` 面板勾选菜单中切换某面板的可见性（未打开则打开并激活；已打开且总数 > 1 则关闭）。
    TogglePanelVisible(DevToolsPanel),
    /// 切换 Performance 二级子视图（`Timeline` / `MemoryVram` / `FrameCapture`）。
    SelectPerfSubView(PerformanceSubView),
    /// 启动或停止 Performance 录制会话。
    TogglePerfRecording,
    /// 触发一次按需单帧渲染解剖捕获。
    TriggerFrameCapture,
    /// 触发一次按需 TLSF 显存拓扑导出刷新。
    RefreshTlsfTopology,
    /// 在 Frame Capture 子视图中选中或取消选中指定 Pass（按 `passes` 下标）。
    SelectCapturedPass(usize),
    /// 在 Frame Capture 子视图中选中指定捕获图元（按 `CapturedPrimitive::index`）。
    SelectCapturedPrimitive(u32),
    /// 从捕获图元跳转回 `Elements` 面板并选中对应节点键。
    JumpToElementByKey(u64),
    /// 清空控制台日志缓冲。
    ClearConsole,
    /// 切换 Console 跟随底部自动滚动。
    ToggleConsoleFollowTail,
    /// 切换 Console 自动折行模式。
    ToggleConsoleWrap,
    /// 切换 Console 时间戳列显示。
    ToggleConsoleTimestamps,
    /// 切换单个日志级别过滤开关。
    ToggleConsoleLevel(ConsoleLevel),
    /// 直接设置日志级别过滤位掩码。
    SetConsoleLevelMask(u8),
    /// 切换日志来源过滤器。
    SetConsoleSourceFilter(ConsoleSourceFilter),
    /// 设置 Console 搜索框聚焦状态。
    FocusConsoleSearch(bool),
    /// 更新 Console 日志过滤搜索词。
    SetConsoleSearchQuery(String),
    /// 清空 Console 日志过滤搜索词。
    ClearConsoleSearch,
    /// 选中控制台指定序列号日志行（`extend = true` 表示 Shift 区间多选）。
    SelectConsoleLine { seq: u64, extend: bool },
    /// `PrimaryMod+Click` 离散切换单条控制台日志行的选中态。
    ToggleConsoleLineSelection(u64),
    /// 切换 DevTools 外壳 `?` 快捷键速查浮层。
    ToggleShortcutsOverlay,
    /// 关闭 DevTools 外壳 `?` 快捷键速查浮层。
    CloseShortcutsOverlay,
    /// 复制当前选中的控制台日志行。
    CopyConsoleSelection,
    /// 复制当前全部过滤后的控制台日志行。
    CopyConsoleAll,
    /// 从 Performance / Frame 等入口跳转至 `VRAM` 面板（可选自动聚焦分类与具体资源 ID）。
    OpenVramInspector {
        /// 若为 `Some(cat)`，自动按该分类筛选并展开其树节点。
        focus_category: Option<VramCategory>,
        /// 若为 `Some(id)`，自动选中该显存资源。
        focus_resource_id: Option<u64>,
    },
    /// 从 `Elements` 右键菜单跳转至 `Frame` 面板并定位该 UI 节点对应的绘制事件。
    LocateNodeInFrame(u64),
    /// 显式切换全局互斥拾取模式（`Off` / `Element` / `Pixel`）。
    SetPickMode(DevToolsPickMode),
    /// 切换主视口物理像素拾取模式（与 `Element` 拾取严格互斥）。
    TogglePixelPick,
    /// 在 `Frame` 面板触发指定模式的真实 GPU 抓帧（`Inspect` / `TimingOnly`）。
    FrameTriggerCapture(unbound_gpu::CaptureMode),
    /// 选中 `Frame` 面板历史帧列表中的指定 `capture_id`。
    FrameSelectCapture(u64),
    /// 展开或收起 `Frame` 面板历史帧下拉菜单。
    FrameToggleHistoryDropdown,
    /// 选中 `Frame` 面板事件树中的指定 `event_id`。
    FrameSelectEvent(u32),
    /// 展开或折叠 `Frame` 面板事件树中的指定父事件 `event_id`。
    FrameToggleEventExpand(u32),
    /// 切换 `Frame` 面板宽屏/中屏检查器标签页。
    FrameSelectInspectorTab(FrameInspectorTab),
    /// 切换 `Frame` 面板窄屏底部抽屉标签页。
    FrameSelectNarrowTab(FrameNarrowDrawerTab),
    /// 选中 `Frame` 面板资源页签中的锚点 RT 快照下标。
    FrameSelectRtSnapshot(usize),
    /// 设置 `Frame` 面板事件搜索框聚焦状态。
    FrameFocusSearch(bool),
    /// 更新 `Frame` 面板事件搜索过滤词。
    FrameSetSearchQuery(String),
    /// 清空 `Frame` 面板事件搜索过滤词。
    FrameClearSearch,
    /// 锁定指定宿主物理像素并切换到 Pixel History 页签。
    FrameSelectPixel([u32; 2]),
    /// 清除已锁定的物理像素坐标。
    FrameClearPixel,
    /// 设置 `Frame` 面板宽屏左栏分割比例。
    FrameSetLeftSplitRatio(f32),
    /// 设置 `Frame` 面板宽屏/中屏右栏分割比例。
    FrameSetRightSplitRatio(f32),
    /// `Frame` 共享纹理检视器：重置为 Fit 适配缩放。
    FrameTexResetFit,
    /// `Frame` 共享纹理检视器：设置为 1:1 像素缩放。
    FrameTexSetOneToOne,
    /// `Frame` 共享纹理检视器：以画布相对坐标为锚点缩放。
    FrameTexZoomAt {
        /// 缩放倍率因子。
        factor: f32,
        /// 指针相对画布左上角的偏移。
        cursor_rel: Vec2,
    },
    /// `Frame` 共享纹理检视器：拖拽平移增量。
    FrameTexPanDelta(Vec2),
    /// `Frame` 共享纹理检视器：切换 7 态通道过滤器。
    FrameTexSetChannel(VramChannelFilter),
    /// `Frame` 共享纹理检视器：展开或收起窄屏通道下拉菜单。
    FrameTexToggleChannelDropdown,
    /// `Frame` 共享纹理检视器：切换棋盘格透明底纹。
    FrameTexToggleCheckerboard,
    /// `Frame` 共享纹理检视器：切换 `D32_SFLOAT` 深度重映射。
    FrameTexToggleDepthRemap,
    /// `Frame` 共享纹理检视器：设置深度重映射区间 `[min, max]`。
    FrameTexSetDepthRange {
        /// 最小深度值。
        min: f32,
        /// 最大深度值。
        max: f32,
    },
    /// `Frame` 共享纹理检视器：循环切换 HDR 色调映射算子。
    FrameTexCycleHdrToneMap,
    /// `Frame` 共享纹理检视器：开关双槽卷帘对比。
    FrameTexToggleCompare,
    /// `Frame` 共享纹理检视器：设置双槽卷帘分割比例（`0.05..=0.95`）。
    FrameTexSetCompareWipe(f32),
    /// `Frame` 共享纹理检视器：循环切换 6 种诊断视图。
    FrameTexCycleDiagnosticMode,
    /// `Frame` 共享纹理检视器：显式设置诊断视图模式。
    FrameTexSetDiagnosticMode(unbound_gpu::DiagnosticViewMode),
    /// `Frame` 共享纹理检视器：切换诊断视图作用面（冻结画布 vs 实时主视口）。
    FrameTexToggleDiagnosticSurface,
    /// `Frame` 共享纹理检视器：切换像素十字准星显示。
    FrameTexToggleCrosshair,
    /// `Frame` 共享纹理检视器：触发当前阶段纹理异步 PNG 导出。
    FrameExportPng,
    /// 在 `Frame` 面板展示非阻断 Toast 轻提示。
    FrameShowToast(String),
    /// 切换 `Frame` 单步重放阶段（Before / After 当前事件）。
    FrameToggleReplayStage,
    /// 切换 `Frame` Pipeline 页签 Indirect/Draw 明细折叠状态。
    FrameTogglePipelineIndirect,
    /// 取消 `Resources` 页签 RT 钉选，恢复跟随选中事件重放。
    FrameClearRtSnapshot,
    /// 显式设置 `Frame` 卷帘对比 B 槽目标。
    FrameSetCompareTargetB(FrameCompareTarget),
    /// 展开或收起 `Frame` 卷帘对比 B 槽下拉菜单。
    FrameToggleCompareSlotBMenu,
    /// 展开或收起 `Frame` 纹理检视器窄屏溢出“更多”菜单。
    FrameTexToggleMoreMenu,
    /// 设置 `Frame` HDR 色调映射曝光 EV（`-12.0..=12.0`）。
    FrameTexSetHdrExposure(f32),
    /// 设置 `Frame` HDR 显示 Gamma（`0.1..=4.0`）。
    FrameTexSetHdrGamma(f32),
    /// 点击顶部 12 类堆叠条切换分类筛选。
    VramToggleCategoryFilter(VramCategory),
    /// 显式设置分类筛选（`None` 表示全部 12 类）。
    VramSetCategoryFilter(Option<VramCategory>),
    /// 切换树视图与列表视图。
    VramSetViewMode(VramViewMode),
    /// 设置 VRAM 搜索框聚焦状态。
    VramFocusSearch(bool),
    /// 更新 VRAM 搜索过滤词。
    VramSetSearchQuery(String),
    /// 清空 VRAM 搜索过滤词。
    VramClearSearch,
    /// 展开或收起分类筛选下拉菜单。
    VramToggleCategoryDropdown,
    /// 展开或收起排序下拉菜单。
    VramToggleSortDropdown,
    /// 展开或收起窄屏通道下拉菜单。
    VramToggleChannelDropdown,
    /// 显式设置排序字段与方向。
    VramSetSort {
        /// 排序字段。
        by: VramSortBy,
        /// 排序方向。
        order: VramSortOrder,
    },
    /// 点击列表表头列切换排序字段或反转方向。
    VramClickSortColumn(VramSortBy),
    /// 触发宿主单次刷新 `GpuVramInventorySnapshot`。
    VramRefreshSnapshot,
    /// 切换 `Live / Frozen` 快照冻结模式。
    VramToggleFreeze,
    /// 复制当前筛选/排序后的显存账本摘要（Markdown / JSON）。
    VramCopySummary(VramExportFormat),
    /// 展开或折叠树视图分类节点。
    VramToggleCategoryExpand(VramCategory),
    /// 展开或折叠树视图图集页节点。
    VramTogglePageExpand(u64),
    /// 放开指定图集页的 `512` 子项显示软上限。
    VramUncapPageSubItems(u64),
    /// 选中 12 类聚合节点。
    VramSelectCategory(VramCategory),
    /// 选中单个显存资源或图集页。
    VramSelectResource(u64),
    /// 选中图集页内指定装箱子项（支持预览区与左侧树双向联动）。
    VramSelectSubItem {
        /// 所属图集页资源 ID。
        resource_id: u64,
        /// 子项索引。
        sub_item_index: u32,
        /// 是否需要自动将左侧树/列表滚动至目标行可见位置。
        scroll_into_view: bool,
    },
    /// 更新堆叠条悬停分类。
    VramHoverCategory(Option<VramCategory>),
    /// 更新预览画布悬停子项下标。
    VramHoverSubItem(Option<u32>),
    /// 以指针相对画布中心坐标为基准缩放预览画布。
    VramPreviewZoomAt {
        /// 相对当前缩放倍率的乘数因子。
        factor: f32,
        /// 指针相对预览画布中心点的偏移。
        cursor_rel: Vec2,
    },
    /// 平移预览画布。
    VramPreviewPanDelta(Vec2),
    /// 重置预览画布至 Fit 适配模式。
    VramPreviewResetFit,
    /// 将预览画布缩放设为 1:1（100%）。
    VramPreviewSetOneToOne,
    /// 切换纹理预览 7 态通道模式。
    VramSetChannelFilter(VramChannelFilter),
    /// 切换预览棋盘格透明底纹。
    VramToggleCheckerboard,
    /// 切换图集子项框线叠加。
    VramToggleOverlayBounds,
    /// 请求宿主异步导出指定资源为 PNG。
    VramExportPng(u64),
    /// 一键复制当前选中资源/子项属性卡摘要。
    VramCopySelectedPropsSummary,
}

/// DevTools 可选中文本跨度所属面板分区。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DevToolsSpanSection {
    /// Elements 节点树行文本。
    TreeRow,
    /// 底栏祖先面包屑路径条。
    Breadcrumb,
    /// Styles 页签：四层盒模型数值。
    StylesBoxModel,
    /// Styles 页签：源码位置。
    StylesSource,
    /// Styles 页签：语义标识区（Identity）。
    StylesIdentity,
    /// Styles 页签：样式与布局属性分组。
    StylesProperty,
    /// A11y 页签：无障碍属性行。
    A11y,
    /// Events & Health 页签：事件轨迹与布局违规记录。
    EventsAndHealth,
    /// Performance 面板：性能剖析指标与明细行。
    Perf,
    /// VRAM 页签：底部紧凑属性卡键值行。
    VramProperties,
    /// Frame 页签：管线检查器与像素历史文本。
    FrameInspector,
}

/// 当帧注册的单段可选中文本跨度（用于拖选、双击全选、选区高亮与右键复制）。
#[derive(Clone, Debug, PartialEq)]
pub struct DevToolsSelectableSpan {
    /// 当帧唯一跨度编号（从 `0` 起递增）。
    pub id: u32,
    /// 文本跨度在视口坐标系中的包围盒。
    pub rect: Rect,
    /// 跨度完整展示文本。
    pub text: String,
    /// 可选属性名标签（若属于键值属性行，用于右键「Copy Property」）。
    pub key_label: Option<String>,
    /// 可选属性值文本（若属于键值属性行，用于右键「Copy Value」）。
    pub value_text: Option<String>,
    /// 所属面板分区。
    pub tab_section: DevToolsSpanSection,
    /// 每个字符前缘相对 `rect.origin.x` 的 X 坐标，末尾含总宽（长度为 `char_count + 1`）。
    pub char_xs: Vec<f32>,
}

impl DevToolsSelectableSpan {
    /// 返回跨度文本的 Unicode 标量字符数。
    #[must_use]
    pub fn char_count(&self) -> usize {
        self.text.chars().count()
    }

    /// 返回每个字符边界相对 `rect.origin.x` 的 X 坐标切片（长度为 `char_count + 1`）。
    #[must_use]
    pub fn char_x_offsets(&self) -> &[f32] {
        &self.char_xs
    }

    /// 按视口 X 坐标通过二分查找定位最近的字符插入索引（范围 `0..=char_count`）。
    #[must_use]
    pub fn hit_char_index(&self, viewport_x: f32) -> usize {
        let count = self.char_count();
        if count == 0 || self.char_xs.len() < 2 {
            return 0;
        }
        let local_x = viewport_x - self.rect.origin.x;
        if !local_x.is_finite() || local_x <= self.char_xs[0] {
            return 0;
        }
        let last_idx = self.char_xs.len() - 1;
        if local_x >= self.char_xs[last_idx] {
            return count;
        }
        let idx = self.char_xs.partition_point(|&cx| cx < local_x);
        if idx == 0 {
            return 0;
        }
        if idx >= self.char_xs.len() {
            return count;
        }
        let left = self.char_xs[idx - 1];
        let right = self.char_xs[idx];
        let mid = (left + right) * 0.5;
        let chosen = if local_x < mid { idx - 1 } else { idx };
        chosen.min(count)
    }

    /// 按字符索引区间安全截取子串（自动规范化 `start` 与 `end` 顺序）。
    #[must_use]
    pub fn slice_chars(&self, start: usize, end: usize) -> String {
        let (lo, hi) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        self.text
            .chars()
            .skip(lo)
            .take(hi.saturating_sub(lo))
            .collect()
    }

    /// 计算选区在视口坐标系中的高亮矩形；选区为空或无有效宽度时返回 `None`。
    #[must_use]
    pub fn selection_rect(&self, start: usize, end: usize) -> Option<Rect> {
        let (lo, hi) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        if lo == hi || self.char_xs.len() < 2 {
            return None;
        }
        let max_idx = self.char_xs.len() - 1;
        let x0 = self.char_xs[lo.min(max_idx)].max(0.0);
        let x1 = self.char_xs[hi.min(max_idx)].max(x0);
        let w = (x1 - x0).min((self.rect.size.x - x0).max(0.0));
        if w <= 0.5 {
            return None;
        }
        Some(Rect::new(
            self.rect.origin.x + x0,
            self.rect.origin.y + 1.0,
            w,
            (self.rect.size.y - 2.0).max(2.0),
        ))
    }
}

/// DevTools 面板内单跨度文本选区状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DevToolsTextSelection {
    /// 目标文本跨度 ID（对应 [`DevToolsSelectableSpan::id`]）。
    pub span_id: u32,
    /// 选区锚点字符索引（按下起点）。
    pub anchor: usize,
    /// 选区焦点字符索引（拖拽终点）。
    pub focus: usize,
    /// 当前是否正处于鼠标左键拖选过程。
    pub dragging: bool,
}

impl DevToolsTextSelection {
    /// 返回规范化后的有序字符区间 `(start, end)`。
    #[must_use]
    pub const fn ordered_range(&self) -> (usize, usize) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    /// 判断选区是否为空（`anchor == focus`）。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }
}

/// DevTools 详情文本跨度上次左键点击记录（用于 350ms 内双击全选判定）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DevToolsSpanClickRecord {
    /// 上次点击的跨度 ID。
    pub span_id: u32,
    /// 上次点击时刻（运行时毫秒时间戳）。
    pub time_ms: u64,
}

/// DevTools 独立右键菜单目标类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DevToolsContextTarget {
    /// Elements 节点树行（携带 `snapshot.nodes` 下标）。
    TreeNode {
        /// 目标节点在 `DevToolsSnapshot::nodes` 中的下标。
        node_idx: usize,
    },
    /// 详情区或面包屑可选中文本跨度（携带 `DevToolsSelectableSpan::id`）。
    DetailSpan {
        /// 目标文本跨度编号。
        span_id: u32,
    },
    /// Performance 面板主工作区或列表项。
    PerformanceWorkspace,
    /// Console 面板日志行或日志视口。
    ConsoleLog {
        /// 右键命中的日志行序列号（空视口区域右键时为 `None`）。
        seq: Option<u64>,
    },
    /// VRAM 左栏资源树表行。
    VramRow {
        /// 可见行下标。
        row_idx: usize,
        /// 目标可见行类型。
        kind: VramVisibleRowKind,
    },
    /// VRAM 右上纹理预览画布。
    VramPreviewCanvas,
    /// VRAM 右下属性卡。
    VramPropertiesCard,
    /// Frame 事件树单行。
    FrameEvent {
        /// 目标渲染事件 ID。
        event_id: u32,
    },
    /// 审查拦截模式下的宿主视口右键目标。
    Viewport {
        /// 命中的宿主节点键（若为空白区域则为 `None`）。
        node_key: Option<u64>,
    },
}

/// DevTools 右键菜单语义动作枚举。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DevToolsContextAction {
    /// 复制节点本地化显示名称。
    CopyDisplayName,
    /// 复制节点语义 ID（`NodeDebugMeta::semantic_id`）。
    CopySemanticId,
    /// 复制节点祖先语义路径（`tree_path`）。
    CopyTreePath,
    /// 复制节点稳定键（十六进制）。
    CopyNodeKey,
    /// 复制节点声明源码位置。
    CopySourceLocation,
    /// 复制节点紧凑诊断摘要。
    CopyNodeSummary,
    /// 将该节点的区域渲染结果复制到剪贴板（由宿主发起两帧隔离异步捕获）。
    CopyNodeScreenshot,
    /// 递归展开该节点及其全部后代子树。
    ExpandRecursively,
    /// 折叠该节点及其全部子节点。
    CollapseChildren,
    /// 选中当前节点的父节点。
    SelectParent,
    /// 切换目标节点的实时隐藏/显示覆写（`H` 键）。
    ToggleHideElement,
    /// 切换画布四层盒模型高亮覆盖层。
    ToggleBoxModel,
    /// 切换 3D 爆炸视图。
    ToggleExplodedView,
    /// 在 Elements 面板中审查当前视口命中的节点。
    InspectElement,
    /// 按当前节点类型标签填入搜索过滤框。
    FilterByTag,
    /// 复制当前选中的文本子串。
    CopySelection,
    /// 复制当前属性行的值（或跨度文本）。
    CopyValue,
    /// 复制当前属性行的完整键值对（`key: value`）。
    CopyProperty,
    /// 复制当前活动详情页签的全部可读摘要。
    CopyTabSummary,
    /// 跳转至 `Frame` 面板定位当前 UI 节点对应的绘制事件。
    LocateInFrame,
    /// Performance 右键菜单：开始或停止录制。
    PerfToggleRecording,
    /// Performance 右键菜单：抓取当前帧。
    PerfCaptureFrame,
    /// Performance 右键菜单：刷新内存与显存拓扑。
    PerfRefreshVram,
    /// Performance 右键菜单：打开 VRAM 显存检查器。
    PerfOpenVramInspector,
    /// Performance 右键菜单：跳转至当前选中图元对应的 UI 元素。
    PerfJumpToElement,
    /// Console 右键菜单：复制当前选中日志行。
    ConsoleCopySelected,
    /// Console 右键菜单：复制全部可见日志。
    ConsoleCopyAll,
    /// Console 右键菜单：清空控制台日志。
    ConsoleClear,
    /// Console 右键菜单：切换自动跟随底部。
    ConsoleToggleFollowTail,
    /// Console 右键菜单：切换自动折行。
    ConsoleToggleWrap,
    /// Console 右键菜单：切换时间戳显示。
    ConsoleToggleTimestamps,
    /// VRAM：复制当前行资源或分类名称。
    VramCopyResourceName,
    /// VRAM：复制选中资源属性摘要。
    VramCopyPropertiesSummary,
    /// VRAM：复制显存账本 Markdown 摘要。
    VramCopySummaryMarkdown,
    /// VRAM：复制显存账本 JSON 摘要。
    VramCopySummaryJson,
    /// VRAM：在 Tree 模式下展开或折叠当前分类/图集页。
    VramToggleExpandRow,
    /// VRAM：按当前行所属分类筛选列表。
    VramFilterByCategory,
    /// VRAM：异步导出当前资源 PNG。
    VramExportResourcePng,
    /// VRAM：预览画布重置为 Fit 适配。
    VramPreviewFit,
    /// VRAM：预览画布切换至 1:1 原始像素。
    VramPreviewOneToOne,
    /// VRAM：切换快照冻结 / 恢复。
    VramToggleFreeze,
    /// VRAM：切换预览画布透明棋盘格。
    VramToggleCheckerboard,
    /// VRAM：切换预览画布图集子项叠加框。
    VramToggleOverlayBounds,
    /// VRAM：立即刷新显存快照。
    VramRefreshSnapshot,
    /// 通用树级联上下文菜单动作（展开/折叠当前、同级、子树、全部、展开到指定深度）。
    TreeAction(unbound_widgets::TreeViewContextAction),
    /// Frame 事件树：复制事件名称。
    FrameCopyEventName,
    /// Frame 事件树：复制事件摘要。
    FrameCopyEventSummary,
}

impl DevToolsContextAction {
    /// 根据当前界面语言返回对应的本地化菜单项文案。
    #[must_use]
    pub const fn label(self, strings: &DevToolsStrings) -> &'static str {
        match self {
            Self::CopyDisplayName => strings.menu_copy_display_name,
            Self::CopySemanticId => strings.menu_copy_semantic_id,
            Self::CopyTreePath => strings.menu_copy_tree_path,
            Self::CopyNodeKey => strings.menu_copy_key,
            Self::CopySourceLocation => strings.menu_copy_source_loc,
            Self::CopyNodeSummary => strings.menu_copy_summary,
            Self::CopyNodeScreenshot => strings.copy_screenshot,
            Self::ExpandRecursively => strings.menu_expand_recursively,
            Self::CollapseChildren => strings.menu_collapse_children,
            Self::SelectParent => strings.menu_select_parent,
            Self::ToggleHideElement => strings.menu_hide_element,
            Self::ToggleBoxModel => strings.menu_toggle_box_model,
            Self::ToggleExplodedView => strings.menu_toggle_exploded_view,
            Self::InspectElement => strings.tooltip_pick,
            Self::FilterByTag => strings.menu_filter_by_tag,
            Self::CopySelection => strings.menu_copy_selection,
            Self::CopyValue => strings.menu_copy_value,
            Self::CopyProperty => strings.menu_copy_property,
            Self::CopyTabSummary => strings.menu_copy_tab_summary,
            Self::LocateInFrame => strings.menu_locate_in_frame,
            Self::PerfToggleRecording => strings.menu_perf_start_recording,
            Self::PerfCaptureFrame => strings.menu_perf_capture_frame,
            Self::PerfRefreshVram => strings.menu_perf_refresh_vram,
            Self::PerfOpenVramInspector => strings.menu_perf_open_vram,
            Self::PerfJumpToElement => strings.menu_perf_jump_to_element,
            Self::ConsoleCopySelected => strings.menu_console_copy_selected,
            Self::ConsoleCopyAll => strings.menu_console_copy_all,
            Self::ConsoleClear => strings.menu_console_clear,
            Self::ConsoleToggleFollowTail => strings.menu_console_toggle_follow,
            Self::ConsoleToggleWrap => strings.menu_console_toggle_wrap,
            Self::ConsoleToggleTimestamps => strings.menu_console_toggle_timestamps,
            Self::VramCopyResourceName => strings.menu_vram_copy_name,
            Self::VramCopyPropertiesSummary => strings.menu_vram_copy_props,
            Self::VramCopySummaryMarkdown => strings.menu_vram_copy_md,
            Self::VramCopySummaryJson => strings.menu_vram_copy_json,
            Self::VramToggleExpandRow => strings.menu_vram_toggle_expand,
            Self::VramFilterByCategory => strings.menu_vram_filter_category,
            Self::VramExportResourcePng => strings.menu_vram_export_png,
            Self::VramPreviewFit => strings.menu_vram_preview_fit,
            Self::VramPreviewOneToOne => strings.menu_vram_preview_1_1,
            Self::VramToggleFreeze => strings.menu_vram_toggle_freeze,
            Self::VramToggleCheckerboard => strings.menu_vram_toggle_checkerboard,
            Self::VramToggleOverlayBounds => strings.menu_vram_toggle_overlay_bounds,
            Self::VramRefreshSnapshot => strings.menu_vram_refresh,
            Self::TreeAction(act) => match act {
                unbound_widgets::TreeViewContextAction::ExpandNode => strings.menu_tree_expand_node,
                unbound_widgets::TreeViewContextAction::CollapseNode => {
                    strings.menu_tree_collapse_node
                }
                unbound_widgets::TreeViewContextAction::ExpandSiblings => {
                    strings.menu_tree_expand_siblings
                }
                unbound_widgets::TreeViewContextAction::CollapseSiblings => {
                    strings.menu_tree_collapse_siblings
                }
                unbound_widgets::TreeViewContextAction::ExpandSubtree => {
                    strings.menu_tree_expand_subtree
                }
                unbound_widgets::TreeViewContextAction::CollapseSubtree => {
                    strings.menu_tree_collapse_subtree
                }
                unbound_widgets::TreeViewContextAction::ExpandAll => strings.menu_tree_expand_all,
                unbound_widgets::TreeViewContextAction::CollapseAll => {
                    strings.menu_tree_collapse_all
                }
                unbound_widgets::TreeViewContextAction::ExpandToDepth(_) => {
                    strings.menu_tree_expand_to_depth
                }
            },
            Self::FrameCopyEventName => strings.menu_frame_copy_event_name,
            Self::FrameCopyEventSummary => strings.menu_frame_copy_event_summary,
        }
    }

    /// 返回动态格式化后的本地化菜单文案（支持 `ExpandToDepth(depth)` 深度文案）。
    #[must_use]
    pub fn label_string(self, strings: &DevToolsStrings, is_deepest_overflow: bool) -> String {
        if let Self::TreeAction(unbound_widgets::TreeViewContextAction::ExpandToDepth(depth)) = self
        {
            strings.tree_context_menu_label(unbound_widgets::TreeContextMenuLabel::DepthLevel {
                depth,
                is_deepest_overflow,
            })
        } else {
            self.label(strings).to_owned()
        }
    }
}

/// DevTools 右键菜单单条菜单项（支持原生二级级联子菜单）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevToolsContextMenuItem {
    /// 关联的语义动作。
    pub action: DevToolsContextAction,
    /// 本地化展示文案。
    pub label: String,
    /// 是否可点击（`false` 时灰显且忽略点击）。
    pub enabled: bool,
    /// 是否在该条目上方绘制 1px 分隔线。
    pub separator_before: bool,
    /// 可选二级级联子菜单条目列表（为空表示叶子菜单项）。
    pub submenu: Vec<DevToolsContextMenuItem>,
}

impl DevToolsContextMenuItem {
    /// 构造无子菜单的普通叶子菜单项。
    #[must_use]
    pub fn leaf(
        action: DevToolsContextAction,
        label: String,
        enabled: bool,
        separator_before: bool,
    ) -> Self {
        Self {
            action,
            label,
            enabled,
            separator_before,
            submenu: Vec::new(),
        }
    }

    /// 返回当前菜单项是否携带非空二级子菜单。
    #[must_use]
    pub fn has_submenu(&self) -> bool {
        !self.submenu.is_empty()
    }
}

/// DevTools 独立托管于 `DEBUG_LAYER` 的上下文菜单状态（原生 `MenuDesc`/`MenuState` 驱动级联子菜单）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevToolsContextMenuState {
    /// 菜单当前是否处于打开状态。
    pub open: bool,
    /// 菜单锚点坐标（右键点击时的逻辑视口坐标）。
    pub anchor: Vec2,
    /// 右键命中的语义目标（树节点或详情跨度）。
    pub target: Option<DevToolsContextTarget>,
    /// 当前构建好的菜单项列表（含可选二级 `submenu`）。
    pub items: Vec<DevToolsContextMenuItem>,
    /// 当前指针悬停/高亮的根菜单项逻辑下标。
    pub hovered_index: Option<usize>,
    /// 原生 `unbound_widgets::MenuState`（驱动高亮与 `open_path` 级联路径）。
    pub menu_state: unbound_widgets::MenuState,
    /// 当前展开的二级子菜单所属根项逻辑下标（与 `menu_state.open_path` 同步）。
    pub open_submenu_logical_index: Option<usize>,
    /// 当前二级子菜单内悬停/高亮的子项逻辑下标。
    pub submenu_hovered_index: Option<usize>,
    /// 最近一帧渲染计算出的根菜单外框矩形（已做视口边界夹紧）。
    pub menu_rect: Rect,
    /// 最近一帧渲染计算出的根菜单各条目矩形列表（与 `items` 一一对应）。
    pub item_rects: Vec<Rect>,
    /// 最近一帧渲染计算出的二级子菜单外框矩形（未展开时为 `None`）。
    pub submenu_rect: Option<Rect>,
    /// 最近一帧渲染计算出的二级子菜单各条目矩形列表。
    pub submenu_item_rects: Vec<Rect>,
}

impl DevToolsContextMenuState {
    /// 构造已打开的上下文菜单状态。
    #[must_use]
    pub fn opened(
        anchor: Vec2,
        target: DevToolsContextTarget,
        items: Vec<DevToolsContextMenuItem>,
    ) -> Self {
        Self {
            open: true,
            anchor,
            target: Some(target),
            items,
            hovered_index: None,
            menu_state: unbound_widgets::MenuState::new(),
            open_submenu_logical_index: None,
            submenu_hovered_index: None,
            menu_rect: Rect::ZERO,
            item_rects: Vec::new(),
            submenu_rect: None,
            submenu_item_rects: Vec::new(),
        }
    }

    /// 展开指定根菜单项的二级子菜单，若目标无子菜单或禁用则返回 `false`。
    pub fn open_submenu(&mut self, parent_logical_index: usize) -> bool {
        let Some(parent) = self.items.get(parent_logical_index) else {
            return false;
        };
        if !parent.enabled || parent.submenu.is_empty() {
            return false;
        }
        self.hovered_index = Some(parent_logical_index);
        self.open_submenu_logical_index = Some(parent_logical_index);
        self.menu_state.open_path = vec![parent_logical_index];
        let first_enabled = parent.submenu.iter().position(|c| c.enabled);
        self.submenu_hovered_index = first_enabled;
        self.menu_state.highlighted = first_enabled;
        true
    }

    /// 关闭当前展开的二级子菜单并保留父项高亮，返回是否实际关闭了子菜单。
    pub fn close_submenu(&mut self) -> bool {
        let Some(parent_idx) = self.open_submenu_logical_index.take() else {
            return false;
        };
        self.menu_state.open_path.clear();
        self.submenu_hovered_index = None;
        self.submenu_rect = None;
        self.submenu_item_rects.clear();
        self.hovered_index = Some(parent_idx);
        self.menu_state.highlighted = Some(parent_idx);
        true
    }

    /// 返回当前展开的二级子菜单项切片（未展开时为 `None`）。
    #[must_use]
    pub fn active_submenu_items(&self) -> Option<(usize, &[DevToolsContextMenuItem])> {
        let parent_idx = self.open_submenu_logical_index?;
        let items = self.items.get(parent_idx)?.submenu.as_slice();
        (!items.is_empty()).then_some((parent_idx, items))
    }

    /// 将当前根菜单项转换为原生 `unbound_widgets::MenuDesc`（含 `MenuItem::with_submenu` 标记与分隔线）。
    #[must_use]
    pub fn to_menu_desc(
        &self,
        rect: Rect,
        item_height: f32,
    ) -> (unbound_widgets::MenuDesc, Vec<Option<u64>>, Vec<usize>) {
        use unbound_widgets::menu::MenuItem;
        let mut menu_items = Vec::with_capacity(self.items.len() * 2);
        let mut item_keys: Vec<Option<u64>> = Vec::with_capacity(self.items.len() * 2);
        let mut logical_to_menu_idx = Vec::with_capacity(self.items.len());
        for (idx, item) in self.items.iter().enumerate() {
            if idx > 0 && item.separator_before {
                menu_items.push(MenuItem::separator());
                item_keys.push(None);
            }
            logical_to_menu_idx.push(menu_items.len());
            let mut mi = MenuItem::action(item.label.clone()).with_disabled(!item.enabled);
            if !item.submenu.is_empty() {
                let sub_items: Vec<MenuItem> = item
                    .submenu
                    .iter()
                    .map(|c| MenuItem::action(c.label.clone()).with_disabled(!c.enabled))
                    .collect();
                mi = mi.with_submenu(sub_items);
            }
            menu_items.push(mi);
            item_keys.push(Some(devtools_context_menu_item_key(idx)));
        }
        let desc = unbound_widgets::MenuDesc::new(rect, menu_items).with_item_height(item_height);
        (desc, item_keys, logical_to_menu_idx)
    }

    /// 将指定父项的二级子菜单项转换为原生 `unbound_widgets::MenuDesc`。
    #[must_use]
    pub fn to_submenu_desc(
        &self,
        parent_idx: usize,
        rect: Rect,
        item_height: f32,
    ) -> Option<(unbound_widgets::MenuDesc, Vec<Option<u64>>, Vec<usize>)> {
        use unbound_widgets::menu::MenuItem;
        let parent = self.items.get(parent_idx)?;
        if parent.submenu.is_empty() {
            return None;
        }
        let mut menu_items = Vec::with_capacity(parent.submenu.len() * 2);
        let mut item_keys: Vec<Option<u64>> = Vec::with_capacity(parent.submenu.len() * 2);
        let mut logical_to_menu_idx = Vec::with_capacity(parent.submenu.len());
        for (c_idx, item) in parent.submenu.iter().enumerate() {
            if c_idx > 0 && item.separator_before {
                menu_items.push(MenuItem::separator());
                item_keys.push(None);
            }
            logical_to_menu_idx.push(menu_items.len());
            let mi = MenuItem::action(item.label.clone()).with_disabled(!item.enabled);
            menu_items.push(mi);
            item_keys.push(Some(devtools_context_submenu_item_key(parent_idx, c_idx)));
        }
        let desc = unbound_widgets::MenuDesc::new(rect, menu_items).with_item_height(item_height);
        Some((desc, item_keys, logical_to_menu_idx))
    }
}

/// DevTools 面板纯交互状态机。
#[derive(Clone, Debug)]
pub struct DevToolsState {
    /// 面板是否打开。
    pub open: bool,
    /// 面板界面当前语言（由运行时从 `AppContext::locale()` 实时同步）。
    pub locale: Locale,
    /// 全局互斥画布拾取模式（`Off` / `Element` / `Pixel`）。
    pub pick_mode: DevToolsPickMode,
    /// 3D 爆炸视图是否处于激活态（由宿主每帧同步，驱动工具栏按钮高亮态）。
    pub exploded_view_active: bool,
    /// 审查拦截锁模式是否处于激活态（默认 `false`；开启时由 DevTools 独立吸收视口内全部鼠标事件与调试右键）。
    pub inspect_intercept_mode: bool,
    /// 当前停靠方向（`Right` / `Bottom` / `Left` / `Undocked`）。
    pub dock: DevToolsDockSide,
    /// 当前抽屉尺寸（`Right`/`Left` 为宽度，`Bottom` 为高度）。
    pub panel_size: f32,
    /// Elements 树区与详情区分割比例（`0.2..=0.8`）。
    pub split_ratio: f32,
    /// 当前激活的顶层面板（`Elements` / `Console` / `Performance` / `Frame` / `VRAM`）。
    pub active_panel: DevToolsPanel,
    /// 顶部标签栏当前可见的已打开面板列表（至少保留 1 项）。
    pub open_panels: Vec<DevToolsPanel>,
    /// 顶部面板 `Tabs` 组件状态（维护水平溢出 `scroll_x` 与指示器，严守 ADR-0071 静止零空转）。
    pub panel_tabs_state: unbound_widgets::TabsState,
    /// 工具栏末位 `+` 面板勾选菜单是否展开。
    pub panel_add_menu_open: bool,
    /// 当前激活的 Performance 二级子视图（`Timeline` / `MemoryVram` / `FrameCapture`）。
    pub active_perf_view: PerformanceSubView,
    /// Frame Capture 子视图中当前选中的 Pass 下标（用于按 Pass 筛选图元列表）。
    pub selected_capture_pass: Option<usize>,
    /// Frame Capture 子视图中当前选中的捕获图元索引（用于在画布高亮其包围盒）。
    pub selected_capture_primitive: Option<u32>,
    /// Performance 主工作区垂直滚动偏移（纯内存瞬态，严格遵守 ADR-0062 零磁盘 I/O）。
    pub perf_scroll_y: f32,
    /// 当前激活的详情区标签页。
    pub active_tab: DevToolsTab,
    /// 是否在画布上显示四层盒模型高亮层。
    pub show_box_model: bool,
    /// 是否在画布上显示静态高对比违规红框（即 Health Overlay）。
    pub show_violations: bool,
    /// 是否在画布上显示全树布局边界线框叠层。
    pub show_layout_bounds: bool,
    /// 是否在画布上显示命中热区线框叠层。
    pub show_hit_regions: bool,
    /// 多窗口宿主上报的可检查目标窗口列表。
    pub target_windows: Vec<DevToolsTargetWindow>,
    /// 当前选中的目标窗口 ID（`None` 时跟随活跃窗口）。
    pub selected_target_window: Option<u64>,
    /// 多窗口目标下拉菜单是否展开。
    pub target_menu_open: bool,
    /// 工具栏停靠模式下拉菜单是否展开。
    pub dock_menu_open: bool,
    /// 当前选中的节点键。
    pub selected_key: Option<u64>,
    /// 当前在 Elements 树中悬停的节点键。
    pub hovered_tree_key: Option<u64>,
    /// 当前在 DevTools 面板内悬停的通用交互热区键（供顶栏按钮、搜索栏图标、下拉菜单与 Tooltip 同步 Hover 态）。
    pub hovered_key: Option<u64>,
    /// 内部搜索框是否聚焦（独立于主应用 `FocusManager`）。
    pub search_focused: bool,
    /// Elements 节点树搜索框无头编辑状态（单源真相，支持光标/选区/撤销/IME Preedit）。
    pub search_edit: TextEditState,
    /// 当前搜索匹配游标（0-based）。
    pub search_match_index: usize,
    /// 最近一次同步的搜索匹配总数。
    pub search_match_count: usize,
    /// 实时隐藏覆写的节点键集合（对应 Chrome DevTools `H` 键）。
    pub hidden_nodes: FxHashSet<u64>,
    /// 节点级强制伪状态覆写表（`:hover` / `:active` / `:focus` / `:disabled`）。
    pub forced_states: FxHashMap<u64, ForcedPseudoStates>,
    /// Styles 页签 `:hov` 强制伪状态栏是否展开。
    pub show_force_state_bar: bool,
    /// Styles 页签样式属性过滤框无头编辑状态（单源真相）。
    pub style_filter_edit: TextEditState,
    /// Styles 页签样式属性过滤框是否聚焦。
    pub style_filter_focused: bool,
    /// 滚动帧耗时环形历史与扩展渲染统计。
    pub perf_stats: DevToolsPerfStats,
    /// Events 页签是否暂停录制新事件。
    pub events_paused: bool,
    /// Events 页签事件分类过滤器。
    pub event_filter: DevToolsEventFilter,
    /// Events 页签当前展开查看详情的事件下标（对应 `snapshot.event_trace` 原始下标）。
    pub expanded_event_index: Option<usize>,
    /// 用户显式展开的节点键集合。
    pub expanded_keys: FxHashSet<u64>,
    /// Elements 树通用 `TreeViewState`（无深度截断、支持水平滚动与 `reveal_node`）。
    pub elements_tree: crate::tree_bridge::DevToolsTreeState,
    /// 待延迟定位的 Elements 节点键（首帧未就绪时暂存）。
    pub pending_elements_reveal: Option<u64>,
    /// Elements 树区滚动状态。
    pub tree_scroll: ScrollState,
    /// Elements 树区显式滚动持久化策略（强制 [`ScrollPersistence::Ephemeral`]，ADR-0062）。
    pub tree_scroll_persistence: ScrollPersistence,
    /// 详情区滚动状态。
    pub detail_scroll: ScrollState,
    /// 详情区显式滚动持久化策略（强制 [`ScrollPersistence::Ephemeral`]，ADR-0062）。
    pub detail_scroll_persistence: ScrollPersistence,
    /// Console 面板滚动状态。
    pub console_scroll: ScrollState,
    /// Console 面板显式滚动持久化策略（强制 [`ScrollPersistence::Ephemeral`]，ADR-0062）。
    pub console_scroll_persistence: ScrollPersistence,
    /// Console 是否锁定自动滚动至底部（向上滚动自动解除，滚回底部重新锁定）。
    pub console_follow_tail: bool,
    /// Console 级别过滤位掩码（默认 `ConsoleLevel::MASK_DEFAULT`）。
    pub console_level_mask: u8,
    /// Console 来源过滤器（`All` / `Stdout` / `Stderr` / `Log` / `Tracing`）。
    pub console_source_filter: ConsoleSourceFilter,
    /// Console 面板搜索框无头编辑状态（单源真相）。
    pub console_search_edit: TextEditState,
    /// Console 搜索框是否聚焦（独立于主应用 `FocusManager`）。
    pub console_search_focused: bool,
    /// Console 是否开启自动折行（默认 `false`，保持 O(1) 虚拟化行高）。
    pub console_wrap_lines: bool,
    /// Console 是否显示行首时间戳列（默认 `true`）。
    pub console_show_timestamps: bool,
    /// Console 当前选中行的起始锚点序列号。
    pub console_selection_anchor_seq: Option<u64>,
    /// Console 当前选中行的焦点序列号（与锚点构成多选区间）。
    pub console_selection_focus_seq: Option<u64>,
    /// Console `PrimaryMod+Click` 离散多选序列号集合（与区间选区协同工作）。
    pub console_selected_seqs: std::collections::BTreeSet<u64>,
    /// Elements Events 页签键盘导航当前选中事件下标（对应 `snapshot.event_trace` 原始下标）。
    pub selected_event_index: Option<usize>,
    /// Performance 主工作区键盘导航选中条目下标（用于 Timeline/MemoryVram 容器级焦点导航）。
    pub perf_selected_item_index: Option<usize>,
    /// DevTools 外壳 `?` 快捷键速查浮层开关（接入 `DevToolsOverlaySession`）。
    pub shortcuts_overlay_open: bool,
    /// 上次在 Console 面板查看过的最大 `seq`（用于计算未读错误/警告徽标）。
    pub console_last_seen_seq: u64,
    /// 是否正在拖拽调整抽屉尺寸。
    pub resizing: bool,
    /// 是否正在拖拽 Elements / VRAM 内部分割条。
    pub splitting: bool,
    /// 是否正在拖拽 Frame 面板左分割条。
    pub frame_left_splitting: bool,
    /// 是否正在拖拽 Frame 面板右分割条。
    pub frame_right_splitting: bool,
    /// 最近一次分割条或外边缘手柄左键点击记录 `(target_key, timestamp_ms)`，用于双击复位默认值。
    pub last_splitter_click: Option<(u64, u64)>,
    /// 历史兼容字段：顶层视口切分后停靠面板始终从 `y = 0.0` 起铺满，`panel_rect` 不再应用此避让偏移。
    pub top_inset: f32,
    /// 最近一次已复制到剪贴板的源码位置（用于界面反馈）。
    pub last_copied_source: Option<String>,
    /// 最近一次已复制到剪贴板的诊断摘要（用于界面反馈）。
    pub last_copied_summary: Option<String>,
    /// 当帧面板发射出的全部可选中文本跨度列表。
    pub selectable_spans: Vec<DevToolsSelectableSpan>,
    /// 当前面板内的文本选区状态。
    pub text_selection: Option<DevToolsTextSelection>,
    /// 最近一次详情跨度左键点击记录（用于 350ms 内双击全选判定）。
    pub last_span_click: Option<DevToolsSpanClickRecord>,
    /// 短暂的复制成功反馈轻提示（文案与剩余展示帧数）。
    pub copy_feedback: Option<(String, u8)>,
    /// 最近一次指针交互是否落在 DevTools 面板内（供 `Ctrl+C` 决策使用）。
    pub panel_has_focus: bool,
    /// DevTools 独立托管于 `DEBUG_LAYER` 的右键上下文菜单状态。
    pub context_menu: DevToolsContextMenuState,
    /// 已执行过首次默认展开的根节点集合，避免用户手动折叠根节点后被重复自动展开。
    initialized_roots: FxHashSet<u64>,
    /// 记录是否执行过任意手动展开/折叠操作。
    has_toggled_any: bool,
    /// 显存检查器（`DevToolsPanel::Vram`）独立交互状态。
    pub vram: VramInspectorState,
    /// 顶层渲染管线帧调试器（`DevToolsPanel::Frame`）独立交互状态。
    pub frame: FrameInspectorState,
    /// 内置动态过滤与排序列表共享的 ADR-0129 FLIP 布局过渡控制器。
    pub(crate) list_transitions: list_transitions::DevToolsListTransitions,
    /// 最近一次「清除全部覆写」的临时撤销快照（BG-07）。
    pub last_cleared_overrides: Option<(FxHashSet<u64>, FxHashMap<u64, ForcedPseudoStates>)>,
    /// Performance 时间轴水平缩放倍率（BG-04，默认 `1.0`）。
    pub perf_zoom: f32,
    /// 底栏响应式 [`unbound_widgets::StatusBarState`] 状态（管理 `+N` 溢出 Popover 与悬停项）。
    pub status_bar: unbound_widgets::StatusBarState,
    /// 最近一次通过 [`DockShellMode`] / `DevToolsDockShell` 执行停靠↔独立窗切换的焦点移交回执。
    pub last_dock_focus_handoff: Option<DockShellFocusHandoff>,
}

impl Default for DevToolsState {
    fn default() -> Self {
        Self::new()
    }
}

impl DevToolsState {
    /// DevTools 全部内部滚动区统一的瞬态持久化策略常量（ADR-0062）。
    pub const SCROLL_PERSISTENCE: ScrollPersistence = ScrollPersistence::Ephemeral;

    /// 创建默认关闭的 DevTools 状态机。
    #[must_use]
    pub fn new() -> Self {
        Self {
            open: false,
            locale: Locale::EnUs,
            pick_mode: DevToolsPickMode::Off,
            exploded_view_active: false,
            inspect_intercept_mode: false,
            dock: DevToolsDockSide::Right,
            panel_size: DEVTOOLS_DEFAULT_RIGHT_WIDTH,
            split_ratio: DEVTOOLS_DEFAULT_SPLIT_RATIO,
            active_panel: DevToolsPanel::Elements,
            open_panels: DevToolsPanel::ALL.to_vec(),
            panel_tabs_state: unbound_widgets::TabsState::new(0),
            panel_add_menu_open: false,
            active_perf_view: PerformanceSubView::Timeline,
            selected_capture_pass: None,
            selected_capture_primitive: None,
            perf_scroll_y: 0.0,
            active_tab: DevToolsTab::StylesAndLayout,
            show_box_model: true,
            show_violations: true,
            show_layout_bounds: false,
            show_hit_regions: false,
            target_windows: Vec::new(),
            selected_target_window: None,
            target_menu_open: false,
            dock_menu_open: false,
            selected_key: None,
            hovered_tree_key: None,
            hovered_key: None,
            search_focused: false,
            search_edit: TextEditState::new(),
            search_match_index: 0,
            search_match_count: 0,
            hidden_nodes: FxHashSet::default(),
            forced_states: FxHashMap::default(),
            show_force_state_bar: false,
            style_filter_edit: TextEditState::new(),
            style_filter_focused: false,
            perf_stats: DevToolsPerfStats::default(),
            events_paused: false,
            event_filter: DevToolsEventFilter::All,
            expanded_event_index: None,
            expanded_keys: FxHashSet::default(),
            elements_tree: crate::tree_bridge::DevToolsTreeState::default(),
            pending_elements_reveal: None,
            tree_scroll: ScrollState::new(),
            tree_scroll_persistence: ScrollPersistence::Ephemeral,
            detail_scroll: ScrollState::new(),
            detail_scroll_persistence: ScrollPersistence::Ephemeral,
            console_scroll: ScrollState::new(),
            console_scroll_persistence: ScrollPersistence::Ephemeral,
            console_follow_tail: true,
            console_level_mask: ConsoleLevel::MASK_DEFAULT,
            console_source_filter: ConsoleSourceFilter::All,
            console_search_edit: TextEditState::new(),
            console_search_focused: false,
            console_wrap_lines: false,
            console_show_timestamps: true,
            console_selection_anchor_seq: None,
            console_selection_focus_seq: None,
            console_selected_seqs: std::collections::BTreeSet::new(),
            selected_event_index: None,
            perf_selected_item_index: None,
            shortcuts_overlay_open: false,
            console_last_seen_seq: 0,
            resizing: false,
            splitting: false,
            frame_left_splitting: false,
            frame_right_splitting: false,
            last_splitter_click: None,
            top_inset: 0.0,
            last_copied_source: None,
            last_copied_summary: None,
            selectable_spans: Vec::new(),
            text_selection: None,
            last_span_click: None,
            copy_feedback: None,
            panel_has_focus: false,
            context_menu: DevToolsContextMenuState::default(),
            initialized_roots: FxHashSet::default(),
            has_toggled_any: false,
            vram: VramInspectorState::new(),
            frame: FrameInspectorState::new(),
            list_transitions: list_transitions::DevToolsListTransitions::new(),
            last_cleared_overrides: None,
            perf_zoom: 1.0,
            status_bar: unbound_widgets::StatusBarState::default(),
            last_dock_focus_handoff: None,
        }
    }

    /// 切换底栏响应式状态栏 `+N` 溢出 Popover 展开状态。
    pub fn toggle_status_bar_overflow(&mut self) -> unbound_widgets::StatusBarEvent {
        self.status_bar.toggle_overflow()
    }

    /// 关闭底栏响应式状态栏 `+N` 溢出 Popover（供 `Esc` 与外部点击调用）。
    pub fn dismiss_status_bar_overflow(&mut self) -> unbound_widgets::StatusBarEvent {
        self.status_bar.dismiss_overflow()
    }

    /// 归一化并返回顶部标签栏当前可见面板列表（去重且至少保留 1 项）。
    #[must_use]
    pub fn normalized_open_panels(&self) -> Vec<DevToolsPanel> {
        let mut out = Vec::with_capacity(self.open_panels.len().max(1));
        for &panel in &self.open_panels {
            if !out.contains(&panel) {
                out.push(panel);
            }
        }
        if out.is_empty() {
            out.push(self.active_panel);
        }
        out
    }

    /// 返回当前激活面板在 [`Self::normalized_open_panels`] 中的 0-based 下标。
    #[must_use]
    pub fn active_panel_tab_index(&self) -> usize {
        let panels = self.normalized_open_panels();
        panels
            .iter()
            .position(|&p| p == self.active_panel)
            .unwrap_or(0)
    }

    /// 确保指定顶层面板位于 `open_panels` 中（按 [`DevToolsPanel::ALL`] 规范顺序插入）。
    pub fn ensure_panel_open(&mut self, panel: DevToolsPanel) {
        if self.open_panels.is_empty() {
            self.open_panels.push(panel);
            return;
        }
        if self.open_panels.contains(&panel) {
            return;
        }
        let target_ord = panel.index();
        let insert_pos = self
            .open_panels
            .iter()
            .position(|p| p.index() > target_ord)
            .unwrap_or(self.open_panels.len());
        self.open_panels.insert(insert_pos, panel);
    }

    /// 将 `panel_tabs_state` 同步至当前激活面板下标（保持非空转静息态）。
    pub fn sync_panel_tabs_state(&mut self) {
        let idx = self.active_panel_tab_index();
        let scroll_x = self.panel_tabs_state.scroll_x;
        self.panel_tabs_state = unbound_widgets::TabsState::new(idx);
        self.panel_tabs_state.scroll_x = scroll_x;
    }

    /// 关闭单个可见顶层面板；当仅剩 1 个面板时拒绝关闭并返回 `false`。
    ///
    /// 若关闭的是当前激活面板，自动切换至相邻存活面板（优先右侧同索引，否则左侧）。
    pub fn close_panel(&mut self, panel: DevToolsPanel) -> bool {
        let panels = self.normalized_open_panels();
        if panels.len() <= 1 {
            self.open_panels = panels;
            return false;
        }
        let Some(pos) = panels.iter().position(|&p| p == panel) else {
            self.open_panels = panels;
            return false;
        };
        self.open_panels = panels;
        self.open_panels.remove(pos);
        if self.active_panel == panel {
            let next_idx = pos.min(self.open_panels.len().saturating_sub(1));
            let next_panel = self.open_panels[next_idx];
            self.snap_all_tree_animations();
            self.active_panel = next_panel;
            self.search_focused = false;
            self.style_filter_focused = false;
            self.console_search_focused = false;
            self.clear_text_selection();
            self.frame.search_focused = false;
            self.frame.history_dropdown_open = false;
            self.frame.texture.channel_dropdown_open = false;
            let keep_pick = (next_panel == DevToolsPanel::Elements
                && self.pick_mode == DevToolsPickMode::Element)
                || (next_panel == DevToolsPanel::Frame
                    && self.pick_mode == DevToolsPickMode::Pixel);
            if !keep_pick {
                self.pick_mode = DevToolsPickMode::Off;
            }
        }
        self.dock_menu_open = false;
        self.target_menu_open = false;
        self.panel_add_menu_open = false;
        self.sync_panel_tabs_state();
        true
    }

    /// 导出可持久化的布局与诊断叠层快照。
    #[must_use]
    pub fn layout_snapshot(&self) -> DevToolsLayoutSnapshot {
        DevToolsLayoutSnapshot {
            dock_side: self.dock,
            panel_size: self.panel_size,
            split_ratio: self.split_ratio,
            active_tab: self.active_tab,
            show_box_model: self.show_box_model,
            show_layout_bounds: self.show_layout_bounds,
            show_hit_regions: self.show_hit_regions,
            show_health_overlay: self.show_violations,
            open_panels: self.normalized_open_panels(),
            active_panel: self.active_panel,
        }
    }

    /// 应用持久化布局快照，并在当前视口尺寸下安全钳制面板尺寸与分割比例。
    pub fn apply_layout_snapshot(&mut self, snapshot: &DevToolsLayoutSnapshot, viewport: Vec2) {
        self.dock = snapshot.dock_side;
        self.panel_size = if snapshot.panel_size.is_finite() {
            snapshot.panel_size
        } else {
            self.dock.default_size()
        };
        if self.dock.is_docked() && viewport.x > 0.0 && viewport.y > 0.0 {
            self.panel_size = self.clamped_panel_size(viewport);
        }
        self.set_split_ratio(snapshot.split_ratio);
        self.active_tab = snapshot.active_tab;
        self.show_box_model = snapshot.show_box_model;
        self.show_layout_bounds = snapshot.show_layout_bounds;
        self.show_hit_regions = snapshot.show_hit_regions;
        self.show_violations = snapshot.show_health_overlay;
        let mut panels = Vec::with_capacity(snapshot.open_panels.len().max(1));
        for &panel in &snapshot.open_panels {
            if !panels.contains(&panel) {
                panels.push(panel);
            }
        }
        if panels.is_empty() {
            panels = DevToolsPanel::ALL.to_vec();
        }
        self.open_panels = panels;
        self.active_panel = if self.open_panels.contains(&snapshot.active_panel) {
            snapshot.active_panel
        } else {
            self.open_panels[0]
        };
        self.panel_add_menu_open = false;
        self.sync_panel_tabs_state();
    }

    /// 返回是否启用了几何体检违规叠层（与 `show_violations` 语义等价）。
    #[must_use]
    pub const fn show_health_overlay(&self) -> bool {
        self.show_violations
    }

    /// 设置几何体检违规叠层开关（同步更新 `show_violations`）。
    pub fn set_show_health_overlay(&mut self, enabled: bool) {
        self.show_violations = enabled;
    }

    /// 返回当前选中的目标窗口引用（未显式选中时回退到活跃窗口或首个目标窗口）。
    #[must_use]
    pub fn active_target_window(&self) -> Option<&DevToolsTargetWindow> {
        if let Some(id) = self.selected_target_window {
            if let Some(found) = self.target_windows.iter().find(|w| w.id == id) {
                return Some(found);
            }
        }
        self.target_windows
            .iter()
            .find(|w| w.is_active)
            .or_else(|| self.target_windows.first())
    }

    /// 按当前视口尺寸钳制抽屉主维度尺寸（`Right`/`Left` 限制在 `240..=0.7*viewport.x`，
    /// `Bottom` 限制在 `180..=0.7*viewport.y`；当视口过窄时自动收缩至 `0.7*viewport`）。
    #[must_use]
    pub fn clamped_panel_size(&self, viewport: Vec2) -> f32 {
        let axis = match self.dock {
            DevToolsDockSide::Right | DevToolsDockSide::Left => viewport.x,
            DevToolsDockSide::Bottom => viewport.y,
            DevToolsDockSide::Undocked => {
                return if viewport.x.is_finite() {
                    viewport.x.max(0.0)
                } else {
                    0.0
                };
            }
        };
        let safe_axis = if axis.is_finite() { axis.max(0.0) } else { 0.0 };
        let max_size = safe_axis * DEVTOOLS_MAX_VIEWPORT_RATIO;
        let min_size = self.dock.min_size().min(max_size);
        let raw = if self.panel_size.is_finite() {
            self.panel_size
        } else {
            self.dock.default_size()
        };
        raw.clamp(min_size, max_size)
    }

    /// 为宿主应用计算顶层视口切分后的安全内容区矩形（供 `AppRuntime` 在布局宿主应用前调用）。
    ///
    /// * 当面板未打开或处于 `Undocked` 独立窗口模式时，返回完整视口 `(0, 0, vw, vh)`；
    /// * `Right`：宿主位于左侧，保证最小宽度 `DEVTOOLS_MIN_HOST_WIDTH.min(vw)`；
    /// * `Left`：宿主位于右侧，保证最小宽度 `DEVTOOLS_MIN_HOST_WIDTH.min(vw)`；
    /// * `Bottom`：宿主位于上方，保证最小高度 `DEVTOOLS_MIN_HOST_HEIGHT.min(vh)`。
    #[must_use]
    pub fn content_viewport(&self, full_viewport: Vec2) -> Rect {
        let vw = if full_viewport.x.is_finite() {
            full_viewport.x.max(0.0)
        } else {
            0.0
        };
        let vh = if full_viewport.y.is_finite() {
            full_viewport.y.max(0.0)
        } else {
            0.0
        };
        if !self.open || self.dock == DevToolsDockSide::Undocked {
            return Rect::new(0.0, 0.0, vw, vh);
        }
        let size = self.clamped_panel_size(Vec2::new(vw, vh));
        match self.dock {
            DevToolsDockSide::Right => {
                let host_w = (vw - size).max(DEVTOOLS_MIN_HOST_WIDTH.min(vw));
                Rect::new(0.0, 0.0, host_w, vh)
            }
            DevToolsDockSide::Left => {
                let host_w = (vw - size).max(DEVTOOLS_MIN_HOST_WIDTH.min(vw));
                let panel_w = (vw - host_w).max(0.0);
                Rect::new(panel_w, 0.0, host_w, vh)
            }
            DevToolsDockSide::Bottom => {
                let host_h = (vh - size).max(DEVTOOLS_MIN_HOST_HEIGHT.min(vh));
                Rect::new(0.0, 0.0, vw, host_h)
            }
            DevToolsDockSide::Undocked => Rect::new(0.0, 0.0, vw, vh),
        }
    }

    /// 计算当前 DevTools 面板在视口坐标系中的最终包围盒。
    ///
    /// * `Undocked`（在独立 DevTools 窗口内渲染时）：填满整窗 `(0.0, 0.0, vw, vh)`；
    /// * `Right` / `Left` / `Bottom`：从顶层全高/全宽切分（`y = 0.0` 起铺满，不再受旧 `top_inset` 压低）。
    #[must_use]
    pub fn panel_rect(&self, viewport: Vec2) -> Rect {
        let vw = if viewport.x.is_finite() {
            viewport.x.max(0.0)
        } else {
            0.0
        };
        let vh = if viewport.y.is_finite() {
            viewport.y.max(0.0)
        } else {
            0.0
        };
        if self.dock == DevToolsDockSide::Undocked {
            return Rect::new(0.0, 0.0, vw, vh);
        }
        let size = self.clamped_panel_size(Vec2::new(vw, vh));
        match self.dock {
            DevToolsDockSide::Right => {
                let host_w = (vw - size).max(DEVTOOLS_MIN_HOST_WIDTH.min(vw));
                let panel_w = (vw - host_w).max(0.0);
                Rect::new(host_w, 0.0, panel_w, vh)
            }
            DevToolsDockSide::Left => {
                let host_w = (vw - size).max(DEVTOOLS_MIN_HOST_WIDTH.min(vw));
                let panel_w = (vw - host_w).max(0.0);
                Rect::new(0.0, 0.0, panel_w, vh)
            }
            DevToolsDockSide::Bottom => {
                let host_h = (vh - size).max(DEVTOOLS_MIN_HOST_HEIGHT.min(vh));
                let panel_h = (vh - host_h).max(0.0);
                Rect::new(0.0, host_h, vw, panel_h)
            }
            DevToolsDockSide::Undocked => Rect::new(0.0, 0.0, vw, vh),
        }
    }

    /// 将当前停靠模式与记忆尺寸投影为通用 [`DockShellLayout`] 布局快照。
    #[must_use]
    pub fn dock_shell_layout(&self, viewport: Vec2) -> DockShellLayout {
        let mut shell = DockShellState::new(self.dock.into(), DEVTOOLS_PANEL_FOCUS_ID, ())
            .with_config(DockShellConfig {
                min_side_size: DEVTOOLS_MIN_RIGHT_WIDTH,
                min_bottom_size: DEVTOOLS_MIN_BOTTOM_HEIGHT,
                ..DockShellConfig::default()
            });
        shell.set_active_panel_size(self.panel_size);
        shell.compute_layout(viewport)
    }

    /// 构造树区滚动容器描述符（显式声明 [`ScrollPersistence::Ephemeral`]）。
    #[must_use]
    pub fn tree_scrollable_area(
        &self,
        id: u64,
        viewport: Rect,
        content_height: f32,
    ) -> ScrollableArea {
        ScrollableArea::vertical(
            id,
            viewport,
            content_height,
            self.tree_scroll_persistence.clone(),
        )
    }

    /// 构造详情区滚动容器描述符（显式声明 [`ScrollPersistence::Ephemeral`]）。
    #[must_use]
    pub fn detail_scrollable_area(
        &self,
        id: u64,
        viewport: Rect,
        content_height: f32,
    ) -> ScrollableArea {
        ScrollableArea::vertical(
            id,
            viewport,
            content_height,
            self.detail_scroll_persistence.clone(),
        )
    }

    /// 构造 Performance 主工作区滚动容器描述符（显式声明 [`ScrollPersistence::Ephemeral`]，ADR-0062）。
    #[must_use]
    pub fn perf_scrollable_area(
        &self,
        id: u64,
        viewport: Rect,
        content_height: f32,
    ) -> ScrollableArea {
        ScrollableArea::vertical(id, viewport, content_height, Self::SCROLL_PERSISTENCE)
    }

    /// 构造 Console 日志视口滚动容器描述符（显式声明 [`ScrollPersistence::Ephemeral`]，ADR-0062）。
    #[must_use]
    pub fn console_scrollable_area(
        &self,
        id: u64,
        viewport: Rect,
        content_height: f32,
    ) -> ScrollableArea {
        ScrollableArea::vertical(
            id,
            viewport,
            content_height,
            self.console_scroll_persistence.clone(),
        )
    }

    /// 只读访问 Elements 搜索关键词（零双写镜像）。
    #[must_use]
    pub fn search_query(&self) -> &str {
        self.search_edit.committed_text()
    }

    /// 只读访问 Styles 属性过滤词（零双写镜像）。
    #[must_use]
    pub fn style_filter(&self) -> &str {
        self.style_filter_edit.committed_text()
    }

    /// 只读访问 Console 日志搜索词（零双写镜像）。
    #[must_use]
    pub fn console_search_query(&self) -> &str {
        self.console_search_edit.committed_text()
    }

    /// 只读访问 VRAM 资源搜索词（零双写镜像）。
    #[must_use]
    pub fn vram_search_query(&self) -> &str {
        self.vram.search_query()
    }

    /// 按聚焦节点 ID 只读获取对应的无头 `TextEditState`。
    #[must_use]
    pub fn search_edit_for_focus(
        &self,
        focus_id: unbound_input::FocusId,
    ) -> Option<&TextEditState> {
        match focus_id {
            DEVTOOLS_SEARCH_FOCUS_ID => Some(&self.search_edit),
            DEVTOOLS_STYLE_FILTER_FOCUS_ID => Some(&self.style_filter_edit),
            DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID => Some(&self.console_search_edit),
            DEVTOOLS_VRAM_SEARCH_FOCUS_ID => Some(&self.vram.search_edit),
            DEVTOOLS_FRAME_SEARCH_FOCUS_ID => Some(&self.frame.search_edit),
            _ => None,
        }
    }

    /// 按聚焦节点 ID 可变获取对应的无头 `TextEditState`。
    pub fn search_edit_mut_for_focus(
        &mut self,
        focus_id: unbound_input::FocusId,
    ) -> Option<&mut TextEditState> {
        match focus_id {
            DEVTOOLS_SEARCH_FOCUS_ID => Some(&mut self.search_edit),
            DEVTOOLS_STYLE_FILTER_FOCUS_ID => Some(&mut self.style_filter_edit),
            DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID => Some(&mut self.console_search_edit),
            DEVTOOLS_VRAM_SEARCH_FOCUS_ID => Some(&mut self.vram.search_edit),
            DEVTOOLS_FRAME_SEARCH_FOCUS_ID => Some(&mut self.frame.search_edit),
            _ => None,
        }
    }

    /// 取消全部 5 个搜索/过滤框上可能残留的 IME 预编辑组合态。
    pub fn cancel_all_search_compositions(&mut self) -> bool {
        let mut cancelled = false;
        cancelled |= self.search_edit.cancel_composition();
        cancelled |= self.style_filter_edit.cancel_composition();
        cancelled |= self.console_search_edit.cancel_composition();
        cancelled |= self.vram.search_edit.cancel_composition();
        cancelled |= self.frame.search_edit.cancel_composition();
        cancelled
    }

    /// 预计算当前搜索词的小写形式（供批量过滤循环外仅分配一次）。
    #[must_use]
    pub fn console_search_query_lower(&self) -> Option<String> {
        let q = self.console_search_edit.committed_text().trim();
        if q.is_empty() {
            None
        } else {
            Some(q.to_ascii_lowercase())
        }
    }

    /// 使用调用方预处理后的搜索词判断单条控制台日志是否通过过滤条件（统一走 `SearchMatcher`，支持中英文、全拼、双拼与首字母）。
    #[must_use]
    pub fn console_matches_entry_with_query(
        &self,
        entry: &DevToolsConsoleEntry,
        query_lower: Option<&str>,
    ) -> bool {
        if (self.console_level_mask & entry.level.bit()) == 0 {
            return false;
        }
        if !self.console_source_filter.matches(entry.source) {
            return false;
        }
        let Some(query) = query_lower.map(str::trim).filter(|q| !q.is_empty()) else {
            return true;
        };
        let matcher = SearchMatcher::new();
        let fields = [
            SearchField::new(&entry.plain_text, 100),
            SearchField::new(&entry.target, 80),
        ];
        matcher.match_fields(&fields, query).is_some()
    }

    /// 判断单条控制台日志是否通过当前的级别、来源与搜索词过滤条件。
    #[must_use]
    pub fn console_matches_entry(&self, entry: &DevToolsConsoleEntry) -> bool {
        let q_lower = self.console_search_query_lower();
        self.console_matches_entry_with_query(entry, q_lower.as_deref())
    }

    /// 返回当前 Console 选中行的有序序列号区间 `(min_seq, max_seq)`。
    #[must_use]
    pub fn console_selected_seq_range(&self) -> Option<(u64, u64)> {
        match (
            self.console_selection_anchor_seq,
            self.console_selection_focus_seq,
        ) {
            (Some(a), Some(b)) => Some((a.min(b), a.max(b))),
            (Some(a), None) | (None, Some(a)) => Some((a, a)),
            (None, None) => None,
        }
    }

    /// 判断给定 Console 日志序列号当前是否处于选中态（兼容 `Shift` 连续区间与 `PrimaryMod+Click` 离散多选）。
    #[must_use]
    pub fn console_is_seq_selected(&self, seq: u64) -> bool {
        if !self.console_selected_seqs.is_empty() {
            return self.console_selected_seqs.contains(&seq);
        }
        self.console_selected_seq_range()
            .is_some_and(|(lo, hi)| seq >= lo && seq <= hi)
    }

    /// 返回当前是否存在任意 Console 选中行。
    #[must_use]
    pub fn console_has_selection(&self) -> bool {
        !self.console_selected_seqs.is_empty() || self.console_selected_seq_range().is_some()
    }

    /// `PrimaryMod+Click` 离散切换单条 Console 日志行的选中态。
    pub fn toggle_console_line_selection(&mut self, seq: u64) {
        if self.console_selected_seqs.is_empty() {
            if let Some((lo, hi)) = self.console_selected_seq_range() {
                for s in lo..=hi {
                    self.console_selected_seqs.insert(s);
                }
            }
        }
        if !self.console_selected_seqs.remove(&seq) {
            self.console_selected_seqs.insert(seq);
        }
        self.console_selection_focus_seq = Some(seq);
        if self.console_selection_anchor_seq.is_none() {
            self.console_selection_anchor_seq = Some(seq);
        }
        self.console_search_focused = false;
        self.panel_has_focus = true;
    }

    /// 将单条控制台日志格式化为纯文本复制行（剥离 ANSI 控制序列）。
    #[must_use]
    pub fn format_console_entry_plain(&self, entry: &DevToolsConsoleEntry) -> String {
        let mut line = String::new();
        if self.console_show_timestamps {
            let total_secs = entry.timestamp_ms / 1000;
            let mins = (total_secs / 60) % 60;
            let secs = total_secs % 60;
            let ms = entry.timestamp_ms % 1000;
            line.push_str(&format!("[{mins:02}:{secs:02}.{ms:03}] "));
        }
        line.push('[');
        line.push_str(entry.level.short_tag());
        line.push_str("][");
        line.push_str(entry.source.as_str());
        line.push(']');
        if !entry.target.is_empty() {
            line.push(' ');
            line.push_str(&entry.target);
            line.push(':');
        }
        line.push(' ');
        line.push_str(&entry.plain_text);
        line
    }

    /// 构造 VRAM 树/列表主区滚动容器描述符（显式声明 [`ScrollPersistence::Ephemeral`]，ADR-0062）。
    #[must_use]
    pub fn vram_list_scrollable_area(
        &self,
        id: u64,
        viewport: Rect,
        content_height: f32,
    ) -> ScrollableArea {
        ScrollableArea::vertical(
            id,
            viewport,
            content_height,
            self.vram.list_scroll_persistence.clone(),
        )
    }

    /// 构造 VRAM 底部属性卡滚动容器描述符（显式声明 [`ScrollPersistence::Ephemeral`]，ADR-0062）。
    #[must_use]
    pub fn vram_props_scrollable_area(
        &self,
        id: u64,
        viewport: Rect,
        content_height: f32,
    ) -> ScrollableArea {
        ScrollableArea::vertical(
            id,
            viewport,
            content_height,
            self.vram.props_scroll_persistence.clone(),
        )
    }

    /// 首次见到根节点时自动将其加入 `expanded_keys`，确保初始打开即展示顶层子树，
    /// 同时允许用户后续手动折叠而不被强制重新展开。
    pub fn sync_default_roots(&mut self, nodes: &[DevToolsNodeItem]) {
        for node in nodes {
            if node.parent_key.is_none() && self.initialized_roots.insert(node.key) {
                self.expanded_keys.insert(node.key);
            }
        }
    }

    /// 展开目标节点的所有祖先节点（用于 Pick 选中或违规跳转后保证目标行可见）。
    pub fn expand_ancestors_of(&mut self, target_key: u64, nodes: &[DevToolsNodeItem]) {
        let mut parent_map: FxHashMap<u64, Option<u64>> =
            FxHashMap::with_capacity_and_hasher(nodes.len(), Default::default());
        for node in nodes {
            parent_map.insert(node.key, node.parent_key);
        }
        let mut current = parent_map.get(&target_key).copied().flatten();
        let mut guard = 0usize;
        while let Some(parent) = current {
            if guard > nodes.len() {
                break;
            }
            guard += 1;
            self.expanded_keys.insert(parent);
            current = parent_map.get(&parent).copied().flatten();
        }
    }

    /// 判断节点在无搜索词的常规模式下当前是否处于展开状态。
    #[must_use]
    pub fn is_node_expanded(&self, node: &DevToolsNodeItem) -> bool {
        if self.expanded_keys.contains(&node.key) {
            return true;
        }
        node.parent_key.is_none()
            && !self.has_toggled_any
            && !self.initialized_roots.contains(&node.key)
            && self.expanded_keys.is_empty()
    }

    /// 计算当前应在 Elements 树区渲染的可见节点在 `nodes` 中的下标列表。
    ///
    /// * **无搜索词**：按 `expanded_keys` 决定子树展开/折叠（首次未初始化的根节点默认展开）；
    /// * **有搜索词**：按 `tag` / `label` / `display_name` / `semantic_id` / `#key` 执行忽略大小写
    ///   子串匹配，自动保留全部匹配节点及其祖先路径，且绝不修改 `expanded_keys`，清空搜索词后无损恢复。
    #[must_use]
    pub fn visible_tree_row_indices(&self, nodes: &[DevToolsNodeItem]) -> Vec<usize> {
        let trimmed = self.search_edit.committed_text().trim();
        if trimmed.is_empty() {
            return self.visible_indices_unfiltered(nodes);
        }
        visible_indices_filtered(nodes, trimmed)
    }

    /// 计算当前应在 Elements 树区渲染的可见节点行列表。
    #[must_use]
    pub fn visible_tree_rows<'a>(
        &self,
        nodes: &'a [DevToolsNodeItem],
    ) -> Vec<&'a DevToolsNodeItem> {
        self.visible_tree_row_indices(nodes)
            .into_iter()
            .map(|idx| &nodes[idx])
            .collect()
    }

    /// 返回直接命中当前搜索词的节点下标列表（不含仅为路径保留的祖先节点）。
    #[must_use]
    pub fn matching_node_indices(&self, nodes: &[DevToolsNodeItem]) -> Vec<usize> {
        let trimmed = self.search_edit.committed_text().trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let matcher = SearchMatcher::new();
        nodes
            .iter()
            .enumerate()
            .filter_map(|(idx, node)| node_matches_query(&matcher, node, trimmed).then_some(idx))
            .collect()
    }

    /// 同步搜索匹配计数与游标范围（建议在每帧快照更新或搜索词变化后调用）。
    pub fn sync_search_matches(&mut self, snapshot: &DevToolsSnapshot) {
        let matches = self.matching_node_indices(&snapshot.nodes);
        self.search_match_count = matches.len();
        if matches.is_empty() || self.search_match_index >= matches.len() {
            self.search_match_index = 0;
        }
    }

    /// 跳转并选中下一个搜索匹配项（循环回绕）；无匹配时返回 `false`。
    pub fn search_next_match(&mut self, snapshot: &DevToolsSnapshot) -> bool {
        let matches = self.matching_node_indices(&snapshot.nodes);
        self.search_match_count = matches.len();
        if matches.is_empty() {
            self.search_match_index = 0;
            return false;
        }
        let cur_idx = self.search_match_index.min(matches.len() - 1);
        let cur_key = snapshot.nodes[matches[cur_idx]].key;
        let next_idx = if self.selected_key == Some(cur_key) {
            (cur_idx + 1) % matches.len()
        } else {
            cur_idx
        };
        self.search_match_index = next_idx;
        let target_key = snapshot.nodes[matches[next_idx]].key;
        self.selected_key = Some(target_key);
        self.pick_mode = DevToolsPickMode::Off;
        self.expand_ancestors_of(target_key, &snapshot.nodes);
        true
    }

    /// 跳转并选中上一个搜索匹配项（循环回绕）；无匹配时返回 `false`。
    pub fn search_prev_match(&mut self, snapshot: &DevToolsSnapshot) -> bool {
        let matches = self.matching_node_indices(&snapshot.nodes);
        self.search_match_count = matches.len();
        if matches.is_empty() {
            self.search_match_index = 0;
            return false;
        }
        let cur_idx = self.search_match_index.min(matches.len() - 1);
        let cur_key = snapshot.nodes[matches[cur_idx]].key;
        let prev_idx = if self.selected_key == Some(cur_key) {
            if cur_idx == 0 {
                matches.len() - 1
            } else {
                cur_idx - 1
            }
        } else {
            matches.len() - 1
        };
        self.search_match_index = prev_idx;
        let target_key = snapshot.nodes[matches[prev_idx]].key;
        self.selected_key = Some(target_key);
        self.pick_mode = DevToolsPickMode::Off;
        self.expand_ancestors_of(target_key, &snapshot.nodes);
        true
    }

    /// 清空搜索过滤词、重置匹配游标与计数，并将树区滚动归零。
    pub fn clear_search(&mut self) {
        self.search_edit.set_text("");
        self.search_match_index = 0;
        self.search_match_count = 0;
        self.tree_scroll.set_offset_unclamped(Vec2::ZERO);
    }

    /// Elements 树键盘向上导航（选中上一可见行）。
    pub fn navigate_tree_up(&mut self, snapshot: &DevToolsSnapshot) -> bool {
        let visible = self.visible_tree_row_indices(&snapshot.nodes);
        if visible.is_empty() {
            return false;
        }
        let pos = self.selected_key.and_then(|key| {
            visible
                .iter()
                .position(|&idx| snapshot.nodes[idx].key == key)
        });
        match pos {
            Some(0) => false,
            Some(p) => {
                self.selected_key = Some(snapshot.nodes[visible[p - 1]].key);
                self.pick_mode = DevToolsPickMode::Off;
                true
            }
            None => {
                self.selected_key = Some(snapshot.nodes[visible[0]].key);
                self.pick_mode = DevToolsPickMode::Off;
                true
            }
        }
    }

    /// Elements 树键盘向下导航（选中下一可见行）。
    pub fn navigate_tree_down(&mut self, snapshot: &DevToolsSnapshot) -> bool {
        let visible = self.visible_tree_row_indices(&snapshot.nodes);
        if visible.is_empty() {
            return false;
        }
        let pos = self.selected_key.and_then(|key| {
            visible
                .iter()
                .position(|&idx| snapshot.nodes[idx].key == key)
        });
        match pos {
            Some(p) if p + 1 < visible.len() => {
                self.selected_key = Some(snapshot.nodes[visible[p + 1]].key);
                self.pick_mode = DevToolsPickMode::Off;
                true
            }
            Some(_) => false,
            None => {
                self.selected_key = Some(snapshot.nodes[visible[0]].key);
                self.pick_mode = DevToolsPickMode::Off;
                true
            }
        }
    }

    /// Elements 树键盘向右导航：若当前节点折叠则展开；若已展开则移至首个子节点。
    pub fn navigate_tree_right(&mut self, snapshot: &DevToolsSnapshot) -> bool {
        let Some(selected_key) = self.selected_key else {
            return self.navigate_tree_down(snapshot);
        };
        let Some(node_idx) = snapshot.nodes.iter().position(|n| n.key == selected_key) else {
            return false;
        };
        let node = &snapshot.nodes[node_idx];
        if !node.has_children {
            return false;
        }
        let search_active = !self.search_edit.committed_text().trim().is_empty();
        if !search_active && !self.is_node_expanded(node) {
            self.has_toggled_any = true;
            self.initialized_roots.insert(node.key);
            self.expanded_keys.insert(node.key);
            return true;
        }
        // 已展开：移动到当前节点的第一个可见直接子节点。
        let visible = self.visible_tree_row_indices(&snapshot.nodes);
        if let Some(pos) = visible
            .iter()
            .position(|&idx| snapshot.nodes[idx].key == selected_key)
        {
            if let Some(&next_idx) = visible.get(pos + 1) {
                let next_node = &snapshot.nodes[next_idx];
                if next_node.parent_key == Some(selected_key) || next_node.depth > node.depth {
                    self.selected_key = Some(next_node.key);
                    self.pick_mode = DevToolsPickMode::Off;
                    return true;
                }
            }
        }
        false
    }

    /// Elements 树键盘向左导航：若当前节点已展开且有子节点则折叠；否则跳至父节点。
    pub fn navigate_tree_left(&mut self, snapshot: &DevToolsSnapshot) -> bool {
        let Some(selected_key) = self.selected_key else {
            return false;
        };
        let Some(node_idx) = snapshot.nodes.iter().position(|n| n.key == selected_key) else {
            return false;
        };
        let node = &snapshot.nodes[node_idx];
        let search_active = !self.search_edit.committed_text().trim().is_empty();
        if !search_active && node.has_children && self.is_node_expanded(node) {
            self.has_toggled_any = true;
            self.initialized_roots.insert(node.key);
            self.expanded_keys.remove(&node.key);
            return true;
        }
        if let Some(parent_key) = node.parent_key {
            self.selected_key = Some(parent_key);
            self.pick_mode = DevToolsPickMode::Off;
            return true;
        }
        false
    }

    /// Elements 树键盘 `Home` 跳转（选中首条可见行）。
    pub fn navigate_tree_home(&mut self, snapshot: &DevToolsSnapshot) -> bool {
        let visible = self.visible_tree_row_indices(&snapshot.nodes);
        let Some(&first_idx) = visible.first() else {
            return false;
        };
        let target_key = snapshot.nodes[first_idx].key;
        if self.selected_key == Some(target_key) {
            return false;
        }
        self.selected_key = Some(target_key);
        self.pick_mode = DevToolsPickMode::Off;
        true
    }

    /// Elements 树键盘 `End` 跳转（选中末条可见行）。
    pub fn navigate_tree_end(&mut self, snapshot: &DevToolsSnapshot) -> bool {
        let visible = self.visible_tree_row_indices(&snapshot.nodes);
        let Some(&last_idx) = visible.last() else {
            return false;
        };
        let target_key = snapshot.nodes[last_idx].key;
        if self.selected_key == Some(target_key) {
            return false;
        }
        self.selected_key = Some(target_key);
        self.pick_mode = DevToolsPickMode::Off;
        true
    }

    /// Elements 树键盘 `PageUp` 翻页跳转（向上跨越 `page_rows` 行并钳制至首行）。
    pub fn navigate_tree_page_up(&mut self, snapshot: &DevToolsSnapshot, page_rows: usize) -> bool {
        let visible = self.visible_tree_row_indices(&snapshot.nodes);
        if visible.is_empty() {
            return false;
        }
        let step = page_rows.max(1);
        let cur = self
            .selected_key
            .and_then(|key| {
                visible
                    .iter()
                    .position(|&idx| snapshot.nodes[idx].key == key)
            })
            .unwrap_or(0);
        let next = cur.saturating_sub(step);
        let target_key = snapshot.nodes[visible[next]].key;
        if self.selected_key == Some(target_key) {
            return false;
        }
        self.selected_key = Some(target_key);
        self.pick_mode = DevToolsPickMode::Off;
        true
    }

    /// Elements 树键盘 `PageDown` 翻页跳转（向下跨越 `page_rows` 行并钳制至末行）。
    pub fn navigate_tree_page_down(
        &mut self,
        snapshot: &DevToolsSnapshot,
        page_rows: usize,
    ) -> bool {
        let visible = self.visible_tree_row_indices(&snapshot.nodes);
        if visible.is_empty() {
            return false;
        }
        let step = page_rows.max(1);
        let cur = self
            .selected_key
            .and_then(|key| {
                visible
                    .iter()
                    .position(|&idx| snapshot.nodes[idx].key == key)
            })
            .unwrap_or(0);
        let next = (cur + step).min(visible.len() - 1);
        let target_key = snapshot.nodes[visible[next]].key;
        if self.selected_key == Some(target_key) {
            return false;
        }
        self.selected_key = Some(target_key);
        self.pick_mode = DevToolsPickMode::Off;
        true
    }

    /// 布局后 `BringIntoView`：确保当前选中的 Elements 树行滚动进入树区可见视口。
    pub fn ensure_selected_tree_visible(
        &mut self,
        snapshot: &DevToolsSnapshot,
        viewport_height: f32,
    ) {
        if viewport_height <= 1.0 {
            return;
        }
        let Some(selected_key) = self.selected_key else {
            return;
        };
        let visible = self.visible_tree_row_indices(&snapshot.nodes);
        let Some(row_pos) = visible
            .iter()
            .position(|&idx| snapshot.nodes[idx].key == selected_key)
        else {
            return;
        };
        let row_top = row_pos as f32 * DEVTOOLS_TREE_ROW_HEIGHT;
        let row_bottom = row_top + DEVTOOLS_TREE_ROW_HEIGHT;
        let scroll_y = self.tree_scroll.offset().y;
        let content_h = visible.len() as f32 * DEVTOOLS_TREE_ROW_HEIGHT + 8.0;
        let max_scroll = (content_h - viewport_height).max(0.0);
        let next_y = if row_top < scroll_y {
            row_top
        } else if row_bottom > scroll_y + viewport_height {
            row_bottom - viewport_height
        } else {
            scroll_y
        }
        .clamp(0.0, max_scroll);
        if (next_y - scroll_y).abs() > 0.5 {
            self.tree_scroll
                .set_offset_unclamped(Vec2::new(0.0, next_y));
        }
    }

    /// 切换当前选中节点的实时隐藏覆写（对应 Chrome DevTools `H` 键）；未选中节点返回 `false`。
    pub fn toggle_hide_selected(&mut self) -> bool {
        let Some(key) = self.selected_key else {
            return false;
        };
        self.toggle_hide_node(key);
        true
    }

    /// 切换指定节点的实时隐藏覆写，返回切换后是否处于隐藏状态。
    pub fn toggle_hide_node(&mut self, key: u64) -> bool {
        if self.hidden_nodes.remove(&key) {
            false
        } else {
            self.hidden_nodes.insert(key);
            true
        }
    }

    /// 判断指定节点是否处于实时隐藏覆写状态。
    #[must_use]
    pub fn is_node_hidden(&self, key: u64) -> bool {
        self.hidden_nodes.contains(&key)
    }

    /// 切换指定节点的某个强制伪状态覆写，返回切换后的布尔值；全部关闭时自动清理哈希表条目。
    pub fn toggle_forced_state(&mut self, key: u64, kind: PseudoStateKind) -> bool {
        let entry = self.forced_states.entry(key).or_default();
        let next = entry.toggle(kind);
        if !entry.any() {
            self.forced_states.remove(&key);
        }
        next
    }

    /// 读取指定节点的强制伪状态覆写（无覆写时返回全 `false` 默认值）。
    #[must_use]
    pub fn forced_state_for(&self, key: u64) -> ForcedPseudoStates {
        self.forced_states.get(&key).copied().unwrap_or_default()
    }

    /// 判断指定节点是否存在任意显隐或伪状态实时覆写。
    #[must_use]
    pub fn has_any_override_for(&self, key: u64) -> bool {
        self.hidden_nodes.contains(&key)
            || self
                .forced_states
                .get(&key)
                .is_some_and(ForcedPseudoStates::any)
    }

    /// 判断全局是否存在任意实时调试覆写。
    #[must_use]
    pub fn has_any_overrides(&self) -> bool {
        !self.hidden_nodes.is_empty() || self.forced_states.values().any(ForcedPseudoStates::any)
    }

    /// 一键清除全部实时节点隐藏覆写与强制伪状态覆写（保留撤销快照，BG-07）。
    pub fn clear_all_overrides(&mut self) {
        if self.has_any_overrides() {
            self.last_cleared_overrides =
                Some((self.hidden_nodes.clone(), self.forced_states.clone()));
        }
        self.hidden_nodes.clear();
        self.forced_states.clear();
    }

    /// 撤销最近一次「清除全部覆写」（BG-07）。返回是否实际恢复了快照。
    pub fn undo_clear_overrides(&mut self) -> bool {
        if let Some((hidden, forced)) = self.last_cleared_overrides.take() {
            self.hidden_nodes = hidden;
            self.forced_states = forced;
            true
        } else {
            false
        }
    }

    /// 记录一帧性能统计样本至 120 帧环形历史缓冲。
    pub fn record_perf_frame(
        &mut self,
        frame_ms: f32,
        layout_us: u64,
        render_us: u64,
        hit_region_count: usize,
        glyph_count: usize,
    ) {
        self.perf_stats.record_frame(
            frame_ms,
            layout_us,
            render_us,
            hit_region_count,
            glyph_count,
        );
    }

    /// 从 [`unbound_widgets::PerformanceSnapshot`] 单一事实源投影同步 DevTools 性能统计。
    pub fn sync_perf_from_snapshot(
        &mut self,
        snapshot: &unbound_widgets::PerformanceSnapshot,
        layout_us: u64,
        render_us: u64,
        hit_region_count: usize,
        glyph_count: usize,
    ) {
        self.perf_stats.sync_from_snapshot(
            snapshot,
            layout_us,
            render_us,
            hit_region_count,
            glyph_count,
        );
    }

    /// 按当前 `event_filter` 返回匹配的事件原始下标列表。
    #[must_use]
    pub fn filtered_event_indices(&self, events: &[EventTraceEntry]) -> Vec<usize> {
        events
            .iter()
            .enumerate()
            .filter_map(|(idx, entry)| {
                self.event_filter
                    .matches_event_kind(&entry.event_kind)
                    .then_some(idx)
            })
            .collect()
    }

    /// 执行一条 [`DevToolsAction`] 状态跃迁。
    pub fn apply_action(&mut self, action: DevToolsAction, viewport: Vec2) {
        match action {
            DevToolsAction::TogglePick => {
                self.pick_mode = if self.pick_mode == DevToolsPickMode::Element {
                    DevToolsPickMode::Off
                } else {
                    DevToolsPickMode::Element
                };
                self.dock_menu_open = false;
                self.target_menu_open = false;
            }
            DevToolsAction::ToggleExplodedView => {
                self.exploded_view_active = !self.exploded_view_active;
                self.dock_menu_open = false;
                self.target_menu_open = false;
                self.close_context_menu();
            }
            DevToolsAction::ToggleInspectInterceptMode => {
                self.inspect_intercept_mode = !self.inspect_intercept_mode;
                self.pick_mode = if self.inspect_intercept_mode {
                    DevToolsPickMode::Element
                } else {
                    DevToolsPickMode::Off
                };
                self.dock_menu_open = false;
                self.target_menu_open = false;
                self.close_context_menu();
            }
            DevToolsAction::ToggleDock => {
                self.dock = self.dock.toggled();
                self.panel_size = self.dock.default_size();
                if self.dock.is_docked() {
                    self.panel_size = self.clamped_panel_size(viewport);
                }
                self.dock_menu_open = false;
            }
            DevToolsAction::SetDockSide(side) => {
                let changed = self.dock != side;
                self.dock = side;
                if changed && side.is_docked() {
                    self.panel_size = side.default_size();
                    self.panel_size = self.clamped_panel_size(viewport);
                }
                self.dock_menu_open = false;
                self.target_menu_open = false;
                self.panel_add_menu_open = false;
            }
            DevToolsAction::ToggleDockMenu => {
                self.dock_menu_open = !self.dock_menu_open;
                if self.dock_menu_open {
                    self.target_menu_open = false;
                    self.panel_add_menu_open = false;
                    self.close_context_menu();
                    self.vram.category_dropdown_open = false;
                    self.vram.sort_dropdown_open = false;
                    self.vram.channel_dropdown_open = false;
                }
            }
            DevToolsAction::ToggleTargetMenu => {
                self.target_menu_open = !self.target_menu_open;
                if self.target_menu_open {
                    self.dock_menu_open = false;
                    self.panel_add_menu_open = false;
                    self.close_context_menu();
                    self.vram.category_dropdown_open = false;
                    self.vram.sort_dropdown_open = false;
                    self.vram.channel_dropdown_open = false;
                }
            }
            DevToolsAction::SelectTargetWindow(window_id) => {
                self.selected_target_window = Some(window_id);
                self.target_menu_open = false;
                self.panel_add_menu_open = false;
                self.selected_key = None;
                self.hovered_tree_key = None;
                self.hovered_key = None;
                self.clear_text_selection();
            }
            DevToolsAction::ToggleBoxModel => {
                self.show_box_model = !self.show_box_model;
            }
            DevToolsAction::ToggleViolations => {
                self.show_violations = !self.show_violations;
            }
            DevToolsAction::ToggleLayoutBounds => {
                self.show_layout_bounds = !self.show_layout_bounds;
            }
            DevToolsAction::ToggleHitRegions => {
                self.show_hit_regions = !self.show_hit_regions;
            }
            DevToolsAction::Close => {
                self.open = false;
                self.panel_add_menu_open = false;
                self.pick_mode = DevToolsPickMode::Off;
                self.search_focused = false;
                self.style_filter_focused = false;
                self.console_search_focused = false;
                self.clear_splitter_drags();
                self.dock_menu_open = false;
                self.target_menu_open = false;
                self.hovered_tree_key = None;
                self.hovered_key = None;
                self.text_selection = None;
                self.last_span_click = None;
                self.panel_has_focus = false;
                self.close_context_menu();
            }
            DevToolsAction::SelectNode(key) => {
                self.selected_key = Some(key);
                self.pick_mode = DevToolsPickMode::Off;
            }
            DevToolsAction::HoverNode(key) => {
                self.hovered_tree_key = key;
            }
            DevToolsAction::ToggleExpand(key) => {
                self.has_toggled_any = true;
                self.initialized_roots.insert(key);
                if !self.expanded_keys.remove(&key) {
                    self.expanded_keys.insert(key);
                }
            }
            DevToolsAction::SelectTab(tab) => {
                self.active_tab = tab;
                self.detail_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::FocusSearch(focused) => {
                self.search_focused = focused;
                if focused {
                    self.style_filter_focused = false;
                }
            }
            DevToolsAction::SetSearchQuery(query) => {
                self.search_edit.set_text(query);
                self.search_match_index = 0;
                self.tree_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::SearchNext | DevToolsAction::SearchPrev => {}
            DevToolsAction::ClearSearch => {
                self.clear_search();
            }
            DevToolsAction::ToggleHideNode(key) => {
                self.toggle_hide_node(key);
            }
            DevToolsAction::ToggleForceStateBar => {
                self.show_force_state_bar = !self.show_force_state_bar;
            }
            DevToolsAction::ToggleForcedPseudoState(key, kind) => {
                self.toggle_forced_state(key, kind);
            }
            DevToolsAction::ClearAllOverrides => {
                self.clear_all_overrides();
            }
            DevToolsAction::FocusStyleFilter(focused) => {
                self.style_filter_focused = focused;
                if focused {
                    self.search_focused = false;
                }
            }
            DevToolsAction::SetStyleFilter(filter) => {
                self.style_filter_edit.set_text(filter);
                self.detail_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::ClearStyleFilter => {
                self.style_filter_edit.set_text("");
                self.detail_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::UndoClearOverrides => {
                let _ = self.undo_clear_overrides();
            }
            DevToolsAction::PerfClearData => {
                self.perf_stats = DevToolsPerfStats::default();
                self.perf_scroll_y = 0.0;
                self.selected_capture_pass = None;
                self.selected_capture_primitive = None;
            }
            DevToolsAction::PerfResetZoom => {
                self.perf_zoom = 1.0;
                self.perf_scroll_y = 0.0;
            }
            DevToolsAction::ConsoleRestoreAllLevels => {
                self.console_level_mask = ConsoleLevel::MASK_ALL;
            }
            DevToolsAction::UndoClearConsole => {
                // 日志快照由宿主 ConsoleLogStore 维护并在 devtools_host.rs 中执行恢复。
            }
            DevToolsAction::FrameDeleteCapture(capture_id) => {
                if self.frame.selected_capture_id == Some(capture_id) {
                    self.frame.selected_capture_id = None;
                    self.frame.selected_event_id = None;
                    self.frame.selected_rt_snapshot = None;
                    self.frame.selected_pixel = None;
                    self.frame.texture.crosshair_pixel = None;
                }
            }
            DevToolsAction::FrameClearHistory => {
                self.frame.selected_capture_id = None;
                self.frame.selected_event_id = None;
                self.frame.selected_rt_snapshot = None;
                self.frame.selected_pixel = None;
                self.frame.texture.crosshair_pixel = None;
                self.frame.history_dropdown_open = false;
                self.frame.events_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::UndoFrameClearHistory => {
                // 抓帧历史快照由宿主 RenderCaptureStore 维护并在 devtools_host.rs 中执行恢复。
            }
            DevToolsAction::FrameTexHdrReset => {
                self.frame.texture.exposure_ev = 0.0;
                self.frame.texture.gamma = 2.2;
            }
            DevToolsAction::FrameTexSetHdrToneMap(op) => {
                self.frame.texture.hdr_enabled = op != unbound_gpu::HdrToneMapOp::Linear;
                self.frame.texture.tone_map = op;
            }
            DevToolsAction::VramClearSelection => {
                self.vram.selection = None;
                self.vram.hovered_sub_item = None;
                self.vram.fit_mode = true;
                self.vram.pan = Vec2::ZERO;
                self.vram.props_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::ToggleEventsPaused => {
                self.events_paused = !self.events_paused;
            }
            DevToolsAction::ClearEvents => {
                self.expanded_event_index = None;
            }
            DevToolsAction::SetEventFilter(filter) => {
                self.event_filter = filter;
                self.expanded_event_index = None;
                self.detail_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::ToggleEventExpanded(idx) => {
                if self.expanded_event_index == Some(idx) {
                    self.expanded_event_index = None;
                } else {
                    self.expanded_event_index = Some(idx);
                }
            }
            DevToolsAction::JumpToEventTarget(node_key) => {
                self.selected_key = Some(node_key);
                self.pick_mode = DevToolsPickMode::Off;
            }
            DevToolsAction::CopySourceLoc
            | DevToolsAction::CopySummary
            | DevToolsAction::CopySelectedScreenshot => {}
            DevToolsAction::JumpToViolation(node_key) => {
                self.selected_key = Some(node_key);
                self.pick_mode = DevToolsPickMode::Off;
            }
            DevToolsAction::ResizeDelta(delta) => {
                if delta.is_finite() && self.dock.is_docked() {
                    self.panel_size += delta;
                    self.panel_size = self.clamped_panel_size(viewport);
                }
            }
            DevToolsAction::SelectPanel(panel) => {
                if self.active_panel != panel {
                    self.snap_all_tree_animations();
                }
                self.ensure_panel_open(panel);
                self.active_panel = panel;
                self.dock_menu_open = false;
                self.target_menu_open = false;
                self.panel_add_menu_open = false;
                self.search_focused = false;
                self.style_filter_focused = false;
                self.console_search_focused = false;
                self.clear_text_selection();
                self.frame.search_focused = false;
                self.frame.history_dropdown_open = false;
                self.frame.texture.channel_dropdown_open = false;
                let keep_pick = (panel == DevToolsPanel::Elements
                    && self.pick_mode == DevToolsPickMode::Element)
                    || (panel == DevToolsPanel::Frame && self.pick_mode == DevToolsPickMode::Pixel);
                if !keep_pick {
                    self.pick_mode = DevToolsPickMode::Off;
                }
                self.sync_panel_tabs_state();
            }
            DevToolsAction::ClosePanel(panel) => {
                let _ = self.close_panel(panel);
            }
            DevToolsAction::TogglePanelAddMenu => {
                self.panel_add_menu_open = !self.panel_add_menu_open;
                if self.panel_add_menu_open {
                    self.dock_menu_open = false;
                    self.target_menu_open = false;
                    self.close_context_menu();
                    self.vram.category_dropdown_open = false;
                    self.vram.sort_dropdown_open = false;
                    self.vram.channel_dropdown_open = false;
                    self.frame.history_dropdown_open = false;
                    self.frame.texture.channel_dropdown_open = false;
                }
            }
            DevToolsAction::ClosePanelAddMenu => {
                self.panel_add_menu_open = false;
            }
            DevToolsAction::TogglePanelVisible(panel) => {
                let panels = self.normalized_open_panels();
                if panels.contains(&panel) {
                    if panels.len() > 1 {
                        let _ = self.close_panel(panel);
                    }
                    self.panel_add_menu_open = false;
                } else {
                    self.open_panels = panels;
                    self.ensure_panel_open(panel);
                    if self.active_panel != panel {
                        self.snap_all_tree_animations();
                    }
                    self.active_panel = panel;
                    self.dock_menu_open = false;
                    self.target_menu_open = false;
                    self.panel_add_menu_open = false;
                    self.search_focused = false;
                    self.style_filter_focused = false;
                    self.console_search_focused = false;
                    self.clear_text_selection();
                    self.frame.search_focused = false;
                    self.frame.history_dropdown_open = false;
                    self.frame.texture.channel_dropdown_open = false;
                    self.sync_panel_tabs_state();
                }
            }
            DevToolsAction::SelectPerfSubView(view) => {
                self.active_perf_view = view;
                self.perf_scroll_y = 0.0;
            }
            DevToolsAction::TriggerFrameCapture => {
                self.ensure_panel_open(DevToolsPanel::Frame);
                self.active_panel = DevToolsPanel::Frame;
                self.dock_menu_open = false;
                self.target_menu_open = false;
                self.panel_add_menu_open = false;
                self.pick_mode = DevToolsPickMode::Off;
                self.sync_panel_tabs_state();
            }
            DevToolsAction::TogglePerfRecording | DevToolsAction::RefreshTlsfTopology => {}
            DevToolsAction::SelectCapturedPass(idx) => {
                if self.selected_capture_pass == Some(idx) {
                    self.selected_capture_pass = None;
                } else {
                    self.selected_capture_pass = Some(idx);
                }
                self.selected_capture_primitive = None;
            }
            DevToolsAction::SelectCapturedPrimitive(prim_idx) => {
                self.selected_capture_primitive = Some(prim_idx);
            }
            DevToolsAction::JumpToElementByKey(node_key) => {
                self.ensure_panel_open(DevToolsPanel::Elements);
                self.active_panel = DevToolsPanel::Elements;
                self.selected_key = Some(node_key);
                self.pick_mode = DevToolsPickMode::Off;
                self.dock_menu_open = false;
                self.target_menu_open = false;
                self.panel_add_menu_open = false;
                self.sync_panel_tabs_state();
            }
            DevToolsAction::ClearConsole => {
                self.console_scroll.set_offset_unclamped(Vec2::ZERO);
                self.console_selection_anchor_seq = None;
                self.console_selection_focus_seq = None;
                self.console_selected_seqs.clear();
            }
            DevToolsAction::ToggleConsoleFollowTail => {
                self.console_follow_tail = !self.console_follow_tail;
            }
            DevToolsAction::ToggleConsoleWrap => {
                self.console_wrap_lines = !self.console_wrap_lines;
            }
            DevToolsAction::ToggleConsoleTimestamps => {
                self.console_show_timestamps = !self.console_show_timestamps;
            }
            DevToolsAction::ToggleConsoleLevel(level) => {
                self.console_level_mask ^= level.bit();
            }
            DevToolsAction::SetConsoleLevelMask(mask) => {
                self.console_level_mask = mask & ConsoleLevel::MASK_ALL;
            }
            DevToolsAction::SetConsoleSourceFilter(filter) => {
                self.console_source_filter = filter;
            }
            DevToolsAction::FocusConsoleSearch(focused) => {
                self.console_search_focused = focused;
                if focused {
                    self.search_focused = false;
                    self.style_filter_focused = false;
                    self.panel_has_focus = true;
                }
            }
            DevToolsAction::SetConsoleSearchQuery(query) => {
                self.console_search_edit.set_text(query);
            }
            DevToolsAction::ClearConsoleSearch => {
                self.console_search_edit.set_text("");
            }
            DevToolsAction::SelectConsoleLine { seq, extend } => {
                self.console_selected_seqs.clear();
                if extend {
                    if self.console_selection_anchor_seq.is_none() {
                        self.console_selection_anchor_seq = Some(seq);
                    }
                    self.console_selection_focus_seq = Some(seq);
                } else {
                    self.console_selection_anchor_seq = Some(seq);
                    self.console_selection_focus_seq = Some(seq);
                }
                self.console_search_focused = false;
                self.panel_has_focus = true;
            }
            DevToolsAction::ToggleConsoleLineSelection(seq) => {
                self.toggle_console_line_selection(seq);
            }
            DevToolsAction::ToggleShortcutsOverlay => {
                self.shortcuts_overlay_open = !self.shortcuts_overlay_open;
                if self.shortcuts_overlay_open {
                    self.close_context_menu();
                    self.dock_menu_open = false;
                    self.target_menu_open = false;
                }
            }
            DevToolsAction::CloseShortcutsOverlay => {
                self.shortcuts_overlay_open = false;
            }
            DevToolsAction::CopyConsoleSelection | DevToolsAction::CopyConsoleAll => {}
            DevToolsAction::OpenVramInspector {
                focus_category,
                focus_resource_id,
            } => {
                self.ensure_panel_open(DevToolsPanel::Vram);
                self.active_panel = DevToolsPanel::Vram;
                self.pick_mode = DevToolsPickMode::Off;
                self.dock_menu_open = false;
                self.panel_add_menu_open = false;
                self.sync_panel_tabs_state();
                self.target_menu_open = false;
                self.search_focused = false;
                self.style_filter_focused = false;
                self.frame.search_focused = false;
                self.clear_text_selection();
                if let Some(cat) = focus_category {
                    self.vram.category_filter = Some(cat);
                    self.vram.expanded_categories.insert(cat);
                    self.vram.initialized_categories.insert(cat);
                }
                if let Some(res_id) = focus_resource_id {
                    self.vram.selection = Some(VramSelection::Resource(res_id));
                }
            }
            DevToolsAction::LocateNodeInFrame(node_key) => {
                self.selected_key = Some(node_key);
                self.active_panel = DevToolsPanel::Frame;
                self.frame.active_tab = FrameInspectorTab::Pipeline;
                self.pick_mode = DevToolsPickMode::Off;
                self.dock_menu_open = false;
                self.target_menu_open = false;
                self.context_menu.open = false;
            }
            DevToolsAction::SetPickMode(mode) => {
                self.pick_mode = mode;
                self.dock_menu_open = false;
                self.target_menu_open = false;
            }
            DevToolsAction::TogglePixelPick => {
                if self.pick_mode == DevToolsPickMode::Pixel {
                    self.pick_mode = DevToolsPickMode::Off;
                } else {
                    self.pick_mode = DevToolsPickMode::Pixel;
                    self.active_panel = DevToolsPanel::Frame;
                }
                self.dock_menu_open = false;
                self.target_menu_open = false;
            }
            DevToolsAction::FrameTriggerCapture(_) | DevToolsAction::FrameExportPng => {
                self.frame.history_dropdown_open = false;
            }
            DevToolsAction::FrameSelectCapture(capture_id) => {
                self.frame.selected_capture_id = Some(capture_id);
                self.frame.selected_event_id = None;
                self.frame.selected_rt_snapshot = None;
                self.frame.history_dropdown_open = false;
                self.frame.events_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::FrameToggleHistoryDropdown => {
                self.frame.history_dropdown_open = !self.frame.history_dropdown_open;
                self.frame.texture.channel_dropdown_open = false;
                self.dock_menu_open = false;
                self.target_menu_open = false;
            }
            DevToolsAction::FrameSelectEvent(event_id) => {
                self.frame.selected_event_id = Some(event_id);
                self.frame.selected_rt_snapshot = None;
                self.frame.inspector_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::FrameToggleEventExpand(event_id) => {
                if !self.frame.collapsed_event_ids.remove(&event_id) {
                    self.frame.collapsed_event_ids.insert(event_id);
                }
            }
            DevToolsAction::FrameSelectInspectorTab(tab) => {
                self.frame.active_tab = tab;
                // BG-01: 宽窄检视维度双向映射同步，跨 640px 断点缩放保持同一维度。
                self.frame.narrow_drawer_tab = match tab {
                    FrameInspectorTab::Pipeline => FrameNarrowDrawerTab::Pipeline,
                    FrameInspectorTab::Resources => FrameNarrowDrawerTab::Resources,
                    FrameInspectorTab::Pixel => FrameNarrowDrawerTab::Pixel,
                };
                self.frame.inspector_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::FrameSelectNarrowTab(tab) => {
                self.frame.narrow_drawer_tab = tab;
                // BG-01: 窄屏切换检视维度同步回宽屏页签（Events 保持既有 active_tab）。
                match tab {
                    FrameNarrowDrawerTab::Pipeline => {
                        self.frame.active_tab = FrameInspectorTab::Pipeline;
                    }
                    FrameNarrowDrawerTab::Resources => {
                        self.frame.active_tab = FrameInspectorTab::Resources;
                    }
                    FrameNarrowDrawerTab::Pixel => {
                        self.frame.active_tab = FrameInspectorTab::Pixel;
                    }
                    FrameNarrowDrawerTab::Events => {}
                }
                self.frame.inspector_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::FrameSelectRtSnapshot(idx) => {
                self.frame.selected_rt_snapshot = Some(idx);
            }
            DevToolsAction::FrameFocusSearch(focused) => {
                self.frame.search_focused = focused;
                if focused {
                    self.search_focused = false;
                    self.style_filter_focused = false;
                    self.console_search_focused = false;
                    self.vram.search_focused = false;
                    self.panel_has_focus = true;
                }
            }
            DevToolsAction::FrameSetSearchQuery(query) => {
                self.frame.search_edit.set_text(query.clone());
                self.frame.search_query = query;
                self.frame.events_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::FrameClearSearch => {
                self.frame.search_edit.set_text("");
                self.frame.search_query.clear();
                self.frame.events_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::FrameSelectPixel(pixel) => {
                self.frame.selected_pixel = Some(pixel);
                self.frame.texture.crosshair_pixel = Some(pixel);
                self.frame.texture.show_crosshair = true;
                self.frame.active_tab = FrameInspectorTab::Pixel;
                self.frame.narrow_drawer_tab = FrameNarrowDrawerTab::Pixel;
                if self.pick_mode == DevToolsPickMode::Pixel {
                    self.pick_mode = DevToolsPickMode::Off;
                }
            }
            DevToolsAction::FrameClearPixel => {
                self.frame.selected_pixel = None;
                self.frame.texture.crosshair_pixel = None;
            }
            DevToolsAction::FrameSetLeftSplitRatio(ratio) => {
                if ratio.is_finite() {
                    self.frame.left_split_ratio = ratio.clamp(0.18, 0.45);
                }
            }
            DevToolsAction::FrameSetRightSplitRatio(ratio) => {
                if ratio.is_finite() {
                    self.frame.right_split_ratio = ratio.clamp(0.22, 0.50);
                }
            }
            DevToolsAction::FrameTexResetFit => {
                self.frame.texture.reset_fit();
            }
            DevToolsAction::FrameTexSetOneToOne => {
                self.frame.texture.set_one_to_one();
            }
            DevToolsAction::FrameTexZoomAt { factor, cursor_rel } => {
                self.frame.texture.zoom_at(factor, cursor_rel);
            }
            DevToolsAction::FrameTexPanDelta(delta) => {
                self.frame.texture.pan_delta(delta);
            }
            DevToolsAction::FrameTexSetChannel(ch) => {
                self.frame.texture.channel = ch;
                self.frame.texture.channel_dropdown_open = false;
            }
            DevToolsAction::FrameTexToggleChannelDropdown => {
                self.frame.texture.channel_dropdown_open =
                    !self.frame.texture.channel_dropdown_open;
                self.frame.history_dropdown_open = false;
            }
            DevToolsAction::FrameTexToggleCheckerboard => {
                self.frame.texture.checkerboard = !self.frame.texture.checkerboard;
            }
            DevToolsAction::FrameTexToggleDepthRemap => {
                self.frame.texture.depth_range_enabled = !self.frame.texture.depth_range_enabled;
            }
            DevToolsAction::FrameTexSetDepthRange { min, max } => {
                if min.is_finite() && max.is_finite() {
                    let lo = min.clamp(0.0, 1.0);
                    let hi = max.clamp(0.0, 1.0);
                    self.frame.texture.depth_range_min = lo.min(hi);
                    self.frame.texture.depth_range_max = hi.max(lo + 1e-4).min(1.0);
                }
            }
            DevToolsAction::FrameTexCycleHdrToneMap => {
                if !self.frame.texture.hdr_enabled {
                    self.frame.texture.hdr_enabled = true;
                    self.frame.texture.tone_map = unbound_gpu::HdrToneMapOp::AcesFilmic;
                } else {
                    match self.frame.texture.tone_map {
                        unbound_gpu::HdrToneMapOp::Linear => {
                            self.frame.texture.tone_map = unbound_gpu::HdrToneMapOp::AcesFilmic;
                        }
                        unbound_gpu::HdrToneMapOp::AcesFilmic => {
                            self.frame.texture.tone_map = unbound_gpu::HdrToneMapOp::AgX;
                        }
                        unbound_gpu::HdrToneMapOp::AgX => {
                            self.frame.texture.tone_map =
                                unbound_gpu::HdrToneMapOp::KhronosPbrNeutral;
                        }
                        unbound_gpu::HdrToneMapOp::KhronosPbrNeutral => {
                            self.frame.texture.tone_map =
                                unbound_gpu::HdrToneMapOp::ReinhardExtended;
                        }
                        unbound_gpu::HdrToneMapOp::ReinhardExtended => {
                            self.frame.texture.hdr_enabled = false;
                            self.frame.texture.tone_map = unbound_gpu::HdrToneMapOp::Linear;
                        }
                    }
                }
            }
            DevToolsAction::FrameTexToggleCompare => {
                self.frame.texture.compare_enabled = !self.frame.texture.compare_enabled;
            }
            DevToolsAction::FrameTexSetCompareWipe(ratio) => {
                self.frame.texture.set_compare_wipe(ratio);
            }
            DevToolsAction::FrameTexCycleDiagnosticMode => {
                self.frame.texture.diagnostic_mode = match self.frame.texture.diagnostic_mode {
                    unbound_gpu::DiagnosticViewMode::Normal => {
                        unbound_gpu::DiagnosticViewMode::Overdraw
                    }
                    unbound_gpu::DiagnosticViewMode::Overdraw => {
                        unbound_gpu::DiagnosticViewMode::Wireframe
                    }
                    unbound_gpu::DiagnosticViewMode::Wireframe => {
                        unbound_gpu::DiagnosticViewMode::ClipBounds
                    }
                    unbound_gpu::DiagnosticViewMode::ClipBounds => {
                        unbound_gpu::DiagnosticViewMode::OpaqueCore
                    }
                    unbound_gpu::DiagnosticViewMode::OpaqueCore => {
                        unbound_gpu::DiagnosticViewMode::PassIsolation {
                            pass_index: self.frame.selected_event_id.unwrap_or(0),
                        }
                    }
                    unbound_gpu::DiagnosticViewMode::PassIsolation { .. } => {
                        unbound_gpu::DiagnosticViewMode::Normal
                    }
                };
            }
            DevToolsAction::FrameTexSetDiagnosticMode(mode) => {
                self.frame.texture.diagnostic_mode = mode;
            }
            DevToolsAction::FrameTexToggleDiagnosticSurface => {
                self.frame.texture.diagnostic_surface = match self.frame.texture.diagnostic_surface
                {
                    unbound_gpu::DiagnosticSurface::FrozenCanvas => {
                        unbound_gpu::DiagnosticSurface::LiveViewport
                    }
                    unbound_gpu::DiagnosticSurface::LiveViewport => {
                        unbound_gpu::DiagnosticSurface::FrozenCanvas
                    }
                };
            }
            DevToolsAction::FrameTexToggleCrosshair => {
                self.frame.texture.show_crosshair = !self.frame.texture.show_crosshair;
            }
            DevToolsAction::FrameShowToast(msg) => {
                self.frame.toast = Some((msg, 120));
            }
            DevToolsAction::FrameToggleReplayStage => {
                self.frame.replay_before_event = !self.frame.replay_before_event;
            }
            DevToolsAction::FrameTogglePipelineIndirect => {
                self.frame.pipeline_indirect_expanded = !self.frame.pipeline_indirect_expanded;
            }
            DevToolsAction::FrameClearRtSnapshot => {
                self.frame.selected_rt_snapshot = None;
            }
            DevToolsAction::FrameSetCompareTargetB(target) => {
                self.frame.compare_target_b = target;
                self.frame.compare_slot_b_menu_open = false;
                if !self.frame.texture.compare_enabled {
                    self.frame.texture.compare_enabled = true;
                }
            }
            DevToolsAction::FrameToggleCompareSlotBMenu => {
                self.frame.compare_slot_b_menu_open = !self.frame.compare_slot_b_menu_open;
                self.frame.texture.more_menu_open = false;
                self.frame.texture.channel_dropdown_open = false;
                self.frame.history_dropdown_open = false;
            }
            DevToolsAction::FrameTexToggleMoreMenu => {
                self.frame.texture.more_menu_open = !self.frame.texture.more_menu_open;
                self.frame.compare_slot_b_menu_open = false;
                self.frame.texture.channel_dropdown_open = false;
                self.frame.history_dropdown_open = false;
            }
            DevToolsAction::FrameTexSetHdrExposure(ev) => {
                if ev.is_finite() {
                    self.frame.texture.exposure_ev = ev.clamp(-12.0, 12.0);
                }
            }
            DevToolsAction::FrameTexSetHdrGamma(gamma) => {
                if gamma.is_finite() {
                    self.frame.texture.gamma = gamma.clamp(0.1, 4.0);
                }
            }
            DevToolsAction::VramToggleCategoryFilter(cat) => {
                if self.vram.category_filter == Some(cat) {
                    self.vram.category_filter = None;
                } else {
                    self.vram.category_filter = Some(cat);
                    self.vram.expanded_categories.insert(cat);
                    self.vram.initialized_categories.insert(cat);
                }
                self.vram.category_dropdown_open = false;
                self.vram.list_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::VramSetCategoryFilter(cat) => {
                self.vram.category_filter = cat;
                if let Some(c) = cat {
                    self.vram.expanded_categories.insert(c);
                    self.vram.initialized_categories.insert(c);
                }
                self.vram.category_dropdown_open = false;
                self.vram.list_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::VramSetViewMode(mode) => {
                self.vram.view_mode = mode;
                self.vram.category_dropdown_open = false;
                self.vram.sort_dropdown_open = false;
                self.vram.channel_dropdown_open = false;
                self.vram.list_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::VramFocusSearch(focused) => {
                self.vram.search_focused = focused;
                if focused {
                    self.search_focused = false;
                    self.style_filter_focused = false;
                    self.vram.category_dropdown_open = false;
                    self.vram.sort_dropdown_open = false;
                    self.vram.channel_dropdown_open = false;
                }
            }
            DevToolsAction::VramSetSearchQuery(query) => {
                self.vram.search_edit.set_text(query);
                self.vram.list_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::VramClearSearch => {
                self.vram.search_edit.set_text("");
                self.vram.list_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::VramToggleCategoryDropdown => {
                self.vram.category_dropdown_open = !self.vram.category_dropdown_open;
                if self.vram.category_dropdown_open {
                    self.vram.sort_dropdown_open = false;
                    self.vram.channel_dropdown_open = false;
                    self.dock_menu_open = false;
                    self.target_menu_open = false;
                    self.close_context_menu();
                }
            }
            DevToolsAction::VramToggleSortDropdown => {
                self.vram.sort_dropdown_open = !self.vram.sort_dropdown_open;
                if self.vram.sort_dropdown_open {
                    self.vram.category_dropdown_open = false;
                    self.vram.channel_dropdown_open = false;
                    self.dock_menu_open = false;
                    self.target_menu_open = false;
                    self.close_context_menu();
                }
            }
            DevToolsAction::VramToggleChannelDropdown => {
                self.vram.channel_dropdown_open = !self.vram.channel_dropdown_open;
                if self.vram.channel_dropdown_open {
                    self.vram.category_dropdown_open = false;
                    self.vram.sort_dropdown_open = false;
                    self.dock_menu_open = false;
                    self.target_menu_open = false;
                    self.close_context_menu();
                }
            }
            DevToolsAction::VramSetSort { by, order } => {
                self.vram.sort_by = by;
                self.vram.sort_order = order;
                self.vram.sort_dropdown_open = false;
            }
            DevToolsAction::VramClickSortColumn(by) => {
                if self.vram.sort_by == by {
                    self.vram.sort_order = self.vram.sort_order.toggled();
                } else {
                    self.vram.sort_by = by;
                    self.vram.sort_order = match by {
                        VramSortBy::Bytes => VramSortOrder::Desc,
                        VramSortBy::Name | VramSortBy::Format | VramSortBy::Category => {
                            VramSortOrder::Asc
                        }
                    };
                }
                self.vram.sort_dropdown_open = false;
            }
            DevToolsAction::VramRefreshSnapshot => {}
            DevToolsAction::VramToggleFreeze => {
                self.vram.frozen = !self.vram.frozen;
            }
            DevToolsAction::VramCopySummary(_) => {}
            DevToolsAction::VramToggleCategoryExpand(cat) => {
                self.vram.initialized_categories.insert(cat);
                if !self.vram.expanded_categories.remove(&cat) {
                    self.vram.expanded_categories.insert(cat);
                }
            }
            DevToolsAction::VramTogglePageExpand(resource_id) => {
                if !self.vram.expanded_pages.remove(&resource_id) {
                    self.vram.expanded_pages.insert(resource_id);
                }
            }
            DevToolsAction::VramUncapPageSubItems(resource_id) => {
                self.vram.uncapped_pages.insert(resource_id);
                if self.vram.selection == Some(VramSelection::UncapPage(resource_id)) {
                    self.vram.select_single(VramSelection::SubItem {
                        resource_id,
                        sub_item_index: VRAM_PAGE_SOFT_CAP as u32,
                    });
                }
            }
            DevToolsAction::VramSelectCategory(cat) => {
                self.vram.select_single(VramSelection::Category(cat));
                self.vram.hovered_sub_item = None;
                self.vram.props_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::VramSelectResource(resource_id) => {
                self.vram
                    .select_single(VramSelection::Resource(resource_id));
                self.vram.hovered_sub_item = None;
                self.vram.fit_mode = true;
                self.vram.pan = Vec2::ZERO;
                self.vram.props_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::VramSelectSubItem {
                resource_id,
                sub_item_index,
                scroll_into_view,
            } => {
                self.vram.select_single(VramSelection::SubItem {
                    resource_id,
                    sub_item_index,
                });
                self.vram.expanded_pages.insert(resource_id);
                self.vram.overlay_bounds = true;
                self.vram.props_scroll.set_offset_unclamped(Vec2::ZERO);
                if scroll_into_view {
                    if sub_item_index as usize >= VRAM_PAGE_SOFT_CAP {
                        self.vram.uncapped_pages.insert(resource_id);
                    }
                    self.vram.pending_scroll_to_selection = true;
                }
            }
            DevToolsAction::VramHoverCategory(cat) => {
                self.vram.hovered_category = cat;
            }
            DevToolsAction::VramHoverSubItem(idx) => {
                self.vram.hovered_sub_item = idx;
            }
            DevToolsAction::VramPreviewZoomAt { factor, cursor_rel } => {
                if factor.is_finite() && factor > 0.0 {
                    let old_zoom = self.vram.zoom.clamp(0.1, 32.0);
                    let new_zoom = (old_zoom * factor).clamp(0.1, 32.0);
                    let ratio = new_zoom / old_zoom;
                    if cursor_rel.x.is_finite() && cursor_rel.y.is_finite() {
                        self.vram.pan = cursor_rel - (cursor_rel - self.vram.pan) * ratio;
                    }
                    self.vram.zoom = new_zoom;
                    self.vram.fit_mode = false;
                }
            }
            DevToolsAction::VramPreviewPanDelta(delta) => {
                if delta.x.is_finite() && delta.y.is_finite() {
                    self.vram.pan += delta;
                    self.vram.fit_mode = false;
                }
            }
            DevToolsAction::VramPreviewResetFit => {
                self.vram.fit_mode = true;
                self.vram.pan = Vec2::ZERO;
            }
            DevToolsAction::VramPreviewSetOneToOne => {
                self.vram.fit_mode = false;
                self.vram.zoom = 1.0;
                self.vram.pan = Vec2::ZERO;
            }
            DevToolsAction::VramSetChannelFilter(channel) => {
                self.vram.channel = channel;
                self.vram.channel_dropdown_open = false;
            }
            DevToolsAction::VramToggleCheckerboard => {
                self.vram.checkerboard = !self.vram.checkerboard;
            }
            DevToolsAction::VramToggleOverlayBounds => {
                self.vram.overlay_bounds = !self.vram.overlay_bounds;
            }
            DevToolsAction::VramExportPng(_) => {}
            DevToolsAction::VramCopySelectedPropsSummary => {}
        }
    }

    /// 按合法范围钳制并更新树区/详情区分隔比例。
    pub fn set_split_ratio(&mut self, ratio: f32) {
        if ratio.is_finite() {
            self.split_ratio = ratio.clamp(DEVTOOLS_MIN_SPLIT_RATIO, DEVTOOLS_MAX_SPLIT_RATIO);
        }
    }

    /// 返回当前停靠边对应的默认抽屉宽度或高度（逻辑像素）。
    #[must_use]
    pub const fn default_panel_size(&self) -> f32 {
        match self.dock {
            DevToolsDockSide::Right => DEVTOOLS_DEFAULT_RIGHT_WIDTH,
            DevToolsDockSide::Left => DEVTOOLS_DEFAULT_LEFT_WIDTH,
            DevToolsDockSide::Bottom => DEVTOOLS_DEFAULT_BOTTOM_HEIGHT,
            DevToolsDockSide::Undocked => DEVTOOLS_DEFAULT_RIGHT_WIDTH,
        }
    }

    /// 将停靠抽屉尺寸复位为当前停靠边默认值，并按视口安全钳制。
    pub fn reset_panel_size(&mut self, viewport: Vec2) {
        self.panel_size = self.default_panel_size();
        self.panel_size = self.clamped_panel_size(viewport);
    }

    /// 将 Elements 内部分割比复位为默认值。
    pub fn reset_split_ratio(&mut self) {
        self.split_ratio = DEVTOOLS_DEFAULT_SPLIT_RATIO;
    }

    /// 按合法范围钳制并更新 VRAM 列表/预览分隔比例。
    pub fn set_vram_split_ratio(&mut self, ratio: f32) {
        if ratio.is_finite() {
            self.vram.split_ratio = ratio.clamp(DEVTOOLS_MIN_SPLIT_RATIO, DEVTOOLS_MAX_SPLIT_RATIO);
        }
    }

    /// 将 VRAM 列表/预览分隔比例复位为默认值。
    pub fn reset_vram_split_ratio(&mut self) {
        self.vram.split_ratio = DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO;
    }

    /// 将 Frame 左分割条比例复位为默认值。
    pub fn reset_frame_left_split_ratio(&mut self) {
        self.frame.left_split_ratio = DEVTOOLS_FRAME_DEFAULT_LEFT_SPLIT_RATIO;
    }

    /// 将 Frame 右分割条比例复位为默认值。
    pub fn reset_frame_right_split_ratio(&mut self) {
        self.frame.right_split_ratio = DEVTOOLS_FRAME_DEFAULT_RIGHT_SPLIT_RATIO;
    }

    /// 清理所有外边缘与内部分割条的活跃拖拽高亮标志。
    pub fn clear_splitter_drags(&mut self) {
        self.resizing = false;
        self.splitting = false;
        self.frame_left_splitting = false;
        self.frame_right_splitting = false;
    }

    /// 触发短暂的复制成功反馈轻提示（使用当前语言对应的 `"Copied"` / `"已复制"` 文案）。
    pub fn trigger_copy_feedback(&mut self) {
        let label = DevToolsStrings::for_locale(self.locale).copied.to_owned();
        self.copy_feedback = Some((label, 60));
    }

    /// 在实际渲染帧中衰减复制反馈剩余帧数（不主动标脏，严格遵循 ADR-0071 零自激重绘）。
    pub fn decay_copy_feedback_on_frame(&mut self) {
        if let Some((_, ttl)) = self.copy_feedback.as_mut() {
            if *ttl <= 1 {
                self.copy_feedback = None;
            } else {
                *ttl -= 1;
            }
        }
        match &mut self.vram.export_state {
            VramExportState::Completed {
                frames_remaining, ..
            }
            | VramExportState::Failed {
                frames_remaining, ..
            } => {
                if *frames_remaining <= 1 {
                    self.vram.export_state = VramExportState::Idle;
                } else {
                    *frames_remaining -= 1;
                }
            }
            VramExportState::Idle | VramExportState::InProgress { .. } => {}
        }
    }

    /// 提取当前非空文本选区对应的字符子串；无有效选区时返回 `None`。
    #[must_use]
    pub fn selected_text(&self) -> Option<String> {
        let sel = self.text_selection?;
        if sel.is_empty() {
            return None;
        }
        let span = self.selectable_spans.iter().find(|s| s.id == sel.span_id)?;
        let text = span.slice_chars(sel.anchor, sel.focus);
        (!text.is_empty()).then_some(text)
    }

    /// 清空当前文本选区与双击记录。
    pub fn clear_text_selection(&mut self) {
        self.text_selection = None;
        self.last_span_click = None;
    }

    /// 关闭 DevTools 独立右键菜单并清空瞬态矩形与悬停状态。
    pub fn close_context_menu(&mut self) {
        self.context_menu.open = false;
        self.context_menu.hovered_index = None;
        self.context_menu.target = None;
        self.context_menu.items.clear();
        self.context_menu.menu_state = unbound_widgets::MenuState::new();
        self.context_menu.open_submenu_logical_index = None;
        self.context_menu.submenu_hovered_index = None;
        self.context_menu.menu_rect = Rect::ZERO;
        self.context_menu.item_rects.clear();
        self.context_menu.submenu_rect = None;
        self.context_menu.submenu_item_rects.clear();
    }

    /// 针对 Elements 树节点打开 DevTools 独立右键菜单（自动依据快照判断源码位置可用性）。
    pub fn open_tree_context_menu(
        &mut self,
        snapshot: &DevToolsSnapshot,
        node_idx: usize,
        anchor: Vec2,
    ) {
        let has_source_loc = snapshot.nodes.get(node_idx).is_some_and(|node| {
            snapshot
                .selected
                .as_ref()
                .is_some_and(|d| d.key == node.key && !d.source_loc.trim().is_empty())
        });
        self.open_tree_context_menu_with_source(snapshot, node_idx, anchor, has_source_loc);
    }

    /// 针对 Elements 树节点打开 DevTools 独立右键菜单（由调用方提供精确源码位置可用性）。
    pub fn open_tree_context_menu_with_source(
        &mut self,
        snapshot: &DevToolsSnapshot,
        node_idx: usize,
        anchor: Vec2,
        has_source_loc: bool,
    ) {
        let Some(node) = snapshot.nodes.get(node_idx) else {
            self.close_context_menu();
            return;
        };
        self.dock_menu_open = false;
        self.target_menu_open = false;
        let strings = &DevToolsStrings::for_locale(self.locale);
        let has_display_name = node
            .display_name
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || !node.label.trim().is_empty();
        let has_semantic_id = node
            .semantic_id
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let has_tree_path = !node.tree_path.trim().is_empty();
        let has_parent = node.parent_key.is_some();
        let has_tag = !node.tag.trim().is_empty();
        let is_hidden_override = self.hidden_nodes.contains(&node.key);

        let make = |action: DevToolsContextAction, enabled: bool, separator_before: bool| {
            let label = if action == DevToolsContextAction::ToggleHideElement {
                if is_hidden_override {
                    strings.menu_show_element
                } else {
                    strings.menu_hide_element
                }
            } else {
                action.label(strings)
            };
            DevToolsContextMenuItem::leaf(action, label.to_owned(), enabled, separator_before)
        };

        let (forest, _) = build_elements_tree_forest(snapshot, self);
        let tree_ctx = unbound_widgets::TreeContextMenuContext {
            has_children: node.has_children,
            is_expanded: self.is_node_expanded(node),
            has_expandable_siblings: forest.has_expandable_siblings(node.key),
            max_depth: forest.max_depth(),
        };

        let mut items = vec![
            make(
                DevToolsContextAction::CopyDisplayName,
                has_display_name,
                false,
            ),
            make(
                DevToolsContextAction::CopySemanticId,
                has_semantic_id,
                false,
            ),
            make(DevToolsContextAction::CopyTreePath, has_tree_path, false),
            make(DevToolsContextAction::CopyNodeKey, true, false),
            make(
                DevToolsContextAction::CopySourceLocation,
                has_source_loc,
                false,
            ),
            make(DevToolsContextAction::CopyNodeSummary, true, false),
            make(
                DevToolsContextAction::CopyNodeScreenshot,
                !node.world_rect.is_empty() && !node.clip_rect.is_some_and(|c| c.is_empty()),
                false,
            ),
        ];
        items.extend(build_devtools_tree_menu_items(tree_ctx, strings, true));
        items.extend([
            make(DevToolsContextAction::SelectParent, has_parent, true),
            make(DevToolsContextAction::ToggleHideElement, true, true),
            make(DevToolsContextAction::ToggleBoxModel, true, false),
            make(DevToolsContextAction::ToggleExplodedView, true, false),
            make(DevToolsContextAction::FilterByTag, has_tag, false),
            make(DevToolsContextAction::LocateInFrame, true, true),
        ]);

        self.context_menu = DevToolsContextMenuState::opened(
            anchor,
            DevToolsContextTarget::TreeNode { node_idx },
            items,
        );
    }

    /// 在审查拦截模式下针对宿主视口右键打开 DevTools 独立调试菜单。
    pub fn open_viewport_inspect_context_menu(
        &mut self,
        node_key: Option<u64>,
        anchor: Vec2,
        has_capture: bool,
    ) {
        self.dock_menu_open = false;
        self.target_menu_open = false;
        let strings = &DevToolsStrings::for_locale(self.locale);
        let has_node = node_key.is_some();
        let make = |action: DevToolsContextAction, enabled: bool, separator_before: bool| {
            DevToolsContextMenuItem::leaf(
                action,
                action.label(strings).to_string(),
                enabled,
                separator_before,
            )
        };
        let items = vec![
            make(DevToolsContextAction::InspectElement, has_node, false),
            make(
                DevToolsContextAction::CopyNodeScreenshot,
                has_node && has_capture,
                false,
            ),
            make(DevToolsContextAction::LocateInFrame, has_node, true),
            make(DevToolsContextAction::ToggleExplodedView, true, false),
        ];
        self.context_menu = DevToolsContextMenuState::opened(
            anchor,
            DevToolsContextTarget::Viewport { node_key },
            items,
        );
    }

    /// 针对详情区或面包屑可选中文本跨度打开 DevTools 独立右键菜单。
    pub fn open_detail_context_menu(&mut self, span_id: u32, anchor: Vec2) {
        let Some(span) = self.selectable_spans.iter().find(|s| s.id == span_id) else {
            self.close_context_menu();
            return;
        };
        self.dock_menu_open = false;
        self.target_menu_open = false;
        let strings = &DevToolsStrings::for_locale(self.locale);
        let has_selection = self
            .text_selection
            .is_some_and(|sel| sel.span_id == span_id && !sel.is_empty());
        let has_value =
            span.value_text.as_deref().is_some_and(|v| !v.is_empty()) || !span.text.is_empty();
        let has_property = span.key_label.as_deref().is_some_and(|k| !k.is_empty());

        let make = |action: DevToolsContextAction, enabled: bool, separator_before: bool| {
            DevToolsContextMenuItem::leaf(
                action,
                action.label(strings).to_owned(),
                enabled,
                separator_before,
            )
        };

        let items = vec![
            make(DevToolsContextAction::CopySelection, has_selection, false),
            make(DevToolsContextAction::CopyValue, has_value, false),
            make(DevToolsContextAction::CopyProperty, has_property, false),
            make(DevToolsContextAction::CopyTabSummary, true, true),
        ];

        self.context_menu = DevToolsContextMenuState::opened(
            anchor,
            DevToolsContextTarget::DetailSpan { span_id },
            items,
        );
    }

    /// 针对 Performance 面板打开独立右键上下文菜单（接入 `DevToolsOverlaySession`）。
    pub fn open_performance_context_menu(
        &mut self,
        anchor: Vec2,
        is_recording: bool,
        has_jump_element: bool,
    ) {
        self.dock_menu_open = false;
        self.target_menu_open = false;
        self.shortcuts_overlay_open = false;
        let strings = &DevToolsStrings::for_locale(self.locale);
        let record_label = if is_recording {
            strings.menu_perf_stop_recording
        } else {
            strings.menu_perf_start_recording
        };
        let items = vec![
            DevToolsContextMenuItem::leaf(
                DevToolsContextAction::PerfToggleRecording,
                record_label.to_owned(),
                true,
                false,
            ),
            DevToolsContextMenuItem::leaf(
                DevToolsContextAction::PerfCaptureFrame,
                strings.menu_perf_capture_frame.to_owned(),
                true,
                false,
            ),
            DevToolsContextMenuItem::leaf(
                DevToolsContextAction::PerfRefreshVram,
                strings.menu_perf_refresh_vram.to_owned(),
                true,
                false,
            ),
            DevToolsContextMenuItem::leaf(
                DevToolsContextAction::PerfOpenVramInspector,
                strings.menu_perf_open_vram.to_owned(),
                true,
                true,
            ),
            DevToolsContextMenuItem::leaf(
                DevToolsContextAction::PerfJumpToElement,
                strings.menu_perf_jump_to_element.to_owned(),
                has_jump_element,
                false,
            ),
        ];
        self.context_menu = DevToolsContextMenuState::opened(
            anchor,
            DevToolsContextTarget::PerformanceWorkspace,
            items,
        );
    }

    /// 针对 Console 面板日志行或视口打开独立右键上下文菜单（接入 `DevToolsOverlaySession`）。
    pub fn open_console_context_menu(
        &mut self,
        seq: Option<u64>,
        anchor: Vec2,
        has_selection: bool,
    ) {
        self.dock_menu_open = false;
        self.target_menu_open = false;
        self.shortcuts_overlay_open = false;
        let strings = &DevToolsStrings::for_locale(self.locale);
        let make = |action: DevToolsContextAction, enabled: bool, separator_before: bool| {
            DevToolsContextMenuItem::leaf(
                action,
                action.label(strings).to_owned(),
                enabled,
                separator_before,
            )
        };
        let items = vec![
            make(
                DevToolsContextAction::ConsoleCopySelected,
                has_selection || seq.is_some(),
                false,
            ),
            make(DevToolsContextAction::ConsoleCopyAll, true, false),
            make(DevToolsContextAction::ConsoleClear, true, true),
            make(DevToolsContextAction::ConsoleToggleFollowTail, true, true),
            make(DevToolsContextAction::ConsoleToggleWrap, true, false),
            make(DevToolsContextAction::ConsoleToggleTimestamps, true, false),
        ];
        self.context_menu = DevToolsContextMenuState::opened(
            anchor,
            DevToolsContextTarget::ConsoleLog { seq },
            items,
        );
    }

    /// 打开 VRAM 左栏资源树表行上下文菜单。
    pub fn open_vram_row_context_menu(
        &mut self,
        row_idx: usize,
        kind: VramVisibleRowKind,
        anchor: Vec2,
        can_expand: bool,
        can_export_png: bool,
        has_category: bool,
    ) {
        self.dock_menu_open = false;
        self.target_menu_open = false;
        self.shortcuts_overlay_open = false;
        self.vram.category_dropdown_open = false;
        self.vram.sort_dropdown_open = false;
        self.vram.channel_dropdown_open = false;
        let strings = &DevToolsStrings::for_locale(self.locale);
        let make = |action: DevToolsContextAction, enabled: bool, separator_before: bool| {
            DevToolsContextMenuItem::leaf(
                action,
                action.label(strings).to_owned(),
                enabled,
                separator_before,
            )
        };
        let has_props = !matches!(
            kind,
            VramVisibleRowKind::EmptyCategory | VramVisibleRowKind::UncapPage(_)
        );
        let items = vec![
            make(
                DevToolsContextAction::VramCopyResourceName,
                has_props,
                false,
            ),
            make(
                DevToolsContextAction::VramCopyPropertiesSummary,
                has_props,
                false,
            ),
            make(DevToolsContextAction::VramToggleExpandRow, can_expand, true),
            make(
                DevToolsContextAction::VramFilterByCategory,
                has_category,
                false,
            ),
            make(
                DevToolsContextAction::VramExportResourcePng,
                can_export_png,
                true,
            ),
            make(DevToolsContextAction::VramCopySummaryMarkdown, true, true),
            make(DevToolsContextAction::VramCopySummaryJson, true, false),
        ];
        self.context_menu = DevToolsContextMenuState::opened(
            anchor,
            DevToolsContextTarget::VramRow { row_idx, kind },
            items,
        );
    }

    /// 打开 VRAM 资源树行级联右键菜单（Tree 模式下注入通用树展开/折叠与「展开到指定深度」二级子菜单）。
    #[expect(clippy::too_many_arguments)]
    pub fn open_vram_row_context_menu_with_tree(
        &mut self,
        snapshot: &DevToolsSnapshot,
        row_idx: usize,
        kind: VramVisibleRowKind,
        anchor: Vec2,
        can_expand: bool,
        can_export_png: bool,
        has_category: bool,
    ) {
        self.open_vram_row_context_menu(
            row_idx,
            kind,
            anchor,
            can_expand,
            can_export_png,
            has_category,
        );
        if self.vram.view_mode != VramViewMode::Tree {
            return;
        }
        let target_key = match kind {
            VramVisibleRowKind::Category(cat) => vram_tree_category_key(cat),
            VramVisibleRowKind::Resource(res_id) => vram_tree_resource_key(res_id),
            VramVisibleRowKind::SubItem {
                resource_id,
                sub_item_index,
            } => vram_tree_sub_item_key(resource_id, sub_item_index),
            VramVisibleRowKind::UncapPage(res_id) => vram_tree_show_all_key(res_id),
            VramVisibleRowKind::EmptyCategory => return,
        };
        let (forest, _, _) = build_vram_tree_forest(snapshot, self);
        let is_expanded = match kind {
            VramVisibleRowKind::Category(cat) => self.vram.expanded_categories.contains(&cat),
            VramVisibleRowKind::Resource(res_id) => self.vram.expanded_pages.contains(&res_id),
            _ => false,
        };
        let tree_ctx = unbound_widgets::TreeContextMenuContext {
            has_children: can_expand,
            is_expanded,
            has_expandable_siblings: forest.has_expandable_siblings(target_key),
            max_depth: forest.max_depth(),
        };
        let strings = &DevToolsStrings::for_locale(self.locale);
        let tree_items = build_devtools_tree_menu_items(tree_ctx, strings, true);
        self.context_menu.items.extend(tree_items);
    }

    /// 打开 VRAM 右上纹理预览画布上下文菜单。
    pub fn open_vram_preview_context_menu(&mut self, anchor: Vec2, can_export_png: bool) {
        self.dock_menu_open = false;
        self.target_menu_open = false;
        self.shortcuts_overlay_open = false;
        self.vram.category_dropdown_open = false;
        self.vram.sort_dropdown_open = false;
        self.vram.channel_dropdown_open = false;
        let strings = &DevToolsStrings::for_locale(self.locale);
        let make = |action: DevToolsContextAction, enabled: bool, separator_before: bool| {
            DevToolsContextMenuItem::leaf(
                action,
                action.label(strings).to_owned(),
                enabled,
                separator_before,
            )
        };
        let items = vec![
            make(DevToolsContextAction::VramPreviewFit, true, false),
            make(DevToolsContextAction::VramPreviewOneToOne, true, false),
            make(DevToolsContextAction::VramToggleFreeze, true, true),
            make(DevToolsContextAction::VramToggleCheckerboard, true, false),
            make(DevToolsContextAction::VramToggleOverlayBounds, true, false),
            make(
                DevToolsContextAction::VramExportResourcePng,
                can_export_png,
                true,
            ),
            make(DevToolsContextAction::VramRefreshSnapshot, true, false),
        ];
        self.context_menu = DevToolsContextMenuState::opened(
            anchor,
            DevToolsContextTarget::VramPreviewCanvas,
            items,
        );
    }

    /// 打开 VRAM 右下属性卡上下文菜单。
    pub fn open_vram_props_context_menu(
        &mut self,
        anchor: Vec2,
        has_selection: bool,
        can_export_png: bool,
    ) {
        self.dock_menu_open = false;
        self.target_menu_open = false;
        self.shortcuts_overlay_open = false;
        self.vram.category_dropdown_open = false;
        self.vram.sort_dropdown_open = false;
        self.vram.channel_dropdown_open = false;
        let strings = &DevToolsStrings::for_locale(self.locale);
        let make = |action: DevToolsContextAction, enabled: bool, separator_before: bool| {
            DevToolsContextMenuItem::leaf(
                action,
                action.label(strings).to_owned(),
                enabled,
                separator_before,
            )
        };
        let items = vec![
            make(
                DevToolsContextAction::VramCopyPropertiesSummary,
                has_selection,
                false,
            ),
            make(DevToolsContextAction::VramCopySummaryMarkdown, true, true),
            make(DevToolsContextAction::VramCopySummaryJson, true, false),
            make(
                DevToolsContextAction::VramExportResourcePng,
                can_export_png,
                true,
            ),
        ];
        self.context_menu = DevToolsContextMenuState::opened(
            anchor,
            DevToolsContextTarget::VramPropertiesCard,
            items,
        );
    }

    /// 按当前 `locale` 原地刷新已打开右键菜单的本地化文案（支持运行时热切语言）。
    pub fn refresh_context_menu_labels(&mut self) {
        if !self.context_menu.open {
            return;
        }
        let strings = &DevToolsStrings::for_locale(self.locale);
        for item in &mut self.context_menu.items {
            if item.has_submenu() {
                item.label = strings.menu_tree_expand_to_depth.to_owned();
                let sub_len = item.submenu.len();
                for (idx, child) in item.submenu.iter_mut().enumerate() {
                    let is_overflow = idx + 1 == sub_len
                        && matches!(
                            child.action,
                            DevToolsContextAction::TreeAction(
                                unbound_widgets::TreeViewContextAction::ExpandToDepth(d)
                            ) if d > unbound_widgets::TREE_CONTEXT_MENU_MAX_INLINE_DEPTH
                        );
                    child.label = child.action.label_string(strings, is_overflow);
                }
            } else {
                item.label = item.action.label_string(strings, false);
            }
        }
    }

    /// 递归展开指定节点及其全部有子节点的后代子树。
    pub fn expand_recursively(&mut self, snapshot: &DevToolsSnapshot, node_idx: usize) -> bool {
        let Some(root_node) = snapshot.nodes.get(node_idx) else {
            return false;
        };
        let base_depth = root_node.depth;
        self.has_toggled_any = true;
        if root_node.has_children {
            self.initialized_roots.insert(root_node.key);
            self.expanded_keys.insert(root_node.key);
        }
        for node in snapshot.nodes.iter().skip(node_idx + 1) {
            if node.depth <= base_depth {
                break;
            }
            if node.has_children {
                self.initialized_roots.insert(node.key);
                self.expanded_keys.insert(node.key);
            }
        }
        self.elements_tree.snap_all_animations();
        true
    }

    /// 折叠指定节点及其全部后代子节点的展开状态。
    pub fn collapse_children(&mut self, snapshot: &DevToolsSnapshot, node_idx: usize) -> bool {
        let Some(root_node) = snapshot.nodes.get(node_idx) else {
            return false;
        };
        let base_depth = root_node.depth;
        self.has_toggled_any = true;
        self.initialized_roots.insert(root_node.key);
        self.expanded_keys.remove(&root_node.key);
        for node in snapshot.nodes.iter().skip(node_idx + 1) {
            if node.depth <= base_depth {
                break;
            }
            self.initialized_roots.insert(node.key);
            self.expanded_keys.remove(&node.key);
        }
        self.elements_tree.snap_all_animations();
        true
    }

    /// 选中指定节点的父节点并确保其祖先路径展开；若该节点无父节点返回 `false`。
    pub fn select_parent(&mut self, snapshot: &DevToolsSnapshot, node_idx: usize) -> bool {
        let Some(parent_key) = snapshot.nodes.get(node_idx).and_then(|n| n.parent_key) else {
            return false;
        };
        self.selected_key = Some(parent_key);
        self.pick_mode = DevToolsPickMode::Off;
        let _ = self.reveal_elements_node(snapshot, parent_key);
        true
    }

    /// 格式化当前活动详情页签的全部可读摘要（供右键「Copy Tab Summary」写入剪贴板）。
    #[must_use]
    pub fn format_tab_summary(&self, snapshot: &DevToolsSnapshot) -> String {
        let mut lines = Vec::new();
        match self.active_tab {
            DevToolsTab::StylesAndLayout => {
                if let Some(detail) = snapshot.selected.as_ref() {
                    lines.push(format_diagnostic_summary(detail));
                    if let Some(name) = detail.display_name.as_deref() {
                        lines.push(format!("Display Name: {name}"));
                    }
                    if let Some(sem) = detail.semantic_id.as_deref() {
                        lines.push(format!("Semantic ID: {sem}"));
                    }
                    if let Some(i18n_key) = detail.i18n_key.as_deref() {
                        lines.push(format!("i18n Key: {i18n_key}"));
                    }
                    if !detail.tree_path.is_empty() {
                        lines.push(format!("Tree Path: {}", detail.tree_path));
                    }
                    for group in &detail.style_groups {
                        for prop in &group.properties {
                            lines.push(format!("{}: {}", prop.name, prop.value));
                        }
                    }
                }
            }
            DevToolsTab::A11y => {
                if let Some(a11y) = snapshot.selected.as_ref().and_then(|d| d.a11y.as_ref()) {
                    lines.push(format!("Role: {}", a11y.role));
                    lines.push(format!("Label: {}", a11y.label));
                    lines.push(format!("Value: {}", a11y.value));
                    lines.push(format!("Description: {}", a11y.description));
                    lines.push(format!("Semantic Path: {}", a11y.semantic_path));
                }
            }
            DevToolsTab::EventsAndHealth => {
                for idx in self.filtered_event_indices(&snapshot.event_trace) {
                    let entry = &snapshot.event_trace[idx];
                    lines.push(format!("{} -> #{}", entry.event_kind, entry.target_key));
                }
                for v in &snapshot.violations {
                    lines.push(format!("{} (#{}): {}", v.rule, v.node_key, v.message));
                }
            }
        }
        lines.join("\n")
    }

    /// 无搜索词时基于祖先展开状态裁剪扁平先序树，返回可见节点的原始下标。
    fn visible_indices_unfiltered(&self, nodes: &[DevToolsNodeItem]) -> Vec<usize> {
        let mut visible = Vec::with_capacity(nodes.len());
        let mut collapsed_at_depth: Option<u16> = None;

        for (idx, node) in nodes.iter().enumerate() {
            if let Some(limit_depth) = collapsed_at_depth {
                if node.depth > limit_depth {
                    continue;
                }
                collapsed_at_depth = None;
            }
            visible.push(idx);
            if node.has_children && !self.is_node_expanded(node) {
                collapsed_at_depth = Some(node.depth);
            }
        }
        visible
    }
}

/// 将可能包含 `NaN` / `±Inf` / 负值的浮点性能指标清洗为有限非负值（无效值归零）。
#[inline]
#[must_use]
pub(crate) fn sanitize_non_negative_f32(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// 将可能包含 `NaN` / `±Inf` / 负值的 `f64` 性能指标清洗为有限非负值（无效值归零）。
#[inline]
#[must_use]
pub(crate) fn sanitize_non_negative_f64(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// 清洗 [`CpuStageTiming`] 中所有阶段耗时，防止 `NaN`/`±Inf` 污染时间线与堆叠条。
#[inline]
#[must_use]
pub(crate) fn sanitize_cpu_timing(t: CpuStageTiming) -> CpuStageTiming {
    CpuStageTiming {
        tick_ms: sanitize_non_negative_f32(t.tick_ms),
        view_ms: sanitize_non_negative_f32(t.view_ms),
        layout_ms: sanitize_non_negative_f32(t.layout_ms),
        upload_ms: sanitize_non_negative_f32(t.upload_ms),
        render_ms: sanitize_non_negative_f32(t.render_ms),
    }
}

/// 清洗 [`GpuStageTiming`] 中所有阶段与总耗时，防止 `NaN`/`±Inf` 污染指标与堆叠条。
#[inline]
#[must_use]
pub(crate) fn sanitize_gpu_timing(t: GpuStageTiming) -> GpuStageTiming {
    GpuStageTiming {
        scatter_ms: sanitize_non_negative_f32(t.scatter_ms),
        cull_ms: sanitize_non_negative_f32(t.cull_ms),
        sort_ms: sanitize_non_negative_f32(t.sort_ms),
        indirect_ms: sanitize_non_negative_f32(t.indirect_ms),
        graphics_ms: sanitize_non_negative_f32(t.graphics_ms),
        total_ms: sanitize_non_negative_f32(t.total_ms),
    }
}

/// 零堆分配 ASCII 大小写不敏感子串匹配。
#[inline]
#[must_use]
pub(crate) fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    let needle_bytes = needle.as_bytes();
    if needle_bytes.is_empty() {
        return true;
    }
    haystack
        .as_bytes()
        .windows(needle_bytes.len())
        .any(|window| window.eq_ignore_ascii_case(needle_bytes))
}

/// 零堆分配 ASCII 大小写不敏感字典序比较（用于排序热路径替代 `.to_ascii_lowercase().cmp(...)`）。
#[inline]
#[must_use]
pub(crate) fn cmp_ascii_ignore_case(a: &str, b: &str) -> std::cmp::Ordering {
    for (&ba, &bb) in a.as_bytes().iter().zip(b.as_bytes().iter()) {
        let ord = ba.to_ascii_lowercase().cmp(&bb.to_ascii_lowercase());
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

/// 在 21 字节栈缓冲中零堆分配格式化 `#<u64>`，用于元素树与 VRAM 搜索热路径。
#[inline]
#[must_use]
pub(crate) fn format_hash_u64(mut val: u64, buf: &mut [u8; 21]) -> &str {
    let mut pos = buf.len();
    loop {
        pos -= 1;
        buf[pos] = b'0' + (val % 10) as u8;
        val /= 10;
        if val == 0 {
            break;
        }
    }
    pos -= 1;
    buf[pos] = b'#';
    std::str::from_utf8(&buf[pos..]).unwrap_or("#0")
}

/// 在 10 字节栈缓冲中零堆分配格式化十进制 `u32`，用于帧事件搜索热路径。
#[inline]
#[must_use]
pub(crate) fn format_u32_stack(mut val: u32, buf: &mut [u8; 10]) -> &str {
    let mut pos = buf.len();
    loop {
        pos -= 1;
        buf[pos] = b'0' + (val % 10) as u8;
        val /= 10;
        if val == 0 {
            break;
        }
    }
    std::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

/// 有搜索词时通过 `SearchMatcher` 匹配 `tag` / `label` / `display_name` / `semantic_id` / `#key`，并保留全部祖先路径，返回原始下标。
fn visible_indices_filtered(nodes: &[DevToolsNodeItem], trimmed_query: &str) -> Vec<usize> {
    let matcher = SearchMatcher::new();
    let mut parent_map: FxHashMap<u64, Option<u64>> =
        FxHashMap::with_capacity_and_hasher(nodes.len(), Default::default());
    for node in nodes {
        parent_map.insert(node.key, node.parent_key);
    }

    let mut visible_keys: FxHashSet<u64> = FxHashSet::default();
    for node in nodes {
        if node_matches_query(&matcher, node, trimmed_query) {
            visible_keys.insert(node.key);
            let mut ancestor = node.parent_key;
            let mut guard = 0usize;
            while let Some(parent_key) = ancestor {
                if guard > nodes.len() || !visible_keys.insert(parent_key) {
                    break;
                }
                guard += 1;
                ancestor = parent_map.get(&parent_key).copied().flatten();
            }
        }
    }

    nodes
        .iter()
        .enumerate()
        .filter_map(|(idx, node)| visible_keys.contains(&node.key).then_some(idx))
        .collect()
}

/// 判断单个节点是否通过 `SearchMatcher` 命中搜索词（支持 `tag`、`label`、`display_name`、`semantic_id` 与 `#key`）。
fn node_matches_query(matcher: &SearchMatcher, node: &DevToolsNodeItem, query: &str) -> bool {
    let mut key_buf = [0u8; 21];
    let key_tag = format_hash_u64(node.key, &mut key_buf);
    let fields = [
        SearchField::new(&node.tag, 100),
        SearchField::new(&node.label, 100),
        SearchField::new(node.display_name.as_deref().unwrap_or(""), 90),
        SearchField::new(node.semantic_id.as_deref().unwrap_or(""), 80),
        SearchField::new(key_tag, 60),
    ];
    matcher.match_fields(&fields, query).is_some()
}

/// 沿 `parent_key` 向上收集从根节点到 `selected_key` 的祖先链（返回 `nodes` 下标顺序：根 -> 选中节点）。
///
/// 内置环路检测防循环保护；若未选中或目标节点不在快照中，返回空列表。
#[must_use]
pub fn ancestor_chain_indices(nodes: &[DevToolsNodeItem], selected_key: Option<u64>) -> Vec<usize> {
    let Some(target_key) = selected_key else {
        return Vec::new();
    };
    let mut key_to_idx: FxHashMap<u64, usize> =
        FxHashMap::with_capacity_and_hasher(nodes.len(), Default::default());
    for (idx, node) in nodes.iter().enumerate() {
        key_to_idx.entry(node.key).or_insert(idx);
    }
    let Some(mut cur_idx) = key_to_idx.get(&target_key).copied() else {
        return Vec::new();
    };
    let mut chain = Vec::new();
    let mut visited: FxHashSet<usize> = FxHashSet::default();
    while visited.insert(cur_idx) {
        chain.push(cur_idx);
        let Some(parent_key) = nodes[cur_idx].parent_key else {
            break;
        };
        let Some(parent_idx) = key_to_idx.get(&parent_key).copied() else {
            break;
        };
        cur_idx = parent_idx;
    }
    chain.reverse();
    chain
}

/// 将当前选中节点的详情格式化为紧凑、便于直接贴入工单或排障对话的英文诊断摘要。
#[must_use]
pub fn format_diagnostic_summary(detail: &DevToolsSelectedDetail) -> String {
    let bm = detail.box_model;
    let r = bm.border_rect;
    let mut parts = Vec::with_capacity(6);
    if detail.label.is_empty() {
        parts.push(format!("{}#{:#x}", detail.tag, detail.key));
    } else {
        parts.push(format!(
            "{}#{:#x} (\"{}\")",
            detail.tag, detail.key, detail.label
        ));
    }
    parts.push(format!(
        "rect=({:.1}, {:.1}, {:.1}x{:.1})",
        r.origin.x, r.origin.y, r.size.x, r.size.y
    ));
    parts.push(format!(
        "margin=[{:.0},{:.0},{:.0},{:.0}] border=[{:.0},{:.0},{:.0},{:.0}] padding=[{:.0},{:.0},{:.0},{:.0}]",
        bm.margin[0],
        bm.margin[1],
        bm.margin[2],
        bm.margin[3],
        bm.border[0],
        bm.border[1],
        bm.border[2],
        bm.border[3],
        bm.padding[0],
        bm.padding[1],
        bm.padding[2],
        bm.padding[3],
    ));
    if let Some(a11y) = &detail.a11y {
        if !a11y.semantic_path.is_empty() {
            parts.push(format!("a11y={}", a11y.semantic_path));
        } else if !a11y.role.is_empty() {
            parts.push(format!("a11y_role={}", a11y.role));
        }
    }
    if !detail.source_loc.is_empty() {
        parts.push(format!("src={}", detail.source_loc));
    }
    parts.push(format!("primitives={}", detail.primitive_count));
    parts.join(" | ")
}

#[cfg(test)]
mod tests {
    use super::{
        BoxModelMetrics, ConsoleLevel, DEVTOOLS_DEFAULT_BOTTOM_HEIGHT,
        DEVTOOLS_DEFAULT_RIGHT_WIDTH, DEVTOOLS_FRAME_SEARCH_FOCUS_ID, DEVTOOLS_KEY_BASE,
        DEVTOOLS_MIN_BOTTOM_HEIGHT, DEVTOOLS_MIN_RIGHT_WIDTH, DevToolsAction,
        DevToolsContextAction, DevToolsDockSide, DevToolsEventFilter, DevToolsHitTarget,
        DevToolsLayoutSnapshot, DevToolsNodeItem, DevToolsPanel, DevToolsPerfStats,
        DevToolsPickMode, DevToolsSnapshot, DevToolsState, DevToolsStrings, DevToolsTab,
        DevToolsTargetWindow, EventTraceEntry, FrameInspectorTab, FrameNarrowDrawerTab,
        PerformanceSubView, PseudoStateKind, VramSelection, decode_devtools_key,
        devtools_capture_pass_row_key, devtools_capture_primitive_jump_key,
        devtools_capture_primitive_row_key, devtools_clear_overrides_key,
        devtools_close_button_key, devtools_copy_screenshot_key, devtools_copy_source_key,
        devtools_detail_scroll_key, devtools_dock_menu_key, devtools_dock_option_key,
        devtools_dock_toggle_key, devtools_event_filter_key, devtools_event_jump_key,
        devtools_event_row_key, devtools_events_clear_key, devtools_events_pause_key,
        devtools_exploded_view_button_key, devtools_force_state_toggle_key,
        devtools_forced_pseudo_state_key, devtools_panel_key, devtools_panel_tab_key,
        devtools_perf_capture_frame_key, devtools_perf_record_key, devtools_perf_refresh_tlsf_key,
        devtools_perf_scroll_key, devtools_perf_subview_key, devtools_pick_button_key,
        devtools_resize_handle_key, devtools_search_box_key, devtools_search_clear_key,
        devtools_search_next_key, devtools_search_prev_key, devtools_splitter_handle_key,
        devtools_style_filter_box_key, devtools_tab_key, devtools_target_window_button_key,
        devtools_target_window_item_key, devtools_target_window_menu_key,
        devtools_toggle_box_model_key, devtools_toggle_hit_regions_key,
        devtools_toggle_layout_bounds_key, devtools_toggle_violations_key, devtools_tree_row_key,
        devtools_tree_scroll_key, devtools_tree_toggle_key, devtools_violation_row_key,
        encode_devtools_key, is_devtools_key,
    };
    use rustc_hash::FxHashSet;
    use unbound_i18n::Locale;
    use unbound_math::{Rect, Vec2};
    use unbound_widgets::scroll::ScrollPersistence;

    fn sample_node(
        key: u64,
        parent_key: Option<u64>,
        depth: u16,
        has_children: bool,
        tag: &str,
        label: &str,
    ) -> DevToolsNodeItem {
        DevToolsNodeItem {
            key,
            parent_key,
            depth,
            has_children,
            tag: tag.to_owned(),
            label: label.to_owned(),
            semantic_id: None,
            display_name: None,
            tree_path: String::new(),
            world_rect: Rect::new(0.0, 0.0, 100.0, 32.0),
            clip_rect: None,
            primitive_count: 2,
            has_violation: false,
            is_hidden: false,
            is_portal: false,
            exploded_layer: 0,
            z_band: crate::ExplodedZBand::Flow,
        }
    }

    fn sample_tree() -> Vec<DevToolsNodeItem> {
        vec![
            sample_node(1, None, 0, true, "Window", "Main"),
            sample_node(2, Some(1), 1, true, "Toolbar", "Header"),
            sample_node(3, Some(2), 2, false, "Button", "SaveFile"),
            sample_node(4, Some(2), 2, false, "Button", "Cancel"),
            sample_node(5, Some(1), 1, true, "Sidebar", "Nav"),
            sample_node(6, Some(5), 2, false, "TextInput", "SearchUsers"),
        ]
    }

    #[test]
    fn devtools_keys_round_trip_and_reject_app_keys() {
        let static_cases = [
            (devtools_panel_key(), DevToolsHitTarget::Panel),
            (devtools_pick_button_key(), DevToolsHitTarget::PickButton),
            (
                devtools_exploded_view_button_key(),
                DevToolsHitTarget::ToggleExplodedViewButton,
            ),
            (
                devtools_dock_toggle_key(),
                DevToolsHitTarget::DockToggleButton,
            ),
            (devtools_dock_menu_key(), DevToolsHitTarget::DockMenu),
            (
                devtools_dock_option_key(DevToolsDockSide::Right),
                DevToolsHitTarget::DockMenuOption(DevToolsDockSide::Right),
            ),
            (
                devtools_dock_option_key(DevToolsDockSide::Bottom),
                DevToolsHitTarget::DockMenuOption(DevToolsDockSide::Bottom),
            ),
            (
                devtools_dock_option_key(DevToolsDockSide::Left),
                DevToolsHitTarget::DockMenuOption(DevToolsDockSide::Left),
            ),
            (
                devtools_dock_option_key(DevToolsDockSide::Undocked),
                DevToolsHitTarget::DockMenuOption(DevToolsDockSide::Undocked),
            ),
            (
                devtools_target_window_button_key(),
                DevToolsHitTarget::TargetWindowButton,
            ),
            (
                devtools_target_window_menu_key(),
                DevToolsHitTarget::TargetWindowMenu,
            ),
            (
                devtools_toggle_box_model_key(),
                DevToolsHitTarget::ToggleBoxModelButton,
            ),
            (
                devtools_toggle_violations_key(),
                DevToolsHitTarget::ToggleViolationsButton,
            ),
            (devtools_close_button_key(), DevToolsHitTarget::CloseButton),
            (devtools_search_box_key(), DevToolsHitTarget::SearchBox),
            (
                devtools_search_prev_key(),
                DevToolsHitTarget::SearchPrevButton,
            ),
            (
                devtools_search_next_key(),
                DevToolsHitTarget::SearchNextButton,
            ),
            (
                devtools_search_clear_key(),
                DevToolsHitTarget::SearchClearButton,
            ),
            (
                devtools_resize_handle_key(),
                DevToolsHitTarget::ResizeHandle,
            ),
            (
                devtools_splitter_handle_key(),
                DevToolsHitTarget::SplitterHandle,
            ),
            (
                devtools_tab_key(DevToolsTab::StylesAndLayout),
                DevToolsHitTarget::Tab(DevToolsTab::StylesAndLayout),
            ),
            (
                devtools_tab_key(DevToolsTab::A11y),
                DevToolsHitTarget::Tab(DevToolsTab::A11y),
            ),
            (
                devtools_tab_key(DevToolsTab::EventsAndHealth),
                DevToolsHitTarget::Tab(DevToolsTab::EventsAndHealth),
            ),
            (
                devtools_style_filter_box_key(),
                DevToolsHitTarget::StyleFilterBox,
            ),
            (
                devtools_force_state_toggle_key(),
                DevToolsHitTarget::ForceStateToggleButton,
            ),
            (
                devtools_forced_pseudo_state_key(PseudoStateKind::Hover),
                DevToolsHitTarget::ForcedPseudoStateCheckbox(PseudoStateKind::Hover),
            ),
            (
                devtools_forced_pseudo_state_key(PseudoStateKind::Active),
                DevToolsHitTarget::ForcedPseudoStateCheckbox(PseudoStateKind::Active),
            ),
            (
                devtools_forced_pseudo_state_key(PseudoStateKind::Focus),
                DevToolsHitTarget::ForcedPseudoStateCheckbox(PseudoStateKind::Focus),
            ),
            (
                devtools_forced_pseudo_state_key(PseudoStateKind::Disabled),
                DevToolsHitTarget::ForcedPseudoStateCheckbox(PseudoStateKind::Disabled),
            ),
            (
                devtools_clear_overrides_key(),
                DevToolsHitTarget::ClearOverridesButton,
            ),
            (
                devtools_toggle_layout_bounds_key(),
                DevToolsHitTarget::ToggleLayoutBoundsButton,
            ),
            (
                devtools_toggle_hit_regions_key(),
                DevToolsHitTarget::ToggleHitRegionsButton,
            ),
            (
                devtools_events_pause_key(),
                DevToolsHitTarget::EventsPauseButton,
            ),
            (
                devtools_events_clear_key(),
                DevToolsHitTarget::EventsClearButton,
            ),
            (
                devtools_event_filter_key(DevToolsEventFilter::All),
                DevToolsHitTarget::EventFilterChip(DevToolsEventFilter::All),
            ),
            (
                devtools_event_filter_key(DevToolsEventFilter::Pointer),
                DevToolsHitTarget::EventFilterChip(DevToolsEventFilter::Pointer),
            ),
            (
                devtools_event_filter_key(DevToolsEventFilter::Key),
                DevToolsHitTarget::EventFilterChip(DevToolsEventFilter::Key),
            ),
            (
                devtools_event_filter_key(DevToolsEventFilter::Focus),
                DevToolsHitTarget::EventFilterChip(DevToolsEventFilter::Focus),
            ),
            (
                devtools_event_filter_key(DevToolsEventFilter::Scroll),
                DevToolsHitTarget::EventFilterChip(DevToolsEventFilter::Scroll),
            ),
            (
                devtools_event_filter_key(DevToolsEventFilter::Action),
                DevToolsHitTarget::EventFilterChip(DevToolsEventFilter::Action),
            ),
            (
                devtools_copy_source_key(),
                DevToolsHitTarget::CopySourceButton,
            ),
        ];

        let mut seen = FxHashSet::default();
        for (key, target) in static_cases {
            assert!(is_devtools_key(key));
            assert_eq!(encode_devtools_key(target), key);
            assert_eq!(decode_devtools_key(key), Some(target));
            assert!(seen.insert(key), "duplicate static devtools key {key:#x}");
        }

        let row_key = devtools_tree_row_key(42);
        let toggle_key = devtools_tree_toggle_key(42);
        let violation_key = devtools_violation_row_key(7);
        let target_win_key = devtools_target_window_item_key(3);
        let event_row_key = devtools_event_row_key(11);
        let event_jump_key = devtools_event_jump_key(11);
        assert!(is_devtools_key(row_key));
        assert!(is_devtools_key(toggle_key));
        assert!(is_devtools_key(violation_key));
        assert!(is_devtools_key(target_win_key));
        assert!(is_devtools_key(event_row_key));
        assert!(is_devtools_key(event_jump_key));
        assert_ne!(row_key, toggle_key);
        assert_ne!(event_row_key, event_jump_key);
        assert_eq!(
            decode_devtools_key(row_key),
            Some(DevToolsHitTarget::TreeRow(42))
        );
        assert_eq!(
            decode_devtools_key(toggle_key),
            Some(DevToolsHitTarget::TreeToggle(42))
        );
        assert_eq!(
            decode_devtools_key(violation_key),
            Some(DevToolsHitTarget::ViolationRow(7))
        );
        assert_eq!(
            decode_devtools_key(target_win_key),
            Some(DevToolsHitTarget::TargetWindowItem(3))
        );
        assert_eq!(
            decode_devtools_key(event_row_key),
            Some(DevToolsHitTarget::EventRow(11))
        );
        assert_eq!(
            decode_devtools_key(event_jump_key),
            Some(DevToolsHitTarget::EventJumpTargetButton(11))
        );

        // 非 DevTools 命名空间键与未知静态编码必须返回 None。
        assert!(!is_devtools_key(0));
        assert!(!is_devtools_key(12345));
        assert!(!is_devtools_key(u64::MAX));
        assert_eq!(decode_devtools_key(0), None);
        assert_eq!(decode_devtools_key(DEVTOOLS_KEY_BASE | 0x00FF), None);
    }

    #[test]
    fn tree_expand_collapse_respects_root_default_and_manual_toggle() {
        let nodes = sample_tree();
        let viewport = Vec2::new(1280.0, 720.0);
        let mut state = DevToolsState::new();

        let initial: Vec<u64> = state
            .visible_tree_rows(&nodes)
            .iter()
            .map(|n| n.key)
            .collect();
        assert_eq!(initial, vec![1, 2, 5]);

        state.sync_default_roots(&nodes);
        state.apply_action(DevToolsAction::ToggleExpand(1), viewport);
        let collapsed: Vec<u64> = state
            .visible_tree_rows(&nodes)
            .iter()
            .map(|n| n.key)
            .collect();
        assert_eq!(collapsed, vec![1]);

        state.sync_default_roots(&nodes);
        assert_eq!(state.visible_tree_rows(&nodes).len(), 1);

        state.apply_action(DevToolsAction::ToggleExpand(1), viewport);
        state.apply_action(DevToolsAction::ToggleExpand(2), viewport);
        let expanded: Vec<u64> = state
            .visible_tree_rows(&nodes)
            .iter()
            .map(|n| n.key)
            .collect();
        assert_eq!(expanded, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn tree_search_keeps_ancestors_and_restores_expanded_state_losslessly() {
        let nodes = sample_tree();
        let viewport = Vec2::new(1280.0, 720.0);
        let mut state = DevToolsState::new();
        state.sync_default_roots(&nodes);
        state.apply_action(DevToolsAction::ToggleExpand(5), viewport);
        let before_expanded = state.expanded_keys.clone();
        let before_rows: Vec<u64> = state
            .visible_tree_rows(&nodes)
            .iter()
            .map(|n| n.key)
            .collect();
        assert_eq!(before_rows, vec![1, 2, 5, 6]);

        state.apply_action(
            DevToolsAction::SetSearchQuery("savefile".to_owned()),
            viewport,
        );
        let matched_by_label: Vec<u64> = state
            .visible_tree_rows(&nodes)
            .iter()
            .map(|n| n.key)
            .collect();
        assert_eq!(matched_by_label, vec![1, 2, 3]);

        state.apply_action(DevToolsAction::SetSearchQuery("#6".to_owned()), viewport);
        let matched_by_key: Vec<u64> = state
            .visible_tree_rows(&nodes)
            .iter()
            .map(|n| n.key)
            .collect();
        assert_eq!(matched_by_key, vec![1, 5, 6]);

        state.apply_action(
            DevToolsAction::SetSearchQuery("BUTTON".to_owned()),
            viewport,
        );
        let matched_by_tag: Vec<u64> = state
            .visible_tree_rows(&nodes)
            .iter()
            .map(|n| n.key)
            .collect();
        assert_eq!(matched_by_tag, vec![1, 2, 3, 4]);

        state.apply_action(DevToolsAction::SetSearchQuery(String::new()), viewport);
        assert_eq!(state.expanded_keys, before_expanded);
        let restored_rows: Vec<u64> = state
            .visible_tree_rows(&nodes)
            .iter()
            .map(|n| n.key)
            .collect();
        assert_eq!(restored_rows, before_rows);
    }

    #[test]
    fn four_dock_modes_and_top_level_viewport_split_math() {
        let viewport = Vec2::new(1000.0, 600.0);
        let mut state = DevToolsState::new();

        // 关闭状态下 content_viewport 占据完整视口。
        assert_eq!(
            state.content_viewport(viewport),
            Rect::new(0.0, 0.0, 1000.0, 600.0)
        );

        state.open = true;
        assert_eq!(state.dock, DevToolsDockSide::Right);
        assert_eq!(
            state.clamped_panel_size(viewport),
            DEVTOOLS_DEFAULT_RIGHT_WIDTH
        );

        // 即使设置了旧 top_inset，顶层切分模式下 Right 停靠仍从 y = 0.0 起铺满全高。
        state.top_inset = 36.0;
        assert_eq!(
            state.content_viewport(viewport),
            Rect::new(0.0, 0.0, 620.0, 600.0)
        );
        assert_eq!(
            state.panel_rect(viewport),
            Rect::new(620.0, 0.0, 380.0, 600.0)
        );

        // 拖拽放大超过 0.7 * viewport.x 时必须钳制到 700.0。
        state.apply_action(DevToolsAction::ResizeDelta(500.0), viewport);
        assert_eq!(state.clamped_panel_size(viewport), 700.0);
        assert_eq!(
            state.content_viewport(viewport),
            Rect::new(0.0, 0.0, 300.0, 600.0)
        );
        assert_eq!(
            state.panel_rect(viewport),
            Rect::new(300.0, 0.0, 700.0, 600.0)
        );

        // 拖拽缩小低于 240.0 时必须钳制到 240.0。
        state.apply_action(DevToolsAction::ResizeDelta(-900.0), viewport);
        assert_eq!(state.clamped_panel_size(viewport), DEVTOOLS_MIN_RIGHT_WIDTH);

        // Left 停靠：面板在左侧 [0, 380]，宿主在右侧 [380, 1000]。
        state.apply_action(
            DevToolsAction::SetDockSide(DevToolsDockSide::Left),
            viewport,
        );
        assert_eq!(
            state.panel_rect(viewport),
            Rect::new(0.0, 0.0, 380.0, 600.0)
        );
        assert_eq!(
            state.content_viewport(viewport),
            Rect::new(380.0, 0.0, 620.0, 600.0)
        );

        // Bottom 停靠：宿主在上方 [0, 320]，面板在下方 [320, 600]。
        state.apply_action(
            DevToolsAction::SetDockSide(DevToolsDockSide::Bottom),
            viewport,
        );
        assert_eq!(
            state.clamped_panel_size(viewport),
            DEVTOOLS_DEFAULT_BOTTOM_HEIGHT
        );
        assert_eq!(
            state.content_viewport(viewport),
            Rect::new(0.0, 0.0, 1000.0, 320.0)
        );
        assert_eq!(
            state.panel_rect(viewport),
            Rect::new(0.0, 320.0, 1000.0, 280.0)
        );

        state.apply_action(DevToolsAction::ResizeDelta(-500.0), viewport);
        assert_eq!(
            state.clamped_panel_size(viewport),
            DEVTOOLS_MIN_BOTTOM_HEIGHT
        );
        state.apply_action(DevToolsAction::ResizeDelta(600.0), viewport);
        assert_eq!(state.clamped_panel_size(viewport), 420.0);

        // Undocked 独立窗口模式：不切割宿主视口，且 panel_rect 填满独立窗口整窗。
        state.apply_action(
            DevToolsAction::SetDockSide(DevToolsDockSide::Undocked),
            viewport,
        );
        assert_eq!(
            state.content_viewport(viewport),
            Rect::new(0.0, 0.0, 1000.0, 600.0)
        );
        assert_eq!(
            state.panel_rect(viewport),
            Rect::new(0.0, 0.0, 1000.0, 600.0)
        );
    }

    #[test]
    fn keyboard_navigation_and_search_stepping_work() {
        let snapshot = DevToolsSnapshot {
            viewport: Vec2::new(1280.0, 720.0),
            nodes: sample_tree(),
            ..DevToolsSnapshot::default()
        };
        let viewport = snapshot.viewport;
        let mut state = DevToolsState::new();
        state.sync_default_roots(&snapshot.nodes);

        // Down 从空选中跳到根 1 -> 2 -> 5。
        assert!(state.navigate_tree_down(&snapshot));
        assert_eq!(state.selected_key, Some(1));
        assert!(state.navigate_tree_down(&snapshot));
        assert_eq!(state.selected_key, Some(2));

        // Right 展开折叠中的 Toolbar(2)，再按 Right 进入其首个子节点 Button(3)。
        assert!(state.navigate_tree_right(&snapshot));
        assert!(state.expanded_keys.contains(&2));
        assert_eq!(state.selected_key, Some(2));
        assert!(state.navigate_tree_right(&snapshot));
        assert_eq!(state.selected_key, Some(3));

        // Left 从叶节点 3 跳至父节点 2，再按 Left 折叠节点 2。
        assert!(state.navigate_tree_left(&snapshot));
        assert_eq!(state.selected_key, Some(2));
        assert!(state.navigate_tree_left(&snapshot));
        assert!(!state.expanded_keys.contains(&2));
        assert_eq!(state.selected_key, Some(2));

        // Up 回到根节点 1。
        assert!(state.navigate_tree_up(&snapshot));
        assert_eq!(state.selected_key, Some(1));
        assert!(!state.navigate_tree_up(&snapshot));

        // 搜索计数与前后回绕跳转。
        state.apply_action(
            DevToolsAction::SetSearchQuery("Button".to_owned()),
            viewport,
        );
        state.sync_search_matches(&snapshot);
        assert_eq!(state.search_match_count, 2);
        assert!(state.search_next_match(&snapshot));
        assert_eq!(state.selected_key, Some(3));
        assert_eq!(state.search_match_index, 0);
        assert!(state.search_next_match(&snapshot));
        assert_eq!(state.selected_key, Some(4));
        assert_eq!(state.search_match_index, 1);
        assert!(state.search_next_match(&snapshot));
        assert_eq!(state.selected_key, Some(3));
        assert_eq!(state.search_match_index, 0);
        assert!(state.search_prev_match(&snapshot));
        assert_eq!(state.selected_key, Some(4));
        assert_eq!(state.search_match_index, 1);

        state.clear_search();
        assert!(state.search_query().is_empty());
        assert_eq!(state.search_match_count, 0);
        assert_eq!(state.search_match_index, 0);
    }

    #[test]
    fn live_overrides_event_filtering_perf_history_and_layout_snapshot() {
        let viewport = Vec2::new(1280.0, 720.0);
        let mut state = DevToolsState::new();
        state.selected_key = Some(42);

        // H 键显隐覆写与伪状态强制。
        assert!(state.toggle_hide_selected());
        assert!(state.is_node_hidden(42));
        assert!(state.has_any_override_for(42));
        assert!(state.toggle_forced_state(42, PseudoStateKind::Hover));
        assert!(state.toggle_forced_state(42, PseudoStateKind::Focus));
        assert_eq!(
            state.forced_state_for(42).active_labels(),
            vec![":hover", ":focus"]
        );
        state.clear_all_overrides();
        assert!(!state.has_any_overrides());
        assert!(!state.is_node_hidden(42));

        // 120 帧性能环形历史统计。
        let mut stats = DevToolsPerfStats::default();
        for i in 1..=140 {
            stats.record_frame(i as f32 * 0.2, 200, 400, 30, 500);
        }
        assert_eq!(stats.frame_time_history_ms.len(), 120);
        assert!(stats.max_frame_ms >= 27.9);
        assert!(stats.p95_frame_ms > 20.0);
        assert_eq!(stats.hit_region_count, 30);
        assert_eq!(stats.glyph_count, 500);

        // 事件分类过滤。
        let events = vec![
            EventTraceEntry {
                event_kind: "PointerDown".to_owned(),
                target_key: 1,
                path: vec![1],
                stopped_at: None,
            },
            EventTraceEntry {
                event_kind: "KeyDown".to_owned(),
                target_key: 2,
                path: vec![2],
                stopped_at: None,
            },
            EventTraceEntry {
                event_kind: "FocusIn".to_owned(),
                target_key: 3,
                path: vec![3],
                stopped_at: None,
            },
            EventTraceEntry {
                event_kind: "MouseWheel".to_owned(),
                target_key: 4,
                path: vec![4],
                stopped_at: None,
            },
            EventTraceEntry {
                event_kind: "MenuAction".to_owned(),
                target_key: 5,
                path: vec![5],
                stopped_at: None,
            },
        ];
        state.event_filter = DevToolsEventFilter::Pointer;
        assert_eq!(state.filtered_event_indices(&events), vec![0]);
        state.event_filter = DevToolsEventFilter::Key;
        assert_eq!(state.filtered_event_indices(&events), vec![1]);
        state.event_filter = DevToolsEventFilter::Focus;
        assert_eq!(state.filtered_event_indices(&events), vec![2]);
        state.event_filter = DevToolsEventFilter::Scroll;
        assert_eq!(state.filtered_event_indices(&events), vec![3]);
        state.event_filter = DevToolsEventFilter::Action;
        assert_eq!(state.filtered_event_indices(&events), vec![4]);
        state.event_filter = DevToolsEventFilter::All;
        assert_eq!(state.filtered_event_indices(&events), vec![0, 1, 2, 3, 4]);

        // 多窗口目标与布局快照持久化。
        state.target_windows = vec![
            DevToolsTargetWindow {
                id: 10,
                title: "Main Window".to_owned(),
                is_active: true,
                is_ghost: false,
            },
            DevToolsTargetWindow {
                id: 20,
                title: "Inspector Preview".to_owned(),
                is_active: false,
                is_ghost: true,
            },
        ];
        assert_eq!(state.active_target_window().map(|w| w.id), Some(10));
        state.apply_action(DevToolsAction::SelectTargetWindow(20), viewport);
        assert_eq!(state.active_target_window().map(|w| w.id), Some(20));

        let snap = DevToolsLayoutSnapshot {
            dock_side: DevToolsDockSide::Left,
            panel_size: 410.0,
            split_ratio: 0.6,
            active_tab: DevToolsTab::EventsAndHealth,
            show_box_model: false,
            show_layout_bounds: true,
            show_hit_regions: true,
            show_health_overlay: false,
            open_panels: vec![DevToolsPanel::Elements, DevToolsPanel::Console],
            active_panel: DevToolsPanel::Console,
        };
        state.apply_layout_snapshot(&snap, viewport);
        assert_eq!(state.layout_snapshot(), snap);
    }

    #[test]
    fn scroll_persistence_is_explicitly_ephemeral_and_box_model_clamps_degenerate_sizes() {
        let state = DevToolsState::new();
        assert_eq!(state.tree_scroll_persistence, ScrollPersistence::Ephemeral);
        assert_eq!(
            state.detail_scroll_persistence,
            ScrollPersistence::Ephemeral
        );
        let tree_area = state.tree_scrollable_area(
            devtools_tree_scroll_key(),
            Rect::new(0.0, 0.0, 300.0, 200.0),
            900.0,
        );
        let detail_area = state.detail_scrollable_area(
            devtools_detail_scroll_key(),
            Rect::new(0.0, 200.0, 300.0, 200.0),
            500.0,
        );
        assert_ne!(tree_area.id, detail_area.id);
        assert_ne!(tree_area.id, devtools_panel_key());
        assert_ne!(detail_area.id, devtools_panel_key());
        assert!(is_devtools_key(tree_area.id));
        assert!(is_devtools_key(detail_area.id));
        assert_eq!(tree_area.persistence, ScrollPersistence::Ephemeral);
        assert_eq!(detail_area.persistence, ScrollPersistence::Ephemeral);

        let metrics = BoxModelMetrics::from_border_rect(
            Rect::new(100.0, 50.0, 200.0, 80.0),
            [8.0, 12.0, 8.0, 12.0],
            [2.0, 2.0, 2.0, 2.0],
            [10.0, 16.0, 10.0, 16.0],
        );
        assert_eq!(metrics.margin_rect, Rect::new(88.0, 42.0, 224.0, 96.0));
        assert_eq!(metrics.padding_rect, Rect::new(102.0, 52.0, 196.0, 76.0));
        assert_eq!(metrics.content_rect, Rect::new(118.0, 62.0, 164.0, 56.0));
        assert_eq!(metrics.content_size, Vec2::new(164.0, 56.0));

        let degenerate = BoxModelMetrics::from_border_rect(
            Rect::new(10.0, 20.0, 4.0, 0.0),
            [0.0; 4],
            [5.0; 4],
            [10.0; 4],
        );
        assert_eq!(degenerate.content_size, Vec2::ZERO);
        assert!(degenerate.padding_rect.size.x >= 0.0 && degenerate.padding_rect.size.y >= 0.0);
    }

    #[test]
    fn actions_update_state_machine_consistently() {
        let viewport = Vec2::new(1280.0, 720.0);
        let mut state = DevToolsState::new();
        state.open = true;

        state.apply_action(DevToolsAction::TogglePick, viewport);
        assert_eq!(state.pick_mode, DevToolsPickMode::Element);

        state.apply_action(DevToolsAction::SelectNode(99), viewport);
        assert_eq!(state.selected_key, Some(99));
        assert_eq!(state.pick_mode, DevToolsPickMode::Off);

        state.apply_action(DevToolsAction::HoverNode(Some(77)), viewport);
        assert_eq!(state.hovered_tree_key, Some(77));

        state.apply_action(DevToolsAction::ToggleBoxModel, viewport);
        state.apply_action(DevToolsAction::ToggleViolations, viewport);
        state.apply_action(DevToolsAction::ToggleLayoutBounds, viewport);
        state.apply_action(DevToolsAction::ToggleHitRegions, viewport);
        assert!(!state.show_box_model);
        assert!(!state.show_violations);
        assert!(state.show_layout_bounds);
        assert!(state.show_hit_regions);

        assert_eq!(
            DevToolsTab::ALL,
            [
                DevToolsTab::StylesAndLayout,
                DevToolsTab::A11y,
                DevToolsTab::EventsAndHealth,
            ]
        );
        state.apply_action(
            DevToolsAction::SelectTab(DevToolsTab::EventsAndHealth),
            viewport,
        );
        assert_eq!(state.active_tab, DevToolsTab::EventsAndHealth);

        state.apply_action(DevToolsAction::FocusSearch(true), viewport);
        assert!(state.search_focused);

        state.apply_action(DevToolsAction::JumpToViolation(55), viewport);
        assert_eq!(state.selected_key, Some(55));

        state.apply_action(DevToolsAction::Close, viewport);
        assert!(!state.open);
        assert_eq!(state.pick_mode, DevToolsPickMode::Off);
        assert!(!state.search_focused);
        assert!(!state.resizing);
        assert_eq!(state.hovered_tree_key, None);
    }

    #[test]
    fn selectable_span_hit_slice_and_context_menu_keys_work() {
        use super::{
            DevToolsSelectableSpan, DevToolsSpanSection, devtools_context_menu_item_key,
            devtools_context_menu_key, devtools_selectable_span_key,
        };

        let span_key = devtools_selectable_span_key(17);
        let menu_key = devtools_context_menu_key();
        let item_key = devtools_context_menu_item_key(5);
        assert!(is_devtools_key(span_key));
        assert!(is_devtools_key(menu_key));
        assert!(is_devtools_key(item_key));
        assert_eq!(
            decode_devtools_key(span_key),
            Some(DevToolsHitTarget::SelectableSpan(17))
        );
        assert_eq!(
            decode_devtools_key(menu_key),
            Some(DevToolsHitTarget::ContextMenu)
        );
        assert_eq!(
            decode_devtools_key(item_key),
            Some(DevToolsHitTarget::ContextMenuItem(5))
        );

        let span = DevToolsSelectableSpan {
            id: 0,
            rect: Rect::new(100.0, 20.0, 120.0, 22.0),
            text: "SaveButton".to_owned(),
            key_label: Some("Semantic ID".to_owned()),
            value_text: Some("SaveButton".to_owned()),
            tab_section: DevToolsSpanSection::StylesIdentity,
            char_xs: (0..=10).map(|i| (i as f32) * 8.0).collect(),
        };
        assert_eq!(span.char_count(), 10);
        assert_eq!(span.hit_char_index(90.0), 0);
        assert_eq!(span.hit_char_index(100.0), 0);
        assert_eq!(span.hit_char_index(103.0), 0);
        assert_eq!(span.hit_char_index(105.0), 1);
        assert_eq!(span.hit_char_index(132.0), 4);
        assert_eq!(span.hit_char_index(250.0), 10);
        assert_eq!(span.slice_chars(4, 0), "Save");
        assert_eq!(span.slice_chars(4, 10), "Button");
        let sel_rect = span
            .selection_rect(0, 4)
            .expect("non-empty selection must yield highlight rect");
        assert_eq!(sel_rect.origin.x, 100.0);
        assert_eq!(sel_rect.size.x, 32.0);
        assert!(span.selection_rect(3, 3).is_none());
    }

    #[test]
    fn tree_context_helpers_expand_collapse_select_parent_and_localize_menu() {
        use super::{
            DevToolsContextAction, DevToolsSnapshot, DevToolsStrings, DevToolsTextSelection,
        };

        let mut nodes = sample_tree();
        nodes[1].semantic_id = Some("MainToolbar".to_owned());
        nodes[1].display_name = Some("Header".to_owned());
        nodes[1].tree_path = "Window > MainToolbar".to_owned();
        let snapshot = DevToolsSnapshot {
            viewport: Vec2::new(1280.0, 720.0),
            nodes,
            ..DevToolsSnapshot::default()
        };

        let mut state = DevToolsState::new();
        assert!(state.expand_recursively(&snapshot, 0));
        assert!(state.expanded_keys.contains(&1));
        assert!(state.expanded_keys.contains(&2));
        assert!(state.expanded_keys.contains(&5));

        assert!(state.collapse_children(&snapshot, 1));
        assert!(!state.expanded_keys.contains(&2));
        assert!(state.expanded_keys.contains(&1));

        assert!(state.select_parent(&snapshot, 2));
        assert_eq!(state.selected_key, Some(2));
        assert!(!state.select_parent(&snapshot, 0));

        state.open_tree_context_menu_with_source(&snapshot, 1, Vec2::new(400.0, 200.0), true);
        assert!(state.context_menu.open);
        let en_strings = &DevToolsStrings::for_locale(Locale::EnUs);
        assert_eq!(
            state.context_menu.items[0].action,
            DevToolsContextAction::CopyDisplayName
        );
        assert_eq!(
            state.context_menu.items[0].label,
            en_strings.menu_copy_display_name
        );
        let exploded_item = state
            .context_menu
            .items
            .iter()
            .find(|item| item.action == DevToolsContextAction::ToggleExplodedView)
            .expect("tree context menu must include ToggleExplodedView");
        assert!(exploded_item.enabled);
        assert_eq!(exploded_item.label, en_strings.menu_toggle_exploded_view);
        assert!(!exploded_item.label.contains("Ctrl+Shift+E"));
        state.locale = Locale::ZhCn;
        state.refresh_context_menu_labels();
        let zh_strings = &DevToolsStrings::for_locale(Locale::ZhCn);
        let exploded_item_zh = state
            .context_menu
            .items
            .iter()
            .find(|item| item.action == DevToolsContextAction::ToggleExplodedView)
            .expect("refreshed tree context menu must preserve ToggleExplodedView");
        assert_eq!(exploded_item_zh.label, zh_strings.menu_toggle_exploded_view);
        assert!(!exploded_item_zh.label.contains("Ctrl+Shift+E"));
        state.locale = Locale::EnUs;
        state.refresh_context_menu_labels();
        assert!(!state.exploded_view_active);
        state.apply_action(DevToolsAction::ToggleExplodedView, Vec2::new(1280.0, 720.0));
        assert!(state.exploded_view_active);
        assert!(!state.context_menu.open);
        state.open_tree_context_menu_with_source(&snapshot, 1, Vec2::new(400.0, 200.0), true);
        assert!(
            state
                .context_menu
                .items
                .iter()
                .any(|item| item.action == DevToolsContextAction::ToggleHideElement)
        );

        state.locale = Locale::ZhCn;
        state.refresh_context_menu_labels();
        let zh_strings = &DevToolsStrings::for_locale(Locale::ZhCn);
        assert_eq!(
            state.context_menu.items[0].label,
            zh_strings.menu_copy_display_name
        );

        state.selectable_spans.push(super::DevToolsSelectableSpan {
            id: 9,
            rect: Rect::new(0.0, 0.0, 100.0, 20.0),
            text: "HelloWorld".to_owned(),
            key_label: Some("Label".to_owned()),
            value_text: Some("HelloWorld".to_owned()),
            tab_section: super::DevToolsSpanSection::StylesIdentity,
            char_xs: (0..=10).map(|i| (i as f32) * 6.0).collect(),
        });
        state.text_selection = Some(DevToolsTextSelection {
            span_id: 9,
            anchor: 0,
            focus: 5,
            dragging: false,
        });
        assert_eq!(state.selected_text().as_deref(), Some("Hello"));
        state.open_detail_context_menu(9, Vec2::new(50.0, 50.0));
        assert!(state.context_menu.open);
        assert!(state.context_menu.items[0].enabled);

        state.close_context_menu();
        assert!(!state.context_menu.open);
        assert!(state.context_menu.items.is_empty());
    }

    #[test]
    fn devtools_policy_capabilities_match_each_variant() {
        use super::DevToolsPolicy;

        // Enabled 策略开启全部入口（热键、Shift+右键、上下文菜单注入与空白区右键兜底）。
        assert!(DevToolsPolicy::Enabled.allows_hotkeys());
        assert!(DevToolsPolicy::Enabled.allows_shift_right_click());
        assert!(DevToolsPolicy::Enabled.injects_context_menu_item());
        assert!(DevToolsPolicy::Enabled.allows_blank_right_click());
        assert!(!DevToolsPolicy::Enabled.is_disabled());

        // HotkeyOnly 仅保留全局热键，不拦截 Shift+右键，也不注入上下文菜单。
        assert!(DevToolsPolicy::HotkeyOnly.allows_hotkeys());
        assert!(!DevToolsPolicy::HotkeyOnly.allows_shift_right_click());
        assert!(!DevToolsPolicy::HotkeyOnly.injects_context_menu_item());
        assert!(!DevToolsPolicy::HotkeyOnly.allows_blank_right_click());
        assert!(!DevToolsPolicy::HotkeyOnly.is_disabled());

        // Disabled 关闭全部入口。
        assert!(!DevToolsPolicy::Disabled.allows_hotkeys());
        assert!(!DevToolsPolicy::Disabled.allows_shift_right_click());
        assert!(!DevToolsPolicy::Disabled.injects_context_menu_item());
        assert!(!DevToolsPolicy::Disabled.allows_blank_right_click());
        assert!(DevToolsPolicy::Disabled.is_disabled());
    }

    #[test]
    fn performance_panel_and_subview_keys_round_trip() {
        for panel in DevToolsPanel::ALL {
            let key = devtools_panel_tab_key(panel);
            assert!(is_devtools_key(key));
            assert_eq!(
                decode_devtools_key(key),
                Some(DevToolsHitTarget::PanelTab(panel))
            );
            assert_eq!(encode_devtools_key(DevToolsHitTarget::PanelTab(panel)), key);
        }
        for view in PerformanceSubView::ALL {
            let key = devtools_perf_subview_key(view);
            assert!(is_devtools_key(key));
            assert_eq!(
                decode_devtools_key(key),
                Some(DevToolsHitTarget::PerfSubViewTab(view))
            );
            assert_eq!(
                encode_devtools_key(DevToolsHitTarget::PerfSubViewTab(view)),
                key
            );
        }
        assert_eq!(
            decode_devtools_key(devtools_perf_record_key()),
            Some(DevToolsHitTarget::PerfRecordButton)
        );
        assert_eq!(
            decode_devtools_key(devtools_perf_capture_frame_key()),
            Some(DevToolsHitTarget::PerfCaptureFrameButton)
        );
        assert_eq!(
            decode_devtools_key(devtools_perf_refresh_tlsf_key()),
            Some(DevToolsHitTarget::PerfRefreshTlsfButton)
        );
        assert_eq!(
            decode_devtools_key(devtools_capture_pass_row_key(3)),
            Some(DevToolsHitTarget::CapturePassRow(3))
        );
        assert_eq!(
            decode_devtools_key(devtools_capture_primitive_row_key(42)),
            Some(DevToolsHitTarget::CapturePrimitiveRow(42))
        );
        assert_eq!(
            decode_devtools_key(devtools_capture_primitive_jump_key(42)),
            Some(DevToolsHitTarget::CapturePrimitiveJumpButton(42))
        );
        assert!(is_devtools_key(devtools_perf_scroll_key()));
    }

    #[test]
    fn performance_panel_actions_and_ephemeral_scroll_contract() {
        let viewport = Vec2::new(1280.0, 720.0);
        let mut state = DevToolsState::new();
        assert_eq!(state.active_panel, DevToolsPanel::Elements);
        assert_eq!(state.active_perf_view, PerformanceSubView::Timeline);

        state.pick_mode = DevToolsPickMode::Element;
        state.apply_action(
            DevToolsAction::SelectPanel(DevToolsPanel::Performance),
            viewport,
        );
        assert_eq!(state.active_panel, DevToolsPanel::Performance);
        assert_eq!(state.pick_mode, DevToolsPickMode::Off);

        state.perf_scroll_y = 120.0;
        state.apply_action(
            DevToolsAction::SelectPerfSubView(PerformanceSubView::MemoryVram),
            viewport,
        );
        assert_eq!(state.active_perf_view, PerformanceSubView::MemoryVram);
        assert_eq!(state.perf_scroll_y, 0.0);

        state.apply_action(DevToolsAction::SelectPanel(DevToolsPanel::Frame), viewport);
        state.apply_action(DevToolsAction::SelectCapturedPass(1), viewport);
        assert_eq!(state.selected_capture_pass, Some(1));
        state.apply_action(DevToolsAction::SelectCapturedPrimitive(7), viewport);
        assert_eq!(state.selected_capture_primitive, Some(7));
        // 再次点击同一 Pass 取消筛选。
        state.apply_action(DevToolsAction::SelectCapturedPass(1), viewport);
        assert_eq!(state.selected_capture_pass, None);

        state.apply_action(DevToolsAction::JumpToElementByKey(99), viewport);
        assert_eq!(state.active_panel, DevToolsPanel::Elements);
        assert_eq!(state.selected_key, Some(99));

        let perf_area = state.perf_scrollable_area(
            devtools_perf_scroll_key(),
            Rect::new(0.0, 64.0, 800.0, 600.0),
            1200.0,
        );
        assert_eq!(perf_area.persistence, ScrollPersistence::Ephemeral);
    }

    #[test]
    fn copy_node_screenshot_menu_item_respects_clipped_out_and_locale() {
        let key = encode_devtools_key(DevToolsHitTarget::CopyScreenshotButton);
        assert_eq!(key, devtools_copy_screenshot_key());
        assert_eq!(
            decode_devtools_key(key),
            Some(DevToolsHitTarget::CopyScreenshotButton)
        );

        let visible_node = DevToolsNodeItem {
            tree_path: "Root/Card".to_owned(),
            world_rect: Rect::new(10.0, 10.0, 120.0, 60.0),
            clip_rect: Some(Rect::new(0.0, 0.0, 800.0, 600.0)),
            ..sample_node(0x101, None, 0, false, "Card", "Visible")
        };
        let clipped_node = DevToolsNodeItem {
            key: 0x102,
            clip_rect: Some(Rect::ZERO),
            ..visible_node.clone()
        };
        let snapshot = DevToolsSnapshot {
            nodes: vec![visible_node, clipped_node],
            ..DevToolsSnapshot::default()
        };
        let mut state = DevToolsState::new();
        state.locale = Locale::ZhCn;

        state.open_tree_context_menu_with_source(&snapshot, 0, Vec2::new(20.0, 20.0), false);
        let visible_item = state
            .context_menu
            .items
            .iter()
            .find(|i| i.action == DevToolsContextAction::CopyNodeScreenshot)
            .expect("CopyNodeScreenshot item must exist for visible node");
        assert!(visible_item.enabled);
        assert_eq!(
            visible_item.label,
            DevToolsStrings::for_locale(Locale::ZhCn).copy_screenshot
        );

        state.open_tree_context_menu_with_source(&snapshot, 1, Vec2::new(20.0, 20.0), false);
        let clipped_item = state
            .context_menu
            .items
            .iter()
            .find(|i| i.action == DevToolsContextAction::CopyNodeScreenshot)
            .expect("CopyNodeScreenshot item must exist for clipped node");
        assert!(!clipped_item.enabled);
    }

    #[test]
    fn exploded_z_band_aligns_with_layer_tier() {
        for tier in unbound_widgets::LayerTier::ALL {
            let exploded = crate::ExplodedZBand::from(tier);
            assert_eq!(crate::ExplodedZBand::from_z(tier.base()), exploded);
        }
        for band in [
            crate::ExplodedZBand::Flow,
            crate::ExplodedZBand::WindowOverlay,
            crate::ExplodedZBand::Popup,
            crate::ExplodedZBand::Modal,
            crate::ExplodedZBand::TopMost,
        ] {
            let tier = unbound_widgets::LayerTier::from(band);
            assert_eq!(crate::ExplodedZBand::from(tier), band);
        }
    }

    #[test]
    fn t09_behavior_gaps_roundtrip_and_state_invariants() {
        let vp = Vec2::new(1280.0, 800.0);
        let mut state = DevToolsState::new();

        // BG-01: 宽窄检视维度双向同步
        state.apply_action(
            DevToolsAction::FrameSelectInspectorTab(FrameInspectorTab::Resources),
            vp,
        );
        assert_eq!(
            state.frame.narrow_drawer_tab,
            FrameNarrowDrawerTab::Resources
        );
        state.apply_action(
            DevToolsAction::FrameSelectNarrowTab(FrameNarrowDrawerTab::Pixel),
            vp,
        );
        assert_eq!(state.frame.active_tab, FrameInspectorTab::Pixel);

        // BG-02: Frame 搜索框纳入统一 TextEditState
        state.apply_action(DevToolsAction::FrameSetSearchQuery("btn".to_owned()), vp);
        assert_eq!(state.frame.search_edit.text(), "btn");
        assert_eq!(state.frame.search_query, "btn");
        assert!(
            state
                .search_edit_for_focus(DEVTOOLS_FRAME_SEARCH_FOCUS_ID)
                .is_some()
        );
        state.apply_action(DevToolsAction::FrameClearSearch, vp);
        assert!(state.frame.search_edit.text().is_empty());

        // BG-04: Performance 清空与缩放重置
        state.perf_zoom = 2.5;
        state.apply_action(DevToolsAction::PerfResetZoom, vp);
        assert_eq!(state.perf_zoom, 1.0);

        // BG-05: Console 全关级别一键恢复
        state.apply_action(DevToolsAction::SetConsoleLevelMask(0), vp);
        assert_eq!(state.console_level_mask, 0);
        state.apply_action(DevToolsAction::ConsoleRestoreAllLevels, vp);
        assert_eq!(state.console_level_mask, ConsoleLevel::MASK_ALL);

        // BG-06: StyleFilterClearButton
        state.apply_action(DevToolsAction::SetStyleFilter("color".to_owned()), vp);
        state.apply_action(DevToolsAction::ClearStyleFilter, vp);
        assert!(state.style_filter_edit.text().is_empty());

        // BG-07: ClearAllOverrides 与 Undo
        state.toggle_hide_node(0x99);
        assert!(state.has_any_overrides());
        state.apply_action(DevToolsAction::ClearAllOverrides, vp);
        assert!(!state.has_any_overrides());
        state.apply_action(DevToolsAction::UndoClearOverrides, vp);
        assert!(state.has_any_overrides());

        // BG-08: HDR 重置与显式色调映射
        state.apply_action(DevToolsAction::FrameTexSetHdrExposure(3.0), vp);
        state.apply_action(DevToolsAction::FrameTexSetHdrGamma(1.5), vp);
        state.apply_action(
            DevToolsAction::FrameTexSetHdrToneMap(unbound_gpu::HdrToneMapOp::AgX),
            vp,
        );
        assert_eq!(state.frame.texture.tone_map, unbound_gpu::HdrToneMapOp::AgX);
        state.apply_action(DevToolsAction::FrameTexHdrReset, vp);
        assert_eq!(state.frame.texture.exposure_ev, 0.0);
        assert_eq!(state.frame.texture.gamma, 2.2);

        // BG-09: VRAM 清除选中/关闭预览
        state.vram.selection = Some(VramSelection::Resource(42));
        state.apply_action(DevToolsAction::VramClearSelection, vp);
        assert!(state.vram.selection.is_none());

        // 热区键编解码往返
        for target in [
            DevToolsHitTarget::StyleFilterClearButton,
            DevToolsHitTarget::ConsoleRestoreLevelsButton,
            DevToolsHitTarget::PerfClearButton,
            DevToolsHitTarget::PerfResetZoomButton,
            DevToolsHitTarget::FrameHistoryClearButton,
            DevToolsHitTarget::FrameHistoryDeleteOption(3),
            DevToolsHitTarget::FrameTexHdrReset,
            DevToolsHitTarget::FrameTexHdrToneMapOption(unbound_gpu::HdrToneMapOp::AgX),
            DevToolsHitTarget::VramClosePreviewButton,
            DevToolsHitTarget::UndoOverridesButton,
            DevToolsHitTarget::UndoConsoleButton,
            DevToolsHitTarget::UndoFrameHistoryButton,
        ] {
            let k = encode_devtools_key(target);
            assert_eq!(decode_devtools_key(k), Some(target));
        }

        // 末项面板禁关保护
        state.open_panels = vec![DevToolsPanel::Elements];
        assert!(!state.close_panel(DevToolsPanel::Elements));
        assert_eq!(
            state.normalized_open_panels(),
            vec![DevToolsPanel::Elements]
        );
    }

    #[test]
    fn devtools_dock_shell_preserves_state_across_three_modes() {
        use crate::{
            DEVTOOLS_PANEL_FOCUS_ID, DEVTOOLS_SEARCH_FOCUS_ID, DevToolsDockShell,
            DockShellFocusPolicy, DockShellMode, DockShellState,
        };

        let vp = Vec2::new(1440.0, 900.0);
        let mut inner = DevToolsState::new();
        inner.open = true;
        inner.active_panel = DevToolsPanel::Console;
        inner.active_tab = DevToolsTab::EventsAndHealth;
        inner.selected_key = Some(0xABCD);
        inner.search_edit.set_text("drawer_node");
        inner.style_filter_edit.set_text("padding");

        let mut shell: DevToolsDockShell =
            DockShellState::new(DockShellMode::Right, DEVTOOLS_PANEL_FOCUS_ID, inner)
                .with_focus_policy(DockShellFocusPolicy::ResetToContainerOnWindowChange);

        let right_layout = shell.compute_layout(vp);
        assert_eq!(right_layout.mode, DockShellMode::Right);
        assert!(right_layout.shell_rect.size.x > 0.0);
        assert!(right_layout.host_content_rect.size.x < vp.x);

        // Right -> Bottom：保持搜索框精确焦点与全部内部业务状态
        let t_bottom = shell.transition_mode(DockShellMode::Bottom, Some(DEVTOOLS_SEARCH_FOCUS_ID));
        assert!(!t_bottom.focus_handoff.crossed_window_boundary);
        assert_eq!(
            t_bottom.focus_handoff.target_focus,
            DEVTOOLS_SEARCH_FOCUS_ID
        );
        assert_eq!(shell.content.active_panel, DevToolsPanel::Console);
        assert_eq!(shell.content.active_tab, DevToolsTab::EventsAndHealth);
        assert_eq!(shell.content.selected_key, Some(0xABCD));
        assert_eq!(shell.content.search_edit.text(), "drawer_node");
        assert_eq!(shell.content.style_filter_edit.text(), "padding");

        // Bottom -> Undocked：跨窗口边界移交至容器根焦点，同时记录原控件焦点并完整保留内部状态
        let t_undocked =
            shell.transition_mode(DockShellMode::Undocked, Some(DEVTOOLS_SEARCH_FOCUS_ID));
        assert!(t_undocked.focus_handoff.crossed_window_boundary);
        assert_eq!(
            t_undocked.focus_handoff.previous_control_focus,
            Some(DEVTOOLS_SEARCH_FOCUS_ID)
        );
        assert_eq!(
            t_undocked.focus_handoff.target_focus,
            DEVTOOLS_PANEL_FOCUS_ID
        );
        assert_eq!(shell.content.search_edit.text(), "drawer_node");
        assert_eq!(shell.content.selected_key, Some(0xABCD));

        // 校验 DevToolsState::dock_shell_layout 与 DevToolsDockSide 转换往返
        shell.content.dock = DevToolsDockSide::from(shell.mode);
        assert_eq!(shell.content.dock, DevToolsDockSide::Undocked);
        let undocked_layout = shell.content.dock_shell_layout(Vec2::new(960.0, 640.0));
        assert_eq!(undocked_layout.resize_handle_rect, Rect::ZERO);
        assert_eq!(undocked_layout.shell_rect.size, Vec2::new(960.0, 640.0));
    }

    #[test]
    fn wave20_perf_stats_sanitizes_non_finite_metrics_and_enforces_ring_buffer_cap() {
        let mut stats = DevToolsPerfStats::default();
        // Simulate external overflow + non-finite injection into public history ring buffers.
        for _ in 0..(DevToolsPerfStats::MAX_HISTORY_FRAMES + 25) {
            stats.frame_time_history_ms.push_back(f32::NAN);
            stats.layout_time_history_us.push_back(1);
            stats.render_time_history_us.push_back(2);
        }
        stats.frame_time_history_ms.push_back(f32::INFINITY);
        stats.frame_time_history_ms.push_back(f32::NEG_INFINITY);

        stats.record_frame(16.0, 500, 800, 10, 20);
        assert_eq!(
            stats.frame_time_history_ms.len(),
            DevToolsPerfStats::MAX_HISTORY_FRAMES
        );
        assert_eq!(
            stats.layout_time_history_us.len(),
            DevToolsPerfStats::MAX_HISTORY_FRAMES
        );
        assert_eq!(
            stats.render_time_history_us.len(),
            DevToolsPerfStats::MAX_HISTORY_FRAMES
        );
        assert!(stats.avg_frame_ms.is_finite() && stats.avg_frame_ms >= 0.0);
        assert!(stats.p95_frame_ms.is_finite() && stats.p95_frame_ms >= 0.0);
        assert!(stats.max_frame_ms.is_finite() && stats.max_frame_ms >= 0.0);
        assert!((stats.max_frame_ms - 16.0).abs() < 1e-4);

        // sync_from_snapshot must sanitize NaN / ±Inf / negative values across all fields.
        let snap = unbound_widgets::PerformanceSnapshot {
            fps_1_percent_low: f32::NAN,
            budget_ms: f32::INFINITY,
            frame_ms: f32::NEG_INFINITY,
            frame_ms_avg: f32::INFINITY,
            frame_ms_p95: f32::NAN,
            cpu: crate::CpuStageTiming {
                tick_ms: f32::NAN,
                view_ms: f32::INFINITY,
                layout_ms: -4.0,
                upload_ms: 2.5,
                render_ms: f32::NEG_INFINITY,
            },
            gpu: Some(crate::GpuStageTiming {
                scatter_ms: f32::NAN,
                cull_ms: -1.0,
                sort_ms: 1.5,
                indirect_ms: f32::INFINITY,
                graphics_ms: 3.0,
                total_ms: f32::NAN,
            }),
            ..Default::default()
        };
        stats.sync_from_snapshot(&snap, 100, 200, 3, 4);
        assert_eq!(stats.fps_1_percent_low, 0.0);
        assert_eq!(stats.budget_ms, 0.0);
        assert_eq!(stats.cpu_timing.tick_ms, 0.0);
        assert_eq!(stats.cpu_timing.view_ms, 0.0);
        assert_eq!(stats.cpu_timing.layout_ms, 0.0);
        assert!((stats.cpu_timing.upload_ms - 2.5).abs() < 1e-5);
        assert_eq!(stats.cpu_timing.render_ms, 0.0);
        let gpu = stats.gpu_timing.expect("gpu timing preserved");
        assert_eq!(gpu.scatter_ms, 0.0);
        assert_eq!(gpu.cull_ms, 0.0);
        assert!((gpu.sort_ms - 1.5).abs() < 1e-5);
        assert_eq!(gpu.indirect_ms, 0.0);
        assert!((gpu.graphics_ms - 3.0).abs() < 1e-5);
        assert_eq!(gpu.total_ms, 0.0);
    }

    #[test]
    fn wave20_ancestor_chain_and_tree_forest_handle_cycles_and_filtered_has_children() {
        let n1 = sample_node(10, Some(20), 0, true, "Panel", "CycleA");
        let n2 = sample_node(20, Some(10), 1, true, "Panel", "CycleB");
        let cyclic = vec![n1, n2];
        let chain = crate::ancestor_chain_indices(&cyclic, Some(10));
        assert_eq!(
            chain,
            vec![1, 0],
            "2-node cycle must stop without duplicates"
        );

        // Filtered build_elements_tree_forest must compute has_children accurately in O(N).
        let root = sample_node(1, None, 0, true, "Root", "Window");
        let mid = sample_node(2, Some(1), 1, true, "Container", "Sidebar");
        let leaf = sample_node(3, Some(2), 2, false, "Button", "SaveButton");
        let sibling_branch = sample_node(4, Some(1), 1, true, "Container", "HiddenBranch");

        let snap = DevToolsSnapshot {
            nodes: vec![root, mid, leaf, sibling_branch],
            ..Default::default()
        };

        let mut state = DevToolsState::new();
        state.search_edit.set_text("#3");
        let (forest, _) = crate::tree_bridge::build_elements_tree_forest(&snap, &state);
        assert_eq!(forest.roots.len(), 1);
        assert!(forest.roots[0].has_children);
        let root_children = forest.children.get(&1).expect("root children");
        assert_eq!(root_children.len(), 1);
        assert_eq!(root_children[0].id, 2);
        assert!(root_children[0].has_children);
        let mid_children = forest.children.get(&2).expect("mid children");
        assert_eq!(mid_children.len(), 1);
        assert_eq!(mid_children[0].id, 3);
        assert!(!mid_children[0].has_children);
    }

    #[test]
    fn wave20_event_filter_and_zero_alloc_helpers_match_expected_semantics() {
        assert!(DevToolsEventFilter::Scroll.matches_event_kind("PointerWheelScroll"));
        assert!(!DevToolsEventFilter::Pointer.matches_event_kind("PointerWheelScroll"));
        assert!(DevToolsEventFilter::Pointer.matches_event_kind("MOUSE_CLICK"));
        assert!(DevToolsEventFilter::Key.matches_event_kind("IME_Composition"));
        assert!(DevToolsEventFilter::Focus.matches_event_kind("FocusBlur"));
        assert!(DevToolsEventFilter::Action.matches_event_kind("MenuCommand"));

        let mut hbuf = [0u8; 21];
        assert_eq!(crate::format_hash_u64(0, &mut hbuf), "#0");
        assert_eq!(
            crate::format_hash_u64(u64::MAX, &mut hbuf),
            "#18446744073709551615"
        );

        let mut ubuf = [0u8; 10];
        assert_eq!(crate::format_u32_stack(0, &mut ubuf), "0");
        assert_eq!(crate::format_u32_stack(u32::MAX, &mut ubuf), "4294967295");

        assert_eq!(
            crate::cmp_ascii_ignore_case("Alpha", "alpha"),
            std::cmp::Ordering::Equal
        );
        assert_eq!(
            crate::cmp_ascii_ignore_case("alpha", "Beta"),
            std::cmp::Ordering::Less
        );
    }

    #[test]
    fn wave20_take_host_frame_dt_ignores_non_finite_timestamps() {
        let mut state = DevToolsState::new();
        assert_eq!(state.take_host_frame_dt(10.0), 0.0);
        // Non-finite timestamp must return 0.0 without poisoning last_host_time_secs.
        assert_eq!(state.take_host_frame_dt(f64::NAN), 0.0);
        assert_eq!(state.take_host_frame_dt(f64::INFINITY), 0.0);
        assert_eq!(state.take_host_frame_dt(f64::NEG_INFINITY), 0.0);
        let dt = state.take_host_frame_dt(10.016);
        assert!((dt - 0.016).abs() < 1e-4, "dt={dt}");
    }

    #[test]
    fn wave20_frame_events_visible_and_forest_handle_search_and_cycles() {
        use unbound_gpu::{
            CaptureMode, DualLayerEpoch, PassEventKind, PassEventNode, RenderFrameCapture,
        };

        let mut capture = RenderFrameCapture::unavailable(
            CaptureMode::Inspect,
            1,
            DualLayerEpoch {
                device_epoch: 1,
                surface_epoch: 1,
            },
            (1280, 720),
        );
        capture.events = vec![
            PassEventNode {
                event_id: 100,
                parent_id: None,
                name: "MainPass".to_owned(),
                kind: PassEventKind::FrameRoot,
                start_mark: None,
                end_mark: None,
                gpu_ms: None,
                primitive_start: 0,
                primitive_count: 10,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
            PassEventNode {
                event_id: 101,
                parent_id: Some(100),
                name: "DrawQuad_Hero".to_owned(),
                kind: PassEventKind::UiPass {
                    pass_index: 0,
                    min_z: 0,
                    max_z: 10,
                },
                start_mark: None,
                end_mark: None,
                gpu_ms: None,
                primitive_start: 0,
                primitive_count: 4,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
            // Cyclic pair 200 <-> 201 to verify cycle protection in both resolvers.
            PassEventNode {
                event_id: 200,
                parent_id: Some(201),
                name: "CycleNodeA".to_owned(),
                kind: PassEventKind::FrameRoot,
                start_mark: None,
                end_mark: None,
                gpu_ms: None,
                primitive_start: 0,
                primitive_count: 0,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
            PassEventNode {
                event_id: 201,
                parent_id: Some(200),
                name: "CycleNodeB".to_owned(),
                kind: PassEventKind::FrameRoot,
                start_mark: None,
                end_mark: None,
                gpu_ms: None,
                primitive_start: 0,
                primitive_count: 0,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
        ];

        let mut state = DevToolsState::new();
        state.frame.search_query = "hero".to_owned();
        let vis = crate::frame_emit::resolve_visible_frame_events(&capture, &state);
        assert_eq!(vis, vec![(1, 1)]);

        // Search by numeric event_id.
        state.frame.search_query = "101".to_owned();
        let vis_by_id = crate::frame_emit::resolve_visible_frame_events(&capture, &state);
        assert_eq!(vis_by_id, vec![(1, 1)]);

        // Tree forest preserves ancestor on search and terminates cleanly on cycles.
        let (forest, _) = crate::tree_bridge::build_frame_events_tree_forest(&capture, "HERO");
        assert_eq!(forest.roots.len(), 1);
        assert_eq!(forest.roots[0].id, 100);
        assert!(forest.roots[0].has_children);
        let children = forest.children.get(&100).expect("pass children");
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].id, 101);

        let (cyclic_forest, _) = crate::tree_bridge::build_frame_events_tree_forest(&capture, "");
        assert!(!cyclic_forest.roots.is_empty());
    }
}
