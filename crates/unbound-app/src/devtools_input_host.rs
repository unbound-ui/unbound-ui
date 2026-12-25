//! 检查视图窗口无关输入仲裁、无头焦点合流、轻量浮层键盘会话与热切换原子事务模块（ADR-0087/0108/0109）。
//!
//! 将停靠态（`Docked`）与独立原生窗（`Undocked`）共享的：
//! 1. 无头 [`FocusPayload`] 回放与 `SubElement::FocusRing` Focus Adorner Pass；
//! 2. Step 2.5 轻量 [`DevToolsOverlaySession`] 状态机（复用 `OverlayKeyboardSessionKind`、
//!    `EscapePolicy`、首帧惯性抑制与 `Return-Focus` 单槽，独立于宿主 `self.overlays`/`UiWorld`）；
//! 3. 窗口无关 Step 2–5 [`InputArbiter`] 键盘分发驱动器与确定性 6 级 `Esc` 退栈阶梯；
//! 4. 4 个搜索/过滤框标准无头 `TextEditState` 编辑、选区、撤销重做与双态 IME `Preedit`/`Commit`/`Cancel`；
//! 5. 停靠↔独立窗热切换原子清栈/焦点移交与切面板 `Return-Focus Stack` 剪枝；
//!
//! 统一收敛于本独立模块，最小化对 `devtools_host.rs` 与 `keyboard_dispatch/mod.rs` 的修改切面。

use unbound_devtools::{
    DEVTOOLS_CONSOLE_LIST_FOCUS_ID, DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID,
    DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID, DEVTOOLS_ELEMENTS_EVENTS_LIST_FOCUS_ID,
    DEVTOOLS_ELEMENTS_TREE_FOCUS_ID, DEVTOOLS_FOCUS_SCOPE_ID, DEVTOOLS_FRAME_CANVAS_FOCUS_ID,
    DEVTOOLS_FRAME_EVENTS_FOCUS_ID, DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID,
    DEVTOOLS_FRAME_SEARCH_FOCUS_ID, DEVTOOLS_PANEL_FOCUS_ID, DEVTOOLS_PANEL_Z_MAX,
    DEVTOOLS_PERF_LIST_FOCUS_ID, DEVTOOLS_SEARCH_FOCUS_ID, DEVTOOLS_STYLE_FILTER_FOCUS_ID,
    DEVTOOLS_VRAM_LIST_FOCUS_ID, DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID,
    DEVTOOLS_VRAM_PROPS_FOCUS_ID, DEVTOOLS_VRAM_SEARCH_FOCUS_ID, DevToolsAction,
    DevToolsContextAction, DevToolsContextTarget, DevToolsDockSide, DevToolsHitTarget,
    DevToolsPanel, DevToolsPickMode, DevToolsStrings, DevToolsVramCategory, EXPLODED_HUD_Z_MAX,
    ExplodedHudControl, FocusPayload, PerformanceSubView, VRAM_ROW_HEIGHT, VramChannelFilter,
    VramExportFormat, VramSelection, VramSortBy, VramViewMode, VramVisibleRowKind,
    compute_panel_layout, decode_devtools_key, devtools_capture_pass_row_key,
    devtools_capture_primitive_row_key, devtools_console_row_key, devtools_dock_option_key,
    devtools_event_row_key, devtools_panel_add_button_key, devtools_panel_add_menu_item_key,
    devtools_target_window_item_key, devtools_tree_row_key, devtools_vram_category_option_key,
    devtools_vram_channel_key, devtools_vram_row_key, devtools_vram_sort_column_key,
    exploded_filter_menu_controls, exploded_overflow_menu_controls,
    format_vram_resource_display_name, is_devtools_focus_id, is_devtools_text_input_focus_id,
    is_exploded_hud_focus_id, resolve_vram_visible_rows, vram_category_label, vram_props_area_rect,
};
use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance};
use unbound_input::{EscapePolicy, F6Result, FocusCause, FocusId, FocusManager, FocusTree};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{TextInputDesc, TextInputEvent, reduce_text_input};

use crate::devtools_host::DevToolsSplitterKey;
use crate::input_arbiter::InputArbiter;
use crate::overlay_manager::OverlayKeyboardSessionKind;
use crate::{AppKey, AppRuntime, Application, DirtyFlags, ImeUpdate, Modifiers};

/// DevTools 当前承载窗口模式（用于参数化统一驱动停靠态与独立原生窗）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum DevToolsSurfaceMode {
    /// 停靠在宿主窗口内（共享宿主 `FocusTree` / `FocusManager`，图元合流至 `DEBUG_LAYER`）。
    Docked,
    /// 独立原生窗口（使用 `AppRuntime.devtools_undocked_focus*` 无头真源，输出 `DevToolsUndockedFrame`）。
    Undocked,
}

/// DevTools Step 2.5 浮层键盘会话管理的弹出菜单与浮层类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DevToolsOverlayMenuKind {
    /// Elements 右键上下文菜单。
    ElementsContextMenu,
    /// Performance 右键上下文菜单。
    PerformanceContextMenu,
    /// Console 右键上下文菜单。
    ConsoleContextMenu,
    /// DevTools 外壳 `?` 快捷键速查浮层。
    ShortcutsOverlay,
    /// 工具栏停靠方向下拉菜单。
    DockMenu,
    /// 工具栏多窗口目标选择下拉菜单。
    TargetWindowMenu,
    /// 顶栏末位 `+` 按钮弹出的面板显隐勾选菜单。
    PanelAddMenu,
    /// VRAM 分类筛选下拉菜单。
    VramCategoryDropdown,
    /// VRAM 排序字段下拉菜单。
    VramSortDropdown,
    /// VRAM 通道选择下拉菜单。
    VramChannelDropdown,
    /// VRAM 上下文菜单（资源行 / 纹理预览画布 / 属性卡）。
    VramContextMenu,
    /// Frame 事件树级联右键菜单。
    FrameContextMenu,
    /// 3D 爆炸视图 HUD 过滤弹出菜单。
    ExplodedFilterMenu,
    /// 3D 爆炸视图 HUD 溢出弹出菜单。
    ExplodedOverflowMenu,
}

impl DevToolsOverlayMenuKind {
    /// 推导复用的 [`OverlayKeyboardSessionKind`]。
    #[must_use]
    pub const fn session_kind(self) -> OverlayKeyboardSessionKind {
        match self {
            Self::ElementsContextMenu
            | Self::PerformanceContextMenu
            | Self::ConsoleContextMenu
            | Self::VramContextMenu
            | Self::FrameContextMenu
            | Self::ShortcutsOverlay
            | Self::PanelAddMenu
            | Self::ExplodedFilterMenu
            | Self::ExplodedOverflowMenu => OverlayKeyboardSessionKind::Menu,
            Self::DockMenu
            | Self::TargetWindowMenu
            | Self::VramCategoryDropdown
            | Self::VramSortDropdown
            | Self::VramChannelDropdown => OverlayKeyboardSessionKind::Select,
        }
    }

    /// 归属的 DevTools 顶层面板（`None` 表示全局外壳浮层/菜单）。
    #[must_use]
    pub const fn owner_panel(self) -> Option<DevToolsPanel> {
        match self {
            Self::ElementsContextMenu => Some(DevToolsPanel::Elements),
            Self::PerformanceContextMenu => Some(DevToolsPanel::Performance),
            Self::ConsoleContextMenu => Some(DevToolsPanel::Console),
            Self::VramCategoryDropdown
            | Self::VramSortDropdown
            | Self::VramChannelDropdown
            | Self::VramContextMenu => Some(DevToolsPanel::Vram),
            Self::FrameContextMenu => Some(DevToolsPanel::Frame),
            Self::DockMenu
            | Self::TargetWindowMenu
            | Self::PanelAddMenu
            | Self::ShortcutsOverlay
            | Self::ExplodedFilterMenu
            | Self::ExplodedOverflowMenu => None,
        }
    }

    /// 是否归属 3D 爆炸视图悬浮 HUD 弹出菜单（独立于 DevTools 停靠/独立窗状态，始终挂接主窗口）。
    #[must_use]
    pub const fn is_exploded_hud_menu(self) -> bool {
        matches!(self, Self::ExplodedFilterMenu | Self::ExplodedOverflowMenu)
    }
}

/// 轻量 DevTools Step 2.5 浮层键盘会话状态机（独立于宿主 `self.overlays` / `UiWorld`）。
///
/// 复用 `OverlayKeyboardSessionKind`、`EscapePolicy`、首帧惯性抑制（`opened_frame_id`）与
/// `Return-Focus` 单槽契约，供停靠态与独立窗共享执行菜单导航、确认与退栈归还焦点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevToolsOverlaySession {
    /// 当前活跃的弹出菜单类型。
    pub menu_kind: DevToolsOverlayMenuKind,
    /// 复用的浮层键盘会话类型（`Menu` / `Select`）。
    pub session_kind: OverlayKeyboardSessionKind,
    /// 复用的 `Escape` 处理策略（默认 `EscapePolicy::Dismiss`；`StrongModal` 时阻断穿透）。
    pub escape_policy: EscapePolicy,
    /// 浮层打开时的运行时帧号（首帧惯性抑制：`current_frame_id <= opened_frame_id` 吞没 `Enter`/`Space`）。
    pub opened_frame_id: u64,
    /// 浮层关闭后的焦点归还单槽（`Return-Focus`）。
    pub return_focus: Option<FocusId>,
    /// 所属顶层面板（切面板时自动检测并剪枝）。
    pub owner_panel: Option<DevToolsPanel>,
    /// 当前键盘高亮项逻辑下标（0-based）。
    pub highlighted_index: Option<usize>,
}

/// 关闭全部 DevTools 临时右键菜单与下拉浮层（热切换、切面板与关闭事务共享）。
fn close_all_devtools_menus(dt: &mut unbound_devtools::DevToolsState) {
    dt.close_context_menu();
    dt.shortcuts_overlay_open = false;
    dt.dock_menu_open = false;
    dt.target_menu_open = false;
    dt.panel_add_menu_open = false;
    dt.vram.category_dropdown_open = false;
    dt.vram.sort_dropdown_open = false;
    dt.vram.channel_dropdown_open = false;
    dt.frame.history_dropdown_open = false;
    dt.frame.texture.channel_dropdown_open = false;
}

/// 探测 `DevToolsState` 当前顶层打开的弹出菜单或浮层类型（按优先级唯一确定）。
fn detect_open_devtools_menu(
    dt: &unbound_devtools::DevToolsState,
) -> Option<DevToolsOverlayMenuKind> {
    if dt.shortcuts_overlay_open {
        Some(DevToolsOverlayMenuKind::ShortcutsOverlay)
    } else if dt.context_menu.open && !dt.context_menu.items.is_empty() {
        match dt.context_menu.target {
            Some(DevToolsContextTarget::PerformanceWorkspace) => {
                Some(DevToolsOverlayMenuKind::PerformanceContextMenu)
            }
            Some(DevToolsContextTarget::ConsoleLog { .. }) => {
                Some(DevToolsOverlayMenuKind::ConsoleContextMenu)
            }
            Some(
                DevToolsContextTarget::VramRow { .. }
                | DevToolsContextTarget::VramPreviewCanvas
                | DevToolsContextTarget::VramPropertiesCard,
            ) => Some(DevToolsOverlayMenuKind::VramContextMenu),
            Some(DevToolsContextTarget::FrameEvent { .. }) => {
                Some(DevToolsOverlayMenuKind::FrameContextMenu)
            }
            _ => Some(DevToolsOverlayMenuKind::ElementsContextMenu),
        }
    } else if dt.dock_menu_open {
        Some(DevToolsOverlayMenuKind::DockMenu)
    } else if dt.target_menu_open && !dt.target_windows.is_empty() {
        Some(DevToolsOverlayMenuKind::TargetWindowMenu)
    } else if dt.panel_add_menu_open {
        Some(DevToolsOverlayMenuKind::PanelAddMenu)
    } else if dt.vram.category_dropdown_open {
        Some(DevToolsOverlayMenuKind::VramCategoryDropdown)
    } else if dt.vram.sort_dropdown_open {
        Some(DevToolsOverlayMenuKind::VramSortDropdown)
    } else if dt.vram.channel_dropdown_open {
        Some(DevToolsOverlayMenuKind::VramChannelDropdown)
    } else {
        None
    }
}

/// 判断给定 `FocusId` 在指定激活面板下是否依然有效（防跨面板悬空焦点）。
const fn is_vram_hit_target(target: DevToolsHitTarget) -> bool {
    matches!(
        target,
        DevToolsHitTarget::VramStackedBarSegment(_)
            | DevToolsHitTarget::VramDeltaInfoIcon
            | DevToolsHitTarget::VramViewModeButton(_)
            | DevToolsHitTarget::VramSearchBox
            | DevToolsHitTarget::VramSearchClearButton
            | DevToolsHitTarget::VramCategoryDropdownButton
            | DevToolsHitTarget::VramCategoryClearButton
            | DevToolsHitTarget::VramCategoryOption(_)
            | DevToolsHitTarget::VramSortDropdownButton
            | DevToolsHitTarget::VramSortColumnHeader(_)
            | DevToolsHitTarget::VramRefreshButton
            | DevToolsHitTarget::VramFreezeButton
            | DevToolsHitTarget::VramCopySummaryButton(_)
            | DevToolsHitTarget::VramRow(_)
            | DevToolsHitTarget::VramRowToggle(_)
            | DevToolsHitTarget::VramPreviewFitButton
            | DevToolsHitTarget::VramPreviewOneToOneButton
            | DevToolsHitTarget::VramChannelButton(_)
            | DevToolsHitTarget::VramChannelDropdownButton
            | DevToolsHitTarget::VramCheckerboardToggle
            | DevToolsHitTarget::VramOverlayBoundsToggle
            | DevToolsHitTarget::VramExportPngButton
            | DevToolsHitTarget::VramPreviewCanvas
            | DevToolsHitTarget::VramSubItemOverlay(_)
            | DevToolsHitTarget::VramPreviewResolveButton
            | DevToolsHitTarget::VramPropsCopySummaryButton
            | DevToolsHitTarget::VramPropertiesArea
    )
}

fn is_frame_hit_target(target: DevToolsHitTarget) -> bool {
    matches!(
        target,
        DevToolsHitTarget::FrameCaptureInspectButton
            | DevToolsHitTarget::FrameCaptureTimingButton
            | DevToolsHitTarget::FrameHistoryDropdownButton
            | DevToolsHitTarget::FrameHistoryOption(_)
            | DevToolsHitTarget::FramePickPixelButton
            | DevToolsHitTarget::FrameStepPrevButton
            | DevToolsHitTarget::FrameStepNextButton
            | DevToolsHitTarget::FrameSearchBox
            | DevToolsHitTarget::FrameSearchClearButton
            | DevToolsHitTarget::FrameLeftSplitter
            | DevToolsHitTarget::FrameRightSplitter
            | DevToolsHitTarget::FrameEventRow(_)
            | DevToolsHitTarget::FrameEventToggle(_)
            | DevToolsHitTarget::FrameInspectorTabButton(_)
            | DevToolsHitTarget::FrameNarrowTabButton(_)
            | DevToolsHitTarget::FrameRtSnapshotRow(_)
            | DevToolsHitTarget::FrameJumpElementButton(_)
            | DevToolsHitTarget::FrameJumpVramButton(_)
            | DevToolsHitTarget::FrameTexCanvas
            | DevToolsHitTarget::FrameTexFitButton
            | DevToolsHitTarget::FrameTexOneToOneButton
            | DevToolsHitTarget::FrameTexChannelButton(_)
            | DevToolsHitTarget::FrameTexChannelDropdownButton
            | DevToolsHitTarget::FrameTexCheckerboardToggle
            | DevToolsHitTarget::FrameTexExportPngButton
            | DevToolsHitTarget::FrameTexDepthRemapToggle
            | DevToolsHitTarget::FrameTexHdrToneMapButton
            | DevToolsHitTarget::FrameTexCompareToggle
            | DevToolsHitTarget::FrameTexCompareHandle
            | DevToolsHitTarget::FrameTexDiagnosticModeButton
            | DevToolsHitTarget::FrameTexDiagnosticSurfaceButton
            | DevToolsHitTarget::FrameTexCrosshairToggle
            | DevToolsHitTarget::FrameReplayStageToggle
            | DevToolsHitTarget::FramePipelineIndirectToggle
            | DevToolsHitTarget::FrameUnpinRtButton
            | DevToolsHitTarget::FrameTexMoreMenuButton
            | DevToolsHitTarget::FrameTexCompareSlotBButton
            | DevToolsHitTarget::FrameTexCompareSlotBOption(_)
            | DevToolsHitTarget::FrameTexDepthMinDec
            | DevToolsHitTarget::FrameTexDepthMinInc
            | DevToolsHitTarget::FrameTexDepthMaxDec
            | DevToolsHitTarget::FrameTexDepthMaxInc
            | DevToolsHitTarget::FrameTexDepthReset
            | DevToolsHitTarget::FrameTexHdrEvDec
            | DevToolsHitTarget::FrameTexHdrEvInc
            | DevToolsHitTarget::FrameTexHdrGammaDec
            | DevToolsHitTarget::FrameTexHdrGammaInc
    )
}

fn is_devtools_focus_valid_for_panel(focus_id: FocusId, panel: DevToolsPanel) -> bool {
    match focus_id {
        DEVTOOLS_SEARCH_FOCUS_ID
        | DEVTOOLS_STYLE_FILTER_FOCUS_ID
        | DEVTOOLS_ELEMENTS_TREE_FOCUS_ID
        | DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID
        | DEVTOOLS_ELEMENTS_EVENTS_LIST_FOCUS_ID => matches!(panel, DevToolsPanel::Elements),
        DEVTOOLS_PERF_LIST_FOCUS_ID => matches!(panel, DevToolsPanel::Performance),
        DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID | DEVTOOLS_CONSOLE_LIST_FOCUS_ID => {
            matches!(panel, DevToolsPanel::Console)
        }
        DEVTOOLS_VRAM_SEARCH_FOCUS_ID
        | DEVTOOLS_VRAM_LIST_FOCUS_ID
        | DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID
        | DEVTOOLS_VRAM_PROPS_FOCUS_ID => matches!(panel, DevToolsPanel::Vram),
        DEVTOOLS_FRAME_SEARCH_FOCUS_ID
        | DEVTOOLS_FRAME_EVENTS_FOCUS_ID
        | DEVTOOLS_FRAME_CANVAS_FOCUS_ID
        | DEVTOOLS_FRAME_INSPECTOR_FOCUS_ID => matches!(panel, DevToolsPanel::Frame),
        _ => match decode_devtools_key(focus_id.raw()) {
            Some(
                DevToolsHitTarget::Tab(_)
                | DevToolsHitTarget::ForceStateToggleButton
                | DevToolsHitTarget::ForcedPseudoStateCheckbox(_)
                | DevToolsHitTarget::EventFilterChip(_)
                | DevToolsHitTarget::EventsPauseButton
                | DevToolsHitTarget::EventsClearButton,
            ) => matches!(panel, DevToolsPanel::Elements),
            Some(
                DevToolsHitTarget::PerfSubViewTab(_)
                | DevToolsHitTarget::PerfRecordButton
                | DevToolsHitTarget::PerfCaptureFrameButton
                | DevToolsHitTarget::PerfRefreshTlsfButton
                | DevToolsHitTarget::PerfOpenVramInspectorButton,
            ) => matches!(panel, DevToolsPanel::Performance),
            Some(
                DevToolsHitTarget::ConsoleLevelChip(_)
                | DevToolsHitTarget::ConsoleSourceChip(_)
                | DevToolsHitTarget::ConsoleClearButton
                | DevToolsHitTarget::ConsoleFollowTailButton
                | DevToolsHitTarget::ConsoleWrapButton
                | DevToolsHitTarget::ConsoleTimestampsButton
                | DevToolsHitTarget::ConsoleCopyAllButton,
            ) => matches!(panel, DevToolsPanel::Console),
            Some(target) if is_vram_hit_target(target) => matches!(panel, DevToolsPanel::Vram),
            Some(target) if is_frame_hit_target(target) => matches!(panel, DevToolsPanel::Frame),
            _ => is_devtools_focus_id(focus_id),
        },
    }
}

/// 在可用项掩码中查找下一个/上一个/首个/末个可用项下标。
fn step_enabled_index(enabled: &[bool], current: Option<usize>, delta: isize) -> Option<usize> {
    let len = enabled.len();
    if len == 0 || !enabled.iter().any(|&ok| ok) {
        return None;
    }
    let start = match current {
        Some(idx) if idx < len => idx,
        _ => {
            return if delta >= 0 {
                enabled.iter().position(|&ok| ok)
            } else {
                enabled.iter().rposition(|&ok| ok)
            };
        }
    };
    let step = if delta >= 0 { 1isize } else { -1isize };
    for offset in 1..=len {
        let candidate =
            ((start as isize + step * offset as isize).rem_euclid(len as isize)) as usize;
        if enabled[candidate] {
            return Some(candidate);
        }
    }
    Some(start)
}

/// 在面板合流边界消费 `#[must_use]` [`FocusPayload`]：
/// 1. 按声明顺序回放 `focus_emits` 写入目标 [`FocusTree`]；
/// 2. 对目标 [`FocusManager`] 执行 `reconcile` 对账；
/// 3. 仅当当前聚焦节点归属 DevTools 且 `show_focus_ring == true`（`focus_visible` 激活）时，
///    调用无头 [`unbound_widgets::build_focus_adorner_primitives`] 发射双层 `SubElement::FocusRing`；
/// 4. 返回当前聚焦 DevTools 节点的逻辑矩形（供平台层同步 `set_ime_cursor_area`）。
fn replay_focus_payload_and_emit_adorner(
    focus_payload: FocusPayload,
    focus_tree: &mut FocusTree,
    focus_manager: &mut FocusManager,
    dst_primitives: &mut Vec<GpuPrimitiveInstance>,
    dst_clips: &mut Vec<GpuClipNode>,
    z_range: (u16, u16),
    owns_focus: impl Fn(FocusId) -> bool,
) -> Option<Rect> {
    let (z_inner, z_outer) = z_range;
    focus_payload.replay_into(focus_tree);
    let defer_for_later_overlay = !focus_manager.focused().is_some_and(&owns_focus)
        && !focus_manager
            .pending_focus()
            .is_some_and(|(id, _)| owns_focus(id))
        && (focus_manager.focused().is_some_and(|id| {
            is_exploded_hud_focus_id(id) || crate::performance::is_perf_monitor_focus_id(id)
        }) || focus_manager.pending_focus().is_some_and(|(id, _)| {
            is_exploded_hud_focus_id(id) || crate::performance::is_perf_monitor_focus_id(id)
        }));
    if !defer_for_later_overlay {
        let _ = focus_manager.reconcile(focus_tree);
    }

    let focused = focus_manager.focused()?;
    if !owns_focus(focused) {
        return None;
    }

    let visual_entry = focus_payload.find_visual(focused)?;
    let visual_state = focus_manager.focus_visual(focused);
    if visual_state.show_focus_ring {
        let clip_idx = if let Some(r) = visual_entry.clip_rect
            && r.size.x > 0.0
            && r.size.y > 0.0
        {
            let idx = u32::try_from(dst_clips.len()).unwrap_or(CLIP_NONE.saturating_sub(1));
            dst_clips.push(GpuClipNode::from_aabb([
                r.origin.x,
                r.origin.y,
                r.max().x,
                r.max().y,
            ]));
            idx
        } else {
            CLIP_NONE
        };
        let [inner, outer] = unbound_widgets::build_focus_adorner_primitives(
            visual_entry.spec,
            z_inner,
            z_outer,
            clip_idx,
            1.0,
        );
        dst_primitives.push(inner);
        dst_primitives.push(outer);
    }

    Some(visual_entry.spec.rect)
}

pub(crate) fn replay_devtools_focus_and_emit_adorner(
    focus_payload: FocusPayload,
    focus_tree: &mut FocusTree,
    focus_manager: &mut FocusManager,
    dst_primitives: &mut Vec<GpuPrimitiveInstance>,
    dst_clips: &mut Vec<GpuClipNode>,
) -> Option<Rect> {
    replay_focus_payload_and_emit_adorner(
        focus_payload,
        focus_tree,
        focus_manager,
        dst_primitives,
        dst_clips,
        (DEVTOOLS_PANEL_Z_MAX.saturating_sub(1), DEVTOOLS_PANEL_Z_MAX),
        is_devtools_focus_id,
    )
}

/// 在 `DEBUG_LAYER` 阶段为 `F9` 独立性能监测器回放 [`FocusPayload`] 并发射双层 `SubElement::FocusRing`。
pub(crate) fn replay_perf_monitor_focus_and_emit_adorner(
    focus_payload: FocusPayload,
    focus_tree: &mut FocusTree,
    focus_manager: &mut FocusManager,
    dst_primitives: &mut Vec<GpuPrimitiveInstance>,
    dst_clips: &mut Vec<GpuClipNode>,
) -> Option<Rect> {
    replay_focus_payload_and_emit_adorner(
        focus_payload,
        focus_tree,
        focus_manager,
        dst_primitives,
        dst_clips,
        (DEVTOOLS_PANEL_Z_MAX.saturating_sub(1), DEVTOOLS_PANEL_Z_MAX),
        crate::performance::is_perf_monitor_focus_id,
    )
}

/// 在 `DEBUG_LAYER` 阶段为 3D 爆炸视图双胶囊 HUD 回放 [`FocusPayload`] 并发射双层 `SubElement::FocusRing`。
pub(crate) fn replay_exploded_hud_focus_and_emit_adorner(
    focus_payload: FocusPayload,
    focus_tree: &mut FocusTree,
    focus_manager: &mut FocusManager,
    dst_primitives: &mut Vec<GpuPrimitiveInstance>,
    dst_clips: &mut Vec<GpuClipNode>,
) -> Option<Rect> {
    replay_focus_payload_and_emit_adorner(
        focus_payload,
        focus_tree,
        focus_manager,
        dst_primitives,
        dst_clips,
        (EXPLODED_HUD_Z_MAX.saturating_sub(1), EXPLODED_HUD_Z_MAX),
        is_exploded_hud_focus_id,
    )
}

impl<A: Application> AppRuntime<A> {
    /// 只读访问当前活跃的 DevTools Step 2.5 浮层键盘会话（供测试与诊断断言）。
    #[must_use]
    pub const fn devtools_overlay_session(&self) -> Option<&DevToolsOverlaySession> {
        self.devtools_overlay_session.as_ref()
    }

    /// 覆写当前活跃 DevTools 浮层键盘会话的 [`EscapePolicy`]（用于验证 `StrongModal` 策略契约）。
    pub fn set_devtools_overlay_escape_policy(&mut self, policy: EscapePolicy) -> bool {
        self.sync_devtools_overlay_session();
        if let Some(session) = self.devtools_overlay_session.as_mut() {
            session.escape_policy = policy;
            true
        } else {
            false
        }
    }

    /// 判断当前选中的 VRAM 资源是否为单通道 R8 格式（决定 `G`/`B`/`A` 通道下拉项是否禁用）。
    fn is_selected_vram_resource_r8(&self) -> bool {
        let Some(snap) = self.inspector.last_snapshot() else {
            return false;
        };
        let Some(inv) = snap.vram_inventory.as_ref() else {
            return false;
        };
        let res_id = match self.inspector.devtools().vram.selection {
            Some(VramSelection::Resource(id))
            | Some(VramSelection::SubItem {
                resource_id: id, ..
            }) => Some(id),
            _ => None,
        };
        let Some(id) = res_id else {
            return false;
        };
        inv.resources
            .iter()
            .find(|r| r.id == id)
            .is_some_and(|r| unbound_gpu::vram_format_is_single_channel_r8(&r.format))
    }

    /// 获取指定菜单的各项可用性掩码与初始高亮下标。
    fn devtools_menu_item_meta(
        &self,
        menu_kind: DevToolsOverlayMenuKind,
    ) -> (Vec<bool>, Option<usize>) {
        let dt = self.inspector.devtools();
        match menu_kind {
            DevToolsOverlayMenuKind::ElementsContextMenu
            | DevToolsOverlayMenuKind::PerformanceContextMenu
            | DevToolsOverlayMenuKind::ConsoleContextMenu
            | DevToolsOverlayMenuKind::VramContextMenu
            | DevToolsOverlayMenuKind::FrameContextMenu => {
                let enabled: Vec<bool> = dt.context_menu.items.iter().map(|i| i.enabled).collect();
                let init = dt
                    .context_menu
                    .hovered_index
                    .filter(|&i| enabled.get(i).copied().unwrap_or(false))
                    .or_else(|| enabled.iter().position(|&ok| ok));
                (enabled, init)
            }
            DevToolsOverlayMenuKind::ShortcutsOverlay => (Vec::new(), None),
            DevToolsOverlayMenuKind::DockMenu => {
                let enabled = vec![true; DevToolsDockSide::ALL.len()];
                let init = DevToolsDockSide::ALL.iter().position(|&s| s == dt.dock);
                (enabled, init)
            }
            DevToolsOverlayMenuKind::TargetWindowMenu => {
                let enabled = vec![true; dt.target_windows.len()];
                let active_id = dt.active_target_window().map(|w| w.id);
                let init = active_id
                    .and_then(|id| dt.target_windows.iter().position(|w| w.id == id))
                    .or_else(|| (!enabled.is_empty()).then_some(0));
                (enabled, init)
            }
            DevToolsOverlayMenuKind::PanelAddMenu => {
                let open_panels = dt.normalized_open_panels();
                let sole_panel = (open_panels.len() <= 1).then_some(open_panels[0]);
                let enabled: Vec<bool> = DevToolsPanel::ALL
                    .iter()
                    .map(|&p| sole_panel != Some(p))
                    .collect();
                let init = DevToolsPanel::ALL
                    .iter()
                    .position(|&p| p == dt.active_panel)
                    .filter(|&i| enabled.get(i).copied().unwrap_or(false))
                    .or_else(|| enabled.iter().position(|&ok| ok));
                (enabled, init)
            }
            DevToolsOverlayMenuKind::VramCategoryDropdown => {
                let len = 1 + DevToolsVramCategory::ALL.len();
                let enabled = vec![true; len];
                let init = match dt.vram.category_filter {
                    None => Some(0),
                    Some(cat) => DevToolsVramCategory::ALL
                        .iter()
                        .position(|&c| c == cat)
                        .map(|idx| idx + 1),
                };
                (enabled, init)
            }
            DevToolsOverlayMenuKind::VramSortDropdown => {
                let enabled = vec![true; VramSortBy::ALL.len()];
                let init = VramSortBy::ALL.iter().position(|&by| by == dt.vram.sort_by);
                (enabled, init)
            }
            DevToolsOverlayMenuKind::VramChannelDropdown => {
                let is_r8 = self.is_selected_vram_resource_r8();
                let enabled: Vec<bool> = VramChannelFilter::ALL
                    .iter()
                    .copied()
                    .map(|ch| {
                        !(is_r8
                            && matches!(
                                ch,
                                VramChannelFilter::Green
                                    | VramChannelFilter::Blue
                                    | VramChannelFilter::Alpha
                            ))
                    })
                    .collect();
                let init = VramChannelFilter::ALL
                    .iter()
                    .position(|&ch| ch == dt.vram.channel)
                    .filter(|&i| enabled.get(i).copied().unwrap_or(false))
                    .or_else(|| enabled.iter().position(|&ok| ok));
                (enabled, init)
            }
            DevToolsOverlayMenuKind::ExplodedFilterMenu => {
                let controls = exploded_filter_menu_controls(&self.exploded_view.hud);
                let enabled = vec![true; controls.len()];
                let init = self
                    .exploded_view
                    .hud
                    .hovered_key
                    .and_then(|k| controls.iter().position(|c| c.key() == k))
                    .or_else(|| (!enabled.is_empty()).then_some(0));
                (enabled, init)
            }
            DevToolsOverlayMenuKind::ExplodedOverflowMenu => {
                let controls = exploded_overflow_menu_controls();
                let enabled = vec![true; controls.len()];
                let init = self
                    .exploded_view
                    .hud
                    .hovered_key
                    .and_then(|k| controls.iter().position(|c| c.key() == k))
                    .or_else(|| (!enabled.is_empty()).then_some(0));
                (enabled, init)
            }
        }
    }

    /// 将当前活跃 `DevToolsOverlaySession` 的高亮下标同步至 `DevToolsState` 渲染字段。
    fn sync_devtools_overlay_highlight(&mut self) {
        let Some(session) = self.devtools_overlay_session.as_ref() else {
            return;
        };
        let menu_kind = session.menu_kind;
        let highlighted = session.highlighted_index;
        let dt = self.inspector.devtools_mut();
        match menu_kind {
            DevToolsOverlayMenuKind::ElementsContextMenu
            | DevToolsOverlayMenuKind::PerformanceContextMenu
            | DevToolsOverlayMenuKind::ConsoleContextMenu
            | DevToolsOverlayMenuKind::VramContextMenu
            | DevToolsOverlayMenuKind::FrameContextMenu => {
                dt.context_menu.hovered_index = highlighted;
            }
            DevToolsOverlayMenuKind::ShortcutsOverlay => {}
            DevToolsOverlayMenuKind::DockMenu => {
                dt.hovered_key = highlighted
                    .and_then(|idx| DevToolsDockSide::ALL.get(idx).copied())
                    .map(devtools_dock_option_key);
            }
            DevToolsOverlayMenuKind::TargetWindowMenu => {
                dt.hovered_key = highlighted
                    .filter(|&idx| idx < dt.target_windows.len())
                    .map(devtools_target_window_item_key);
            }
            DevToolsOverlayMenuKind::PanelAddMenu => {
                dt.hovered_key = highlighted
                    .and_then(|idx| DevToolsPanel::ALL.get(idx).copied())
                    .map(devtools_panel_add_menu_item_key);
            }
            DevToolsOverlayMenuKind::VramCategoryDropdown => {
                dt.hovered_key = highlighted.and_then(|idx| {
                    if idx == 0 {
                        Some(devtools_vram_category_option_key(None))
                    } else {
                        DevToolsVramCategory::ALL
                            .get(idx - 1)
                            .copied()
                            .map(|cat| devtools_vram_category_option_key(Some(cat)))
                    }
                });
            }
            DevToolsOverlayMenuKind::VramSortDropdown => {
                dt.hovered_key = highlighted
                    .and_then(|idx| VramSortBy::ALL.get(idx).copied())
                    .map(devtools_vram_sort_column_key);
            }
            DevToolsOverlayMenuKind::VramChannelDropdown => {
                dt.hovered_key = highlighted
                    .and_then(|idx| VramChannelFilter::ALL.get(idx).copied())
                    .map(devtools_vram_channel_key);
            }
            DevToolsOverlayMenuKind::ExplodedFilterMenu => {
                let controls = exploded_filter_menu_controls(&self.exploded_view.hud);
                self.exploded_view.hud.hovered_key =
                    highlighted.and_then(|idx| controls.get(idx).map(|c| c.key()));
            }
            DevToolsOverlayMenuKind::ExplodedOverflowMenu => {
                let controls = exploded_overflow_menu_controls();
                self.exploded_view.hud.hovered_key =
                    highlighted.and_then(|idx| controls.get(idx).map(|c| c.key()));
            }
        }
    }

    /// 同步 `DevToolsState` 菜单开关状态至轻量 Step 2.5 [`DevToolsOverlaySession`] 单槽。
    ///
    /// 新菜单首次打开时登记 `opened_frame_id`（首帧惯性抑制）与 `return_focus` 单槽；
    /// 菜单已关闭时清空会话；同菜单持续打开时保留原有 `opened_frame_id`、`return_focus` 与高亮游标。
    /// 探测当前顶层打开的弹出菜单（包含 3D 爆炸视图 HUD 弹出菜单与 DevTools 面板菜单）。
    fn detect_open_overlay_menu(&self) -> Option<DevToolsOverlayMenuKind> {
        if self.exploded_view.is_active() {
            if self.exploded_view.hud.filter_menu_open {
                return Some(DevToolsOverlayMenuKind::ExplodedFilterMenu);
            }
            if self.exploded_view.hud.overflow_menu_open
                && self.devtools_content_viewport().size.x
                    < unbound_devtools::EXPLODED_HUD_NARROW_BREAKPOINT
            {
                return Some(DevToolsOverlayMenuKind::ExplodedOverflowMenu);
            }
        }
        detect_open_devtools_menu(self.inspector.devtools())
    }

    pub(crate) fn sync_devtools_overlay_session(&mut self) {
        if self.exploded_view.hud.overflow_menu_open
            && self.devtools_content_viewport().size.x
                >= unbound_devtools::EXPLODED_HUD_NARROW_BREAKPOINT
        {
            self.exploded_view.hud.overflow_menu_open = false;
        }
        let Some(menu_kind) = self.detect_open_overlay_menu() else {
            self.devtools_overlay_session = None;
            return;
        };

        let (enabled, init_idx) = self.devtools_menu_item_meta(menu_kind);
        let already_same = self
            .devtools_overlay_session
            .as_ref()
            .is_some_and(|s| s.menu_kind == menu_kind);

        if already_same {
            if let Some(session) = self.devtools_overlay_session.as_mut() {
                let valid = session
                    .highlighted_index
                    .is_some_and(|idx| enabled.get(idx).copied().unwrap_or(false));
                if !valid {
                    session.highlighted_index = init_idx;
                }
            }
        } else {
            let return_focus = if menu_kind.is_exploded_hud_menu() {
                let fallback_trigger = FocusId::new(
                    if menu_kind == DevToolsOverlayMenuKind::ExplodedFilterMenu {
                        ExplodedHudControl::ToggleFilterMenu.key()
                    } else {
                        ExplodedHudControl::ToggleOverflowMenu.key()
                    },
                );
                self.focus
                    .focused()
                    .filter(|&id| is_exploded_hud_focus_id(id))
                    .or(Some(fallback_trigger))
            } else {
                self.devtools_focus_target()
                    .or(Some(DEVTOOLS_PANEL_FOCUS_ID))
            };
            self.devtools_overlay_session = Some(DevToolsOverlaySession {
                menu_kind,
                session_kind: menu_kind.session_kind(),
                escape_policy: EscapePolicy::Dismiss,
                opened_frame_id: self.frame_count,
                return_focus,
                owner_panel: menu_kind.owner_panel(),
                highlighted_index: init_idx,
            });
        }
        self.sync_devtools_overlay_highlight();
    }

    /// 归还 `DevToolsOverlaySession` 的 `Return-Focus` 单槽（若已失效则安全退回对应触发按钮或面板容器）。
    fn restore_devtools_overlay_return_focus(
        &mut self,
        menu_kind: DevToolsOverlayMenuKind,
        return_focus: Option<FocusId>,
    ) {
        if menu_kind.is_exploded_hud_menu() {
            if !self.exploded_view.is_active() {
                return;
            }
            let fallback_trigger = FocusId::new(
                if menu_kind == DevToolsOverlayMenuKind::ExplodedFilterMenu {
                    ExplodedHudControl::ToggleFilterMenu.key()
                } else {
                    ExplodedHudControl::ToggleOverflowMenu.key()
                },
            );
            let target = return_focus
                .filter(|&fid| is_exploded_hud_focus_id(fid))
                .unwrap_or(fallback_trigger);
            if self
                .focus
                .request_focus_in_tree(self.collector.focus_tree(), target, FocusCause::Keyboard)
                .is_none()
            {
                self.focus.request_focus(target, FocusCause::Keyboard);
            }
            self.sync_focus_context();
            self.force_rebuild = true;
            return;
        }
        let active_panel = self.inspector.devtools().active_panel;
        let target = return_focus
            .filter(|&fid| is_devtools_focus_valid_for_panel(fid, active_panel))
            .unwrap_or(DEVTOOLS_PANEL_FOCUS_ID);
        self.set_devtools_focus(Some(target), FocusCause::Keyboard);
    }

    /// 主窗口 Step 2.5：驱动 3D 爆炸视图 HUD 弹出菜单（Filter / Overflow）的 `DevToolsOverlaySession` 键盘导航与 `Esc` 退栈。
    /// 独立于 `if docked` 门控，停靠态与独立窗模式下均 100% 可用。
    pub(crate) fn handle_exploded_hud_overlay_key(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    ) -> Option<(DirtyFlags, bool)> {
        if !self.exploded_view.is_active() {
            return None;
        }
        if self.exploded_view.hud.overflow_menu_open
            && self.devtools_content_viewport().size.x
                >= unbound_devtools::EXPLODED_HUD_NARROW_BREAKPOINT
        {
            self.exploded_view.hud.overflow_menu_open = false;
            self.sync_devtools_overlay_session();
        }
        let exploded_menu_open = self.exploded_view.hud.filter_menu_open
            || self.exploded_view.hud.overflow_menu_open
            || self
                .devtools_overlay_session
                .as_ref()
                .is_some_and(|s| s.menu_kind.is_exploded_hud_menu());
        if !exploded_menu_open {
            return None;
        }
        self.handle_devtools_overlay_key(key, pressed, modifiers)
    }

    /// Step 2.5：驱动轻量 [`DevToolsOverlaySession`] 键盘会话（方向键 / `Home` / `End` / `Enter` / `Space` / `Esc`）。
    fn handle_devtools_overlay_key(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    ) -> Option<(DirtyFlags, bool)> {
        self.sync_devtools_overlay_session();
        let session = self.devtools_overlay_session.clone()?;

        let is_question_key = !modifiers.ctrl
            && !modifiers.alt
            && !modifiers.meta
            && (matches!(key, AppKey::Character('?'))
                || (modifiers.shift && matches!(key, AppKey::Character('/'))));
        if session.menu_kind == DevToolsOverlayMenuKind::ShortcutsOverlay {
            if !pressed {
                return Some((DirtyFlags::NONE, true));
            }
            let is_esc = key == AppKey::Escape
                && !modifiers.ctrl
                && !modifiers.alt
                && !modifiers.meta
                && !modifiers.shift;
            if is_esc {
                if matches!(session.escape_policy, EscapePolicy::StrongModal) {
                    return Some((DirtyFlags::NONE, true));
                }
                self.inspector.devtools_mut().shortcuts_overlay_open = false;
                self.devtools_overlay_session = None;
                self.restore_devtools_overlay_return_focus(session.menu_kind, session.return_focus);
                return Some((self.mark_devtools_paint(), true));
            }
            if is_question_key {
                self.inspector.devtools_mut().shortcuts_overlay_open = false;
                self.devtools_overlay_session = None;
                self.restore_devtools_overlay_return_focus(session.menu_kind, session.return_focus);
                return Some((self.mark_devtools_paint(), true));
            }
            return Some((DirtyFlags::NONE, true));
        }

        let no_mods = !modifiers.ctrl && !modifiers.alt && !modifiers.meta && !modifiers.shift;
        let is_session_key = no_mods
            && matches!(
                key,
                AppKey::Up
                    | AppKey::Down
                    | AppKey::Left
                    | AppKey::Right
                    | AppKey::Home
                    | AppKey::End
                    | AppKey::Enter
                    | AppKey::Space
                    | AppKey::Escape
            );
        if !is_session_key {
            // 活跃菜单展开期间拦截其余非导航/编辑/快捷键，严禁向 Step 3/4/5 穿透误改底层搜索框或面板状态。
            return Some((DirtyFlags::NONE, true));
        }
        if !pressed {
            return Some((DirtyFlags::NONE, true));
        }

        match key {
            AppKey::Escape => {
                if matches!(session.escape_policy, EscapePolicy::StrongModal) {
                    // StrongModal 强模态硬屏障：吞没 Esc，严禁关闭或向下穿透。
                    return Some((DirtyFlags::NONE, true));
                }
                if session.menu_kind.is_exploded_hud_menu() {
                    self.exploded_view.hud.filter_menu_open = false;
                    self.exploded_view.hud.overflow_menu_open = false;
                    self.exploded_view.hud.hovered_key = None;
                    self.devtools_overlay_session = None;
                    self.restore_devtools_overlay_return_focus(
                        session.menu_kind,
                        session.return_focus,
                    );
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                    return Some((DirtyFlags::PAINT, true));
                }
                close_all_devtools_menus(self.inspector.devtools_mut());
                self.devtools_overlay_session = None;
                self.restore_devtools_overlay_return_focus(session.menu_kind, session.return_focus);
                Some((self.mark_devtools_paint(), true))
            }
            AppKey::Right => {
                let is_ctx = matches!(
                    session.menu_kind,
                    DevToolsOverlayMenuKind::ElementsContextMenu
                        | DevToolsOverlayMenuKind::PerformanceContextMenu
                        | DevToolsOverlayMenuKind::ConsoleContextMenu
                        | DevToolsOverlayMenuKind::VramContextMenu
                        | DevToolsOverlayMenuKind::FrameContextMenu
                );
                if is_ctx
                    && let Some(idx) = session.highlighted_index
                    && self
                        .inspector
                        .devtools()
                        .context_menu
                        .items
                        .get(idx)
                        .is_some_and(|item| item.enabled && item.has_submenu())
                {
                    let dt = self.inspector.devtools_mut();
                    dt.context_menu.open_submenu(idx);
                    dt.context_menu.submenu_hovered_index = dt
                        .context_menu
                        .items
                        .get(idx)
                        .and_then(|p| p.submenu.iter().position(|c| c.enabled));
                    return Some((self.mark_devtools_paint(), true));
                }
                Some((DirtyFlags::NONE, true))
            }
            AppKey::Left => {
                if self
                    .inspector
                    .devtools()
                    .context_menu
                    .open_submenu_logical_index
                    .is_some()
                {
                    self.inspector.devtools_mut().context_menu.close_submenu();
                    return Some((self.mark_devtools_paint(), true));
                }
                Some((DirtyFlags::NONE, true))
            }
            AppKey::Down | AppKey::Up | AppKey::Home | AppKey::End => {
                // 若二级级联子菜单处于展开态，方向键导航子菜单项而非根菜单项。
                if let Some(parent_idx) = self
                    .inspector
                    .devtools()
                    .context_menu
                    .open_submenu_logical_index
                    && let Some(sub_items) = self
                        .inspector
                        .devtools()
                        .context_menu
                        .items
                        .get(parent_idx)
                        .map(|p| &p.submenu)
                    && !sub_items.is_empty()
                {
                    let sub_enabled: Vec<bool> = sub_items.iter().map(|c| c.enabled).collect();
                    let cur_sub = self.inspector.devtools().context_menu.submenu_hovered_index;
                    let next_sub = match key {
                        AppKey::Down => step_enabled_index(&sub_enabled, cur_sub, 1),
                        AppKey::Up => step_enabled_index(&sub_enabled, cur_sub, -1),
                        AppKey::Home => sub_enabled.iter().position(|&ok| ok),
                        AppKey::End => sub_enabled.iter().rposition(|&ok| ok),
                        _ => cur_sub,
                    };
                    self.inspector
                        .devtools_mut()
                        .context_menu
                        .submenu_hovered_index = next_sub;
                    return Some((self.mark_devtools_paint(), true));
                }

                let (enabled, _) = self.devtools_menu_item_meta(session.menu_kind);
                let next_idx = match key {
                    AppKey::Down => step_enabled_index(&enabled, session.highlighted_index, 1),
                    AppKey::Up => step_enabled_index(&enabled, session.highlighted_index, -1),
                    AppKey::Home => enabled.iter().position(|&ok| ok),
                    AppKey::End => enabled.iter().rposition(|&ok| ok),
                    _ => session.highlighted_index,
                };
                if let Some(active) = self.devtools_overlay_session.as_mut() {
                    active.highlighted_index = next_idx;
                }
                self.sync_devtools_overlay_highlight();
                if session.menu_kind.is_exploded_hud_menu() {
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                    return Some((DirtyFlags::PAINT, true));
                }
                Some((self.mark_devtools_paint(), true))
            }
            AppKey::Enter | AppKey::Space => {
                // 首帧惯性抑制：呼出浮层当帧（current_frame_id <= opened_frame_id）吞没 Enter/Space，防误确认。
                if self.frame_count <= session.opened_frame_id {
                    return Some((DirtyFlags::NONE, true));
                }
                // 若二级级联子菜单已展开且高亮有效子项，直接执行子菜单动作并关闭菜单归还焦点。
                if let Some(parent_idx) = self
                    .inspector
                    .devtools()
                    .context_menu
                    .open_submenu_logical_index
                    && let Some(sub_idx) =
                        self.inspector.devtools().context_menu.submenu_hovered_index
                    && let Some(sub_act) = self
                        .inspector
                        .devtools()
                        .context_menu
                        .items
                        .get(parent_idx)
                        .and_then(|p| p.submenu.get(sub_idx))
                        .filter(|c| c.enabled)
                        .map(|c| c.action)
                {
                    let return_focus = session.return_focus;
                    self.devtools_overlay_session = None;
                    self.execute_devtools_context_action(sub_act);
                    self.inspector.devtools_mut().close_context_menu();
                    self.restore_devtools_overlay_return_focus(session.menu_kind, return_focus);
                    return Some((self.mark_devtools_paint(), true));
                }
                let (enabled, _) = self.devtools_menu_item_meta(session.menu_kind);
                let Some(idx) = session
                    .highlighted_index
                    .filter(|&i| enabled.get(i).copied().unwrap_or(false))
                else {
                    return Some((DirtyFlags::NONE, true));
                };
                // 若根菜单高亮项拥有二级子菜单，Enter/Space 展开该子菜单并聚焦首项，而非关闭菜单。
                if matches!(
                    session.menu_kind,
                    DevToolsOverlayMenuKind::ElementsContextMenu
                        | DevToolsOverlayMenuKind::PerformanceContextMenu
                        | DevToolsOverlayMenuKind::ConsoleContextMenu
                        | DevToolsOverlayMenuKind::VramContextMenu
                        | DevToolsOverlayMenuKind::FrameContextMenu
                ) && self
                    .inspector
                    .devtools()
                    .context_menu
                    .items
                    .get(idx)
                    .is_some_and(|item| item.enabled && item.has_submenu())
                {
                    let dt = self.inspector.devtools_mut();
                    dt.context_menu.open_submenu(idx);
                    dt.context_menu.submenu_hovered_index = dt
                        .context_menu
                        .items
                        .get(idx)
                        .and_then(|p| p.submenu.iter().position(|c| c.enabled));
                    return Some((self.mark_devtools_paint(), true));
                }

                let return_focus = session.return_focus;
                let viewport = self.full_viewport;
                self.devtools_overlay_session = None;

                let mut flags = DirtyFlags::NONE;
                let mut should_restore_focus = true;

                match session.menu_kind {
                    DevToolsOverlayMenuKind::ElementsContextMenu
                    | DevToolsOverlayMenuKind::PerformanceContextMenu
                    | DevToolsOverlayMenuKind::ConsoleContextMenu => {
                        let prev_panel = self.inspector.devtools().active_panel;
                        let action = self
                            .inspector
                            .devtools()
                            .context_menu
                            .items
                            .get(idx)
                            .filter(|item| item.enabled)
                            .map(|item| item.action);
                        if let Some(act) = action {
                            self.execute_devtools_context_action(act);
                            // 若动作实际将焦点迁入搜索框或切换了顶层面板，保留动作/切换赋予的焦点，否则照常归还 Return-Focus。
                            if (matches!(act, unbound_devtools::DevToolsContextAction::FilterByTag)
                                && self.devtools_focus_target() == Some(DEVTOOLS_SEARCH_FOCUS_ID))
                                || self.inspector.devtools().active_panel != prev_panel
                            {
                                should_restore_focus = false;
                            }
                        }
                        self.inspector.devtools_mut().close_context_menu();
                    }
                    DevToolsOverlayMenuKind::ShortcutsOverlay => {
                        self.inspector.devtools_mut().shortcuts_overlay_open = false;
                    }
                    DevToolsOverlayMenuKind::DockMenu => {
                        if let Some(&side) = DevToolsDockSide::ALL.get(idx) {
                            let was_docked = self.inspector.devtools().dock.is_docked();
                            flags = flags.merge(self.handle_devtools_action(
                                DevToolsAction::SetDockSide(side),
                                viewport,
                            ));
                            let now_docked = self.inspector.devtools().dock.is_docked();
                            if was_docked != now_docked {
                                // 停靠↔独立窗热切换已执行原子焦点移交事务，不覆盖目标窗焦点。
                                should_restore_focus = false;
                            }
                        } else {
                            self.inspector.devtools_mut().dock_menu_open = false;
                        }
                    }
                    DevToolsOverlayMenuKind::TargetWindowMenu => {
                        let win_id = self
                            .inspector
                            .devtools()
                            .target_windows
                            .get(idx)
                            .map(|w| w.id);
                        if let Some(id) = win_id {
                            flags = flags.merge(self.handle_devtools_action(
                                DevToolsAction::SelectTargetWindow(id),
                                viewport,
                            ));
                        } else {
                            self.inspector.devtools_mut().target_menu_open = false;
                        }
                    }
                    DevToolsOverlayMenuKind::PanelAddMenu => {
                        if let Some(&panel) = DevToolsPanel::ALL.get(idx) {
                            flags = flags.merge(self.handle_devtools_action(
                                DevToolsAction::TogglePanelVisible(panel),
                                viewport,
                            ));
                        } else {
                            self.inspector.devtools_mut().panel_add_menu_open = false;
                        }
                        if return_focus.is_none() {
                            self.set_devtools_focus(
                                Some(FocusId::new(devtools_panel_add_button_key())),
                                FocusCause::Keyboard,
                            );
                            should_restore_focus = false;
                        }
                    }
                    DevToolsOverlayMenuKind::VramCategoryDropdown => {
                        let cat = if idx == 0 {
                            None
                        } else {
                            DevToolsVramCategory::ALL.get(idx - 1).copied()
                        };
                        flags = flags.merge(self.handle_devtools_action(
                            DevToolsAction::VramSetCategoryFilter(cat),
                            viewport,
                        ));
                    }
                    DevToolsOverlayMenuKind::VramSortDropdown => {
                        if let Some(&by) = VramSortBy::ALL.get(idx) {
                            flags = flags.merge(self.handle_devtools_action(
                                DevToolsAction::VramClickSortColumn(by),
                                viewport,
                            ));
                        } else {
                            self.inspector.devtools_mut().vram.sort_dropdown_open = false;
                        }
                    }
                    DevToolsOverlayMenuKind::VramChannelDropdown => {
                        if let Some(&ch) = VramChannelFilter::ALL.get(idx) {
                            flags = flags.merge(self.handle_devtools_action(
                                DevToolsAction::VramSetChannelFilter(ch),
                                viewport,
                            ));
                        } else {
                            self.inspector.devtools_mut().vram.channel_dropdown_open = false;
                        }
                    }
                    DevToolsOverlayMenuKind::VramContextMenu
                    | DevToolsOverlayMenuKind::FrameContextMenu => {
                        let action = self
                            .inspector
                            .devtools()
                            .context_menu
                            .items
                            .get(idx)
                            .filter(|item| item.enabled)
                            .map(|item| item.action);
                        if let Some(act) = action {
                            self.execute_devtools_context_action(act);
                        }
                        self.inspector.devtools_mut().close_context_menu();
                    }
                    DevToolsOverlayMenuKind::ExplodedFilterMenu => {
                        let controls = exploded_filter_menu_controls(&self.exploded_view.hud);
                        if let Some(&ctrl) = controls.get(idx) {
                            flags = flags.merge(self.apply_exploded_hud_control_action(ctrl));
                        }
                        if self.exploded_view.is_active() && self.exploded_view.hud.filter_menu_open
                        {
                            self.devtools_overlay_session = Some(session.clone());
                            should_restore_focus = false;
                        }
                    }
                    DevToolsOverlayMenuKind::ExplodedOverflowMenu => {
                        let controls = exploded_overflow_menu_controls();
                        if let Some(&ctrl) = controls.get(idx) {
                            flags = flags.merge(self.apply_exploded_hud_control_action(ctrl));
                        }
                        if self.exploded_view.is_active()
                            && self.exploded_view.hud.overflow_menu_open
                        {
                            self.devtools_overlay_session = Some(session.clone());
                            should_restore_focus = false;
                        }
                    }
                }

                if should_restore_focus {
                    self.restore_devtools_overlay_return_focus(session.menu_kind, return_focus);
                }
                self.sync_devtools_overlay_session();
                if session.menu_kind.is_exploded_hud_menu() {
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                    return Some((flags.merge(DirtyFlags::PAINT), true));
                }
                Some((flags.merge(self.mark_devtools_paint()), true))
            }
            _ => None,
        }
    }

    /// 同步搜索框文本变更后的面板副作用（重置滚动条与 Elements 搜索匹配游标）。
    fn sync_devtools_search_side_effects(&mut self, text_fid: FocusId) {
        match text_fid {
            DEVTOOLS_SEARCH_FOCUS_ID => {
                self.inspector
                    .devtools_mut()
                    .tree_scroll
                    .set_offset_unclamped(Vec2::ZERO);
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    self.inspector.devtools_mut().sync_search_matches(&snapshot);
                }
            }
            DEVTOOLS_VRAM_SEARCH_FOCUS_ID => {
                self.inspector
                    .devtools_mut()
                    .vram
                    .list_scroll
                    .set_offset_unclamped(Vec2::ZERO);
            }
            DEVTOOLS_FRAME_SEARCH_FOCUS_ID => {
                let dt = self.inspector.devtools_mut();
                dt.frame.search_query = dt.frame.search_edit.text().to_owned();
                dt.frame.events_scroll.set_offset_unclamped(Vec2::ZERO);
            }
            DEVTOOLS_STYLE_FILTER_FOCUS_ID => {
                self.inspector
                    .devtools_mut()
                    .detail_scroll
                    .set_offset_unclamped(Vec2::ZERO);
            }
            _ => {}
        }
    }

    /// 将常规文本输入通过无头 `TextEditState` 归约至当前聚焦的 DevTools 搜索/过滤框。
    pub(crate) fn apply_devtools_text_insert(&mut self, text: &str) -> Option<DirtyFlags> {
        if !self.inspector.enabled() {
            return None;
        }
        let text_fid = self
            .devtools_focus_target()
            .filter(|id| is_devtools_text_input_focus_id(*id))?;
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if filtered.is_empty() {
            return Some(DirtyFlags::NONE);
        }
        let desc = TextInputDesc::new(Rect::ZERO);
        let changed = self
            .inspector
            .devtools_mut()
            .search_edit_mut_for_focus(text_fid)
            .is_some_and(|edit| {
                reduce_text_input(&desc, edit, &TextInputEvent::Insert(filtered)).changed
            });
        if changed {
            self.sync_devtools_search_side_effects(text_fid);
            Some(self.mark_devtools_paint())
        } else {
            Some(DirtyFlags::NONE)
        }
    }

    /// 判断指定模式下的 DevTools 当前是否处于 IME 预编辑激活态。
    #[must_use]
    pub(crate) fn is_devtools_ime_preedit_active(&self, mode: DevToolsSurfaceMode) -> bool {
        let edit_has_preedit = self
            .devtools_focus_target()
            .and_then(|fid| self.inspector.devtools().search_edit_for_focus(fid))
            .is_some_and(|edit| edit.preedit().is_some());
        match mode {
            DevToolsSurfaceMode::Docked => {
                (self.ctx.ime_preedit_active && self.is_devtools_text_input_focused())
                    || edit_has_preedit
            }
            DevToolsSurfaceMode::Undocked => {
                self.devtools_undocked_ime_preedit_active || edit_has_preedit
            }
        }
    }

    /// 判断独立 DevTools 窗口当前是否处于 IME 预编辑激活态（供测试与诊断读取）。
    #[must_use]
    pub const fn is_devtools_undocked_ime_preedit_active(&self) -> bool {
        self.devtools_undocked_ime_preedit_active
    }

    /// 获取停靠态 DevTools 当前聚焦节点的逻辑矩形（供主窗口 IME 光标区域同步）。
    #[must_use]
    pub const fn devtools_docked_focused_rect(&self) -> Option<Rect> {
        self.devtools_docked_focused_rect
    }

    /// 只读借用独立 DevTools 窗口无头焦点管理器（供双态门禁与诊断断言）。
    #[must_use]
    pub const fn devtools_undocked_focus(&self) -> &FocusManager {
        &self.devtools_undocked_focus
    }

    /// 只读借用独立 DevTools 窗口焦点树（供双态门禁与诊断断言）。
    #[must_use]
    pub const fn devtools_undocked_focus_tree(&self) -> &FocusTree {
        &self.devtools_undocked_focus_tree
    }

    /// 返回当前生效模式（停靠态或独立窗）下的 DevTools 活跃焦点节点 ID。
    #[must_use]
    pub fn devtools_active_focus_id(&self) -> Option<FocusId> {
        self.devtools_focus_target()
    }

    /// 返回当前生效模式（停靠态或独立窗）下 DevTools 的虚拟活动后代 `(host, descendant)`。
    #[must_use]
    pub fn devtools_active_descendant(&self) -> Option<(FocusId, FocusId)> {
        if self.inspector.devtools().dock.is_docked() {
            self.focus.active_descendant()
        } else {
            self.devtools_undocked_focus.active_descendant()
        }
    }

    /// 在当前生效模式（停靠态或独立窗）下更新虚拟容器的 `ActiveDescendant` 单源投影。
    pub(crate) fn set_devtools_active_descendant(&mut self, host: FocusId, descendant: FocusId) {
        if self.inspector.devtools().dock.is_docked() {
            let _ = self.focus.set_active_descendant(host, descendant);
        } else {
            let _ = self
                .devtools_undocked_focus
                .set_active_descendant(host, descendant);
        }
    }

    /// 查询 Performance 当前选中图元关联的 UI 元素节点键（供 `Enter` 跳转与右键菜单共享）。
    pub(crate) fn perf_selected_primitive_node_key(&self) -> Option<u64> {
        let prim_idx = self.inspector.devtools().selected_capture_primitive?;
        self.inspector
            .last_snapshot()?
            .frame_capture
            .as_ref()?
            .primitives
            .iter()
            .find(|p| p.index == prim_idx)
            .and_then(|p| p.node_key)
    }

    /// 返回当前生效模式下 DevTools 对应 `FocusManager` 的 `focus_visible` 状态。
    #[must_use]
    pub fn devtools_focus_visible(&self) -> bool {
        if self.inspector.devtools().dock.is_docked() {
            self.focus.visual_active()
        } else {
            self.devtools_undocked_focus.visual_active()
        }
    }

    /// 返回当前活动 DevTools 焦点树只读引用（供集成门禁断言地标与容器级单 `FocusNode` 契约）。
    #[must_use]
    pub fn devtools_focus_tree(&self) -> &FocusTree {
        if self.inspector.devtools().dock.is_docked() {
            self.collector.focus_tree()
        } else {
            &self.devtools_undocked_focus_tree
        }
    }

    /// 返回当前两端焦点管理器中归属 DevTools 的 `Return-Focus Stack` 残留条目总数。
    #[must_use]
    pub fn devtools_return_focus_residue_count(&self) -> usize {
        let docked_count = self
            .focus
            .return_focus_stack()
            .iter()
            .filter(|entry| entry.overlay_scope == DEVTOOLS_FOCUS_SCOPE_ID)
            .count();
        let undocked_count = self.devtools_undocked_focus.return_focus_stack().len();
        docked_count + undocked_count
    }

    /// 测试辅助：向当前模式对应的焦点管理器压入一条归属 DevTools 作用域的 Return-Focus 记录。
    pub fn push_devtools_return_focus_for_test(&mut self) {
        if self.inspector.devtools().dock.is_docked() {
            self.focus.push_return_focus_for(DEVTOOLS_FOCUS_SCOPE_ID);
        } else {
            self.devtools_undocked_focus
                .push_return_focus_for(DEVTOOLS_FOCUS_SCOPE_ID);
        }
    }

    /// 测试辅助：以编程方式将当前模式焦点管理器聚焦到指定 DevTools 控件。
    pub fn focus_devtools_for_test(&mut self, id: FocusId) {
        self.set_devtools_focus(Some(id), FocusCause::Programmatic);
        let _ = self.mark_devtools_paint();
    }

    /// 计算独立 DevTools 窗口当前聚焦文本输入框的物理像素光标区域（供 `set_ime_cursor_area` 使用）。
    #[must_use]
    pub fn devtools_undocked_ime_cursor_area(&self, scale: f32) -> Option<(i32, i32, u32, u32)> {
        if !self.is_devtools_undocked_ime_allowed() {
            return None;
        }
        let rect = self.devtools_undocked_focused_rect?;
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return None;
        }
        let safe_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let x = (rect.origin.x * safe_scale).round() as i32;
        let y = (rect.origin.y * safe_scale).round() as i32;
        let w = (rect.size.x * safe_scale).round().max(1.0) as u32;
        let h = (rect.size.y * safe_scale).round().max(1.0) as u32;
        Some((x, y, w, h))
    }

    /// 停靠态 DevTools 聚焦文本框时的 IME 事件消费（驱动无头 `TextEditState` Preedit/Commit/Cancel）。
    pub(crate) fn handle_docked_devtools_ime(&mut self, update: &ImeUpdate) -> Option<DirtyFlags> {
        if !self.inspector.enabled() || !self.inspector.devtools().dock.is_docked() {
            return None;
        }
        let text_fid = self
            .devtools_focus_target()
            .filter(|id| is_devtools_text_input_focus_id(*id))?;
        let desc = TextInputDesc::new(Rect::ZERO);
        if update.cancelled {
            self.ctx.ime_preedit_active = false;
            if let Some(edit) = self
                .inspector
                .devtools_mut()
                .search_edit_mut_for_focus(text_fid)
            {
                let _ = reduce_text_input(&desc, edit, &TextInputEvent::ImeCancel);
            }
            return Some(self.mark_devtools_paint());
        }
        if let Some(commit) = update.commit.as_deref() {
            self.ctx.ime_preedit_active = false;
            let filtered: String = commit.chars().filter(|c| !c.is_control()).collect();
            let changed = self
                .inspector
                .devtools_mut()
                .search_edit_mut_for_focus(text_fid)
                .is_some_and(|edit| {
                    reduce_text_input(&desc, edit, &TextInputEvent::ImeCommit { text: filtered })
                        .changed
                });
            if changed {
                self.sync_devtools_search_side_effects(text_fid);
            }
            return Some(self.mark_devtools_paint());
        }
        let active = update.enabled && !update.preedit.is_empty();
        self.ctx.ime_preedit_active = active;
        if let Some(edit) = self
            .inspector
            .devtools_mut()
            .search_edit_mut_for_focus(text_fid)
        {
            if active {
                let cursor = update.cursor_range.map(|(start, _)| start);
                let _ = reduce_text_input(
                    &desc,
                    edit,
                    &TextInputEvent::ImePreedit {
                        text: update.preedit.clone(),
                        cursor,
                    },
                );
            } else {
                let _ = reduce_text_input(&desc, edit, &TextInputEvent::ImeCancel);
            }
        }
        Some(self.mark_devtools_paint())
    }

    /// 独立 DevTools 窗口完整 IME 事件消费（覆盖 `Enabled`/`Preedit`/`Commit`/`Disabled`，直驱 `TextEditState`）。
    pub(crate) fn handle_undocked_devtools_ime(
        &mut self,
        event: &unbound_platform::ImeEvent,
    ) -> bool {
        let text_fid = self
            .devtools_focus_target()
            .filter(|id| is_devtools_text_input_focus_id(*id));
        let desc = TextInputDesc::new(Rect::ZERO);
        match event {
            unbound_platform::ImeEvent::Enabled => false,
            unbound_platform::ImeEvent::Preedit(text, cursor) => {
                let active = !text.is_empty();
                let mut changed = self.devtools_undocked_ime_preedit_active != active
                    || self.devtools_undocked_ime_preedit != *text;
                self.devtools_undocked_ime_preedit_active = active;
                self.devtools_undocked_ime_preedit.clear();
                self.devtools_undocked_ime_preedit.push_str(text);
                if let Some(fid) = text_fid
                    && let Some(edit) = self.inspector.devtools_mut().search_edit_mut_for_focus(fid)
                {
                    if active {
                        changed |= reduce_text_input(
                            &desc,
                            edit,
                            &TextInputEvent::ImePreedit {
                                text: text.clone(),
                                cursor: cursor.map(|(start, _)| start),
                            },
                        )
                        .changed;
                    } else {
                        changed |=
                            reduce_text_input(&desc, edit, &TextInputEvent::ImeCancel).changed;
                    }
                }
                changed
            }
            unbound_platform::ImeEvent::Commit(text) => {
                let had_preedit = self.devtools_undocked_ime_preedit_active
                    || !self.devtools_undocked_ime_preedit.is_empty();
                self.devtools_undocked_ime_preedit_active = false;
                self.devtools_undocked_ime_preedit.clear();
                let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
                let mut committed = false;
                if let Some(fid) = text_fid {
                    committed = self
                        .inspector
                        .devtools_mut()
                        .search_edit_mut_for_focus(fid)
                        .is_some_and(|edit| {
                            reduce_text_input(
                                &desc,
                                edit,
                                &TextInputEvent::ImeCommit { text: filtered },
                            )
                            .changed
                        });
                    if committed {
                        self.sync_devtools_search_side_effects(fid);
                    }
                }
                committed || had_preedit
            }
            unbound_platform::ImeEvent::Disabled => {
                let mut changed = self.devtools_undocked_ime_preedit_active
                    || !self.devtools_undocked_ime_preedit.is_empty();
                self.devtools_undocked_ime_preedit_active = false;
                self.devtools_undocked_ime_preedit.clear();
                changed |= self
                    .inspector
                    .devtools_mut()
                    .cancel_all_search_compositions();
                changed
            }
        }
    }

    /// 停靠↔独立窗热切换原子事务：
    /// 1. 清理旧窗口的 DevTools 焦点、两端的 `Return-Focus Stack` / `FocusTrap` 残留；
    /// 2. 清理两端的 IME 预编辑与按压会话、关闭所有临时下拉/右键菜单并取消拖拽；
    /// 3. 将焦点原子移交至目标窗口的 `DEVTOOLS_PANEL_FOCUS_ID` 并同步镜像字段。
    pub(crate) fn transition_devtools_dock_mode(
        &mut self,
        next_side: DevToolsDockSide,
        viewport: Vec2,
    ) {
        let prev_side = self.inspector.devtools().dock;
        let was_docked = prev_side.is_docked();
        let captured_focus = if was_docked {
            self.focus
                .focused()
                .filter(|&fid| is_devtools_focus_id(fid))
        } else {
            self.devtools_undocked_focus.focused()
        };
        let handoff = unbound_devtools::plan_dock_shell_focus_handoff(
            prev_side.into(),
            next_side.into(),
            captured_focus,
            DEVTOOLS_PANEL_FOCUS_ID,
            unbound_devtools::DockShellFocusPolicy::ResetToContainerOnWindowChange,
        );

        self.inspector
            .devtools_mut()
            .apply_action(DevToolsAction::SetDockSide(next_side), viewport);
        self.inspector.devtools_mut().last_dock_focus_handoff = Some(handoff);
        let now_docked = self.inspector.devtools().dock.is_docked();

        if !handoff.crossed_window_boundary {
            self.sync_devtools_overlay_session();
            return;
        }

        // 关闭全部临时菜单、浮层会话与拖拽态，避免跨窗口残留。
        self.inspector.cancel_drags();
        self.vram_pan_last_pos = None;
        self.vram_pan_button = None;
        self.vram_last_row_click = None;
        close_all_devtools_menus(self.inspector.devtools_mut());
        self.devtools_overlay_session = None;

        // 清空两端 IME 预编辑与按压会话。
        self.ctx.ime_preedit_active = false;
        self.devtools_undocked_ime_preedit_active = false;
        self.devtools_undocked_ime_preedit.clear();
        let _ = self
            .inspector
            .devtools_mut()
            .cancel_all_search_compositions();
        let _ = self.clear_pressed_key_session();

        // 停靠与独立态互切意味着独立原生窗口及其无障碍适配器重建或销毁，重置独立语义树游标。
        self.reset_undocked_devtools_accessibility();

        // 原子清栈：清理宿主中归属 DevTools 的恢复栈条目与独立窗全部恢复栈/陷阱。
        self.focus
            .retain_return_focus(|entry| entry.overlay_scope != DEVTOOLS_FOCUS_SCOPE_ID);
        self.devtools_undocked_focus.clear_return_focus_stack();
        self.devtools_undocked_focus.clear_traps();

        if was_docked && !now_docked {
            // 停靠 → 独立窗：若宿主焦点位于 DevTools 域则先失焦，再将独立窗焦点原子移交至目标焦点。
            if self.focus.focused().is_some_and(is_devtools_focus_id) {
                let _ = self.focus.blur();
                self.sync_focus_context();
            }
            self.devtools_docked_focused_rect = None;
            let _ = self.devtools_undocked_focus.set_window_active(true);
            self.devtools_undocked_focus
                .request_focus(handoff.target_focus, FocusCause::Programmatic);
        } else {
            // 独立窗 → 停靠：清空独立窗焦点与焦点树，再将停靠态焦点原子移交至目标焦点。
            let _ = self.devtools_undocked_focus.blur();
            self.devtools_undocked_focus_tree.clear();
            self.devtools_undocked_focused_rect = None;
            self.focus
                .request_focus(handoff.target_focus, FocusCause::Programmatic);
            self.sync_focus_context();
        }
        self.sync_devtools_focus_mirrors();
    }

    /// 关闭或禁用 DevTools 时的统一清理事务：
    /// 彻底清理两端 DevTools 焦点、`focused_rect`、IME 预编辑、临时菜单、浮层会话、拖拽态以及两端
    /// `Return-Focus Stack` 与 `FocusTrap` 残留，杜绝关闭后悬空焦点或脏预编辑。
    pub(crate) fn cleanup_devtools_on_close(&mut self) {
        self.inspector.devtools_mut().inspect_intercept_mode = false;
        self.inspector.cancel_drags();
        self.vram_pan_last_pos = None;
        self.vram_pan_button = None;
        self.vram_last_row_click = None;
        close_all_devtools_menus(self.inspector.devtools_mut());
        self.devtools_overlay_session = None;

        self.ctx.ime_preedit_active = false;
        self.devtools_undocked_ime_preedit_active = false;
        self.devtools_undocked_ime_preedit.clear();
        let _ = self
            .inspector
            .devtools_mut()
            .cancel_all_search_compositions();
        let _ = self.clear_pressed_key_session();

        self.focus
            .retain_return_focus(|entry| entry.overlay_scope != DEVTOOLS_FOCUS_SCOPE_ID);
        self.devtools_undocked_focus.clear_return_focus_stack();
        self.devtools_undocked_focus.clear_traps();

        if self.focus.focused().is_some_and(is_devtools_focus_id) {
            let _ = self.focus.blur();
            self.sync_focus_context();
        }
        let _ = self.devtools_undocked_focus.blur();
        self.devtools_undocked_focus_tree.clear();
        self.reset_undocked_devtools_accessibility();
        self.devtools_docked_focused_rect = None;
        self.devtools_undocked_focused_rect = None;
        self.sync_devtools_focus_mirrors();
    }

    /// 切换 DevTools 顶层面板后执行焦点防悬空迁移与 `Return-Focus Stack` / 浮层会话剪枝。
    pub(crate) fn on_devtools_panel_switched(&mut self) {
        let active_panel = self.inspector.devtools().active_panel;
        close_all_devtools_menus(self.inspector.devtools_mut());
        self.devtools_overlay_session = None;

        // 清理两端失效的 DevTools 恢复栈条目，杜绝跨面板退栈指向已卸载控件。
        self.focus
            .retain_return_focus(|entry| entry.overlay_scope != DEVTOOLS_FOCUS_SCOPE_ID);
        self.devtools_undocked_focus.clear_return_focus_stack();

        // 若当前焦点仍停留在不再可见的旧面板搜索框，则原子迁回面板主容器并清理残留组合态。
        let focused = self.devtools_focus_target();
        let still_valid =
            focused.is_none_or(|fid| is_devtools_focus_valid_for_panel(fid, active_panel));
        if !still_valid {
            self.ctx.ime_preedit_active = false;
            self.devtools_undocked_ime_preedit_active = false;
            self.devtools_undocked_ime_preedit.clear();
            let _ = self
                .inspector
                .devtools_mut()
                .cancel_all_search_compositions();
            self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Programmatic);
        }
    }

    /// 窗口无关的 Step 2–5 [`InputArbiter`] DevTools 键盘分发驱动器（停靠态与独立窗共用）。
    ///
    /// 落地确定性 6 级 `Esc` 退栈阶梯：
    /// 1. Step 2：取消活跃 IME `Preedit`；
    /// 2. Step 2 尾：取消活跃 `PressedKeySession`；
    /// 3. Step 2.5：关闭顶层活跃 DevTools 菜单（[`DevToolsOverlaySession`]）并恢复 `Return-Focus`；
    /// 4. Step 3/4：DevTools 搜索框有文本先清空、空文本失焦退回当前面板主容器；
    /// 5. Step 5：退出 `Pick Mode`（或取消拖拽）；
    /// 6. Step 5 兜底：退出 3D 爆炸视图。
    pub(crate) fn dispatch_devtools_key_via_arbiter(
        &mut self,
        mode: DevToolsSurfaceMode,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    ) -> Option<(DirtyFlags, bool)> {
        if !self.inspector.enabled() {
            return None;
        }
        let is_docked = self.inspector.devtools().dock.is_docked();
        match mode {
            DevToolsSurfaceMode::Docked if !is_docked => return None,
            DevToolsSurfaceMode::Undocked if is_docked => return None,
            _ => {}
        }

        let focus_target = self.devtools_focus_target();
        let panel_focused = focus_target.is_some();
        let devtools_owns_escape = mode == DevToolsSurfaceMode::Undocked || panel_focused;

        // ── 第 1 级（Step 2）：IME 组合态独占保护（preedit 非空时严禁任何单键或快捷键抢吃）──
        if self.is_devtools_ime_preedit_active(mode)
            && InputArbiter::is_ime_exclusive_key(key, modifiers)
        {
            if pressed && key == AppKey::Escape {
                match mode {
                    DevToolsSurfaceMode::Docked => {
                        self.ctx.ime_preedit_active = false;
                    }
                    DevToolsSurfaceMode::Undocked => {
                        self.devtools_undocked_ime_preedit_active = false;
                        self.devtools_undocked_ime_preedit.clear();
                    }
                }
                let _ = self
                    .inspector
                    .devtools_mut()
                    .cancel_all_search_compositions();
                return Some((self.mark_devtools_paint(), true));
            }
            return Some((DirtyFlags::NONE, true));
        }

        // ── 第 2 级（Step 2 尾）：取消活跃键盘按压会话 ──
        if pressed
            && key == AppKey::Escape
            && devtools_owns_escape
            && self.clear_pressed_key_session()
        {
            return Some((self.mark_devtools_paint(), true));
        }

        // ── 第 3 级（Step 2.5）：轻量 DevToolsOverlaySession（弹出菜单导航、确认与 Esc 退栈）──
        // 3D 爆炸视图 HUD 弹出菜单归属主窗口，独立窗 DevTools 不越权消费。
        let exploded_menu_active = self.exploded_view.is_active()
            && (self.exploded_view.hud.filter_menu_open
                || (self.exploded_view.hud.overflow_menu_open
                    && self.devtools_content_viewport().size.x
                        < unbound_devtools::EXPLODED_HUD_NARROW_BREAKPOINT));
        if devtools_owns_escape
            && !(mode == DevToolsSurfaceMode::Undocked && exploded_menu_active)
            && let Some(overlay_res) = self.handle_devtools_overlay_key(key, pressed, modifiers)
        {
            return Some(overlay_res);
        }

        let is_primary_mod = (modifiers.ctrl || modifiers.meta) && !modifiers.alt;

        // ── 第 4 级（Step 3）：聚焦 DevTools 4 个无头 TextEditState 搜索/过滤框键位与文本输入保护 ──
        if let Some(text_fid) = focus_target.filter(|id| is_devtools_text_input_focus_id(*id)) {
            // Tab / Shift+Tab / F6 / Shift+F6 放行至 Step 4 执行标准焦点导航，避免被单行搜索框困死。
            let is_framework_nav = InputArbiter::framework_tab_key(key, modifiers).is_some()
                || InputArbiter::framework_f6_backwards(key, modifiers).is_some();
            if !is_framework_nav {
                if !pressed {
                    return Some((DirtyFlags::NONE, false));
                }
                if let Some(flags) = self.handle_devtools_text_input_key(text_fid, key, modifiers) {
                    return Some((flags, true));
                }
                // 文本编辑保护键返回 consumed=false 以便原生窗口层继续补发 Text 事件；全局功能键/修饰键组合放行至统一命令管线。
                if InputArbiter::is_text_edit_protected_key(key, modifiers) {
                    return Some((DirtyFlags::NONE, false));
                }
                return None;
            }
        }

        // ── Step 4：独立窗框架级焦点导航（Tab / F6 / Roving）──
        // 停靠态下 Tab / F6 / Roving 由主窗口 keyboard_dispatch Step 4 统一处理，
        // 以支持宿主应用与停靠 DevTools 之间的无缝焦点穿梭。
        if mode == DevToolsSurfaceMode::Undocked && pressed {
            if let Some(focus_key) = InputArbiter::framework_tab_key(key, modifiers) {
                let changed = self
                    .devtools_undocked_focus
                    .handle_key(&self.devtools_undocked_focus_tree, focus_key);
                self.sync_devtools_focus_mirrors();
                let flags = if changed.is_some() {
                    self.mark_devtools_paint()
                } else {
                    DirtyFlags::NONE
                };
                return Some((flags, true));
            }
            if let Some(backwards) = InputArbiter::framework_f6_backwards(key, modifiers) {
                match self
                    .devtools_undocked_focus
                    .handle_f6(&self.devtools_undocked_focus_tree, backwards)
                {
                    F6Result::Moved(_) => {
                        self.sync_devtools_focus_mirrors();
                        return Some((self.mark_devtools_paint(), true));
                    }
                    F6Result::Consumed => {
                        return Some((DirtyFlags::NONE, true));
                    }
                    F6Result::PassThrough => {}
                }
            }
            if let Some(rk) = InputArbiter::framework_roving_key(key, modifiers)
                && self
                    .devtools_undocked_focus
                    .handle_roving(&self.devtools_undocked_focus_tree, rk)
                    .is_some()
            {
                self.sync_devtools_focus_mirrors();
                return Some((self.mark_devtools_paint(), true));
            }
        }

        // 停靠态下 Tab / F6 交由主窗口 Step 4 处理，绝不提前拦截。
        if mode == DevToolsSurfaceMode::Docked
            && pressed
            && (InputArbiter::framework_tab_key(key, modifiers).is_some()
                || InputArbiter::framework_f6_backwards(key, modifiers).is_some())
        {
            return None;
        }

        // 停靠态下 DevTools 内部 Roving 作用域（详情子 Tab、Performance 子视图 Tab、Console 筛选芯片）
        // 优先在面板导航键之前执行漫游，确保双态 Roving 行为 100% 一致。
        if mode == DevToolsSurfaceMode::Docked
            && pressed
            && panel_focused
            && let Some(rk) = InputArbiter::framework_roving_key(key, modifiers)
            && self
                .focus
                .handle_roving(self.collector.focus_tree(), rk)
                .is_some()
        {
            self.sync_devtools_focus_mirrors();
            return Some((self.mark_devtools_paint(), true));
        }

        let active_panel = self.inspector.devtools().active_panel;
        let no_ctrl_alt_meta = !modifiers.ctrl && !modifiers.alt && !modifiers.meta;

        // ── Step 4（聚焦分割条微调）：方向键增减宽/高或分割比、Home/Enter 复位默认值 ──
        if pressed
            && panel_focused
            && no_ctrl_alt_meta
            && let Some(focused_id) = focus_target
            && let Some(splitter_key) = match key {
                AppKey::Home | AppKey::Enter if !modifiers.shift => {
                    Some(DevToolsSplitterKey::Reset)
                }
                AppKey::Left => Some(DevToolsSplitterKey::Left),
                AppKey::Right => Some(DevToolsSplitterKey::Right),
                AppKey::Up => Some(DevToolsSplitterKey::Up),
                AppKey::Down => Some(DevToolsSplitterKey::Down),
                _ => None,
            }
            && let Some(flags) =
                self.handle_devtools_splitter_key(focused_id, splitter_key, modifiers.shift)
        {
            return Some((flags, true));
        }

        // ── Step 4（聚焦控件激活）：Space / Enter 激活当前聚焦的子 Tab、伪状态、筛选芯片或按钮 ──
        if pressed
            && panel_focused
            && no_ctrl_alt_meta
            && !modifiers.shift
            && matches!(key, AppKey::Space | AppKey::Enter)
            && let Some(focused_id) = focus_target
            && let Some(flags) = self.activate_devtools_focused_control(focused_id, active_panel)
        {
            return Some((flags, true));
        }

        // ── Step 4（外壳 `?` 快捷键速查浮层与 `Shift+F10` / `ContextMenu` 右键菜单呼出）──
        if pressed && panel_focused && no_ctrl_alt_meta {
            let is_question = matches!(key, AppKey::Character('?'))
                || (modifiers.shift && matches!(key, AppKey::Character('/')));
            if is_question {
                let viewport = self.full_viewport;
                let flags =
                    self.handle_devtools_action(DevToolsAction::ToggleShortcutsOverlay, viewport);
                self.sync_devtools_overlay_session();
                return Some((flags, true));
            }
            let is_context_key =
                key == AppKey::ContextMenu || (modifiers.shift && key == AppKey::F(10));
            if is_context_key
                && let Some(flags) = self.open_active_panel_context_menu_via_keyboard(active_panel)
            {
                return Some((flags, true));
            }
        }

        // ── Step 4（面板专属导航）：严格按 active_panel 隔离，严禁跨面板串扰 ──
        if pressed && panel_focused && no_ctrl_alt_meta {
            match active_panel {
                DevToolsPanel::Elements => {
                    if let Some(flags) =
                        self.handle_elements_panel_nav_key(focus_target, key, modifiers)
                    {
                        return Some((flags, true));
                    }
                }
                DevToolsPanel::Console => {
                    if let Some(flags) = self.handle_console_panel_nav_key(key, modifiers) {
                        return Some((flags, true));
                    }
                }
                DevToolsPanel::Performance => {
                    if let Some(flags) = self.handle_performance_panel_nav_key(key, modifiers) {
                        return Some((flags, true));
                    }
                }
                DevToolsPanel::Frame => {
                    let viewport = self.full_viewport;
                    match key {
                        AppKey::Up if !modifiers.shift => {
                            let flags = if self.step_frame_event(-1) {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Down if !modifiers.shift => {
                            let flags = if self.step_frame_event(1) {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Left if !modifiers.shift => {
                            let flags = if self.navigate_frame_event_left() {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Right if !modifiers.shift => {
                            let flags = if self.navigate_frame_event_right() {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Character('[') if !modifiers.shift => {
                            let flags = if self.step_frame_pass(-1) {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Character(']') if !modifiers.shift => {
                            let flags = if self.step_frame_pass(1) {
                                self.mark_devtools_paint()
                            } else {
                                DirtyFlags::NONE
                            };
                            return Some((flags, true));
                        }
                        AppKey::Character(c)
                            if !modifiers.shift && c.eq_ignore_ascii_case(&'p') =>
                        {
                            return Some((
                                self.handle_devtools_action(
                                    DevToolsAction::TogglePixelPick,
                                    viewport,
                                ),
                                true,
                            ));
                        }
                        _ => {}
                    }
                }
                DevToolsPanel::Vram => {
                    // VRAM 面板严禁落入隐藏的 Elements 树方向键或 `H` 键隐藏逻辑。
                }
            }
        }

        // ── Step 4（VRAM 面板专属键位与上下文菜单：需支持 Alt+1 / Shift+F10 / PrimaryMod+Space）──
        if pressed
            && panel_focused
            && active_panel == DevToolsPanel::Vram
            && let Some(flags) = self.handle_vram_panel_key(key, modifiers, is_primary_mod)
        {
            return Some((flags, true));
        }

        // ── Step 5：DevTools 作用域统一命令与 Escape 兜底 ──
        if pressed && panel_focused {
            let matched = self.match_devtools_shortcut_commands(
                key,
                modifiers,
                &[
                    unbound_input::commands::builtin_contexts::DEVTOOLS,
                    unbound_input::commands::builtin_contexts::SEARCH,
                    unbound_input::commands::builtin_contexts::TEXT_INPUT,
                ],
            );
            for cmd in &matched {
                match cmd.as_str() {
                    unbound_input::builtin_commands::FIND_OPEN => {
                        let viewport = self.full_viewport;
                        let maybe_action = match active_panel {
                            DevToolsPanel::Elements => Some(DevToolsAction::FocusSearch(true)),
                            DevToolsPanel::Console => {
                                Some(DevToolsAction::FocusConsoleSearch(true))
                            }
                            DevToolsPanel::Vram => Some(DevToolsAction::VramFocusSearch(true)),
                            DevToolsPanel::Frame => Some(DevToolsAction::FrameFocusSearch(true)),
                            DevToolsPanel::Performance => {
                                let msg = unbound_devtools::DevToolsStrings::for_locale(
                                    self.inspector.devtools().locale,
                                )
                                .perf_find_unavailable
                                .to_owned();
                                Some(DevToolsAction::FrameShowToast(msg))
                            }
                        };
                        if let Some(action) = maybe_action {
                            return Some((self.handle_devtools_action(action, viewport), true));
                        }
                        return None;
                    }
                    unbound_input::builtin_commands::DEVTOOLS_CLEAR_CONSOLE
                        if active_panel == DevToolsPanel::Console =>
                    {
                        let viewport = self.full_viewport;
                        return Some((
                            self.handle_devtools_action(DevToolsAction::ClearConsole, viewport),
                            true,
                        ));
                    }
                    unbound_input::builtin_commands::TEXT_COPY => {
                        if let Some(selected_text) = self.inspector.devtools().selected_text() {
                            self.ctx.clipboard_set(&selected_text);
                            self.inspector.devtools_mut().trigger_copy_feedback();
                            return Some((self.mark_devtools_paint(), true));
                        }
                        if active_panel == DevToolsPanel::Console {
                            let viewport = self.full_viewport;
                            return Some((
                                self.handle_devtools_action(
                                    DevToolsAction::CopyConsoleSelection,
                                    viewport,
                                ),
                                true,
                            ));
                        }
                        if active_panel == DevToolsPanel::Elements {
                            let node_text = self.inspector.last_snapshot().and_then(|snap| {
                                snap.selected
                                    .as_ref()
                                    .map(unbound_devtools::format_diagnostic_summary)
                                    .or_else(|| {
                                        let sel_key = self.inspector.devtools().selected_key?;
                                        snap.nodes.iter().find(|n| n.key == sel_key).map(|n| {
                                            n.display_name
                                                .clone()
                                                .filter(|s| !s.trim().is_empty())
                                                .unwrap_or_else(|| {
                                                    if !n.label.trim().is_empty() {
                                                        n.label.clone()
                                                    } else {
                                                        n.tag.clone()
                                                    }
                                                })
                                        })
                                    })
                            });
                            if let Some(text) = node_text {
                                self.ctx.clipboard_set(&text);
                                self.inspector.devtools_mut().trigger_copy_feedback();
                                return Some((self.mark_devtools_paint(), true));
                            }
                        }
                        if active_panel == DevToolsPanel::Vram
                            && self.inspector.devtools().vram.selection.is_some()
                        {
                            self.copy_vram_selected_props_summary();
                            return Some((self.mark_devtools_paint(), true));
                        }
                    }
                    _ => {}
                }
            }

            // Performance 抓帧快捷键：PrimaryMod+Shift+F（严格限 Performance 面板激活）。
            if is_primary_mod
                && modifiers.shift
                && active_panel == DevToolsPanel::Performance
                && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'f'))
            {
                let viewport = self.full_viewport;
                return Some((
                    self.handle_devtools_action(DevToolsAction::TriggerFrameCapture, viewport),
                    true,
                ));
            }

            // DevTools 外壳快捷键：PrimaryMod+[ / PrimaryMod+] 切换顶层面板。
            if is_primary_mod
                && !modifiers.shift
                && matches!(key, AppKey::Character('[') | AppKey::Character(']'))
            {
                let panels = self.inspector.devtools().normalized_open_panels();
                let cur_idx = panels.iter().position(|&p| p == active_panel).unwrap_or(0);
                let next_idx = if key == AppKey::Character('[') {
                    (cur_idx + panels.len() - 1) % panels.len()
                } else {
                    (cur_idx + 1) % panels.len()
                };
                let viewport = self.full_viewport;
                return Some((
                    self.handle_devtools_action(
                        DevToolsAction::SelectPanel(panels[next_idx]),
                        viewport,
                    ),
                    true,
                ));
            }

            // PrimaryMod+E：仅 Performance 面板切换录制状态。
            if is_primary_mod
                && !modifiers.shift
                && active_panel == DevToolsPanel::Performance
                && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'e'))
            {
                let viewport = self.full_viewport;
                return Some((
                    self.handle_devtools_action(DevToolsAction::TogglePerfRecording, viewport),
                    true,
                ));
            }

            // PrimaryMod+F：跨平台聚焦当前面板搜索框（兜底未通过命令表触发的情形）。
            if is_primary_mod
                && !modifiers.shift
                && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'f'))
            {
                let viewport = self.full_viewport;
                let maybe_action = match active_panel {
                    DevToolsPanel::Elements => Some(DevToolsAction::FocusSearch(true)),
                    DevToolsPanel::Console => Some(DevToolsAction::FocusConsoleSearch(true)),
                    DevToolsPanel::Vram => Some(DevToolsAction::VramFocusSearch(true)),
                    DevToolsPanel::Frame => Some(DevToolsAction::FrameFocusSearch(true)),
                    DevToolsPanel::Performance => {
                        let msg = unbound_devtools::DevToolsStrings::for_locale(
                            self.inspector.devtools().locale,
                        )
                        .perf_find_unavailable
                        .to_owned();
                        Some(DevToolsAction::FrameShowToast(msg))
                    }
                };
                if let Some(action) = maybe_action {
                    return Some((self.handle_devtools_action(action, viewport), true));
                }
            }

            // PrimaryMod+L：仅 Console 面板清空日志（兜底未通过命令表触发的情形）。
            if is_primary_mod
                && !modifiers.shift
                && active_panel == DevToolsPanel::Console
                && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'l'))
            {
                let viewport = self.full_viewport;
                return Some((
                    self.handle_devtools_action(DevToolsAction::ClearConsole, viewport),
                    true,
                ));
            }

            // PrimaryMod+R：仅限 DevTools 聚焦且当前面板支持刷新（VRAM / Performance）时触发。
            if is_primary_mod
                && !modifiers.shift
                && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'r'))
            {
                let viewport = self.full_viewport;
                match active_panel {
                    DevToolsPanel::Vram => {
                        return Some((
                            self.handle_devtools_action(
                                DevToolsAction::VramRefreshSnapshot,
                                viewport,
                            ),
                            true,
                        ));
                    }
                    DevToolsPanel::Performance => {
                        return Some((
                            self.handle_devtools_action(
                                DevToolsAction::RefreshTlsfTopology,
                                viewport,
                            ),
                            true,
                        ));
                    }
                    DevToolsPanel::Elements | DevToolsPanel::Console | DevToolsPanel::Frame => {}
                }
            }
        }

        // ── 第 5 级与第 6 级（Step 5 Escape 兜底）：先退出 Pick Mode / 取消拖拽 / 清除 Frame 锁定像素 / 关闭 VRAM 预览，再兜底退出 3D 爆炸视图 ──
        if pressed && key == AppKey::Escape && devtools_owns_escape {
            if self.inspector.devtools().pick_mode.is_active() {
                self.inspector.devtools_mut().pick_mode = DevToolsPickMode::Off;
                let _ = self.inspector.clear_pick();
                let _ = self.inspector.set_hovered_pick_pixel(None);
                return Some((self.mark_devtools_paint(), true));
            }
            if self.inspector.devtools().resizing
                || self.inspector.is_dragging_splitter()
                || self.inspector.is_dragging_scrollbar()
                || self.inspector.is_dragging_frame_control()
            {
                self.inspector.cancel_drags();
                return Some((self.mark_devtools_paint(), true));
            }
            if active_panel == DevToolsPanel::Frame
                && self.inspector.devtools().frame.selected_pixel.is_some()
            {
                let viewport = self.full_viewport;
                return Some((
                    self.handle_devtools_action(DevToolsAction::FrameClearPixel, viewport),
                    true,
                ));
            }
            // BG-09: Escape 优先清除 VRAM 预览选中态，退回列表态并保留滚动位置。
            if active_panel == DevToolsPanel::Vram
                && self.inspector.devtools().vram.selection.is_some()
            {
                let viewport = self.full_viewport;
                return Some((
                    self.handle_devtools_action(DevToolsAction::VramClearSelection, viewport),
                    true,
                ));
            }
            if self.exploded_view.is_active() {
                self.set_exploded_view_enabled(false);
                return Some((DirtyFlags::LAYOUT | DirtyFlags::PAINT, true));
            }
        }

        None
    }

    /// 在给定 DevTools 上下文栈下通过统一 `ShortcutEngine` 匹配按压命令。
    pub(crate) fn match_devtools_shortcut_commands(
        &mut self,
        key: AppKey,
        modifiers: Modifiers,
        contexts: &[&str],
    ) -> Vec<unbound_input::CommandId> {
        let input_chord = unbound_input::InputChord::from(key.chord(modifiers));
        self.shortcut_engine
            .process(
                unbound_input::ShortcutInputEvent::Press {
                    chord: input_chord,
                    position: self.ctx.pointer,
                    now: self.time,
                },
                contexts,
            )
            .into_iter()
            .map(|m| m.action)
            .collect()
    }

    /// 处理聚焦于 DevTools 5 个搜索/过滤文本框之一时的编辑与提交键位（BG-02 已将 Frame 搜索框纳入统一 TextEditState）。
    fn handle_devtools_text_input_key(
        &mut self,
        text_fid: FocusId,
        key: AppKey,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        let is_primary_mod = modifiers.ctrl || modifiers.meta;
        let matched = self.match_devtools_shortcut_commands(
            key,
            modifiers,
            &[
                unbound_input::commands::builtin_contexts::DEVTOOLS,
                unbound_input::commands::builtin_contexts::TEXT_INPUT,
            ],
        );

        let desc = TextInputDesc::new(Rect::ZERO);

        // 第 4 级 Esc：有文本先清空（保持焦点在搜索框），空文本再失焦退回当前面板主容器。
        if key == AppKey::Escape && !modifiers.ctrl && !modifiers.alt && !modifiers.meta {
            let has_text = self
                .inspector
                .devtools()
                .search_edit_for_focus(text_fid)
                .is_some_and(|edit| !edit.text().is_empty());
            if has_text {
                if let Some(edit) = self
                    .inspector
                    .devtools_mut()
                    .search_edit_mut_for_focus(text_fid)
                {
                    edit.set_text("");
                }
                self.sync_devtools_search_side_effects(text_fid);
                return Some(self.mark_devtools_paint());
            }
            self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
            return Some(self.mark_devtools_paint());
        }

        // Enter：Elements 搜索框有查询词时在匹配项间跳转，其余场景失焦退回面板主容器。
        if key == AppKey::Enter && !modifiers.ctrl && !modifiers.alt && !modifiers.meta {
            if text_fid == DEVTOOLS_SEARCH_FOCUS_ID {
                let has_query = !self.inspector.devtools().search_query().trim().is_empty();
                if has_query {
                    if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                        if modifiers.shift {
                            let _ = self.inspector.devtools_mut().search_prev_match(&snapshot);
                        } else {
                            let _ = self.inspector.devtools_mut().search_next_match(&snapshot);
                        }
                    }
                    return Some(self.mark_devtools_paint());
                }
            }
            self.set_devtools_focus(Some(DEVTOOLS_PANEL_FOCUS_ID), FocusCause::Keyboard);
            return Some(self.mark_devtools_paint());
        }

        // 剪贴板粘贴（TEXT_PASTE 统一命令）。
        if matched
            .iter()
            .any(|id| id.as_str() == unbound_input::builtin_commands::TEXT_PASTE)
        {
            if let Some(clip) = self.ctx.clipboard_get() {
                let filtered: String = clip.chars().filter(|c| !c.is_control()).collect();
                if !filtered.is_empty() {
                    let changed = self
                        .inspector
                        .devtools_mut()
                        .search_edit_mut_for_focus(text_fid)
                        .is_some_and(|edit| {
                            reduce_text_input(&desc, edit, &TextInputEvent::Paste(filtered)).changed
                        });
                    if changed {
                        self.sync_devtools_search_side_effects(text_fid);
                        return Some(self.mark_devtools_paint());
                    }
                }
            }
            return Some(DirtyFlags::NONE);
        }

        // 标准无头 TextEditState 键盘编辑映射（光标移动、选区、按词编辑、全选、复制/剪切、撤销/重做）。
        let text_event = match key {
            AppKey::Backspace if !modifiers.alt => {
                if is_primary_mod {
                    Some(TextInputEvent::DeleteWordBack)
                } else {
                    Some(TextInputEvent::Backspace)
                }
            }
            AppKey::Delete if !modifiers.alt => {
                if is_primary_mod {
                    Some(TextInputEvent::DeleteWordForward)
                } else {
                    Some(TextInputEvent::Delete)
                }
            }
            AppKey::Left if !modifiers.alt => {
                if is_primary_mod {
                    Some(TextInputEvent::MoveWordLeft {
                        extend: modifiers.shift,
                    })
                } else {
                    Some(TextInputEvent::MoveLeft {
                        extend: modifiers.shift,
                    })
                }
            }
            AppKey::Right if !modifiers.alt => {
                if is_primary_mod {
                    Some(TextInputEvent::MoveWordRight {
                        extend: modifiers.shift,
                    })
                } else {
                    Some(TextInputEvent::MoveRight {
                        extend: modifiers.shift,
                    })
                }
            }
            AppKey::Home if !modifiers.alt && !is_primary_mod => Some(TextInputEvent::Home {
                extend: modifiers.shift,
            }),
            AppKey::End if !modifiers.alt && !is_primary_mod => Some(TextInputEvent::End {
                extend: modifiers.shift,
            }),
            _ => matched
                .iter()
                .find_map(|id| TextInputEvent::from_command(id, None))
                .or_else(|| {
                    if is_primary_mod
                        && modifiers.shift
                        && matches!(key, AppKey::Character(c) if c.eq_ignore_ascii_case(&'z'))
                    {
                        Some(TextInputEvent::Redo)
                    } else {
                        None
                    }
                }),
        }?;

        let prev_text_len = self
            .inspector
            .devtools()
            .search_edit_for_focus(text_fid)
            .map(|e| e.text().len());
        let outcome = self
            .inspector
            .devtools_mut()
            .search_edit_mut_for_focus(text_fid)
            .map(|edit| reduce_text_input(&desc, edit, &text_event))?;

        if let Some(copied) = outcome.copied {
            self.ctx.clipboard_set(&copied);
        }
        if let Some(cut) = outcome.cut {
            self.ctx.clipboard_set(&cut);
        }

        let text_mutated = matches!(
            text_event,
            TextInputEvent::Backspace
                | TextInputEvent::Delete
                | TextInputEvent::DeleteWordBack
                | TextInputEvent::DeleteWordForward
                | TextInputEvent::Cut
                | TextInputEvent::Undo
                | TextInputEvent::Redo
        ) && (outcome.changed
            || self
                .inspector
                .devtools()
                .search_edit_for_focus(text_fid)
                .map(|e| e.text().len())
                != prev_text_len);

        if text_mutated {
            self.sync_devtools_search_side_effects(text_fid);
        }
        if outcome.changed {
            Some(self.mark_devtools_paint())
        } else {
            Some(DirtyFlags::NONE)
        }
    }

    /// `Space`/`Enter` 激活当前聚焦的 DevTools 控件（子 Tab、伪状态、筛选芯片与工具栏按钮）。
    fn activate_devtools_focused_control(
        &mut self,
        focused_id: FocusId,
        active_panel: DevToolsPanel,
    ) -> Option<DirtyFlags> {
        let viewport = self.full_viewport;
        if focused_id == DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID
            && active_panel == DevToolsPanel::Elements
        {
            return Some(self.handle_devtools_action(DevToolsAction::ToggleBoxModel, viewport));
        }
        let target = decode_devtools_key(focused_id.raw())?;
        let action = match (active_panel, target) {
            (_, DevToolsHitTarget::PanelTab(panel)) => Some(DevToolsAction::SelectPanel(panel)),
            (_, DevToolsHitTarget::PanelTabClose(panel)) => Some(DevToolsAction::ClosePanel(panel)),
            (_, DevToolsHitTarget::PanelAddButton) => Some(DevToolsAction::TogglePanelAddMenu),
            (_, DevToolsHitTarget::PanelAddMenuItem(panel)) => {
                Some(DevToolsAction::TogglePanelVisible(panel))
            }
            (DevToolsPanel::Elements, DevToolsHitTarget::Tab(tab)) => {
                Some(DevToolsAction::SelectTab(tab))
            }
            (DevToolsPanel::Elements, DevToolsHitTarget::ForceStateToggleButton) => {
                Some(DevToolsAction::ToggleForceStateBar)
            }
            (DevToolsPanel::Elements, DevToolsHitTarget::ForcedPseudoStateCheckbox(kind)) => {
                let node_key = self.inspector.devtools().selected_key?;
                Some(DevToolsAction::ToggleForcedPseudoState(node_key, kind))
            }
            (DevToolsPanel::Elements, DevToolsHitTarget::EventFilterChip(filter)) => {
                Some(DevToolsAction::SetEventFilter(filter))
            }
            (DevToolsPanel::Elements, DevToolsHitTarget::EventsPauseButton) => {
                Some(DevToolsAction::ToggleEventsPaused)
            }
            (DevToolsPanel::Elements, DevToolsHitTarget::EventsClearButton) => {
                Some(DevToolsAction::ClearEvents)
            }
            (DevToolsPanel::Performance, DevToolsHitTarget::PerfSubViewTab(view)) => {
                Some(DevToolsAction::SelectPerfSubView(view))
            }
            (DevToolsPanel::Performance, DevToolsHitTarget::PerfRecordButton) => {
                Some(DevToolsAction::TogglePerfRecording)
            }
            (DevToolsPanel::Performance, DevToolsHitTarget::PerfCaptureFrameButton) => {
                Some(DevToolsAction::TriggerFrameCapture)
            }
            (DevToolsPanel::Performance, DevToolsHitTarget::PerfRefreshTlsfButton) => {
                Some(DevToolsAction::RefreshTlsfTopology)
            }
            (DevToolsPanel::Performance, DevToolsHitTarget::PerfOpenVramInspectorButton) => {
                Some(DevToolsAction::OpenVramInspector {
                    focus_category: None,
                    focus_resource_id: None,
                })
            }
            (DevToolsPanel::Console, DevToolsHitTarget::ConsoleLevelChip(level)) => {
                Some(DevToolsAction::ToggleConsoleLevel(level))
            }
            (DevToolsPanel::Console, DevToolsHitTarget::ConsoleSourceChip(filter)) => {
                Some(DevToolsAction::SetConsoleSourceFilter(filter))
            }
            (DevToolsPanel::Console, DevToolsHitTarget::ConsoleClearButton) => {
                Some(DevToolsAction::ClearConsole)
            }
            (DevToolsPanel::Console, DevToolsHitTarget::ConsoleFollowTailButton) => {
                Some(DevToolsAction::ToggleConsoleFollowTail)
            }
            (DevToolsPanel::Console, DevToolsHitTarget::ConsoleWrapButton) => {
                Some(DevToolsAction::ToggleConsoleWrap)
            }
            (DevToolsPanel::Console, DevToolsHitTarget::ConsoleTimestampsButton) => {
                Some(DevToolsAction::ToggleConsoleTimestamps)
            }
            (DevToolsPanel::Console, DevToolsHitTarget::ConsoleCopyAllButton) => {
                Some(DevToolsAction::CopyConsoleAll)
            }
            _ => None,
        }?;
        Some(self.handle_devtools_action(action, viewport))
    }

    /// 键盘 `Shift+F10` / `ContextMenu` 呼出当前激活面板的右键上下文菜单（接入 `DevToolsOverlaySession`）。
    fn open_active_panel_context_menu_via_keyboard(
        &mut self,
        active_panel: DevToolsPanel,
    ) -> Option<DirtyFlags> {
        let layout =
            unbound_devtools::compute_panel_layout(self.inspector.devtools(), self.full_viewport);
        let anchor = Vec2::new(
            layout.panel_rect.origin.x + 24.0,
            layout.panel_rect.origin.y + 72.0,
        );
        match active_panel {
            DevToolsPanel::Elements => {
                let snapshot = self.inspector.last_snapshot()?.clone();
                let sel_key = self
                    .inspector
                    .devtools()
                    .selected_key
                    .or_else(|| snapshot.nodes.first().map(|n| n.key))?;
                let node_idx = snapshot.nodes.iter().position(|n| n.key == sel_key)?;
                let has_source_loc = snapshot
                    .selected
                    .as_ref()
                    .is_some_and(|d| d.key == sel_key && !d.source_loc.trim().is_empty())
                    || self
                        .inspector
                        .node_source_loc(&self.world, sel_key)
                        .is_some();
                let has_capture = !self.render_captures.is_empty();
                let dt = self.inspector.devtools_mut();
                dt.open_tree_context_menu_with_source(&snapshot, node_idx, anchor, has_source_loc);
                if !has_capture {
                    for item in &mut dt.context_menu.items {
                        if item.action == unbound_devtools::DevToolsContextAction::LocateInFrame {
                            item.enabled = false;
                        }
                    }
                }
                self.sync_devtools_overlay_session();
                Some(self.mark_devtools_paint())
            }
            DevToolsPanel::Performance => {
                let is_recording = self.performance.is_recording();
                let has_jump_element = self.perf_selected_primitive_node_key().is_some();
                self.inspector.devtools_mut().open_performance_context_menu(
                    anchor,
                    is_recording,
                    has_jump_element,
                );
                self.sync_devtools_overlay_session();
                Some(self.mark_devtools_paint())
            }
            DevToolsPanel::Console => {
                let has_selection = self.inspector.devtools().console_has_selection();
                let focus_seq = self.inspector.devtools().console_selection_focus_seq;
                self.inspector.devtools_mut().open_console_context_menu(
                    focus_seq,
                    anchor,
                    has_selection,
                );
                self.sync_devtools_overlay_session();
                Some(self.mark_devtools_paint())
            }
            DevToolsPanel::Vram | DevToolsPanel::Frame => None,
        }
    }

    /// Elements 面板专属方向键、`Home`/`End`/`PageUp`/`PageDown`、`H` 键隐藏与事件列表导航（严格仅在 `Elements` 面板激活时调用）。
    fn handle_elements_panel_nav_key(
        &mut self,
        focus_target: Option<FocusId>,
        key: AppKey,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        // 1. Events & Health 事件列表容器级单焦点键盘导航。
        if focus_target == Some(DEVTOOLS_ELEMENTS_EVENTS_LIST_FOCUS_ID)
            && self.inspector.devtools().active_tab
                == unbound_devtools::DevToolsTab::EventsAndHealth
        {
            let snapshot = self.inspector.last_snapshot()?.clone();
            let filter = self.inspector.devtools().event_filter;
            let filtered_indices: Vec<usize> = snapshot
                .event_trace
                .iter()
                .enumerate()
                .filter(|(_, ev)| filter.matches_event_kind(&ev.event_kind))
                .map(|(i, _)| i)
                .collect();
            if filtered_indices.is_empty() {
                return None;
            }
            let cur_pos = self
                .inspector
                .devtools()
                .selected_event_index
                .and_then(|orig| filtered_indices.iter().position(|&i| i == orig));
            match key {
                AppKey::Up | AppKey::Down | AppKey::Home | AppKey::End if !modifiers.shift => {
                    let next_pos = match key {
                        AppKey::Up => cur_pos.map_or(0, |p| p.saturating_sub(1)),
                        AppKey::Down => {
                            cur_pos.map_or(0, |p| (p + 1).min(filtered_indices.len() - 1))
                        }
                        AppKey::Home => 0,
                        AppKey::End => filtered_indices.len() - 1,
                        _ => 0,
                    };
                    let orig_idx = filtered_indices[next_pos];
                    self.inspector.devtools_mut().selected_event_index = Some(orig_idx);
                    self.set_devtools_active_descendant(
                        DEVTOOLS_ELEMENTS_EVENTS_LIST_FOCUS_ID,
                        FocusId::new(devtools_event_row_key(orig_idx)),
                    );
                    return Some(self.mark_devtools_paint());
                }
                AppKey::Space | AppKey::Enter if !modifiers.shift => {
                    let orig_idx = self
                        .inspector
                        .devtools()
                        .selected_event_index
                        .filter(|orig| filtered_indices.contains(orig))
                        .unwrap_or(filtered_indices[0]);
                    self.inspector.devtools_mut().selected_event_index = Some(orig_idx);
                    let viewport = self.full_viewport;
                    return Some(self.handle_devtools_action(
                        DevToolsAction::ToggleEventExpanded(orig_idx),
                        viewport,
                    ));
                }
                _ => {}
            }
        }

        // 2. Elements 节点树容器级导航（方向键 + Home/End/PageUp/PageDown + BringIntoView + ActiveDescendant）。
        let layout =
            unbound_devtools::compute_panel_layout(self.inspector.devtools(), self.full_viewport);
        let page_rows = ((layout.tree_rect.size.y / unbound_devtools::DEVTOOLS_TREE_ROW_HEIGHT)
            .floor() as usize)
            .max(1);
        match key {
            AppKey::Up
            | AppKey::Down
            | AppKey::Left
            | AppKey::Right
            | AppKey::Home
            | AppKey::End
            | AppKey::PageUp
            | AppKey::PageDown
                if !modifiers.shift =>
            {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    let dt = self.inspector.devtools_mut();
                    let _ = match key {
                        AppKey::Up => dt.navigate_tree_up(&snapshot),
                        AppKey::Down => dt.navigate_tree_down(&snapshot),
                        AppKey::Left => dt.navigate_tree_left(&snapshot),
                        AppKey::Right => dt.navigate_tree_right(&snapshot),
                        AppKey::Home => dt.navigate_tree_home(&snapshot),
                        AppKey::End => dt.navigate_tree_end(&snapshot),
                        AppKey::PageUp => dt.navigate_tree_page_up(&snapshot, page_rows),
                        AppKey::PageDown => dt.navigate_tree_page_down(&snapshot, page_rows),
                        _ => false,
                    };
                    dt.ensure_selected_tree_visible(&snapshot, layout.tree_rect.size.y);
                    if let Some(sel_key) = dt.selected_key
                        && let Some(node_idx) = snapshot.nodes.iter().position(|n| n.key == sel_key)
                    {
                        self.set_devtools_active_descendant(
                            DEVTOOLS_ELEMENTS_TREE_FOCUS_ID,
                            FocusId::new(devtools_tree_row_key(node_idx)),
                        );
                    }
                    return Some(self.mark_devtools_paint());
                }
            }
            AppKey::Character(c) if c.eq_ignore_ascii_case(&'h') => {
                if self.inspector.devtools_mut().toggle_hide_selected() {
                    return Some(self.mark_devtools_paint());
                }
            }
            AppKey::Enter if !self.inspector.devtools().search_query().trim().is_empty() => {
                if let Some(snapshot) = self.inspector.last_snapshot().cloned() {
                    if modifiers.shift {
                        let _ = self.inspector.devtools_mut().search_prev_match(&snapshot);
                    } else {
                        let _ = self.inspector.devtools_mut().search_next_match(&snapshot);
                    }
                    return Some(self.mark_devtools_paint());
                }
            }
            _ => {}
        }
        None
    }

    /// Performance 面板专属容器级单焦点键盘导航与 `Enter` 跳转（覆盖 Timeline / MemoryVram / FrameCapture Pass 与图元列表）。
    fn handle_performance_panel_nav_key(
        &mut self,
        key: AppKey,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        if modifiers.shift {
            return None;
        }
        let viewport = self.full_viewport;
        let snapshot_opt = self.inspector.last_snapshot().cloned();
        let fc_opt = snapshot_opt.as_ref().and_then(|s| s.frame_capture.as_ref());

        // 1. Enter 跳转：优先从选中的捕获图元跳至 Elements；否则在 MemoryVram 跳至 VRAM 检查器。
        if key == AppKey::Enter {
            if let Some(node_key) = self.perf_selected_primitive_node_key() {
                return Some(self.handle_devtools_action(
                    DevToolsAction::JumpToElementByKey(node_key),
                    viewport,
                ));
            }
            if let Some(fc) = fc_opt
                && let Some(pass_idx) = self.inspector.devtools().selected_capture_pass
                && let Some(first_prim) = fc
                    .primitives
                    .iter()
                    .find(|p| {
                        fc.passes
                            .get(pass_idx)
                            .is_none_or(|pass| p.layer == pass.layer)
                    })
                    .map(|p| p.index)
            {
                let flags = self.handle_devtools_action(
                    DevToolsAction::SelectCapturedPrimitive(first_prim),
                    viewport,
                );
                self.set_devtools_active_descendant(
                    DEVTOOLS_PERF_LIST_FOCUS_ID,
                    FocusId::new(devtools_capture_primitive_row_key(first_prim)),
                );
                return Some(flags);
            }
            if self.inspector.devtools().active_perf_view == PerformanceSubView::MemoryVram {
                let focus_cat = self
                    .inspector
                    .devtools()
                    .perf_selected_item_index
                    .and_then(|idx| DevToolsVramCategory::ALL.get(idx).copied());
                return Some(self.handle_devtools_action(
                    DevToolsAction::OpenVramInspector {
                        focus_category: focus_cat,
                        focus_resource_id: None,
                    },
                    viewport,
                ));
            }
            return None;
        }

        // 2. 方向键 / Home / End / PageUp / PageDown 容器级单焦点列表导航。
        if !matches!(
            key,
            AppKey::Up
                | AppKey::Down
                | AppKey::Left
                | AppKey::Right
                | AppKey::Home
                | AppKey::End
                | AppKey::PageUp
                | AppKey::PageDown
        ) {
            return None;
        }

        // 若存在捕获帧 Pass / 图元列表，优先在 Pass（Left/Right）与图元（Up/Down/Home/End/PageUp/PageDown）间导航。
        if let Some(fc) = fc_opt {
            if matches!(key, AppKey::Left | AppKey::Right) && !fc.passes.is_empty() {
                let cur_pass = self.inspector.devtools().selected_capture_pass;
                let next_pass = match (key, cur_pass) {
                    (AppKey::Left, Some(p)) => p.saturating_sub(1),
                    (AppKey::Left, None) => 0,
                    (AppKey::Right, Some(p)) => (p + 1).min(fc.passes.len() - 1),
                    (AppKey::Right, None) => 0,
                    _ => 0,
                };
                self.inspector.devtools_mut().selected_capture_pass = Some(next_pass);
                self.inspector.devtools_mut().selected_capture_primitive = None;
                self.set_devtools_active_descendant(
                    DEVTOOLS_PERF_LIST_FOCUS_ID,
                    FocusId::new(devtools_capture_pass_row_key(next_pass)),
                );
                return Some(self.mark_devtools_paint());
            }
            let selected_pass = self.inspector.devtools().selected_capture_pass;
            let prim_indices: Vec<u32> = fc
                .primitives
                .iter()
                .filter(|p| {
                    selected_pass
                        .and_then(|idx| fc.passes.get(idx))
                        .is_none_or(|pass| p.layer == pass.layer)
                })
                .map(|p| p.index)
                .collect();
            if !prim_indices.is_empty() {
                let cur_pos = self
                    .inspector
                    .devtools()
                    .selected_capture_primitive
                    .and_then(|idx| prim_indices.iter().position(|&p| p == idx));
                let next_pos = match key {
                    AppKey::Up => cur_pos.map_or(0, |p| p.saturating_sub(1)),
                    AppKey::Down => cur_pos.map_or(0, |p| (p + 1).min(prim_indices.len() - 1)),
                    AppKey::PageUp => cur_pos.map_or(0, |p| p.saturating_sub(8)),
                    AppKey::PageDown => cur_pos.map_or(0, |p| (p + 8).min(prim_indices.len() - 1)),
                    AppKey::Home => 0,
                    AppKey::End => prim_indices.len() - 1,
                    _ => cur_pos.unwrap_or(0),
                };
                let prim_idx = prim_indices[next_pos];
                self.inspector.devtools_mut().selected_capture_primitive = Some(prim_idx);
                self.set_devtools_active_descendant(
                    DEVTOOLS_PERF_LIST_FOCUS_ID,
                    FocusId::new(devtools_capture_primitive_row_key(prim_idx)),
                );
                return Some(self.mark_devtools_paint());
            }
        }

        // 无 frame_capture 时，针对 Timeline / MemoryVram 列表条目移动逻辑游标并同步 BringIntoView + ActiveDescendant。
        let item_count = match self.inspector.devtools().active_perf_view {
            PerformanceSubView::Timeline => 6usize,
            PerformanceSubView::MemoryVram => DevToolsVramCategory::ALL.len(),
        };
        if item_count == 0 {
            return None;
        }
        let cur = self.inspector.devtools().perf_selected_item_index;
        let next = match key {
            AppKey::Up => cur.map_or(0, |i| i.saturating_sub(1)),
            AppKey::Down => cur.map_or(0, |i| (i + 1).min(item_count - 1)),
            AppKey::PageUp => cur.map_or(0, |i| i.saturating_sub(4)),
            AppKey::PageDown => cur.map_or(0, |i| (i + 4).min(item_count - 1)),
            AppKey::Home => 0,
            AppKey::End => item_count - 1,
            _ => return None,
        };
        let dt = self.inspector.devtools_mut();
        dt.perf_selected_item_index = Some(next);
        dt.perf_scroll_y = (next as f32 * 36.0).max(0.0);
        self.set_devtools_active_descendant(
            DEVTOOLS_PERF_LIST_FOCUS_ID,
            FocusId::new(devtools_capture_pass_row_key(next)),
        );
        Some(self.mark_devtools_paint())
    }

    /// Console 面板专属键盘行光标导航（`ActiveDescendant` + `BringIntoView`，严格仅在 `Console` 面板激活时调用）。
    fn handle_console_panel_nav_key(
        &mut self,
        key: AppKey,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        if !matches!(
            key,
            AppKey::Up
                | AppKey::Down
                | AppKey::PageUp
                | AppKey::PageDown
                | AppKey::Home
                | AppKey::End
        ) {
            return None;
        }
        let layout =
            unbound_devtools::compute_panel_layout(self.inspector.devtools(), self.full_viewport);
        let entries = crate::console_capture::ConsoleLogStore::global().snapshot_entries();
        let filtered_seqs: Vec<u64> = {
            let dt = self.inspector.devtools();
            let query_lower = dt.console_search_query_lower();
            entries
                .iter()
                .filter(|e| dt.console_matches_entry_with_query(e.as_ref(), query_lower.as_deref()))
                .map(|e| e.seq)
                .collect()
        };
        if filtered_seqs.is_empty() {
            return Some(DirtyFlags::NONE);
        }

        let page_rows = ((layout.detail_rect.size.y / unbound_devtools::CONSOLE_ROW_HEIGHT).floor()
            as usize)
            .max(1);
        let cur_idx = self
            .inspector
            .devtools()
            .console_selection_focus_seq
            .and_then(|seq| filtered_seqs.iter().position(|&s| s == seq));
        let next_idx = match key {
            AppKey::Up => cur_idx.map_or(filtered_seqs.len() - 1, |i| i.saturating_sub(1)),
            AppKey::Down => cur_idx.map_or(0, |i| (i + 1).min(filtered_seqs.len() - 1)),
            AppKey::PageUp => cur_idx.map_or(0, |i| i.saturating_sub(page_rows)),
            AppKey::PageDown => cur_idx.map_or(0, |i| (i + page_rows).min(filtered_seqs.len() - 1)),
            AppKey::Home => 0,
            AppKey::End => filtered_seqs.len() - 1,
            _ => return None,
        };
        let next_seq = filtered_seqs[next_idx];

        let content_h = unbound_devtools::compute_console_content_height(
            &entries,
            self.inspector.devtools(),
            layout.detail_rect.size.x,
        );
        let max_scroll = (content_h - layout.detail_rect.size.y).max(0.0);

        {
            let dt = self.inspector.devtools_mut();
            dt.console_selected_seqs.clear();
            if modifiers.shift {
                if dt.console_selection_anchor_seq.is_none() {
                    dt.console_selection_anchor_seq = Some(next_seq);
                }
                dt.console_selection_focus_seq = Some(next_seq);
            } else {
                dt.console_selection_anchor_seq = Some(next_seq);
                dt.console_selection_focus_seq = Some(next_seq);
            }
            dt.console_search_focused = false;
            dt.panel_has_focus = true;

            // BringIntoView：将当前行光标滚动至可见视口，并在到达末行时恢复跟随底部。
            let row_top = next_idx as f32 * unbound_devtools::CONSOLE_ROW_HEIGHT;
            let row_bottom = row_top + unbound_devtools::CONSOLE_ROW_HEIGHT;
            let cur_y = if dt.console_follow_tail {
                max_scroll
            } else {
                dt.console_scroll.offset().y
            };
            let next_y = if next_idx + 1 == filtered_seqs.len() && key == AppKey::End {
                max_scroll
            } else if row_top < cur_y {
                row_top
            } else if row_bottom > cur_y + layout.detail_rect.size.y {
                row_bottom - layout.detail_rect.size.y
            } else {
                cur_y
            }
            .clamp(0.0, max_scroll);
            dt.console_follow_tail =
                next_idx + 1 == filtered_seqs.len() && (max_scroll - next_y) <= 4.0;
            dt.console_scroll
                .set_offset_unclamped(Vec2::new(0.0, next_y));
        }

        self.set_devtools_active_descendant(
            DEVTOOLS_CONSOLE_LIST_FOCUS_ID,
            FocusId::new(devtools_console_row_key(next_idx)),
        );
        Some(self.mark_devtools_paint())
    }

    /// 读取当前 DevTools 宿主或独立窗的最新修饰键快照。
    pub(crate) fn devtools_active_modifiers(&self) -> Modifiers {
        if self.inspector.devtools().dock.is_docked() {
            self.ctx.modifiers
        } else {
            self.devtools_undocked_modifiers
        }
    }

    /// 返回当前 DevTools 承载表面的有效视口尺寸（停靠态为宿主视口，独立窗为最近布局尺寸）。
    pub(crate) fn devtools_effective_viewport(&self) -> Vec2 {
        if self.inspector.devtools().dock.is_docked() {
            self.full_viewport
        } else {
            self.devtools_undocked_viewport
                .filter(|vp| vp.x > 1.0 && vp.y > 1.0)
                .unwrap_or(self.full_viewport)
        }
    }

    /// 解析当前 VRAM 面板的可见行序列（依赖 `inspector.last_snapshot()`）。
    fn vram_visible_rows_snapshot(&self) -> Vec<VramVisibleRowKind> {
        self.inspector
            .last_snapshot()
            .map(|snap| resolve_vram_visible_rows(snap, self.inspector.devtools()))
            .unwrap_or_default()
    }

    /// 将 `VramVisibleRowKind` 转换为可选中/可聚焦项 `VramSelection`。
    ///
    /// `EmptyCategory` 为不可选占位提示行返回 `None`；`UncapPage` 可被键盘焦点停靠并由
    /// `Enter`/`Space` 触发全部子项展开。
    fn vram_row_kind_to_selection(kind: VramVisibleRowKind) -> Option<VramSelection> {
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
    }

    /// 查找可见行序列中首个可聚焦/可选行的下标（自动跳过 `EmptyCategory` 占位行）。
    fn first_vram_selectable_row_idx(rows: &[VramVisibleRowKind]) -> Option<usize> {
        rows.iter()
            .position(|row| Self::vram_row_kind_to_selection(*row).is_some())
    }

    /// 按方向键/`Home`/`End`/`PageUp`/`PageDown` 在可见行中步进，自动跳过不可选的 `EmptyCategory` 占位行。
    fn step_vram_selectable_row(
        rows: &[VramVisibleRowKind],
        cur_idx: usize,
        key: AppKey,
        page_step: usize,
    ) -> Option<usize> {
        let is_selectable = |idx: usize| {
            rows.get(idx)
                .copied()
                .and_then(Self::vram_row_kind_to_selection)
                .is_some()
        };
        let last_idx = rows.len().checked_sub(1)?;
        let cur = cur_idx.min(last_idx);
        match key {
            AppKey::Down => ((cur + 1)..rows.len())
                .find(|&i| is_selectable(i))
                .or_else(|| is_selectable(cur).then_some(cur)),
            AppKey::Up => (0..cur)
                .rev()
                .find(|&i| is_selectable(i))
                .or_else(|| is_selectable(cur).then_some(cur)),
            AppKey::Home => (0..rows.len()).find(|&i| is_selectable(i)),
            AppKey::End => (0..rows.len()).rev().find(|&i| is_selectable(i)),
            AppKey::PageDown => {
                let raw = (cur + page_step).min(last_idx);
                if is_selectable(raw) {
                    Some(raw)
                } else {
                    ((raw + 1)..rows.len())
                        .find(|&i| is_selectable(i))
                        .or_else(|| ((cur + 1)..raw).rev().find(|&i| is_selectable(i)))
                        .or_else(|| is_selectable(cur).then_some(cur))
                }
            }
            AppKey::PageUp => {
                let raw = cur.saturating_sub(page_step);
                if is_selectable(raw) {
                    Some(raw)
                } else {
                    (0..raw)
                        .rev()
                        .find(|&i| is_selectable(i))
                        .or_else(|| ((raw + 1)..cur).find(|&i| is_selectable(i)))
                        .or_else(|| is_selectable(cur).then_some(cur))
                }
            }
            _ => is_selectable(cur).then_some(cur),
        }
    }

    /// 在可见行序列中查找与当前 `selection` 匹配的下标。
    fn find_vram_selected_row_idx(
        rows: &[VramVisibleRowKind],
        selection: Option<VramSelection>,
    ) -> Option<usize> {
        let sel = selection?;
        rows.iter()
            .position(|row| Self::vram_row_kind_to_selection(*row) == Some(sel))
    }

    /// 判断指定资源在当前快照中是否可导出 PNG（具有预览纹理句柄）。
    fn vram_resource_can_export_png(&self, resource_id: Option<u64>) -> bool {
        let Some(id) = resource_id else {
            return false;
        };
        self.inspector
            .last_snapshot()
            .and_then(|snap| snap.vram_inventory.as_ref())
            .and_then(|inv| inv.resources.iter().find(|r| r.id == id))
            .is_some_and(|r| r.previewable)
    }

    /// 将 VRAM 左侧资源树/列表容器的 `ActiveDescendant` 同步至当前活动焦点管理器。
    pub(crate) fn sync_vram_active_descendant(&mut self) {
        let is_docked = self.inspector.devtools().dock.is_docked();
        let active_is_vram_list = self.inspector.enabled()
            && self.inspector.devtools().active_panel == DevToolsPanel::Vram
            && self.devtools_focus_target() == Some(DEVTOOLS_VRAM_LIST_FOCUS_ID);

        let target_descendant = if active_is_vram_list {
            let rows = self.vram_visible_rows_snapshot();
            let row_idx =
                Self::find_vram_selected_row_idx(&rows, self.inspector.devtools().vram.selection)
                    .or_else(|| Self::first_vram_selectable_row_idx(&rows));
            row_idx.map(|idx| FocusId::new(devtools_vram_row_key(idx)))
        } else {
            None
        };

        if is_docked {
            if let Some(desc) = target_descendant {
                let _ = self
                    .focus
                    .set_active_descendant(DEVTOOLS_VRAM_LIST_FOCUS_ID, desc);
            } else {
                let _ = self
                    .focus
                    .clear_active_descendant_for(DEVTOOLS_VRAM_LIST_FOCUS_ID);
            }
        } else if let Some(desc) = target_descendant {
            let _ = self
                .devtools_undocked_focus
                .set_active_descendant(DEVTOOLS_VRAM_LIST_FOCUS_ID, desc);
        } else {
            let _ = self
                .devtools_undocked_focus
                .clear_active_descendant_for(DEVTOOLS_VRAM_LIST_FOCUS_ID);
        }
    }

    /// 布局后 `BringIntoView`：确保 VRAM 资源列表指定可见行完全落入当前滚动视口。
    pub(crate) fn ensure_vram_row_in_view(&mut self, row_idx: usize, total_rows: usize) {
        let viewport_h = self
            .inspector
            .last_scroll_areas()
            .iter()
            .find(|a| a.id == unbound_devtools::devtools_vram_list_scroll_key())
            .map(|a| a.viewport.size.y)
            .filter(|h| *h > 1.0)
            .unwrap_or_else(|| {
                let layout = compute_panel_layout(
                    self.inspector.devtools(),
                    self.devtools_effective_viewport(),
                );
                (layout.panel_rect.size.y - 120.0).max(VRAM_ROW_HEIGHT)
            });
        let content_h = total_rows as f32 * VRAM_ROW_HEIGHT;
        let max_scroll = (content_h - viewport_h).max(0.0);
        let row_top = row_idx as f32 * VRAM_ROW_HEIGHT;
        let row_bottom = row_top + VRAM_ROW_HEIGHT;
        let cur_y = self
            .inspector
            .devtools()
            .vram
            .list_scroll
            .offset()
            .y
            .clamp(0.0, max_scroll);
        let next_y = if row_top < cur_y {
            row_top
        } else if row_bottom > cur_y + viewport_h {
            (row_bottom - viewport_h).clamp(0.0, max_scroll)
        } else {
            cur_y
        };
        let dt = self.inspector.devtools_mut();
        dt.vram.pending_scroll_to_selection = false;
        dt.vram
            .list_scroll
            .set_offset_unclamped(Vec2::new(0.0, next_y.clamp(0.0, max_scroll)));
    }

    /// 统一构建并打开 VRAM 资源行上下文菜单（供指针右键与键盘 `Shift+F10`/`Menu` 共享）。
    fn open_vram_row_context_menu_with_anchor(
        &mut self,
        row_idx: usize,
        kind: VramVisibleRowKind,
        anchor: Vec2,
        focus_cause: Option<FocusCause>,
    ) -> DirtyFlags {
        let is_tree = self.inspector.devtools().vram.view_mode == VramViewMode::Tree;
        let can_expand = is_tree
            && match kind {
                VramVisibleRowKind::Category(_) => true,
                VramVisibleRowKind::Resource(id) => {
                    self.inspector.last_snapshot().is_some_and(|snap| {
                        snap.vram_sub_items.get(&id).is_some_and(|s| !s.is_empty())
                    })
                }
                _ => false,
            };
        let target_res_id = match kind {
            VramVisibleRowKind::Resource(id)
            | VramVisibleRowKind::SubItem {
                resource_id: id, ..
            } => Some(id),
            _ => None,
        };
        let can_export_png = self.vram_resource_can_export_png(target_res_id);
        let has_category = matches!(
            kind,
            VramVisibleRowKind::Category(_)
                | VramVisibleRowKind::Resource(_)
                | VramVisibleRowKind::SubItem { .. }
        );
        if let Some(cause) = focus_cause {
            self.set_devtools_focus(Some(DEVTOOLS_VRAM_LIST_FOCUS_ID), cause);
        }
        if is_tree && let Some(snapshot) = self.inspector.last_snapshot().cloned() {
            self.inspector
                .devtools_mut()
                .open_vram_row_context_menu_with_tree(
                    &snapshot,
                    row_idx,
                    kind,
                    anchor,
                    can_expand,
                    can_export_png,
                    has_category,
                );
        } else {
            self.inspector.devtools_mut().open_vram_row_context_menu(
                row_idx,
                kind,
                anchor,
                can_expand,
                can_export_png,
                has_category,
            );
        }
        self.sync_devtools_overlay_session();
        self.sync_vram_active_descendant();
        self.mark_devtools_paint()
    }

    /// 统一构建并打开 VRAM 纹理预览画布上下文菜单（供指针右键与键盘共享）。
    fn open_vram_preview_context_menu_with_anchor(
        &mut self,
        anchor: Vec2,
        focus_cause: Option<FocusCause>,
    ) -> DirtyFlags {
        let can_export_png = self.vram_resource_can_export_png(self.selected_vram_resource_id());
        if let Some(cause) = focus_cause {
            self.set_devtools_focus(Some(DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID), cause);
        }
        self.inspector
            .devtools_mut()
            .open_vram_preview_context_menu(anchor, can_export_png);
        self.sync_devtools_overlay_session();
        self.mark_devtools_paint()
    }

    /// 统一构建并打开 VRAM 属性卡上下文菜单（供指针右键与键盘共享）。
    fn open_vram_props_context_menu_with_anchor(
        &mut self,
        anchor: Vec2,
        focus_cause: Option<FocusCause>,
    ) -> DirtyFlags {
        let selected_id = self.selected_vram_resource_id();
        let has_selection = self.inspector.devtools().vram.selection.is_some();
        let can_export_png = self.vram_resource_can_export_png(selected_id);
        if let Some(cause) = focus_cause {
            self.set_devtools_focus(Some(DEVTOOLS_VRAM_PROPS_FOCUS_ID), cause);
        }
        self.inspector.devtools_mut().open_vram_props_context_menu(
            anchor,
            has_selection,
            can_export_png,
        );
        self.sync_devtools_overlay_session();
        self.mark_devtools_paint()
    }

    /// 右键唤起 VRAM 资源行上下文菜单并接入 `DevToolsOverlaySession`。
    pub(crate) fn open_vram_row_context_menu_at(
        &mut self,
        row_idx: usize,
        pos: Vec2,
        viewport: Vec2,
    ) -> DirtyFlags {
        let rows = self.vram_visible_rows_snapshot();
        let Some(kind) = rows.get(row_idx).copied() else {
            return DirtyFlags::NONE;
        };
        if let Some(sel) = Self::vram_row_kind_to_selection(kind)
            && !self.inspector.devtools().vram.is_selected(sel)
        {
            self.inspector.devtools_mut().vram.select_single(sel);
            match kind {
                VramVisibleRowKind::Resource(id) => self.maybe_auto_switch_r8_channel(id),
                VramVisibleRowKind::SubItem { resource_id, .. } => {
                    self.maybe_auto_switch_r8_channel(resource_id);
                }
                _ => {}
            }
        }
        let _ = viewport;
        self.open_vram_row_context_menu_with_anchor(row_idx, kind, pos, Some(FocusCause::Pointer))
    }

    /// 右键唤起 VRAM 纹理预览画布上下文菜单并接入 `DevToolsOverlaySession`。
    pub(crate) fn open_vram_preview_context_menu_at(&mut self, pos: Vec2) -> DirtyFlags {
        self.open_vram_preview_context_menu_with_anchor(pos, Some(FocusCause::Pointer))
    }

    /// 右键唤起 VRAM 属性卡上下文菜单并接入 `DevToolsOverlaySession`。
    pub(crate) fn open_vram_props_context_menu_at(&mut self, pos: Vec2) -> DirtyFlags {
        self.open_vram_props_context_menu_with_anchor(pos, Some(FocusCause::Pointer))
    }

    /// 键盘 `Shift+F10` / `Menu` 根据当前聚焦 VRAM 地标唤起对应上下文菜单。
    fn open_vram_context_menu_for_focus(&mut self) -> Option<DirtyFlags> {
        let focus = self.devtools_focus_target()?;
        let viewport = self.devtools_effective_viewport();
        let layout = compute_panel_layout(self.inspector.devtools(), viewport);
        if focus == DEVTOOLS_VRAM_LIST_FOCUS_ID {
            let rows = self.vram_visible_rows_snapshot();
            let row_idx =
                Self::find_vram_selected_row_idx(&rows, self.inspector.devtools().vram.selection)
                    .or_else(|| Self::first_vram_selectable_row_idx(&rows))?;
            let kind = rows[row_idx];
            let anchor = Vec2::new(
                layout.tree_rect.origin.x + 24.0,
                layout.tree_rect.origin.y + 72.0,
            );
            return Some(self.open_vram_row_context_menu_with_anchor(row_idx, kind, anchor, None));
        }
        if focus == DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID {
            let anchor = Vec2::new(
                layout.detail_rect.origin.x + 24.0,
                layout.detail_rect.origin.y + 48.0,
            );
            return Some(self.open_vram_preview_context_menu_with_anchor(anchor, None));
        }
        if focus == DEVTOOLS_VRAM_PROPS_FOCUS_ID {
            let props_rect = vram_props_area_rect(&layout);
            let anchor = if props_rect.size.x > 1.0 && props_rect.size.y > 1.0 {
                Vec2::new(props_rect.origin.x + 24.0, props_rect.origin.y + 24.0)
            } else {
                Vec2::new(
                    layout.detail_rect.origin.x + 24.0,
                    layout.detail_rect.origin.y + layout.detail_rect.size.y * 0.7,
                )
            };
            return Some(self.open_vram_props_context_menu_with_anchor(anchor, None));
        }
        None
    }

    /// 执行 VRAM 上下文菜单条目动作。
    pub(crate) fn execute_vram_context_action(
        &mut self,
        action: DevToolsContextAction,
        row_kind: Option<VramVisibleRowKind>,
        viewport: Vec2,
    ) {
        match action {
            DevToolsContextAction::VramToggleExpandRow => {
                if let Some(kind) = row_kind {
                    match kind {
                        VramVisibleRowKind::Category(cat) => {
                            let _ = self.handle_devtools_action(
                                DevToolsAction::VramToggleCategoryExpand(cat),
                                viewport,
                            );
                        }
                        VramVisibleRowKind::Resource(id) => {
                            let _ = self.handle_devtools_action(
                                DevToolsAction::VramTogglePageExpand(id),
                                viewport,
                            );
                        }
                        _ => {}
                    }
                }
            }
            DevToolsContextAction::VramFilterByCategory => {
                let target_cat = match row_kind {
                    Some(VramVisibleRowKind::Category(cat)) => Some(cat),
                    Some(VramVisibleRowKind::Resource(id))
                    | Some(VramVisibleRowKind::SubItem {
                        resource_id: id, ..
                    }) => self
                        .inspector
                        .last_snapshot()
                        .and_then(|snap| snap.vram_inventory.as_ref())
                        .and_then(|inv| inv.resources.iter().find(|r| r.id == id))
                        .map(|r| r.category),
                    _ => None,
                };
                if let Some(cat) = target_cat {
                    let _ = self.handle_devtools_action(
                        DevToolsAction::VramToggleCategoryFilter(cat),
                        viewport,
                    );
                }
            }
            DevToolsContextAction::VramCopyResourceName => {
                let strings = DevToolsStrings::for_locale(self.inspector.devtools().locale);
                let text = match row_kind {
                    Some(VramVisibleRowKind::Category(cat)) => {
                        Some(vram_category_label(cat, &strings).to_string())
                    }
                    Some(VramVisibleRowKind::Resource(id)) => self
                        .inspector
                        .last_snapshot()
                        .and_then(|snap| snap.vram_inventory.as_ref())
                        .and_then(|inv| inv.resources.iter().find(|r| r.id == id))
                        .map(|r| format_vram_resource_display_name(r, &strings)),
                    Some(VramVisibleRowKind::SubItem {
                        resource_id,
                        sub_item_index,
                    }) => self
                        .inspector
                        .last_snapshot()
                        .and_then(|snap| snap.vram_sub_items.get(&resource_id))
                        .and_then(|items| items.get(sub_item_index as usize))
                        .map(|s| s.label.clone()),
                    _ => self.selected_vram_resource_id().and_then(|id| {
                        self.inspector
                            .last_snapshot()
                            .and_then(|snap| snap.vram_inventory.as_ref())
                            .and_then(|inv| inv.resources.iter().find(|r| r.id == id))
                            .map(|r| format_vram_resource_display_name(r, &strings))
                    }),
                };
                if let Some(name) = text {
                    self.ctx.clipboard_set(&name);
                    self.inspector.devtools_mut().trigger_copy_feedback();
                }
            }
            DevToolsContextAction::VramCopyPropertiesSummary => {
                self.copy_vram_selected_props_summary();
            }
            DevToolsContextAction::VramCopySummaryMarkdown => {
                let _ = self.handle_devtools_action(
                    DevToolsAction::VramCopySummary(VramExportFormat::Markdown),
                    viewport,
                );
            }
            DevToolsContextAction::VramCopySummaryJson => {
                let _ = self.handle_devtools_action(
                    DevToolsAction::VramCopySummary(VramExportFormat::Json),
                    viewport,
                );
            }
            DevToolsContextAction::VramExportResourcePng => {
                if let Some(id) = self.selected_vram_resource_id() {
                    let _ =
                        self.handle_devtools_action(DevToolsAction::VramExportPng(id), viewport);
                }
            }
            DevToolsContextAction::VramRefreshSnapshot => {
                let _ = self.handle_devtools_action(DevToolsAction::VramRefreshSnapshot, viewport);
            }
            DevToolsContextAction::VramPreviewFit => {
                let _ = self.handle_devtools_action(DevToolsAction::VramPreviewResetFit, viewport);
            }
            DevToolsContextAction::VramPreviewOneToOne => {
                let _ =
                    self.handle_devtools_action(DevToolsAction::VramPreviewSetOneToOne, viewport);
            }
            DevToolsContextAction::VramToggleFreeze => {
                let _ = self.handle_devtools_action(DevToolsAction::VramToggleFreeze, viewport);
            }
            DevToolsContextAction::VramToggleCheckerboard => {
                let _ =
                    self.handle_devtools_action(DevToolsAction::VramToggleCheckerboard, viewport);
            }
            DevToolsContextAction::VramToggleOverlayBounds => {
                let _ =
                    self.handle_devtools_action(DevToolsAction::VramToggleOverlayBounds, viewport);
            }
            _ => {}
        }
        self.sync_vram_active_descendant();
    }

    /// VRAM 面板专属键盘分发（严格按当前聚焦地标路由，零跨面板/零误抢普通按钮 `Space`）。
    fn handle_vram_panel_key(
        &mut self,
        key: AppKey,
        modifiers: Modifiers,
        is_primary_mod: bool,
    ) -> Option<DirtyFlags> {
        let focus = self.devtools_focus_target()?;

        // Shift+F10 / ContextMenu 键盘唤起当前聚焦地标的上下文菜单。
        if InputArbiter::is_context_menu_key(key, modifiers) {
            return self.open_vram_context_menu_for_focus();
        }

        if focus == DEVTOOLS_VRAM_LIST_FOCUS_ID {
            return self.handle_vram_list_key(key, modifiers, is_primary_mod);
        }

        if focus == DEVTOOLS_VRAM_PREVIEW_CANVAS_FOCUS_ID {
            return self.handle_vram_preview_canvas_key(key, modifiers);
        }

        None
    }

    /// VRAM 左侧资源树/列表容器键盘导航（单 `FocusNode` + `ActiveDescendant` + `BringIntoView`）。
    fn handle_vram_list_key(
        &mut self,
        key: AppKey,
        modifiers: Modifiers,
        is_primary_mod: bool,
    ) -> Option<DirtyFlags> {
        let rows = self.vram_visible_rows_snapshot();
        if rows.is_empty() {
            return None;
        }
        let no_ctrl_alt_meta = !modifiers.ctrl && !modifiers.alt && !modifiers.meta;
        let viewport = self.devtools_effective_viewport();
        let cur_idx =
            Self::find_vram_selected_row_idx(&rows, self.inspector.devtools().vram.selection)
                .or_else(|| Self::first_vram_selectable_row_idx(&rows))?;

        // PrimaryMod+Space：离散切换当前行多选（排除 UncapPage 操作行）。
        if is_primary_mod && !modifiers.shift && key == AppKey::Space {
            if let Some(sel) = Self::vram_row_kind_to_selection(rows[cur_idx])
                && !matches!(sel, VramSelection::UncapPage(_))
            {
                self.inspector
                    .devtools_mut()
                    .vram
                    .toggle_multi_selection(sel);
                self.sync_vram_active_descendant();
                return Some(self.mark_devtools_paint());
            }
            return Some(DirtyFlags::NONE);
        }

        // 方向键 / Home / End / PageUp / PageDown（自动跳过 EmptyCategory，支持停靠 UncapPage 与 Shift 连续多选）。
        if no_ctrl_alt_meta
            && matches!(
                key,
                AppKey::Up
                    | AppKey::Down
                    | AppKey::Home
                    | AppKey::End
                    | AppKey::PageUp
                    | AppKey::PageDown
            )
        {
            let page_step = self
                .inspector
                .last_scroll_areas()
                .iter()
                .find(|a| a.id == unbound_devtools::devtools_vram_list_scroll_key())
                .map(|a| ((a.viewport.size.y / VRAM_ROW_HEIGHT).floor() as usize).max(1))
                .unwrap_or(10);
            let Some(next_idx) = Self::step_vram_selectable_row(&rows, cur_idx, key, page_step)
            else {
                return Some(DirtyFlags::NONE);
            };
            let next_kind = rows[next_idx];
            if modifiers.shift {
                self.inspector
                    .devtools_mut()
                    .vram
                    .select_range_from_rows(&rows, next_idx);
            } else if let Some(next_sel) = Self::vram_row_kind_to_selection(next_kind) {
                self.inspector.devtools_mut().vram.select_single(next_sel);
            }
            match next_kind {
                VramVisibleRowKind::Resource(id) => self.maybe_auto_switch_r8_channel(id),
                VramVisibleRowKind::SubItem { resource_id, .. } => {
                    self.maybe_auto_switch_r8_channel(resource_id);
                }
                _ => {}
            }
            self.ensure_vram_row_in_view(next_idx, rows.len());
            self.sync_vram_active_descendant();
            return Some(self.mark_devtools_paint());
        }

        // Tree 模式 Left / Right 与 Enter / Space 折展。
        if no_ctrl_alt_meta && !modifiers.shift {
            let is_tree = self.inspector.devtools().vram.view_mode == VramViewMode::Tree;
            match key {
                AppKey::Left if is_tree => {
                    match rows[cur_idx] {
                        VramVisibleRowKind::Category(cat) => {
                            if self.inspector.devtools().vram.expanded_categories.contains(&cat) {
                                let _ = self.handle_devtools_action(
                                    DevToolsAction::VramToggleCategoryExpand(cat),
                                    viewport,
                                );
                            }
                        }
                        VramVisibleRowKind::Resource(id) => {
                            if self.inspector.devtools().vram.expanded_pages.contains(&id) {
                                let _ = self.handle_devtools_action(
                                    DevToolsAction::VramTogglePageExpand(id),
                                    viewport,
                                );
                            } else if let Some(parent_cat_idx) = rows[..cur_idx]
                                .iter()
                                .rposition(|r| matches!(r, VramVisibleRowKind::Category(_)))
                                && let Some(sel) =
                                    Self::vram_row_kind_to_selection(rows[parent_cat_idx])
                            {
                                self.inspector.devtools_mut().vram.select_single(sel);
                                self.ensure_vram_row_in_view(parent_cat_idx, rows.len());
                            }
                        }
                        VramVisibleRowKind::SubItem { resource_id, .. }
                        | VramVisibleRowKind::UncapPage(resource_id) => {
                            if let Some(parent_idx) = rows.iter().position(|r| {
                                matches!(r, VramVisibleRowKind::Resource(rid) if *rid == resource_id)
                            }) && let Some(sel) =
                                Self::vram_row_kind_to_selection(rows[parent_idx])
                            {
                                self.inspector.devtools_mut().vram.select_single(sel);
                                self.ensure_vram_row_in_view(parent_idx, rows.len());
                            }
                        }
                        _ => {}
                    }
                    self.sync_vram_active_descendant();
                    return Some(self.mark_devtools_paint());
                }
                AppKey::Right if is_tree => {
                    match rows[cur_idx] {
                        VramVisibleRowKind::Category(cat) => {
                            if !self
                                .inspector
                                .devtools()
                                .vram
                                .expanded_categories
                                .contains(&cat)
                            {
                                let _ = self.handle_devtools_action(
                                    DevToolsAction::VramToggleCategoryExpand(cat),
                                    viewport,
                                );
                            } else if cur_idx + 1 < rows.len()
                                && matches!(rows[cur_idx + 1], VramVisibleRowKind::Resource(_))
                                && let Some(sel) =
                                    Self::vram_row_kind_to_selection(rows[cur_idx + 1])
                            {
                                self.inspector.devtools_mut().vram.select_single(sel);
                                self.ensure_vram_row_in_view(cur_idx + 1, rows.len());
                            }
                        }
                        VramVisibleRowKind::Resource(id) => {
                            let has_children = self.inspector.last_snapshot().is_some_and(|snap| {
                                snap.vram_sub_items.get(&id).is_some_and(|s| !s.is_empty())
                            });
                            if has_children {
                                if !self.inspector.devtools().vram.expanded_pages.contains(&id) {
                                    let _ = self.handle_devtools_action(
                                        DevToolsAction::VramTogglePageExpand(id),
                                        viewport,
                                    );
                                } else if cur_idx + 1 < rows.len()
                                    && matches!(
                                        rows[cur_idx + 1],
                                        VramVisibleRowKind::SubItem { resource_id, .. } if resource_id == id
                                    )
                                    && let Some(sel) =
                                        Self::vram_row_kind_to_selection(rows[cur_idx + 1])
                                {
                                    self.inspector.devtools_mut().vram.select_single(sel);
                                    self.ensure_vram_row_in_view(cur_idx + 1, rows.len());
                                }
                            }
                        }
                        _ => {}
                    }
                    self.sync_vram_active_descendant();
                    return Some(self.mark_devtools_paint());
                }
                AppKey::Enter | AppKey::Space => {
                    if is_tree {
                        match rows[cur_idx] {
                            VramVisibleRowKind::Category(cat) => {
                                let flags = self.handle_devtools_action(
                                    DevToolsAction::VramToggleCategoryExpand(cat),
                                    viewport,
                                );
                                self.sync_vram_active_descendant();
                                return Some(flags);
                            }
                            VramVisibleRowKind::Resource(id) => {
                                let has_children =
                                    self.inspector.last_snapshot().is_some_and(|snap| {
                                        snap.vram_sub_items.get(&id).is_some_and(|s| !s.is_empty())
                                    });
                                if has_children {
                                    let flags = self.handle_devtools_action(
                                        DevToolsAction::VramTogglePageExpand(id),
                                        viewport,
                                    );
                                    self.sync_vram_active_descendant();
                                    return Some(flags);
                                }
                            }
                            VramVisibleRowKind::UncapPage(id) => {
                                let flags = self.handle_devtools_action(
                                    DevToolsAction::VramUncapPageSubItems(id),
                                    viewport,
                                );
                                let updated_rows = self.vram_visible_rows_snapshot();
                                if let Some(new_idx) = Self::find_vram_selected_row_idx(
                                    &updated_rows,
                                    self.inspector.devtools().vram.selection,
                                ) {
                                    self.ensure_vram_row_in_view(new_idx, updated_rows.len());
                                }
                                self.sync_vram_active_descendant();
                                return Some(flags);
                            }
                            _ => {}
                        }
                    }
                    return Some(DirtyFlags::NONE);
                }
                _ => {}
            }
        }

        None
    }

    /// VRAM 纹理预览画布专属键盘交互（`ActivationPolicy::Custom`：仅聚焦画布时生效）。
    fn handle_vram_preview_canvas_key(
        &mut self,
        key: AppKey,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        let viewport = self.devtools_effective_viewport();
        let no_ctrl_alt_meta = !modifiers.ctrl && !modifiers.alt && !modifiers.meta;

        // Alt+1：1:1 原始像素缩放。
        if modifiers.alt
            && !modifiers.ctrl
            && !modifiers.meta
            && !modifiers.shift
            && key == AppKey::Character('1')
        {
            return Some(
                self.handle_devtools_action(DevToolsAction::VramPreviewSetOneToOne, viewport),
            );
        }

        if !no_ctrl_alt_meta {
            return None;
        }

        match key {
            // Space：仅在聚焦画布时切换冻结/解冻。
            AppKey::Space if !modifiers.shift => {
                Some(self.handle_devtools_action(DevToolsAction::VramToggleFreeze, viewport))
            }
            // + / =：放大。
            AppKey::Character('+') | AppKey::Character('=') => Some(self.handle_devtools_action(
                DevToolsAction::VramPreviewZoomAt {
                    factor: 1.25,
                    cursor_rel: Vec2::ZERO,
                },
                viewport,
            )),
            // - / _：缩小。
            AppKey::Character('-') | AppKey::Character('_') => Some(self.handle_devtools_action(
                DevToolsAction::VramPreviewZoomAt {
                    factor: 0.8,
                    cursor_rel: Vec2::ZERO,
                },
                viewport,
            )),
            // 0：复位适应视口。
            AppKey::Character('0') if !modifiers.shift => {
                Some(self.handle_devtools_action(DevToolsAction::VramPreviewResetFit, viewport))
            }
            // 1–5：切换 RGBA / R / G / B / A 通道。
            AppKey::Character('1') if !modifiers.shift => Some(self.handle_devtools_action(
                DevToolsAction::VramSetChannelFilter(VramChannelFilter::Rgba),
                viewport,
            )),
            AppKey::Character('2') if !modifiers.shift => Some(self.handle_devtools_action(
                DevToolsAction::VramSetChannelFilter(VramChannelFilter::Red),
                viewport,
            )),
            AppKey::Character('3') if !modifiers.shift => Some(self.handle_devtools_action(
                DevToolsAction::VramSetChannelFilter(VramChannelFilter::Green),
                viewport,
            )),
            AppKey::Character('4') if !modifiers.shift => Some(self.handle_devtools_action(
                DevToolsAction::VramSetChannelFilter(VramChannelFilter::Blue),
                viewport,
            )),
            AppKey::Character('5') if !modifiers.shift => Some(self.handle_devtools_action(
                DevToolsAction::VramSetChannelFilter(VramChannelFilter::Alpha),
                viewport,
            )),
            // B：切换透明棋盘格底纹。
            AppKey::Character(c) if !modifiers.shift && c.eq_ignore_ascii_case(&'b') => {
                Some(self.handle_devtools_action(DevToolsAction::VramToggleCheckerboard, viewport))
            }
            // O：切换图集/子项叠加框。
            AppKey::Character(c) if !modifiers.shift && c.eq_ignore_ascii_case(&'o') => {
                Some(self.handle_devtools_action(DevToolsAction::VramToggleOverlayBounds, viewport))
            }
            // 方向键：平移预览画布（Shift 加速）。
            AppKey::Left | AppKey::Right | AppKey::Up | AppKey::Down => {
                let step = if modifiers.shift { 64.0 } else { 24.0 };
                let delta = match key {
                    AppKey::Left => Vec2::new(step, 0.0),
                    AppKey::Right => Vec2::new(-step, 0.0),
                    AppKey::Up => Vec2::new(0.0, step),
                    AppKey::Down => Vec2::new(0.0, -step),
                    _ => Vec2::ZERO,
                };
                Some(
                    self.handle_devtools_action(
                        DevToolsAction::VramPreviewPanDelta(delta),
                        viewport,
                    ),
                )
            }
            _ => None,
        }
    }
}
