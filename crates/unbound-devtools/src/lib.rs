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

pub const DEVTOOLS_TREE_ROW_HEIGHT: f32 = 24.0;

pub const DEVTOOLS_FOCUS_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0001);
pub const DEVTOOLS_PANEL_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0001);
pub const DEVTOOLS_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0002);
pub const DEVTOOLS_STYLE_FILTER_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0003);
pub const DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0004);
pub const DEVTOOLS_VRAM_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0005);
pub const DEVTOOLS_ELEMENTS_TREE_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0010);
pub const DEVTOOLS_ELEMENTS_TREE_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0010);
pub const DEVTOOLS_ELEMENTS_DETAIL_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0011);
pub const DEVTOOLS_ELEMENTS_TABS_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0012);
pub const DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0013);
pub const DEVTOOLS_ELEMENTS_EVENTS_LIST_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0014);
pub const DEVTOOLS_PERF_TABS_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0020);
pub const DEVTOOLS_PERF_LIST_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0021);
pub const DEVTOOLS_PERF_LIST_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0021);
pub const DEVTOOLS_CONSOLE_CHIPS_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0030);
pub const DEVTOOLS_CONSOLE_LIST_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0031);
pub const DEVTOOLS_CONSOLE_LIST_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0031);
pub const DEVTOOLS_VRAM_TOOLBAR_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0101);
pub const DEVTOOLS_VRAM_LIST_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0110);
pub const DEVTOOLS_VRAM_LIST_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0111);
pub const DEVTOOLS_VRAM_PREVIEW_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0120);
pub const DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0121);
pub const DEVTOOLS_VRAM_PROPS_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0130);
pub const DEVTOOLS_VRAM_PROPS_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0131);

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

pub const DEVTOOLS_KEY_BASE: u64 = 0xDEAD_7001_0000_0000;
pub const DEVTOOLS_KEY_MASK: u64 = 0xFFFF_FFFF_0000_0000;
pub const DEVTOOLS_KEY_KIND_MASK: u64 = 0x0000_0000_FF00_0000;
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

pub const DEVTOOLS_INSPECT_CONTEXT_MENU_ID: &str = "devtools.inspect_element";
pub const BUILTIN_COPY_SCREENSHOT_MENU_ID: &str = "builtin.copy_screenshot";

pub const DEVTOOLS_FRAME_SEARCH_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0006);
pub const DEVTOOLS_FRAME_EVENTS_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0140);
pub const DEVTOOLS_FRAME_EVENTS_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0141);
pub const DEVTOOLS_FRAME_CANVAS_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0142);
pub const DEVTOOLS_FRAME_CANVAS_FOCUS_ID: unbound_input::FocusId =
    unbound_input::FocusId::new(0xDE07_0001_0000_0143);
pub const DEVTOOLS_FRAME_INSPECTOR_LANDMARK_SCOPE_ID: unbound_input::ScopeId =
    unbound_input::ScopeId::from_raw(0xDE07_0001_0000_0144);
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
const STATIC_VRAM_STACKED_SEG_BASE: u64 = 0x0052;
const STATIC_VRAM_VIEW_TREE: u64 = 0x005E;
const STATIC_VRAM_VIEW_LIST: u64 = 0x005F;
const STATIC_VRAM_SEARCH_BOX: u64 = 0x0060;
const STATIC_VRAM_SEARCH_CLEAR: u64 = 0x0061;
const STATIC_VRAM_CAT_DROPDOWN: u64 = 0x0062;
const STATIC_VRAM_CAT_CLEAR: u64 = 0x0063;
const STATIC_VRAM_CAT_OPT_ALL: u64 = 0x0064;
const STATIC_VRAM_CAT_OPT_BASE: u64 = 0x0065;
const STATIC_VRAM_SORT_DROPDOWN: u64 = 0x0071;
const STATIC_VRAM_SORT_COL_BASE: u64 = 0x0072;
const STATIC_VRAM_REFRESH: u64 = 0x0076;
const STATIC_VRAM_FREEZE: u64 = 0x0077;
const STATIC_VRAM_COPY_MD: u64 = 0x0078;
const STATIC_VRAM_COPY_JSON: u64 = 0x0079;
const STATIC_VRAM_PREVIEW_CANVAS: u64 = 0x007A;
const STATIC_VRAM_ZOOM_FIT: u64 = 0x007B;
const STATIC_VRAM_ZOOM_1_1: u64 = 0x007C;
const STATIC_VRAM_CH_BASE: u64 = 0x007D;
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
const STATIC_FRAME_CH_BASE: u64 = 0x00A9;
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
const STATIC_PANEL_CLOSE_BASE: u64 = 0x00D2;
const STATIC_PANEL_ADD_ITEM_BASE: u64 = 0x00D7;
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
const STATIC_FRAME_HDR_TONEMAP_OP_BASE: u64 = 0x00E7;

pub const DEVTOOLS_DEFAULT_RIGHT_WIDTH: f32 = 380.0;
pub const DEVTOOLS_DEFAULT_LEFT_WIDTH: f32 = DEVTOOLS_DEFAULT_RIGHT_WIDTH;
pub const DEVTOOLS_DEFAULT_BOTTOM_HEIGHT: f32 = 280.0;
pub const DEVTOOLS_MIN_RIGHT_WIDTH: f32 = 240.0;
pub const DEVTOOLS_MIN_LEFT_WIDTH: f32 = DEVTOOLS_MIN_RIGHT_WIDTH;
pub const DEVTOOLS_MIN_BOTTOM_HEIGHT: f32 = 180.0;
pub const DEVTOOLS_MIN_HOST_WIDTH: f32 = 240.0;
pub const DEVTOOLS_MIN_HOST_HEIGHT: f32 = 180.0;
pub const DEVTOOLS_MAX_VIEWPORT_RATIO: f32 = 0.7;
pub const DEVTOOLS_DEFAULT_SPLIT_RATIO: f32 = 0.52;
pub const DEVTOOLS_MIN_SPLIT_RATIO: f32 = 0.2;
pub const DEVTOOLS_MAX_SPLIT_RATIO: f32 = 0.8;
pub const DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO: f32 = 0.48;
pub const DEVTOOLS_FRAME_DEFAULT_LEFT_SPLIT_RATIO: f32 = 0.26;
pub const DEVTOOLS_FRAME_DEFAULT_RIGHT_SPLIT_RATIO: f32 = 0.28;
pub const DEVTOOLS_FRAME_MIN_LEFT_SPLIT_RATIO: f32 = 0.18;
pub const DEVTOOLS_FRAME_MAX_LEFT_SPLIT_RATIO: f32 = 0.45;
pub const DEVTOOLS_FRAME_MIN_RIGHT_SPLIT_RATIO: f32 = 0.22;
pub const DEVTOOLS_FRAME_MAX_RIGHT_SPLIT_RATIO: f32 = 0.50;
pub const DEVTOOLS_RESIZE_KEYBOARD_STEP_PX: f32 = 24.0;
pub const DEVTOOLS_RESIZE_KEYBOARD_FINE_STEP_PX: f32 = 8.0;
pub const DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO: f32 = 0.04;
pub const DEVTOOLS_SPLITTER_KEYBOARD_FINE_STEP_RATIO: f32 = 0.01;
pub const DEVTOOLS_PERF_HISTORY_CAPACITY: usize = 120;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsPolicy {
    #[default]
    Enabled,
    HotkeyOnly,
    Disabled,
}

impl DevToolsPolicy {
    #[must_use]
    pub const fn allows_hotkeys(self) -> bool {
        matches!(self, Self::Enabled | Self::HotkeyOnly)
    }

    #[must_use]
    pub const fn allows_shift_right_click(self) -> bool {
        matches!(self, Self::Enabled)
    }

    #[must_use]
    pub const fn injects_context_menu_item(self) -> bool {
        matches!(self, Self::Enabled)
    }

    #[must_use]
    pub const fn allows_blank_right_click(self) -> bool {
        matches!(self, Self::Enabled)
    }

    #[must_use]
    pub const fn is_disabled(self) -> bool {
        matches!(self, Self::Disabled)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsDockSide {
    #[default]
    Right,
    Bottom,
    Left,
    Undocked,
}

pub use unbound_widgets::{
    DockShellConfig, DockShellDesc, DockShellFocusHandoff, DockShellFocusPolicy, DockShellLayout,
    DockShellMode, DockShellState, DockShellTransition, emit_dock_shell_chrome,
    plan_dock_shell_focus_handoff,
};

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
    pub const ALL: [Self; 4] = [Self::Undocked, Self::Left, Self::Bottom, Self::Right];

    #[must_use]
    pub const fn default_size(self) -> f32 {
        match self {
            Self::Right => DEVTOOLS_DEFAULT_RIGHT_WIDTH,
            Self::Left => DEVTOOLS_DEFAULT_LEFT_WIDTH,
            Self::Bottom => DEVTOOLS_DEFAULT_BOTTOM_HEIGHT,
            Self::Undocked => DEVTOOLS_DEFAULT_RIGHT_WIDTH,
        }
    }

    #[must_use]
    pub const fn min_size(self) -> f32 {
        match self {
            Self::Right => DEVTOOLS_MIN_RIGHT_WIDTH,
            Self::Left => DEVTOOLS_MIN_LEFT_WIDTH,
            Self::Bottom => DEVTOOLS_MIN_BOTTOM_HEIGHT,
            Self::Undocked => DEVTOOLS_MIN_RIGHT_WIDTH,
        }
    }

    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Right => Self::Bottom,
            Self::Bottom | Self::Left | Self::Undocked => Self::Right,
        }
    }

    #[must_use]
    pub const fn is_docked(self) -> bool {
        !matches!(self, Self::Undocked)
    }

    #[must_use]
    pub const fn is_horizontal_split(self) -> bool {
        matches!(self, Self::Bottom | Self::Undocked)
    }

    #[must_use]
    pub const fn short_label(self, strings: &DevToolsStrings) -> &'static str {
        match self {
            Self::Right => strings.dock_right,
            Self::Bottom => strings.dock_bottom,
            Self::Left => strings.dock_left,
            Self::Undocked => strings.dock_undocked,
        }
    }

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevToolsTargetWindow {
    pub id: u64,
    pub title: String,
    pub is_active: bool,
    pub is_ghost: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DevToolsLayoutSnapshot {
    pub dock_side: DevToolsDockSide,
    pub panel_size: f32,
    pub split_ratio: f32,
    pub active_tab: DevToolsTab,
    pub show_box_model: bool,
    pub show_layout_bounds: bool,
    pub show_hit_regions: bool,
    pub show_health_overlay: bool,
    pub open_panels: Vec<DevToolsPanel>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PseudoStateKind {
    Hover,
    Active,
    Focus,
    Disabled,
}

impl PseudoStateKind {
    pub const ALL: [Self; 4] = [Self::Hover, Self::Active, Self::Focus, Self::Disabled];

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForcedPseudoStates {
    pub hover: bool,
    pub active: bool,
    pub focus: bool,
    pub disabled: bool,
}

impl ForcedPseudoStates {
    #[must_use]
    pub const fn any(&self) -> bool {
        self.hover || self.active || self.focus || self.disabled
    }

    #[must_use]
    pub const fn get(&self, kind: PseudoStateKind) -> bool {
        match kind {
            PseudoStateKind::Hover => self.hover,
            PseudoStateKind::Active => self.active,
            PseudoStateKind::Focus => self.focus,
            PseudoStateKind::Disabled => self.disabled,
        }
    }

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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsEventFilter {
    #[default]
    All,
    Pointer,
    Key,
    Focus,
    Scroll,
    Action,
}

impl DevToolsEventFilter {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Pointer,
        Self::Key,
        Self::Focus,
        Self::Scroll,
        Self::Action,
    ];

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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevToolsPerfStats {
    pub frame_time_history_ms: VecDeque<f32>,
    pub layout_time_history_us: VecDeque<u64>,
    pub render_time_history_us: VecDeque<u64>,
    pub last_render_us: u64,
    pub hit_region_count: usize,
    pub glyph_count: usize,
    pub p95_frame_ms: f32,
    pub max_frame_ms: f32,
    pub avg_frame_ms: f32,
    pub fps_1_percent_low: f32,
    pub budget_ms: f32,
    pub cpu_timing: CpuStageTiming,
    pub gpu_timing: Option<GpuStageTiming>,
}

impl DevToolsPerfStats {
    pub const MAX_HISTORY_FRAMES: usize = DEVTOOLS_PERF_HISTORY_CAPACITY;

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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsPanel {
    #[default]
    Elements,
    Console,
    Performance,
    Frame,
    Vram,
}

impl DevToolsPanel {
    pub const ALL: [Self; 5] = [
        Self::Elements,
        Self::Console,
        Self::Performance,
        Self::Frame,
        Self::Vram,
    ];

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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsPickMode {
    #[default]
    Off,
    Element,
    Pixel,
}

impl DevToolsPickMode {
    #[must_use]
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::Off)
    }

    #[must_use]
    pub const fn is_element(self) -> bool {
        matches!(self, Self::Element)
    }

    #[must_use]
    pub const fn is_pixel(self) -> bool {
        matches!(self, Self::Pixel)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameInspectorTab {
    #[default]
    Pipeline,
    Resources,
    Pixel,
}

impl FrameInspectorTab {
    pub const ALL: [Self; 3] = [Self::Pipeline, Self::Resources, Self::Pixel];
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameNarrowDrawerTab {
    #[default]
    Events,
    Pipeline,
    Resources,
    Pixel,
}

impl FrameNarrowDrawerTab {
    pub const ALL: [Self; 4] = [Self::Events, Self::Pipeline, Self::Resources, Self::Pixel];
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameHistorySummary {
    pub capture_id: u64,
    pub frame_index: u64,
    pub viewport_extent: (u32, u32),
    pub total_gpu_ms: Option<f32>,
    pub pinned: bool,
    pub mode: unbound_gpu::CaptureMode,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameCompareTarget {
    #[default]
    Auto,
    FinalColor,
    PreviousEvent,
    RtSnapshot(usize),
    HistoryCapture(u64),
}

#[derive(Clone, Debug)]
pub struct FrameInspectorState {
    pub active_tab: FrameInspectorTab,
    pub narrow_drawer_tab: FrameNarrowDrawerTab,
    pub selected_capture_id: Option<u64>,
    pub selected_event_id: Option<u32>,
    pub selected_rt_snapshot: Option<usize>,
    pub selected_pixel: Option<[u32; 2]>,
    pub collapsed_event_ids: FxHashSet<u32>,
    pub search_query: String,
    pub search_edit: TextEditState,
    pub search_focused: bool,
    pub history_dropdown_open: bool,
    pub left_split_ratio: f32,
    pub right_split_ratio: f32,
    pub events_tree: crate::tree_bridge::DevToolsTreeState,
    pub pending_reveal_event_id: Option<u32>,
    pub events_scroll: ScrollState,
    pub events_scroll_persistence: ScrollPersistence,
    pub inspector_scroll: ScrollState,
    pub inspector_scroll_persistence: ScrollPersistence,
    pub texture: TextureInspectorState,
    pub replay_before_event: bool,
    pub compare_target_b: FrameCompareTarget,
    pub compare_slot_b_menu_open: bool,
    pub pipeline_indirect_expanded: bool,
    pub toast: Option<(String, u8)>,
}

impl Default for FrameInspectorState {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameInspectorState {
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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum VramViewMode {
    #[default]
    Tree,
    List,
}

impl VramViewMode {
    pub const ALL: [Self; 2] = [Self::Tree, Self::List];
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum VramSortBy {
    #[default]
    Bytes,
    Name,
    Format,
    Category,
}

impl VramSortBy {
    pub const ALL: [Self; 4] = [Self::Bytes, Self::Name, Self::Format, Self::Category];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Bytes => 0,
            Self::Name => 1,
            Self::Format => 2,
            Self::Category => 3,
        }
    }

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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum VramSortOrder {
    #[default]
    Desc,
    Asc,
}

impl VramSortOrder {
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::Desc => Self::Asc,
            Self::Asc => Self::Desc,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum VramChannelFilter {
    #[default]
    Rgba,
    Rgb,
    Red,
    Green,
    Blue,
    Alpha,
    Luma,
}

impl VramChannelFilter {
    pub const ALL: [Self; 7] = [
        Self::Rgba,
        Self::Rgb,
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::Alpha,
        Self::Luma,
    ];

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VramExportFormat {
    Markdown,
    Json,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VramSelection {
    Category(VramCategory),
    Resource(u64),
    SubItem {
        resource_id: u64,
        sub_item_index: u32,
    },
    UncapPage(u64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum VramExportState {
    #[default]
    Idle,
    InProgress {
        resource_id: u64,
    },
    Completed {
        message: String,
        frames_remaining: u8,
    },
    Failed {
        message: String,
        frames_remaining: u8,
    },
}

#[derive(Clone, Debug)]
pub struct VramInspectorState {
    pub view_mode: VramViewMode,
    pub sort_by: VramSortBy,
    pub sort_order: VramSortOrder,
    pub category_filter: Option<VramCategory>,
    pub search_edit: TextEditState,
    pub search_focused: bool,
    pub category_dropdown_open: bool,
    pub sort_dropdown_open: bool,
    pub channel_dropdown_open: bool,
    pub frozen: bool,
    pub split_ratio: f32,
    pub expanded_categories: FxHashSet<VramCategory>,
    pub initialized_categories: FxHashSet<VramCategory>,
    pub expanded_pages: FxHashSet<u64>,
    pub uncapped_pages: FxHashSet<u64>,
    pub selection: Option<VramSelection>,
    pub multi_selection: FxHashSet<VramSelection>,
    pub selection_anchor: Option<VramSelection>,
    pub hovered_category: Option<VramCategory>,
    pub hovered_sub_item: Option<u32>,
    pub zoom: f32,
    pub fit_mode: bool,
    pub pan: Vec2,
    pub panning: bool,
    pub channel: VramChannelFilter,
    pub checkerboard: bool,
    pub overlay_bounds: bool,
    pub auto_center_sub_item: bool,
    pub last_canvas_click_ms: Option<u64>,
    pub export_state: VramExportState,
    pub pending_scroll_to_selection: bool,
    pub resource_tree: crate::tree_bridge::DevToolsTreeState,
    pub list_scroll: ScrollState,
    pub list_scroll_persistence: ScrollPersistence,
    pub props_scroll: ScrollState,
    pub props_scroll_persistence: ScrollPersistence,
}

impl Default for VramInspectorState {
    fn default() -> Self {
        Self::new()
    }
}

impl VramInspectorState {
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

    #[must_use]
    pub fn search_query(&self) -> &str {
        self.search_edit.committed_text()
    }

    #[must_use]
    pub fn is_selected(&self, target: VramSelection) -> bool {
        self.selection == Some(target) || self.multi_selection.contains(&target)
    }

    pub fn select_single(&mut self, target: VramSelection) {
        self.selection = Some(target);
        self.selection_anchor = Some(target);
        self.multi_selection.clear();
        self.multi_selection.insert(target);
    }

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

    pub fn sync_default_categories(&mut self, snapshot: &GpuVramInventorySnapshot) {
        for cat in VramCategory::ALL {
            if snapshot.bytes_for(cat) > 0 && self.initialized_categories.insert(cat) {
                self.expanded_categories.insert(cat);
            }
        }
    }
}

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ConsoleLevel {
    Trace,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl ConsoleLevel {
    pub const BIT_TRACE: u8 = 1 << 0;
    pub const BIT_DEBUG: u8 = 1 << 1;
    pub const BIT_INFO: u8 = 1 << 2;
    pub const BIT_WARN: u8 = 1 << 3;
    pub const BIT_ERROR: u8 = 1 << 4;
    pub const MASK_ALL: u8 =
        Self::BIT_TRACE | Self::BIT_DEBUG | Self::BIT_INFO | Self::BIT_WARN | Self::BIT_ERROR;
    pub const MASK_DEFAULT: u8 =
        Self::BIT_DEBUG | Self::BIT_INFO | Self::BIT_WARN | Self::BIT_ERROR;
    pub const ALL: [Self; 5] = [
        Self::Error,
        Self::Warn,
        Self::Info,
        Self::Debug,
        Self::Trace,
    ];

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

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsoleSource {
    Stdout,
    Stderr,
    Log,
    Tracing,
}

impl ConsoleSource {
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Stdout => 0,
            Self::Stderr => 1,
            Self::Log => 2,
            Self::Tracing => 3,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
            Self::Log => "log",
            Self::Tracing => "tracing",
        }
    }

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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsoleSourceFilter {
    #[default]
    All,
    Stdout,
    Stderr,
    Log,
    Tracing,
}

impl ConsoleSourceFilter {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Stdout,
        Self::Stderr,
        Self::Log,
        Self::Tracing,
    ];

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevToolsConsoleEntry {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub source: ConsoleSource,
    pub level: ConsoleLevel,
    pub target: String,
    pub raw_text: String,
    pub plain_text: String,
    pub spans: Vec<AnsiSpan>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevToolsConsoleStats {
    pub total_entries: usize,
    pub dropped_entries: u64,
    pub latest_seq: u64,
    pub error_count: u32,
    pub warn_count: u32,
    pub unread_error_count: u32,
    pub unread_warn_count: u32,
    pub capture_active: bool,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PerformanceSubView {
    #[default]
    Timeline,
    MemoryVram,
}

impl PerformanceSubView {
    pub const ALL: [Self; 2] = [Self::Timeline, Self::MemoryVram];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Timeline => "Timeline",
            Self::MemoryVram => "Memory & VRAM",
        }
    }

    #[must_use]
    pub const fn localized_label(self, strings: &DevToolsStrings) -> &'static str {
        match self {
            Self::Timeline => strings.perf_subview_timeline,
            Self::MemoryVram => strings.perf_subview_memory_vram,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsTab {
    #[default]
    StylesAndLayout,
    A11y,
    EventsAndHealth,
}

impl DevToolsTab {
    pub const ALL: [Self; 3] = [Self::StylesAndLayout, Self::A11y, Self::EventsAndHealth];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::StylesAndLayout => "Styles & Layout",
            Self::A11y => "A11y",
            Self::EventsAndHealth => "Events & Health",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DevToolsHitTarget {
    Panel,
    PickButton,
    ToggleExplodedViewButton,
    ToggleInspectInterceptButton,
    DockToggleButton,
    DockMenu,
    DockMenuOption(DevToolsDockSide),
    TargetWindowButton,
    TargetWindowMenu,
    TargetWindowItem(usize),
    ToggleBoxModelButton,
    ToggleViolationsButton,
    CloseButton,
    SearchBox,
    SearchPrevButton,
    SearchNextButton,
    SearchClearButton,
    ResizeHandle,
    SplitterHandle,
    Tab(DevToolsTab),
    StyleFilterBox,
    StyleFilterClearButton,
    ConsoleRestoreLevelsButton,
    PerfClearButton,
    PerfResetZoomButton,
    FrameHistoryClearButton,
    FrameHistoryDeleteOption(usize),
    FrameTexHdrReset,
    FrameTexHdrToneMapOption(unbound_gpu::HdrToneMapOp),
    VramClosePreviewButton,
    UndoOverridesButton,
    UndoConsoleButton,
    UndoFrameHistoryButton,
    ForceStateToggleButton,
    ForcedPseudoStateCheckbox(PseudoStateKind),
    ClearOverridesButton,
    ToggleLayoutBoundsButton,
    ToggleHitRegionsButton,
    EventsPauseButton,
    EventsClearButton,
    EventFilterChip(DevToolsEventFilter),
    EventRow(usize),
    EventJumpTargetButton(usize),
    CopySourceButton,
    CopySummaryButton,
    CopyScreenshotButton,
    TreeRow(usize),
    TreeToggle(usize),
    ViolationRow(usize),
    BreadcrumbNode(usize),
    SelectableSpan(u32),
    ContextMenu,
    ContextMenuItem(usize),
    ContextSubmenu,
    ContextSubmenuItem {
        parent_index: usize,
        child_index: usize,
    },
    PanelTabsStrip,
    PanelTab(DevToolsPanel),
    PanelTabClose(DevToolsPanel),
    PanelAddButton,
    PanelAddMenu,
    PanelAddMenuItem(DevToolsPanel),
    PerfSubViewTab(PerformanceSubView),
    PerfRecordButton,
    PerfCaptureFrameButton,
    PerfRefreshTlsfButton,
    CapturePassRow(usize),
    CapturePrimitiveRow(u32),
    CapturePrimitiveJumpButton(u32),
    ConsoleClearButton,
    ConsoleFollowTailButton,
    ConsoleWrapButton,
    ConsoleTimestampsButton,
    ConsoleSearchBox,
    ConsoleSearchClearButton,
    ConsoleCopyAllButton,
    ConsoleLevelChip(ConsoleLevel),
    ConsoleSourceChip(ConsoleSourceFilter),
    ConsoleRow(usize),
    PerfOpenVramInspectorButton,
    VramStackedBarSegment(VramCategory),
    VramDeltaInfoIcon,
    VramViewModeButton(VramViewMode),
    VramSearchBox,
    VramSearchClearButton,
    VramCategoryDropdownButton,
    VramCategoryClearButton,
    VramCategoryOption(Option<VramCategory>),
    VramSortDropdownButton,
    VramSortColumnHeader(VramSortBy),
    VramRefreshButton,
    VramFreezeButton,
    VramCopySummaryButton(VramExportFormat),
    VramRow(usize),
    VramRowToggle(usize),
    VramPreviewFitButton,
    VramPreviewOneToOneButton,
    VramChannelButton(VramChannelFilter),
    VramChannelDropdownButton,
    VramCheckerboardToggle,
    VramOverlayBoundsToggle,
    VramExportPngButton,
    VramPreviewCanvas,
    VramSubItemOverlay(u32),
    VramPreviewResolveButton,
    VramPropsCopySummaryButton,
    VramPropertiesArea,
    FrameCaptureInspectButton,
    FrameCaptureTimingButton,
    FrameHistoryDropdownButton,
    FrameHistoryOption(usize),
    FramePickPixelButton,
    FrameStepPrevButton,
    FrameStepNextButton,
    FrameSearchBox,
    FrameSearchClearButton,
    FrameLeftSplitter,
    FrameRightSplitter,
    FrameEventRow(u32),
    FrameEventToggle(u32),
    FrameInspectorTabButton(FrameInspectorTab),
    FrameNarrowTabButton(FrameNarrowDrawerTab),
    FrameRtSnapshotRow(usize),
    FrameJumpElementButton(usize),
    FrameJumpVramButton(usize),
    FrameTexCanvas,
    FrameTexFitButton,
    FrameTexOneToOneButton,
    FrameTexChannelButton(VramChannelFilter),
    FrameTexChannelDropdownButton,
    FrameTexCheckerboardToggle,
    FrameTexExportPngButton,
    FrameTexDepthRemapToggle,
    FrameTexHdrToneMapButton,
    FrameTexCompareToggle,
    FrameTexCompareHandle,
    FrameTexDiagnosticModeButton,
    FrameTexDiagnosticSurfaceButton,
    FrameTexCrosshairToggle,
    FrameReplayStageToggle,
    FramePipelineIndirectToggle,
    FrameUnpinRtButton,
    FrameTexMoreMenuButton,
    FrameTexCompareSlotBButton,
    FrameTexCompareSlotBOption(usize),
    FrameTexDepthMinDec,
    FrameTexDepthMinInc,
    FrameTexDepthMaxDec,
    FrameTexDepthMaxInc,
    FrameTexDepthReset,
    FrameTexHdrEvDec,
    FrameTexHdrEvInc,
    FrameTexHdrGammaDec,
    FrameTexHdrGammaInc,
}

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

#[must_use]
pub const fn is_devtools_key(key: u64) -> bool {
    (key & DEVTOOLS_KEY_MASK) == DEVTOOLS_KEY_BASE || decode_devtools_scrollbar_key(key).is_some()
}

#[must_use]
pub const fn devtools_panel_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PANEL
}

#[must_use]
pub const fn devtools_pick_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PICK_BUTTON
}

#[must_use]
pub const fn devtools_exploded_view_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_EXPLODED_VIEW
}

#[must_use]
pub const fn devtools_inspect_intercept_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_INSPECT_INTERCEPT
}

#[must_use]
pub const fn devtools_dock_toggle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_DOCK_TOGGLE
}

#[must_use]
pub const fn devtools_dock_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_DOCK_MENU_BG
}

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

#[must_use]
pub const fn devtools_target_window_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TARGET_WINDOW_BUTTON
}

#[must_use]
pub const fn devtools_target_window_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TARGET_MENU_BG
}

#[must_use]
pub const fn devtools_target_window_item_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_TARGET_WINDOW_ITEM | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_toggle_box_model_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_BOX_MODEL
}

#[must_use]
pub const fn devtools_toggle_violations_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_VIOLATIONS
}

#[must_use]
pub const fn devtools_close_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CLOSE_BUTTON
}

#[must_use]
pub const fn devtools_search_box_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_SEARCH_BOX
}

#[must_use]
pub const fn devtools_search_prev_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_SEARCH_PREV
}

#[must_use]
pub const fn devtools_search_next_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_SEARCH_NEXT
}

#[must_use]
pub const fn devtools_search_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_SEARCH_CLEAR
}

#[must_use]
pub const fn devtools_resize_handle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_RESIZE_HANDLE
}

#[must_use]
pub const fn devtools_splitter_handle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_SPLITTER_HANDLE
}

#[must_use]
pub const fn devtools_tab_key(tab: DevToolsTab) -> u64 {
    let code = match tab {
        DevToolsTab::StylesAndLayout => STATIC_TAB_STYLES_AND_LAYOUT,
        DevToolsTab::A11y => STATIC_TAB_A11Y,
        DevToolsTab::EventsAndHealth => STATIC_TAB_EVENTS_AND_HEALTH,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

#[must_use]
pub const fn devtools_style_filter_box_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_STYLE_FILTER_BOX
}

#[must_use]
pub const fn devtools_style_filter_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_STYLE_FILTER_CLEAR
}

#[must_use]
pub const fn devtools_console_restore_levels_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_RESTORE_LEVELS
}

#[must_use]
pub const fn devtools_perf_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_CLEAR
}

#[must_use]
pub const fn devtools_perf_reset_zoom_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_RESET_ZOOM
}

#[must_use]
pub const fn devtools_frame_history_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HISTORY_CLEAR
}

#[must_use]
pub const fn devtools_frame_history_delete_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_HISTORY_DELETE | ((index as u64) & 0x00FF_FFFF)
}

#[must_use]
pub const fn devtools_frame_hdr_reset_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_RESET
}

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

#[must_use]
pub const fn devtools_vram_close_preview_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CLOSE_PREVIEW
}

#[must_use]
pub const fn devtools_undo_overrides_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_UNDO_OVERRIDES
}

#[must_use]
pub const fn devtools_undo_console_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_UNDO_CONSOLE
}

#[must_use]
pub const fn devtools_undo_frame_history_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_UNDO_FRAME_HISTORY
}

#[must_use]
pub const fn devtools_force_state_toggle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FORCE_STATE_TOGGLE
}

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

#[must_use]
pub const fn devtools_clear_overrides_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CLEAR_OVERRIDES
}

#[must_use]
pub const fn devtools_toggle_layout_bounds_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_LAYOUT_BOUNDS
}

#[must_use]
pub const fn devtools_toggle_hit_regions_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TOGGLE_HIT_REGIONS
}

#[must_use]
pub const fn devtools_events_pause_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_EVENTS_PAUSE
}

#[must_use]
pub const fn devtools_events_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_EVENTS_CLEAR
}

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

#[must_use]
pub const fn devtools_event_row_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_EVENT_ROW | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_event_jump_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_EVENT_JUMP_TARGET | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_copy_source_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_COPY_SOURCE
}

#[must_use]
pub const fn devtools_copy_summary_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_COPY_SUMMARY
}

#[must_use]
pub const fn devtools_copy_screenshot_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_COPY_SCREENSHOT
}

#[must_use]
pub const fn devtools_tree_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_TREE_SCROLL
}

#[must_use]
pub const fn devtools_detail_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_DETAIL_SCROLL
}

#[must_use]
pub const fn devtools_tree_row_key(node_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_TREE_ROW | ((node_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_tree_toggle_key(node_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_TREE_TOGGLE | ((node_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_violation_row_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_VIOLATION_ROW | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_breadcrumb_node_key(node_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_BREADCRUMB_NODE | ((node_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_selectable_span_key(span_id: u32) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_SELECTABLE_SPAN | ((span_id as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_context_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONTEXT_MENU
}

#[must_use]
pub const fn devtools_context_menu_item_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_CONTEXT_MENU_ITEM | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_context_submenu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONTEXT_SUBMENU
}

#[must_use]
pub const fn devtools_context_submenu_item_key(parent_index: usize, child_index: usize) -> u64 {
    let packed = (((parent_index as u64) & 0x0FFF) << 12) | ((child_index as u64) & 0x0FFF);
    DEVTOOLS_KEY_BASE | KIND_CONTEXT_SUBMENU_ITEM | (packed & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_panel_tabs_strip_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PANEL_TABS_STRIP
}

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

#[must_use]
pub const fn devtools_panel_tab_close_key(panel: DevToolsPanel) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_PANEL_CLOSE_BASE + panel.index() as u64)
}

#[must_use]
pub const fn devtools_panel_add_button_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PANEL_ADD_BUTTON
}

#[must_use]
pub const fn devtools_panel_add_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PANEL_ADD_MENU
}

#[must_use]
pub const fn devtools_panel_add_menu_item_key(panel: DevToolsPanel) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_PANEL_ADD_ITEM_BASE + panel.index() as u64)
}

#[must_use]
pub const fn devtools_console_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_CLEAR
}

#[must_use]
pub const fn devtools_console_follow_tail_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_FOLLOW_TAIL
}

#[must_use]
pub const fn devtools_console_wrap_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_WRAP
}

#[must_use]
pub const fn devtools_console_timestamps_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_TIMESTAMPS
}

#[must_use]
pub const fn devtools_console_search_box_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_SEARCH_BOX
}

#[must_use]
pub const fn devtools_console_search_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_SEARCH_CLEAR
}

#[must_use]
pub const fn devtools_console_copy_all_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_COPY_ALL
}

#[must_use]
pub const fn devtools_console_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_CONSOLE_SCROLL
}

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

#[must_use]
pub const fn devtools_console_row_key(filtered_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_CONSOLE_ROW | ((filtered_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_perf_subview_key(view: PerformanceSubView) -> u64 {
    let code = match view {
        PerformanceSubView::Timeline => STATIC_PERF_SUBVIEW_TIMELINE,
        PerformanceSubView::MemoryVram => STATIC_PERF_SUBVIEW_MEMORY_VRAM,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

#[must_use]
pub const fn devtools_perf_record_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_RECORD_TOGGLE
}

#[must_use]
pub const fn devtools_perf_capture_frame_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_CAPTURE_FRAME
}

#[must_use]
pub const fn devtools_perf_refresh_tlsf_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_REFRESH_TLSF
}

#[must_use]
pub const fn devtools_perf_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_SCROLL
}

#[must_use]
pub const fn devtools_capture_pass_row_key(pass_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_CAPTURE_PASS | ((pass_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_capture_primitive_row_key(prim_index: u32) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_CAPTURE_PRIMITIVE | ((prim_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_capture_primitive_jump_key(prim_index: u32) -> u64 {
    DEVTOOLS_KEY_BASE
        | KIND_CAPTURE_PRIMITIVE_JUMP
        | ((prim_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_perf_open_vram_inspector_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_PERF_OPEN_VRAM_INSPECTOR
}

#[must_use]
pub const fn devtools_vram_stacked_segment_key(category: VramCategory) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_VRAM_STACKED_SEG_BASE + category as u64)
}

#[must_use]
pub const fn devtools_vram_delta_info_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_DELTA_INFO
}

#[must_use]
pub const fn devtools_vram_category_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CAT_MENU
}

#[must_use]
pub const fn devtools_vram_sort_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_SORT_MENU
}

#[must_use]
pub const fn devtools_vram_channel_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CH_MENU
}

#[must_use]
pub const fn devtools_vram_toast_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_TOAST
}

#[must_use]
pub const fn devtools_vram_view_mode_key(mode: VramViewMode) -> u64 {
    let code = match mode {
        VramViewMode::Tree => STATIC_VRAM_VIEW_TREE,
        VramViewMode::List => STATIC_VRAM_VIEW_LIST,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

#[must_use]
pub const fn devtools_vram_search_box_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_SEARCH_BOX
}

#[must_use]
pub const fn devtools_vram_search_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_SEARCH_CLEAR
}

#[must_use]
pub const fn devtools_vram_category_dropdown_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CAT_DROPDOWN
}

#[must_use]
pub const fn devtools_vram_category_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CAT_CLEAR
}

#[must_use]
pub const fn devtools_vram_category_option_key(category: Option<VramCategory>) -> u64 {
    let code = match category {
        None => STATIC_VRAM_CAT_OPT_ALL,
        Some(cat) => STATIC_VRAM_CAT_OPT_BASE + cat as u64,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

#[must_use]
pub const fn devtools_vram_sort_dropdown_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_SORT_DROPDOWN
}

#[must_use]
pub const fn devtools_vram_sort_column_key(sort_by: VramSortBy) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_VRAM_SORT_COL_BASE + sort_by.index() as u64)
}

#[must_use]
pub const fn devtools_vram_refresh_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_REFRESH
}

#[must_use]
pub const fn devtools_vram_freeze_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_FREEZE
}

#[must_use]
pub const fn devtools_vram_copy_summary_key(format: VramExportFormat) -> u64 {
    let code = match format {
        VramExportFormat::Markdown => STATIC_VRAM_COPY_MD,
        VramExportFormat::Json => STATIC_VRAM_COPY_JSON,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

#[must_use]
pub const fn devtools_vram_row_key(visible_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_VRAM_ROW | ((visible_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_vram_row_toggle_key(visible_index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_VRAM_ROW_TOGGLE | ((visible_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_vram_preview_fit_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_ZOOM_FIT
}

#[must_use]
pub const fn devtools_vram_preview_one_to_one_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_ZOOM_1_1
}

#[must_use]
pub const fn devtools_vram_channel_key(channel: VramChannelFilter) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_VRAM_CH_BASE + channel.index() as u64)
}

#[must_use]
pub const fn devtools_vram_channel_dropdown_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CH_DROPDOWN
}

#[must_use]
pub const fn devtools_vram_checkerboard_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_CHECKERBOARD
}

#[must_use]
pub const fn devtools_vram_overlay_bounds_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_OVERLAY_BOUNDS
}

#[must_use]
pub const fn devtools_vram_export_png_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_EXPORT_PNG
}

#[must_use]
pub const fn devtools_vram_preview_canvas_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_PREVIEW_CANVAS
}

#[must_use]
pub const fn devtools_vram_subitem_overlay_key(sub_item_index: u32) -> u64 {
    DEVTOOLS_KEY_BASE
        | KIND_VRAM_SUBITEM_OVERLAY
        | ((sub_item_index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_vram_preview_resolve_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_PREVIEW_RESOLVE
}

#[must_use]
pub const fn devtools_vram_props_copy_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_PROPS_COPY
}

#[must_use]
pub const fn devtools_vram_list_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_LIST_SCROLL
}

#[must_use]
pub const fn devtools_vram_props_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_PROPS_SCROLL
}

#[must_use]
pub const fn devtools_vram_props_area_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_VRAM_PROPS_AREA
}

#[must_use]
pub const fn devtools_frame_capture_inspect_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CAPTURE_INSPECT
}

#[must_use]
pub const fn devtools_frame_capture_timing_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CAPTURE_TIMING
}

#[must_use]
pub const fn devtools_frame_history_dropdown_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HISTORY_DROPDOWN
}

#[must_use]
pub const fn devtools_frame_history_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HISTORY_MENU
}

#[must_use]
pub const fn devtools_frame_history_option_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_HISTORY_OPTION | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_frame_pick_pixel_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_PICK_PIXEL
}

#[must_use]
pub const fn devtools_frame_step_prev_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_STEP_PREV
}

#[must_use]
pub const fn devtools_frame_step_next_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_STEP_NEXT
}

#[must_use]
pub const fn devtools_frame_search_box_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_SEARCH_BOX
}

#[must_use]
pub const fn devtools_frame_search_clear_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_SEARCH_CLEAR
}

#[must_use]
pub const fn devtools_frame_events_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_EVENTS_SCROLL
}

#[must_use]
pub const fn devtools_frame_inspector_scroll_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_INSPECTOR_SCROLL
}

#[must_use]
pub const fn devtools_frame_left_splitter_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_LEFT_SPLITTER
}

#[must_use]
pub const fn devtools_frame_right_splitter_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_RIGHT_SPLITTER
}

#[must_use]
pub const fn devtools_frame_inspector_tab_key(tab: FrameInspectorTab) -> u64 {
    let code = match tab {
        FrameInspectorTab::Pipeline => STATIC_FRAME_TAB_PIPELINE,
        FrameInspectorTab::Resources => STATIC_FRAME_TAB_RESOURCES,
        FrameInspectorTab::Pixel => STATIC_FRAME_TAB_PIXEL,
    };
    DEVTOOLS_KEY_BASE | KIND_STATIC | code
}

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

#[must_use]
pub const fn devtools_frame_event_row_key(event_id: u32) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_EVENT_ROW | (event_id as u64 & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_frame_event_toggle_key(event_id: u32) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_EVENT_TOGGLE | (event_id as u64 & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_frame_rt_snapshot_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_RT_SNAPSHOT | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_frame_jump_element_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_JUMP_ELEMENT | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_frame_jump_vram_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_JUMP_VRAM | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_frame_tex_canvas_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TEX_CANVAS
}

#[must_use]
pub const fn devtools_frame_tex_fit_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TEX_FIT
}

#[must_use]
pub const fn devtools_frame_tex_one_to_one_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TEX_ONE_TO_ONE
}

#[must_use]
pub const fn devtools_frame_channel_key(channel: VramChannelFilter) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | (STATIC_FRAME_CH_BASE + channel.index() as u64)
}

#[must_use]
pub const fn devtools_frame_channel_dropdown_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CH_DROPDOWN
}

#[must_use]
pub const fn devtools_frame_channel_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CH_MENU
}

#[must_use]
pub const fn devtools_frame_checkerboard_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CHECKERBOARD
}

#[must_use]
pub const fn devtools_frame_export_png_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_EXPORT_PNG
}

#[must_use]
pub const fn devtools_frame_depth_remap_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_REMAP
}

#[must_use]
pub const fn devtools_frame_hdr_tonemap_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_TONEMAP
}

#[must_use]
pub const fn devtools_frame_compare_toggle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_COMPARE_TOGGLE
}

#[must_use]
pub const fn devtools_frame_compare_handle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_COMPARE_HANDLE
}

#[must_use]
pub const fn devtools_frame_diag_mode_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DIAG_MODE
}

#[must_use]
pub const fn devtools_frame_diag_surface_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DIAG_SURFACE
}

#[must_use]
pub const fn devtools_frame_crosshair_toggle_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_CROSSHAIR_TOGGLE
}

#[must_use]
pub const fn devtools_frame_toast_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TOAST
}

#[must_use]
pub const fn devtools_frame_replay_stage_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_REPLAY_STAGE
}

#[must_use]
pub const fn devtools_frame_pipeline_indirect_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_PIPELINE_INDIRECT
}

#[must_use]
pub const fn devtools_frame_unpin_rt_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_UNPIN_RT
}

#[must_use]
pub const fn devtools_frame_tex_more_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TEX_MORE_MENU
}

#[must_use]
pub const fn devtools_frame_tex_more_popup_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_TEX_MORE_POPUP
}

#[must_use]
pub const fn devtools_frame_compare_slot_b_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_COMPARE_SLOT_B_BTN
}

#[must_use]
pub const fn devtools_frame_compare_slot_b_menu_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_COMPARE_SLOT_B_MENU
}

#[must_use]
pub const fn devtools_frame_compare_slot_b_option_key(index: usize) -> u64 {
    DEVTOOLS_KEY_BASE | KIND_FRAME_COMPARE_B_OPTION | ((index as u64) & DEVTOOLS_KEY_PAYLOAD_MASK)
}

#[must_use]
pub const fn devtools_frame_depth_min_dec_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_MIN_DEC
}

#[must_use]
pub const fn devtools_frame_depth_min_inc_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_MIN_INC
}

#[must_use]
pub const fn devtools_frame_depth_max_dec_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_MAX_DEC
}

#[must_use]
pub const fn devtools_frame_depth_max_inc_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_MAX_INC
}

#[must_use]
pub const fn devtools_frame_depth_reset_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_DEPTH_RESET
}

#[must_use]
pub const fn devtools_frame_hdr_ev_dec_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_EV_DEC
}

#[must_use]
pub const fn devtools_frame_hdr_ev_inc_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_EV_INC
}

#[must_use]
pub const fn devtools_frame_hdr_gamma_dec_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_GAMMA_DEC
}

#[must_use]
pub const fn devtools_frame_hdr_gamma_inc_key() -> u64 {
    DEVTOOLS_KEY_BASE | KIND_STATIC | STATIC_FRAME_HDR_GAMMA_INC
}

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

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum ExplodedZBand {
    #[default]
    Flow,
    WindowOverlay,
    Popup,
    Modal,
    TopMost,
}

impl ExplodedZBand {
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

    #[inline]
    #[must_use]
    pub const fn from_z(z: u16) -> Self {
        Self::from_layer_tier(unbound_widgets::LayerTier::classify(z))
    }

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

#[derive(Clone, Debug, PartialEq)]
pub struct DevToolsNodeItem {
    pub key: u64,
    pub parent_key: Option<u64>,
    pub depth: u16,
    pub has_children: bool,
    pub tag: String,
    pub label: String,
    pub semantic_id: Option<String>,
    pub display_name: Option<String>,
    pub tree_path: String,
    pub world_rect: Rect,
    pub clip_rect: Option<Rect>,
    pub primitive_count: u32,
    pub has_violation: bool,
    pub is_hidden: bool,
    pub is_portal: bool,
    pub exploded_layer: u16,
    pub z_band: ExplodedZBand,
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct BoxModelMetrics {
    pub margin: [f32; 4],
    pub border: [f32; 4],
    pub padding: [f32; 4],
    pub content_size: Vec2,
    pub margin_rect: Rect,
    pub border_rect: Rect,
    pub padding_rect: Rect,
    pub content_rect: Rect,
}

impl BoxModelMetrics {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleProperty {
    pub name: String,
    pub value: String,
    pub swatch_rgba: Option<[u8; 4]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StylePropertyGroup {
    pub title: String,
    pub properties: Vec<StyleProperty>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct A11yNodeInfo {
    pub role: String,
    pub label: String,
    pub value: String,
    pub description: String,
    pub bounds: Rect,
    pub states: Vec<String>,
    pub actions: Vec<String>,
    pub semantic_path: String,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum A11yGapKind {
    Interactive,
    Focusable,
    InteractiveAndFocusable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DevToolsSelectedDetail {
    pub key: u64,
    pub tag: String,
    pub label: String,
    pub semantic_id: Option<String>,
    pub i18n_key: Option<String>,
    pub display_name: Option<String>,
    pub tree_path: String,
    pub source_loc: String,
    pub box_model: BoxModelMetrics,
    pub clip_rect: Option<Rect>,
    pub style_groups: Vec<StylePropertyGroup>,
    pub a11y: Option<A11yNodeInfo>,
    pub missing_a11y_reason: Option<A11yGapKind>,
    pub primitive_count: u32,
    pub exploded_layer: u16,
    pub z_band: ExplodedZBand,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventTraceEntry {
    pub event_kind: String,
    pub target_key: u64,
    pub path: Vec<u64>,
    pub stopped_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViolationEntry {
    pub node_key: u64,
    pub rule: String,
    pub message: String,
    pub rect: Rect,
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct PerfSummary {
    pub fps: f32,
    pub frame_ms: f32,
    pub layout_us: u64,
    pub node_count: usize,
    pub primitive_count: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevToolsSnapshot {
    pub viewport: Vec2,
    pub nodes: Vec<DevToolsNodeItem>,
    pub selected: Option<DevToolsSelectedDetail>,
    pub hovered_node_key: Option<u64>,
    pub event_trace: Vec<EventTraceEntry>,
    pub violations: Vec<ViolationEntry>,
    pub hit_region_rects: Vec<Rect>,
    pub perf: PerfSummary,
    pub total_nodes: usize,
    pub total_primitives: usize,
    pub telemetry_mode: TelemetryMode,
    pub is_recording: bool,
    pub ram_ledger: Option<RamLedger>,
    pub vram_ledger: Option<VramLedgerSnapshot>,
    pub tlsf_topology: Option<TlsfTopologySnapshot>,
    pub frame_capture: Option<FrameCaptureSnapshot>,
    pub last_recording: Option<PerformanceRecordingSummary>,
    pub console_entries: Vec<Arc<DevToolsConsoleEntry>>,
    pub console_stats: DevToolsConsoleStats,
    pub vram_inventory: Option<GpuVramInventorySnapshot>,
    pub vram_sub_items: FxHashMap<u64, Arc<[VramSubItem]>>,
    pub active_capture_id: Option<u64>,
    pub active_frame_capture: Option<unbound_gpu::RenderFrameCapture>,
    pub frame_history: Vec<FrameHistorySummary>,
    pub active_pixel_history: Vec<unbound_gpu::PixelHistoryEntry>,
    pub frame_preview_slots: [Option<u32>; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub enum DevToolsAction {
    TogglePick,
    ToggleExplodedView,
    ToggleInspectInterceptMode,
    ToggleDock,
    SetDockSide(DevToolsDockSide),
    ToggleDockMenu,
    ToggleTargetMenu,
    SelectTargetWindow(u64),
    ToggleBoxModel,
    ToggleViolations,
    ToggleLayoutBounds,
    ToggleHitRegions,
    Close,
    SelectNode(u64),
    HoverNode(Option<u64>),
    ToggleExpand(u64),
    SelectTab(DevToolsTab),
    FocusSearch(bool),
    SetSearchQuery(String),
    SearchNext,
    SearchPrev,
    ClearSearch,
    ToggleHideNode(u64),
    ToggleForceStateBar,
    ToggleForcedPseudoState(u64, PseudoStateKind),
    ClearAllOverrides,
    FocusStyleFilter(bool),
    SetStyleFilter(String),
    ClearStyleFilter,
    UndoClearOverrides,
    PerfClearData,
    PerfResetZoom,
    ConsoleRestoreAllLevels,
    UndoClearConsole,
    FrameDeleteCapture(u64),
    FrameClearHistory,
    UndoFrameClearHistory,
    FrameTexHdrReset,
    FrameTexSetHdrToneMap(unbound_gpu::HdrToneMapOp),
    VramClearSelection,
    ToggleEventsPaused,
    ClearEvents,
    SetEventFilter(DevToolsEventFilter),
    ToggleEventExpanded(usize),
    JumpToEventTarget(u64),
    CopySourceLoc,
    CopySummary,
    CopySelectedScreenshot,
    JumpToViolation(u64),
    ResizeDelta(f32),
    SelectPanel(DevToolsPanel),
    ClosePanel(DevToolsPanel),
    TogglePanelAddMenu,
    ClosePanelAddMenu,
    TogglePanelVisible(DevToolsPanel),
    SelectPerfSubView(PerformanceSubView),
    TogglePerfRecording,
    TriggerFrameCapture,
    RefreshTlsfTopology,
    SelectCapturedPass(usize),
    SelectCapturedPrimitive(u32),
    JumpToElementByKey(u64),
    ClearConsole,
    ToggleConsoleFollowTail,
    ToggleConsoleWrap,
    ToggleConsoleTimestamps,
    ToggleConsoleLevel(ConsoleLevel),
    SetConsoleLevelMask(u8),
    SetConsoleSourceFilter(ConsoleSourceFilter),
    FocusConsoleSearch(bool),
    SetConsoleSearchQuery(String),
    ClearConsoleSearch,
    SelectConsoleLine {
        seq: u64,
        extend: bool,
    },
    ToggleConsoleLineSelection(u64),
    ToggleShortcutsOverlay,
    CloseShortcutsOverlay,
    CopyConsoleSelection,
    CopyConsoleAll,
    OpenVramInspector {
        focus_category: Option<VramCategory>,
        focus_resource_id: Option<u64>,
    },
    LocateNodeInFrame(u64),
    SetPickMode(DevToolsPickMode),
    TogglePixelPick,
    FrameTriggerCapture(unbound_gpu::CaptureMode),
    FrameSelectCapture(u64),
    FrameToggleHistoryDropdown,
    FrameSelectEvent(u32),
    FrameToggleEventExpand(u32),
    FrameSelectInspectorTab(FrameInspectorTab),
    FrameSelectNarrowTab(FrameNarrowDrawerTab),
    FrameSelectRtSnapshot(usize),
    FrameFocusSearch(bool),
    FrameSetSearchQuery(String),
    FrameClearSearch,
    FrameSelectPixel([u32; 2]),
    FrameClearPixel,
    FrameSetLeftSplitRatio(f32),
    FrameSetRightSplitRatio(f32),
    FrameTexResetFit,
    FrameTexSetOneToOne,
    FrameTexZoomAt {
        factor: f32,
        cursor_rel: Vec2,
    },
    FrameTexPanDelta(Vec2),
    FrameTexSetChannel(VramChannelFilter),
    FrameTexToggleChannelDropdown,
    FrameTexToggleCheckerboard,
    FrameTexToggleDepthRemap,
    FrameTexSetDepthRange {
        min: f32,
        max: f32,
    },
    FrameTexCycleHdrToneMap,
    FrameTexToggleCompare,
    FrameTexSetCompareWipe(f32),
    FrameTexCycleDiagnosticMode,
    FrameTexSetDiagnosticMode(unbound_gpu::DiagnosticViewMode),
    FrameTexToggleDiagnosticSurface,
    FrameTexToggleCrosshair,
    FrameExportPng,
    FrameShowToast(String),
    FrameToggleReplayStage,
    FrameTogglePipelineIndirect,
    FrameClearRtSnapshot,
    FrameSetCompareTargetB(FrameCompareTarget),
    FrameToggleCompareSlotBMenu,
    FrameTexToggleMoreMenu,
    FrameTexSetHdrExposure(f32),
    FrameTexSetHdrGamma(f32),
    VramToggleCategoryFilter(VramCategory),
    VramSetCategoryFilter(Option<VramCategory>),
    VramSetViewMode(VramViewMode),
    VramFocusSearch(bool),
    VramSetSearchQuery(String),
    VramClearSearch,
    VramToggleCategoryDropdown,
    VramToggleSortDropdown,
    VramToggleChannelDropdown,
    VramSetSort {
        by: VramSortBy,
        order: VramSortOrder,
    },
    VramClickSortColumn(VramSortBy),
    VramRefreshSnapshot,
    VramToggleFreeze,
    VramCopySummary(VramExportFormat),
    VramToggleCategoryExpand(VramCategory),
    VramTogglePageExpand(u64),
    VramUncapPageSubItems(u64),
    VramSelectCategory(VramCategory),
    VramSelectResource(u64),
    VramSelectSubItem {
        resource_id: u64,
        sub_item_index: u32,
        scroll_into_view: bool,
    },
    VramHoverCategory(Option<VramCategory>),
    VramHoverSubItem(Option<u32>),
    VramPreviewZoomAt {
        factor: f32,
        cursor_rel: Vec2,
    },
    VramPreviewPanDelta(Vec2),
    VramPreviewResetFit,
    VramPreviewSetOneToOne,
    VramSetChannelFilter(VramChannelFilter),
    VramToggleCheckerboard,
    VramToggleOverlayBounds,
    VramExportPng(u64),
    VramCopySelectedPropsSummary,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DevToolsSpanSection {
    TreeRow,
    Breadcrumb,
    StylesBoxModel,
    StylesSource,
    StylesIdentity,
    StylesProperty,
    A11y,
    EventsAndHealth,
    Perf,
    VramProperties,
    FrameInspector,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DevToolsSelectableSpan {
    pub id: u32,
    pub rect: Rect,
    pub text: String,
    pub key_label: Option<String>,
    pub value_text: Option<String>,
    pub tab_section: DevToolsSpanSection,
    pub char_xs: Vec<f32>,
}

impl DevToolsSelectableSpan {
    #[must_use]
    pub fn char_count(&self) -> usize {
        self.text.chars().count()
    }

    #[must_use]
    pub fn char_x_offsets(&self) -> &[f32] {
        &self.char_xs
    }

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

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DevToolsTextSelection {
    pub span_id: u32,
    pub anchor: usize,
    pub focus: usize,
    pub dragging: bool,
}

impl DevToolsTextSelection {
    #[must_use]
    pub const fn ordered_range(&self) -> (usize, usize) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DevToolsSpanClickRecord {
    pub span_id: u32,
    pub time_ms: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DevToolsContextTarget {
    TreeNode {
        node_idx: usize,
    },
    DetailSpan {
        span_id: u32,
    },
    PerformanceWorkspace,
    ConsoleLog {
        seq: Option<u64>,
    },
    VramRow {
        row_idx: usize,
        kind: VramVisibleRowKind,
    },
    VramPreviewCanvas,
    VramPropertiesCard,
    FrameEvent {
        event_id: u32,
    },
    Viewport {
        node_key: Option<u64>,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DevToolsContextAction {
    CopyDisplayName,
    CopySemanticId,
    CopyTreePath,
    CopyNodeKey,
    CopySourceLocation,
    CopyNodeSummary,
    CopyNodeScreenshot,
    ExpandRecursively,
    CollapseChildren,
    SelectParent,
    ToggleHideElement,
    ToggleBoxModel,
    ToggleExplodedView,
    InspectElement,
    FilterByTag,
    CopySelection,
    CopyValue,
    CopyProperty,
    CopyTabSummary,
    LocateInFrame,
    PerfToggleRecording,
    PerfCaptureFrame,
    PerfRefreshVram,
    PerfOpenVramInspector,
    PerfJumpToElement,
    ConsoleCopySelected,
    ConsoleCopyAll,
    ConsoleClear,
    ConsoleToggleFollowTail,
    ConsoleToggleWrap,
    ConsoleToggleTimestamps,
    VramCopyResourceName,
    VramCopyPropertiesSummary,
    VramCopySummaryMarkdown,
    VramCopySummaryJson,
    VramToggleExpandRow,
    VramFilterByCategory,
    VramExportResourcePng,
    VramPreviewFit,
    VramPreviewOneToOne,
    VramToggleFreeze,
    VramToggleCheckerboard,
    VramToggleOverlayBounds,
    VramRefreshSnapshot,
    TreeAction(unbound_widgets::TreeViewContextAction),
    FrameCopyEventName,
    FrameCopyEventSummary,
}

impl DevToolsContextAction {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevToolsContextMenuItem {
    pub action: DevToolsContextAction,
    pub label: String,
    pub enabled: bool,
    pub separator_before: bool,
    pub submenu: Vec<DevToolsContextMenuItem>,
}

impl DevToolsContextMenuItem {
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

    #[must_use]
    pub fn has_submenu(&self) -> bool {
        !self.submenu.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevToolsContextMenuState {
    pub open: bool,
    pub anchor: Vec2,
    pub target: Option<DevToolsContextTarget>,
    pub items: Vec<DevToolsContextMenuItem>,
    pub hovered_index: Option<usize>,
    pub menu_state: unbound_widgets::MenuState,
    pub open_submenu_logical_index: Option<usize>,
    pub submenu_hovered_index: Option<usize>,
    pub menu_rect: Rect,
    pub item_rects: Vec<Rect>,
    pub submenu_rect: Option<Rect>,
    pub submenu_item_rects: Vec<Rect>,
}

impl DevToolsContextMenuState {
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

    #[must_use]
    pub fn active_submenu_items(&self) -> Option<(usize, &[DevToolsContextMenuItem])> {
        let parent_idx = self.open_submenu_logical_index?;
        let items = self.items.get(parent_idx)?.submenu.as_slice();
        (!items.is_empty()).then_some((parent_idx, items))
    }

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

#[derive(Clone, Debug)]
pub struct DevToolsState {
    pub open: bool,
    pub locale: Locale,
    pub pick_mode: DevToolsPickMode,
    pub exploded_view_active: bool,
    pub inspect_intercept_mode: bool,
    pub dock: DevToolsDockSide,
    pub panel_size: f32,
    pub split_ratio: f32,
    pub active_panel: DevToolsPanel,
    pub open_panels: Vec<DevToolsPanel>,
    pub panel_tabs_state: unbound_widgets::TabsState,
    pub panel_add_menu_open: bool,
    pub active_perf_view: PerformanceSubView,
    pub selected_capture_pass: Option<usize>,
    pub selected_capture_primitive: Option<u32>,
    pub perf_scroll_y: f32,
    pub active_tab: DevToolsTab,
    pub show_box_model: bool,
    pub show_violations: bool,
    pub show_layout_bounds: bool,
    pub show_hit_regions: bool,
    pub target_windows: Vec<DevToolsTargetWindow>,
    pub selected_target_window: Option<u64>,
    pub target_menu_open: bool,
    pub dock_menu_open: bool,
    pub selected_key: Option<u64>,
    pub hovered_tree_key: Option<u64>,
    pub hovered_key: Option<u64>,
    pub search_focused: bool,
    pub search_edit: TextEditState,
    pub search_match_index: usize,
    pub search_match_count: usize,
    pub hidden_nodes: FxHashSet<u64>,
    pub forced_states: FxHashMap<u64, ForcedPseudoStates>,
    pub show_force_state_bar: bool,
    pub style_filter_edit: TextEditState,
    pub style_filter_focused: bool,
    pub perf_stats: DevToolsPerfStats,
    pub events_paused: bool,
    pub event_filter: DevToolsEventFilter,
    pub expanded_event_index: Option<usize>,
    pub expanded_keys: FxHashSet<u64>,
    pub elements_tree: crate::tree_bridge::DevToolsTreeState,
    pub pending_elements_reveal: Option<u64>,
    pub tree_scroll: ScrollState,
    pub tree_scroll_persistence: ScrollPersistence,
    pub detail_scroll: ScrollState,
    pub detail_scroll_persistence: ScrollPersistence,
    pub console_scroll: ScrollState,
    pub console_scroll_persistence: ScrollPersistence,
    pub console_follow_tail: bool,
    pub console_level_mask: u8,
    pub console_source_filter: ConsoleSourceFilter,
    pub console_search_edit: TextEditState,
    pub console_search_focused: bool,
    pub console_wrap_lines: bool,
    pub console_show_timestamps: bool,
    pub console_selection_anchor_seq: Option<u64>,
    pub console_selection_focus_seq: Option<u64>,
    pub console_selected_seqs: std::collections::BTreeSet<u64>,
    pub selected_event_index: Option<usize>,
    pub perf_selected_item_index: Option<usize>,
    pub shortcuts_overlay_open: bool,
    pub console_last_seen_seq: u64,
    pub resizing: bool,
    pub splitting: bool,
    pub frame_left_splitting: bool,
    pub frame_right_splitting: bool,
    pub last_splitter_click: Option<(u64, u64)>,
    pub top_inset: f32,
    pub last_copied_source: Option<String>,
    pub last_copied_summary: Option<String>,
    pub selectable_spans: Vec<DevToolsSelectableSpan>,
    pub text_selection: Option<DevToolsTextSelection>,
    pub last_span_click: Option<DevToolsSpanClickRecord>,
    pub copy_feedback: Option<(String, u8)>,
    pub panel_has_focus: bool,
    pub context_menu: DevToolsContextMenuState,
    initialized_roots: FxHashSet<u64>,
    has_toggled_any: bool,
    pub vram: VramInspectorState,
    pub frame: FrameInspectorState,
    pub(crate) list_transitions: list_transitions::DevToolsListTransitions,
    pub last_cleared_overrides: Option<(FxHashSet<u64>, FxHashMap<u64, ForcedPseudoStates>)>,
    pub perf_zoom: f32,
    pub status_bar: unbound_widgets::StatusBarState,
    pub last_dock_focus_handoff: Option<DockShellFocusHandoff>,
}

impl Default for DevToolsState {
    fn default() -> Self {
        Self::new()
    }
}

impl DevToolsState {
    pub const SCROLL_PERSISTENCE: ScrollPersistence = ScrollPersistence::Ephemeral;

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

    pub fn toggle_status_bar_overflow(&mut self) -> unbound_widgets::StatusBarEvent {
        self.status_bar.toggle_overflow()
    }

    pub fn dismiss_status_bar_overflow(&mut self) -> unbound_widgets::StatusBarEvent {
        self.status_bar.dismiss_overflow()
    }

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

    #[must_use]
    pub fn active_panel_tab_index(&self) -> usize {
        let panels = self.normalized_open_panels();
        panels
            .iter()
            .position(|&p| p == self.active_panel)
            .unwrap_or(0)
    }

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

    pub fn sync_panel_tabs_state(&mut self) {
        let idx = self.active_panel_tab_index();
        let scroll_x = self.panel_tabs_state.scroll_x;
        self.panel_tabs_state = unbound_widgets::TabsState::new(idx);
        self.panel_tabs_state.scroll_x = scroll_x;
    }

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

    #[must_use]
    pub const fn show_health_overlay(&self) -> bool {
        self.show_violations
    }

    pub fn set_show_health_overlay(&mut self, enabled: bool) {
        self.show_violations = enabled;
    }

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

    #[must_use]
    pub fn perf_scrollable_area(
        &self,
        id: u64,
        viewport: Rect,
        content_height: f32,
    ) -> ScrollableArea {
        ScrollableArea::vertical(id, viewport, content_height, Self::SCROLL_PERSISTENCE)
    }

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

    #[must_use]
    pub fn search_query(&self) -> &str {
        self.search_edit.committed_text()
    }

    #[must_use]
    pub fn style_filter(&self) -> &str {
        self.style_filter_edit.committed_text()
    }

    #[must_use]
    pub fn console_search_query(&self) -> &str {
        self.console_search_edit.committed_text()
    }

    #[must_use]
    pub fn vram_search_query(&self) -> &str {
        self.vram.search_query()
    }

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

    pub fn cancel_all_search_compositions(&mut self) -> bool {
        let mut cancelled = false;
        cancelled |= self.search_edit.cancel_composition();
        cancelled |= self.style_filter_edit.cancel_composition();
        cancelled |= self.console_search_edit.cancel_composition();
        cancelled |= self.vram.search_edit.cancel_composition();
        cancelled |= self.frame.search_edit.cancel_composition();
        cancelled
    }

    #[must_use]
    pub fn console_search_query_lower(&self) -> Option<String> {
        let q = self.console_search_edit.committed_text().trim();
        if q.is_empty() {
            None
        } else {
            Some(q.to_ascii_lowercase())
        }
    }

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

    #[must_use]
    pub fn console_matches_entry(&self, entry: &DevToolsConsoleEntry) -> bool {
        let q_lower = self.console_search_query_lower();
        self.console_matches_entry_with_query(entry, q_lower.as_deref())
    }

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

    #[must_use]
    pub fn console_is_seq_selected(&self, seq: u64) -> bool {
        if !self.console_selected_seqs.is_empty() {
            return self.console_selected_seqs.contains(&seq);
        }
        self.console_selected_seq_range()
            .is_some_and(|(lo, hi)| seq >= lo && seq <= hi)
    }

    #[must_use]
    pub fn console_has_selection(&self) -> bool {
        !self.console_selected_seqs.is_empty() || self.console_selected_seq_range().is_some()
    }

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

    pub fn sync_default_roots(&mut self, nodes: &[DevToolsNodeItem]) {
        for node in nodes {
            if node.parent_key.is_none() && self.initialized_roots.insert(node.key) {
                self.expanded_keys.insert(node.key);
            }
        }
    }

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

    #[must_use]
    pub fn visible_tree_row_indices(&self, nodes: &[DevToolsNodeItem]) -> Vec<usize> {
        let trimmed = self.search_edit.committed_text().trim();
        if trimmed.is_empty() {
            return self.visible_indices_unfiltered(nodes);
        }
        visible_indices_filtered(nodes, trimmed)
    }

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

    pub fn sync_search_matches(&mut self, snapshot: &DevToolsSnapshot) {
        let matches = self.matching_node_indices(&snapshot.nodes);
        self.search_match_count = matches.len();
        if matches.is_empty() || self.search_match_index >= matches.len() {
            self.search_match_index = 0;
        }
    }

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

    pub fn clear_search(&mut self) {
        self.search_edit.set_text("");
        self.search_match_index = 0;
        self.search_match_count = 0;
        self.tree_scroll.set_offset_unclamped(Vec2::ZERO);
    }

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

    pub fn toggle_hide_selected(&mut self) -> bool {
        let Some(key) = self.selected_key else {
            return false;
        };
        self.toggle_hide_node(key);
        true
    }

    pub fn toggle_hide_node(&mut self, key: u64) -> bool {
        if self.hidden_nodes.remove(&key) {
            false
        } else {
            self.hidden_nodes.insert(key);
            true
        }
    }

    #[must_use]
    pub fn is_node_hidden(&self, key: u64) -> bool {
        self.hidden_nodes.contains(&key)
    }

    pub fn toggle_forced_state(&mut self, key: u64, kind: PseudoStateKind) -> bool {
        let entry = self.forced_states.entry(key).or_default();
        let next = entry.toggle(kind);
        if !entry.any() {
            self.forced_states.remove(&key);
        }
        next
    }

    #[must_use]
    pub fn forced_state_for(&self, key: u64) -> ForcedPseudoStates {
        self.forced_states.get(&key).copied().unwrap_or_default()
    }

    #[must_use]
    pub fn has_any_override_for(&self, key: u64) -> bool {
        self.hidden_nodes.contains(&key)
            || self
                .forced_states
                .get(&key)
                .is_some_and(ForcedPseudoStates::any)
    }

    #[must_use]
    pub fn has_any_overrides(&self) -> bool {
        !self.hidden_nodes.is_empty() || self.forced_states.values().any(ForcedPseudoStates::any)
    }

    pub fn clear_all_overrides(&mut self) {
        if self.has_any_overrides() {
            self.last_cleared_overrides =
                Some((self.hidden_nodes.clone(), self.forced_states.clone()));
        }
        self.hidden_nodes.clear();
        self.forced_states.clear();
    }

    pub fn undo_clear_overrides(&mut self) -> bool {
        if let Some((hidden, forced)) = self.last_cleared_overrides.take() {
            self.hidden_nodes = hidden;
            self.forced_states = forced;
            true
        } else {
            false
        }
    }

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
            DevToolsAction::UndoClearConsole => {}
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
            DevToolsAction::UndoFrameClearHistory => {}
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
                self.frame.narrow_drawer_tab = match tab {
                    FrameInspectorTab::Pipeline => FrameNarrowDrawerTab::Pipeline,
                    FrameInspectorTab::Resources => FrameNarrowDrawerTab::Resources,
                    FrameInspectorTab::Pixel => FrameNarrowDrawerTab::Pixel,
                };
                self.frame.inspector_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DevToolsAction::FrameSelectNarrowTab(tab) => {
                self.frame.narrow_drawer_tab = tab;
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

    pub fn set_split_ratio(&mut self, ratio: f32) {
        if ratio.is_finite() {
            self.split_ratio = ratio.clamp(DEVTOOLS_MIN_SPLIT_RATIO, DEVTOOLS_MAX_SPLIT_RATIO);
        }
    }

    #[must_use]
    pub const fn default_panel_size(&self) -> f32 {
        match self.dock {
            DevToolsDockSide::Right => DEVTOOLS_DEFAULT_RIGHT_WIDTH,
            DevToolsDockSide::Left => DEVTOOLS_DEFAULT_LEFT_WIDTH,
            DevToolsDockSide::Bottom => DEVTOOLS_DEFAULT_BOTTOM_HEIGHT,
            DevToolsDockSide::Undocked => DEVTOOLS_DEFAULT_RIGHT_WIDTH,
        }
    }

    pub fn reset_panel_size(&mut self, viewport: Vec2) {
        self.panel_size = self.default_panel_size();
        self.panel_size = self.clamped_panel_size(viewport);
    }

    pub fn reset_split_ratio(&mut self) {
        self.split_ratio = DEVTOOLS_DEFAULT_SPLIT_RATIO;
    }

    pub fn set_vram_split_ratio(&mut self, ratio: f32) {
        if ratio.is_finite() {
            self.vram.split_ratio = ratio.clamp(DEVTOOLS_MIN_SPLIT_RATIO, DEVTOOLS_MAX_SPLIT_RATIO);
        }
    }

    pub fn reset_vram_split_ratio(&mut self) {
        self.vram.split_ratio = DEVTOOLS_VRAM_DEFAULT_SPLIT_RATIO;
    }

    pub fn reset_frame_left_split_ratio(&mut self) {
        self.frame.left_split_ratio = DEVTOOLS_FRAME_DEFAULT_LEFT_SPLIT_RATIO;
    }

    pub fn reset_frame_right_split_ratio(&mut self) {
        self.frame.right_split_ratio = DEVTOOLS_FRAME_DEFAULT_RIGHT_SPLIT_RATIO;
    }

    pub fn clear_splitter_drags(&mut self) {
        self.resizing = false;
        self.splitting = false;
        self.frame_left_splitting = false;
        self.frame_right_splitting = false;
    }

    pub fn trigger_copy_feedback(&mut self) {
        let label = DevToolsStrings::for_locale(self.locale).copied.to_owned();
        self.copy_feedback = Some((label, 60));
    }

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

    pub fn clear_text_selection(&mut self) {
        self.text_selection = None;
        self.last_span_click = None;
    }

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

    pub fn select_parent(&mut self, snapshot: &DevToolsSnapshot, node_idx: usize) -> bool {
        let Some(parent_key) = snapshot.nodes.get(node_idx).and_then(|n| n.parent_key) else {
            return false;
        };
        self.selected_key = Some(parent_key);
        self.pick_mode = DevToolsPickMode::Off;
        let _ = self.reveal_elements_node(snapshot, parent_key);
        true
    }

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

#[inline]
#[must_use]
pub(crate) fn sanitize_non_negative_f32(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

#[inline]
#[must_use]
pub(crate) fn sanitize_non_negative_f64(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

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

        state.top_inset = 36.0;
        assert_eq!(
            state.content_viewport(viewport),
            Rect::new(0.0, 0.0, 620.0, 600.0)
        );
        assert_eq!(
            state.panel_rect(viewport),
            Rect::new(620.0, 0.0, 380.0, 600.0)
        );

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

        state.apply_action(DevToolsAction::ResizeDelta(-900.0), viewport);
        assert_eq!(state.clamped_panel_size(viewport), DEVTOOLS_MIN_RIGHT_WIDTH);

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

        assert!(state.navigate_tree_down(&snapshot));
        assert_eq!(state.selected_key, Some(1));
        assert!(state.navigate_tree_down(&snapshot));
        assert_eq!(state.selected_key, Some(2));

        assert!(state.navigate_tree_right(&snapshot));
        assert!(state.expanded_keys.contains(&2));
        assert_eq!(state.selected_key, Some(2));
        assert!(state.navigate_tree_right(&snapshot));
        assert_eq!(state.selected_key, Some(3));

        assert!(state.navigate_tree_left(&snapshot));
        assert_eq!(state.selected_key, Some(2));
        assert!(state.navigate_tree_left(&snapshot));
        assert!(!state.expanded_keys.contains(&2));
        assert_eq!(state.selected_key, Some(2));

        assert!(state.navigate_tree_up(&snapshot));
        assert_eq!(state.selected_key, Some(1));
        assert!(!state.navigate_tree_up(&snapshot));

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

        let mut stats = DevToolsPerfStats::default();
        for i in 1..=140 {
            stats.record_frame(i as f32 * 0.2, 200, 400, 30, 500);
        }
        assert_eq!(stats.frame_time_history_ms.len(), 120);
        assert!(stats.max_frame_ms >= 27.9);
        assert!(stats.p95_frame_ms > 20.0);
        assert_eq!(stats.hit_region_count, 30);
        assert_eq!(stats.glyph_count, 500);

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

        assert!(DevToolsPolicy::Enabled.allows_hotkeys());
        assert!(DevToolsPolicy::Enabled.allows_shift_right_click());
        assert!(DevToolsPolicy::Enabled.injects_context_menu_item());
        assert!(DevToolsPolicy::Enabled.allows_blank_right_click());
        assert!(!DevToolsPolicy::Enabled.is_disabled());

        assert!(DevToolsPolicy::HotkeyOnly.allows_hotkeys());
        assert!(!DevToolsPolicy::HotkeyOnly.allows_shift_right_click());
        assert!(!DevToolsPolicy::HotkeyOnly.injects_context_menu_item());
        assert!(!DevToolsPolicy::HotkeyOnly.allows_blank_right_click());
        assert!(!DevToolsPolicy::HotkeyOnly.is_disabled());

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

        state.perf_zoom = 2.5;
        state.apply_action(DevToolsAction::PerfResetZoom, vp);
        assert_eq!(state.perf_zoom, 1.0);

        state.apply_action(DevToolsAction::SetConsoleLevelMask(0), vp);
        assert_eq!(state.console_level_mask, 0);
        state.apply_action(DevToolsAction::ConsoleRestoreAllLevels, vp);
        assert_eq!(state.console_level_mask, ConsoleLevel::MASK_ALL);

        state.apply_action(DevToolsAction::SetStyleFilter("color".to_owned()), vp);
        state.apply_action(DevToolsAction::ClearStyleFilter, vp);
        assert!(state.style_filter_edit.text().is_empty());

        state.toggle_hide_node(0x99);
        assert!(state.has_any_overrides());
        state.apply_action(DevToolsAction::ClearAllOverrides, vp);
        assert!(!state.has_any_overrides());
        state.apply_action(DevToolsAction::UndoClearOverrides, vp);
        assert!(state.has_any_overrides());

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

        state.vram.selection = Some(VramSelection::Resource(42));
        state.apply_action(DevToolsAction::VramClearSelection, vp);
        assert!(state.vram.selection.is_none());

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

        shell.content.dock = DevToolsDockSide::from(shell.mode);
        assert_eq!(shell.content.dock, DevToolsDockSide::Undocked);
        let undocked_layout = shell.content.dock_shell_layout(Vec2::new(960.0, 640.0));
        assert_eq!(undocked_layout.resize_handle_rect, Rect::ZERO);
        assert_eq!(undocked_layout.shell_rect.size, Vec2::new(960.0, 640.0));
    }

    #[test]
    fn wave20_perf_stats_sanitizes_non_finite_metrics_and_enforces_ring_buffer_cap() {
        let mut stats = DevToolsPerfStats::default();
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

        state.frame.search_query = "101".to_owned();
        let vis_by_id = crate::frame_emit::resolve_visible_frame_events(&capture, &state);
        assert_eq!(vis_by_id, vec![(1, 1)]);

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
