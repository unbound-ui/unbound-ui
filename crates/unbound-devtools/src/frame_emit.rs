//! DevTools 顶层 `Frame`（帧调试）面板发射器与三档响应式布局引擎。
//!
//! 布局三档响应式断点（遵循 `ADR-0116` / `#1499`）：
//! * **宽屏（`panel_width >= 960.0`）**：经典三栏（左 Event 树 220..360px | 中共享 `TextureInspector` | 右 Pipeline/Resources/Pixel 检查器 260..420px）；
//! * **中屏（`640.0 <= panel_width < 960.0`）**：两栏（左共享 `TextureInspector` | 右上下折叠 Event 树 + 检查器）；
//! * **窄屏（`panel_width < 640.0`）**：顶部 28px 事件步进条 + 常驻纹理画布 + 底部 4 Tab 抽屉（Events / Pipeline / Resources / Pixel）。
//!
//! 所有滚动区均显式注册 `ScrollPersistence::Ephemeral`（ADR-0062），裁剪全走 `output.clips`。

use unbound_gpu::data::{BlendMode, GpuClipNode, PrimType};
use unbound_gpu::{
    CaptureMode, GpuMetricAvailability, PassEventKind, PixelHistoryKind, PixelRejectReason,
    RenderFrameCapture, RtAnchorKind, vk,
};
use unbound_icons::FluentIcon;
use unbound_input::{
    ActivationPolicy, ClipRect, CursorKind, DEBUG_LAYER, FocusNode, FocusScope, HitRegion,
    TextInputMode,
};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::badge::BadgeVariant;
use unbound_widgets::button::ButtonVariant;
use unbound_widgets::ergonomics::{AlignX, AlignY};
use unbound_widgets::primitive::outlined;
use unbound_widgets::scroll::{ScrollAxis, ScrollPersistence, ScrollableArea};
use unbound_widgets::{
    BadgeDesc, ButtonDesc, ControlState, FocusVisualMargin, FocusVisualSpec, PointerPhase,
    SPLIT_HANDLE, Severity, TextEditState, TextInputDesc, TextInputVisual, ToastEntry, ToastSpring,
    TreeRowIcon, TreeRowOptions, TreeViewTokens, WidgetOutput,
};

use super::emit::{
    DevToolsPanelLayout, DevToolsPanelOutput, DevToolsZLayer, SpanTextEmitter, TOOLBAR_HEIGHT,
    emit_dock_resize_splitter, emit_internal_splitter, emit_kv_row, emit_native_badge,
    emit_native_button, emit_native_button_with_tokens, emit_native_text_input, emit_native_toast,
    emit_native_tooltip, emit_toolbar_active_dropdown, emit_toolbar_dropdown_list_with_enabled,
    emit_top_panel_toolbar, push_fluent_icon, push_rgba_rect, soft_primary_button_tokens,
};
use super::i18n::DevToolsStrings;
use super::perf_emit::format_bytes;
use super::texture_inspector::{
    TextureInspectorCaps, TextureInspectorKeys, TextureInspectorSource, emit_texture_inspector,
};
use super::tree_bridge::{build_frame_events_tree_forest, frame_tree_desc};
use super::widget_adapter::{DevToolsTreeRowSpec, DevToolsWidgetAdapter};
use super::{
    DEVTOOLS_FRAME_CANVAS_FOCUS_ID, DEVTOOLS_FRAME_CANVAS_LANDMARK_SCOPE_ID,
    DEVTOOLS_FRAME_EVENTS_FOCUS_ID, DEVTOOLS_FRAME_EVENTS_LANDMARK_SCOPE_ID,
    DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID, DEVTOOLS_FRAME_INSPECTOR_LANDMARK_SCOPE_ID,
    DEVTOOLS_FRAME_MAX_LEFT_SPLIT_RATIO, DEVTOOLS_FRAME_MAX_RIGHT_SPLIT_RATIO,
    DEVTOOLS_FRAME_MIN_LEFT_SPLIT_RATIO, DEVTOOLS_FRAME_MIN_RIGHT_SPLIT_RATIO,
    DEVTOOLS_FRAME_SEARCH_FOCUS_ID, DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO, DevToolsDockSide,
    DevToolsPickMode, DevToolsSnapshot, DevToolsSpanSection, DevToolsState, FrameCompareTarget,
    FrameInspectorTab, FrameNarrowDrawerTab, VramChannelFilter, devtools_frame_capture_inspect_key,
    devtools_frame_capture_timing_key, devtools_frame_channel_dropdown_key,
    devtools_frame_channel_key, devtools_frame_channel_menu_key, devtools_frame_checkerboard_key,
    devtools_frame_compare_handle_key, devtools_frame_compare_slot_b_key,
    devtools_frame_compare_slot_b_menu_key, devtools_frame_compare_slot_b_option_key,
    devtools_frame_compare_toggle_key, devtools_frame_crosshair_toggle_key,
    devtools_frame_depth_max_dec_key, devtools_frame_depth_max_inc_key,
    devtools_frame_depth_min_dec_key, devtools_frame_depth_min_inc_key,
    devtools_frame_depth_remap_key, devtools_frame_depth_reset_key, devtools_frame_diag_mode_key,
    devtools_frame_diag_surface_key, devtools_frame_event_row_key, devtools_frame_event_toggle_key,
    devtools_frame_events_scroll_key, devtools_frame_export_png_key, devtools_frame_hdr_ev_dec_key,
    devtools_frame_hdr_ev_inc_key, devtools_frame_hdr_gamma_dec_key,
    devtools_frame_hdr_gamma_inc_key, devtools_frame_hdr_tonemap_key,
    devtools_frame_history_dropdown_key, devtools_frame_history_menu_key,
    devtools_frame_history_option_key, devtools_frame_inspector_scroll_key,
    devtools_frame_inspector_tab_key, devtools_frame_jump_element_key,
    devtools_frame_jump_vram_key, devtools_frame_left_splitter_key, devtools_frame_narrow_tab_key,
    devtools_frame_pick_pixel_key, devtools_frame_pipeline_indirect_key,
    devtools_frame_replay_stage_key, devtools_frame_right_splitter_key,
    devtools_frame_rt_snapshot_key, devtools_frame_search_box_key, devtools_frame_search_clear_key,
    devtools_frame_step_next_key, devtools_frame_step_prev_key, devtools_frame_tex_canvas_key,
    devtools_frame_tex_fit_key, devtools_frame_tex_more_menu_key,
    devtools_frame_tex_more_popup_key, devtools_frame_tex_one_to_one_key, devtools_frame_toast_key,
    devtools_frame_unpin_rt_key, devtools_panel_key,
};

/// 宽屏三栏响应式断点（逻辑像素）。
pub const FRAME_WIDE_BREAKPOINT: f32 = 960.0;
/// 中屏两栏响应式断点（逻辑像素）。
pub const FRAME_MEDIUM_BREAKPOINT: f32 = 640.0;

const FRAME_SUB_TOOLBAR_HEIGHT: f32 = 30.0;
const FRAME_WARN_BAR_HEIGHT: f32 = 24.0;
const FRAME_STEPPER_HEIGHT: f32 = 28.0;
const FRAME_TAB_BAR_HEIGHT: f32 = 28.0;
const FRAME_SEARCH_HEIGHT: f32 = 28.0;
const FRAME_EVENT_ROW_HEIGHT: f32 = 24.0;

/// `Frame` 面板三档响应式布局档位。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FrameLayoutTier {
    /// `>= 960px`：左 Event 树 | 中 TextureInspector | 右 Inspector。
    Wide,
    /// `640..960px`：左 TextureInspector | 右上下 Event 树 + Inspector。
    Medium,
    /// `< 640px`：步进条 + 常驻画布 + 底部 4 Tab 抽屉。
    Narrow,
}

impl FrameLayoutTier {
    /// 根据面板逻辑宽度判定响应式档位。
    #[must_use]
    pub fn from_width(panel_width: f32) -> Self {
        if panel_width >= FRAME_WIDE_BREAKPOINT {
            Self::Wide
        } else if panel_width >= FRAME_MEDIUM_BREAKPOINT {
            Self::Medium
        } else {
            Self::Narrow
        }
    }
}

/// `Frame` 面板各语义分区矩形布局（供命中测试、滚动夹紧与单元测试断言）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FramePanelLayout {
    /// 当前生效的响应式档位。
    pub tier: Option<FrameLayoutTier>,
    /// 二级操作条（Capture / Timing Only / History / Pick Pixel）。
    pub sub_toolbar_rect: Rect,
    /// 非阻断告警徽标条（无告警时高度为 `0`）。
    pub warning_bar_rect: Rect,
    /// 窄屏顶部事件步进条（仅 `Narrow` 非零）。
    pub stepper_rect: Rect,
    /// 左侧或右上 Event 树区域（含搜索框 + 滚动列表）。
    pub events_rect: Rect,
    /// 中央或主共享纹理检视器区域。
    pub canvas_pane_rect: Rect,
    /// 右侧或底部属性检查器 Tab 栏。
    pub inspector_tab_bar_rect: Rect,
    /// 右侧或底部属性检查器可滚动内容视口。
    pub inspector_body_rect: Rect,
    /// 左栏分隔拖拽条（仅 `Wide` 非零）。
    pub left_splitter_rect: Rect,
    /// 右栏分隔拖拽条（`Wide` / `Medium` 非零）。
    pub right_splitter_rect: Rect,
    /// 双槽卷帘对比异分辨率角标矩形（同分辨率或未启用对比时为 `None`）。
    pub compare_res_mismatch_badge_rect: Option<Rect>,
    /// 双槽卷帘对比异分辨率角标文案（同分辨率或未启用对比时为 `None`）。
    pub compare_res_mismatch_badge_text: Option<String>,
    /// 纹理在中间画布中的实际绘制矩形（供宿主统一归一化 `compare_wipe` 拖拽比例）。
    pub full_tex_rect: Rect,
}

/// 判断给定抓帧是否存在任一非阻断状态告警（视口缩放、资源过期、时间戳截断或 RT 预算截断）。
#[must_use]
pub fn capture_has_warnings(capture: Option<&RenderFrameCapture>) -> bool {
    capture.is_some_and(|c| {
        c.viewport_resized_since_capture
            || !c.stale_resources.is_empty()
            || c.timestamps_truncated
            || c.rt_budget_truncated
    })
}

/// 构造 `Frame` 面板的共享纹理检视器热区键表。
#[must_use]
pub fn frame_texture_inspector_keys() -> TextureInspectorKeys {
    TextureInspectorKeys {
        canvas: devtools_frame_tex_canvas_key(),
        zoom_fit: devtools_frame_tex_fit_key(),
        zoom_one_to_one: devtools_frame_tex_one_to_one_key(),
        channel_key: devtools_frame_channel_key,
        channel_dropdown: devtools_frame_channel_dropdown_key(),
        checkerboard: devtools_frame_checkerboard_key(),
        export_png: devtools_frame_export_png_key(),
        overlay_bounds: None,
        depth_remap: Some(devtools_frame_depth_remap_key()),
        hdr_tonemap: Some(devtools_frame_hdr_tonemap_key()),
        compare_toggle: Some(devtools_frame_compare_toggle_key()),
        compare_handle: Some(devtools_frame_compare_handle_key()),
        diagnostic_mode: Some(devtools_frame_diag_mode_key()),
        diagnostic_surface: Some(devtools_frame_diag_surface_key()),
        crosshair_toggle: Some(devtools_frame_crosshair_toggle_key()),
        more_menu: Some(devtools_frame_tex_more_menu_key()),
        compare_slot_b: Some(devtools_frame_compare_slot_b_key()),
        depth_min_dec: Some(devtools_frame_depth_min_dec_key()),
        depth_min_inc: Some(devtools_frame_depth_min_inc_key()),
        depth_max_dec: Some(devtools_frame_depth_max_dec_key()),
        depth_max_inc: Some(devtools_frame_depth_max_inc_key()),
        depth_reset: Some(devtools_frame_depth_reset_key()),
        hdr_ev_dec: Some(devtools_frame_hdr_ev_dec_key()),
        hdr_ev_inc: Some(devtools_frame_hdr_ev_inc_key()),
        hdr_gamma_dec: Some(devtools_frame_hdr_gamma_dec_key()),
        hdr_gamma_inc: Some(devtools_frame_hdr_gamma_inc_key()),
        hdr_reset: Some(crate::devtools_frame_hdr_reset_key()),
        hdr_tonemap_op_key: Some(crate::devtools_frame_hdr_tonemap_op_key),
    }
}

/// 计算 `Frame` 面板外壳布局（外框、抽屉拖拽柄与顶部统一工具栏）。
#[must_use]
pub fn compute_frame_shell_layout(viewport: Vec2, state: &DevToolsState) -> DevToolsPanelLayout {
    let panel_rect = state.panel_rect(viewport);
    let handle_thickness = match state.dock {
        DevToolsDockSide::Right | DevToolsDockSide::Left => SPLIT_HANDLE.min(panel_rect.size.x),
        DevToolsDockSide::Bottom => SPLIT_HANDLE.min(panel_rect.size.y),
        DevToolsDockSide::Undocked => 0.0,
    };
    let resize_handle_rect = match state.dock {
        DevToolsDockSide::Right => Rect::new(
            panel_rect.origin.x,
            panel_rect.origin.y,
            handle_thickness,
            panel_rect.size.y,
        ),
        DevToolsDockSide::Left => Rect::new(
            panel_rect.max().x - handle_thickness,
            panel_rect.origin.y,
            handle_thickness,
            panel_rect.size.y,
        ),
        DevToolsDockSide::Bottom => Rect::new(
            panel_rect.origin.x,
            panel_rect.origin.y,
            panel_rect.size.x,
            handle_thickness,
        ),
        DevToolsDockSide::Undocked => Rect::ZERO,
    };

    let (inner_x, inner_y, inner_w, inner_h) = match state.dock {
        DevToolsDockSide::Right => (
            panel_rect.origin.x + handle_thickness,
            panel_rect.origin.y,
            (panel_rect.size.x - handle_thickness).max(0.0),
            panel_rect.size.y,
        ),
        DevToolsDockSide::Left => (
            panel_rect.origin.x,
            panel_rect.origin.y,
            (panel_rect.size.x - handle_thickness).max(0.0),
            panel_rect.size.y,
        ),
        DevToolsDockSide::Bottom => (
            panel_rect.origin.x,
            panel_rect.origin.y + handle_thickness,
            panel_rect.size.x,
            (panel_rect.size.y - handle_thickness).max(0.0),
        ),
        DevToolsDockSide::Undocked => (
            panel_rect.origin.x,
            panel_rect.origin.y,
            panel_rect.size.x,
            panel_rect.size.y,
        ),
    };

    let toolbar_h = TOOLBAR_HEIGHT.min(inner_h);
    let toolbar_rect = Rect::new(inner_x, inner_y, inner_w, toolbar_h);
    let body_y = inner_y + toolbar_h;
    let body_h = (inner_h - toolbar_h).max(0.0);
    let body_rect = Rect::new(inner_x, body_y, inner_w, body_h);

    DevToolsPanelLayout {
        panel_rect,
        resize_handle_rect,
        toolbar_rect,
        search_rect: Rect::ZERO,
        tree_rect: Rect::ZERO,
        splitter_rect: Rect::ZERO,
        tab_bar_rect: Rect::ZERO,
        detail_rect: body_rect,
        breadcrumb_rect: Rect::ZERO,
    }
}

/// 根据当前面板尺寸与告警状态，计算 `Frame` 面板的三档响应式内部几何切分。
#[must_use]
pub fn compute_frame_panel_layout(
    shell: &DevToolsPanelLayout,
    state: &DevToolsState,
    has_warnings: bool,
) -> FramePanelLayout {
    let body = shell.detail_rect;
    let tier = FrameLayoutTier::from_width(shell.panel_rect.size.x);
    let mut layout = FramePanelLayout {
        tier: Some(tier),
        ..FramePanelLayout::default()
    };
    if body.size.x <= 8.0 || body.size.y <= 8.0 {
        return layout;
    }

    let mut cur_y = body.origin.y;
    let sub_h = FRAME_SUB_TOOLBAR_HEIGHT.min((body.max().y - cur_y).max(0.0));
    layout.sub_toolbar_rect = Rect::new(body.origin.x, cur_y, body.size.x, sub_h);
    cur_y += sub_h;

    if has_warnings {
        let warn_h = FRAME_WARN_BAR_HEIGHT.min((body.max().y - cur_y).max(0.0));
        layout.warning_bar_rect = Rect::new(body.origin.x, cur_y, body.size.x, warn_h);
        cur_y += warn_h;
    }

    let rem_h = (body.max().y - cur_y).max(0.0);
    let rem_rect = Rect::new(body.origin.x, cur_y, body.size.x, rem_h);

    match tier {
        FrameLayoutTier::Wide => {
            let left_w = (rem_rect.size.x * state.frame.left_split_ratio).clamp(220.0, 360.0);
            let right_w = (rem_rect.size.x * state.frame.right_split_ratio).clamp(260.0, 420.0);
            let center_w = (rem_rect.size.x - left_w - right_w - SPLIT_HANDLE * 2.0).max(160.0);
            let actual_right_w =
                (rem_rect.size.x - left_w - center_w - SPLIT_HANDLE * 2.0).max(120.0);

            layout.events_rect = Rect::new(rem_rect.origin.x, rem_rect.origin.y, left_w, rem_h);
            layout.left_splitter_rect = Rect::new(
                layout.events_rect.max().x,
                rem_rect.origin.y,
                SPLIT_HANDLE,
                rem_h,
            );
            layout.canvas_pane_rect = Rect::new(
                layout.left_splitter_rect.max().x,
                rem_rect.origin.y,
                center_w,
                rem_h,
            );
            layout.right_splitter_rect = Rect::new(
                layout.canvas_pane_rect.max().x,
                rem_rect.origin.y,
                SPLIT_HANDLE,
                rem_h,
            );
            let right_x = layout.right_splitter_rect.max().x;
            let tab_h = FRAME_TAB_BAR_HEIGHT.min(rem_h);
            layout.inspector_tab_bar_rect =
                Rect::new(right_x, rem_rect.origin.y, actual_right_w, tab_h);
            layout.inspector_body_rect = Rect::new(
                right_x,
                rem_rect.origin.y + tab_h,
                actual_right_w,
                (rem_h - tab_h).max(0.0),
            );
        }
        FrameLayoutTier::Medium => {
            let right_w = (rem_rect.size.x * state.frame.right_split_ratio.max(0.36))
                .clamp(240.0, (rem_rect.size.x * 0.48).max(240.0));
            let left_w = (rem_rect.size.x - right_w - SPLIT_HANDLE).max(160.0);

            layout.canvas_pane_rect =
                Rect::new(rem_rect.origin.x, rem_rect.origin.y, left_w, rem_h);
            layout.right_splitter_rect = Rect::new(
                layout.canvas_pane_rect.max().x,
                rem_rect.origin.y,
                SPLIT_HANDLE,
                rem_h,
            );
            let right_x = layout.right_splitter_rect.max().x;
            let events_h = (rem_h * 0.44).clamp(110.0, (rem_h - 120.0).max(110.0));
            layout.events_rect = Rect::new(right_x, rem_rect.origin.y, right_w, events_h);

            let insp_y = layout.events_rect.max().y;
            let insp_h = (rem_rect.max().y - insp_y).max(0.0);
            let tab_h = FRAME_TAB_BAR_HEIGHT.min(insp_h);
            layout.inspector_tab_bar_rect = Rect::new(right_x, insp_y, right_w, tab_h);
            layout.inspector_body_rect =
                Rect::new(right_x, insp_y + tab_h, right_w, (insp_h - tab_h).max(0.0));
        }
        FrameLayoutTier::Narrow => {
            let step_h = FRAME_STEPPER_HEIGHT.min(rem_h);
            layout.stepper_rect = Rect::new(
                rem_rect.origin.x,
                rem_rect.origin.y,
                rem_rect.size.x,
                step_h,
            );
            let after_step_y = layout.stepper_rect.max().y;
            let after_step_h = (rem_rect.max().y - after_step_y).max(0.0);
            let canvas_h = (after_step_h * 0.46).clamp(120.0, (after_step_h - 100.0).max(120.0));
            layout.canvas_pane_rect =
                Rect::new(rem_rect.origin.x, after_step_y, rem_rect.size.x, canvas_h);

            let drawer_y = layout.canvas_pane_rect.max().y;
            let drawer_h = (rem_rect.max().y - drawer_y).max(0.0);
            let tab_h = FRAME_TAB_BAR_HEIGHT.min(drawer_h);
            layout.inspector_tab_bar_rect =
                Rect::new(rem_rect.origin.x, drawer_y, rem_rect.size.x, tab_h);
            let body_r = Rect::new(
                rem_rect.origin.x,
                drawer_y + tab_h,
                rem_rect.size.x,
                (drawer_h - tab_h).max(0.0),
            );
            if state.frame.narrow_drawer_tab == FrameNarrowDrawerTab::Events {
                layout.events_rect = body_r;
            } else {
                layout.inspector_body_rect = body_r;
            }
        }
    }

    layout
}

/// 根据搜索词与折叠状态解析当前可见的事件树扁平列表（返回 `(event_slice_index, depth)`）。
#[must_use]
pub fn resolve_visible_frame_events(
    capture: &RenderFrameCapture,
    state: &DevToolsState,
) -> Vec<(usize, u32)> {
    let query = state.frame.search_query.trim();
    let mut id_to_idx: rustc_hash::FxHashMap<u32, usize> =
        rustc_hash::FxHashMap::with_capacity_and_hasher(capture.events.len(), Default::default());
    for (idx, ev) in capture.events.iter().enumerate() {
        id_to_idx.entry(ev.event_id).or_insert(idx);
    }

    let mut visible = Vec::with_capacity(capture.events.len());
    let mut visited = rustc_hash::FxHashSet::default();
    let mut id_buf = [0u8; 10];
    for (idx, ev) in capture.events.iter().enumerate() {
        if !query.is_empty() {
            let name_match = crate::contains_ascii_ignore_case(&ev.name, query);
            let id_match =
                !name_match && crate::format_u32_stack(ev.event_id, &mut id_buf).contains(query);
            if !name_match && !id_match {
                continue;
            }
        }

        let mut depth = 0u32;
        let mut cur_parent = ev.parent_id;
        let mut hidden_by_ancestor = false;
        visited.clear();
        visited.insert(ev.event_id);
        while let Some(pid) = cur_parent {
            if !visited.insert(pid) {
                break;
            }
            depth = depth.saturating_add(1);
            if state.frame.collapsed_event_ids.contains(&pid) {
                hidden_by_ancestor = true;
                break;
            }
            cur_parent = id_to_idx
                .get(&pid)
                .and_then(|&p_idx| capture.events[p_idx].parent_id);
        }
        if hidden_by_ancestor && query.is_empty() {
            continue;
        }
        visible.push((idx, depth));
    }
    visible
}

/// 发射 `DevToolsPanel::Frame` 完整顶层面板。
pub(super) fn emit_frame_panel(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    mut emitter: SpanTextEmitter<'_, '_>,
    z_base: u16,
) -> DevToolsPanelOutput {
    let shell = compute_frame_shell_layout(snapshot.viewport, state);
    let capture = snapshot.active_frame_capture.as_ref();
    let has_warnings = capture_has_warnings(capture);
    let mut frame_layout = compute_frame_panel_layout(&shell, state, has_warnings);

    let mut out = WidgetOutput::default();
    let mut tooltips: Vec<(u64, Rect, &'static str)> = Vec::new();
    let strings = &DevToolsStrings::for_locale(state.locale);

    let _ = z_base;
    let z_bg = DevToolsZLayer::PanelBg.z();
    let z_content = DevToolsZLayer::Content.z();
    let z_text = z_content + 4;
    let z_chrome = DevToolsZLayer::Chrome.z();
    let z_handle = DevToolsZLayer::Handle.z();

    // 1. 面板主底板 + 背景拦截热区。
    out.primitives.push(outlined(
        shell.panel_rect,
        0.0,
        Token::SURFACE,
        Token::DIVIDER,
        1.0,
        0.0,
        z_bg,
    ));
    out.sub_hits.push(HitRegion::new(
        devtools_panel_key(),
        DEBUG_LAYER,
        u32::from(z_bg),
        shell.panel_rect,
    ));

    // 抽屉外边缘拖拽柄（统一经 emit_splitter_bar 渲染）。
    emit_dock_resize_splitter(&shell, state, z_handle, &mut out, &mut emitter);

    // 2. 顶部统一 5-Tab 工具栏。
    let toolbar_anchors = emit_top_panel_toolbar(
        shell.toolbar_rect,
        snapshot,
        state,
        z_chrome,
        z_text,
        &mut out,
        &mut emitter,
        &mut tooltips,
    );

    // 3. Frame 二级操作条（Capture Inspect / Timing Only / History / Pick Pixel）。
    let history_btn_rect = emit_frame_sub_toolbar(
        frame_layout.sub_toolbar_rect,
        snapshot,
        state,
        strings,
        z_chrome,
        z_text,
        &mut out,
        &mut emitter,
        &mut tooltips,
    );

    // 4. 非阻断状态告警徽标条。
    if has_warnings
        && frame_layout.warning_bar_rect.size.y > 2.0
        && let Some(cap) = capture
    {
        emit_frame_warning_bar(
            frame_layout.warning_bar_rect,
            cap,
            strings,
            z_chrome,
            &mut out,
            &mut emitter,
        );
    }

    // 5. 窄屏事件步进条。
    if frame_layout.stepper_rect.size.y > 2.0 {
        emit_narrow_stepper(
            frame_layout.stepper_rect,
            capture,
            state,
            strings,
            z_chrome,
            z_text,
            &mut out,
            &mut emitter,
            &mut tooltips,
        );
    }

    // Frame 左/右双内部分割条（统一经 emit_splitter_bar 渲染）。
    emit_internal_splitter(
        devtools_frame_left_splitter_key(),
        frame_layout.left_splitter_rect,
        ScrollAxis::Horizontal,
        state.hovered_key == Some(devtools_frame_left_splitter_key()),
        state.frame_left_splitting,
        "Frame events and canvas splitter",
        (
            f64::from(state.frame.left_split_ratio * 100.0),
            f64::from(DEVTOOLS_FRAME_MIN_LEFT_SPLIT_RATIO * 100.0),
            f64::from(DEVTOOLS_FRAME_MAX_LEFT_SPLIT_RATIO * 100.0),
            Some(f64::from(DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO * 100.0)),
        ),
        z_handle,
        &mut out,
        &mut emitter,
    );
    emit_internal_splitter(
        devtools_frame_right_splitter_key(),
        frame_layout.right_splitter_rect,
        ScrollAxis::Horizontal,
        state.hovered_key == Some(devtools_frame_right_splitter_key()),
        state.frame_right_splitting,
        "Frame canvas and inspector splitter",
        (
            f64::from(state.frame.right_split_ratio * 100.0),
            f64::from(DEVTOOLS_FRAME_MIN_RIGHT_SPLIT_RATIO * 100.0),
            f64::from(DEVTOOLS_FRAME_MAX_RIGHT_SPLIT_RATIO * 100.0),
            Some(f64::from(DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO * 100.0)),
        ),
        z_handle,
        &mut out,
        &mut emitter,
    );

    // 6. 中央/主共享纹理检视器（全开 TextureInspectorCaps::FRAME + F6 画布地标）。
    let has_canvas_landmark =
        frame_layout.canvas_pane_rect.size.x > 4.0 && frame_layout.canvas_pane_rect.size.y > 4.0;
    if has_canvas_landmark {
        emitter.focus_payload.begin_scope(
            FocusScope::new(DEVTOOLS_FRAME_CANVAS_LANDMARK_SCOPE_ID).with_landmark(true),
        );
        emitter.focus_payload.push_node(
            FocusNode::new(DEVTOOLS_FRAME_CANVAS_FOCUS_ID)
                .with_activation(ActivationPolicy::Custom),
        );
    }
    let (src_a, src_b) = resolve_frame_texture_source(snapshot, state);
    let tex_keys = frame_texture_inspector_keys();
    let compare_b_label =
        describe_compare_target_b(state.frame.compare_target_b, snapshot, strings);
    let tex_res = emit_texture_inspector(
        frame_layout.canvas_pane_rect,
        TextureInspectorCaps::FRAME,
        &state.frame.texture,
        src_a.as_ref(),
        src_b.as_ref(),
        &tex_keys,
        Some(compare_b_label.as_str()),
        state.hovered_key,
        strings,
        z_chrome,
        z_content,
        z_text,
        &mut out,
        &mut emitter,
        &mut tooltips,
    );
    if has_canvas_landmark {
        let visual_rect = if tex_res.canvas_rect.size.x > 4.0 && tex_res.canvas_rect.size.y > 4.0 {
            tex_res.canvas_rect
        } else {
            frame_layout.canvas_pane_rect
        };
        emitter.focus_payload.push_visual(
            DEVTOOLS_FRAME_CANVAS_FOCUS_ID,
            FocusVisualSpec::new(visual_rect, 2.0).with_margin(FocusVisualMargin::Standard),
            None,
        );
        emitter.focus_payload.end_scope();
    }
    frame_layout.full_tex_rect = tex_res.full_tex_rect;
    frame_layout.compare_res_mismatch_badge_rect = tex_res.compare_res_mismatch_badge_rect;
    frame_layout.compare_res_mismatch_badge_text = tex_res.compare_res_mismatch_badge_text;

    // 7. 事件树（Wide 左栏 / Medium 右上 / Narrow Events 抽屉）。
    let events_content_h =
        if frame_layout.events_rect.size.x > 4.0 && frame_layout.events_rect.size.y > 4.0 {
            emit_frame_events_pane(
                frame_layout.events_rect,
                capture,
                state,
                strings,
                z_chrome,
                z_content,
                z_text,
                &mut out,
                &mut emitter,
            )
        } else {
            0.0
        };

    // 8. 右栏/底栏属性检查器 Tab 栏与内容区（含 F6 检查器地标）。
    let has_inspector_landmark = (frame_layout.inspector_tab_bar_rect.size.x > 4.0
        && frame_layout.inspector_tab_bar_rect.size.y > 4.0)
        || (frame_layout.inspector_body_rect.size.x > 4.0
            && frame_layout.inspector_body_rect.size.y > 4.0);
    if has_inspector_landmark {
        emitter.focus_payload.begin_scope(
            FocusScope::new(DEVTOOLS_FRAME_INSPECTOR_LANDMARK_SCOPE_ID).with_landmark(true),
        );
        emitter
            .focus_payload
            .push_node(FocusNode::new(DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID));
        let insp_visual_rect = if frame_layout.inspector_body_rect.size.y > 4.0 {
            frame_layout
                .inspector_tab_bar_rect
                .union(&frame_layout.inspector_body_rect)
        } else {
            frame_layout.inspector_tab_bar_rect
        };
        emitter.focus_payload.push_visual(
            DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID,
            FocusVisualSpec::new(insp_visual_rect, 2.0),
            None,
        );
    }
    if frame_layout.inspector_tab_bar_rect.size.x > 4.0
        && frame_layout.inspector_tab_bar_rect.size.y > 4.0
    {
        emit_inspector_tab_bar(
            frame_layout.inspector_tab_bar_rect,
            frame_layout.tier.unwrap_or(FrameLayoutTier::Wide),
            state,
            strings,
            z_chrome,
            &mut out,
            &mut emitter,
        );
    }

    let inspector_content_h = if frame_layout.inspector_body_rect.size.x > 4.0
        && frame_layout.inspector_body_rect.size.y > 4.0
    {
        emit_inspector_body(
            frame_layout.inspector_body_rect,
            snapshot,
            capture,
            state,
            strings,
            z_chrome,
            z_text,
            &mut out,
            &mut emitter,
        )
    } else {
        0.0
    };
    if has_inspector_landmark {
        emitter.focus_payload.end_scope();
    }

    // 9. 下拉菜单（历史抓帧、窄屏通道、溢出更多菜单、卷帘对比 B 槽、Dock、TargetWindow）。
    if state.frame.history_dropdown_open && history_btn_rect.size.x > 1.0 {
        let mut items: Vec<(u64, String, bool, bool, Option<FluentIcon>)> = Vec::new();
        for (idx, item) in snapshot.frame_history.iter().enumerate() {
            let pin_mark = if item.pinned {
                format!(" [{}]", strings.frame_pin_badge)
            } else {
                String::new()
            };
            let ms_str = item.total_gpu_ms.map_or_else(
                || strings.frame_timing_unavailable.to_owned(),
                |m| format!("{m:.2}ms"),
            );
            let label = format!(
                "#{} ({}×{}, {}){}",
                item.frame_index, item.viewport_extent.0, item.viewport_extent.1, ms_str, pin_mark
            );
            let active = state.frame.selected_capture_id == Some(item.capture_id)
                || (state.frame.selected_capture_id.is_none()
                    && snapshot.active_capture_id == Some(item.capture_id));
            items.push((
                devtools_frame_history_option_key(idx),
                label,
                active,
                true,
                None,
            ));
        }
        if !items.is_empty() {
            items.push((
                crate::devtools_frame_history_clear_key(),
                strings.frame_history_clear.to_owned(),
                false,
                true,
                Some(FluentIcon::Delete),
            ));
            emit_toolbar_dropdown_list_with_enabled(
                devtools_frame_history_menu_key(),
                &items,
                state.hovered_key,
                Vec2::new(history_btn_rect.origin.x, history_btn_rect.max().y + 2.0),
                snapshot.viewport,
                history_btn_rect.size.x.max(160.0),
                DevToolsZLayer::SubDropdown.z(),
                &mut out,
                &mut emitter,
            );
        }
    }

    if state.frame.texture.channel_dropdown_open && tex_res.channel_dropdown_btn_rect.size.x > 1.0 {
        let items: Vec<(u64, String, bool, bool, Option<FluentIcon>)> = VramChannelFilter::ALL
            .iter()
            .copied()
            .map(|ch| {
                (
                    devtools_frame_channel_key(ch),
                    ch.label().to_owned(),
                    state.frame.texture.channel == ch,
                    true,
                    None,
                )
            })
            .collect();
        emit_toolbar_dropdown_list_with_enabled(
            devtools_frame_channel_menu_key(),
            &items,
            state.hovered_key,
            Vec2::new(
                tex_res.channel_dropdown_btn_rect.origin.x,
                tex_res.channel_dropdown_btn_rect.max().y + 2.0,
            ),
            snapshot.viewport,
            tex_res.channel_dropdown_btn_rect.size.x.max(88.0),
            DevToolsZLayer::SubDropdown.z(),
            &mut out,
            &mut emitter,
        );
    }

    if state.frame.texture.more_menu_open
        && !tex_res.overflow_items.is_empty()
        && tex_res.more_menu_btn_rect.size.x > 1.0
    {
        let items: Vec<(u64, String, bool, bool, Option<FluentIcon>)> = tex_res
            .overflow_items
            .iter()
            .map(|item| {
                (
                    item.key,
                    item.label.clone(),
                    item.active,
                    !item.disabled,
                    None,
                )
            })
            .collect();
        emit_toolbar_dropdown_list_with_enabled(
            devtools_frame_tex_more_popup_key(),
            &items,
            state.hovered_key,
            Vec2::new(
                tex_res.more_menu_btn_rect.origin.x,
                tex_res.more_menu_btn_rect.max().y + 2.0,
            ),
            snapshot.viewport,
            160.0,
            DevToolsZLayer::SubDropdown.z(),
            &mut out,
            &mut emitter,
        );
    }

    if state.frame.compare_slot_b_menu_open && tex_res.compare_slot_b_btn_rect.size.x > 1.0 {
        let options = build_compare_slot_b_options(snapshot, state, strings);
        if !options.is_empty() {
            let items: Vec<(u64, String, bool, bool, Option<FluentIcon>)> = options
                .iter()
                .enumerate()
                .map(|(idx, (target, label))| {
                    (
                        devtools_frame_compare_slot_b_option_key(idx),
                        label.clone(),
                        state.frame.compare_target_b == *target,
                        true,
                        None,
                    )
                })
                .collect();
            emit_toolbar_dropdown_list_with_enabled(
                devtools_frame_compare_slot_b_menu_key(),
                &items,
                state.hovered_key,
                Vec2::new(
                    tex_res.compare_slot_b_btn_rect.origin.x,
                    tex_res.compare_slot_b_btn_rect.max().y + 2.0,
                ),
                snapshot.viewport,
                tex_res.compare_slot_b_btn_rect.size.x.max(150.0),
                DevToolsZLayer::SubDropdown.z(),
                &mut out,
                &mut emitter,
            );
        }
    }

    emit_toolbar_active_dropdown(
        state,
        toolbar_anchors,
        snapshot.viewport,
        DevToolsZLayer::ToolbarDropdown.z(),
        &mut out,
        &mut emitter,
    );

    // 10. 非阻断 Toast 轻提示。
    if let Some((msg, frames)) = state.frame.toast.as_ref()
        && *frames > 0
        && shell.panel_rect.size.x >= 180.0
    {
        let tw = (emitter.measure_width(msg, 10.5, 500) + 48.0)
            .ceil()
            .clamp(160.0, (shell.panel_rect.size.x - 24.0).max(160.0));
        let toast_rect = Rect::new(
            shell.panel_rect.max().x - tw - 12.0,
            shell.panel_rect.max().y - 38.0,
            tw,
            28.0,
        );
        let mut entry =
            ToastEntry::new(devtools_frame_toast_key(), msg.as_str(), Severity::Warning);
        entry.copyable = false;
        entry.y_spring = ToastSpring::new(0.0);
        entry.opacity_spring = ToastSpring::new(1.0);
        emit_native_toast(
            &mut out,
            &mut emitter,
            devtools_frame_toast_key(),
            &entry,
            toast_rect,
            msg.as_str(),
            10.5,
            500,
            DevToolsZLayer::Toast.z(),
        );
    }

    // 10.5 Frame 事件树级联右键菜单（位于 DEBUG_LAYER 顶层，自动视口边界夹紧）。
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

    // 11. 悬停 Tooltip。
    if !state.dock_menu_open
        && !state.target_menu_open
        && !state.panel_add_menu_open
        && !state.context_menu.open
        && !state.frame.history_dropdown_open
        && !state.frame.texture.channel_dropdown_open
        && !state.frame.texture.more_menu_open
        && !state.frame.compare_slot_b_menu_open
        && let Some(hovered_key) = state.hovered_key
        && let Some(&(_, anchor_rect, label)) = tooltips.iter().find(|(k, _, _)| *k == hovered_key)
    {
        emit_native_tooltip(
            hovered_key,
            anchor_rect,
            label,
            shell.panel_rect,
            DevToolsZLayer::Tooltip.z(),
            &mut out,
            &mut emitter,
        );
    }

    let focus_payload =
        super::emit::finalize_devtools_focus_payload(&shell, state, &out, emitter.focus_payload);
    let spans = emitter.spans;
    DevToolsPanelOutput {
        output: out,
        layout: shell,
        tree_clip_rect: Rect::ZERO,
        detail_clip_rect: Rect::ZERO,
        tree_primitive_range: 0..0,
        detail_primitive_range: 0..0,
        tree_content_height: 0.0,
        detail_content_height: 0.0,
        selectable_spans: spans,
        context_menu_rect,
        context_menu_item_rects,
        context_submenu_rect,
        context_submenu_item_rects,
        vram_preview_binding: None,
        vram_preview_primitive_index: None,
        preview_slots: tex_res.preview_slots,
        preview_primitive_indices: tex_res.preview_primitive_indices,
        frame_events_content_height: events_content_h,
        frame_inspector_content_height: inspector_content_h,
        frame_layout: Some(frame_layout),
        focus_payload,
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_frame_sub_toolbar(
    rect: Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltips: &mut Vec<(u64, Rect, &'static str)>,
) -> Rect {
    if rect.size.x <= 8.0 || rect.size.y <= 4.0 {
        return Rect::ZERO;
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

    let mut x = rect.origin.x + 8.0;
    let y = rect.origin.y + 3.0;
    let h = (rect.size.y - 6.0).max(18.0);
    let max_x = rect.max().x - 8.0;

    // 1. Capture (Inspect) 主按钮。
    let cap_w = (emitter.measure_width(strings.frame_capture_inspect, 10.5, 600) + 18.0).max(88.0);
    if x + cap_w <= max_x {
        let r = Rect::new(x, y, cap_w, h);
        let key = devtools_frame_capture_inspect_key();
        let mut desc =
            ButtonDesc::new(r, strings.frame_capture_inspect).with_variant(ButtonVariant::Primary);
        desc.radius = 4.0;
        let ctrl = ControlState {
            phase: if state.hovered_key == Some(key) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            focused: false,
            focus_visible: false,
            disabled: false,
            selected: false,
        };
        emit_native_button(
            out,
            emitter,
            key,
            &desc,
            ctrl,
            strings.frame_capture_inspect,
            10.5,
            600,
            z_chrome + 1,
            None,
        );
        x += cap_w + 6.0;
    }

    // 2. Timing Only 按钮。
    let tim_w = (emitter.measure_width(strings.frame_capture_timing, 10.5, 500) + 16.0).max(74.0);
    if x + tim_w <= max_x {
        let r = Rect::new(x, y, tim_w, h);
        let key = devtools_frame_capture_timing_key();
        let mut desc =
            ButtonDesc::new(r, strings.frame_capture_timing).with_variant(ButtonVariant::Secondary);
        desc.radius = 4.0;
        let ctrl = ControlState {
            phase: if state.hovered_key == Some(key) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            focused: false,
            focus_visible: false,
            disabled: false,
            selected: false,
        };
        emit_native_button(
            out,
            emitter,
            key,
            &desc,
            ctrl,
            strings.frame_capture_timing,
            10.5,
            500,
            z_chrome + 1,
            None,
        );
        x += tim_w + 6.0;
    }

    // 3. History 下拉选择器。
    let mut history_btn_rect = Rect::ZERO;
    let hist_label = if let Some(cap) = snapshot.active_frame_capture.as_ref() {
        format!("{} #{} ▾", strings.frame_history_label, cap.frame_index)
    } else {
        format!(
            "{} ({}) ▾",
            strings.frame_history_label,
            snapshot.frame_history.len()
        )
    };
    let hist_w = (emitter.measure_width(&hist_label, 10.5, 500) + 16.0).clamp(84.0, 170.0);
    if x + hist_w <= max_x {
        let r = Rect::new(x, y, hist_w, h);
        history_btn_rect = r;
        let key = devtools_frame_history_dropdown_key();
        let mut desc = ButtonDesc::new(r, &hist_label).with_variant(ButtonVariant::Secondary);
        desc.radius = 4.0;
        let ctrl = ControlState {
            phase: if state.hovered_key == Some(key) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            focused: false,
            focus_visible: false,
            disabled: snapshot.frame_history.is_empty(),
            selected: state.frame.history_dropdown_open,
        };
        emit_native_button(
            out,
            emitter,
            key,
            &desc,
            ctrl,
            &hist_label,
            10.5,
            500,
            z_chrome + 1,
            None,
        );
        x += hist_w + 6.0;
    }

    // 4. Pick Pixel 全局互斥按钮。
    let pick_w = (emitter.measure_width(strings.frame_pick_pixel, 10.5, 600) + 18.0).max(76.0);
    if x + pick_w <= max_x {
        let r = Rect::new(x, y, pick_w, h);
        let key = devtools_frame_pick_pixel_key();
        let active = state.pick_mode == DevToolsPickMode::Pixel;
        let mut desc =
            ButtonDesc::new(r, strings.frame_pick_pixel).with_variant(ButtonVariant::Secondary);
        desc.radius = 4.0;
        let ctrl = ControlState {
            phase: if state.hovered_key == Some(key) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            focused: false,
            focus_visible: false,
            disabled: false,
            selected: active,
        };
        if active {
            emit_native_button_with_tokens(
                out,
                emitter,
                key,
                &desc,
                ctrl,
                soft_primary_button_tokens(),
                strings.frame_pick_pixel,
                10.5,
                600,
                z_chrome + 1,
                None,
            );
        } else {
            emit_native_button(
                out,
                emitter,
                key,
                &desc,
                ctrl,
                strings.frame_pick_pixel,
                10.5,
                500,
                z_chrome + 1,
                None,
            );
        }
        tooltips.push((key, r, strings.frame_pick_pixel));
        x += pick_w + 6.0;
    }

    // 5. Before/After 单步重放阶段切换（选中事件且未钉选 RT 时可见）。
    if state.frame.selected_event_id.is_some() && state.frame.selected_rt_snapshot.is_none() {
        let stage_label = if state.frame.replay_before_event {
            strings.frame_replay_before
        } else {
            strings.frame_replay_after
        };
        let stage_w = (emitter.measure_width(stage_label, 10.5, 600) + 16.0).max(58.0);
        if x + stage_w <= max_x {
            let r = Rect::new(x, y, stage_w, h);
            let key = devtools_frame_replay_stage_key();
            let active = state.frame.replay_before_event;
            let mut desc = ButtonDesc::new(r, stage_label).with_variant(ButtonVariant::Secondary);
            desc.radius = 4.0;
            let ctrl = ControlState {
                phase: if state.hovered_key == Some(key) {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                focused: false,
                focus_visible: false,
                disabled: false,
                selected: active,
            };
            if active {
                emit_native_button_with_tokens(
                    out,
                    emitter,
                    key,
                    &desc,
                    ctrl,
                    soft_primary_button_tokens(),
                    stage_label,
                    10.5,
                    600,
                    z_chrome + 1,
                    None,
                );
            } else {
                emit_native_button(
                    out,
                    emitter,
                    key,
                    &desc,
                    ctrl,
                    stage_label,
                    10.5,
                    500,
                    z_chrome + 1,
                    None,
                );
            }
        }
    }
    let _ = z_text;

    history_btn_rect
}

fn emit_frame_warning_bar(
    rect: Rect,
    capture: &RenderFrameCapture,
    strings: &DevToolsStrings,
    z_chrome: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    out.primitives.push(outlined(
        rect,
        0.0,
        Token::SURFACE_SUNKEN,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome,
    ));

    let mut x = rect.origin.x + 8.0;
    let y = rect.origin.y + 3.0;
    let h = (rect.size.y - 6.0).max(16.0);
    let max_x = rect.max().x - 8.0;

    let mut badges: Vec<(&str, BadgeVariant)> = Vec::new();
    if capture.viewport_resized_since_capture {
        badges.push((strings.frame_warn_resized, BadgeVariant::Warning));
    }
    if !capture.stale_resources.is_empty() {
        badges.push((strings.frame_warn_stale, BadgeVariant::Error));
    }
    if capture.timestamps_truncated {
        badges.push((strings.frame_warn_timestamps, BadgeVariant::Warning));
    }
    if capture.rt_budget_truncated {
        badges.push((strings.frame_warn_rt_budget, BadgeVariant::Warning));
    }

    for (label, variant) in badges {
        let w = (emitter.measure_width(label, 9.5, 600) + 14.0).max(60.0);
        if x + w > max_x {
            break;
        }
        let r = Rect::new(x, y, w, h);
        let mut desc = BadgeDesc::new(r, label);
        desc.variant = variant;
        emit_native_badge(out, emitter, &desc, label, 9.5, 600, z_chrome + 1);
        x += w + 6.0;
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_narrow_stepper(
    rect: Rect,
    capture: Option<&RenderFrameCapture>,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltips: &mut Vec<(u64, Rect, &'static str)>,
) {
    out.primitives.push(outlined(
        rect,
        0.0,
        Token::SURFACE_RAISED,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome,
    ));
    let btn_w = 24.0;
    let btn_h = (rect.size.y - 4.0).max(18.0);
    let y = rect.origin.y + 2.0;

    let prev_rect = Rect::new(rect.origin.x + 6.0, y, btn_w, btn_h);
    let next_rect = Rect::new(rect.max().x - 6.0 - btn_w, y, btn_w, btn_h);

    for (key, r, icon, tip) in [
        (
            devtools_frame_step_prev_key(),
            prev_rect,
            FluentIcon::ChevronLeft,
            strings.frame_step_prev,
        ),
        (
            devtools_frame_step_next_key(),
            next_rect,
            FluentIcon::ChevronRight,
            strings.frame_step_next,
        ),
    ] {
        let bg = if state.hovered_key == Some(key) {
            Token::HOVER
        } else {
            Token::SURFACE
        };
        out.primitives
            .push(outlined(r, 4.0, bg, Token::DIVIDER, 1.0, 0.0, z_chrome + 1));
        push_fluent_icon(out, icon, r, 12.0, Token::TEXT_PRIMARY, z_text);
        out.sub_hits.push(
            HitRegion::new(key, DEBUG_LAYER, u32::from(z_chrome + 2), r)
                .with_cursor(CursorKind::Pointer),
        );
        tooltips.push((key, r, tip));
    }

    let label_rect = Rect::new(
        prev_rect.max().x + 6.0,
        rect.origin.y,
        (next_rect.origin.x - prev_rect.max().x - 12.0).max(0.0),
        rect.size.y,
    );
    let label = capture
        .and_then(|c| {
            state
                .frame
                .selected_event_id
                .and_then(|id| c.events.iter().find(|e| e.event_id == id))
                .or_else(|| c.events.first())
        })
        .map_or_else(
            || strings.frame_empty_hint.to_owned(),
            |ev| format!("#{} {}", ev.event_id, ev.name),
        );
    emitter.push_plain(
        out,
        &label,
        label_rect,
        10.5,
        600,
        AlignX::Center,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_text,
    );
}

#[expect(clippy::too_many_arguments)]
fn emit_frame_events_pane(
    rect: Rect,
    capture: Option<&RenderFrameCapture>,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_content: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let search_h = FRAME_SEARCH_HEIGHT.min(rect.size.y);
    let search_rect = Rect::new(rect.origin.x, rect.origin.y, rect.size.x, search_h);
    let list_rect = Rect::new(
        rect.origin.x,
        rect.origin.y + search_h,
        rect.size.x,
        (rect.size.y - search_h).max(0.0),
    );

    out.primitives.push(outlined(
        search_rect,
        0.0,
        Token::SURFACE,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome,
    ));
    let input_rect = Rect::new(
        search_rect.origin.x + 4.0,
        search_rect.origin.y + 3.0,
        (search_rect.size.x - 8.0).max(0.0),
        (search_rect.size.y - 6.0).max(16.0),
    );
    let edit_state = TextEditState::with_text(state.frame.search_query.clone());
    let input_desc =
        TextInputDesc::new(input_rect).with_placeholder(strings.frame_events_search_placeholder);
    let display_text = if state.frame.search_query.is_empty() {
        strings.frame_events_search_placeholder
    } else {
        state.frame.search_query.as_str()
    };
    let text_rect = Rect::new(
        input_rect.origin.x + 6.0,
        input_rect.origin.y,
        (input_rect.size.x - 12.0).max(0.0),
        input_rect.size.y,
    );
    emitter.focus_payload.push_node(
        FocusNode::new(DEVTOOLS_FRAME_SEARCH_FOCUS_ID).with_text_input(TextInputMode::active(true)),
    );
    emitter.focus_payload.push_visual(
        DEVTOOLS_FRAME_SEARCH_FOCUS_ID,
        FocusVisualSpec::new(input_rect, 4.0),
        None,
    );
    emit_native_text_input(
        out,
        emitter,
        devtools_frame_search_box_key(),
        &input_desc,
        ControlState {
            phase: if state.hovered_key == Some(devtools_frame_search_box_key()) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            focused: state.frame.search_focused,
            focus_visible: state.frame.search_focused,
            disabled: false,
            selected: false,
        },
        &edit_state,
        &TextInputVisual::default(),
        display_text,
        text_rect,
        10.5,
        400,
        z_chrome + 1,
        None,
    );
    if !state.frame.search_query.is_empty() && input_rect.size.x >= 48.0 {
        let clear_rect = Rect::new(
            input_rect.max().x - 18.0,
            input_rect.origin.y + 1.0,
            16.0,
            (input_rect.size.y - 2.0).max(12.0),
        );
        out.sub_hits.push(
            HitRegion::new(
                devtools_frame_search_clear_key(),
                DEBUG_LAYER,
                u32::from(z_chrome + 2),
                clear_rect,
            )
            .with_cursor(CursorKind::Pointer),
        );
    }

    if list_rect.size.x <= 4.0 || list_rect.size.y <= 4.0 {
        return 0.0;
    }

    emitter
        .focus_payload
        .begin_scope(FocusScope::new(DEVTOOLS_FRAME_EVENTS_LANDMARK_SCOPE_ID).with_landmark(true));
    emitter
        .focus_payload
        .push_node(FocusNode::new(DEVTOOLS_FRAME_EVENTS_FOCUS_ID));
    emitter.focus_payload.push_visual(
        DEVTOOLS_FRAME_EVENTS_FOCUS_ID,
        FocusVisualSpec::new(list_rect, 2.0),
        None,
    );

    // 独立裁剪节点 + ADR-0062 显式瞬态滚动注册。
    let list_clip_idx = out.clips.len() as u32;
    let list_clip = ClipRect::new(list_rect);
    out.clips.push(GpuClipNode::from_aabb([
        list_rect.origin.x,
        list_rect.origin.y,
        list_rect.max().x,
        list_rect.max().y,
    ]));

    let Some(cap) = capture else {
        emitter.push_plain(
            out,
            strings.frame_empty_hint,
            list_rect,
            10.5,
            500,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        out.scroll_areas.push(ScrollableArea::vertical(
            devtools_frame_events_scroll_key(),
            list_rect,
            list_rect.size.y,
            ScrollPersistence::Ephemeral,
        ));
        emitter.focus_payload.end_scope();
        return 0.0;
    };

    if cap.events.is_empty() {
        let hint = if cap.gpu_timing_availability != GpuMetricAvailability::Available {
            strings.frame_events_timing_unavailable_hint
        } else {
            strings.frame_events_empty_hint
        };
        emitter.push_selectable(
            out,
            hint,
            Rect::new(
                list_rect.origin.x + 8.0,
                list_rect.origin.y,
                (list_rect.size.x - 16.0).max(0.0),
                list_rect.size.y,
            ),
            10.5,
            500,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
            DevToolsSpanSection::FrameInspector,
            None,
            None,
            true,
            Some(list_clip),
        );
        out.scroll_areas.push(ScrollableArea::vertical(
            devtools_frame_events_scroll_key(),
            list_rect,
            list_rect.size.y,
            ScrollPersistence::Ephemeral,
        ));
        emitter.focus_payload.end_scope();
        return 0.0;
    }

    let visible = resolve_visible_frame_events(cap, state);
    if visible.is_empty() {
        emitter.push_plain(
            out,
            strings.frame_events_no_match_hint,
            Rect::new(
                list_rect.origin.x + 8.0,
                list_rect.origin.y,
                (list_rect.size.x - 16.0).max(0.0),
                list_rect.size.y,
            ),
            10.5,
            500,
            AlignX::Center,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_text,
        );
        out.scroll_areas.push(ScrollableArea::vertical(
            devtools_frame_events_scroll_key(),
            list_rect,
            list_rect.size.y,
            ScrollPersistence::Ephemeral,
        ));
        emitter.focus_payload.end_scope();
        return 0.0;
    }

    let desc = frame_tree_desc(list_rect, z_content);
    let (forest, _) = build_frame_events_tree_forest(cap, &state.frame.search_query);
    let mut view_state = state.frame.events_tree.clone();
    view_state.set_viewport_height(list_rect.size.y);
    view_state.set_viewport_width(list_rect.size.x);
    let query_active = !state.frame.search_query.trim().is_empty();
    let mut expanded_ids = rustc_hash::FxHashSet::default();
    for ev in &cap.events {
        if query_active || !state.frame.collapsed_event_ids.contains(&ev.event_id) {
            expanded_ids.insert(u64::from(ev.event_id));
        }
    }
    view_state.sync_expanded(&expanded_ids);
    view_state.rebuild(&forest.roots, |pid| forest.children_of(pid));

    let mut id_to_idx = rustc_hash::FxHashMap::default();
    let font_size = desc.font_size();
    for &(ev_idx, _) in &visible {
        let ev = &cap.events[ev_idx];
        id_to_idx.insert(u64::from(ev.event_id), ev_idx);
        let label = format!("#{} {}", ev.event_id, ev.name);
        let ms_label = ev.gpu_ms.map_or_else(
            || strings.frame_timing_unavailable.to_owned(),
            |ms| format!("{ms:.2}ms"),
        );
        let label_w = emitter.measure_width(&label, font_size, 500);
        let ms_w = emitter.measure_width(&ms_label, font_size, 500);
        view_state.set_row_width(u64::from(ev.event_id), label_w + ms_w + 28.0);
    }
    let content_h = (view_state.row_count() as f32 * FRAME_EVENT_ROW_HEIGHT).max(0.0);
    let content_w = view_state.content_width_for_desc(&desc);
    view_state.set_content_width(content_w);

    let max_scroll_y = (content_h - list_rect.size.y).max(0.0);
    let raw_scroll_y = state.frame.events_scroll.offset().y;
    let scroll_y = if raw_scroll_y.is_finite() {
        raw_scroll_y.clamp(0.0, max_scroll_y)
    } else {
        0.0
    };
    view_state.set_scroll_offset(scroll_y);

    out.scroll_areas.push(ScrollableArea::both(
        devtools_frame_events_scroll_key(),
        list_rect,
        Vec2::new(
            content_w.max(list_rect.size.x),
            content_h.max(list_rect.size.y),
        ),
        ScrollPersistence::Ephemeral,
    ));

    let visible_rows = view_state.visible_rows(&desc);
    let prim_start = out.primitives.len();
    let tokens = TreeViewTokens {
        background: Token::SURFACE,
        ..TreeViewTokens::standard()
    };
    let tree_fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_tree_view(
            devtools_frame_events_scroll_key(),
            &desc,
            &view_state,
            &visible_rows,
            tokens,
            z_content,
            state.hovered_key,
            |row| {
                let &ev_idx = id_to_idx.get(&row.row.id)?;
                let ev = &cap.events[ev_idx];
                let row_key = devtools_frame_event_row_key(ev.event_id);
                let toggle_key = devtools_frame_event_toggle_key(ev.event_id);
                let selected = state.frame.selected_event_id == Some(ev.event_id);
                let hovered = state.hovered_key == Some(row_key);
                let label = format!("#{} {}", ev.event_id, ev.name);
                let ms_label = ev.gpu_ms.map_or_else(
                    || strings.frame_timing_unavailable.to_owned(),
                    |ms| format!("{ms:.2}ms"),
                );
                let options = TreeRowOptions::default()
                    .with_label(label.clone())
                    .with_secondary_text(Some(ms_label), None);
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
            },
        )
    };
    emitter.focus_payload.extend(tree_fp);

    for p in &mut out.primitives[prim_start..] {
        if p.clip_idx == unbound_gpu::CLIP_NONE {
            p.clip_idx = list_clip_idx;
        }
    }

    emitter.focus_payload.end_scope();
    content_h
}

fn emit_inspector_tab_bar(
    rect: Rect,
    tier: FrameLayoutTier,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_chrome: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    out.primitives.push(outlined(
        rect,
        0.0,
        Token::SURFACE_RAISED,
        Token::DIVIDER,
        1.0,
        0.0,
        z_chrome,
    ));

    let y = rect.origin.y + 3.0;
    let h = (rect.size.y - 6.0).max(18.0);
    let mut x = rect.origin.x + 6.0;
    let max_x = rect.max().x - 6.0;

    if tier == FrameLayoutTier::Narrow {
        for tab in FrameNarrowDrawerTab::ALL {
            let label = match tab {
                FrameNarrowDrawerTab::Events => strings.frame_tab_events,
                FrameNarrowDrawerTab::Pipeline => strings.frame_tab_pipeline,
                FrameNarrowDrawerTab::Resources => strings.frame_tab_resources,
                FrameNarrowDrawerTab::Pixel => strings.frame_tab_pixel,
            };
            let w = (emitter.measure_width(label, 10.5, 600) + 14.0).max(48.0);
            if x + w > max_x {
                break;
            }
            let r = Rect::new(x, y, w, h);
            let key = devtools_frame_narrow_tab_key(tab);
            let active = state.frame.narrow_drawer_tab == tab;
            emit_tab_button(
                out,
                emitter,
                key,
                r,
                label,
                active,
                state.hovered_key == Some(key),
                z_chrome + 1,
            );
            x += w + 4.0;
        }
    } else {
        for tab in FrameInspectorTab::ALL {
            let label = match tab {
                FrameInspectorTab::Pipeline => strings.frame_tab_pipeline,
                FrameInspectorTab::Resources => strings.frame_tab_resources,
                FrameInspectorTab::Pixel => strings.frame_tab_pixel,
            };
            let w = (emitter.measure_width(label, 10.5, 600) + 16.0).max(56.0);
            if x + w > max_x {
                break;
            }
            let r = Rect::new(x, y, w, h);
            let key = devtools_frame_inspector_tab_key(tab);
            let active = state.frame.active_tab == tab;
            emit_tab_button(
                out,
                emitter,
                key,
                r,
                label,
                active,
                state.hovered_key == Some(key),
                z_chrome + 1,
            );
            x += w + 4.0;
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_tab_button(
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    key: u64,
    rect: Rect,
    label: &str,
    active: bool,
    hovered: bool,
    z_base: u16,
) {
    let mut desc = ButtonDesc::new(rect, label).with_variant(ButtonVariant::Subtle);
    desc.radius = 4.0;
    let ctrl = ControlState {
        phase: if hovered {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        },
        focused: false,
        focus_visible: false,
        disabled: false,
        selected: active,
    };
    if active {
        emit_native_button_with_tokens(
            out,
            emitter,
            key,
            &desc,
            ctrl,
            soft_primary_button_tokens(),
            label,
            10.5,
            600,
            z_base,
            None,
        );
    } else {
        emit_native_button(
            out, emitter, key, &desc, ctrl, label, 10.5, 500, z_base, None,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_inspector_body(
    rect: Rect,
    snapshot: &DevToolsSnapshot,
    capture: Option<&RenderFrameCapture>,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    let body_clip_idx = out.clips.len() as u32;
    let body_clip = ClipRect::new(rect);
    out.clips.push(GpuClipNode::from_aabb([
        rect.origin.x,
        rect.origin.y,
        rect.max().x,
        rect.max().y,
    ]));

    let active_tab = if FrameLayoutTier::from_width(state.panel_rect(snapshot.viewport).size.x)
        == FrameLayoutTier::Narrow
    {
        match state.frame.narrow_drawer_tab {
            FrameNarrowDrawerTab::Events | FrameNarrowDrawerTab::Pipeline => {
                FrameInspectorTab::Pipeline
            }
            FrameNarrowDrawerTab::Resources => FrameInspectorTab::Resources,
            FrameNarrowDrawerTab::Pixel => FrameInspectorTab::Pixel,
        }
    } else {
        state.frame.active_tab
    };

    let scroll_y = state.frame.inspector_scroll.offset().y.max(0.0);
    let pad = 8.0;
    let x = rect.origin.x + pad;
    let w = (rect.size.x - pad * 2.0).max(0.0);
    let mut y = rect.origin.y + pad - scroll_y;
    let start_y = y;
    let prim_start = out.primitives.len();

    match active_tab {
        FrameInspectorTab::Pipeline => {
            if let Some(ev) = capture.and_then(|cap| {
                state
                    .frame
                    .selected_event_id
                    .and_then(|id| cap.events.iter().find(|e| e.event_id == id))
                    .or_else(|| cap.events.first())
            }) {
                let id_val = format!("#{}", ev.event_id);
                emit_kv_row(
                    Rect::new(x, y, w, 20.0),
                    strings.frame_pipe_event,
                    &ev.name,
                    DevToolsSpanSection::FrameInspector,
                    body_clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 20.0;
                emit_kv_row(
                    Rect::new(x, y, w, 20.0),
                    strings.frame_pipe_event_id,
                    &id_val,
                    DevToolsSpanSection::FrameInspector,
                    body_clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 20.0;
                let gpu_str = ev.gpu_ms.map_or_else(
                    || strings.frame_timing_unavailable.to_owned(),
                    |ms| format!("{ms:.3} ms"),
                );
                emit_kv_row(
                    Rect::new(x, y, w, 20.0),
                    strings.frame_pipe_gpu_time,
                    &gpu_str,
                    DevToolsSpanSection::FrameInspector,
                    body_clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 20.0;
                let prim_str = format!(
                    "{}..{} ({})",
                    ev.primitive_start,
                    ev.primitive_start + ev.primitive_count,
                    ev.primitive_count
                );
                emit_kv_row(
                    Rect::new(x, y, w, 20.0),
                    strings.frame_pipe_primitives,
                    &prim_str,
                    DevToolsSpanSection::FrameInspector,
                    body_clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 20.0;
                let clip_count = capture
                    .and_then(|c| c.frozen_scene.as_ref())
                    .map_or(0, |s| s.clips.len());
                let kind_str = describe_pass_kind(&ev.kind);
                emit_kv_row(
                    Rect::new(x, y, w, 20.0),
                    strings.frame_pipe_kind,
                    &kind_str,
                    DevToolsSpanSection::FrameInspector,
                    body_clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 20.0;
                let (shader_name, blend_summary, depth_summary, scissor_summary) =
                    describe_pipeline_state(&ev.kind, clip_count);
                emit_kv_row(
                    Rect::new(x, y, w, 20.0),
                    strings.frame_pipe_shader,
                    &shader_name,
                    DevToolsSpanSection::FrameInspector,
                    body_clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 20.0;
                emit_kv_row(
                    Rect::new(x, y, w, 20.0),
                    strings.frame_pipe_blend,
                    &blend_summary,
                    DevToolsSpanSection::FrameInspector,
                    body_clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 20.0;
                emit_kv_row(
                    Rect::new(x, y, w, 20.0),
                    strings.frame_pipe_depth,
                    &depth_summary,
                    DevToolsSpanSection::FrameInspector,
                    body_clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 20.0;
                emit_kv_row(
                    Rect::new(x, y, w, 20.0),
                    strings.frame_pipe_scissor_clip,
                    &scissor_summary,
                    DevToolsSpanSection::FrameInspector,
                    body_clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 20.0;
                if let Some(ind) = ev.indirect.as_ref() {
                    let ind_str = format!(
                        "{}: {} / {}",
                        strings.frame_pipe_draws_vis, ind.draw_count, ind.visible_primitives
                    );
                    emit_kv_row(
                        Rect::new(x, y, w, 20.0),
                        strings.frame_pipe_indirect,
                        &ind_str,
                        DevToolsSpanSection::FrameInspector,
                        body_clip,
                        z_text,
                        out,
                        emitter,
                    );
                    y += 22.0;
                    if !ind.commands.is_empty() {
                        let arrow = if state.frame.pipeline_indirect_expanded {
                            "[-]"
                        } else {
                            "[+]"
                        };
                        let toggle_label = format!(
                            "{arrow} {} ({})",
                            strings.frame_pipe_indirect_details,
                            ind.commands.len()
                        );
                        let toggle_rect = Rect::new(x, y, w.min(220.0), 22.0);
                        let mut desc = ButtonDesc::new(toggle_rect, &toggle_label)
                            .with_variant(ButtonVariant::Secondary);
                        desc.radius = 4.0;
                        emit_native_button(
                            out,
                            emitter,
                            devtools_frame_pipeline_indirect_key(),
                            &desc,
                            ControlState::default(),
                            &toggle_label,
                            10.0,
                            500,
                            z_chrome + 1,
                            Some(body_clip),
                        );
                        y += 24.0;
                        if state.frame.pipeline_indirect_expanded {
                            for (cmd_idx, cmd) in ind.commands.iter().enumerate() {
                                let cmd_line = format!(
                                    "[{cmd_idx}] vtx={} inst={} first_v={} first_i={}",
                                    cmd.vertex_count,
                                    cmd.instance_count,
                                    cmd.first_vertex,
                                    cmd.first_instance
                                );
                                emitter.push_selectable(
                                    out,
                                    &cmd_line,
                                    Rect::new(x + 8.0, y, (w - 8.0).max(0.0), 18.0),
                                    10.0,
                                    400,
                                    AlignX::Left,
                                    AlignY::Middle,
                                    Token::TEXT_SECONDARY,
                                    z_text,
                                    DevToolsSpanSection::FrameInspector,
                                    None,
                                    None,
                                    true,
                                    Some(body_clip),
                                );
                                y += 18.0;
                            }
                        }
                    }
                }
            }
        }
        FrameInspectorTab::Resources => {
            if state.frame.selected_rt_snapshot.is_some() {
                let unpin_rect = Rect::new(x, y, w.min(180.0), 22.0);
                let mut desc = ButtonDesc::new(unpin_rect, strings.frame_unpin_rt)
                    .with_variant(ButtonVariant::Secondary);
                desc.radius = 4.0;
                emit_native_button(
                    out,
                    emitter,
                    devtools_frame_unpin_rt_key(),
                    &desc,
                    ControlState::default(),
                    strings.frame_unpin_rt,
                    10.0,
                    500,
                    z_chrome + 1,
                    Some(body_clip),
                );
                y += 26.0;
            } else {
                emitter.push_plain(
                    out,
                    strings.frame_res_following_event,
                    Rect::new(x, y, w, 20.0),
                    10.0,
                    500,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_SECONDARY,
                    z_text,
                );
                y += 22.0;
            }

            if let Some(cap) = capture {
                emitter.push_plain(
                    out,
                    strings.frame_res_rt_snapshots,
                    Rect::new(x, y, w, 18.0),
                    10.5,
                    600,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_PRIMARY,
                    z_text,
                );
                y += 20.0;
                for (idx, rt) in cap.rt_snapshots.iter().enumerate() {
                    let selected = state.frame.selected_rt_snapshot == Some(idx);
                    let anchor_lbl = describe_rt_anchor_localized(&rt.anchor, strings);
                    let size_lbl = format_bytes(rt.allocation_bytes);
                    let fmt_str = format_vk_format(rt.format);
                    let label = format!(
                        "{anchor_lbl} · {}×{} · {fmt_str} ({size_lbl})",
                        rt.width, rt.height
                    );
                    let card_rect = Rect::new(x, y, w, 24.0);
                    let key = devtools_frame_rt_snapshot_key(idx);
                    let mut desc = ButtonDesc::new(card_rect, &label).with_variant(if selected {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Secondary
                    });
                    desc.radius = 4.0;
                    emit_native_button(
                        out,
                        emitter,
                        key,
                        &desc,
                        ControlState {
                            selected,
                            ..ControlState::default()
                        },
                        &label,
                        10.0,
                        if selected { 600 } else { 500 },
                        z_chrome + 1,
                        Some(body_clip),
                    );
                    y += 25.0;
                    let meta_line = format!("{fmt_str} · {size_lbl}");
                    emitter.push_selectable(
                        out,
                        &meta_line,
                        Rect::new(x + 4.0, y, (w - 4.0).max(0.0), 16.0),
                        9.5,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                        Token::TEXT_SECONDARY,
                        z_text,
                        DevToolsSpanSection::FrameInspector,
                        None,
                        None,
                        true,
                        Some(body_clip),
                    );
                    y += 18.0;
                }

                if let Some(scene) = cap.frozen_scene.as_ref()
                    && !scene.external_resources.is_empty()
                {
                    y += 4.0;
                    emitter.push_plain(
                        out,
                        strings.frame_res_external,
                        Rect::new(x, y, w, 18.0),
                        10.5,
                        600,
                        AlignX::Left,
                        AlignY::Middle,
                        Token::TEXT_PRIMARY,
                        z_text,
                    );
                    y += 20.0;
                    for (idx, ext) in scene.external_resources.iter().enumerate() {
                        let stale_warn = cap
                            .stale_resources
                            .iter()
                            .find(|w_item| w_item.resource_label == ext.label);
                        let ext_line = format!(
                            "{} · {} #{} · {} {} (cgen {})",
                            ext.label,
                            strings.frame_res_slot,
                            ext.slot,
                            strings.frame_res_gen,
                            ext.generation,
                            ext.content_generation
                        );
                        emitter.push_selectable(
                            out,
                            &ext_line,
                            Rect::new(x, y, w, 18.0),
                            10.0,
                            500,
                            AlignX::Left,
                            AlignY::Middle,
                            Token::TEXT_PRIMARY,
                            z_text,
                            DevToolsSpanSection::FrameInspector,
                            None,
                            None,
                            true,
                            Some(body_clip),
                        );
                        y += 20.0;
                        if let Some(stale) = stale_warn {
                            let badge_text = format!(
                                "{}: gen {} -> {:?}",
                                strings.frame_res_stale_badge,
                                stale.captured_generation,
                                stale.current_generation
                            );
                            let badge_rect = Rect::new(x, y, w.min(200.0), 18.0);
                            let mut badge = BadgeDesc::new(badge_rect, &badge_text);
                            badge.variant = BadgeVariant::Warning;
                            emit_native_badge(
                                out,
                                emitter,
                                &badge,
                                &badge_text,
                                9.5,
                                600,
                                z_chrome + 1,
                            );
                            y += 20.0;
                        }
                        let btn_rect = Rect::new(x, y, w.min(170.0), 22.0);
                        let mut desc = ButtonDesc::new(btn_rect, strings.frame_jump_vram)
                            .with_variant(ButtonVariant::Secondary);
                        desc.radius = 4.0;
                        emit_native_button(
                            out,
                            emitter,
                            devtools_frame_jump_vram_key(idx),
                            &desc,
                            ControlState::default(),
                            strings.frame_jump_vram,
                            10.0,
                            500,
                            z_chrome + 1,
                            Some(body_clip),
                        );
                        y += 26.0;
                    }
                } else if !cap.stale_resources.is_empty() {
                    y += 4.0;
                    for stale in &cap.stale_resources {
                        let badge_rect = Rect::new(x, y, 54.0, 18.0);
                        let mut badge = BadgeDesc::new(badge_rect, strings.frame_res_stale_badge);
                        badge.variant = BadgeVariant::Warning;
                        emit_native_badge(
                            out,
                            emitter,
                            &badge,
                            strings.frame_res_stale_badge,
                            9.5,
                            600,
                            z_chrome + 1,
                        );
                        let warn_text = format!(
                            "{} (gen {} -> {:?})",
                            stale.resource_label,
                            stale.captured_generation,
                            stale.current_generation
                        );
                        emitter.push_selectable(
                            out,
                            &warn_text,
                            Rect::new(x + 60.0, y, (w - 60.0).max(0.0), 18.0),
                            10.0,
                            500,
                            AlignX::Left,
                            AlignY::Middle,
                            Token::TEXT_PRIMARY,
                            z_text,
                            DevToolsSpanSection::FrameInspector,
                            None,
                            None,
                            true,
                            Some(body_clip),
                        );
                        y += 20.0;
                    }
                }
            }
        }
        FrameInspectorTab::Pixel => {
            if let Some([px, py]) = state.frame.selected_pixel {
                let coord = format!("({px}, {py})");
                emit_kv_row(
                    Rect::new(x, y, w, 20.0),
                    strings.frame_pixel_coord,
                    &coord,
                    DevToolsSpanSection::FrameInspector,
                    body_clip,
                    z_text,
                    out,
                    emitter,
                );
                y += 22.0;
            }
            if snapshot.active_pixel_history.is_empty() {
                emitter.push_plain(
                    out,
                    strings.frame_pixel_empty_hint,
                    Rect::new(x, y, w, 28.0),
                    10.5,
                    500,
                    AlignX::Left,
                    AlignY::Middle,
                    Token::TEXT_SECONDARY,
                    z_text,
                );
                y += 28.0;
            } else {
                for (idx, entry) in snapshot.active_pixel_history.iter().enumerate() {
                    let (summary, reject_badge, node_opt) = match &entry.kind {
                        PixelHistoryKind::UiPrimitive {
                            primitive_index,
                            node_id,
                            prim_type,
                            blend_mode,
                            passed,
                            reject_reason,
                        } => {
                            let prim_name = describe_prim_type(*prim_type);
                            let blend_name = describe_blend_mode(*blend_mode);
                            let status = if *passed {
                                strings.frame_pixel_passed
                            } else {
                                strings.frame_pixel_rejected
                            };
                            let node_label = node_id
                                .and_then(|nid| resolve_human_readable_node_label(snapshot, nid));
                            let line = format!(
                                "#{} {} #{} · {prim_name} · {blend_name} [{status}]",
                                entry.event_id, strings.frame_pixel_prim, primitive_index
                            );
                            let r_badge = reject_reason.map(|rr| match rr {
                                PixelRejectReason::EarlyZ => strings.frame_reject_early_z,
                                PixelRejectReason::Clipped => strings.frame_reject_clipped,
                                PixelRejectReason::Culled => strings.frame_reject_culled,
                                PixelRejectReason::ZeroAlpha => strings.frame_reject_zero_alpha,
                                PixelRejectReason::Scissor => strings.frame_reject_scissor,
                            });
                            (line, r_badge, node_label)
                        }
                        PixelHistoryKind::BackdropComposite { split_z, .. } => (
                            format!(
                                "#{} {} z={split_z}",
                                entry.event_id, strings.frame_pixel_backdrop
                            ),
                            None,
                            None,
                        ),
                        PixelHistoryKind::CustomViewportOpaque { debug_label, .. } => (
                            format!(
                                "#{} {} {debug_label}",
                                entry.event_id, strings.frame_pixel_viewport
                            ),
                            None,
                            None,
                        ),
                    };

                    emitter.push_selectable(
                        out,
                        &summary,
                        Rect::new(x, y, w, 20.0),
                        10.5,
                        500,
                        AlignX::Left,
                        AlignY::Middle,
                        Token::TEXT_PRIMARY,
                        z_text,
                        DevToolsSpanSection::FrameInspector,
                        None,
                        None,
                        true,
                        Some(body_clip),
                    );
                    y += 20.0;

                    if let Some(r_text) = reject_badge {
                        let badge_rect = Rect::new(x, y, w.min(180.0), 18.0);
                        let mut badge = BadgeDesc::new(badge_rect, r_text);
                        badge.variant = BadgeVariant::Warning;
                        emit_native_badge(out, emitter, &badge, r_text, 9.5, 600, z_chrome + 1);
                        y += 20.0;
                    }

                    // Dual color swatches: before_rgba -> after_rgba + numeric values
                    let sw_y = y + 2.0;
                    push_rgba_rect(
                        &mut out.primitives,
                        Rect::new(x, sw_y, 12.0, 12.0),
                        rgba_f32_to_u8(entry.before_rgba),
                        2.0,
                        z_chrome + 1,
                    );
                    push_rgba_rect(
                        &mut out.primitives,
                        Rect::new(x + 16.0, sw_y, 12.0, 12.0),
                        rgba_f32_to_u8(entry.after_rgba),
                        2.0,
                        z_chrome + 1,
                    );
                    let rgba_str = format!(
                        "({:.2},{:.2},{:.2},{:.2}) -> ({:.2},{:.2},{:.2},{:.2})",
                        entry.before_rgba[0],
                        entry.before_rgba[1],
                        entry.before_rgba[2],
                        entry.before_rgba[3],
                        entry.after_rgba[0],
                        entry.after_rgba[1],
                        entry.after_rgba[2],
                        entry.after_rgba[3],
                    );
                    emitter.push_selectable(
                        out,
                        &rgba_str,
                        Rect::new(x + 34.0, y, (w - 34.0).max(0.0), 18.0),
                        9.5,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                        Token::TEXT_SECONDARY,
                        z_text,
                        DevToolsSpanSection::FrameInspector,
                        None,
                        None,
                        true,
                        Some(body_clip),
                    );
                    y += 20.0;

                    if let Some(node_lbl) = node_opt {
                        emitter.push_selectable(
                            out,
                            &node_lbl,
                            Rect::new(x, y, w, 18.0),
                            10.0,
                            500,
                            AlignX::Left,
                            AlignY::Middle,
                            Token::TEXT_PRIMARY,
                            z_text,
                            DevToolsSpanSection::FrameInspector,
                            None,
                            None,
                            true,
                            Some(body_clip),
                        );
                        y += 18.0;
                        let btn_rect = Rect::new(x, y, w.min(220.0), 22.0);
                        let key = devtools_frame_jump_element_key(idx);
                        let label = format!("{}: {node_lbl}", strings.frame_jump_elements);
                        let mut desc = ButtonDesc::new(btn_rect, &label)
                            .with_variant(ButtonVariant::Secondary);
                        desc.radius = 4.0;
                        emit_native_button(
                            out,
                            emitter,
                            key,
                            &desc,
                            ControlState::default(),
                            &label,
                            10.0,
                            500,
                            z_chrome + 1,
                            Some(body_clip),
                        );
                        y += 26.0;
                    }
                    y += 4.0;
                }
            }
        }
    }
    for p in &mut out.primitives[prim_start..] {
        if p.clip_idx == unbound_gpu::CLIP_NONE {
            p.clip_idx = body_clip_idx;
        }
    }

    let content_h = (y - start_y + pad * 2.0).max(0.0);
    out.scroll_areas.push(ScrollableArea::vertical(
        devtools_frame_inspector_scroll_key(),
        rect,
        content_h,
        ScrollPersistence::Ephemeral,
    ));
    content_h
}

fn resolve_replay_event_id(
    cap: &RenderFrameCapture,
    selected_event_id: u32,
    before_event: bool,
) -> u32 {
    if !before_event {
        return selected_event_id;
    }
    if let Some(pos) = cap
        .events
        .iter()
        .position(|e| e.event_id == selected_event_id)
    {
        if pos > 0 {
            cap.events[pos - 1].event_id
        } else {
            0
        }
    } else {
        selected_event_id.saturating_sub(1)
    }
}

fn find_final_color_rt_index(cap: &RenderFrameCapture) -> Option<usize> {
    cap.rt_snapshots
        .iter()
        .position(|rt| rt.anchor == RtAnchorKind::FinalColor && !rt.is_depth)
        .or_else(|| (!cap.rt_snapshots.is_empty()).then_some(0))
}

#[must_use]
pub fn resolve_frame_texture_source(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
) -> (
    Option<TextureInspectorSource>,
    Option<TextureInspectorSource>,
) {
    let Some(cap) = snapshot.active_frame_capture.as_ref() else {
        return (None, None);
    };
    let capture_id = snapshot.active_capture_id.unwrap_or(cap.frame_index);
    let slot_a = if let Some(rt_idx) = state.frame.selected_rt_snapshot
        && let Some(rt) = cap.rt_snapshots.get(rt_idx)
    {
        Some(TextureInspectorSource::CapturedRt {
            capture_id,
            snapshot_index: rt_idx,
            bindless_slot: snapshot.frame_preview_slots[0],
            extent: (rt.width, rt.height),
            is_depth: rt.is_depth,
            is_hdr: false,
        })
    } else if cap.mode == CaptureMode::Inspect
        && let Some(ev_id) = state.frame.selected_event_id
    {
        let replay_ev_id = resolve_replay_event_id(cap, ev_id, state.frame.replay_before_event);
        Some(TextureInspectorSource::ReplayedTarget {
            capture_id,
            event_id: replay_ev_id,
            bindless_slot: snapshot.frame_preview_slots[0],
            extent: cap.viewport_extent,
            is_depth: false,
            is_hdr: false,
        })
    } else if let Some(rt) = cap.rt_snapshots.first() {
        Some(TextureInspectorSource::CapturedRt {
            capture_id,
            snapshot_index: 0,
            bindless_slot: snapshot.frame_preview_slots[0],
            extent: (rt.width, rt.height),
            is_depth: rt.is_depth,
            is_hdr: false,
        })
    } else if cap.mode == CaptureMode::Inspect {
        Some(TextureInspectorSource::ReplayedTarget {
            capture_id,
            event_id: 0,
            bindless_slot: snapshot.frame_preview_slots[0],
            extent: cap.viewport_extent,
            is_depth: false,
            is_hdr: false,
        })
    } else {
        None
    };

    let slot_b = if state.frame.texture.compare_enabled {
        match state.frame.compare_target_b {
            FrameCompareTarget::Auto => {
                if matches!(slot_a, Some(TextureInspectorSource::ReplayedTarget { .. })) {
                    if let Some(fc_idx) = find_final_color_rt_index(cap)
                        && let Some(rt) = cap.rt_snapshots.get(fc_idx)
                    {
                        Some(TextureInspectorSource::CapturedRt {
                            capture_id,
                            snapshot_index: fc_idx,
                            bindless_slot: snapshot.frame_preview_slots[1],
                            extent: (rt.width, rt.height),
                            is_depth: rt.is_depth,
                            is_hdr: false,
                        })
                    } else {
                        slot_a.clone()
                    }
                } else if let Some(rt) = cap.rt_snapshots.get(1) {
                    Some(TextureInspectorSource::CapturedRt {
                        capture_id,
                        snapshot_index: 1,
                        bindless_slot: snapshot.frame_preview_slots[1],
                        extent: (rt.width, rt.height),
                        is_depth: rt.is_depth,
                        is_hdr: false,
                    })
                } else {
                    slot_a.clone()
                }
            }
            FrameCompareTarget::FinalColor => find_final_color_rt_index(cap)
                .and_then(|fc_idx| {
                    cap.rt_snapshots
                        .get(fc_idx)
                        .map(|rt| TextureInspectorSource::CapturedRt {
                            capture_id,
                            snapshot_index: fc_idx,
                            bindless_slot: snapshot.frame_preview_slots[1],
                            extent: (rt.width, rt.height),
                            is_depth: rt.is_depth,
                            is_hdr: false,
                        })
                })
                .or_else(|| slot_a.clone()),
            FrameCompareTarget::PreviousEvent => {
                if cap.mode == CaptureMode::Inspect
                    && let Some(ev_id) = state.frame.selected_event_id
                {
                    let prev_id = resolve_replay_event_id(cap, ev_id, true);
                    Some(TextureInspectorSource::ReplayedTarget {
                        capture_id,
                        event_id: prev_id,
                        bindless_slot: snapshot.frame_preview_slots[1],
                        extent: cap.viewport_extent,
                        is_depth: false,
                        is_hdr: false,
                    })
                } else {
                    slot_a.clone()
                }
            }
            FrameCompareTarget::RtSnapshot(idx) => cap
                .rt_snapshots
                .get(idx)
                .map(|rt| TextureInspectorSource::CapturedRt {
                    capture_id,
                    snapshot_index: idx,
                    bindless_slot: snapshot.frame_preview_slots[1],
                    extent: (rt.width, rt.height),
                    is_depth: rt.is_depth,
                    is_hdr: false,
                })
                .or_else(|| slot_a.clone()),
            FrameCompareTarget::HistoryCapture(hist_cap_id) => snapshot
                .frame_history
                .iter()
                .find(|h| h.capture_id == hist_cap_id)
                .map(|h| TextureInspectorSource::CapturedRt {
                    capture_id: hist_cap_id,
                    snapshot_index: 0,
                    bindless_slot: snapshot.frame_preview_slots[1],
                    extent: h.viewport_extent,
                    is_depth: false,
                    is_hdr: false,
                })
                .or_else(|| slot_a.clone()),
        }
    } else {
        None
    };

    (slot_a, slot_b)
}

/// 构造卷帘对比 B 槽可选目标列表（供菜单发射与点击索引复用）。
#[must_use]
pub fn build_compare_slot_b_options(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    strings: &DevToolsStrings,
) -> Vec<(FrameCompareTarget, String)> {
    let mut options = vec![
        (
            FrameCompareTarget::Auto,
            strings.tex_compare_auto.to_owned(),
        ),
        (
            FrameCompareTarget::FinalColor,
            strings.tex_compare_final_color.to_owned(),
        ),
    ];
    if state.frame.selected_event_id.is_some() {
        options.push((
            FrameCompareTarget::PreviousEvent,
            strings.tex_compare_prev_event.to_owned(),
        ));
    }
    if let Some(cap) = snapshot.active_frame_capture.as_ref() {
        for (idx, rt) in cap.rt_snapshots.iter().enumerate() {
            options.push((
                FrameCompareTarget::RtSnapshot(idx),
                format!(
                    "RT #{idx}: {} ({}×{})",
                    describe_rt_anchor_localized(&rt.anchor, strings),
                    rt.width,
                    rt.height
                ),
            ));
        }
    }
    let cur_cap_id = snapshot.active_capture_id.or_else(|| {
        snapshot
            .active_frame_capture
            .as_ref()
            .map(|c| c.frame_index)
    });
    for hist in &snapshot.frame_history {
        if Some(hist.capture_id) != cur_cap_id && hist.mode == CaptureMode::Inspect {
            options.push((
                FrameCompareTarget::HistoryCapture(hist.capture_id),
                format!(
                    "Frame #{} ({}×{})",
                    hist.frame_index, hist.viewport_extent.0, hist.viewport_extent.1
                ),
            ));
        }
    }
    options
}

fn describe_compare_target_b(
    target: FrameCompareTarget,
    snapshot: &DevToolsSnapshot,
    strings: &DevToolsStrings,
) -> String {
    match target {
        FrameCompareTarget::Auto => strings.tex_compare_auto.to_owned(),
        FrameCompareTarget::FinalColor => strings.tex_compare_final_color.to_owned(),
        FrameCompareTarget::PreviousEvent => strings.tex_compare_prev_event.to_owned(),
        FrameCompareTarget::RtSnapshot(idx) => snapshot
            .active_frame_capture
            .as_ref()
            .and_then(|c| c.rt_snapshots.get(idx))
            .map_or_else(
                || format!("RT #{idx}"),
                |rt| describe_rt_anchor_localized(&rt.anchor, strings),
            ),
        FrameCompareTarget::HistoryCapture(cap_id) => snapshot
            .frame_history
            .iter()
            .find(|h| h.capture_id == cap_id)
            .map_or_else(
                || format!("Capture #{cap_id}"),
                |h| format!("Frame #{}", h.frame_index),
            ),
    }
}

fn resolve_human_readable_node_label(snapshot: &DevToolsSnapshot, node_key: u64) -> Option<String> {
    let node = snapshot.nodes.iter().find(|n| n.key == node_key)?;
    if let Some(dn) = node.display_name.as_deref()
        && !dn.is_empty()
    {
        return Some(dn.to_owned());
    }
    if !node.label.is_empty() {
        return Some(format!("{} ({})", node.tag, node.label));
    }
    if !node.tag.is_empty() {
        return Some(node.tag.clone());
    }
    None
}

fn rgba_f32_to_u8(rgba: [f32; 4]) -> [u8; 4] {
    [
        (rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn describe_prim_type(raw: u8) -> &'static str {
    match PrimType::from_u8(raw) {
        PrimType::RoundedRect => "RoundedRect",
        PrimType::Image => "Image",
        PrimType::Glyph => "Glyph",
        PrimType::GlyphColor => "GlyphColor",
        PrimType::Curve => "Curve",
        PrimType::Stroke => "Stroke",
        PrimType::Shadow => "Shadow",
        PrimType::Line => "Line",
        PrimType::ProceduralGrid => "ProceduralGrid",
        PrimType::Triangle => "Triangle",
        PrimType::Arc => "Arc",
        PrimType::ConcaveCorner => "ConcaveCorner",
    }
}

fn describe_blend_mode(raw: u8) -> &'static str {
    match BlendMode::from_u8(raw) {
        BlendMode::Normal => "SourceOver",
        BlendMode::Additive => "Additive",
        BlendMode::Multiply => "Multiply",
        BlendMode::Replace => "Replace",
    }
}

fn describe_pipeline_state(
    kind: &PassEventKind,
    clip_count: usize,
) -> (String, String, String, String) {
    match kind {
        PassEventKind::UiPass { min_z, max_z, .. } => (
            "uber_normal (vert/frag)".to_owned(),
            "Premultiplied / Per-Prim".to_owned(),
            "Reverse-Z GreaterEqual (RW)".to_owned(),
            format!("Viewport + {clip_count} Clips (z={min_z}..{max_z})"),
        ),
        PassEventKind::CanvasPass { .. } => (
            "uber_normal (canvas)".to_owned(),
            "Premultiplied / Multiply".to_owned(),
            "Reverse-Z GreaterEqual (RW)".to_owned(),
            format!("Viewport + {clip_count} Clips"),
        ),
        PassEventKind::Cull { .. } => (
            "cull.comp".to_owned(),
            "Compute (N/A)".to_owned(),
            "Compute (N/A)".to_owned(),
            "Frustum / Viewport Bounds".to_owned(),
        ),
        PassEventKind::Sort { .. } => (
            "radix_sort.comp".to_owned(),
            "Compute (N/A)".to_owned(),
            "Compute (N/A)".to_owned(),
            "N/A".to_owned(),
        ),
        PassEventKind::Indirect { .. } => (
            "indirect.comp".to_owned(),
            "Compute (N/A)".to_owned(),
            "Compute (N/A)".to_owned(),
            "N/A".to_owned(),
        ),
        PassEventKind::BackdropBlur { split_z } => (
            "dual_kawase_blur".to_owned(),
            "Opaque".to_owned(),
            format!("Disabled (split_z={split_z})"),
            "Full Target".to_owned(),
        ),
        PassEventKind::BackdropComposite { split_z } => (
            "backdrop_composite".to_owned(),
            "Premultiplied SourceOver".to_owned(),
            format!("Disabled (split_z={split_z})"),
            "Full Target".to_owned(),
        ),
        PassEventKind::CustomViewport { .. }
        | PassEventKind::CustomViewportPreRender { .. }
        | PassEventKind::CustomViewportRecordPass { .. } => {
            let lbl = match kind {
                PassEventKind::CustomViewport { debug_label, .. } => debug_label.as_str(),
                _ => "CustomViewportPass",
            };
            (
                format!("External ({lbl})"),
                "External 3D Pass".to_owned(),
                "External 3D Depth".to_owned(),
                "Viewport Scissor".to_owned(),
            )
        }
        PassEventKind::Upload => (
            "Staging Copy / Atlas Upload".to_owned(),
            "Transfer".to_owned(),
            "N/A".to_owned(),
            "N/A".to_owned(),
        ),
        PassEventKind::Scatter => (
            "scatter.comp".to_owned(),
            "Compute (N/A)".to_owned(),
            "N/A".to_owned(),
            "N/A".to_owned(),
        ),
        PassEventKind::PresentBlit => (
            "Present Blit".to_owned(),
            "Opaque Copy".to_owned(),
            "Disabled".to_owned(),
            "Swapchain Extent".to_owned(),
        ),
        PassEventKind::FrameRoot => (
            "Frame Graph Root".to_owned(),
            "N/A".to_owned(),
            "Reverse-Z".to_owned(),
            format!("Viewport + {clip_count} Clips"),
        ),
    }
}

fn format_vk_format(format: vk::Format) -> String {
    match format {
        vk::Format::R8G8B8A8_SRGB => "R8G8B8A8_SRGB".to_owned(),
        vk::Format::R8G8B8A8_UNORM => "R8G8B8A8_UNORM".to_owned(),
        vk::Format::B8G8R8A8_SRGB => "B8G8R8A8_SRGB".to_owned(),
        vk::Format::B8G8R8A8_UNORM => "B8G8R8A8_UNORM".to_owned(),
        vk::Format::D32_SFLOAT => "D32_SFLOAT".to_owned(),
        vk::Format::R16G16B16A16_SFLOAT => "R16G16B16A16_SFLOAT".to_owned(),
        _ => format!("{format:?}"),
    }
}

fn describe_pass_kind(kind: &PassEventKind) -> String {
    match kind {
        PassEventKind::FrameRoot => "FrameRoot".to_owned(),
        PassEventKind::Upload => "Upload".to_owned(),
        PassEventKind::Scatter => "Scatter".to_owned(),
        PassEventKind::CustomViewport { debug_label, .. } => {
            format!("CustomViewport({debug_label})")
        }
        PassEventKind::CustomViewportPreRender { .. } => "CustomViewportPreRender".to_owned(),
        PassEventKind::CustomViewportRecordPass { .. } => "CustomViewportRecordPass".to_owned(),
        PassEventKind::Cull { pass_index } => format!("Cull(pass={pass_index})"),
        PassEventKind::Sort { pass_index } => format!("Sort(pass={pass_index})"),
        PassEventKind::Indirect { pass_index } => format!("Indirect(pass={pass_index})"),
        PassEventKind::CanvasPass { pass_index } => format!("CanvasPass(pass={pass_index})"),
        PassEventKind::UiPass {
            pass_index,
            min_z,
            max_z,
        } => format!("UiPass(pass={pass_index}, z={min_z}..{max_z})"),
        PassEventKind::BackdropBlur { split_z } => format!("BackdropBlur(z={split_z})"),
        PassEventKind::BackdropComposite { split_z } => format!("BackdropComposite(z={split_z})"),
        PassEventKind::PresentBlit => "PresentBlit".to_owned(),
    }
}

fn describe_rt_anchor_localized(anchor: &RtAnchorKind, strings: &DevToolsStrings) -> String {
    match anchor {
        RtAnchorKind::CustomViewportColor { debug_label, .. } => {
            format!("{} ({debug_label})", strings.frame_pixel_viewport)
        }
        RtAnchorKind::CustomViewportDepth { debug_label, .. } => {
            format!("{} Depth ({debug_label})", strings.frame_pixel_viewport)
        }
        RtAnchorKind::BackdropPreComposite { split_z } => {
            format!(
                "{} PreComposite (z={split_z})",
                strings.frame_pixel_backdrop
            )
        }
        RtAnchorKind::FinalColor => strings.tex_compare_final_color.to_owned(),
        RtAnchorKind::FinalDepth => "Final Depth (D32)".to_owned(),
    }
}
