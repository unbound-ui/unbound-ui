use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::ScrollViewConfig;
use accesskit::Role;
use rustc_hash::FxHashMap;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_abi::{Align, Dim, Edges, Justify, NodeCursorIcon, NodeFlags, RawNodeDesc};
use unbound_anim::MotionPolicy;
use unbound_input::{CursorKind, HitRegion, PointerButton, builtin_commands};
use unbound_math::{Rect, Vec2};
use unbound_theme::{TabSizingSettings, TabWidthModePreference, Token};
use unbound_widgets::overlay::{
    OverlayEntry, Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
};
use unbound_widgets::primitive::surface;
use unbound_widgets::search_box::{SearchBoxEscapeStage, SearchBoxEvent, search_box_clear_node};
use unbound_widgets::text_input::TextInputEvent;
use unbound_widgets::{
    ButtonDesc, ChromeCollapseConfig, ChromeCollapseInput, ChromeCollapsePhase,
    ChromeCollapseState, ColorGroupEditorAction, ColorGroupEditorPopoverWidget,
    ContextMenuDismissReason, ContextMenuState, ControlState, CrossSpaceJumpRequest,
    DragFeedbackHudSpec, EditTrigger, ExternalSpaceTabEntry, FluentIcon, FusedTitleBarLayout,
    IconDrawCommand, IconRenderOptions, IconSource, InlineEditableTextState, MenuDesc,
    NestedFrameMetrics, OpenTabFlyoutEntry, SHELL_CHROME_LEFT_INSET, SPLIT_HANDLE, ScrollAxis,
    ScrollPersistence, SplitGripStyle, SplitPane, SplitterBar, SplitterLineAlign,
    TAB_ACTIONS_SEARCH_HEIGHT, TITLE_BAR_DRAG_ID, TITLE_BAR_FUSED_HEIGHT, TITLE_BAR_HEIGHT,
    TabActionsFlyoutState, TabActionsFlyoutWidget, TabActionsTopAction, TabFlyoutKeyActivation,
    TabFlyoutRow, TabFlyoutRowKind, TabReorderMotionState, TextCtx, TitleBarDesc,
    TitleBarInlineSlotSpec, UiWidget, VERTICAL_STRIP_COLLAPSED_WIDTH, VERTICAL_STRIP_DEFAULT_WIDTH,
    VERTICAL_STRIP_MAX_WIDTH, VERTICAL_STRIP_MIN_WIDTH, VerticalTabStripHoverState,
    VerticalTabStripLayout, VerticalTabStripWidget, WORKSPACE_PINNED_TAB_WIDTH,
    WORKSPACE_STRIP_BUTTON_GAP, WORKSPACE_TAB_LIST_BUTTON_WIDTH, WidgetOutput,
    WindowCaptionButtons, WorkspaceContentOverlayScrim, WorkspaceDockingPreviewMotionState,
    WorkspaceDockingPreviewSpec, WorkspaceDockingPreviewWidget, WorkspaceGroupMergePreview,
    WorkspacePaneFrameWidget, WorkspaceSpaceEditMode, WorkspaceSpaceFlyoutEntry,
    WorkspaceSpacesFlyoutState, WorkspaceSpacesFlyoutWidget, WorkspaceTabColorGroupTag,
    WorkspaceTabStripLayout, WorkspaceTabStripWidget, WorkspaceTabVisualItem, WorkspaceZLayer,
    collect_recently_closed_entries, compute_fused_title_bar_layout,
    compute_fused_title_bar_layout_with_inline_slot, format_unnamed_nested_title,
    resolve_tab_actions_flyout_item_close_index, resolve_tab_actions_flyout_section_node,
    tab_actions_flyout_action_node, tab_actions_flyout_item_node, tab_actions_flyout_overlay_node,
    tab_actions_flyout_scroll_node, tab_actions_flyout_search_node, vertical_tab_list_node,
    vertical_tab_pin_toggle_node, vertical_tab_resize_edge_node, vertical_tab_scroll_area_node,
    workspace_color_group_add_node, workspace_color_group_edit_node,
    workspace_color_group_editor_close_group_node, workspace_color_group_editor_delete_group_node,
    workspace_color_group_editor_input_node, workspace_color_group_editor_move_to_new_window_node,
    workspace_color_group_editor_new_tab_node, workspace_color_group_editor_overlay_node,
    workspace_color_group_editor_swatch_node, workspace_color_group_editor_ungroup_node,
    workspace_color_group_header_node, workspace_overflow_item_node,
    workspace_spaces_flyout_cancel_node, workspace_spaces_flyout_color_node,
    workspace_spaces_flyout_delete_node, workspace_spaces_flyout_edit_node,
    workspace_spaces_flyout_icon_node, workspace_spaces_flyout_item_node,
    workspace_spaces_flyout_name_input_node, workspace_spaces_flyout_new_space_node,
    workspace_spaces_flyout_new_win_node, workspace_spaces_flyout_overlay_node,
    workspace_spaces_flyout_save_node, workspace_spaces_flyout_scroll_node,
    workspace_tab_add_dropdown_node, workspace_tab_add_node, workspace_tab_card_node,
    workspace_tab_close_node, workspace_tab_list_node, workspace_tab_overflow_node,
    workspace_tab_scroll_left_node, workspace_tab_scroll_right_node,
};
use unbound_workspace::{
    BatchCloseScope, BatchRestoreItemPlan, CloseTabOutcome, ClosedEntry, ClosedTabCapturePolicy,
    ClosedTabHistory, ClosedTabPayload, ColorGroupId, ContentId, EscCancelContext, EscCancelStep,
    LastTabPolicy, LayoutNode, LayoutRect, LiveTabDragAction, LiveTabDragStartParams,
    LiveTabDragStep, LiveWindowEntry, NodeId as WorkspaceNodeId, OpenSpaceInNewWindowOutcome,
    Point2D, RestoreAnchor, RestoreContext, RestorePlan, SlotId, SnapshotLayoutMetrics,
    SnapshotTabWidthMode, SplitDirection, SplitNode, SplitOrientation, SwitchSpaceInPlaceOutcome,
    TabGroupColor, TabGroupNode, TabSlotKind, WindowId as WorkspaceWindowId, WorkAreaRect,
    Workspace, WorkspaceCommand, WorkspaceHibernationState, WorkspaceLifecycleEvent,
    WorkspaceLifecycleTransition, WorkspaceSpaceError, WorkspaceSpaceIcon, WorkspaceSpaceId,
    WorkspaceSpaceManager, resolve_restore_plan,
};

use crate::shell_context_menu::{
    ShellContextAction, ShellContextMenuSession, ShellContextMenuTarget, ShellMenuContext,
    build_host_menu_items, build_tab_menu_context, compose_shell_context_menu,
};
use crate::workspace_delegate::{
    DelegateCloneProvider, DelegateCloseHook, TabAddMenuContext, TabContentInset,
    WorkspaceContentRenderContext, WorkspaceDelegate,
};
use crate::workspace_drag::{
    DragCancelReason, TitleBarDragAction, WorkspaceDragCoordinator, WorkspaceDragModifiers,
    WorkspaceWindowDescriptor,
};
use crate::{
    AppContext, AppEvent, AppKey, ContentPageSpec, ContentTransitionHostDesc, DirtyFlags,
    EventOutcome, MountPolicy, NavigationAxis, TimerToken, TransitionMode, ViewBuilder, mix_key,
};

pub const WORKSPACE_SHELL_BASE_KEY: u64 = 0x5753_5348_0000_0000;

pub const WORKSPACE_CONTENT_OVERLAY_NODE_KEY: u64 =
    WORKSPACE_SHELL_BASE_KEY ^ 0x0000_0000_0000_00A1;

pub const MAXIMIZED_DRAG_RESTORE_THRESHOLD_DP: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MultiWindowTitleBarDragMode {
    OsNativeMove,
    WholeWindowDockDrag,
}

impl MultiWindowTitleBarDragMode {
    #[must_use]
    pub const fn uses_software_drag(self) -> bool {
        matches!(self, Self::WholeWindowDockDrag)
    }
}

#[must_use]
pub const fn resolve_title_bar_drag_mode(live_window_count: usize) -> MultiWindowTitleBarDragMode {
    if live_window_count <= 1 {
        MultiWindowTitleBarDragMode::OsNativeMove
    } else {
        MultiWindowTitleBarDragMode::WholeWindowDockDrag
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaximizedDragRestoreBounds {
    pub restored_bounds: LayoutRect,
    pub grab_offset: Point2D,
}

#[must_use]
pub fn compute_maximized_drag_restore(
    maximized_bounds: LayoutRect,
    normal_bounds: LayoutRect,
    press_cursor: Point2D,
    current_cursor: Point2D,
) -> Option<MaximizedDragRestoreBounds> {
    let dx = current_cursor.x - press_cursor.x;
    let dy = current_cursor.y - press_cursor.y;
    if (dx * dx + dy * dy).sqrt() < MAXIMIZED_DRAG_RESTORE_THRESHOLD_DP {
        return None;
    }
    let ratio_x = if maximized_bounds.width > 0.0 {
        ((press_cursor.x - maximized_bounds.x) / maximized_bounds.width).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let restored_w = normal_bounds.width.max(1.0);
    let restored_h = normal_bounds.height.max(1.0);
    let grab_x = restored_w * ratio_x;
    let grab_y = (press_cursor.y - maximized_bounds.y).clamp(0.0, restored_h);
    let restored_bounds = LayoutRect::new(
        current_cursor.x - grab_x,
        current_cursor.y - grab_y,
        restored_w,
        restored_h,
    );
    Some(MaximizedDragRestoreBounds {
        restored_bounds,
        grab_offset: Point2D::new(grab_x, grab_y),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewWindowMenuRequest {
    pub source_window: WorkspaceWindowId,
    pub source_group: WorkspaceNodeId,
    pub slot_id: SlotId,
    pub content_ids: Vec<ContentId>,
    pub color_group_id: Option<ColorGroupId>,
    pub group_slot_ids: Vec<SlotId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum WorkspaceShellDragBridgeMode {
    #[default]
    StandaloneSingleWindow,
    MultiWindowHostBridge,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceShellDragCommand {
    Begin {
        source_window: WorkspaceWindowId,
        source_group: WorkspaceNodeId,
        slot_id: SlotId,
        color_group_id: Option<ColorGroupId>,
        is_singleton: bool,
        press_cursor_local: Point2D,
        current_cursor_local: Point2D,
        modifiers: WorkspaceDragModifiers,
        now_ms: u64,
        scale_factor: f32,
    },
    Update {
        source_window: WorkspaceWindowId,
        cursor_local: Point2D,
        modifiers: WorkspaceDragModifiers,
        now_ms: u64,
        scale_factor: f32,
    },
    Commit {
        source_window: WorkspaceWindowId,
    },
    Cancel {
        source_window: WorkspaceWindowId,
        reason: DragCancelReason,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceShellConfig {
    pub enable_shell_fusion: bool,
    pub allow_chrome_collapse: bool,
    pub chrome_collapse: ChromeCollapseConfig,
    pub fused_title_bar_height: f32,
    pub split_title_bar_height: f32,
    pub embedded_tab_bar_height: f32,
    pub caption_buttons: WindowCaptionButtons,
    pub tab_sizing: TabSizingSettings,
    pub allow_add_tab: bool,
    pub show_add_dropdown: bool,
    pub show_tab_list_button: bool,
    pub show_workspace_switcher_pill: bool,
    pub base_key: u64,
    pub tab_drag_threshold_dp: f32,
    pub default_content_inset: TabContentInset,
    pub content_transition_mode: TransitionMode,
    pub content_mount_policy: MountPolicy,
}

impl Default for WorkspaceShellConfig {
    fn default() -> Self {
        Self {
            enable_shell_fusion: true,
            allow_chrome_collapse: false,
            chrome_collapse: ChromeCollapseConfig::default(),
            fused_title_bar_height: TITLE_BAR_FUSED_HEIGHT,
            split_title_bar_height: TITLE_BAR_HEIGHT,
            embedded_tab_bar_height: 36.0,
            caption_buttons: WindowCaptionButtons::new(),
            tab_sizing: TabSizingSettings::default(),
            allow_add_tab: true,
            show_add_dropdown: false,
            show_tab_list_button: true,
            show_workspace_switcher_pill: true,
            base_key: WORKSPACE_SHELL_BASE_KEY,
            tab_drag_threshold_dp: 5.0,
            default_content_inset: TabContentInset::Standard,
            content_transition_mode: TransitionMode::SingleEnter,
            content_mount_policy: MountPolicy::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShellTabDragSession {
    pub group_id: WorkspaceNodeId,
    pub slot_id: SlotId,
    pub color_group_id: Option<ColorGroupId>,
    pub is_vertical: bool,
    pub press_pos: Vec2,
    pub current_pos: Vec2,
    pub dragging: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceShellEventOutcome {
    pub handled: bool,
    pub dirty: DirtyFlags,
    pub close_window_requested: bool,
    pub esc_step: Option<EscCancelStep>,
    pub manage_workspaces_requested: bool,
    pub cross_space_jump: Option<CrossSpaceJumpRequest>,
    pub focus_existing_window: Option<WorkspaceWindowId>,
    pub open_space_in_new_window: Option<WorkspaceSpaceId>,
}

impl WorkspaceShellEventOutcome {
    #[must_use]
    pub fn into_event_outcome(self) -> EventOutcome {
        if self.handled {
            EventOutcome::stopping(self.dirty)
        } else {
            EventOutcome::new(self.dirty)
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingSplitCommit {
    split_id: WorkspaceNodeId,
    divider_index: usize,
    new_first_ratio: f64,
}

#[derive(Clone, Debug)]
struct MultiSplitGutterDrag {
    split_id: WorkspaceNodeId,
    divider_index: usize,
    horizontal: bool,
    start_axis_pos: f32,
    usable_extent: f32,
    baseline_weights: Vec<f64>,
    snapped: bool,
}

#[derive(Clone, Debug)]
struct ColorGroupEditorState {
    group_id: WorkspaceNodeId,
    color_group_id: ColorGroupId,
    anchor_pos: Vec2,
    title_edit: InlineEditableTextState,
    selected_color: TabGroupColor,
}

const WORKSPACE_SWITCHER_PILL_WIDTH: f32 = 88.0;

#[derive(Clone, Debug)]
struct WindowChromeEntryWidget {
    label: String,
    icon: FluentIcon,
    is_pill: bool,
    interaction_blocked: bool,
}

impl UiWidget for WindowChromeEntryWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        if self.is_pill {
            Vec2::new(WORKSPACE_SWITCHER_PILL_WIDTH, 24.0)
        } else {
            Vec2::new(26.0, 26.0)
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return out;
        }
        let z = WorkspaceZLayer::FusedTabStrip.z_base().saturating_add(6);
        let hovered = matches!(
            control.phase,
            unbound_widgets::PointerPhase::Hovered | unbound_widgets::PointerPhase::Pressed
        );
        let bg_token = if hovered {
            Token::HOVER
        } else if self.is_pill {
            Token::SURFACE_RAISED
        } else {
            Token::SURFACE
        };
        let radius = if self.is_pill { 12.0 } else { 6.0 };
        out.primitives.push(surface(rect, radius, bg_token, z));
        out.icons.push(IconDrawCommand::centered(
            IconSource::fluent(self.icon),
            rect,
            14.0,
            IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(z.saturating_add(1)),
        ));
        if !self.interaction_blocked {
            out.hit = Some(
                HitRegion::new(
                    node,
                    unbound_input::HitLayer::Canvas,
                    u32::from(z.saturating_add(2)),
                    rect,
                )
                .with_cursor(CursorKind::Pointer),
            );
            out.focusable = true;
        }
        out.a11y = Some(A11yNode::new(Role::Button, self.label.clone(), rect));
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabStripMotionMode {
    Fused,
    Embedded,
    Vertical,
}

#[derive(Clone, Debug)]
struct GroupTabReorderMotion {
    mode: TabStripMotionMode,
    state: TabReorderMotionState,
}

pub struct WorkspaceWindowShell {
    workspace: Workspace,
    config: WorkspaceShellConfig,
    chrome_collapse: ChromeCollapseState,
    window_content_overlay_active: bool,
    modal_active: bool,
    docking_overlay_active: bool,
    docking_preview_motion: WorkspaceDockingPreviewMotionState,
    last_docking_preview_clock_secs: Option<f64>,
    overlay_corner_radius: f32,
    dock_forbid_cursor_active: bool,
    hover_preview_suppressed_override: bool,
    overflow_menu_group: Option<WorkspaceNodeId>,
    tab_scroll_offsets: FxHashMap<WorkspaceNodeId, f32>,
    tab_reorder_motions: FxHashMap<WorkspaceNodeId, GroupTabReorderMotion>,
    last_motion_policy: MotionPolicy,
    last_active_slots: FxHashMap<WorkspaceNodeId, Option<SlotId>>,
    last_pointer_pos: Option<Vec2>,
    last_clock_secs: Option<f64>,
    last_viewport: Rect,
    clock_ms: u64,
    fallback_content_seed: u64,
    current_modifiers: WorkspaceDragModifiers,
    hovered_close_slot: Option<(WorkspaceNodeId, SlotId)>,
    tab_drag: Option<ShellTabDragSession>,
    drag_coordinator: Arc<Mutex<WorkspaceDragCoordinator>>,
    closed_history: ClosedTabHistory,
    live_drag_nest_level_step: usize,
    live_drag_nest_anchor: Option<Vec2>,
    live_drag_slot_pinned: bool,
    live_drag_slot_singleton: bool,
    live_drag_source_contents: Vec<ContentId>,
    last_live_drag_step: Option<LiveTabDragStep>,
    pending_new_window_menu_requests: Vec<NewWindowMenuRequest>,
    multi_split_gutter_drag: Option<MultiSplitGutterDrag>,
    multi_split_bounds: FxHashMap<WorkspaceNodeId, (Rect, bool)>,
    strip_rects: FxHashMap<WorkspaceNodeId, Rect>,
    last_fused_layout: Option<FusedTitleBarLayout>,
    inline_slot_spec: Option<TitleBarInlineSlotSpec>,
    last_inline_slot_docked: bool,
    rendered_top_insets: FxHashMap<WorkspaceNodeId, f32>,
    rendered_depth_tokens: FxHashMap<WorkspaceNodeId, NestedFrameMetrics>,
    pending_split_commits: Arc<Mutex<Vec<PendingSplitCommit>>>,
    context_menu: ShellContextMenuSession,
    color_group_editor: Option<ColorGroupEditorState>,
    last_color_group_editor_rect: Option<Rect>,
    vertical_hover_state: VerticalTabStripHoverState,
    hovered_vertical_slot_id: Option<u64>,
    hovered_vertical_add_button: bool,
    hovered_tab_strip_node: Option<u64>,
    pressed_tab_strip_node: Option<u64>,
    hovered_vertical_pin_button: bool,
    hovered_vertical_color_group_id: Option<u64>,
    hovered_vertical_resize_edge: bool,
    slow_drag_dwell_timer: Option<(TimerToken, u64)>,
    group_merge_preview: Option<WorkspaceGroupMergePreview>,
    dark_mode: bool,
    vertical_resize_drag: Option<(f32, f32)>,
    last_vertical_strip_layout: Option<VerticalTabStripLayout>,
    add_button_anchors: FxHashMap<WorkspaceNodeId, (Rect, Placement)>,
    add_dropdown_anchors: FxHashMap<WorkspaceNodeId, (Rect, Placement)>,
    tab_actions_flyout: TabActionsFlyoutState,
    external_space_tabs: Vec<ExternalSpaceTabEntry>,
    last_tab_actions_anchor_rect: Option<Rect>,
    space_manager: WorkspaceSpaceManager,
    space_lifecycle_transitions: Vec<WorkspaceLifecycleTransition>,
    workspace_spaces_flyout: WorkspaceSpacesFlyoutState,
    content_snapshots: BTreeMap<SlotId, String>,
    live_window_count: usize,
    faulted_contents: FxHashMap<ContentId, String>,
    drag_bridge_mode: WorkspaceShellDragBridgeMode,
    pending_drag_commands: Vec<WorkspaceShellDragCommand>,
    detached_live_windows: Vec<LiveWindowEntry>,
    window_scale_factor: f32,
}

impl WorkspaceWindowShell {
    #[must_use]
    pub fn new(workspace: Workspace, config: WorkspaceShellConfig) -> Self {
        let chrome_collapse = ChromeCollapseState::new(config.chrome_collapse);
        let space_manager = WorkspaceSpaceManager::new(workspace.window_id(), &workspace);
        Self {
            workspace,
            config,
            chrome_collapse,
            window_content_overlay_active: false,
            modal_active: false,
            docking_overlay_active: false,
            docking_preview_motion: WorkspaceDockingPreviewMotionState::default(),
            last_docking_preview_clock_secs: None,
            overlay_corner_radius: unbound_theme::CornerRole::Overlay.base_radius(),
            dock_forbid_cursor_active: false,
            hover_preview_suppressed_override: false,
            overflow_menu_group: None,
            tab_scroll_offsets: FxHashMap::default(),
            tab_reorder_motions: FxHashMap::default(),
            last_motion_policy: MotionPolicy::normal(),
            last_active_slots: FxHashMap::default(),
            last_pointer_pos: None,
            last_clock_secs: None,
            last_viewport: Rect::new(0.0, 0.0, 1280.0, 800.0),
            clock_ms: 0,
            fallback_content_seed: 0x1000_0000,
            current_modifiers: WorkspaceDragModifiers::default(),
            hovered_close_slot: None,
            tab_drag: None,
            drag_coordinator: Arc::new(Mutex::new(WorkspaceDragCoordinator::new())),
            closed_history: ClosedTabHistory::default(),
            live_drag_nest_level_step: 0,
            live_drag_nest_anchor: None,
            live_drag_slot_pinned: false,
            live_drag_slot_singleton: false,
            live_drag_source_contents: Vec::new(),
            last_live_drag_step: None,
            pending_new_window_menu_requests: Vec::new(),
            multi_split_gutter_drag: None,
            multi_split_bounds: FxHashMap::default(),
            strip_rects: FxHashMap::default(),
            last_fused_layout: None,
            inline_slot_spec: None,
            last_inline_slot_docked: false,
            rendered_top_insets: FxHashMap::default(),
            rendered_depth_tokens: FxHashMap::default(),
            pending_split_commits: Arc::new(Mutex::new(Vec::new())),
            context_menu: ShellContextMenuSession::new(),
            color_group_editor: None,
            last_color_group_editor_rect: None,
            vertical_hover_state: VerticalTabStripHoverState::new(),
            hovered_vertical_slot_id: None,
            hovered_vertical_add_button: false,
            hovered_tab_strip_node: None,
            pressed_tab_strip_node: None,
            hovered_vertical_pin_button: false,
            hovered_vertical_color_group_id: None,
            hovered_vertical_resize_edge: false,
            slow_drag_dwell_timer: None,
            group_merge_preview: None,
            dark_mode: false,
            vertical_resize_drag: None,
            last_vertical_strip_layout: None,
            add_button_anchors: FxHashMap::default(),
            add_dropdown_anchors: FxHashMap::default(),
            tab_actions_flyout: TabActionsFlyoutState::new(),
            external_space_tabs: Vec::new(),
            last_tab_actions_anchor_rect: None,
            space_manager,
            space_lifecycle_transitions: Vec::new(),
            workspace_spaces_flyout: WorkspaceSpacesFlyoutState::new(),
            content_snapshots: BTreeMap::new(),
            live_window_count: 1,
            faulted_contents: FxHashMap::default(),
            drag_bridge_mode: WorkspaceShellDragBridgeMode::StandaloneSingleWindow,
            pending_drag_commands: Vec::new(),
            detached_live_windows: Vec::new(),
            window_scale_factor: 1.0,
        }
    }

    #[must_use]
    pub const fn is_vertical_tabs(&self) -> bool {
        self.workspace.policy().vertical_tabs
    }

    pub fn set_vertical_tabs(&mut self, vertical: bool) {
        self.workspace.policy_mut().vertical_tabs = vertical;
    }

    #[must_use]
    pub const fn has_open_context_menu(&self) -> bool {
        self.context_menu.is_open()
    }

    #[must_use]
    pub const fn context_menu_state(&self) -> &ContextMenuState {
        self.context_menu.state()
    }

    #[must_use]
    pub const fn has_open_color_group_editor(&self) -> bool {
        self.color_group_editor.is_some()
    }

    #[must_use]
    pub const fn context_menu_key(&self) -> u64 {
        mix_key(self.config.base_key, 0x4354_584D)
    }

    #[must_use]
    pub const fn is_dark_mode(&self) -> bool {
        self.dark_mode
    }

    pub fn set_dark_mode(&mut self, dark_mode: bool) {
        self.dark_mode = dark_mode;
    }

    pub fn set_tab_sizing(&mut self, tab_sizing: TabSizingSettings) {
        self.config.tab_sizing = tab_sizing.sanitized();
    }

    pub fn set_docking_preview_target(&mut self, spec: Option<WorkspaceDockingPreviewSpec>) {
        self.set_docking_preview_target_with_policy(spec, MotionPolicy::normal());
    }

    pub fn set_docking_preview_target_with_policy(
        &mut self,
        spec: Option<WorkspaceDockingPreviewSpec>,
        policy: MotionPolicy,
    ) {
        self.docking_overlay_active = spec.is_some();
        self.docking_preview_motion.set_target(spec, policy);
    }

    #[must_use]
    pub fn active_docking_preview_spec(&self) -> Option<(Rect, bool, f32)> {
        let target = self.docking_preview_motion.active_target_spec()?;
        if let Some(rendered) = self.docking_preview_motion.current_render_state() {
            Some(rendered)
        } else {
            Some((target.rect, target.is_nest, 0.0))
        }
    }

    #[must_use]
    pub fn is_tab_reorder_animating(&self) -> bool {
        self.tab_reorder_motions
            .values()
            .any(|entry| entry.state.is_animating())
    }

    fn sync_group_tab_reorder_offsets(
        &mut self,
        group_id: WorkspaceNodeId,
        items: &[WorkspaceTabVisualItem],
        tab_rects: &[Rect],
        strip_origin: f32,
        scroll_offset: f32,
        mode: TabStripMotionMode,
    ) -> Vec<f32> {
        let vertical = matches!(mode, TabStripMotionMode::Vertical);
        let dragged_id = self
            .tab_drag
            .filter(|s| s.dragging && s.group_id == group_id)
            .map(|s| s.slot_id.0);
        let slots: Vec<(u64, f32)> = items
            .iter()
            .zip(tab_rects.iter())
            .map(|(item, rect)| {
                let axis_pos = if vertical {
                    rect.origin.y
                } else {
                    rect.origin.x
                };
                (item.slot_id, axis_pos - strip_origin + scroll_offset)
            })
            .collect();
        let entry =
            self.tab_reorder_motions
                .entry(group_id)
                .or_insert_with(|| GroupTabReorderMotion {
                    mode,
                    state: TabReorderMotionState::new(),
                });
        if entry.mode != mode {
            entry.mode = mode;
            entry.state.clear();
        }
        entry
            .state
            .sync_layout(&slots, dragged_id, self.last_motion_policy);
        let ids: Vec<u64> = items.iter().map(|item| item.slot_id).collect();
        entry.state.offsets_for_ids(&ids)
    }

    #[must_use]
    pub const fn workspace_switcher_pill_key(&self) -> u64 {
        mix_key(self.config.base_key, 0x5753_5049)
    }

    #[must_use]
    pub const fn group_merge_preview(&self) -> Option<WorkspaceGroupMergePreview> {
        self.group_merge_preview
    }

    #[must_use]
    pub fn slow_drag_remaining_dwell_ms(&self) -> Option<u64> {
        if !self.tab_drag.is_some_and(|s| s.dragging) {
            return None;
        }
        self.drag_coordinator
            .lock()
            .ok()
            .and_then(|coord| coord.slow_drag_remaining_dwell_ms(self.clock_ms))
    }

    #[must_use]
    pub const fn color_group_editor_popover_key(&self) -> u64 {
        workspace_color_group_editor_overlay_node(self.config.base_key)
    }

    #[must_use]
    pub const fn color_group_editor_input_key(&self) -> u64 {
        workspace_color_group_editor_input_node(self.config.base_key)
    }

    #[must_use]
    pub const fn color_group_editor_swatch_key(&self, index: usize) -> u64 {
        workspace_color_group_editor_swatch_node(self.config.base_key, index)
    }

    #[must_use]
    pub const fn color_group_editor_new_tab_key(&self) -> u64 {
        workspace_color_group_editor_new_tab_node(self.config.base_key)
    }

    #[must_use]
    pub const fn color_group_editor_ungroup_key(&self) -> u64 {
        workspace_color_group_editor_ungroup_node(self.config.base_key)
    }

    #[must_use]
    pub const fn color_group_editor_close_group_key(&self) -> u64 {
        workspace_color_group_editor_close_group_node(self.config.base_key)
    }

    #[must_use]
    pub const fn color_group_editor_move_to_new_window_key(&self) -> u64 {
        workspace_color_group_editor_move_to_new_window_node(self.config.base_key)
    }

    #[must_use]
    pub const fn color_group_editor_delete_group_key(&self) -> u64 {
        workspace_color_group_editor_delete_group_node(self.config.base_key)
    }

    #[must_use]
    pub fn is_color_group_editor_node(&self, node: u64) -> bool {
        node == self.color_group_editor_popover_key()
            || node == self.color_group_editor_input_key()
            || (0..9).any(|idx| node == self.color_group_editor_swatch_key(idx))
            || ColorGroupEditorAction::from_node_key(self.config.base_key, node).is_some()
    }

    #[must_use]
    pub fn with_shared_drag_coordinator(
        mut self,
        coordinator: Arc<Mutex<WorkspaceDragCoordinator>>,
    ) -> Self {
        self.drag_coordinator = coordinator;
        self
    }

    pub fn set_shared_drag_coordinator(
        &mut self,
        coordinator: Arc<Mutex<WorkspaceDragCoordinator>>,
    ) {
        self.drag_coordinator = coordinator;
    }

    #[must_use]
    pub fn drag_coordinator(&self) -> &Arc<Mutex<WorkspaceDragCoordinator>> {
        &self.drag_coordinator
    }

    #[must_use]
    pub const fn closed_history(&self) -> &ClosedTabHistory {
        &self.closed_history
    }

    pub fn closed_history_mut(&mut self) -> &mut ClosedTabHistory {
        &mut self.closed_history
    }

    #[must_use]
    pub const fn active_drag_hud(&self) -> Option<&DragFeedbackHudSpec> {
        None
    }

    pub fn set_active_drag_hud(&mut self, _spec: Option<DragFeedbackHudSpec>, _rect: Option<Rect>) {
    }

    pub fn set_drag_bridge_mode(&mut self, mode: WorkspaceShellDragBridgeMode) {
        self.drag_bridge_mode = mode;
    }

    #[must_use]
    pub const fn drag_bridge_mode(&self) -> WorkspaceShellDragBridgeMode {
        self.drag_bridge_mode
    }

    pub fn drain_drag_commands(&mut self) -> Vec<WorkspaceShellDragCommand> {
        core::mem::take(&mut self.pending_drag_commands)
    }

    #[must_use]
    pub fn pending_drag_commands(&self) -> &[WorkspaceShellDragCommand] {
        &self.pending_drag_commands
    }

    pub fn drain_detached_live_windows(&mut self) -> Vec<LiveWindowEntry> {
        core::mem::take(&mut self.detached_live_windows)
    }

    pub fn set_window_scale_factor(&mut self, scale_factor: f32) {
        self.window_scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor.clamp(0.5, 4.0)
        } else {
            1.0
        };
    }

    #[must_use]
    pub const fn window_scale_factor(&self) -> f32 {
        self.window_scale_factor
    }

    #[must_use]
    pub fn build_live_window_entry(
        &self,
        bounds: LayoutRect,
        normal_bounds: LayoutRect,
        native_handle: Option<isize>,
    ) -> LiveWindowEntry {
        LiveWindowEntry::new(
            self.workspace.window_id(),
            self.workspace.is_main_window(),
            bounds,
            self.workspace.clone(),
            self.snapshot_layout_metrics(),
        )
        .with_normal_bounds(normal_bounds)
        .with_native_handle(native_handle)
    }

    pub fn sync_workspace_from_live_drag(&mut self, workspace: Workspace, forbid_cursor: bool) {
        self.workspace = workspace;
        self.dock_forbid_cursor_active = forbid_cursor;
    }

    #[must_use]
    pub fn last_live_drag_step(&self) -> Option<&LiveTabDragStep> {
        self.last_live_drag_step.as_ref()
    }

    pub fn take_last_live_drag_step(&mut self) -> Option<LiveTabDragStep> {
        self.last_live_drag_step.take()
    }

    pub fn drain_new_window_menu_requests(&mut self) -> Vec<NewWindowMenuRequest> {
        core::mem::take(&mut self.pending_new_window_menu_requests)
    }

    #[must_use]
    pub fn multi_split_gutter_node_key(
        &self,
        split_id: WorkspaceNodeId,
        divider_index: usize,
    ) -> u64 {
        mix_key(
            self.split_node_key(split_id) ^ 0x4755_5454,
            divider_index as u64,
        )
    }

    #[must_use]
    pub const fn is_tab_actions_flyout_open(&self) -> bool {
        self.tab_actions_flyout.open
    }

    pub fn open_tab_actions_flyout(&mut self) {
        self.overflow_menu_group = None;
        let _ = self
            .context_menu
            .dismiss(ContextMenuDismissReason::Replaced);
        self.color_group_editor = None;
        self.tab_actions_flyout.open_and_focus();
    }

    pub fn close_tab_actions_flyout(&mut self) {
        self.tab_actions_flyout.close();
        self.vertical_hover_state.locked_by_overlay = self.is_vertical_hover_locked();
    }

    pub fn toggle_tab_actions_flyout(&mut self) {
        if self.tab_actions_flyout.open {
            self.close_tab_actions_flyout();
        } else {
            self.open_tab_actions_flyout();
        }
    }

    #[must_use]
    pub const fn tab_actions_flyout_state(&self) -> &TabActionsFlyoutState {
        &self.tab_actions_flyout
    }

    pub fn tab_actions_flyout_state_mut(&mut self) -> &mut TabActionsFlyoutState {
        &mut self.tab_actions_flyout
    }

    pub fn set_external_space_tabs(&mut self, tabs: Vec<ExternalSpaceTabEntry>) {
        self.external_space_tabs = tabs;
    }

    #[must_use]
    pub fn external_space_tabs(&self) -> &[ExternalSpaceTabEntry] {
        &self.external_space_tabs
    }

    #[must_use]
    pub const fn tab_actions_flyout_overlay_key(&self) -> u64 {
        tab_actions_flyout_overlay_node(self.config.base_key)
    }

    #[must_use]
    pub const fn space_manager(&self) -> &WorkspaceSpaceManager {
        &self.space_manager
    }

    pub fn space_manager_mut(&mut self) -> &mut WorkspaceSpaceManager {
        &mut self.space_manager
    }

    #[must_use]
    pub fn active_space_id(&self) -> Option<WorkspaceSpaceId> {
        self.space_manager
            .space_for_window(self.workspace.window_id())
    }

    #[must_use]
    pub const fn is_workspace_spaces_flyout_open(&self) -> bool {
        self.workspace_spaces_flyout.open
    }

    pub fn open_workspace_spaces_flyout(&mut self) {
        self.close_tab_actions_flyout();
        self.overflow_menu_group = None;
        let _ = self
            .context_menu
            .dismiss(ContextMenuDismissReason::Replaced);
        self.color_group_editor = None;
        self.workspace_spaces_flyout.open();
    }

    pub fn close_workspace_spaces_flyout(&mut self) {
        self.workspace_spaces_flyout.close();
    }

    pub fn toggle_workspace_spaces_flyout(&mut self) {
        if self.workspace_spaces_flyout.open {
            self.close_workspace_spaces_flyout();
        } else {
            self.open_workspace_spaces_flyout();
        }
    }

    #[must_use]
    pub const fn workspace_spaces_flyout_state(&self) -> &WorkspaceSpacesFlyoutState {
        &self.workspace_spaces_flyout
    }

    pub fn workspace_spaces_flyout_state_mut(&mut self) -> &mut WorkspaceSpacesFlyoutState {
        &mut self.workspace_spaces_flyout
    }

    #[must_use]
    pub const fn workspace_spaces_flyout_overlay_key(&self) -> u64 {
        workspace_spaces_flyout_overlay_node(self.config.base_key)
    }

    #[must_use]
    pub fn space_hibernation_state(
        &self,
        space_id: WorkspaceSpaceId,
    ) -> Option<WorkspaceHibernationState> {
        self.space_manager.hibernation_state(space_id)
    }

    pub fn drain_space_lifecycle_transitions(&mut self) -> Vec<WorkspaceLifecycleTransition> {
        let mut drained = std::mem::take(&mut self.space_lifecycle_transitions);
        drained.extend(self.space_manager.drain_lifecycle_transitions());
        drained
    }

    pub fn suspend_active_space(&mut self) -> Result<WorkspaceSpaceId, WorkspaceSpaceError> {
        let space_id = self.space_manager.suspend_window_space(
            &self.workspace,
            &self.closed_history,
            self.content_snapshots.clone(),
        )?;
        self.space_lifecycle_transitions
            .extend(self.space_manager.drain_lifecycle_transitions());
        Ok(space_id)
    }

    pub fn switch_space_in_place(
        &mut self,
        target_space_id: WorkspaceSpaceId,
    ) -> Result<Option<WorkspaceWindowId>, WorkspaceSpaceError> {
        let mut transitions = Vec::new();
        let outcome = self.space_manager.switch_space_in_place_with_hook(
            &self.workspace,
            &self.closed_history,
            self.content_snapshots.clone(),
            target_space_id,
            |ev| transitions.push(ev),
        )?;
        self.space_lifecycle_transitions.extend(transitions);
        match outcome {
            SwitchSpaceInPlaceOutcome::Switched {
                workspace,
                closed_history,
                content_snapshots,
                ..
            } => {
                self.workspace = workspace;
                self.closed_history = closed_history;
                self.content_snapshots = content_snapshots;
                self.tab_drag = None;
                self.slow_drag_dwell_timer = None;
                self.group_merge_preview = None;
                self.vertical_hover_state.force_close();
                let _ = self.finish_vertical_resize_drag();
                self.overflow_menu_group = None;
                let _ = self
                    .context_menu
                    .dismiss(ContextMenuDismissReason::HostGone);
                self.color_group_editor = None;
                Ok(None)
            }
            SwitchSpaceInPlaceOutcome::FocusExistingWindow(existing_win) => Ok(Some(existing_win)),
        }
    }

    pub fn open_space_in_new_window(
        &mut self,
        target_space_id: WorkspaceSpaceId,
        new_window_id: WorkspaceWindowId,
    ) -> Result<OpenSpaceInNewWindowOutcome, WorkspaceSpaceError> {
        let mut transitions = Vec::new();
        let outcome = self.space_manager.open_space_in_new_window_with_hook(
            target_space_id,
            new_window_id,
            self.workspace.policy(),
            |ev| transitions.push(ev),
        )?;
        self.space_lifecycle_transitions.extend(transitions);
        Ok(outcome)
    }

    fn build_workspace_space_flyout_entries(&self) -> Vec<WorkspaceSpaceFlyoutEntry> {
        let current_win = self.workspace.window_id();
        let active_space = self.space_manager.space_for_window(current_win);
        self.space_manager
            .spaces()
            .iter()
            .map(|space| {
                let is_active = active_space == Some(space.id);
                let tab_count = if is_active {
                    self.workspace.total_leaf_tab_count()
                } else {
                    space.tab_count()
                };
                let open_in_other = self
                    .space_manager
                    .active_window_for_space(space.id)
                    .is_some_and(|win| win != current_win);
                WorkspaceSpaceFlyoutEntry {
                    id: space.id,
                    name: space.name.clone(),
                    icon: space.icon,
                    accent_color: space.accent_color,
                    tab_count,
                    is_default: space.is_default,
                    is_active_in_current_window: is_active,
                    open_in_other_window: open_in_other,
                }
            })
            .collect()
    }

    fn commit_workspace_spaces_flyout_edit(&mut self) -> bool {
        let Some(mode) = self.workspace_spaces_flyout.edit_mode else {
            return false;
        };
        let raw_name = self
            .workspace_spaces_flyout
            .name_input
            .display_text()
            .trim()
            .to_owned();
        if raw_name.is_empty() {
            return false;
        }
        let icon = self.workspace_spaces_flyout.draft_icon;
        let color = self.workspace_spaces_flyout.draft_color;
        match mode {
            WorkspaceSpaceEditMode::Creating => {
                let next_cid = ContentId::new(90_000 + self.space_manager.spaces().len() as u64);
                if self
                    .space_manager
                    .create_space_with_default_tab(
                        raw_name,
                        icon,
                        color,
                        next_cid,
                        self.workspace.policy(),
                    )
                    .is_ok()
                {
                    self.workspace_spaces_flyout.edit_mode = None;
                    return true;
                }
            }
            WorkspaceSpaceEditMode::Editing(space_id) => {
                let ok_name = self.space_manager.rename_space(space_id, raw_name).is_ok();
                let ok_color = self.space_manager.recolor_space(space_id, color).is_ok();
                let ok_icon = self.space_manager.set_space_icon(space_id, icon).is_ok();
                if ok_name && ok_color && ok_icon {
                    self.workspace_spaces_flyout.edit_mode = None;
                    return true;
                }
            }
        }
        false
    }

    pub fn reopen_last_closed<D: WorkspaceDelegate>(&mut self, delegate: &mut D) -> bool {
        let Some(entry) = self.closed_history.pop_latest() else {
            return false;
        };
        self.restore_closed_entry(entry, delegate)
    }

    fn restore_closed_entry<D: WorkspaceDelegate>(
        &mut self,
        entry: ClosedEntry,
        delegate: &mut D,
    ) -> bool {
        let monitors = [WorkAreaRect::new(
            0,
            0,
            self.last_viewport.width().round().max(640.0) as i32,
            self.last_viewport.height().round().max(480.0) as i32,
        )];
        let plan = {
            let live_windows = [&self.workspace];
            let ctx = RestoreContext {
                live_windows: &live_windows,
                focused_window_id: Some(self.workspace.window_id()),
                monitors: &monitors,
            };
            resolve_restore_plan(&entry, &ctx, |cid| {
                if !delegate.is_singleton(cid) {
                    return None;
                }
                for gid in self.workspace.root().collect_group_ids() {
                    if let Some(group) = self.workspace.root().find_group(gid) {
                        for slot in &group.slots {
                            if matches!(slot.kind, TabSlotKind::Page(existing) if existing == cid) {
                                return Some(unbound_workspace::ExistingTabLocation {
                                    window_id: self.workspace.window_id(),
                                    group_id: gid,
                                    slot_id: slot.id,
                                });
                            }
                        }
                    }
                }
                None
            })
        };

        match plan {
            RestorePlan::ActivateExistingSingleton {
                group_id, slot_id, ..
            } => self.workspace.activate_tab(group_id, slot_id).is_ok(),
            RestorePlan::RestoreSingleTab { payload, target } => {
                let cid = delegate
                    .restore_from_snapshot(&payload)
                    .unwrap_or(payload.content_id);
                self.workspace
                    .add_tab(target.group_id, cid, payload.pinned)
                    .is_ok()
            }
            RestorePlan::RestoreBatchTabs { items, .. } => {
                let mut restored_any = false;
                for item in items {
                    if let BatchRestoreItemPlan::RestoreTab { payload, target } = item {
                        let cid = delegate
                            .restore_from_snapshot(&payload)
                            .unwrap_or(payload.content_id);
                        if self
                            .workspace
                            .add_tab(target.group_id, cid, payload.pinned)
                            .is_ok()
                        {
                            restored_any = true;
                        }
                    }
                }
                restored_any
            }
            RestorePlan::RestoreNestedWorkbench {
                title,
                body_tree,
                target,
                ..
            } => self
                .workspace
                .add_nested_tab(target.group_id, body_tree, title)
                .is_ok(),
            RestorePlan::RecreateWindow { payloads, .. } => {
                let target_group = self.workspace.focused_group_id();
                let mut restored_any = false;
                for payload in payloads {
                    let cid = delegate
                        .restore_from_snapshot(&payload)
                        .unwrap_or(payload.content_id);
                    if self
                        .workspace
                        .add_tab(target_group, cid, payload.pinned)
                        .is_ok()
                    {
                        restored_any = true;
                    }
                }
                restored_any
            }
            RestorePlan::NoAvailableTarget => false,
        }
    }

    #[must_use]
    pub const fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub fn workspace_mut(&mut self) -> &mut Workspace {
        &mut self.workspace
    }

    #[must_use]
    pub const fn config(&self) -> &WorkspaceShellConfig {
        &self.config
    }

    pub fn config_mut(&mut self) -> &mut WorkspaceShellConfig {
        &mut self.config
    }

    #[must_use]
    pub const fn stable_content_mount_key(content_id: ContentId) -> u64 {
        0x5753_434D_0000_0000u64 ^ content_id.raw().wrapping_mul(0x9E37_79B9_7F4A_7C15u64)
    }

    #[must_use]
    pub const fn content_fault_retry_key(&self, content_id: ContentId) -> u64 {
        mix_key(
            self.config.base_key ^ 0x4641_554C,
            Self::stable_content_mount_key(content_id),
        )
    }

    #[must_use]
    pub fn faulted_content_summary(&self, content_id: ContentId) -> Option<&str> {
        self.faulted_contents.get(&content_id).map(String::as_str)
    }

    pub fn mark_content_faulted(&mut self, content_id: ContentId, summary: impl Into<String>) {
        self.faulted_contents.insert(content_id, summary.into());
    }

    pub fn clear_content_fault(&mut self, content_id: ContentId) -> bool {
        self.faulted_contents.remove(&content_id).is_some()
    }

    #[must_use]
    pub fn faulted_content_ids(&self) -> Vec<ContentId> {
        let mut ids: Vec<ContentId> = self.faulted_contents.keys().copied().collect();
        ids.sort_by_key(|id| id.raw());
        ids
    }

    #[must_use]
    pub fn group_node_key(&self, group_id: WorkspaceNodeId) -> u64 {
        mix_key(self.config.base_key ^ 0x4752_5000, group_id.raw())
    }

    #[must_use]
    pub fn split_node_key(&self, split_id: WorkspaceNodeId) -> u64 {
        mix_key(self.config.base_key ^ 0x5350_4C00, split_id.raw())
    }

    #[must_use]
    pub fn tab_strip_node_key(&self, group_id: WorkspaceNodeId) -> u64 {
        mix_key(self.group_node_key(group_id), 0x5441_4253)
    }

    #[must_use]
    pub fn overflow_popup_node_key(&self, group_id: WorkspaceNodeId) -> u64 {
        mix_key(self.group_node_key(group_id), 0x4F56_464C)
    }

    #[must_use]
    pub fn is_split(&self) -> bool {
        matches!(self.workspace.root(), LayoutNode::Split(_))
    }

    #[must_use]
    pub fn is_shell_fused(&self) -> bool {
        self.config.enable_shell_fusion && self.workspace.policy().shell_fusion && !self.is_split()
    }

    #[must_use]
    pub const fn chrome_collapse_state(&self) -> &ChromeCollapseState {
        &self.chrome_collapse
    }

    #[must_use]
    pub const fn is_window_content_overlay_active(&self) -> bool {
        self.window_content_overlay_active
    }

    pub fn set_window_content_overlay_active(&mut self, active: bool) {
        self.window_content_overlay_active = active;
        if active {
            self.tab_drag = None;
            self.overflow_menu_group = None;
        }
    }

    #[must_use]
    pub const fn is_modal_active(&self) -> bool {
        self.modal_active
    }

    pub fn set_modal_active(&mut self, active: bool) {
        self.modal_active = active;
        if active {
            self.tab_drag = None;
            self.overflow_menu_group = None;
        }
    }

    #[must_use]
    pub const fn is_docking_overlay_active(&self) -> bool {
        self.docking_overlay_active
    }

    pub fn set_docking_overlay_active(&mut self, active: bool) {
        self.docking_overlay_active = active;
        if active {
            self.chrome_collapse.force_expand();
        }
    }

    pub fn set_dock_forbid_cursor(&mut self, forbidden: bool) {
        self.dock_forbid_cursor_active = forbidden;
    }

    #[must_use]
    pub const fn dock_cursor_override(&self) -> Option<CursorKind> {
        if self.dock_forbid_cursor_active {
            Some(CursorKind::NotAllowed)
        } else {
            None
        }
    }

    #[must_use]
    pub fn is_underlying_interaction_blocked(&self) -> bool {
        self.window_content_overlay_active || self.modal_active
    }

    #[must_use]
    pub fn is_hover_preview_suppressed(&self) -> bool {
        self.hover_preview_suppressed_override
            || self.docking_overlay_active
            || self.has_open_context_menu()
            || self.tab_drag.is_some_and(|session| session.dragging)
    }

    pub fn set_hover_preview_suppressed(&mut self, suppressed: bool) {
        self.hover_preview_suppressed_override = suppressed;
    }

    #[must_use]
    pub const fn title_bar_drag_action(&self) -> TitleBarDragAction {
        if self.live_window_count <= 1 {
            TitleBarDragAction::OsNativeMove
        } else {
            TitleBarDragAction::LiveWholeWindowDock
        }
    }

    #[must_use]
    pub const fn title_bar_drag_mode_for_window_count(
        &self,
        live_window_count: usize,
    ) -> MultiWindowTitleBarDragMode {
        resolve_title_bar_drag_mode(live_window_count)
    }

    pub fn set_live_window_count(&mut self, live_window_count: usize) {
        self.live_window_count = live_window_count.max(1);
    }

    #[must_use]
    pub const fn live_window_count(&self) -> usize {
        self.live_window_count
    }

    #[must_use]
    pub const fn uses_software_drag(&self) -> bool {
        resolve_title_bar_drag_mode(self.live_window_count).uses_software_drag()
    }

    #[must_use]
    pub fn snapshot_layout_metrics(&self) -> SnapshotLayoutMetrics {
        let fused = self.is_shell_fused();
        let tab_bar_height_dp = if fused {
            f64::from(self.config.fused_title_bar_height)
        } else {
            f64::from(self.config.embedded_tab_bar_height)
        };
        let top_chrome_offset_dp = if fused {
            0.0
        } else {
            self.config.split_title_bar_height
        };
        let tab_list_reserve = WORKSPACE_TAB_LIST_BUTTON_WIDTH + WORKSPACE_STRIP_BUTTON_GAP;
        let left_controls_reserve_dp = if self.workspace.policy().vertical_tabs {
            0.0
        } else if fused {
            let pill_reserve = if self.config.show_workspace_switcher_pill {
                WORKSPACE_SWITCHER_PILL_WIDTH + 12.0
            } else {
                0.0
            };
            pill_reserve.max(SHELL_CHROME_LEFT_INSET) + tab_list_reserve
        } else {
            tab_list_reserve
        };
        let right_controls_reserve_dp = if fused {
            self.config.caption_buttons.total_width()
        } else {
            0.0
        };
        let tab_sizing = self.config.tab_sizing.sanitized();
        let tab_width_mode = match tab_sizing.mode {
            TabWidthModePreference::Adaptive => SnapshotTabWidthMode::Adaptive,
            TabWidthModePreference::Fixed => SnapshotTabWidthMode::Fixed,
        };
        let mut group_tab_scroll_x_dp =
            std::collections::HashMap::with_capacity(self.tab_scroll_offsets.len());
        for (&group_id, &offset) in &self.tab_scroll_offsets {
            group_tab_scroll_x_dp.insert(group_id, offset);
        }
        SnapshotLayoutMetrics {
            tab_bar_height_dp,
            nested_inset_dp: 0.0,
            top_chrome_offset_dp,
            nested_tab_bar_height_dp: self.config.embedded_tab_bar_height,
            left_controls_reserve_dp,
            right_controls_reserve_dp,
            tab_width_mode,
            tab_fixed_width_dp: tab_sizing.clamped_fixed_width(),
            tab_min_width_dp: tab_sizing.min_width,
            tab_max_width_dp: tab_sizing.max_width,
            pinned_tab_width_dp: WORKSPACE_PINNED_TAB_WIDTH,
            allow_add_tab: self.config.allow_add_tab,
            tab_scroll_x_dp: 0.0,
            group_tab_scroll_x_dp,
            vertical_strip_width_dp: self.workspace.policy().effective_vertical_strip_width_dp(),
        }
    }

    #[must_use]
    pub fn window_snapshot_descriptor(&self, bounds: LayoutRect) -> WorkspaceWindowDescriptor {
        WorkspaceWindowDescriptor::new(
            self.workspace.window_id(),
            self.workspace.is_main_window(),
            bounds,
            self.workspace.clone(),
            self.snapshot_layout_metrics(),
        )
    }

    #[must_use]
    pub fn live_window_entry(&self, bounds: LayoutRect) -> LiveWindowEntry {
        self.window_snapshot_descriptor(bounds).into_live_entry()
    }

    #[must_use]
    pub const fn active_tab_drag(&self) -> Option<ShellTabDragSession> {
        self.tab_drag
    }

    #[must_use]
    pub const fn hovered_close_slot(&self) -> Option<(WorkspaceNodeId, SlotId)> {
        self.hovered_close_slot
    }

    #[must_use]
    pub const fn open_overflow_menu_group(&self) -> Option<WorkspaceNodeId> {
        self.overflow_menu_group
    }

    #[must_use]
    pub fn tab_scroll_offset(&self, group_id: WorkspaceNodeId) -> f32 {
        self.tab_scroll_offsets
            .get(&group_id)
            .copied()
            .unwrap_or(0.0)
    }

    #[must_use]
    pub fn last_fused_layout(&self) -> Option<&FusedTitleBarLayout> {
        self.last_fused_layout.as_ref()
    }

    pub fn set_title_bar_inline_slot_spec(&mut self, spec: Option<TitleBarInlineSlotSpec>) {
        if spec.is_none() {
            self.last_inline_slot_docked = false;
        }
        self.inline_slot_spec = spec;
    }

    #[must_use]
    pub fn title_bar_inline_slot_rect(&self) -> Option<Rect> {
        self.last_fused_layout
            .as_ref()
            .and_then(|layout| layout.inline_slot_rect)
    }

    #[must_use]
    pub const fn is_title_bar_inline_slot_docked(&self) -> bool {
        self.last_inline_slot_docked
    }

    #[must_use]
    pub fn last_vertical_strip_layout(&self) -> Option<&VerticalTabStripLayout> {
        self.last_vertical_strip_layout.as_ref()
    }

    #[must_use]
    pub const fn is_vertical_hover_flyout_open(&self) -> bool {
        self.vertical_hover_state.flyout_open
    }

    #[must_use]
    pub const fn vertical_hover_state(&self) -> VerticalTabStripHoverState {
        self.vertical_hover_state
    }

    #[must_use]
    pub const fn is_vertical_hover_flyout_steady(&self) -> bool {
        self.vertical_hover_state.is_expand_steady()
    }

    #[must_use]
    pub const fn is_vertical_hover_locked(&self) -> bool {
        self.context_menu.is_open()
            || self.color_group_editor.is_some()
            || self.tab_actions_flyout.open
            || self.workspace_spaces_flyout.open
            || self.tab_drag.is_some()
            || self.vertical_resize_drag.is_some()
            || self.docking_overlay_active
    }

    fn pointer_in_vertical_strip_zone(&self, pos: Vec2) -> bool {
        if !self.workspace.policy().vertical_tabs || self.workspace.policy().vertical_strip_pinned {
            return false;
        }
        let collapsed_w = VERTICAL_STRIP_COLLAPSED_WIDTH;
        let flyout_w = self.workspace.policy().clamped_vertical_strip_width_dp();
        let top_y = if self.is_shell_fused() {
            0.0
        } else {
            self.config.split_title_bar_height
        };
        let hit_w = if self.vertical_hover_state.flyout_open {
            flyout_w
        } else {
            collapsed_w
        };
        pos.x >= 0.0 && pos.x <= hit_w && pos.y >= top_y && pos.y <= self.last_viewport.height()
    }

    pub fn advance_vertical_hover(&mut self, dt_ms: f32) -> bool {
        if !self.workspace.policy().vertical_tabs || self.workspace.policy().vertical_strip_pinned {
            if self.vertical_hover_state.flyout_open {
                self.vertical_hover_state.force_close();
                return true;
            }
            return false;
        }
        let pointer_inside = self
            .last_pointer_pos
            .is_some_and(|p| self.pointer_in_vertical_strip_zone(p));
        let locked = self.is_vertical_hover_locked();
        self.vertical_hover_state
            .advance(dt_ms, pointer_inside, locked)
    }

    pub fn toggle_vertical_tabs(&mut self) -> bool {
        self.vertical_hover_state.force_close();
        let _ = self.finish_vertical_resize_drag();
        self.workspace.toggle_vertical_tabs()
    }

    pub fn toggle_vertical_strip_pinned(&mut self) -> bool {
        self.vertical_hover_state.force_close();
        self.workspace.toggle_vertical_strip_pinned()
    }

    pub fn execute_command<D: WorkspaceDelegate>(
        &mut self,
        command: &WorkspaceCommand,
        delegate: &mut D,
    ) -> bool {
        match command {
            WorkspaceCommand::ToggleVerticalTabs => {
                self.toggle_vertical_tabs();
                true
            }
            WorkspaceCommand::ToggleVerticalStripPinned => {
                self.toggle_vertical_strip_pinned();
                true
            }
            WorkspaceCommand::RestoreLastClosed => self.reopen_last_closed(delegate),
            _ => false,
        }
    }

    #[must_use]
    pub fn rendered_top_inset(&self, group_id: WorkspaceNodeId) -> Option<f32> {
        self.rendered_top_insets.get(&group_id).copied()
    }

    #[must_use]
    pub fn rendered_depth_metrics(&self, group_id: WorkspaceNodeId) -> Option<NestedFrameMetrics> {
        self.rendered_depth_tokens.get(&group_id).copied()
    }

    pub fn flush_pending_split_commits(&mut self) -> bool {
        let commits: Vec<PendingSplitCommit> = {
            let mut guard = self
                .pending_split_commits
                .lock()
                .expect("split commit lock");
            core::mem::take(&mut *guard)
        };
        if commits.is_empty() {
            return false;
        }
        let mut changed = false;
        for item in commits {
            if let Some(split) = self.workspace.root().find_split(item.split_id) {
                if item.divider_index + 1 < split.weights.len() {
                    let pair_sum =
                        split.weights[item.divider_index] + split.weights[item.divider_index + 1];
                    let target_first = pair_sum * item.new_first_ratio;
                    let delta = target_first - split.weights[item.divider_index];
                    if delta.abs() > 1e-6
                        && self
                            .workspace
                            .commit_split_weights(item.split_id, item.divider_index, delta)
                            .is_ok()
                    {
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    pub fn handle_event<D: WorkspaceDelegate>(
        &mut self,
        event: &AppEvent,
        ctx: &mut AppContext,
        delegate: &mut D,
    ) -> WorkspaceShellEventOutcome {
        let mut outcome = WorkspaceShellEventOutcome::default();
        if self.flush_pending_split_commits() {
            outcome.dirty |= DirtyFlags::LAYOUT;
        }

        if self.is_split() && self.chrome_collapse.phase() != ChromeCollapsePhase::Expanded {
            self.chrome_collapse.force_expand();
            outcome.dirty |= DirtyFlags::LAYOUT;
        }

        let clock_advanced = self.sync_chrome_collapse_clock(ctx.time);
        if clock_advanced {
            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }

        self.clock_ms = (ctx.time.max(0.0) * 1000.0).round() as u64;
        self.window_scale_factor = ctx.effective_scale();
        self.overlay_corner_radius = ctx
            .corner_context()
            .resolve_role(unbound_theme::CornerRole::Overlay)
            .radii[0];
        if !self.docking_preview_motion.is_active() {
            self.last_docking_preview_clock_secs = Some(ctx.time);
        }

        match event {
            AppEvent::Tick { dt } => {
                let dt_ms = (*dt * 1000.0).max(0.0);
                if !clock_advanced && self.step_chrome_collapse(dt_ms) {
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
                if self.advance_vertical_hover(dt_ms) {
                    outcome.dirty |= DirtyFlags::PAINT;
                }
                let motion_policy = ctx.motion_policy();
                self.last_motion_policy = motion_policy;
                let mut tab_reorder_dirty = false;
                for motion in self.tab_reorder_motions.values_mut() {
                    if motion.state.is_animating() {
                        let _ = motion.state.step(*dt, motion_policy);
                        tab_reorder_dirty = true;
                    }
                }
                if tab_reorder_dirty {
                    outcome.dirty |= DirtyFlags::PAINT;
                }
                if self.docking_preview_motion.is_active() {
                    let prev_state = self.docking_preview_motion.current_render_state();
                    let still_animating = self.docking_preview_motion.step(*dt, motion_policy);
                    self.last_docking_preview_clock_secs = Some(ctx.time);
                    if still_animating
                        || self.docking_preview_motion.current_render_state() != prev_state
                    {
                        outcome.dirty |= DirtyFlags::PAINT;
                    }
                } else {
                    self.last_docking_preview_clock_secs = Some(ctx.time);
                }
                if let Some(session) = self.tab_drag
                    && session.dragging
                {
                    let cursor = Point2D::new(
                        f64::from(session.current_pos.x),
                        f64::from(session.current_pos.y),
                    );
                    if self.drag_bridge_mode == WorkspaceShellDragBridgeMode::MultiWindowHostBridge
                    {
                        self.pending_drag_commands
                            .push(WorkspaceShellDragCommand::Update {
                                source_window: self.workspace.window_id(),
                                cursor_local: cursor,
                                modifiers: self.current_modifiers,
                                now_ms: self.clock_ms,
                                scale_factor: self.window_scale_factor,
                            });
                    } else if self.advance_live_drag_step(cursor, delegate) {
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    }
                    if self.sync_slow_drag_group_preview() {
                        outcome.dirty |= DirtyFlags::PAINT;
                    }
                    self.schedule_slow_drag_dwell_wake(ctx);
                } else {
                    self.cancel_slow_drag_dwell_wake(ctx);
                }
            }
            AppEvent::WindowFocused(false) | AppEvent::PointerCancel { .. } => {
                let cleared_pressed = self.pressed_tab_strip_node.take().is_some();
                let cleared_hovered = self.hovered_tab_strip_node.take().is_some();
                let cleared_close = self.hovered_close_slot.take().is_some();
                let cleared_v_resize_hover =
                    core::mem::take(&mut self.hovered_vertical_resize_edge);
                let had_v_resize_drag = self.vertical_resize_drag.is_some();
                if cleared_pressed
                    || cleared_hovered
                    || cleared_close
                    || cleared_v_resize_hover
                    || had_v_resize_drag
                {
                    outcome.dirty |= DirtyFlags::PAINT;
                }
                if self.tab_drag.is_some()
                    || self.docking_overlay_active
                    || self.multi_split_gutter_drag.is_some()
                    || had_v_resize_drag
                {
                    let reason = if self.multi_split_gutter_drag.is_some() || had_v_resize_drag {
                        DragCancelReason::SplitResizeFocusLost
                    } else {
                        DragCancelReason::CaptureLost
                    };
                    self.cancel_slow_drag_dwell_wake(ctx);
                    self.cancel_shell_drag(reason);
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
            }
            AppEvent::DragStart { pos, .. } | AppEvent::Drag { pos, .. } => {
                self.last_pointer_pos = Some(*pos);
                if self.update_vertical_resize_drag(pos.x) {
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }
                if self.handle_multi_split_gutter_move(*pos) {
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                } else if !self.is_underlying_interaction_blocked() {
                    if self.advance_shell_tab_drag(*pos, 0.0, delegate) {
                        self.schedule_slow_drag_dwell_wake(ctx);
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    }
                } else if self.tab_drag.is_some() {
                    self.cancel_slow_drag_dwell_wake(ctx);
                    self.cancel_shell_drag(DragCancelReason::CaptureLost);
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
                if self.step_chrome_collapse(0.0) {
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
            }
            AppEvent::DragEnd {
                button: PointerButton::Left,
                ..
            } => {
                if self.pressed_tab_strip_node.take().is_some() {
                    outcome.dirty |= DirtyFlags::PAINT;
                }
                let resize_done = self.finish_vertical_resize_drag();
                self.cancel_slow_drag_dwell_wake(ctx);
                if resize_done
                    || self.finish_multi_split_gutter_drag()
                    || self.commit_shell_tab_drag(delegate)
                {
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
            }
            AppEvent::PointerMove { pos, hovered } => {
                self.last_pointer_pos = Some(*pos);
                self.hovered_close_slot = hovered.and_then(|node| self.resolve_close_node(node));

                let next_v_slot = hovered
                    .and_then(|node| {
                        self.resolve_tab_card_node(node)
                            .or_else(|| self.resolve_close_node(node))
                    })
                    .map(|(_, sid)| sid.raw());
                let next_v_add = hovered
                    .and_then(|node| self.resolve_add_button_node(node))
                    .is_some();
                let v_group_key = self.group_node_key(self.workspace.focused_group_id());
                let next_v_pin = *hovered == Some(vertical_tab_pin_toggle_node(v_group_key));
                let next_v_resize = *hovered == Some(vertical_tab_resize_edge_node(v_group_key));
                let next_tab_strip_hover =
                    hovered.filter(|node| self.is_tab_strip_pointer_node(*node));
                let next_v_cg = hovered
                    .and_then(|node| {
                        self.resolve_color_group_header_node(node)
                            .or_else(|| self.resolve_color_group_add_node(node))
                            .or_else(|| self.resolve_color_group_edit_node(node))
                    })
                    .map(|(_, cg_id)| cg_id.raw());
                if next_v_slot != self.hovered_vertical_slot_id
                    || next_v_add != self.hovered_vertical_add_button
                    || next_tab_strip_hover != self.hovered_tab_strip_node
                    || next_v_pin != self.hovered_vertical_pin_button
                    || next_v_resize != self.hovered_vertical_resize_edge
                    || next_v_cg != self.hovered_vertical_color_group_id
                {
                    self.hovered_vertical_slot_id = next_v_slot;
                    self.hovered_vertical_add_button = next_v_add;
                    self.hovered_tab_strip_node = next_tab_strip_hover;
                    self.hovered_vertical_pin_button = next_v_pin;
                    self.hovered_vertical_resize_edge = next_v_resize;
                    self.hovered_vertical_color_group_id = next_v_cg;
                    outcome.dirty |= DirtyFlags::PAINT;
                }

                if self.update_vertical_resize_drag(pos.x) {
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }
                if self.advance_vertical_hover(0.0) {
                    outcome.dirty |= DirtyFlags::PAINT;
                }

                if self.handle_multi_split_gutter_move(*pos) {
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                } else if !self.is_underlying_interaction_blocked() {
                    if self.advance_shell_tab_drag(*pos, 0.0, delegate) {
                        self.schedule_slow_drag_dwell_wake(ctx);
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    }
                } else if self.tab_drag.is_some() {
                    self.cancel_slow_drag_dwell_wake(ctx);
                    self.cancel_shell_drag(DragCancelReason::CaptureLost);
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }

                if self.step_chrome_collapse(0.0) {
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
            }
            AppEvent::PointerDown {
                button: PointerButton::Right,
                ..
            } => {
                if self.tab_drag.is_some()
                    || self.docking_overlay_active
                    || self.multi_split_gutter_drag.is_some()
                {
                    self.cancel_slow_drag_dwell_wake(ctx);
                    self.cancel_shell_drag(DragCancelReason::RightButtonCancel);
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }
            }
            AppEvent::ContextMenu { node, pos } => {
                if !self.is_underlying_interaction_blocked() {
                    let already_open_for_node = self.context_menu.is_open_for_anchor(*node);
                    if !already_open_for_node
                        && self.open_context_menu_for_node(*node, *pos, delegate)
                    {
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }
            }
            AppEvent::ContextMenuAction { menu, path } => {
                if self
                    .context_menu
                    .matches_menu_key(*menu, self.context_menu_key())
                {
                    if let Some(action) = self.context_menu.activate_path(path) {
                        self.execute_context_action(action, delegate, &mut outcome);
                    }
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }
            }
            AppEvent::PointerDown {
                pos,
                target,
                button: PointerButton::Left,
                click_count,
                ..
            } => {
                self.last_pointer_pos = Some(*pos);
                if self.color_group_editor.is_some() {
                    let in_popover = self
                        .last_color_group_editor_rect
                        .is_some_and(|r| r.contains_point(*pos))
                        || target.is_some_and(|n| self.is_color_group_editor_node(n));
                    if !in_popover {
                        if let Some(mut editor) = self.color_group_editor.take() {
                            let _ = editor.title_edit.commit();
                            let new_title = editor.title_edit.value().to_owned();
                            let _ = self.workspace.rename_color_group(
                                editor.group_id,
                                editor.color_group_id,
                                new_title,
                            );
                        }
                        self.last_color_group_editor_rect = None;
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }
                let Some(hit_node) = *target else {
                    return outcome;
                };

                if self.is_underlying_interaction_blocked() {
                    let cleared_pressed = self.pressed_tab_strip_node.take().is_some();
                    let cleared_hovered = self.hovered_tab_strip_node.take().is_some();
                    if cleared_pressed || cleared_hovered {
                        outcome.dirty |= DirtyFlags::PAINT;
                    }
                    self.cancel_slow_drag_dwell_wake(ctx);
                    self.cancel_shell_drag(DragCancelReason::CaptureLost);
                    if hit_node == WORKSPACE_CONTENT_OVERLAY_NODE_KEY {
                        outcome.handled = true;
                    }
                    return outcome;
                }

                let next_pressed_node =
                    self.is_tab_strip_pointer_node(hit_node).then_some(hit_node);
                if self.pressed_tab_strip_node != next_pressed_node {
                    self.pressed_tab_strip_node = next_pressed_node;
                    outcome.dirty |= DirtyFlags::PAINT;
                }

                if let Some((split_id, divider_index)) =
                    self.resolve_multi_split_gutter_node(hit_node)
                {
                    if *click_count >= 2 {
                        self.multi_split_gutter_drag = None;
                        self.equalize_multi_split_pair(split_id, divider_index);
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if let Some((bounds, horizontal)) =
                        self.multi_split_bounds.get(&split_id).copied()
                    {
                        if let Some(split) = self.workspace.root().find_split(split_id) {
                            let baseline_weights = split.weights.clone();
                            let gutter_total =
                                split.children.len().saturating_sub(1) as f32 * SPLIT_HANDLE;
                            let usable_extent = if horizontal {
                                (bounds.width() - gutter_total).max(1.0)
                            } else {
                                (bounds.height() - gutter_total).max(1.0)
                            };
                            let axis_pos = if horizontal { pos.x } else { pos.y };
                            if let Ok(mut coord) = self.drag_coordinator.lock() {
                                let _ = coord.begin_split_resize(
                                    self.workspace.window_id(),
                                    split_id,
                                    divider_index,
                                    baseline_weights.clone(),
                                    self.clock_ms,
                                    1.0,
                                );
                            }
                            self.multi_split_gutter_drag = Some(MultiSplitGutterDrag {
                                split_id,
                                divider_index,
                                horizontal,
                                start_axis_pos: axis_pos,
                                usable_extent,
                                baseline_weights,
                                snapped: false,
                            });
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::PAINT;
                            return outcome;
                        }
                    }
                }

                if self.workspace.policy().vertical_tabs
                    && self.workspace.policy().vertical_strip_pinned
                {
                    let v_group_key = self.group_node_key(self.workspace.focused_group_id());
                    if hit_node == vertical_tab_resize_edge_node(v_group_key) {
                        if *click_count >= 2 {
                            let _ = self.finish_vertical_resize_drag();
                            self.workspace
                                .set_vertical_strip_width_dp(VERTICAL_STRIP_DEFAULT_WIDTH);
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                        let start_w = self.workspace.policy().clamped_vertical_strip_width_dp();
                        let acquired = match self.drag_coordinator.lock() {
                            Ok(mut coord) => coord
                                .begin_split_resize(
                                    self.workspace.window_id(),
                                    self.workspace.focused_group_id(),
                                    usize::MAX,
                                    vec![f64::from(start_w)],
                                    self.clock_ms,
                                    self.window_scale_factor.max(1.0),
                                )
                                .is_ok(),
                            Err(_) => true,
                        };
                        if acquired {
                            self.vertical_resize_drag = Some((pos.x, start_w));
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::PAINT;
                        }
                        return outcome;
                    }
                }

                if let Some((group_id, slot_id)) = self.resolve_close_node(hit_node) {
                    self.hovered_close_slot = Some((group_id, slot_id));
                    self.tab_drag = None;
                    outcome.handled = true;
                    return outcome;
                }

                if let Some((group_id, cg_id)) = self.resolve_color_group_header_node(hit_node)
                    && let Some(first_slot) = self
                        .workspace
                        .root()
                        .find_group(group_id)
                        .and_then(|g| g.color_group_slot_ids(cg_id).first().copied())
                {
                    let is_vertical = self.workspace.policy().vertical_tabs
                        && group_id == self.workspace.focused_group_id();
                    self.tab_drag = Some(ShellTabDragSession {
                        group_id,
                        slot_id: first_slot,
                        color_group_id: Some(cg_id),
                        is_vertical,
                        press_pos: *pos,
                        current_pos: *pos,
                        dragging: false,
                    });
                    outcome.handled = true;
                    return outcome;
                }

                if let Some((group_id, slot_id)) = self.resolve_tab_card_node(hit_node) {
                    let is_vertical = self.workspace.policy().vertical_tabs
                        && group_id == self.workspace.focused_group_id();
                    self.tab_drag = Some(ShellTabDragSession {
                        group_id,
                        slot_id,
                        color_group_id: None,
                        is_vertical,
                        press_pos: *pos,
                        current_pos: *pos,
                        dragging: false,
                    });
                    outcome.handled = true;
                    return outcome;
                }
            }
            AppEvent::PointerUp {
                button: PointerButton::Left,
                ..
            } => {
                if self.pressed_tab_strip_node.take().is_some() {
                    outcome.dirty |= DirtyFlags::PAINT;
                }
                let resize_done = self.finish_vertical_resize_drag();
                self.cancel_slow_drag_dwell_wake(ctx);
                if resize_done
                    || self.finish_multi_split_gutter_drag()
                    || self.commit_shell_tab_drag(delegate)
                {
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
            }
            AppEvent::DoubleClick { node, .. } => {
                if !self.is_underlying_interaction_blocked() {
                    if let Some((split_id, divider_index)) =
                        self.resolve_multi_split_gutter_node(*node)
                    {
                        self.multi_split_gutter_drag = None;
                        self.equalize_multi_split_pair(split_id, divider_index);
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if self.workspace.policy().vertical_tabs
                        && self.workspace.policy().vertical_strip_pinned
                    {
                        let v_group_key = self.group_node_key(self.workspace.focused_group_id());
                        if *node == vertical_tab_resize_edge_node(v_group_key) {
                            let _ = self.finish_vertical_resize_drag();
                            self.workspace
                                .set_vertical_strip_width_dp(VERTICAL_STRIP_DEFAULT_WIDTH);
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                    }
                }
            }
            AppEvent::Click { node, .. } => {
                if !self.faulted_contents.is_empty() {
                    let matched_content = self
                        .faulted_contents
                        .keys()
                        .copied()
                        .find(|cid| self.content_fault_retry_key(*cid) == *node);
                    if let Some(content_id) = matched_content {
                        self.clear_content_fault(content_id);
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }

                if self.color_group_editor.is_some() {
                    let input_key = self.color_group_editor_input_key();
                    if let Some(action) =
                        ColorGroupEditorAction::from_node_key(self.config.base_key, *node)
                    {
                        if let Some(editor) = self.color_group_editor.take() {
                            match action {
                                ColorGroupEditorAction::NewTabInGroup => {
                                    if let Some(new_cid) = delegate.create_default_content()
                                        && let Ok(new_slot_id) =
                                            self.workspace.add_tab(editor.group_id, new_cid, false)
                                    {
                                        let _ = self.workspace.add_slot_to_color_group(
                                            editor.group_id,
                                            new_slot_id,
                                            editor.color_group_id,
                                        );
                                    }
                                }
                                ColorGroupEditorAction::Ungroup => {
                                    let _ = self.workspace.ungroup_color_group(
                                        editor.group_id,
                                        editor.color_group_id,
                                    );
                                }
                                ColorGroupEditorAction::CloseGroupTabs
                                | ColorGroupEditorAction::DeleteGroup => {
                                    self.close_color_group_for_editor(
                                        editor.group_id,
                                        editor.color_group_id,
                                        delegate,
                                        &mut outcome,
                                    );
                                }
                                ColorGroupEditorAction::MoveGroupToNewWindow => {
                                    self.enqueue_move_color_group_to_new_window(
                                        editor.group_id,
                                        editor.color_group_id,
                                    );
                                }
                            }
                        }
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if *node == input_key {
                        if let Some(editor) = self.color_group_editor.as_mut() {
                            let _ = editor.title_edit.begin_edit();
                        }
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::PAINT;
                        return outcome;
                    }
                    for (idx, preset) in TabGroupColor::presets().into_iter().enumerate() {
                        if *node == self.color_group_editor_swatch_key(idx) {
                            if let Some(editor) = self.color_group_editor.as_mut() {
                                editor.selected_color = preset;
                                let group_id = editor.group_id;
                                let cg_id = editor.color_group_id;
                                let _ = self.workspace.recolor_color_group(group_id, cg_id, preset);
                            }
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                    }
                }

                if self.tab_actions_flyout.open {
                    let flyout_base = self.config.base_key;
                    if *node
                        == tab_actions_flyout_action_node(
                            flyout_base,
                            TabActionsTopAction::ToggleVerticalTabs,
                        )
                    {
                        self.toggle_vertical_tabs();
                        self.close_tab_actions_flyout();
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if *node
                        == tab_actions_flyout_action_node(
                            flyout_base,
                            TabActionsTopAction::ToggleHoverPreview,
                        )
                    {
                        self.hover_preview_suppressed_override =
                            !self.hover_preview_suppressed_override;
                        self.tab_actions_flyout.hover_preview_suppressed =
                            self.hover_preview_suppressed_override;
                        self.close_tab_actions_flyout();
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if *node
                        == tab_actions_flyout_action_node(
                            flyout_base,
                            TabActionsTopAction::OrganizeTabs,
                        )
                    {
                        if delegate.can_organize_tabs() {
                            let gid = self.workspace.focused_group_id();
                            let _ = delegate.organize_tabs(gid, &mut self.workspace);
                        }
                        self.close_tab_actions_flyout();
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if *node
                        == tab_actions_flyout_action_node(
                            flyout_base,
                            TabActionsTopAction::ManageWorkspaces,
                        )
                    {
                        self.close_tab_actions_flyout();
                        self.open_workspace_spaces_flyout();
                        outcome.manage_workspaces_requested = true;
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    let search_node = tab_actions_flyout_search_node(flyout_base);
                    if *node == search_box_clear_node(search_node) {
                        self.tab_actions_flyout.reduce_search(
                            Rect::new(0.0, 0.0, 280.0, TAB_ACTIONS_SEARCH_HEIGHT),
                            &SearchBoxEvent::ClickClear,
                        );
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if *node == search_node {
                        self.tab_actions_flyout.search.focused = true;
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::PAINT;
                        return outcome;
                    }
                    let rows = self.build_tab_flyout_rows(delegate);
                    if let Some(section) =
                        resolve_tab_actions_flyout_section_node(flyout_base, *node)
                    {
                        self.tab_actions_flyout.toggle_section(section);
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if let Some(close_idx) =
                        resolve_tab_actions_flyout_item_close_index(flyout_base, *node, rows.len())
                    {
                        if let Some(TabFlyoutRow {
                            kind: TabFlyoutRowKind::OpenTab(entry),
                            ..
                        }) = rows.get(close_idx)
                        {
                            if !entry.pinned {
                                let gid = WorkspaceNodeId::new(entry.group_id);
                                let sid = SlotId::new(entry.slot_id);
                                self.close_tab_internal(gid, sid, delegate, &mut outcome);
                                let updated_rows = self.build_tab_flyout_rows(delegate);
                                if let Some(h) = self.tab_actions_flyout.highlighted_row {
                                    if updated_rows.is_empty() {
                                        self.tab_actions_flyout.highlighted_row = None;
                                    } else if h >= updated_rows.len() {
                                        self.tab_actions_flyout.highlighted_row =
                                            Some(updated_rows.len() - 1);
                                    }
                                }
                                outcome.handled = true;
                                outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                                return outcome;
                            }
                        }
                    }
                    for (idx, row) in rows.iter().enumerate() {
                        if *node == tab_actions_flyout_item_node(flyout_base, idx)
                            && row.is_interactive()
                        {
                            if let TabFlyoutRowKind::SectionHeader { section, .. } = row.kind {
                                self.tab_actions_flyout.toggle_section(section);
                            } else {
                                self.activate_tab_flyout_row(row, delegate, &mut outcome);
                            }
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                    }
                }

                if self.workspace_spaces_flyout.open {
                    let flyout_base = self.config.base_key;
                    if *node == workspace_spaces_flyout_new_space_node(flyout_base) {
                        let next_num = self.space_manager.spaces().len() + 1;
                        self.workspace_spaces_flyout
                            .begin_create(format!("Workspace {next_num}"));
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if *node == workspace_spaces_flyout_cancel_node(flyout_base) {
                        self.workspace_spaces_flyout.cancel_edit();
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if *node == workspace_spaces_flyout_save_node(flyout_base) {
                        let _ = self.commit_workspace_spaces_flyout_edit();
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                    if *node == workspace_spaces_flyout_name_input_node(flyout_base) {
                        let _ = self.workspace_spaces_flyout.name_input.begin_edit();
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::PAINT;
                        return outcome;
                    }
                    for (idx, icon) in WorkspaceSpaceIcon::presets().iter().enumerate() {
                        if *node == workspace_spaces_flyout_icon_node(flyout_base, idx) {
                            self.workspace_spaces_flyout.draft_icon = *icon;
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::PAINT;
                            return outcome;
                        }
                    }
                    for (idx, preset) in TabGroupColor::presets().iter().enumerate() {
                        if *node == workspace_spaces_flyout_color_node(flyout_base, idx) {
                            self.workspace_spaces_flyout.draft_color = *preset;
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::PAINT;
                            return outcome;
                        }
                    }
                    let entries = self.build_workspace_space_flyout_entries();
                    for entry in &entries {
                        if *node == workspace_spaces_flyout_item_node(flyout_base, entry.id.raw()) {
                            if let Ok(Some(existing_win)) = self.switch_space_in_place(entry.id) {
                                outcome.focus_existing_window = Some(existing_win);
                            }
                            self.close_workspace_spaces_flyout();
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                        if *node
                            == workspace_spaces_flyout_new_win_node(flyout_base, entry.id.raw())
                        {
                            if let Some(existing_win) =
                                self.space_manager.active_window_for_space(entry.id)
                            {
                                outcome.focus_existing_window = Some(existing_win);
                            } else {
                                outcome.open_space_in_new_window = Some(entry.id);
                            }
                            self.close_workspace_spaces_flyout();
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                        if *node == workspace_spaces_flyout_edit_node(flyout_base, entry.id.raw()) {
                            self.workspace_spaces_flyout.begin_edit(entry);
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                        if *node == workspace_spaces_flyout_delete_node(flyout_base, entry.id.raw())
                            && !entry.is_default
                        {
                            if entry.is_active_in_current_window {
                                let default_id = self.space_manager.default_space_id();
                                let _ = self.switch_space_in_place(default_id);
                            }
                            let _ = self.space_manager.delete_space(entry.id);
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                    }
                }

                if let Some((group_id, slot_id)) = self.resolve_overflow_item_node(*node) {
                    if self.workspace.activate_tab(group_id, slot_id).is_ok() {
                        self.scroll_tab_into_view(group_id, slot_id);
                    }
                    self.overflow_menu_group = None;
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }

                if self.is_underlying_interaction_blocked() {
                    return outcome;
                }

                if *node == self.workspace_switcher_pill_key() {
                    self.toggle_workspace_spaces_flyout();
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }

                if self.workspace.policy().vertical_tabs {
                    let v_group_key = self.group_node_key(self.workspace.focused_group_id());
                    if *node == vertical_tab_pin_toggle_node(v_group_key) {
                        self.toggle_vertical_strip_pinned();
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }

                if let Some(group_id) = self.resolve_overflow_button_node(*node) {
                    let same_group = self.tab_actions_flyout.open
                        && self.tab_actions_flyout.tab_list_group_id == Some(group_id.raw());
                    if same_group {
                        self.tab_actions_flyout.close();
                        self.vertical_hover_state.locked_by_overlay =
                            self.is_vertical_hover_locked();
                    } else {
                        let anchor = self.resolve_tab_list_anchor_rect(group_id, *node, delegate);
                        self.overflow_menu_group = None;
                        let _ = self
                            .context_menu
                            .dismiss(ContextMenuDismissReason::Replaced);
                        self.color_group_editor = None;
                        self.tab_actions_flyout
                            .open_tab_list_anchored(anchor, group_id.raw());
                        if self.workspace.policy().vertical_tabs
                            && !self.workspace.policy().vertical_strip_pinned
                        {
                            self.vertical_hover_state.locked_by_overlay = true;
                        }
                    }
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }

                if let Some(group_id) = self.resolve_scroll_left_button_node(*node) {
                    if let Some(layout) = self.compute_strip_layout_for_group(group_id, delegate) {
                        let next_scroll = layout.step_scroll_left();
                        self.tab_scroll_offsets.insert(group_id, next_scroll);
                    }
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }

                if let Some(group_id) = self.resolve_scroll_right_button_node(*node) {
                    if let Some(layout) = self.compute_strip_layout_for_group(group_id, delegate) {
                        let next_scroll = layout.step_scroll_right();
                        self.tab_scroll_offsets.insert(group_id, next_scroll);
                    }
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }

                if let Some((group_id, cg_id)) = self.resolve_color_group_add_node(*node) {
                    if let Some(new_cid) = delegate.create_default_content()
                        && let Ok(new_slot_id) = self.workspace.add_tab(group_id, new_cid, false)
                    {
                        let _ =
                            self.workspace
                                .add_slot_to_color_group(group_id, new_slot_id, cg_id);
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    }
                    outcome.handled = true;
                    return outcome;
                }

                if let Some((group_id, cg_id)) = self.resolve_color_group_edit_node(*node) {
                    let anchor_pos = self.last_pointer_pos.unwrap_or(Vec2::new(64.0, 64.0));
                    if self.open_color_group_editor_for(group_id, cg_id, anchor_pos) {
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    }
                    outcome.handled = true;
                    return outcome;
                }

                if let Some((group_id, cg_id)) = self.resolve_color_group_header_node(*node) {
                    if self
                        .workspace
                        .toggle_color_group_collapsed(group_id, cg_id)
                        .is_ok()
                    {
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    }
                    outcome.handled = true;
                    return outcome;
                }

                if let Some(group_id) = self.resolve_add_button_node(*node) {
                    if self.context_menu.is_open_for_anchor(*node) {
                        let _ = self
                            .context_menu
                            .dismiss(ContextMenuDismissReason::ClickOutside);
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        outcome.handled = true;
                        return outcome;
                    }
                    let menu_ctx = TabAddMenuContext {
                        window_id: self.workspace.window_id(),
                        group_id,
                        is_vertical_tabs: self.workspace.policy().vertical_tabs,
                    };
                    let host_actions = delegate.add_tab_menu_items(&menu_ctx);
                    if !host_actions.is_empty() {
                        let items = build_host_menu_items(&host_actions);
                        let (anchor_rect, placement) = self.resolve_add_button_anchor(group_id);
                        if self
                            .context_menu
                            .open_anchored(
                                anchor_rect,
                                placement,
                                *node,
                                ShellContextMenuTarget::TabAdd { group_id },
                                Some(menu_ctx),
                                items,
                            )
                            .is_some()
                        {
                            self.close_tab_actions_flyout();
                            self.close_workspace_spaces_flyout();
                            self.color_group_editor = None;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        }
                    } else if let Some(new_cid) = delegate.create_default_content() {
                        if self.workspace.add_tab(group_id, new_cid, false).is_ok() {
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        }
                    }
                    outcome.handled = true;
                    return outcome;
                }

                if let Some(group_id) = self.resolve_add_dropdown_button_node(*node) {
                    if self.context_menu.is_open_for_anchor(*node) {
                        let _ = self
                            .context_menu
                            .dismiss(ContextMenuDismissReason::ClickOutside);
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        outcome.handled = true;
                        return outcome;
                    }
                    let menu_ctx = TabAddMenuContext {
                        window_id: self.workspace.window_id(),
                        group_id,
                        is_vertical_tabs: self.workspace.policy().vertical_tabs,
                    };
                    let host_actions = delegate.add_dropdown_menu_items(&menu_ctx);
                    if !host_actions.is_empty() {
                        let items = build_host_menu_items(&host_actions);
                        let (anchor_rect, placement) = self.resolve_add_dropdown_anchor(group_id);
                        if self
                            .context_menu
                            .open_anchored(
                                anchor_rect,
                                placement,
                                *node,
                                ShellContextMenuTarget::TabAddDropdown { group_id },
                                Some(menu_ctx),
                                items,
                            )
                            .is_some()
                        {
                            self.close_tab_actions_flyout();
                            self.close_workspace_spaces_flyout();
                            self.color_group_editor = None;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        }
                    }
                    outcome.handled = true;
                    return outcome;
                }

                if let Some((group_id, slot_id)) = self.resolve_close_node(*node) {
                    self.close_tab_internal(group_id, slot_id, delegate, &mut outcome);
                    outcome.handled = true;
                    return outcome;
                }

                if let Some((group_id, slot_id)) = self.resolve_tab_card_node(*node) {
                    if self.workspace.activate_tab(group_id, slot_id).is_ok() {
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    }
                    outcome.handled = true;
                    return outcome;
                }
            }
            AppEvent::ScrollChanged { target, offset } => {
                if self.workspace_spaces_flyout.open
                    && *target == workspace_spaces_flyout_scroll_node(self.config.base_key)
                {
                    self.workspace_spaces_flyout.scroll_y = offset.y.max(0.0);
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::PAINT;
                    return outcome;
                }
                if self.tab_actions_flyout.open
                    && *target == tab_actions_flyout_scroll_node(self.config.base_key)
                {
                    self.tab_actions_flyout.scroll_y = offset.y.max(0.0);
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::PAINT;
                    return outcome;
                }
                if self.workspace.policy().vertical_tabs {
                    let v_gid = self.workspace.focused_group_id();
                    let v_group_key = self.group_node_key(v_gid);
                    if *target == vertical_tab_scroll_area_node(v_group_key) {
                        let max_scroll = self
                            .last_vertical_strip_layout
                            .as_ref()
                            .map_or(f32::MAX, |l| l.max_scroll_y);
                        let clamped = offset.y.clamp(0.0, max_scroll);
                        self.tab_scroll_offsets.insert(v_gid, clamped);
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }
            }
            AppEvent::Command { id, target, .. } => match id.as_str() {
                builtin_commands::TAB_SEARCH if !self.is_underlying_interaction_blocked() => {
                    self.toggle_tab_actions_flyout();
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }
                builtin_commands::TAB_CLOSE_TARGET if !self.is_underlying_interaction_blocked() => {
                    if let Some(target_node) = *target
                        && let Some((group_id, slot_id)) = self
                            .resolve_tab_card_node(target_node)
                            .or_else(|| self.resolve_close_node(target_node))
                    {
                        self.close_tab_internal(group_id, slot_id, delegate, &mut outcome);
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }
                builtin_commands::TAB_REOPEN_CLOSED
                    if !self.is_underlying_interaction_blocked()
                        && self.reopen_last_closed(delegate) =>
                {
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }
                builtin_commands::TAB_TOGGLE_VERTICAL
                    if !self.is_underlying_interaction_blocked() =>
                {
                    self.toggle_vertical_tabs();
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }
                builtin_commands::NAV_LEFT | builtin_commands::NAV_RIGHT
                    if !self.is_underlying_interaction_blocked()
                        && self.workspace.policy().vertical_tabs
                        && self.workspace.policy().vertical_strip_pinned =>
                {
                    let v_group_key = self.group_node_key(self.workspace.focused_group_id());
                    let resize_key = vertical_tab_resize_edge_node(v_group_key);
                    if target.or_else(|| ctx.focused_raw()) == Some(resize_key) {
                        let delta = if id.as_str() == builtin_commands::NAV_LEFT {
                            -8.0
                        } else {
                            8.0
                        };
                        self.nudge_vertical_strip_width(delta);
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }
                builtin_commands::TEXT_SELECT_ALL => {
                    if let Some(editor) = self.color_group_editor.as_mut()
                        && editor.title_edit.is_editing()
                    {
                        editor.title_edit.draft_mut().select_all();
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::PAINT;
                        return outcome;
                    }
                }
                _ => {}
            },
            AppEvent::Wheel { pos, delta, .. } => {
                if self.workspace_spaces_flyout.open {
                    self.workspace_spaces_flyout.scroll_y =
                        (self.workspace_spaces_flyout.scroll_y - delta.y * 32.0).max(0.0);
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::PAINT;
                    return outcome;
                }
                if self.tab_actions_flyout.open {
                    self.tab_actions_flyout.scroll_y =
                        (self.tab_actions_flyout.scroll_y - delta.y * 32.0).max(0.0);
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::PAINT;
                    return outcome;
                }
                if self.is_underlying_interaction_blocked() {
                    return outcome;
                }
                if let Some(session) = self.tab_drag
                    && session.dragging
                {
                    let max_step = self.workspace.root().max_nesting_depth();
                    if delta.y > 0.0 {
                        self.live_drag_nest_level_step =
                            (self.live_drag_nest_level_step + 1).min(max_step);
                    } else if delta.y < 0.0 {
                        self.live_drag_nest_level_step =
                            self.live_drag_nest_level_step.saturating_sub(1);
                    }
                    self.live_drag_nest_anchor = Some(session.current_pos);
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::PAINT;
                    return outcome;
                }
                if let Some((group_id, rect)) = self.find_strip_containing(*pos) {
                    if let Some(group) = self.workspace.root().find_group(group_id) {
                        let items = self.build_tab_items(group, delegate);
                        let current = self.tab_scroll_offset(group_id);
                        if self.workspace.policy().vertical_tabs
                            && group_id == self.workspace.focused_group_id()
                        {
                            let v_pinned = self.workspace.policy().vertical_strip_pinned;
                            let v_layout = VerticalTabStripLayout::compute(
                                rect,
                                &items,
                                current,
                                self.config.allow_add_tab,
                                self.config.show_add_dropdown,
                                !v_pinned && !self.vertical_hover_state.flyout_open,
                                self.is_shell_fused(),
                                true,
                                self.config.show_tab_list_button,
                            );
                            let next_scroll = v_layout.apply_wheel_scroll(delta.y * 36.0);
                            if (next_scroll - current).abs() > 1e-4 {
                                self.tab_scroll_offsets.insert(group_id, next_scroll);
                                outcome.handled = true;
                                outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            }
                            return outcome;
                        }
                        let fused = self.is_shell_fused() && self.workspace.root().id() == group_id;
                        let tab_sizing = self.config.tab_sizing.sanitized();
                        let left_reserve = if self.config.show_workspace_switcher_pill {
                            WORKSPACE_SWITCHER_PILL_WIDTH + 12.0
                        } else {
                            0.0
                        };
                        let layout = if fused {
                            compute_fused_title_bar_layout(
                                rect,
                                &items,
                                current,
                                tab_sizing,
                                self.config.allow_add_tab,
                                self.config.show_add_dropdown,
                                self.config.show_tab_list_button,
                                left_reserve,
                                self.config.caption_buttons.total_width(),
                            )
                            .tab_strip
                        } else {
                            WorkspaceTabStripLayout::compute(
                                rect,
                                &items,
                                current,
                                tab_sizing,
                                self.config.allow_add_tab,
                                self.config.show_add_dropdown,
                                false,
                                self.config.show_tab_list_button,
                            )
                        };
                        let next_scroll = layout.apply_wheel_scroll(*delta);
                        if (next_scroll - current).abs() > 1e-4 {
                            self.tab_scroll_offsets.insert(group_id, next_scroll);
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        }
                    }
                }
            }
            AppEvent::Key {
                key,
                pressed,
                modifiers,
            } => {
                let next_mods = WorkspaceDragModifiers {
                    ctrl: modifiers.ctrl,
                    alt: modifiers.alt,
                    shift: modifiers.shift,
                };
                let mods_changed = next_mods != self.current_modifiers;
                self.current_modifiers = next_mods;

                if *pressed && self.workspace_spaces_flyout.open {
                    if self.workspace_spaces_flyout.edit_mode.is_some() {
                        match key {
                            AppKey::Escape => {
                                self.workspace_spaces_flyout.cancel_edit();
                                outcome.handled = true;
                                outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                                return outcome;
                            }
                            AppKey::Enter => {
                                let _ = self.commit_workspace_spaces_flyout_edit();
                                outcome.handled = true;
                                outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                                return outcome;
                            }
                            AppKey::Backspace => {
                                self.workspace_spaces_flyout
                                    .name_input
                                    .draft_mut()
                                    .backspace();
                                outcome.handled = true;
                                outcome.dirty |= DirtyFlags::PAINT;
                                return outcome;
                            }
                            _ => {}
                        }
                    } else if matches!(key, AppKey::Escape) {
                        self.close_workspace_spaces_flyout();
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }
                if *pressed && matches!(key, AppKey::Escape) && self.tab_actions_flyout.open {
                    if let Some(stage) = self.tab_actions_flyout.handle_escape() {
                        if stage == SearchBoxEscapeStage::Blurred {
                            self.vertical_hover_state.locked_by_overlay =
                                self.is_vertical_hover_locked();
                            outcome.esc_step = Some(EscCancelStep::CloseTopPopup);
                        }
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }

                if *pressed && self.tab_actions_flyout.open {
                    let search_rect = Rect::new(0.0, 0.0, 280.0, TAB_ACTIONS_SEARCH_HEIGHT);
                    match key {
                        AppKey::Down => {
                            let rows = self.build_tab_flyout_rows(delegate);
                            self.tab_actions_flyout.move_highlight(&rows, 1);
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::PAINT;
                            return outcome;
                        }
                        AppKey::Up => {
                            let rows = self.build_tab_flyout_rows(delegate);
                            self.tab_actions_flyout.move_highlight(&rows, -1);
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::PAINT;
                            return outcome;
                        }
                        AppKey::Enter if !self.tab_actions_flyout.search.is_composing() => {
                            let rows = self.build_tab_flyout_rows(delegate);
                            if let Some(activation) = self
                                .tab_actions_flyout
                                .handle_row_activation_key(&rows, false)
                            {
                                match activation {
                                    TabFlyoutKeyActivation::ToggledSection(_) => {}
                                    TabFlyoutKeyActivation::ActivateRow(idx) => {
                                        if let Some(row) = rows.get(idx) {
                                            self.activate_tab_flyout_row(
                                                row,
                                                delegate,
                                                &mut outcome,
                                            );
                                        }
                                    }
                                }
                            }
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                        AppKey::Space if !self.tab_actions_flyout.search.is_composing() => {
                            let rows = self.build_tab_flyout_rows(delegate);
                            let explicit_section_header = self
                                .tab_actions_flyout
                                .highlighted_row
                                .and_then(|idx| rows.get(idx))
                                .is_some_and(|row| {
                                    matches!(row.kind, TabFlyoutRowKind::SectionHeader { .. })
                                });
                            if explicit_section_header
                                && matches!(
                                    self.tab_actions_flyout
                                        .handle_row_activation_key(&rows, true),
                                    Some(TabFlyoutKeyActivation::ToggledSection(_))
                                )
                            {
                                outcome.handled = true;
                                outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                                return outcome;
                            }
                        }
                        AppKey::Backspace => {
                            self.tab_actions_flyout.reduce_search(
                                search_rect,
                                &SearchBoxEvent::Text(TextInputEvent::Backspace),
                            );
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                        AppKey::Delete => {
                            self.tab_actions_flyout.reduce_search(
                                search_rect,
                                &SearchBoxEvent::Text(TextInputEvent::Delete),
                            );
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                        AppKey::Left => {
                            self.tab_actions_flyout.reduce_search(
                                search_rect,
                                &SearchBoxEvent::Text(TextInputEvent::MoveLeft {
                                    extend: modifiers.shift,
                                }),
                            );
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::PAINT;
                            return outcome;
                        }
                        AppKey::Right => {
                            self.tab_actions_flyout.reduce_search(
                                search_rect,
                                &SearchBoxEvent::Text(TextInputEvent::MoveRight {
                                    extend: modifiers.shift,
                                }),
                            );
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::PAINT;
                            return outcome;
                        }
                        AppKey::Character('a' | 'A') if modifiers.ctrl && !modifiers.shift => {
                            self.tab_actions_flyout.reduce_search(
                                search_rect,
                                &SearchBoxEvent::Text(TextInputEvent::SelectAll),
                            );
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::PAINT;
                            return outcome;
                        }
                        _ => {}
                    }
                }

                if *pressed && matches!(key, AppKey::Escape) {
                    let esc_ctx = EscCancelContext {
                        has_active_drag: self.tab_drag.is_some()
                            || self.docking_overlay_active
                            || self.multi_split_gutter_drag.is_some(),
                        has_open_popup: self.tab_actions_flyout.open
                            || self.workspace_spaces_flyout.open
                            || self.overflow_menu_group.is_some()
                            || self.context_menu.is_open()
                            || self.color_group_editor.is_some()
                            || self.modal_active,
                        has_window_overlay: self.window_content_overlay_active,
                        has_pane_zoom: self.workspace.zoomed_group_id().is_some(),
                    };
                    if let Some(step) = EscCancelStep::resolve(&esc_ctx) {
                        match step {
                            EscCancelStep::CancelActiveDrag => {
                                self.cancel_slow_drag_dwell_wake(ctx);
                                self.cancel_shell_drag(DragCancelReason::EscapeKey);
                            }
                            EscCancelStep::CloseTopPopup => {
                                self.overflow_menu_group = None;
                                let _ = self.context_menu.dismiss(ContextMenuDismissReason::Escape);
                                if let Some(mut editor) = self.color_group_editor.take() {
                                    let _ = editor.title_edit.cancel();
                                }
                                self.modal_active = false;
                            }
                            EscCancelStep::DismissWindowOverlay => {
                                self.window_content_overlay_active = false;
                            }
                            EscCancelStep::ExitPaneZoom => {
                                let _ = self.workspace.exit_zoom();
                            }
                        }
                        outcome.handled = true;
                        outcome.esc_step = Some(step);
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }

                if *pressed {
                    if let Some(editor) = self.color_group_editor.as_mut() {
                        if editor.title_edit.is_editing() {
                            match key {
                                AppKey::Enter => {
                                    let group_id = editor.group_id;
                                    let cg_id = editor.color_group_id;
                                    let _ = editor.title_edit.commit();
                                    let new_title = editor.title_edit.value().to_owned();
                                    self.color_group_editor = None;
                                    let _ = self
                                        .workspace
                                        .rename_color_group(group_id, cg_id, new_title);
                                    outcome.handled = true;
                                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                                    return outcome;
                                }
                                AppKey::Backspace => {
                                    editor.title_edit.draft_mut().backspace();
                                    outcome.handled = true;
                                    outcome.dirty |= DirtyFlags::PAINT;
                                    return outcome;
                                }
                                AppKey::Delete => {
                                    editor.title_edit.draft_mut().delete_forward();
                                    outcome.handled = true;
                                    outcome.dirty |= DirtyFlags::PAINT;
                                    return outcome;
                                }
                                _ => {}
                            }
                        }
                    }
                }

                if *pressed
                    && !self.is_underlying_interaction_blocked()
                    && self.workspace.policy().vertical_tabs
                    && self.workspace.policy().vertical_strip_pinned
                {
                    let v_group_key = self.group_node_key(self.workspace.focused_group_id());
                    if ctx.focused_raw() == Some(vertical_tab_resize_edge_node(v_group_key)) {
                        let step = if modifiers.shift { 32.0 } else { 8.0 };
                        let handled = match key {
                            AppKey::Left => {
                                self.nudge_vertical_strip_width(-step);
                                true
                            }
                            AppKey::Right => {
                                self.nudge_vertical_strip_width(step);
                                true
                            }
                            AppKey::Home => {
                                self.workspace
                                    .set_vertical_strip_width_dp(VERTICAL_STRIP_MIN_WIDTH);
                                true
                            }
                            AppKey::End => {
                                self.workspace
                                    .set_vertical_strip_width_dp(VERTICAL_STRIP_MAX_WIDTH);
                                true
                            }
                            AppKey::Enter | AppKey::Space => {
                                self.workspace
                                    .set_vertical_strip_width_dp(VERTICAL_STRIP_DEFAULT_WIDTH);
                                true
                            }
                            _ => false,
                        };
                        if handled {
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                            return outcome;
                        }
                    }
                }

                if let Some(session) = self.tab_drag
                    && session.dragging
                {
                    let mut stepped = false;
                    if *pressed {
                        let max_step = self.workspace.root().max_nesting_depth();
                        match key {
                            AppKey::Up => {
                                self.live_drag_nest_level_step =
                                    (self.live_drag_nest_level_step + 1).min(max_step);
                                self.live_drag_nest_anchor = Some(session.current_pos);
                                stepped = true;
                            }
                            AppKey::Down => {
                                self.live_drag_nest_level_step =
                                    self.live_drag_nest_level_step.saturating_sub(1);
                                self.live_drag_nest_anchor = Some(session.current_pos);
                                stepped = true;
                            }
                            _ => {}
                        }
                    }
                    if stepped || mods_changed {
                        let cursor = Point2D::new(
                            f64::from(session.current_pos.x),
                            f64::from(session.current_pos.y),
                        );
                        let changed = self.advance_live_drag_step(cursor, delegate);
                        if stepped || changed || mods_changed {
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        }
                    }
                }
            }
            AppEvent::Ime { update } => {
                if self.tab_actions_flyout.open {
                    let search_rect = Rect::new(0.0, 0.0, 280.0, TAB_ACTIONS_SEARCH_HEIGHT);
                    let ev = if update.cancelled {
                        TextInputEvent::ImeCancel
                    } else if let Some(commit) = &update.commit {
                        TextInputEvent::ImeCommit {
                            text: commit.clone(),
                        }
                    } else if !update.preedit.is_empty() {
                        TextInputEvent::ImePreedit {
                            text: update.preedit.clone(),
                            cursor: update.cursor_range.map(|(s, _)| s),
                        }
                    } else {
                        TextInputEvent::ImeCancel
                    };
                    self.tab_actions_flyout
                        .reduce_search(search_rect, &SearchBoxEvent::Text(ev));
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                    return outcome;
                }
            }
            AppEvent::Text { text } => {
                if self.workspace_spaces_flyout.open
                    && self.workspace_spaces_flyout.edit_mode.is_some()
                {
                    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
                    if !clean.is_empty() {
                        self.workspace_spaces_flyout
                            .name_input
                            .draft_mut()
                            .insert(&clean, 48);
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::PAINT;
                        return outcome;
                    }
                }
                if self.tab_actions_flyout.open {
                    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
                    if !clean.is_empty() {
                        let search_rect = Rect::new(0.0, 0.0, 280.0, TAB_ACTIONS_SEARCH_HEIGHT);
                        self.tab_actions_flyout.reduce_search(
                            search_rect,
                            &SearchBoxEvent::Text(TextInputEvent::Insert(clean)),
                        );
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        return outcome;
                    }
                }
                if let Some(editor) = self.color_group_editor.as_mut() {
                    if editor.title_edit.is_editing() {
                        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
                        if !clean.is_empty() {
                            editor.title_edit.draft_mut().insert(&clean, 64);
                            outcome.handled = true;
                            outcome.dirty |= DirtyFlags::PAINT;
                        }
                    }
                }
            }
            AppEvent::A11y { target, action, .. } => {
                if !self.is_underlying_interaction_blocked()
                    && self.workspace.policy().vertical_tabs
                    && self.workspace.policy().vertical_strip_pinned
                {
                    let v_group_key = self.group_node_key(self.workspace.focused_group_id());
                    if *target == vertical_tab_resize_edge_node(v_group_key) {
                        match action {
                            A11yAction::Increment => {
                                self.nudge_vertical_strip_width(8.0);
                                outcome.handled = true;
                                outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                                return outcome;
                            }
                            A11yAction::Decrement => {
                                self.nudge_vertical_strip_width(-8.0);
                                outcome.handled = true;
                                outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                                return outcome;
                            }
                            _ => {}
                        }
                    }
                }
            }
            AppEvent::OverlayDismissed { node } => {
                if self.workspace_spaces_flyout.open
                    && *node == self.workspace_spaces_flyout_overlay_key()
                {
                    self.close_workspace_spaces_flyout();
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
                if self.tab_actions_flyout.open && *node == self.tab_actions_flyout_overlay_key() {
                    self.close_tab_actions_flyout();
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
                if let Some(group_id) = self.overflow_menu_group {
                    if self.overflow_popup_node_key(group_id) == *node {
                        self.overflow_menu_group = None;
                        outcome.handled = true;
                        outcome.dirty |= DirtyFlags::PAINT;
                    }
                }
                if self
                    .context_menu
                    .matches_menu_key(*node, self.context_menu_key())
                {
                    let _ = self
                        .context_menu
                        .dismiss(ContextMenuDismissReason::ClickOutside);
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::PAINT;
                }
                if self.color_group_editor.is_some()
                    && *node == self.color_group_editor_popover_key()
                {
                    if let Some(mut editor) = self.color_group_editor.take() {
                        let _ = editor.title_edit.commit();
                        let new_title = editor.title_edit.value().to_owned();
                        let _ = self.workspace.rename_color_group(
                            editor.group_id,
                            editor.color_group_id,
                            new_title,
                        );
                    }
                    outcome.handled = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
            }
            _ => {}
        }

        let _ = ctx.window_focused;
        outcome
    }

    pub fn render<D: WorkspaceDelegate>(&mut self, ui: &mut ViewBuilder<'_>, delegate: &mut D) {
        self.render_with_overlay(ui, delegate, |_| {});
    }

    pub fn render_with_overlay<D: WorkspaceDelegate>(
        &mut self,
        ui: &mut ViewBuilder<'_>,
        delegate: &mut D,
        render_overlay: impl FnOnce(&mut ViewBuilder<'_>),
    ) {
        self.flush_pending_split_commits();
        let preview_dt_secs = self
            .last_docking_preview_clock_secs
            .map_or(0.0, |prev| (ui.ctx.elapsed_secs - prev).max(0.0) as f32);
        self.last_docking_preview_clock_secs = Some(ui.ctx.elapsed_secs);
        let _ = self.sync_chrome_collapse_clock(ui.ctx.elapsed_secs);
        self.strip_rects.clear();
        self.multi_split_bounds.clear();
        self.rendered_top_insets.clear();
        self.rendered_depth_tokens.clear();
        self.last_fused_layout = None;
        self.last_vertical_strip_layout = None;
        self.add_button_anchors.clear();
        self.add_dropdown_anchors.clear();

        if self.is_split()
            || self.docking_overlay_active
            || self.tab_drag.is_some_and(|s| s.dragging)
        {
            self.chrome_collapse.force_expand();
        }

        let viewport = ui.viewport_rect();
        if viewport.width() > 1.0 && viewport.height() > 1.0 {
            self.last_viewport = viewport;
        }
        let fused = self.is_shell_fused();
        let blocked = self.is_underlying_interaction_blocked();
        if !blocked {
            self.register_closable_tab_pointer_targets(ui, delegate);
        }
        let focused_window = ui.window_focused();
        let caption = self.config.caption_buttons.focused(focused_window);

        let full_bar_h = if fused {
            self.config.fused_title_bar_height
        } else {
            self.config.split_title_bar_height
        };
        let effective_bar_h = if fused && self.config.allow_chrome_collapse {
            self.chrome_collapse.visible_height(full_bar_h)
        } else {
            full_bar_h
        };
        let bar_opacity = if fused && self.config.allow_chrome_collapse {
            self.chrome_collapse.opacity()
        } else {
            1.0
        };
        ui.set_devtools_top_inset(effective_bar_h);

        let mut shell_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        shell_desc.min_width = Dim::px(0.0);
        shell_desc.min_height = Dim::px(0.0);
        if self.dock_forbid_cursor_active {
            shell_desc.cursor_icon = NodeCursorIcon::NotAllowed as u8;
        }

        let shell_root_key = self.config.base_key;
        let root_tree = self.workspace.root().clone();
        let zoomed_group = self.workspace.zoomed_group_id();

        let vertical_tabs = self.workspace.policy().vertical_tabs;
        let v_strip_w = if vertical_tabs {
            self.workspace.policy().effective_vertical_strip_width_dp()
        } else {
            0.0
        };
        let v_pinned = self.workspace.policy().vertical_strip_pinned;
        let v_focused_group_id = self.workspace.focused_group_id();
        let focused_raw = ui.ctx.focused;

        ui.bind_scope_shortcut_context(
            unbound_input::ScopeId::from_raw(shell_root_key),
            unbound_input::commands::builtin_contexts::TAB_VIEW,
        );
        ui.container(shell_root_key, shell_desc, |root_ui| {
            if vertical_tabs {
                if fused {
                    let mut split_row_desc = RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0))
                        .flags(NodeFlags::CLIP);
                    split_row_desc.min_width = Dim::px(0.0);
                    split_row_desc.min_height = Dim::px(0.0);

                    root_ui.container(
                        mix_key(shell_root_key, 0x5652_4F57),
                        split_row_desc,
                        |row_ui| {
                            if let Some(v_group) = root_tree.find_group(v_focused_group_id) {
                                let group_key = self.group_node_key(v_group.id);
                                let strip_key = self.tab_strip_node_key(v_group.id);
                                let items = self.build_tab_items_with_assets(
                                    v_group,
                                    delegate,
                                    Some(row_ui.assets()),
                                );
                                let scroll_y = self.tab_scroll_offset(v_group.id);
                                let v_rect =
                                    Rect::new(0.0, 0.0, v_strip_w, viewport.height().max(1.0));
                                self.strip_rects.insert(v_group.id, v_rect);
                                let v_layout = VerticalTabStripLayout::compute(
                                    v_rect,
                                    &items,
                                    scroll_y,
                                    self.config.allow_add_tab,
                                    self.config.show_add_dropdown,
                                    !v_pinned,
                                    true,
                                    true,
                                    self.config.show_tab_list_button,
                                );
                                let v_add_rect = v_layout.add_button_rect;
                                let v_add_dropdown_rect = v_layout.add_dropdown_button_rect;
                                let v_tab_list_rect = v_layout.tab_list_button_rect;
                                let v_tab_rects = v_layout.tab_rects.clone();
                                self.last_vertical_strip_layout = Some(v_layout);
                                let flyout_open =
                                    !v_pinned && self.vertical_hover_state.flyout_open;
                                let flyout_w =
                                    self.workspace.policy().clamped_vertical_strip_width_dp();
                                let active_v_tab_rects = if flyout_open {
                                    let flyout_rect = Rect::new(
                                        v_rect.origin.x,
                                        v_rect.origin.y,
                                        flyout_w,
                                        v_rect.size.y,
                                    );
                                    let flyout_layout = VerticalTabStripLayout::compute(
                                        flyout_rect,
                                        &items,
                                        scroll_y,
                                        self.config.allow_add_tab,
                                        self.config.show_add_dropdown,
                                        false,
                                        true,
                                        true,
                                        self.config.show_tab_list_button,
                                    );
                                    if let Some(anchor) = flyout_layout.tab_list_button_rect {
                                        self.last_tab_actions_anchor_rect = Some(anchor);
                                    }
                                    self.record_add_anchors(
                                        v_group.id,
                                        flyout_layout.add_button_rect,
                                        flyout_layout.add_dropdown_button_rect,
                                        Placement::BottomStart,
                                    );
                                    flyout_layout.tab_rects
                                } else {
                                    if let Some(anchor) = v_tab_list_rect {
                                        self.last_tab_actions_anchor_rect = Some(anchor);
                                    }
                                    let placement = if !v_pinned {
                                        Placement::RightStart
                                    } else {
                                        Placement::BottomStart
                                    };
                                    self.record_add_anchors(
                                        v_group.id,
                                        v_add_rect,
                                        v_add_dropdown_rect,
                                        placement,
                                    );
                                    v_tab_rects
                                };
                                let v_tab_offsets = self.sync_group_tab_reorder_offsets(
                                    v_group.id,
                                    &items,
                                    &active_v_tab_rects,
                                    v_rect.origin.y,
                                    scroll_y,
                                    TabStripMotionMode::Vertical,
                                );
                                let mut v_widget = VerticalTabStripWidget::new(group_key, items)
                                    .with_tab_visual_offsets(v_tab_offsets)
                                    .with_add_dropdown(self.config.show_add_dropdown)
                                    .with_show_tab_list_button(self.config.show_tab_list_button)
                                    .with_action_pointer_state(
                                        self.hovered_tab_strip_node
                                            .filter(|n| self.is_tab_strip_action_node(*n)),
                                        self.pressed_tab_strip_node
                                            .filter(|n| self.is_tab_strip_action_node(*n)),
                                        focused_raw,
                                    );
                                v_widget.scroll_y = scroll_y;
                                v_widget.collapsed = !v_pinned;
                                v_widget.is_pinned = v_pinned;
                                v_widget.hover_flyout_open =
                                    !v_pinned && self.vertical_hover_state.flyout_open;
                                v_widget.flyout_width =
                                    self.workspace.policy().clamped_vertical_strip_width_dp();
                                v_widget.allow_add = self.config.allow_add_tab;
                                v_widget.show_top_slot = true;
                                v_widget.show_pin_toggle = true;
                                v_widget.hovered_slot_id = self.hovered_vertical_slot_id;
                                v_widget.hovered_add_button = self.hovered_vertical_add_button;
                                v_widget.hovered_pin_toggle_button =
                                    self.hovered_vertical_pin_button;
                                v_widget.focused_pin_toggle_button =
                                    focused_raw == Some(vertical_tab_pin_toggle_node(group_key));
                                v_widget.hovered_resize_edge = self.hovered_vertical_resize_edge;
                                v_widget.dragging_resize_edge = self.vertical_resize_drag.is_some();
                                v_widget.focused_resize_edge =
                                    focused_raw == Some(vertical_tab_resize_edge_node(group_key));
                                v_widget.hovered_color_group_id =
                                    self.hovered_vertical_color_group_id;
                                v_widget.group_merge_preview = self.group_merge_preview;
                                v_widget.interaction_blocked = blocked;
                                let mut v_desc = RawNodeDesc::container()
                                    .width(Dim::px(v_strip_w))
                                    .height(Dim::percent(100.0))
                                    .flags(NodeFlags::CLIP);
                                v_desc.flex_shrink = 0.0;
                                v_desc.min_width = Dim::px(0.0);
                                v_desc.min_height = Dim::px(0.0);
                                row_ui.add_with_layout(strip_key, v_desc, v_widget);
                            }

                            let mut right_col_desc = RawNodeDesc::container()
                                .column()
                                .flex_grow(1.0)
                                .height(Dim::percent(100.0))
                                .flags(NodeFlags::CLIP);
                            right_col_desc.min_width = Dim::px(0.0);
                            right_col_desc.min_height = Dim::px(0.0);
                            row_ui.container(
                                mix_key(shell_root_key, 0x5652_434F),
                                right_col_desc,
                                |right_ui| {
                                    let right_w = (viewport.width() - v_strip_w).max(1.0);
                                    right_ui.register_title_bar_binding_with_meta(
                                        TITLE_BAR_DRAG_ID,
                                        caption.minimize_id,
                                        caption.maximize_id,
                                        caption.close_id,
                                        self.uses_software_drag(),
                                        i32::from(unbound_widgets::title_bar::TITLE_BAR_CHROME_Z),
                                        effective_bar_h,
                                    );
                                    let mut bar_desc = RawNodeDesc::container()
                                        .row()
                                        .width(Dim::percent(100.0))
                                        .height(Dim::px(effective_bar_h))
                                        .flags(NodeFlags::CLIP);
                                    bar_desc.flex_shrink = 0.0;
                                    bar_desc.min_width = Dim::px(0.0);
                                    bar_desc.min_height = Dim::px(0.0);
                                    right_ui.container(TITLE_BAR_DRAG_ID, bar_desc, |bar| {
                                        if effective_bar_h > 1.0 {
                                            if self.config.show_workspace_switcher_pill {
                                                let pill_h =
                                                    24.0_f32.min((effective_bar_h - 4.0).max(16.0));
                                                let pill_y = (effective_bar_h - pill_h) * 0.5;
                                                self.emit_window_switcher_pill(
                                                    bar,
                                                    Rect::new(
                                                        8.0,
                                                        pill_y,
                                                        WORKSPACE_SWITCHER_PILL_WIDTH,
                                                        pill_h,
                                                    ),
                                                    blocked,
                                                );
                                            }
                                            let caption_w = caption.total_width();
                                            let caption_desc =
                                                RawNodeDesc::container().row().absolute().bounds(
                                                    (right_w - caption_w).max(0.0),
                                                    0.0,
                                                    caption_w,
                                                    effective_bar_h,
                                                );
                                            let caption_aligned =
                                                caption.height(effective_bar_h.max(24.0));
                                            bar.container(
                                                mix_key(TITLE_BAR_DRAG_ID, 0x4341_5054),
                                                caption_desc,
                                                |cap| {
                                                    cap.window_caption_buttons(
                                                        mix_key(TITLE_BAR_DRAG_ID, 0x4342_544E),
                                                        caption_aligned,
                                                    );
                                                },
                                            );
                                        }
                                    });

                                    let body_rect = Rect::new(
                                        v_strip_w,
                                        effective_bar_h,
                                        right_w,
                                        (viewport.height() - effective_bar_h).max(1.0),
                                    );
                                    let mut body_desc = RawNodeDesc::container()
                                        .column()
                                        .width(Dim::percent(100.0))
                                        .height(Dim::px(body_rect.height()))
                                        .flex_grow(1.0)
                                        .flags(NodeFlags::CLIP);
                                    body_desc.min_width = Dim::px(0.0);
                                    body_desc.min_height = Dim::px(0.0);
                                    body_desc.flex_shrink = 1.0;
                                    right_ui.container(
                                        mix_key(shell_root_key, 0x424F_4459),
                                        body_desc,
                                        |body_ui| {
                                            self.render_layout_node(
                                                body_ui,
                                                &root_tree,
                                                body_rect,
                                                0,
                                                effective_bar_h,
                                                true,
                                                blocked,
                                                delegate,
                                            );
                                        },
                                    );
                                },
                            );
                        },
                    );
                } else {
                    let active_cid = self.active_focused_content_id();
                    let title = delegate.window_title(active_cid);
                    let mut tb_desc = TitleBarDesc::new(title);
                    tb_desc.height = self.config.split_title_bar_height;
                    tb_desc.show_minimize = caption.show_minimize;
                    tb_desc.show_maximize = caption.show_maximize;
                    tb_desc.show_close = caption.show_close;
                    tb_desc.minimize_id = caption.minimize_id;
                    tb_desc.maximize_id = caption.maximize_id;
                    tb_desc.close_id = caption.close_id;
                    tb_desc.software_drag = self.uses_software_drag();
                    root_ui.title_bar_with(tb_desc);
                    if effective_bar_h > 1.0 && self.config.show_workspace_switcher_pill {
                        let pill_h = 24.0_f32.min((effective_bar_h - 4.0).max(16.0));
                        let pill_y = (effective_bar_h - pill_h) * 0.5;
                        self.emit_window_switcher_pill(
                            root_ui,
                            Rect::new(8.0, pill_y, WORKSPACE_SWITCHER_PILL_WIDTH, pill_h),
                            blocked,
                        );
                    }

                    let content_h = (viewport.height() - effective_bar_h).max(1.0);
                    let mut split_row_desc = RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(content_h))
                        .flex_grow(1.0)
                        .flags(NodeFlags::CLIP);
                    split_row_desc.min_width = Dim::px(0.0);
                    split_row_desc.min_height = Dim::px(0.0);
                    let right_w = (viewport.width() - v_strip_w).max(1.0);

                    root_ui.container(
                        mix_key(shell_root_key, 0x5652_4F57),
                        split_row_desc,
                        |row_ui| {
                            if let Some(v_group) = root_tree.find_group(v_focused_group_id) {
                                let group_key = self.group_node_key(v_group.id);
                                let strip_key = self.tab_strip_node_key(v_group.id);
                                let items = self.build_tab_items_with_assets(
                                    v_group,
                                    delegate,
                                    Some(row_ui.assets()),
                                );
                                let scroll_y = self.tab_scroll_offset(v_group.id);
                                let v_rect = Rect::new(0.0, effective_bar_h, v_strip_w, content_h);
                                self.strip_rects.insert(v_group.id, v_rect);
                                let v_layout = VerticalTabStripLayout::compute(
                                    v_rect,
                                    &items,
                                    scroll_y,
                                    self.config.allow_add_tab,
                                    self.config.show_add_dropdown,
                                    !v_pinned,
                                    true,
                                    true,
                                    self.config.show_tab_list_button,
                                );
                                let v_add_rect = v_layout.add_button_rect;
                                let v_add_dropdown_rect = v_layout.add_dropdown_button_rect;
                                let v_tab_list_rect = v_layout.tab_list_button_rect;
                                let v_tab_rects = v_layout.tab_rects.clone();
                                self.last_vertical_strip_layout = Some(v_layout);
                                let flyout_open =
                                    !v_pinned && self.vertical_hover_state.flyout_open;
                                let flyout_w =
                                    self.workspace.policy().clamped_vertical_strip_width_dp();
                                let active_v_tab_rects = if flyout_open {
                                    let flyout_rect = Rect::new(
                                        v_rect.origin.x,
                                        v_rect.origin.y,
                                        flyout_w,
                                        v_rect.size.y,
                                    );
                                    let flyout_layout = VerticalTabStripLayout::compute(
                                        flyout_rect,
                                        &items,
                                        scroll_y,
                                        self.config.allow_add_tab,
                                        self.config.show_add_dropdown,
                                        false,
                                        true,
                                        true,
                                        self.config.show_tab_list_button,
                                    );
                                    if let Some(anchor) = flyout_layout.tab_list_button_rect {
                                        self.last_tab_actions_anchor_rect = Some(anchor);
                                    }
                                    self.record_add_anchors(
                                        v_group.id,
                                        flyout_layout.add_button_rect,
                                        flyout_layout.add_dropdown_button_rect,
                                        Placement::BottomStart,
                                    );
                                    flyout_layout.tab_rects
                                } else {
                                    if let Some(anchor) = v_tab_list_rect {
                                        self.last_tab_actions_anchor_rect = Some(anchor);
                                    }
                                    let placement = if !v_pinned {
                                        Placement::RightStart
                                    } else {
                                        Placement::BottomStart
                                    };
                                    self.record_add_anchors(
                                        v_group.id,
                                        v_add_rect,
                                        v_add_dropdown_rect,
                                        placement,
                                    );
                                    v_tab_rects
                                };
                                let v_tab_offsets = self.sync_group_tab_reorder_offsets(
                                    v_group.id,
                                    &items,
                                    &active_v_tab_rects,
                                    v_rect.origin.y,
                                    scroll_y,
                                    TabStripMotionMode::Vertical,
                                );
                                let mut v_widget = VerticalTabStripWidget::new(group_key, items)
                                    .with_tab_visual_offsets(v_tab_offsets)
                                    .with_add_dropdown(self.config.show_add_dropdown)
                                    .with_show_tab_list_button(self.config.show_tab_list_button)
                                    .with_action_pointer_state(
                                        self.hovered_tab_strip_node
                                            .filter(|n| self.is_tab_strip_action_node(*n)),
                                        self.pressed_tab_strip_node
                                            .filter(|n| self.is_tab_strip_action_node(*n)),
                                        focused_raw,
                                    );
                                v_widget.scroll_y = scroll_y;
                                v_widget.collapsed = !v_pinned;
                                v_widget.is_pinned = v_pinned;
                                v_widget.hover_flyout_open =
                                    !v_pinned && self.vertical_hover_state.flyout_open;
                                v_widget.flyout_width =
                                    self.workspace.policy().clamped_vertical_strip_width_dp();
                                v_widget.allow_add = self.config.allow_add_tab;
                                v_widget.show_top_slot = true;
                                v_widget.show_pin_toggle = true;
                                v_widget.hovered_slot_id = self.hovered_vertical_slot_id;
                                v_widget.hovered_add_button = self.hovered_vertical_add_button;
                                v_widget.hovered_pin_toggle_button =
                                    self.hovered_vertical_pin_button;
                                v_widget.focused_pin_toggle_button =
                                    focused_raw == Some(vertical_tab_pin_toggle_node(group_key));
                                v_widget.hovered_resize_edge = self.hovered_vertical_resize_edge;
                                v_widget.dragging_resize_edge = self.vertical_resize_drag.is_some();
                                v_widget.focused_resize_edge =
                                    focused_raw == Some(vertical_tab_resize_edge_node(group_key));
                                v_widget.hovered_color_group_id =
                                    self.hovered_vertical_color_group_id;
                                v_widget.group_merge_preview = self.group_merge_preview;
                                v_widget.interaction_blocked = blocked;
                                let mut v_desc = RawNodeDesc::container()
                                    .width(Dim::px(v_strip_w))
                                    .height(Dim::percent(100.0))
                                    .flags(NodeFlags::CLIP);
                                v_desc.flex_shrink = 0.0;
                                v_desc.min_width = Dim::px(0.0);
                                v_desc.min_height = Dim::px(0.0);
                                row_ui.add_with_layout(strip_key, v_desc, v_widget);
                            }

                            let mut body_desc = RawNodeDesc::container()
                                .column()
                                .flex_grow(1.0)
                                .height(Dim::percent(100.0))
                                .flags(NodeFlags::CLIP);
                            body_desc.min_width = Dim::px(0.0);
                            body_desc.min_height = Dim::px(0.0);
                            let body_rect =
                                Rect::new(v_strip_w, effective_bar_h, right_w, content_h);
                            row_ui.container(
                                mix_key(shell_root_key, 0x424F_4459),
                                body_desc,
                                |body_ui| {
                                    if let Some(zoom_id) = zoomed_group {
                                        if let Some(group) = root_tree.find_group(zoom_id) {
                                            let depth =
                                                root_tree.group_nesting_depth(zoom_id).unwrap_or(0);
                                            self.render_tab_group(
                                                body_ui,
                                                group,
                                                body_rect,
                                                depth,
                                                effective_bar_h,
                                                depth == 0 && group.id == v_focused_group_id,
                                                blocked,
                                                delegate,
                                            );
                                            return;
                                        }
                                    }
                                    self.render_layout_node(
                                        body_ui,
                                        &root_tree,
                                        body_rect,
                                        0,
                                        effective_bar_h,
                                        false,
                                        blocked,
                                        delegate,
                                    );
                                },
                            );
                        },
                    );
                }
            } else {
                if fused {
                    if let LayoutNode::TabGroup(root_group) = &root_tree {
                        let group_key = self.group_node_key(root_group.id);
                        let strip_key = self.tab_strip_node_key(root_group.id);
                        let items = self.build_tab_items_with_assets(
                            root_group,
                            delegate,
                            Some(root_ui.assets()),
                        );
                        let mut scroll_x = self.tab_scroll_offset(root_group.id);
                        let bar_rect =
                            Rect::new(0.0, 0.0, viewport.width().max(1.0), effective_bar_h);
                        let left_reserve = if self.config.show_workspace_switcher_pill {
                            WORKSPACE_SWITCHER_PILL_WIDTH + 12.0
                        } else {
                            0.0
                        };
                        let tab_sizing = self.config.tab_sizing.sanitized();
                        let inline_slot_spec = self
                            .inline_slot_spec
                            .map(|spec| spec.with_was_docked(self.last_inline_slot_docked));
                        let mut fused_layout = compute_fused_title_bar_layout_with_inline_slot(
                            bar_rect,
                            &items,
                            scroll_x,
                            tab_sizing,
                            self.config.allow_add_tab,
                            self.config.show_add_dropdown,
                            self.config.show_tab_list_button,
                            left_reserve,
                            caption.total_width(),
                            inline_slot_spec,
                        );
                        let active_changed = self.last_active_slots.get(&root_group.id).copied()
                            != Some(root_group.active_slot);
                        if active_changed {
                            self.last_active_slots
                                .insert(root_group.id, root_group.active_slot);
                            let reveal_x = fused_layout.tab_strip.active_reveal_scroll_x;
                            if (reveal_x - scroll_x).abs() > 0.5 {
                                scroll_x = reveal_x;
                                self.tab_scroll_offsets.insert(root_group.id, scroll_x);
                                fused_layout = compute_fused_title_bar_layout_with_inline_slot(
                                    bar_rect,
                                    &items,
                                    scroll_x,
                                    tab_sizing,
                                    self.config.allow_add_tab,
                                    self.config.show_add_dropdown,
                                    self.config.show_tab_list_button,
                                    left_reserve,
                                    caption.total_width(),
                                    inline_slot_spec,
                                );
                            }
                        }
                        self.record_add_anchors(
                            root_group.id,
                            fused_layout.tab_strip.add_button_rect,
                            fused_layout.tab_strip.add_dropdown_button_rect,
                            Placement::BottomStart,
                        );
                        self.last_tab_actions_anchor_rect =
                            fused_layout.tab_strip.tab_list_button_rect.or_else(|| {
                                Some(Rect::new(
                                    bar_rect.origin.x + 4.0,
                                    bar_rect.origin.y + (bar_rect.size.y - 26.0) * 0.5,
                                    26.0,
                                    26.0,
                                ))
                            });
                        let fused_tab_offsets = self.sync_group_tab_reorder_offsets(
                            root_group.id,
                            &items,
                            &fused_layout.tab_strip.tab_rects,
                            bar_rect.origin.x,
                            scroll_x,
                            TabStripMotionMode::Fused,
                        );
                        self.last_inline_slot_docked = fused_layout.inline_slot_rect.is_some();
                        self.last_fused_layout = Some(fused_layout);
                        self.strip_rects.insert(root_group.id, bar_rect);

                        root_ui.register_title_bar_binding_with_meta(
                            TITLE_BAR_DRAG_ID,
                            caption.minimize_id,
                            caption.maximize_id,
                            caption.close_id,
                            self.uses_software_drag(),
                            i32::from(unbound_widgets::title_bar::TITLE_BAR_CHROME_Z),
                            effective_bar_h,
                        );

                        let mut fused_bar_desc = RawNodeDesc::container()
                            .row()
                            .width(Dim::percent(100.0))
                            .height(Dim::px(effective_bar_h))
                            .flags(NodeFlags::CLIP);
                        fused_bar_desc.min_width = Dim::px(0.0);
                        fused_bar_desc.min_height = Dim::px(0.0);
                        fused_bar_desc.flex_shrink = 0.0;

                        root_ui.container(TITLE_BAR_DRAG_ID, fused_bar_desc, |bar| {
                            let mut strip_widget = WorkspaceTabStripWidget::fused(
                                group_key,
                                items,
                                caption.total_width(),
                                TITLE_BAR_DRAG_ID,
                            )
                            .with_tab_visual_offsets(fused_tab_offsets)
                            .with_add_dropdown(self.config.show_add_dropdown)
                            .with_show_tab_list_button(self.config.show_tab_list_button)
                            .with_pointer_state(
                                self.hovered_tab_strip_node,
                                self.pressed_tab_strip_node,
                                focused_raw,
                            );
                            strip_widget.scroll_x = scroll_x;
                            strip_widget.tab_sizing = tab_sizing;
                            strip_widget.left_reserved_width = left_reserve;
                            strip_widget.allow_add = self.config.allow_add_tab;
                            strip_widget.group_merge_preview = self.group_merge_preview;
                            strip_widget.opacity = bar_opacity;
                            strip_widget.interaction_blocked = blocked;

                            let strip_layout_desc = RawNodeDesc::container()
                                .absolute()
                                .inset(Edges::all(0.0))
                                .width(Dim::percent(100.0))
                                .height(Dim::px(effective_bar_h));
                            bar.add_with_layout(strip_key, strip_layout_desc, strip_widget);

                            if effective_bar_h > 1.0 && self.config.show_workspace_switcher_pill {
                                let pill_h = 24.0_f32.min((effective_bar_h - 4.0).max(16.0));
                                let pill_y = (effective_bar_h - pill_h) * 0.5;
                                self.emit_window_switcher_pill(
                                    bar,
                                    Rect::new(8.0, pill_y, WORKSPACE_SWITCHER_PILL_WIDTH, pill_h),
                                    blocked,
                                );
                            }

                            if effective_bar_h > 1.0 {
                                let caption_w = caption.total_width();
                                let caption_desc =
                                    RawNodeDesc::container().row().absolute().bounds(
                                        (viewport.width() - caption_w).max(0.0),
                                        0.0,
                                        caption_w,
                                        effective_bar_h,
                                    );
                                let caption_aligned = caption.height(effective_bar_h.max(24.0));
                                bar.container(
                                    mix_key(TITLE_BAR_DRAG_ID, 0x4341_5054),
                                    caption_desc,
                                    |cap| {
                                        cap.window_caption_buttons(
                                            mix_key(TITLE_BAR_DRAG_ID, 0x4342_544E),
                                            caption_aligned,
                                        );
                                    },
                                );
                            }
                        });
                    }
                } else {
                    let active_cid = self.active_focused_content_id();
                    let title = delegate.window_title(active_cid);
                    let mut tb_desc = TitleBarDesc::new(title);
                    tb_desc.height = self.config.split_title_bar_height;
                    tb_desc.show_minimize = caption.show_minimize;
                    tb_desc.show_maximize = caption.show_maximize;
                    tb_desc.show_close = caption.show_close;
                    tb_desc.minimize_id = caption.minimize_id;
                    tb_desc.maximize_id = caption.maximize_id;
                    tb_desc.close_id = caption.close_id;
                    tb_desc.software_drag = self.uses_software_drag();
                    root_ui.title_bar_with(tb_desc);
                    if effective_bar_h > 1.0 {
                        let pill_h = 24.0_f32.min((effective_bar_h - 4.0).max(16.0));
                        let pill_y = (effective_bar_h - pill_h) * 0.5;
                        let pill_rect =
                            Rect::new(8.0, pill_y, WORKSPACE_SWITCHER_PILL_WIDTH, pill_h);
                        self.last_tab_actions_anchor_rect = Some(pill_rect);
                        if self.config.show_workspace_switcher_pill {
                            self.emit_window_switcher_pill(root_ui, pill_rect, blocked);
                        }
                    }
                }

                let body_rect = Rect::new(
                    0.0,
                    effective_bar_h,
                    viewport.width().max(1.0),
                    (viewport.height() - effective_bar_h).max(1.0),
                );
                let mut body_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(body_rect.height()))
                    .flex_grow(1.0)
                    .flags(NodeFlags::CLIP);
                body_desc.min_width = Dim::px(0.0);
                body_desc.min_height = Dim::px(0.0);
                body_desc.flex_shrink = 1.0;

                root_ui.container(mix_key(shell_root_key, 0x424F_4459), body_desc, |body_ui| {
                    if let Some(zoom_id) = zoomed_group {
                        if let Some(group) = root_tree.find_group(zoom_id) {
                            let depth = root_tree.group_nesting_depth(zoom_id).unwrap_or(0);
                            self.render_tab_group(
                                body_ui,
                                group,
                                body_rect,
                                depth,
                                effective_bar_h,
                                fused && depth == 0 && root_tree.id() == group.id,
                                blocked,
                                delegate,
                            );
                            return;
                        }
                    }
                    self.render_layout_node(
                        body_ui,
                        &root_tree,
                        body_rect,
                        0,
                        effective_bar_h,
                        fused,
                        blocked,
                        delegate,
                    );
                });
            }

            let _ = self
                .docking_preview_motion
                .step(preview_dt_secs, root_ui.ctx.motion_policy);
            if let Some((preview_rect, is_nest, preview_opacity)) =
                self.docking_preview_motion.current_render_state()
            {
                let overlay_bounds = Rect::new(
                    0.0,
                    0.0,
                    viewport.width().max(1.0),
                    viewport.height().max(1.0),
                );
                let dock_overlay_desc = RawNodeDesc::container()
                    .absolute()
                    .bounds(
                        overlay_bounds.origin.x,
                        overlay_bounds.origin.y,
                        overlay_bounds.width(),
                        overlay_bounds.height(),
                    )
                    .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                        WorkspaceZLayer::DockingOverlay.z_base(),
                    )))
                    .flags(NodeFlags::CLIP);
                root_ui.add_with_layout(
                    mix_key(shell_root_key, 0x444F_434B),
                    dock_overlay_desc,
                    WorkspaceDockingPreviewWidget::new(preview_rect, is_nest, preview_opacity)
                        .with_corner_radius(self.overlay_corner_radius),
                );
            }

            if self.window_content_overlay_active {
                let top_inset = effective_bar_h.clamp(0.0, viewport.height().max(0.0));
                let overlay_rect = Rect::new(
                    0.0,
                    top_inset,
                    viewport.width().max(1.0),
                    (viewport.height() - top_inset).max(1.0),
                );
                let overlay_container = RawNodeDesc::container()
                    .column()
                    .absolute()
                    .bounds(
                        overlay_rect.origin.x,
                        overlay_rect.origin.y,
                        overlay_rect.width(),
                        overlay_rect.height(),
                    )
                    .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                        WorkspaceZLayer::WindowContentOverlay.z_base(),
                    )))
                    .flags(NodeFlags::CLIP);

                root_ui.container(
                    mix_key(shell_root_key, 0x4F56_4C59),
                    overlay_container,
                    |ov| {
                        let scrim_desc = RawNodeDesc::container()
                            .absolute()
                            .inset(Edges::all(0.0))
                            .width(Dim::percent(100.0))
                            .height(Dim::percent(100.0));
                        ov.add_with_layout(
                            WORKSPACE_CONTENT_OVERLAY_NODE_KEY,
                            scrim_desc,
                            WorkspaceContentOverlayScrim::default(),
                        );
                        render_overlay(ov);
                    },
                );
            }

            if let Some(ov_group_id) = self.overflow_menu_group {
                if let Some(group) = root_tree.find_group(ov_group_id) {
                    let group_key = self.group_node_key(ov_group_id);
                    let popup_key = self.overflow_popup_node_key(ov_group_id);
                    let anchor_key = workspace_tab_overflow_node(group_key);
                    let items =
                        self.build_tab_items_with_assets(group, delegate, Some(root_ui.assets()));
                    let row_h = 28.0;
                    let row_gap = 2.0;
                    let pad = 6.0;
                    let popup_w = 220.0;
                    let natural_h = (items.len() as f32 * row_h
                        + items.len().saturating_sub(1) as f32 * row_gap
                        + pad * 2.0)
                        .max(44.0);
                    let min_h = (row_h * 3.0 + row_gap * 2.0 + pad * 2.0).min(natural_h);
                    let strip_r = self
                        .strip_rects
                        .get(&ov_group_id)
                        .copied()
                        .unwrap_or_else(|| Rect::new(0.0, effective_bar_h, 300.0, 36.0));
                    let placed = place_adaptive_popup(
                        strip_r,
                        Vec2::new(popup_w, natural_h),
                        Vec2::new(popup_w, min_h),
                        viewport,
                        Placement::BottomEnd,
                        TOOLTIP_VIEWPORT_MARGIN,
                    );
                    let entry = OverlayEntry::menu(popup_key, anchor_key, placed.rect);
                    let slide_edge = crate::overlay_motion::slide_edge_from_placement(Some(
                        placed.chosen_placement,
                    ));

                    root_ui.popup_slide_scope(popup_key, placed.rect, slide_edge, |scope_ui| {
                        scope_ui.overlay_layer(popup_key, entry, |menu_ui| {
                            let list_desc = RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .padding(Edges::all(pad))
                                .gap(row_gap);
                            menu_ui.scroll_view(
                                mix_key(popup_key, 1),
                                ScrollViewConfig::vertical()
                                    .layout(list_desc)
                                    .adaptive(true)
                                    .persistence(ScrollPersistence::Ephemeral),
                                |list| {
                                    for item in &items {
                                        let item_key =
                                            workspace_overflow_item_node(group_key, item.slot_id);
                                        let btn =
                                            ButtonDesc::list_item(item.title.clone(), item.active);
                                        list.button(item_key, btn);
                                    }
                                },
                            );
                        });
                    });
                }
            }

            if self.context_menu.is_open() {
                if self.context_menu.is_target_valid(&self.workspace) {
                    let menu_key = self.context_menu_key();
                    let effective_key = root_ui.scoped_key(menu_key);
                    self.context_menu.set_effective_key(effective_key);
                    let desc = MenuDesc::context_menu(
                        Rect::new(0.0, 0.0, 248.0, 0.0),
                        self.context_menu.items().to_vec(),
                    );
                    root_ui.context_menu(menu_key, desc, self.context_menu.state());
                } else {
                    let _ = self
                        .context_menu
                        .dismiss(ContextMenuDismissReason::HostGone);
                }
            }

            if let Some(editor) = self.color_group_editor.clone() {
                let anchor_rect = Rect::new(editor.anchor_pos.x, editor.anchor_pos.y, 1.0, 1.0);
                let selected_idx = TabGroupColor::presets()
                    .iter()
                    .position(|c| *c == editor.selected_color)
                    .unwrap_or(0);
                let draft = if editor.title_edit.is_editing() {
                    editor.title_edit.draft().text().to_owned()
                } else {
                    editor.title_edit.value().to_owned()
                };
                let popover_widget = ColorGroupEditorPopoverWidget::new(
                    self.config.base_key,
                    anchor_rect,
                    viewport,
                    draft,
                    selected_idx,
                    self.dark_mode,
                );
                self.last_color_group_editor_rect = Some(popover_widget.compute_geometry().bounds);
                let pop_desc = RawNodeDesc::container().absolute().bounds(
                    0.0,
                    0.0,
                    viewport.width().max(1.0),
                    viewport.height().max(1.0),
                );
                root_ui.add_with_layout(
                    mix_key(shell_root_key, 0x4347_5057),
                    pop_desc,
                    popover_widget,
                );
            } else {
                self.last_color_group_editor_rect = None;
            }

            if self.tab_actions_flyout.open {
                let anchor_rect = self
                    .tab_actions_flyout
                    .anchor_override
                    .or(self.last_tab_actions_anchor_rect)
                    .unwrap_or_else(|| Rect::new(4.0, 4.0, 26.0, 26.0));
                let open_tabs = self.build_open_tab_flyout_entries(delegate);
                let recently_closed = collect_recently_closed_entries(&self.closed_history, 16);
                let mut flyout_state = self.tab_actions_flyout.clone();
                flyout_state.hover_preview_suppressed = self.hover_preview_suppressed_override;
                let flyout_widget = TabActionsFlyoutWidget {
                    base_key: self.config.base_key,
                    anchor_rect,
                    viewport,
                    vertical_tabs,
                    can_organize_tabs: delegate.can_organize_tabs(),
                    state: flyout_state,
                    open_tabs,
                    recently_closed,
                    external_space_tabs: self.external_space_tabs.clone(),
                };
                let flyout_desc = RawNodeDesc::container().absolute().bounds(
                    0.0,
                    0.0,
                    viewport.width().max(1.0),
                    viewport.height().max(1.0),
                );
                root_ui.add_with_layout(
                    mix_key(shell_root_key, 0x5441_4657),
                    flyout_desc,
                    flyout_widget,
                );
            }

            if self.workspace_spaces_flyout.open {
                let anchor_rect = self
                    .tab_actions_flyout
                    .anchor_override
                    .or(self.last_tab_actions_anchor_rect)
                    .unwrap_or_else(|| Rect::new(4.0, 4.0, 26.0, 26.0));
                let spaces = self.build_workspace_space_flyout_entries();
                let spaces_widget = WorkspaceSpacesFlyoutWidget {
                    base_key: self.config.base_key,
                    anchor_rect,
                    viewport,
                    dark_mode: self.dark_mode,
                    state: self.workspace_spaces_flyout.clone(),
                    spaces,
                };
                let spaces_desc = RawNodeDesc::container().absolute().bounds(
                    0.0,
                    0.0,
                    viewport.width().max(1.0),
                    viewport.height().max(1.0),
                );
                root_ui.add_with_layout(
                    mix_key(shell_root_key, 0x5753_4657),
                    spaces_desc,
                    spaces_widget,
                );
            }
        });
    }

    fn emit_window_switcher_pill(&self, ui: &mut ViewBuilder<'_>, rect: Rect, blocked: bool) {
        let active_name = self
            .space_manager
            .space_for_window(self.workspace.window_id())
            .and_then(|sid| self.space_manager.space(sid))
            .map_or_else(|| "Workspaces".to_owned(), |s| s.name.clone());
        let pill_desc = RawNodeDesc::container().absolute().bounds(
            rect.origin.x,
            rect.origin.y,
            rect.size.x,
            rect.size.y,
        );
        ui.add_with_layout(
            self.workspace_switcher_pill_key(),
            pill_desc,
            WindowChromeEntryWidget {
                label: format!("Workspace: {active_name}"),
                icon: FluentIcon::Layers,
                is_pill: true,
                interaction_blocked: blocked,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_layout_node<D: WorkspaceDelegate>(
        &mut self,
        ui: &mut ViewBuilder<'_>,
        node: &LayoutNode,
        bounds: Rect,
        depth: usize,
        inherited_top_inset: f32,
        is_root_fused: bool,
        interaction_blocked: bool,
        delegate: &mut D,
    ) {
        match node {
            LayoutNode::TabGroup(group) => {
                self.render_tab_group(
                    ui,
                    group,
                    bounds,
                    depth,
                    inherited_top_inset,
                    is_root_fused,
                    interaction_blocked,
                    delegate,
                );
            }
            LayoutNode::Split(split) => {
                self.render_split_node(
                    ui,
                    split,
                    bounds,
                    depth,
                    inherited_top_inset,
                    interaction_blocked,
                    delegate,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_split_node<D: WorkspaceDelegate>(
        &mut self,
        ui: &mut ViewBuilder<'_>,
        split: &SplitNode,
        bounds: Rect,
        depth: usize,
        inherited_top_inset: f32,
        interaction_blocked: bool,
        delegate: &mut D,
    ) {
        let is_horizontal = split.orientation == SplitOrientation::Horizontal;
        let split_key = self.split_node_key(split.id);
        let min_ratio = self.workspace.policy().min_split_ratio as f32;
        let max_ratio = self.workspace.policy().max_split_ratio as f32;
        let min_extent = self.workspace.policy().min_pane_extent as f32;

        if split.children.len() == 2 {
            let ratio = split.weights.first().copied().unwrap_or(0.5) as f32;
            let axis = if is_horizontal {
                ScrollAxis::Horizontal
            } else {
                ScrollAxis::Vertical
            };
            let mut pane = SplitPane::with_rect(bounds, axis)
                .with_ratio(ratio)
                .with_min_ratio(min_ratio)
                .with_max_ratio(max_ratio)
                .with_minimums(min_extent, min_extent);

            if !interaction_blocked {
                let commits = Arc::clone(&self.pending_split_commits);
                let split_id = split.id;
                pane = pane.on_ratio_commit(move |committed| {
                    commits
                        .lock()
                        .expect("split commit lock")
                        .push(PendingSplitCommit {
                            split_id,
                            divider_index: 0,
                            new_first_ratio: f64::from(committed),
                        });
                });
            }

            let (first_rect, second_rect) = if is_horizontal {
                let first_w = (bounds.width() * ratio).max(1.0);
                let second_w = (bounds.width() - first_w).max(1.0);
                (
                    Rect::new(bounds.origin.x, bounds.origin.y, first_w, bounds.height()),
                    Rect::new(
                        bounds.origin.x + first_w,
                        bounds.origin.y,
                        second_w,
                        bounds.height(),
                    ),
                )
            } else {
                let first_h = (bounds.height() * ratio).max(1.0);
                let second_h = (bounds.height() - first_h).max(1.0);
                (
                    Rect::new(bounds.origin.x, bounds.origin.y, bounds.width(), first_h),
                    Rect::new(
                        bounds.origin.x,
                        bounds.origin.y + first_h,
                        bounds.width(),
                        second_h,
                    ),
                )
            };

            let first_child = &split.children[0];
            let second_child = &split.children[1];
            let shared = std::cell::RefCell::new((self, delegate));
            ui.split_pane_with(
                split_key,
                pane,
                |first_ui| {
                    let (shell, del) = &mut *shared.borrow_mut();
                    shell.render_layout_node(
                        first_ui,
                        first_child,
                        first_rect,
                        depth,
                        inherited_top_inset,
                        false,
                        interaction_blocked,
                        *del,
                    );
                },
                |second_ui| {
                    let (shell, del) = &mut *shared.borrow_mut();
                    shell.render_layout_node(
                        second_ui,
                        second_child,
                        second_rect,
                        depth,
                        inherited_top_inset,
                        false,
                        interaction_blocked,
                        *del,
                    );
                },
            );
            return;
        }

        self.multi_split_bounds
            .insert(split.id, (bounds, is_horizontal));
        let mut container_desc = if is_horizontal {
            RawNodeDesc::container().row()
        } else {
            RawNodeDesc::container().column()
        };
        container_desc = container_desc
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        container_desc.min_width = Dim::px(0.0);
        container_desc.min_height = Dim::px(0.0);

        let child_count = split.children.len();
        let gutter_count = child_count.saturating_sub(1);
        let gutter_total = gutter_count as f32 * SPLIT_HANDLE;
        let usable_extent = if is_horizontal {
            (bounds.width() - gutter_total).max(1.0)
        } else {
            (bounds.height() - gutter_total).max(1.0)
        };

        ui.container(split_key, container_desc, |split_ui| {
            let mut cursor = 0.0_f32;
            for (idx, (child, &weight)) in
                split.children.iter().zip(split.weights.iter()).enumerate()
            {
                let w_f32 = weight as f32;
                let child_rect = if is_horizontal {
                    let cw = (usable_extent * w_f32).max(1.0);
                    let r = Rect::new(
                        bounds.origin.x + cursor,
                        bounds.origin.y,
                        cw,
                        bounds.height(),
                    );
                    cursor += cw;
                    r
                } else {
                    let ch = (usable_extent * w_f32).max(1.0);
                    let r = Rect::new(
                        bounds.origin.x,
                        bounds.origin.y + cursor,
                        bounds.width(),
                        ch,
                    );
                    cursor += ch;
                    r
                };

                let mut slot_desc = RawNodeDesc::container().column().flags(NodeFlags::CLIP);
                slot_desc.min_width = Dim::px(0.0);
                slot_desc.min_height = Dim::px(0.0);
                slot_desc.flex_grow = w_f32.max(0.0);
                slot_desc.flex_shrink = 1.0;
                slot_desc.flex_basis = Dim::px(0.0);

                split_ui.container(mix_key(split_key, idx as u64 + 1), slot_desc, |child_ui| {
                    self.render_layout_node(
                        child_ui,
                        child,
                        child_rect,
                        depth,
                        inherited_top_inset,
                        false,
                        interaction_blocked,
                        delegate,
                    );
                });

                if idx + 1 < child_count {
                    cursor += SPLIT_HANDLE;
                    let gutter_key = self.multi_split_gutter_node_key(split.id, idx);
                    let (is_active, is_snapped) = self
                        .multi_split_gutter_drag
                        .as_ref()
                        .filter(|d| d.split_id == split.id && d.divider_index == idx)
                        .map_or((false, false), |d| (true, d.snapped));
                    let mut gutter_desc = if is_horizontal {
                        RawNodeDesc::container()
                            .width(Dim::px(SPLIT_HANDLE))
                            .height(Dim::percent(100.0))
                    } else {
                        RawNodeDesc::container()
                            .width(Dim::percent(100.0))
                            .height(Dim::px(SPLIT_HANDLE))
                    };
                    gutter_desc.flex_shrink = 0.0;
                    let axis = if is_horizontal {
                        ScrollAxis::Horizontal
                    } else {
                        ScrollAxis::Vertical
                    };
                    let base_z = WorkspaceZLayer::WorkspacePane.z_base();
                    let pair_first = split.weights.get(idx).copied().unwrap_or(0.5);
                    let pair_second = split.weights.get(idx + 1).copied().unwrap_or(0.5);
                    let pair_sum = (pair_first + pair_second).max(1e-6);
                    let pair_ratio_pct = (pair_first / pair_sum * 100.0).clamp(0.0, 100.0);
                    let min_pct = (f64::from(min_ratio) * 100.0).clamp(0.0, 50.0);
                    let max_pct = (f64::from(max_ratio) * 100.0).clamp(50.0, 100.0);
                    let mut bar = SplitterBar::new(axis)
                        .with_align(SplitterLineAlign::Center)
                        .with_grip_style(SplitGripStyle::Dots)
                        .with_idle_visible(true)
                        .with_hit_layer(unbound_input::HitLayer::Canvas)
                        .with_z(base_z.saturating_add(2))
                        .with_hit_z(u32::from(base_z.saturating_add(3)))
                        .with_disabled(interaction_blocked)
                        .with_active(is_active)
                        .with_snapped(is_snapped)
                        .with_a11y_label(format!("Split pane divider {}", idx + 1))
                        .with_numeric_range(pair_ratio_pct, min_pct, max_pct, Some(5.0));
                    if !interaction_blocked {
                        let commits_dbl = Arc::clone(&self.pending_split_commits);
                        let split_id = split.id;
                        bar = bar.on_double_click(move || {
                            if let Ok(mut commits) = commits_dbl.lock() {
                                commits.push(PendingSplitCommit {
                                    split_id,
                                    divider_index: idx,
                                    new_first_ratio: 0.5,
                                });
                            }
                        });
                        let commits_nudge = Arc::clone(&self.pending_split_commits);
                        bar = bar.on_nudge(move |step_px| {
                            let delta_w = f64::from(step_px / usable_extent.max(1.0));
                            let next_ratio = ((pair_first + delta_w) / pair_sum)
                                .clamp(f64::from(min_ratio), f64::from(max_ratio));
                            if let Ok(mut commits) = commits_nudge.lock() {
                                commits.push(PendingSplitCommit {
                                    split_id,
                                    divider_index: idx,
                                    new_first_ratio: next_ratio,
                                });
                            }
                        });
                    }
                    split_ui.add_with_layout(gutter_key, gutter_desc, bar);
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tab_group<D: WorkspaceDelegate>(
        &mut self,
        ui: &mut ViewBuilder<'_>,
        group: &TabGroupNode,
        bounds: Rect,
        depth: usize,
        inherited_top_inset: f32,
        fused_in_title_bar: bool,
        interaction_blocked: bool,
        delegate: &mut D,
    ) {
        let group_key = self.group_node_key(group.id);
        let is_focused = self.workspace.focused_group_id() == group.id;
        let is_split = self.is_split();
        let hosted_in_vertical_strip = self.workspace.policy().vertical_tabs
            && depth == 0
            && self.workspace.focused_group_id() == group.id;
        let omit_horizontal_strip = fused_in_title_bar || hosted_in_vertical_strip;
        let own_header_h = if omit_horizontal_strip {
            0.0
        } else {
            self.config.embedded_tab_bar_height
        };
        let metrics = NestedFrameMetrics::resolve(depth, inherited_top_inset, own_header_h);
        self.rendered_top_insets
            .insert(group.id, metrics.child_top_inset);
        self.rendered_depth_tokens.insert(group.id, metrics);

        let mut pane_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        pane_desc.min_width = Dim::px(0.0);
        pane_desc.min_height = Dim::px(0.0);

        let group_scope = unbound_workspace::Workspace::group_focus_scope(
            unbound_input::ScopeId::from_raw(group_key),
        );
        ui.focus_scope(group_scope, |scope_ui| {
            scope_ui.container(group_key, pane_desc, |pane_ui| {
                let frame_desc = RawNodeDesc::container()
                    .absolute()
                    .inset(Edges::all(0.0))
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0));
                pane_ui.add_with_layout(
                    mix_key(group_key, 0x4652_414D),
                    frame_desc,
                    WorkspacePaneFrameWidget::new(depth, is_focused).with_split(is_split),
                );

                if !omit_horizontal_strip {
                    let items = self.build_tab_items_with_assets(
                        group,
                        delegate,
                        Some(pane_ui.assets()),
                    );
                    let mut scroll_x = self.tab_scroll_offset(group.id);
                    let strip_rect = Rect::new(
                        bounds.origin.x,
                        bounds.origin.y,
                        bounds.width().max(1.0),
                        own_header_h,
                    );
                    self.strip_rects.insert(group.id, strip_rect);
                    let tab_sizing = self.config.tab_sizing.sanitized();
                    let mut emb_layout = WorkspaceTabStripLayout::compute(
                        strip_rect,
                        &items,
                        scroll_x,
                        tab_sizing,
                        self.config.allow_add_tab,
                        self.config.show_add_dropdown,
                        false,
                        self.config.show_tab_list_button,
                    );
                    let active_changed =
                        self.last_active_slots.get(&group.id).copied() != Some(group.active_slot);
                    if active_changed {
                        self.last_active_slots.insert(group.id, group.active_slot);
                        let reveal_x = emb_layout.active_reveal_scroll_x;
                        if (reveal_x - scroll_x).abs() > 0.5 {
                            scroll_x = reveal_x;
                            self.tab_scroll_offsets.insert(group.id, scroll_x);
                            emb_layout = WorkspaceTabStripLayout::compute(
                                strip_rect,
                                &items,
                                scroll_x,
                                tab_sizing,
                                self.config.allow_add_tab,
                                self.config.show_add_dropdown,
                                false,
                                self.config.show_tab_list_button,
                            );
                        }
                    }
                    self.record_add_anchors(
                        group.id,
                        emb_layout.add_button_rect,
                        emb_layout.add_dropdown_button_rect,
                        Placement::BottomStart,
                    );

                    let emb_tab_offsets = self.sync_group_tab_reorder_offsets(
                        group.id,
                        &items,
                        &emb_layout.tab_rects,
                        strip_rect.origin.x,
                        scroll_x,
                        TabStripMotionMode::Embedded,
                    );
                    let mut strip_widget = WorkspaceTabStripWidget::embedded(group_key, items)
                        .with_tab_visual_offsets(emb_tab_offsets)
                        .with_add_dropdown(self.config.show_add_dropdown)
                        .with_show_tab_list_button(self.config.show_tab_list_button)
                        .with_pointer_state(
                            self.hovered_tab_strip_node,
                            self.pressed_tab_strip_node,
                            pane_ui.ctx.focused,
                        );
                    strip_widget.scroll_x = scroll_x;
                    strip_widget.tab_sizing = self.config.tab_sizing.sanitized();
                    strip_widget.allow_add = self.config.allow_add_tab;
                    strip_widget.interaction_blocked = interaction_blocked;

                    let mut strip_desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(own_header_h))
                        .flags(NodeFlags::CLIP);
                    strip_desc.min_width = Dim::px(0.0);
                    strip_desc.min_height = Dim::px(0.0);
                    strip_desc.flex_shrink = 0.0;
                    pane_ui.add_with_layout(
                        self.tab_strip_node_key(group.id),
                        strip_desc,
                        strip_widget,
                    );
                }

                let content_bounds = Rect::new(
                    bounds.origin.x,
                    bounds.origin.y + own_header_h,
                    bounds.width().max(1.0),
                    (bounds.height() - own_header_h).max(1.0),
                );
                let mut content_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(content_bounds.height()))
                    .flex_grow(1.0)
                    .flags(NodeFlags::CLIP);
                content_desc.min_width = Dim::px(0.0);
                content_desc.min_height = Dim::px(0.0);
                content_desc.flex_shrink = 1.0;

                let active_slot = group
                    .active_slot
                    .and_then(|sid| group.find_slot(sid))
                    .or_else(|| group.slots.first());

                if let Some(slot) = active_slot {
                    match &slot.kind {
                        TabSlotKind::Page(content_id) => {
                            let active_mount_key = Self::stable_content_mount_key(*content_id);
                            let mut page_specs = Vec::new();
                            let mut page_lookup: FxHashMap<u64, (SlotId, ContentId)> =
                                FxHashMap::default();
                            for candidate in &group.slots {
                                if let TabSlotKind::Page(cid) = candidate.kind {
                                    let mk = Self::stable_content_mount_key(cid);
                                    page_specs.push(
                                        ContentPageSpec::new(mk)
                                            .with_renderable(!self.faulted_contents.contains_key(&cid)),
                                    );
                                    page_lookup.insert(mk, (candidate.id, cid));
                                }
                            }
                            let axis = if self.is_vertical_tabs() && depth == 0 {
                                NavigationAxis::Vertical
                            } else {
                                NavigationAxis::Horizontal
                            };
                            let host_desc = ContentTransitionHostDesc::new(
                                page_specs,
                                active_mount_key,
                            )
                            .with_axis(axis)
                            .with_transition_mode(self.config.content_transition_mode)
                            .with_default_mount_policy(self.config.content_mount_policy);
                            let window_id = self.workspace.window_id();
                            let group_id = group.id;
                            let default_inset = self.config.default_content_inset;
                            let mut newly_faulted: Vec<(ContentId, String)> = Vec::new();
                            pane_ui.container(
                                mix_key(group_key, 0x434F_4E54),
                                content_desc,
                                |content_ui| {
                                    content_ui.content_transition_host(
                                        mix_key(group_key, 0x434F_72A5),
                                        host_desc,
                                        |host_page_ui, page_mount_key| {
                                            let Some(&(slot_id, page_content_id)) =
                                                page_lookup.get(&page_mount_key)
                                            else {
                                                return;
                                            };
                                            let render_ctx = WorkspaceContentRenderContext {
                                                window_id,
                                                group_id,
                                                slot_id,
                                                content_id: page_content_id,
                                                is_focused_pane: is_focused,
                                                nesting_depth: depth,
                                                top_inset: metrics.child_top_inset,
                                                mount_key: page_mount_key,
                                            };
                                            let effective_inset = delegate
                                                .content_inset(page_content_id)
                                                .unwrap_or(default_inset)
                                                .resolve();
                                            let mut inset_desc = RawNodeDesc::container()
                                                .column()
                                                .width(Dim::percent(100.0))
                                                .height(Dim::percent(100.0))
                                                .padding(effective_inset)
                                                .flex_grow(1.0);
                                            inset_desc.min_width = Dim::px(0.0);
                                            inset_desc.min_height = Dim::px(0.0);
                                            let existing_fault = self
                                                .faulted_contents
                                                .get(&page_content_id)
                                                .cloned();
                                            let retry_key =
                                                self.content_fault_retry_key(page_content_id);
                                            host_page_ui.container(
                                                mix_key(page_mount_key, 0x494E_5354),
                                                inset_desc,
                                                |padded_ui| {
                                                    if let Some(summary) = existing_fault.as_deref()
                                                    {
                                                        Self::render_content_fault_placeholder(
                                                            padded_ui,
                                                            page_content_id,
                                                            summary,
                                                            retry_key,
                                                        );
                                                    } else {
                                                        padded_ui.unscoped(|unscoped_ui| {
                                                            unscoped_ui.scope(
                                                                page_mount_key,
                                                                |scoped_ui| {
                                                                    let boundary_key = mix_key(
                                                                        page_mount_key,
                                                                        0x4552_5242,
                                                                    );
                                                                    scoped_ui.with_error_boundary(
                                                                        boundary_key,
                                                                        |inner_ui| {
                                                                            delegate.render_content(
                                                                                page_content_id,
                                                                                &render_ctx,
                                                                                inner_ui,
                                                                            );
                                                                        },
                                                                        |summary, fallback_ui| {
                                                                            newly_faulted.push((
                                                                                page_content_id,
                                                                                summary.to_owned(),
                                                                            ));
                                                                            Self::render_content_fault_placeholder(
                                                                                fallback_ui,
                                                                                page_content_id,
                                                                                summary,
                                                                                retry_key,
                                                                            );
                                                                        },
                                                                    );
                                                                },
                                                            );
                                                        });
                                                    }
                                                },
                                            );
                                        },
                                    );
                                },
                            );
                            for (cid, summary) in newly_faulted {
                                self.faulted_contents.insert(cid, summary);
                            }
                        }
                        TabSlotKind::Nested(sub_tree) => {
                            pane_ui.container(
                                mix_key(group_key, 0x4E45_5354),
                                content_desc,
                                |nested_ui| {
                                    self.render_layout_node(
                                        nested_ui,
                                        sub_tree,
                                        content_bounds,
                                        depth + 1,
                                        metrics.child_top_inset,
                                        false,
                                        interaction_blocked,
                                        delegate,
                                    );
                                },
                            );
                        }
                    }
                }
            });
        });
    }

    fn render_content_fault_placeholder(
        ui: &mut ViewBuilder<'_>,
        content_id: ContentId,
        summary: &str,
        retry_key: u64,
    ) {
        ui.unscoped(|root_ui| {
            let mount_key = Self::stable_content_mount_key(content_id);
            let host_key = mix_key(mount_key, 0x464C_5448);
            let card_key = mix_key(mount_key, 0x464C_5443);
            let title_key = mix_key(mount_key, 0x464C_5454);
            let body_key = mix_key(mount_key, 0x464C_5442);

            let host_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .align(Align::Center)
                .justify(Justify::Center)
                .padding(Edges::all(24.0));

            let card_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(420.0))
                .padding(Edges::all(20.0))
                .gap(12.0)
                .radius(8.0)
                .fill(u32::from(Token::SURFACE_RAISED.raw()))
                .border(u32::from(Token::OUTLINE.raw()), 1.0);

            let display_summary = if summary.trim().is_empty() {
                "An unexpected view error occurred in this tab."
            } else {
                summary
            };

            root_ui.container(host_key, host_desc, |host_ui| {
                host_ui.container(card_key, card_desc, |card_ui| {
                    let mut title_style = unbound_text::TextStyle::sized(15.0);
                    title_style.weight = 600;
                    card_ui.text(title_key, "View Error", title_style);
                    card_ui.text(
                        body_key,
                        display_summary,
                        unbound_text::TextStyle::sized(12.0),
                    );
                    card_ui.button(
                        retry_key,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 88.0, 30.0), "Retry"),
                    );
                });
            });
        });
    }

    fn build_tab_items<D: WorkspaceDelegate>(
        &self,
        group: &TabGroupNode,
        delegate: &D,
    ) -> Vec<WorkspaceTabVisualItem> {
        self.build_tab_items_with_assets(group, delegate, None)
    }

    fn build_tab_items_with_assets<D: WorkspaceDelegate>(
        &self,
        group: &TabGroupNode,
        delegate: &D,
        assets: Option<&crate::assets::AssetHub>,
    ) -> Vec<WorkspaceTabVisualItem> {
        group
            .slots
            .iter()
            .map(|slot| {
                let active = group.active_slot == Some(slot.id);
                let color_group = slot
                    .color_group_id
                    .and_then(|cg_id| group.find_color_group(cg_id))
                    .map(|cg| WorkspaceTabColorGroupTag {
                        color_group_id: cg.id.raw(),
                        title: cg.title.clone(),
                        rgba: cg.color.rgba(self.dark_mode),
                        collapsed: cg.collapsed,
                    });
                match &slot.kind {
                    TabSlotKind::Page(cid) => {
                        let meta = delegate.tab_meta(*cid);
                        let raw_icon = meta.resolved_widget_icon();
                        let icon = match assets {
                            Some(hub) => crate::resolve_widget_icon(hub, raw_icon),
                            None => raw_icon,
                        };
                        WorkspaceTabVisualItem {
                            slot_id: slot.id.raw(),
                            title: slot.custom_title.clone().unwrap_or(meta.title),
                            active,
                            pinned: slot.pinned,
                            closable: meta.closable && !slot.pinned,
                            is_nested: false,
                            dirty: meta.dirty,
                            badge: meta.badge,
                            color_group,
                            opacity: 1.0,
                            icon,
                            icon_badge: None,
                            border_highlight: None,
                        }
                    }
                    TabSlotKind::Nested(sub_tree) => {
                        let title = slot.custom_title.clone().unwrap_or_else(|| {
                            let first_title = sub_tree
                                .collect_content_ids()
                                .into_iter()
                                .next()
                                .map(|cid| delegate.tab_meta(cid).title);
                            format_unnamed_nested_title(
                                first_title.as_deref(),
                                sub_tree.total_leaf_tab_count(),
                            )
                        });
                        WorkspaceTabVisualItem {
                            slot_id: slot.id.raw(),
                            title,
                            active,
                            pinned: slot.pinned,
                            closable: !slot.pinned,
                            is_nested: true,
                            dirty: false,
                            badge: None,
                            color_group,
                            opacity: 1.0,
                            icon: unbound_widgets::WidgetIcon::None,
                            icon_badge: None,
                            border_highlight: None,
                        }
                    }
                }
            })
            .collect()
    }

    fn sync_chrome_collapse_clock(&mut self, now_secs: f64) -> bool {
        let Some(prev) = self.last_clock_secs else {
            self.last_clock_secs = Some(now_secs);
            return false;
        };
        let dt_secs = (now_secs - prev).max(0.0);
        self.last_clock_secs = Some(now_secs);
        if dt_secs > 0.0 {
            self.step_chrome_collapse((dt_secs * 1000.0) as f32)
        } else {
            false
        }
    }

    fn step_chrome_collapse(&mut self, dt_ms: f32) -> bool {
        let full_bar_h = if self.is_shell_fused() {
            self.config.fused_title_bar_height
        } else {
            self.config.split_title_bar_height
        };
        let input = ChromeCollapseInput {
            allow_chrome_collapse: self.config.allow_chrome_collapse
                && self.workspace.policy().allow_chrome_collapse,
            is_split: self.is_split(),
            drag_docking_active: self.docking_overlay_active
                || self.tab_drag.is_some_and(|s| s.dragging),
            popup_open: self.tab_actions_flyout.open
                || self.workspace_spaces_flyout.open
                || self.overflow_menu_group.is_some()
                || self.context_menu.is_open()
                || self.color_group_editor.is_some(),
            pointer_pos: self.last_pointer_pos,
            full_bar_height: full_bar_h,
        };
        self.chrome_collapse.advance(dt_ms, input)
    }

    fn active_focused_content_id(&self) -> Option<ContentId> {
        let group = self
            .workspace
            .root()
            .find_group(self.workspace.focused_group_id())?;
        let active_id = group.active_slot?;
        let slot = group.find_slot(active_id)?;
        match &slot.kind {
            TabSlotKind::Page(cid) => Some(*cid),
            TabSlotKind::Nested(sub) => sub.collect_content_ids().into_iter().next(),
        }
    }

    fn register_closable_tab_pointer_targets<D: WorkspaceDelegate>(
        &self,
        ui: &mut ViewBuilder<'_>,
        delegate: &D,
    ) {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if let Some(group) = self.workspace.root().find_group(group_id) {
                for slot in &group.slots {
                    let closable = match &slot.kind {
                        TabSlotKind::Page(cid) => delegate.tab_meta(*cid).closable && !slot.pinned,
                        TabSlotKind::Nested(_) => !slot.pinned,
                    };
                    if closable {
                        let card_key = workspace_tab_card_node(group_key, slot.id.raw());
                        let close_key = workspace_tab_close_node(group_key, slot.id.raw());
                        let target = unbound_input::PointerTargetContext::tab_item(card_key);
                        ui.register_pointer_target_context(card_key, target.clone());
                        ui.register_pointer_target_context(close_key, target);
                    }
                }
            }
        }
    }

    fn resolve_tab_card_node(&self, node: u64) -> Option<(WorkspaceNodeId, SlotId)> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if let Some(group) = self.workspace.root().find_group(group_id) {
                for slot in &group.slots {
                    if workspace_tab_card_node(group_key, slot.id.raw()) == node {
                        return Some((group_id, slot.id));
                    }
                }
            }
        }
        None
    }

    fn resolve_tab_strip_node(&self, node: u64) -> Option<WorkspaceNodeId> {
        for group_id in self.workspace.root().collect_group_ids() {
            if self.tab_strip_node_key(group_id) == node {
                return Some(group_id);
            }
        }
        if node == TITLE_BAR_DRAG_ID && self.is_shell_fused() {
            return Some(self.workspace.focused_group_id());
        }
        None
    }

    fn resolve_close_node(&self, node: u64) -> Option<(WorkspaceNodeId, SlotId)> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if let Some(group) = self.workspace.root().find_group(group_id) {
                for slot in &group.slots {
                    if workspace_tab_close_node(group_key, slot.id.raw()) == node {
                        return Some((group_id, slot.id));
                    }
                }
            }
        }
        None
    }

    fn resolve_overflow_button_node(&self, node: u64) -> Option<WorkspaceNodeId> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if workspace_tab_list_node(group_key) == node
                || workspace_tab_overflow_node(group_key) == node
                || vertical_tab_list_node(group_key) == node
            {
                return Some(group_id);
            }
        }
        None
    }

    fn resolve_tab_list_anchor_rect<D: WorkspaceDelegate>(
        &self,
        group_id: WorkspaceNodeId,
        node: u64,
        delegate: &D,
    ) -> Rect {
        let group_key = self.group_node_key(group_id);
        let strip_r = self
            .strip_rects
            .get(&group_id)
            .copied()
            .unwrap_or_else(|| Rect::new(4.0, 4.0, 28.0, 28.0));
        if node == vertical_tab_list_node(group_key) && self.workspace.policy().vertical_tabs {
            let v_pinned = self.workspace.policy().vertical_strip_pinned;
            let flyout_open = !v_pinned && self.vertical_hover_state.flyout_open;
            if let Some(group) = self.workspace.root().find_group(group_id) {
                let items = self.build_tab_items(group, delegate);
                let scroll_y = self.tab_scroll_offset(group_id);
                let (target_rect, collapsed) = if flyout_open {
                    let flyout_w = self.workspace.policy().clamped_vertical_strip_width_dp();
                    (
                        Rect::new(
                            strip_r.origin.x,
                            strip_r.origin.y,
                            flyout_w,
                            strip_r.size.y.max(28.0),
                        ),
                        false,
                    )
                } else {
                    (strip_r, !v_pinned)
                };
                let v_layout = VerticalTabStripLayout::compute(
                    target_rect,
                    &items,
                    scroll_y,
                    self.config.allow_add_tab,
                    self.config.show_add_dropdown,
                    collapsed,
                    true,
                    true,
                    self.config.show_tab_list_button,
                );
                if let Some(anchor) = v_layout.tab_list_button_rect {
                    return anchor;
                }
            }
            if let Some(anchor) = self
                .last_vertical_strip_layout
                .as_ref()
                .and_then(|l| l.tab_list_button_rect)
            {
                return anchor;
            }
            return Rect::new(strip_r.origin.x + 6.0, strip_r.origin.y + 6.0, 28.0, 28.0);
        }
        if let Some(anchor) = self
            .compute_strip_layout_for_group(group_id, delegate)
            .and_then(|l| l.tab_list_button_rect)
        {
            return anchor;
        }
        Rect::new(
            strip_r.origin.x,
            strip_r.origin.y,
            28.0,
            strip_r.size.y.max(28.0),
        )
    }

    fn resolve_scroll_left_button_node(&self, node: u64) -> Option<WorkspaceNodeId> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if workspace_tab_scroll_left_node(group_key) == node {
                return Some(group_id);
            }
        }
        None
    }

    fn resolve_scroll_right_button_node(&self, node: u64) -> Option<WorkspaceNodeId> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if workspace_tab_scroll_right_node(group_key) == node {
                return Some(group_id);
            }
        }
        None
    }

    fn compute_strip_layout_for_group<D: WorkspaceDelegate>(
        &self,
        group_id: WorkspaceNodeId,
        delegate: &D,
    ) -> Option<WorkspaceTabStripLayout> {
        let group = self.workspace.root().find_group(group_id)?;
        let strip_rect = self.strip_rects.get(&group_id).copied()?;
        let items = self.build_tab_items(group, delegate);
        let scroll_x = self
            .tab_scroll_offsets
            .get(&group_id)
            .copied()
            .unwrap_or(0.0);
        let fused = self.config.enable_shell_fusion
            && !self.workspace.policy().vertical_tabs
            && self.workspace.root().collect_group_ids().len() == 1;
        Some(WorkspaceTabStripLayout::compute(
            strip_rect,
            &items,
            scroll_x,
            self.config.tab_sizing,
            self.config.allow_add_tab,
            self.config.show_add_dropdown,
            fused,
            self.config.show_tab_list_button,
        ))
    }

    fn resolve_color_group_header_node(
        &self,
        node: u64,
    ) -> Option<(WorkspaceNodeId, ColorGroupId)> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if let Some(group) = self.workspace.root().find_group(group_id) {
                for cg in &group.color_groups {
                    if workspace_color_group_header_node(group_key, cg.id.raw()) == node {
                        return Some((group_id, cg.id));
                    }
                }
            }
        }
        None
    }

    fn resolve_color_group_add_node(&self, node: u64) -> Option<(WorkspaceNodeId, ColorGroupId)> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if let Some(group) = self.workspace.root().find_group(group_id) {
                for cg in &group.color_groups {
                    if workspace_color_group_add_node(group_key, cg.id.raw()) == node {
                        return Some((group_id, cg.id));
                    }
                }
            }
        }
        None
    }

    fn resolve_color_group_edit_node(&self, node: u64) -> Option<(WorkspaceNodeId, ColorGroupId)> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if let Some(group) = self.workspace.root().find_group(group_id) {
                for cg in &group.color_groups {
                    if workspace_color_group_edit_node(group_key, cg.id.raw()) == node {
                        return Some((group_id, cg.id));
                    }
                }
            }
        }
        None
    }

    pub fn open_color_group_editor_for(
        &mut self,
        group_id: WorkspaceNodeId,
        color_group_id: ColorGroupId,
        anchor_pos: Vec2,
    ) -> bool {
        let Some(cg) = self
            .workspace
            .root()
            .find_group(group_id)
            .and_then(|g| g.find_color_group(color_group_id))
        else {
            return false;
        };
        let mut title_edit = InlineEditableTextState::new(cg.title.clone())
            .with_allow_empty(true)
            .with_trigger(EditTrigger::SingleClick);
        let _ = title_edit.begin_edit();
        self.color_group_editor = Some(ColorGroupEditorState {
            group_id,
            color_group_id,
            anchor_pos,
            title_edit,
            selected_color: cg.color,
        });
        true
    }

    fn sync_slow_drag_group_preview(&mut self) -> bool {
        let prev_preview = self.group_merge_preview;
        let next_preview = self
            .drag_coordinator
            .lock()
            .ok()
            .and_then(|coord| coord.slow_drag_group_preview())
            .map(|preview| WorkspaceGroupMergePreview {
                dragged_slot_id: preview.dragged_slot_id.raw(),
                target_slot_id: preview.target_slot_id.raw(),
                rgba: preview.preview_color.rgba(self.dark_mode),
            });
        self.group_merge_preview = next_preview;
        self.group_merge_preview != prev_preview
    }

    fn schedule_slow_drag_dwell_wake(&mut self, ctx: &mut AppContext) {
        let Some(remaining_ms) = self.slow_drag_remaining_dwell_ms() else {
            self.cancel_slow_drag_dwell_wake(ctx);
            return;
        };
        if remaining_ms == 0 {
            self.cancel_slow_drag_dwell_wake(ctx);
            return;
        }
        let target_deadline = self.clock_ms.saturating_add(remaining_ms);
        if let Some((token, existing_deadline)) = self.slow_drag_dwell_timer {
            if existing_deadline.abs_diff(target_deadline) <= 16 {
                return;
            }
            ctx.cancel_timer(token);
            self.slow_drag_dwell_timer = None;
        }
        let delay = Duration::from_millis(remaining_ms);
        let dt_secs = (remaining_ms as f32) / 1000.0;
        let token = ctx.set_timeout(delay, move |_| AppEvent::Tick { dt: dt_secs });
        self.slow_drag_dwell_timer = Some((token, target_deadline));
    }

    fn cancel_slow_drag_dwell_wake(&mut self, ctx: &mut AppContext) {
        if let Some((token, _)) = self.slow_drag_dwell_timer.take() {
            ctx.cancel_timer(token);
        }
    }

    fn close_color_group_for_editor<D: WorkspaceDelegate>(
        &mut self,
        group_id: WorkspaceNodeId,
        color_group_id: ColorGroupId,
        delegate: &mut D,
        outcome: &mut WorkspaceShellEventOutcome,
    ) {
        let will_replace = self
            .workspace
            .policy()
            .last_tab_policy(self.workspace.is_main_window())
            == LastTabPolicy::ReplaceWithDefault;
        let mut precreated_default = if will_replace {
            delegate.create_default_content()
        } else {
            None
        };
        let mut fallback_seed = self.fallback_content_seed;
        let close_result = {
            let mut hook = DelegateCloseHook::new(delegate);
            self.workspace
                .close_color_group(group_id, color_group_id, &mut hook, || {
                    if let Some(cid) = precreated_default.take() {
                        cid
                    } else {
                        fallback_seed = fallback_seed.saturating_add(1);
                        ContentId::new(fallback_seed)
                    }
                })
        };
        self.fallback_content_seed = fallback_seed;
        if let Ok(close_outcomes) = close_result {
            for close_outcome in close_outcomes {
                match close_outcome {
                    CloseTabOutcome::Closed { events, .. }
                    | CloseTabOutcome::ReplacedWithDefault { events, .. } => {
                        self.record_closed_events_to_history(&events, delegate);
                        for ev in &events {
                            delegate.on_lifecycle_event(ev);
                        }
                    }
                    CloseTabOutcome::CloseWindowRequested { events, .. } => {
                        self.record_closed_events_to_history(&events, delegate);
                        for ev in &events {
                            delegate.on_lifecycle_event(ev);
                        }
                        outcome.close_window_requested = true;
                    }
                    CloseTabOutcome::Cancelled { .. }
                    | CloseTabOutcome::PreventedLastTab { .. } => {}
                }
            }
        }
    }

    fn enqueue_move_color_group_to_new_window(
        &mut self,
        group_id: WorkspaceNodeId,
        color_group_id: ColorGroupId,
    ) {
        if let Some(group) = self.workspace.root().find_group(group_id) {
            let group_slot_ids = group.color_group_slot_ids(color_group_id);
            let Some(&first_slot_id) = group_slot_ids.first() else {
                return;
            };
            let mut content_ids = Vec::new();
            for &slot_id in &group_slot_ids {
                if let Some(ids) = self.workspace.collect_slot_content_ids(slot_id) {
                    content_ids.extend(ids);
                }
            }
            self.pending_new_window_menu_requests
                .push(NewWindowMenuRequest {
                    source_window: self.workspace.window_id(),
                    source_group: group_id,
                    slot_id: first_slot_id,
                    content_ids,
                    color_group_id: Some(color_group_id),
                    group_slot_ids,
                });
        }
    }

    fn resolve_add_button_node(&self, node: u64) -> Option<WorkspaceNodeId> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if workspace_tab_add_node(group_key) == node {
                return Some(group_id);
            }
        }
        None
    }

    fn resolve_add_dropdown_button_node(&self, node: u64) -> Option<WorkspaceNodeId> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if workspace_tab_add_dropdown_node(group_key) == node {
                return Some(group_id);
            }
        }
        None
    }

    fn is_tab_strip_action_node(&self, node: u64) -> bool {
        self.resolve_add_button_node(node).is_some()
            || self.resolve_add_dropdown_button_node(node).is_some()
            || self.resolve_overflow_button_node(node).is_some()
    }

    fn is_tab_strip_pointer_node(&self, node: u64) -> bool {
        self.is_tab_strip_action_node(node)
            || self.resolve_tab_card_node(node).is_some()
            || self.resolve_close_node(node).is_some()
    }

    fn record_add_anchors(
        &mut self,
        group_id: WorkspaceNodeId,
        add_rect: Option<Rect>,
        dropdown_rect: Option<Rect>,
        placement: Placement,
    ) {
        if let Some(rect) = add_rect {
            self.add_button_anchors.insert(group_id, (rect, placement));
        }
        if let Some(rect) = dropdown_rect {
            self.add_dropdown_anchors
                .insert(group_id, (rect, placement));
        }
    }

    fn default_add_menu_placement(&self) -> Placement {
        if self.workspace.policy().vertical_tabs
            && !self.workspace.policy().vertical_strip_pinned
            && !self.vertical_hover_state.flyout_open
        {
            Placement::RightStart
        } else {
            Placement::BottomStart
        }
    }

    fn resolve_add_button_anchor(&self, group_id: WorkspaceNodeId) -> (Rect, Placement) {
        if let Some(entry) = self.add_button_anchors.get(&group_id).copied() {
            return entry;
        }
        let pos = self.last_pointer_pos.unwrap_or(Vec2::new(64.0, 44.0));
        let fallback_rect = Rect::new(pos.x, pos.y, 0.0, 0.0);
        (fallback_rect, self.default_add_menu_placement())
    }

    fn resolve_add_dropdown_anchor(&self, group_id: WorkspaceNodeId) -> (Rect, Placement) {
        if let Some(entry) = self.add_dropdown_anchors.get(&group_id).copied() {
            return entry;
        }
        let pos = self.last_pointer_pos.unwrap_or(Vec2::new(64.0, 44.0));
        let fallback_rect = Rect::new(pos.x, pos.y, 0.0, 0.0);
        (fallback_rect, self.default_add_menu_placement())
    }

    fn resolve_overflow_item_node(&self, node: u64) -> Option<(WorkspaceNodeId, SlotId)> {
        for group_id in self.workspace.root().collect_group_ids() {
            let group_key = self.group_node_key(group_id);
            if let Some(group) = self.workspace.root().find_group(group_id) {
                for slot in &group.slots {
                    if workspace_overflow_item_node(group_key, slot.id.raw()) == node {
                        return Some((group_id, slot.id));
                    }
                }
            }
        }
        None
    }

    fn find_strip_containing(&self, pos: Vec2) -> Option<(WorkspaceNodeId, Rect)> {
        self.strip_rects
            .iter()
            .find(|(_, rect)| rect.contains_point(pos))
            .map(|(gid, rect)| (*gid, *rect))
    }

    fn scroll_tab_into_view(&mut self, group_id: WorkspaceNodeId, slot_id: SlotId) {
        self.last_active_slots.remove(&group_id);
        let Some(group) = self.workspace.root().find_group(group_id) else {
            return;
        };
        let Some(index) = group.slot_index(slot_id) else {
            return;
        };
        let Some(rect) = self.strip_rects.get(&group_id).copied() else {
            return;
        };
        let tab_sizing = self.config.tab_sizing.sanitized();
        let tab_w = match tab_sizing.mode {
            TabWidthModePreference::Adaptive => tab_sizing.min_width.max(48.0),
            TabWidthModePreference::Fixed => tab_sizing.clamped_fixed_width().max(48.0),
        };
        let tab_left = index as f32 * tab_w;
        let tab_right = tab_left + tab_w;
        let current = self.tab_scroll_offset(group_id);
        let viewport_w = (rect.width() - 64.0).max(tab_w);
        let next = if tab_left < current {
            tab_left
        } else if tab_right > current + viewport_w {
            (tab_right - viewport_w).max(0.0)
        } else {
            current
        };
        self.tab_scroll_offsets.insert(group_id, next);
    }

    fn sync_workspace_from_live_windows(&mut self, windows: &[LiveWindowEntry]) -> bool {
        let my_id = self.workspace.window_id();
        if let Some(entry) = windows.iter().find(|w| w.window_id == my_id) {
            let changed = self.workspace.root() != entry.workspace.root()
                || self.workspace.focused_group_id() != entry.workspace.focused_group_id()
                || self.workspace.undo_stack().undo_len()
                    != entry.workspace.undo_stack().undo_len();
            self.workspace = entry.workspace.clone();
            return changed;
        }
        false
    }

    fn advance_live_drag_step<D: WorkspaceDelegate>(
        &mut self,
        cursor: Point2D,
        delegate: &mut D,
    ) -> bool {
        if let Some(anchor) = self.live_drag_nest_anchor {
            let dx = cursor.x as f32 - anchor.x;
            let dy = cursor.y as f32 - anchor.y;
            if (dx * dx + dy * dy).sqrt() > 72.0 {
                self.live_drag_nest_level_step = 0;
                self.live_drag_nest_anchor = None;
            }
        }
        let my_window_id = self.workspace.window_id();
        let (step, synced_window, local_preview) = {
            let mut coord = self
                .drag_coordinator
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let step = coord.update_live_tab_drag_at(cursor, self.current_modifiers, self.clock_ms);
            let synced_window = coord
                .live_tab_drag_session()
                .and_then(|s| s.window(my_window_id))
                .cloned();
            let local_preview = if step
                .as_ref()
                .is_some_and(LiveTabDragStep::should_dim_dragged_window)
            {
                coord.live_dock_indicator().and_then(|ind| {
                    if ind.target_window_id != my_window_id {
                        return None;
                    }
                    let origin = synced_window
                        .as_ref()
                        .map_or((0.0, 0.0), |w| (w.bounds.x, w.bounds.y));
                    Some(WorkspaceDockingPreviewSpec {
                        rect: Rect::new(
                            (ind.indicator_rect.x - origin.0) as f32,
                            (ind.indicator_rect.y - origin.1) as f32,
                            ind.indicator_rect.width as f32,
                            ind.indicator_rect.height as f32,
                        ),
                        is_nest: ind.is_nest,
                    })
                })
            } else {
                None
            };
            (step, synced_window, local_preview)
        };
        self.set_docking_preview_target(local_preview);
        let mut changed = false;
        if let Some(entry) = synced_window {
            changed = self.sync_workspace_from_live_windows(&[entry]);
        }
        if let Some(st) = step {
            for ev in &st.lifecycle_events {
                delegate.on_lifecycle_event(ev);
            }
            if !matches!(st.action, LiveTabDragAction::None) {
                changed = true;
            }
            self.last_live_drag_step = Some(st);
        }
        changed
    }

    fn advance_shell_tab_drag<D: WorkspaceDelegate>(
        &mut self,
        pos: Vec2,
        _dt_secs: f32,
        delegate: &mut D,
    ) -> bool {
        let Some(mut session) = self.tab_drag else {
            return false;
        };
        session.current_pos = pos;
        let dx = pos.x - session.press_pos.x;
        let dy = pos.y - session.press_pos.y;
        let just_started =
            !session.dragging && (dx * dx + dy * dy).sqrt() >= self.config.tab_drag_threshold_dp;
        if just_started {
            session.dragging = true;
            self.chrome_collapse.force_expand();
        }
        self.tab_drag = Some(session);

        if just_started {
            let bounds = LayoutRect::new(
                0.0,
                0.0,
                f64::from(self.last_viewport.width().max(640.0)),
                f64::from(self.last_viewport.height().max(480.0)),
            );
            let entry = self.live_window_entry(bounds);
            let slot_pinned_start = self
                .workspace
                .root()
                .find_group(session.group_id)
                .and_then(|g| g.find_slot(session.slot_id))
                .is_some_and(|slot| slot.pinned);
            let all_singletons = self
                .workspace
                .root()
                .find_group(session.group_id)
                .and_then(|g| g.find_slot(session.slot_id))
                .is_some_and(|slot| {
                    slot.is_all_singletons(|cid| {
                        delegate.is_singleton(cid) || !delegate.can_clone(cid)
                    })
                });
            let source_contents = self
                .workspace
                .root()
                .find_group(session.group_id)
                .and_then(|g| g.find_slot(session.slot_id))
                .map(|slot| slot.leaf_content_ids())
                .unwrap_or_default();
            self.live_drag_slot_pinned = slot_pinned_start;
            self.live_drag_slot_singleton = all_singletons;
            self.live_drag_source_contents = source_contents;
            self.live_drag_nest_level_step = 0;
            self.live_drag_nest_anchor = None;
            let press_cursor = Point2D::new(
                f64::from(session.press_pos.x),
                f64::from(session.press_pos.y),
            );
            let current_cursor = Point2D::new(f64::from(pos.x), f64::from(pos.y));
            if self.drag_bridge_mode == WorkspaceShellDragBridgeMode::MultiWindowHostBridge {
                self.pending_drag_commands
                    .push(WorkspaceShellDragCommand::Begin {
                        source_window: self.workspace.window_id(),
                        source_group: session.group_id,
                        slot_id: session.slot_id,
                        color_group_id: session.color_group_id,
                        is_singleton: all_singletons,
                        press_cursor_local: press_cursor,
                        current_cursor_local: current_cursor,
                        modifiers: self.current_modifiers,
                        now_ms: self.clock_ms,
                        scale_factor: self.window_scale_factor,
                    });
                let _ = self.sync_slow_drag_group_preview();
                return true;
            }

            let next_window_id = self.workspace.window_id().raw().saturating_add(1);
            let drag_policy = self.workspace.policy().drag.clone();
            let scale_factor = self.window_scale_factor;

            {
                let mut coord = self
                    .drag_coordinator
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some(cg_id) = session.color_group_id {
                    let _ = coord.begin_live_color_group_drag(
                        vec![entry],
                        self.workspace.window_id(),
                        cg_id,
                        press_cursor,
                        next_window_id,
                        drag_policy,
                        self.clock_ms,
                        scale_factor,
                    );
                } else {
                    let params = LiveTabDragStartParams {
                        source_window: self.workspace.window_id(),
                        slot_id: session.slot_id,
                        press_cursor,
                        duplicate_requested: self.current_modifiers.ctrl,
                        is_singleton: all_singletons,
                        next_window_id,
                    };
                    let _ = coord.begin_live_tab_drag(
                        vec![entry],
                        params,
                        drag_policy,
                        self.clock_ms,
                        scale_factor,
                    );
                }
            }

            let _ = self.advance_live_drag_step(current_cursor, delegate);
            let _ = self.sync_slow_drag_group_preview();
            return true;
        }

        if session.dragging {
            let cursor = Point2D::new(f64::from(pos.x), f64::from(pos.y));
            if self.drag_bridge_mode == WorkspaceShellDragBridgeMode::MultiWindowHostBridge {
                self.pending_drag_commands
                    .push(WorkspaceShellDragCommand::Update {
                        source_window: self.workspace.window_id(),
                        cursor_local: cursor,
                        modifiers: self.current_modifiers,
                        now_ms: self.clock_ms,
                        scale_factor: self.window_scale_factor,
                    });
                let _ = self.sync_slow_drag_group_preview();
                return true;
            }
            let _ = self.advance_live_drag_step(cursor, delegate);
            let _ = self.sync_slow_drag_group_preview();
            return true;
        }

        false
    }

    fn commit_shell_tab_drag<D: WorkspaceDelegate>(&mut self, delegate: &mut D) -> bool {
        let Some(session) = self.tab_drag.take() else {
            return false;
        };
        self.slow_drag_dwell_timer = None;
        self.group_merge_preview = None;
        self.set_docking_preview_target_with_policy(None, MotionPolicy::disabled());
        self.dock_forbid_cursor_active = false;
        let was_pinned = self.live_drag_slot_pinned;
        let was_singleton = self.live_drag_slot_singleton;
        let source_contents = core::mem::take(&mut self.live_drag_source_contents);
        self.live_drag_nest_level_step = 0;
        self.live_drag_nest_anchor = None;
        self.live_drag_slot_pinned = false;
        self.live_drag_slot_singleton = false;
        self.live_drag_source_contents.clear();

        if !session.dragging {
            if session.color_group_id.is_none() {
                let _ = self
                    .workspace
                    .activate_tab(session.group_id, session.slot_id);
            }
            return true;
        }

        if self.drag_bridge_mode == WorkspaceShellDragBridgeMode::MultiWindowHostBridge {
            self.pending_drag_commands
                .push(WorkspaceShellDragCommand::Commit {
                    source_window: self.workspace.window_id(),
                });
            return true;
        }

        let (step, final_windows, created_color_group_id) = {
            let mut coord = self
                .drag_coordinator
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let step = coord.commit_live_tab_drag();
            let final_windows = coord.last_live_windows().map(<[LiveWindowEntry]>::to_vec);
            let created_cg_id = coord.last_created_color_group_id();
            (step, final_windows, created_cg_id)
        };
        if let Some(windows) = final_windows {
            let self_wid = self.workspace.window_id();
            for win in &windows {
                if win.window_id != self_wid {
                    self.detached_live_windows.push(win.clone());
                }
            }
            let _ = self.sync_workspace_from_live_windows(&windows);
        }
        let mut emitted_unpinned = false;
        if let Some(st) = &step {
            for ev in &st.lifecycle_events {
                if ev.is_unpinned_by_drag() {
                    emitted_unpinned = true;
                }
                delegate.on_lifecycle_event(ev);
            }
        }
        if was_pinned
            && !emitted_unpinned
            && let Some(dest_gid) = self.workspace.root().find_slot_group(session.slot_id)
            && self
                .workspace
                .root()
                .find_group(dest_gid)
                .and_then(|g| g.find_slot(session.slot_id))
                .is_some_and(|slot| !slot.pinned)
        {
            let ev = WorkspaceLifecycleEvent::UnpinnedByDrag {
                slot_id: session.slot_id,
                content_ids: source_contents.clone(),
                window_id: self.workspace.window_id(),
                group_id: dest_gid,
            };
            delegate.on_lifecycle_event(&ev);
        }
        if self.current_modifiers.ctrl && !was_singleton && !source_contents.is_empty() {
            for orig_cid in &source_contents {
                let _ = delegate.clone_content(*orig_cid);
            }
        }
        self.last_live_drag_step = step;

        if let Some(new_cg_id) = created_color_group_id {
            let target_group_id = self
                .workspace
                .root()
                .find_slot_group(session.slot_id)
                .unwrap_or(session.group_id);
            let _ =
                self.open_color_group_editor_for(target_group_id, new_cg_id, session.current_pos);
        }
        true
    }

    fn cancel_shell_drag(&mut self, reason: DragCancelReason) {
        let had_tab_drag = self.tab_drag.take().is_some_and(|s| s.dragging);
        if had_tab_drag
            && self.drag_bridge_mode == WorkspaceShellDragBridgeMode::MultiWindowHostBridge
        {
            self.pending_drag_commands
                .push(WorkspaceShellDragCommand::Cancel {
                    source_window: self.workspace.window_id(),
                    reason,
                });
        }
        self.slow_drag_dwell_timer = None;
        self.group_merge_preview = None;
        self.set_docking_preview_target_with_policy(None, MotionPolicy::disabled());
        self.dock_forbid_cursor_active = false;
        self.live_drag_nest_level_step = 0;
        self.live_drag_nest_anchor = None;
        self.live_drag_slot_pinned = false;
        self.live_drag_slot_singleton = false;
        if let Some((_, start_w)) = self.vertical_resize_drag.take() {
            self.workspace.set_vertical_strip_width_dp(start_w);
        }
        if let Some(gutter) = self.multi_split_gutter_drag.take() {
            if let Some(split) = self.workspace.root().find_split(gutter.split_id) {
                if gutter.divider_index + 1 < split.weights.len()
                    && gutter.divider_index < gutter.baseline_weights.len()
                {
                    let delta = gutter.baseline_weights[gutter.divider_index]
                        - split.weights[gutter.divider_index];
                    if delta.abs() > 1e-6 {
                        let _ = self.workspace.commit_split_weights(
                            gutter.split_id,
                            gutter.divider_index,
                            delta,
                        );
                    }
                }
            }
        }
        let (rollback_step, rollback_windows) = {
            if let Ok(mut coord) = self.drag_coordinator.lock() {
                if coord.active_drag_kind().is_active() {
                    let _ = coord.cancel_active_drag(reason);
                    (
                        coord.take_last_live_rollback(),
                        coord.last_live_windows().map(<[LiveWindowEntry]>::to_vec),
                    )
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            }
        };
        if let Some(windows) = rollback_windows {
            let _ = self.sync_workspace_from_live_windows(&windows);
        }
        if rollback_step.is_some() {
            self.last_live_drag_step = rollback_step;
        }
    }

    fn equalize_multi_split_pair(
        &mut self,
        split_id: WorkspaceNodeId,
        divider_index: usize,
    ) -> bool {
        let Some(split) = self.workspace.root().find_split(split_id) else {
            return false;
        };
        let (Some(&w_a), Some(&w_b)) = (
            split.weights.get(divider_index),
            split.weights.get(divider_index + 1),
        ) else {
            return false;
        };
        let target_a = (w_a + w_b) * 0.5;
        let delta = target_a - w_a;
        if delta.abs() <= 1e-6 {
            return false;
        }
        self.workspace
            .commit_split_weights(split_id, divider_index, delta)
            .is_ok()
    }

    fn handle_multi_split_gutter_move(&mut self, pos: Vec2) -> bool {
        let Some(drag) = self.multi_split_gutter_drag.as_mut() else {
            return false;
        };
        let axis_pos = if drag.horizontal { pos.x } else { pos.y };
        let delta_px = axis_pos - drag.start_axis_pos;
        let split_id = drag.split_id;
        let divider_index = drag.divider_index;
        let usable_extent = drag.usable_extent.max(1.0);
        let (Some(&base_a), Some(&base_b)) = (
            drag.baseline_weights.get(divider_index),
            drag.baseline_weights.get(divider_index + 1),
        ) else {
            return true;
        };
        let pair_sum = base_a + base_b;
        let equal_weight = pair_sum * 0.5;
        let raw_weight = (base_a + f64::from(delta_px / usable_extent)).clamp(0.0, pair_sum);
        let dist_px = ((raw_weight - equal_weight).abs() as f32) * usable_extent;
        let snap_threshold_px = SPLIT_HANDLE * 2.0;
        let (target_weight, snapped) =
            if dist_px <= snap_threshold_px && (delta_px.abs() >= 0.5 || drag.snapped) {
                (equal_weight, true)
            } else {
                (raw_weight, false)
            };
        drag.snapped = snapped;

        let current_weight = self
            .workspace
            .root()
            .find_split(split_id)
            .and_then(|s| s.weights.get(divider_index).copied())
            .unwrap_or(base_a);
        let delta_weight = target_weight - current_weight;
        if delta_weight.abs() > 1e-6
            && self
                .workspace
                .commit_split_weights(split_id, divider_index, delta_weight)
                .is_ok()
        {
            if let Some(split) = self.workspace.root().find_split(split_id) {
                if let Ok(mut coord) = self.drag_coordinator.lock() {
                    coord.update_split_resize(split.weights.clone());
                }
            }
        }
        true
    }

    fn finish_multi_split_gutter_drag(&mut self) -> bool {
        if self.multi_split_gutter_drag.take().is_some() {
            if let Ok(mut coord) = self.drag_coordinator.lock() {
                let _ = coord.commit_split_resize();
            }
            true
        } else {
            false
        }
    }

    fn update_vertical_resize_drag(&mut self, pointer_x: f32) -> bool {
        let Some((start_x, start_w)) = self.vertical_resize_drag else {
            return false;
        };
        let delta_x = pointer_x - start_x;
        self.workspace
            .set_vertical_strip_width_dp(start_w + delta_x);
        let next_w = self.workspace.policy().clamped_vertical_strip_width_dp();
        if let Ok(mut coord) = self.drag_coordinator.lock() {
            coord.update_split_resize(vec![f64::from(next_w)]);
        }
        true
    }

    fn finish_vertical_resize_drag(&mut self) -> bool {
        if self.vertical_resize_drag.take().is_some() {
            if let Ok(mut coord) = self.drag_coordinator.lock() {
                let _ = coord.commit_split_resize();
            }
            true
        } else {
            false
        }
    }

    fn nudge_vertical_strip_width(&mut self, delta_dp: f32) {
        let current = self.workspace.policy().clamped_vertical_strip_width_dp();
        self.workspace
            .set_vertical_strip_width_dp(current + delta_dp);
    }

    fn resolve_multi_split_gutter_node(&self, node: u64) -> Option<(WorkspaceNodeId, usize)> {
        for &split_id in self.multi_split_bounds.keys() {
            if let Some(split) = self.workspace.root().find_split(split_id) {
                for idx in 0..split.children.len().saturating_sub(1) {
                    if self.multi_split_gutter_node_key(split_id, idx) == node {
                        return Some((split_id, idx));
                    }
                }
            }
        }
        None
    }

    fn record_closed_events_to_history<D: WorkspaceDelegate>(
        &mut self,
        events: &[WorkspaceLifecycleEvent],
        delegate: &D,
    ) {
        let window_id = self.workspace.window_id();
        let now_ms = self.clock_ms;
        for ev in events {
            if let WorkspaceLifecycleEvent::Closed {
                from_group,
                tab_index,
                closed_slot: Some(slot),
                ..
            } = ev
            {
                let anchor = RestoreAnchor {
                    window_id,
                    group_id: *from_group,
                    tab_index: *tab_index,
                };
                let mut policy = ClosedTabCapturePolicy::normal();
                if let TabSlotKind::Page(cid) = slot.kind {
                    if let Some(snap) = delegate.snapshot_state(cid) {
                        policy = snap.capture_policy;
                    }
                }
                let _ = self
                    .closed_history
                    .push_closed_slot(slot, anchor, policy, now_ms, |cid| {
                        let meta = delegate.tab_meta(cid);
                        let snap = delegate.snapshot_state(cid).unwrap_or_default();
                        ClosedTabPayload {
                            content_id: cid,
                            title: meta.title,
                            icon_key: snap.icon_key,
                            pinned: slot.pinned,
                            opaque_state: snap.opaque_state,
                            persistable: snap.capture_policy.persistable,
                        }
                    });
            }
        }
    }

    fn open_context_menu_for_node<D: WorkspaceDelegate>(
        &mut self,
        hit_node: u64,
        pos: Vec2,
        delegate: &D,
    ) -> bool {
        let target = if let Some((group_id, slot_id)) = self.resolve_tab_card_node(hit_node) {
            ShellContextMenuTarget::Tab { group_id, slot_id }
        } else if let Some((group_id, cg_id)) = self.resolve_color_group_header_node(hit_node) {
            ShellContextMenuTarget::ColorGroupHeader {
                group_id,
                color_group_id: cg_id,
            }
        } else if let Some(group_id) = self.resolve_tab_strip_node(hit_node) {
            ShellContextMenuTarget::TabStrip { group_id }
        } else {
            return false;
        };

        let (can_clone, closable, tab_menu_ctx, host_actions) = match target {
            ShellContextMenuTarget::Tab { group_id, slot_id } => {
                let Some(menu_ctx) = build_tab_menu_context(&self.workspace, group_id, slot_id)
                else {
                    return false;
                };
                let can_clone = menu_ctx
                    .content_id
                    .is_some_and(|cid| delegate.can_clone(cid));
                let closable = menu_ctx
                    .content_id
                    .is_none_or(|cid| delegate.tab_meta(cid).closable);
                let host_actions = delegate.tab_context_menu_items(&menu_ctx);
                (can_clone, closable, Some(menu_ctx), host_actions)
            }
            ShellContextMenuTarget::ColorGroupHeader { .. }
            | ShellContextMenuTarget::TabStrip { .. }
            | ShellContextMenuTarget::TabAdd { .. }
            | ShellContextMenuTarget::TabAddDropdown { .. } => (false, true, None, Vec::new()),
        };

        let menu_ctx = ShellMenuContext {
            workspace: &self.workspace,
            target,
            has_closed_history: !self.closed_history.is_empty(),
            is_vertical_tabs: self.is_vertical_tabs(),
            can_clone,
            closable,
            host_actions: &host_actions,
        };
        let items = compose_shell_context_menu(&menu_ctx);
        if self
            .context_menu
            .open(pos, hit_node, target, tab_menu_ctx, items)
            .is_none()
        {
            return false;
        }
        self.overflow_menu_group = None;
        self.color_group_editor = None;
        true
    }

    fn execute_context_action<D: WorkspaceDelegate>(
        &mut self,
        action: ShellContextAction,
        delegate: &mut D,
        outcome: &mut WorkspaceShellEventOutcome,
    ) {
        match action {
            ShellContextAction::NewTabInGroup {
                group_id,
                after_slot_id,
            } => {
                if let Some(new_cid) = delegate.create_default_content() {
                    let target_info = self.workspace.root().find_group(group_id).and_then(|g| {
                        g.slot_index(after_slot_id).map(|idx| {
                            (
                                idx,
                                g.slots[idx].pinned,
                                g.slots[idx].color_group_id,
                                g.pinned_count(),
                            )
                        })
                    });
                    if let Ok(new_slot_id) = self.workspace.add_tab(group_id, new_cid, false) {
                        if let Some((after_idx, was_pinned, cg_id, pinned_cnt)) = target_info {
                            if let Some(cg) = cg_id {
                                let _ = self.workspace.add_slot_to_color_group(
                                    group_id,
                                    new_slot_id,
                                    cg,
                                );
                            }
                            let insert_idx = if was_pinned {
                                pinned_cnt
                            } else {
                                after_idx + 1
                            };
                            let _ = self
                                .workspace
                                .reorder_tab(group_id, new_slot_id, insert_idx);
                        }
                    }
                }
            }
            ShellContextAction::AddToExistingColorGroup {
                group_id,
                slot_id,
                color_group_id,
            } => {
                let _ = self
                    .workspace
                    .add_slot_to_color_group(group_id, slot_id, color_group_id);
            }
            ShellContextAction::AddToNewColorGroup { group_id, slot_id } => {
                let (next_idx, title) = self.workspace.root().find_group(group_id).map_or(
                    (0, "Group 1".to_owned()),
                    |g| {
                        let count = g.color_groups.len();
                        (count, format!("Group {}", count + 1))
                    },
                );
                let presets = TabGroupColor::presets();
                let color = presets[next_idx % presets.len()];
                if let Ok(new_cg_id) =
                    self.workspace
                        .create_color_group(group_id, &[slot_id], title, color)
                {
                    let anchor_pos = self.last_pointer_pos.unwrap_or(Vec2::new(64.0, 44.0));
                    let _ = self.open_color_group_editor_for(group_id, new_cg_id, anchor_pos);
                }
            }
            ShellContextAction::RemoveFromColorGroup { group_id, slot_id } => {
                let _ = self
                    .workspace
                    .remove_slot_from_color_group(group_id, slot_id);
            }
            ShellContextAction::DuplicateTab { group_id, slot_id } => {
                let mut provider = DelegateCloneProvider::new(delegate, self.fallback_content_seed);
                if let Ok((_, events)) =
                    self.workspace
                        .clone_tab(group_id, slot_id, None, &mut provider)
                {
                    for ev in &events {
                        delegate.on_lifecycle_event(ev);
                    }
                }
            }
            ShellContextAction::MoveTabToNewWindow { group_id, slot_id } => {
                let content_ids = self
                    .workspace
                    .collect_slot_content_ids(slot_id)
                    .unwrap_or_default();
                self.pending_new_window_menu_requests
                    .push(NewWindowMenuRequest {
                        source_window: self.workspace.window_id(),
                        source_group: group_id,
                        slot_id,
                        content_ids,
                        color_group_id: None,
                        group_slot_ids: Vec::new(),
                    });
            }
            ShellContextAction::MoveTabToGroup {
                slot_id,
                target_group_id,
            } => {
                if let Ok(events) =
                    self.workspace
                        .dock_tab_within_window(slot_id, target_group_id, None)
                {
                    for ev in &events {
                        delegate.on_lifecycle_event(ev);
                    }
                }
            }
            ShellContextAction::TogglePinTab { group_id, slot_id } => {
                let currently_pinned = self
                    .workspace
                    .root()
                    .find_group(group_id)
                    .and_then(|g| g.find_slot(slot_id))
                    .is_some_and(|s| s.pinned);
                let _ = self
                    .workspace
                    .set_tab_pinned(group_id, slot_id, !currently_pinned);
            }
            ShellContextAction::SplitTabRight { slot_id, group_id } => {
                if let Ok((_, events)) =
                    self.workspace
                        .dock_tab_as_split(slot_id, group_id, SplitDirection::Right)
                {
                    for ev in &events {
                        delegate.on_lifecycle_event(ev);
                    }
                }
            }
            ShellContextAction::SplitTabDown { slot_id, group_id } => {
                if let Ok((_, events)) =
                    self.workspace
                        .dock_tab_as_split(slot_id, group_id, SplitDirection::Down)
                {
                    for ev in &events {
                        delegate.on_lifecycle_event(ev);
                    }
                }
            }
            ShellContextAction::MoveToNestedWorkbench { group_id, slot_id } => {
                let custom_title = self
                    .workspace
                    .root()
                    .find_group(group_id)
                    .and_then(|g| g.find_slot(slot_id))
                    .and_then(|s| match &s.kind {
                        TabSlotKind::Page(cid) => Some(delegate.tab_meta(*cid).title),
                        TabSlotKind::Nested(_) => s.custom_title.clone(),
                    });
                let _ =
                    self.workspace
                        .move_tab_to_nested_workbench(group_id, slot_id, custom_title);
            }
            ShellContextAction::CloseTab { group_id, slot_id } => {
                self.close_tab_internal(group_id, slot_id, delegate, outcome);
            }
            ShellContextAction::CloseOtherTabs {
                group_id,
                anchor_slot_id,
            } => {
                let events = {
                    let mut hook = DelegateCloseHook::new(delegate);
                    self.workspace.batch_close_tabs(
                        group_id,
                        anchor_slot_id,
                        BatchCloseScope::Others,
                        &mut hook,
                    )
                };
                if let Ok(events) = events {
                    self.record_closed_events_to_history(&events, delegate);
                    for ev in &events {
                        delegate.on_lifecycle_event(ev);
                    }
                }
            }
            ShellContextAction::CloseTabsToRight {
                group_id,
                anchor_slot_id,
            } => {
                let events = {
                    let mut hook = DelegateCloseHook::new(delegate);
                    self.workspace.batch_close_tabs(
                        group_id,
                        anchor_slot_id,
                        BatchCloseScope::ToRight,
                        &mut hook,
                    )
                };
                if let Ok(events) = events {
                    self.record_closed_events_to_history(&events, delegate);
                    for ev in &events {
                        delegate.on_lifecycle_event(ev);
                    }
                }
            }
            ShellContextAction::NewTabAtGroupEnd { group_id } => {
                if let Some(new_cid) = delegate.create_default_content() {
                    let _ = self.workspace.add_tab(group_id, new_cid, false);
                }
            }
            ShellContextAction::ReopenClosedTab => {
                let _ = self.reopen_last_closed(delegate);
            }
            ShellContextAction::ToggleVerticalTabs => {
                self.toggle_vertical_tabs();
            }
            ShellContextAction::ToggleVerticalStripPinned => {
                self.toggle_vertical_strip_pinned();
            }
            ShellContextAction::HostExtension { action_id, ctx } => {
                delegate.on_context_menu_action(&action_id, &ctx);
            }
            ShellContextAction::AddTabMenuAction { action_id, ctx } => {
                delegate.on_add_tab_menu_action(&action_id, &ctx);
            }
            ShellContextAction::AddDropdownAction { action_id, ctx } => {
                delegate.on_add_dropdown_action(&action_id, &ctx);
            }
            ShellContextAction::OpenColorGroupEditor {
                group_id,
                color_group_id,
                anchor_pos,
                ..
            } => {
                let _ = self.open_color_group_editor_for(group_id, color_group_id, anchor_pos);
            }
            ShellContextAction::NewTabInColorGroup {
                group_id,
                color_group_id,
            } => {
                if let Some(new_cid) = delegate.create_default_content() {
                    if let Ok(new_slot_id) = self.workspace.add_tab(group_id, new_cid, false) {
                        let _ = self.workspace.add_slot_to_color_group(
                            group_id,
                            new_slot_id,
                            color_group_id,
                        );
                    }
                }
            }
            ShellContextAction::ToggleColorGroupCollapsed {
                group_id,
                color_group_id,
            } => {
                let _ = self
                    .workspace
                    .toggle_color_group_collapsed(group_id, color_group_id);
            }
            ShellContextAction::UngroupColorGroup {
                group_id,
                color_group_id,
            } => {
                let _ = self.workspace.ungroup_color_group(group_id, color_group_id);
            }
            ShellContextAction::MoveColorGroupToNewWindow {
                group_id,
                color_group_id,
            } => {
                self.enqueue_move_color_group_to_new_window(group_id, color_group_id);
            }
            ShellContextAction::CloseAllTabsInColorGroup {
                group_id,
                color_group_id,
            } => {
                let will_replace = self
                    .workspace
                    .policy()
                    .last_tab_policy(self.workspace.is_main_window())
                    == LastTabPolicy::ReplaceWithDefault;
                let mut precreated_default = if will_replace {
                    delegate.create_default_content()
                } else {
                    None
                };
                let mut fallback_seed = self.fallback_content_seed;
                let close_result = {
                    let mut hook = DelegateCloseHook::new(delegate);
                    self.workspace
                        .close_color_group(group_id, color_group_id, &mut hook, || {
                            if let Some(cid) = precreated_default.take() {
                                cid
                            } else {
                                fallback_seed = fallback_seed.saturating_add(1);
                                ContentId::new(fallback_seed)
                            }
                        })
                };
                self.fallback_content_seed = fallback_seed;
                if let Ok(close_outcomes) = close_result {
                    for close_outcome in close_outcomes {
                        match close_outcome {
                            CloseTabOutcome::Closed { events, .. }
                            | CloseTabOutcome::ReplacedWithDefault { events, .. } => {
                                self.record_closed_events_to_history(&events, delegate);
                                for ev in &events {
                                    delegate.on_lifecycle_event(ev);
                                }
                            }
                            CloseTabOutcome::CloseWindowRequested { events, .. } => {
                                self.record_closed_events_to_history(&events, delegate);
                                for ev in &events {
                                    delegate.on_lifecycle_event(ev);
                                }
                                outcome.close_window_requested = true;
                            }
                            CloseTabOutcome::Cancelled { .. }
                            | CloseTabOutcome::PreventedLastTab { .. } => {}
                        }
                    }
                }
            }
        }
    }

    fn build_open_tab_flyout_entries<D: WorkspaceDelegate>(
        &self,
        delegate: &D,
    ) -> Vec<OpenTabFlyoutEntry> {
        let mut entries = Vec::new();
        for gid in self.workspace.root().collect_group_ids() {
            let Some(group) = self.workspace.root().find_group(gid) else {
                continue;
            };
            let visual_items = self.build_tab_items(group, delegate);
            for (slot, visual) in group.slots.iter().zip(visual_items) {
                let cid = match slot.kind {
                    TabSlotKind::Page(cid) => cid.raw(),
                    TabSlotKind::Nested { .. } => slot.id.raw(),
                };
                entries.push(OpenTabFlyoutEntry {
                    group_id: gid.raw(),
                    slot_id: slot.id.raw(),
                    content_id: cid,
                    title: visual.title,
                    active: visual.active,
                    pinned: visual.pinned,
                    color_group: visual.color_group,
                });
            }
        }
        entries
    }

    fn build_tab_flyout_rows<D: WorkspaceDelegate>(&self, delegate: &D) -> Vec<TabFlyoutRow> {
        let open_tabs = self.build_open_tab_flyout_entries(delegate);
        let recently_closed = collect_recently_closed_entries(&self.closed_history, 16);
        self.tab_actions_flyout.resolve_rows(
            &open_tabs,
            &recently_closed,
            &self.external_space_tabs,
        )
    }

    fn activate_tab_flyout_row<D: WorkspaceDelegate>(
        &mut self,
        row: &TabFlyoutRow,
        delegate: &mut D,
        outcome: &mut WorkspaceShellEventOutcome,
    ) -> bool {
        match &row.kind {
            TabFlyoutRowKind::SectionHeader { .. } => false,
            TabFlyoutRowKind::OpenTab(entry) => {
                let gid = WorkspaceNodeId::new(entry.group_id);
                let sid = SlotId::new(entry.slot_id);
                let ok = self.workspace.activate_tab(gid, sid).is_ok();
                if ok {
                    self.scroll_tab_into_view(gid, sid);
                }
                self.close_tab_actions_flyout();
                ok
            }
            TabFlyoutRowKind::RecentlyClosed(entry) => {
                let restored = if let Some(batch_idx) = entry.batch_index {
                    if let Some(item) = self
                        .closed_history
                        .take_batch_item(entry.entry_id, batch_idx)
                    {
                        let cid = delegate
                            .restore_from_snapshot(&item.payload)
                            .unwrap_or(item.payload.content_id);
                        let target_gid = self.workspace.focused_group_id();
                        self.workspace
                            .add_tab(target_gid, cid, item.payload.pinned)
                            .is_ok()
                    } else {
                        false
                    }
                } else if let Some(closed_entry) = self.closed_history.take_by_id(entry.entry_id) {
                    self.restore_closed_entry(closed_entry, delegate)
                } else {
                    false
                };
                self.close_tab_actions_flyout();
                restored
            }
            TabFlyoutRowKind::ExternalSpaceTab(entry) => {
                outcome.cross_space_jump = Some(CrossSpaceJumpRequest {
                    space_id: entry.space_id.clone(),
                    space_name: entry.space_name.clone(),
                    tab_id: entry.tab_id.clone(),
                    title: entry.title.clone(),
                });
                self.close_tab_actions_flyout();
                true
            }
        }
    }

    fn close_tab_internal<D: WorkspaceDelegate>(
        &mut self,
        group_id: WorkspaceNodeId,
        slot_id: SlotId,
        delegate: &mut D,
        outcome: &mut WorkspaceShellEventOutcome,
    ) {
        let will_replace = self
            .workspace
            .policy()
            .last_tab_policy(self.workspace.is_main_window())
            == LastTabPolicy::ReplaceWithDefault
            && self.workspace.total_leaf_tab_count() <= 1;
        let mut precreated_default = if will_replace {
            delegate.create_default_content()
        } else {
            None
        };
        let mut fallback_seed = self.fallback_content_seed;
        let close_result = {
            let mut hook = DelegateCloseHook::new(delegate);
            self.workspace.close_tab(group_id, slot_id, &mut hook, || {
                if let Some(cid) = precreated_default.take() {
                    cid
                } else {
                    fallback_seed = fallback_seed.saturating_add(1);
                    ContentId::new(fallback_seed)
                }
            })
        };
        self.fallback_content_seed = fallback_seed;
        if let Ok(close_outcome) = close_result {
            match close_outcome {
                CloseTabOutcome::Closed { events, .. }
                | CloseTabOutcome::ReplacedWithDefault { events, .. } => {
                    self.record_closed_events_to_history(&events, delegate);
                    for ev in &events {
                        delegate.on_lifecycle_event(ev);
                    }
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
                CloseTabOutcome::CloseWindowRequested { events, .. } => {
                    self.record_closed_events_to_history(&events, delegate);
                    for ev in &events {
                        delegate.on_lifecycle_event(ev);
                    }
                    outcome.close_window_requested = true;
                    outcome.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
                CloseTabOutcome::Cancelled { .. } | CloseTabOutcome::PreventedLastTab { .. } => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Modifiers;
    use crate::shell_context_menu::resolve_shell_action;
    use crate::workspace_delegate::{TabContextMenuContext, WorkspaceMenuAction, WorkspaceTabMeta};
    use unbound_input::CommandId;
    use unbound_widgets::{MenuItem, find_menu_item_by_path};
    use unbound_workspace::WorkspacePolicy;

    struct TestDelegate {
        next_cid: u64,
        singleton_cid: Option<ContentId>,
        host_actions: Vec<WorkspaceMenuAction>,
        invoked_host_actions: Vec<(String, SlotId)>,
    }

    impl TestDelegate {
        fn new() -> Self {
            Self {
                next_cid: 1000,
                singleton_cid: None,
                host_actions: Vec::new(),
                invoked_host_actions: Vec::new(),
            }
        }
    }

    impl WorkspaceDelegate for TestDelegate {
        fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
            WorkspaceTabMeta::new(format!("Tab {}", content_id.raw()))
        }

        fn render_content(
            &mut self,
            _content_id: ContentId,
            _ctx: &WorkspaceContentRenderContext,
            _ui: &mut ViewBuilder<'_>,
        ) {
        }

        fn is_singleton(&self, content_id: ContentId) -> bool {
            self.singleton_cid == Some(content_id)
        }

        fn clone_content(&mut self, _content_id: ContentId) -> Option<ContentId> {
            self.next_cid += 1;
            Some(ContentId::new(self.next_cid))
        }

        fn create_default_content(&mut self) -> Option<ContentId> {
            self.next_cid += 1;
            Some(ContentId::new(self.next_cid))
        }

        fn on_context_menu_action(&mut self, action_id: &str, ctx: &TabContextMenuContext) {
            self.invoked_host_actions
                .push((action_id.to_owned(), ctx.slot_id));
        }

        fn tab_context_menu_items(&self, _ctx: &TabContextMenuContext) -> Vec<WorkspaceMenuAction> {
            self.host_actions.clone()
        }
    }

    fn make_shell_with_tabs(count: usize) -> (WorkspaceWindowShell, WorkspaceNodeId, Vec<SlotId>) {
        let mut ws = Workspace::new(
            WorkspaceWindowId::new(1),
            true,
            ContentId::new(101),
            WorkspacePolicy::default(),
        );
        let gid = ws.focused_group_id();
        let s1 = ws.root().find_group(gid).expect("root group").slots[0].id;
        let mut slots = vec![s1];
        for i in 1..count {
            let sid = ws
                .add_tab(gid, ContentId::new(101 + i as u64), false)
                .expect("add tab");
            slots.push(sid);
        }
        let shell = WorkspaceWindowShell::new(ws, WorkspaceShellConfig::default());
        (shell, gid, slots)
    }

    fn find_menu_path(items: &[MenuItem], label: &str) -> Option<Vec<usize>> {
        for (idx, item) in items.iter().enumerate() {
            if item.label == label {
                return Some(vec![idx]);
            }
            if let Some(sub) = item.submenu.as_deref() {
                if let Some(mut sub_path) = find_menu_path(sub, label) {
                    let mut full = vec![idx];
                    full.append(&mut sub_path);
                    return Some(full);
                }
            }
        }
        None
    }

    #[test]
    fn tab_context_menu_builds_standard_items_shortcuts_submenus_and_host_extensions() {
        let _locale_guard =
            crate::i18n::test_support::GlobalLocaleGuard::with_locale(crate::i18n::Locale::EnUs);
        let (mut shell, gid, slots) = make_shell_with_tabs(3);
        let cg_id = shell
            .workspace_mut()
            .create_color_group(gid, &[slots[0]], "Docs", TabGroupColor::Teal)
            .expect("create color group");

        let mut delegate = TestDelegate::new();
        delegate.singleton_cid = Some(ContentId::new(101));
        delegate.host_actions = vec![
            WorkspaceMenuAction::new("host.inspect", "Inspect Page")
                .with_shortcut("Ctrl+Shift+I")
                .with_children(vec![WorkspaceMenuAction::new(
                    "host.inspect.dom",
                    "Inspect DOM",
                )]),
        ];

        let target = ShellContextMenuTarget::Tab {
            group_id: gid,
            slot_id: slots[0],
        };
        let tab_menu_ctx =
            build_tab_menu_context(shell.workspace(), gid, slots[0]).expect("tab menu ctx");
        let host_actions = delegate.tab_context_menu_items(&tab_menu_ctx);
        let items = compose_shell_context_menu(&ShellMenuContext {
            workspace: shell.workspace(),
            target,
            has_closed_history: !shell.closed_history().is_empty(),
            is_vertical_tabs: shell.is_vertical_tabs(),
            can_clone: tab_menu_ctx
                .content_id
                .is_some_and(|cid| delegate.can_clone(cid)),
            closable: tab_menu_ctx
                .content_id
                .is_none_or(|cid| delegate.tab_meta(cid).closable),
            host_actions: &host_actions,
        });

        let dup_item = items
            .iter()
            .find(|i| i.label == "Duplicate tab")
            .expect("Duplicate tab");
        assert!(dup_item.disabled);
        assert_eq!(
            dup_item.command_id,
            Some(CommandId::new(builtin_commands::TAB_DUPLICATE))
        );
        assert!(dup_item.effective_shortcut_spec().is_some());

        let close_item = items
            .iter()
            .find(|i| i.label == "Close tab")
            .expect("Close tab");
        assert_eq!(
            close_item.command_id,
            Some(CommandId::new(builtin_commands::TAB_CLOSE))
        );
        assert!(close_item.effective_shortcut_spec().is_some());

        let reopen_item = items
            .iter()
            .find(|i| i.label == "Reopen closed tab")
            .expect("Reopen closed tab");
        assert!(reopen_item.disabled);
        assert_eq!(
            reopen_item.command_id,
            Some(CommandId::new(builtin_commands::TAB_REOPEN_CLOSED))
        );

        let vertical_item = items
            .iter()
            .find(|i| i.label == "Toggle vertical tabs")
            .expect("Toggle vertical tabs");
        assert_eq!(
            vertical_item.command_id,
            Some(CommandId::new(builtin_commands::TAB_TOGGLE_VERTICAL))
        );
        assert!(vertical_item.effective_shortcut_spec().is_some());

        let add_group_item = items
            .iter()
            .find(|i| i.label == "Add to group")
            .expect("Add to group");
        let group_sub = add_group_item.submenu.as_ref().expect("group submenu");
        assert!(
            group_sub
                .iter()
                .any(|i| i.label == "Docs" && i.checked == Some(true))
        );
        assert!(group_sub.iter().any(|i| i.label == "New group"));
        assert!(group_sub.iter().any(|i| i.label == "Remove from group"));

        let host_path = find_menu_path(&items, "Inspect DOM").expect("host submenu child");
        let host_item = find_menu_item_by_path(&items, &host_path).expect("host menu item");
        let host_item_id = host_item.id.as_ref().expect("host menu item id");
        assert_eq!(
            resolve_shell_action(
                host_item_id,
                target,
                0,
                Vec2::ZERO,
                Some(tab_menu_ctx),
                None
            ),
            Some(ShellContextAction::HostExtension {
                action_id: "host.inspect.dom".to_owned(),
                ctx: TabContextMenuContext {
                    window_id: WorkspaceWindowId::new(1),
                    group_id: gid,
                    slot_id: slots[0],
                    content_id: Some(ContentId::new(101)),
                    is_nested: false,
                    pinned: false,
                },
            })
        );
        let _ = cg_id;
    }

    #[test]
    fn tab_context_menu_executes_pin_unpin_add_to_group_close_others_and_host_action() {
        let _locale_guard =
            crate::i18n::test_support::GlobalLocaleGuard::with_locale(crate::i18n::Locale::EnUs);
        let (mut shell, gid, slots) = make_shell_with_tabs(4);
        let mut delegate = TestDelegate::new();
        delegate.host_actions = vec![WorkspaceMenuAction::new("host.pin_note", "Pin Note")];
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let group_key = shell.group_node_key(gid);

        let card0 = workspace_tab_card_node(group_key, slots[0].raw());
        let rdown_only = AppEvent::PointerDown {
            pos: Vec2::new(40.0, 20.0),
            target: Some(card0),
            button: PointerButton::Right,
            click_count: 1,
        };
        let down_out = shell.handle_event(&rdown_only, &mut ctx, &mut delegate);
        assert!(!down_out.handled);
        assert!(!shell.has_open_context_menu());

        let rdown = AppEvent::ContextMenu {
            node: card0,
            pos: Vec2::new(40.0, 20.0),
        };
        let out = shell.handle_event(&rdown, &mut ctx, &mut delegate);
        assert!(out.handled);
        assert!(shell.has_open_context_menu());

        let pin_path = find_menu_path(shell.context_menu.items(), "Pin tab").expect("Pin tab path");
        let act_ev = AppEvent::ContextMenuAction {
            menu: shell.context_menu_key(),
            path: pin_path,
        };
        let out = shell.handle_event(&act_ev, &mut ctx, &mut delegate);
        assert!(out.handled);
        assert!(!shell.has_open_context_menu());
        assert!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .find_slot(slots[0])
                .expect("slot")
                .pinned
        );

        let _ = shell.handle_event(&rdown, &mut ctx, &mut delegate);
        let unpin_path =
            find_menu_path(shell.context_menu.items(), "Unpin tab").expect("Unpin tab path");
        let _ = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: shell.context_menu_key(),
                path: unpin_path,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(
            !shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .find_slot(slots[0])
                .expect("slot")
                .pinned
        );

        let card1 = workspace_tab_card_node(group_key, slots[1].raw());
        let _ = shell.handle_event(
            &AppEvent::ContextMenu {
                node: card1,
                pos: Vec2::new(120.0, 20.0),
            },
            &mut ctx,
            &mut delegate,
        );
        let new_group_path =
            find_menu_path(shell.context_menu.items(), "New group").expect("New group path");
        let _ = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: shell.context_menu_key(),
                path: new_group_path,
            },
            &mut ctx,
            &mut delegate,
        );
        let group = shell.workspace().root().find_group(gid).expect("group");
        assert_eq!(group.color_groups.len(), 1);
        assert_eq!(
            group.find_slot(slots[1]).expect("slot").color_group_id,
            Some(group.color_groups[0].id)
        );

        let _ = shell.handle_event(
            &AppEvent::ContextMenu {
                node: card1,
                pos: Vec2::new(120.0, 20.0),
            },
            &mut ctx,
            &mut delegate,
        );
        let host_path =
            find_menu_path(shell.context_menu.items(), "Pin Note").expect("host action path");
        let _ = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: shell.context_menu_key(),
                path: host_path,
            },
            &mut ctx,
            &mut delegate,
        );
        assert_eq!(
            delegate.invoked_host_actions,
            vec![("host.pin_note".to_owned(), slots[1])]
        );

        let _ = shell.handle_event(
            &AppEvent::ContextMenu {
                node: card1,
                pos: Vec2::new(120.0, 20.0),
            },
            &mut ctx,
            &mut delegate,
        );
        let close_others_path = find_menu_path(shell.context_menu.items(), "Close other tabs")
            .expect("Close other tabs path");
        let _ = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: shell.context_menu_key(),
                path: close_others_path,
            },
            &mut ctx,
            &mut delegate,
        );
        let group = shell.workspace().root().find_group(gid).expect("group");
        assert_eq!(group.slots.len(), 1);
        assert_eq!(group.slots[0].id, slots[1]);
        assert!(!shell.closed_history().is_empty());
    }

    #[test]
    fn color_group_header_context_menu_executes_rename_recolor_collapse_ungroup_and_close_all() {
        let _locale_guard =
            crate::i18n::test_support::GlobalLocaleGuard::with_locale(crate::i18n::Locale::EnUs);
        let (mut shell, gid, slots) = make_shell_with_tabs(3);
        let cg_id = shell
            .workspace_mut()
            .create_color_group(gid, &[slots[0], slots[1]], "Alpha", TabGroupColor::Blue)
            .expect("create color group");
        let mut delegate = TestDelegate::new();
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let group_key = shell.group_node_key(gid);
        let header_node = workspace_color_group_header_node(group_key, cg_id.raw());

        let rdown = AppEvent::ContextMenu {
            node: header_node,
            pos: Vec2::new(20.0, 20.0),
        };
        let out = shell.handle_event(&rdown, &mut ctx, &mut delegate);
        assert!(out.handled);
        assert!(shell.has_open_context_menu());

        let rename_path = find_menu_path(shell.context_menu.items(), "Rename & recolor")
            .expect("Rename & recolor");
        let _ = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: shell.context_menu_key(),
                path: rename_path,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(shell.has_open_color_group_editor());

        let red_idx = TabGroupColor::presets()
            .iter()
            .position(|c| *c == TabGroupColor::Red)
            .expect("red preset");
        let _ = shell.handle_event(
            &AppEvent::Click {
                node: shell.color_group_editor_swatch_key(red_idx),
                pos: Vec2::new(60.0, 80.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert_eq!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .find_color_group(cg_id)
                .expect("cg")
                .color,
            TabGroupColor::Red
        );

        let _ = shell.handle_event(
            &AppEvent::Text {
                text: "Release".to_owned(),
            },
            &mut ctx,
            &mut delegate,
        );
        let _ = shell.handle_event(
            &AppEvent::Key {
                key: AppKey::Enter,
                pressed: true,
                modifiers: Modifiers::default(),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!shell.has_open_color_group_editor());
        assert_eq!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .find_color_group(cg_id)
                .expect("cg")
                .title,
            "Release"
        );

        let _ = shell.handle_event(&rdown, &mut ctx, &mut delegate);
        let collapse_path =
            find_menu_path(shell.context_menu.items(), "Collapse").expect("Collapse");
        let _ = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: shell.context_menu_key(),
                path: collapse_path,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .find_color_group(cg_id)
                .expect("cg")
                .collapsed
        );

        let _ = shell.handle_event(&rdown, &mut ctx, &mut delegate);
        let ungroup_path = find_menu_path(shell.context_menu.items(), "Ungroup").expect("Ungroup");
        let _ = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: shell.context_menu_key(),
                path: ungroup_path,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .color_groups
                .is_empty()
        );

        assert!(!shell.is_vertical_tabs());
        let _ = shell.handle_event(
            &AppEvent::Command {
                id: CommandId::new(builtin_commands::TAB_TOGGLE_VERTICAL),
                target: None,
                phase: unbound_input::TriggerPhase::Press,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(shell.is_vertical_tabs());
    }

    #[test]
    fn tab_strip_blank_area_and_fused_titlebar_context_menu_toggles_vertical_tabs_and_pin() {
        let _locale_guard =
            crate::i18n::test_support::GlobalLocaleGuard::with_locale(crate::i18n::Locale::EnUs);
        let (mut shell, gid, _slots) = make_shell_with_tabs(2);
        let mut delegate = TestDelegate::new();
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let strip_key = shell.tab_strip_node_key(gid);

        assert!(!shell.is_vertical_tabs());
        assert!(shell.workspace().policy().vertical_strip_pinned);

        let open_res = shell.handle_event(
            &AppEvent::ContextMenu {
                node: strip_key,
                pos: Vec2::new(260.0, 18.0),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(open_res.handled);
        assert!(shell.has_open_context_menu());

        let toggle_path = find_menu_path(shell.context_menu.items(), "Toggle vertical tabs")
            .expect("ToggleVerticalTabs action");
        assert_eq!(
            shell.context_menu.items()[toggle_path[0]].checked,
            Some(false)
        );

        let _ = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: shell.context_menu_key(),
                path: toggle_path,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(shell.is_vertical_tabs());
        assert!(!shell.has_open_context_menu());

        let _ = shell.handle_event(
            &AppEvent::ContextMenu {
                node: strip_key,
                pos: Vec2::new(40.0, 320.0),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(shell.has_open_context_menu());
        let pin_path = find_menu_path(shell.context_menu.items(), "Pin vertical tabs")
            .expect("ToggleVerticalStripPinned action");
        assert_eq!(shell.context_menu.items()[pin_path[0]].checked, Some(true));

        let _ = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: shell.context_menu_key(),
                path: pin_path,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!shell.workspace().policy().vertical_strip_pinned);

        let _ = shell.handle_event(
            &AppEvent::ContextMenu {
                node: TITLE_BAR_DRAG_ID,
                pos: Vec2::new(500.0, 16.0),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(shell.has_open_context_menu());
        let toggle_back_path = find_menu_path(shell.context_menu.items(), "Toggle vertical tabs")
            .expect("ToggleVerticalTabs action");
        assert_eq!(
            shell.context_menu.items()[toggle_back_path[0]].checked,
            Some(true)
        );

        let _ = shell.handle_event(
            &AppEvent::ContextMenuAction {
                menu: shell.context_menu_key(),
                path: toggle_back_path,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!shell.is_vertical_tabs());
    }

    struct FlyoutTestDelegate {
        can_organize: bool,
        organized_groups: Vec<WorkspaceNodeId>,
        titles: FxHashMap<ContentId, String>,
        next_content_id: u64,
    }

    impl FlyoutTestDelegate {
        fn new(can_organize: bool) -> Self {
            let mut titles = FxHashMap::default();
            titles.insert(ContentId::new(101), "Alpha Overview".to_owned());
            titles.insert(ContentId::new(102), "系统设置".to_owned());
            titles.insert(ContentId::new(103), "调试控制台".to_owned());
            Self {
                can_organize,
                organized_groups: Vec::new(),
                titles,
                next_content_id: 9000,
            }
        }
    }

    impl WorkspaceDelegate for FlyoutTestDelegate {
        fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
            let title = self
                .titles
                .get(&content_id)
                .cloned()
                .unwrap_or_else(|| format!("Tab {}", content_id.raw()));
            WorkspaceTabMeta::new(title)
        }

        fn render_content(
            &mut self,
            _content_id: ContentId,
            _ctx: &WorkspaceContentRenderContext,
            _ui: &mut ViewBuilder<'_>,
        ) {
        }

        fn create_default_content(&mut self) -> Option<ContentId> {
            let id = ContentId::new(self.next_content_id);
            self.next_content_id += 1;
            Some(id)
        }

        fn can_organize_tabs(&self) -> bool {
            self.can_organize
        }

        fn organize_tabs(&mut self, group_id: WorkspaceNodeId, _workspace: &mut Workspace) -> bool {
            self.organized_groups.push(group_id);
            true
        }
    }

    #[test]
    fn tab_actions_flyout_toggles_via_ctrl_shift_a_in_horizontal_and_vertical_modes() {
        let (mut shell, _gid, _) = make_shell_with_tabs(2);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));

        let shortcut = AppEvent::Command {
            id: CommandId::new(builtin_commands::TAB_SEARCH),
            target: None,
            phase: unbound_input::TriggerPhase::Press,
        };
        let out = shell.handle_event(&shortcut, &mut ctx, &mut delegate);
        assert!(out.handled);
        assert!(shell.is_tab_actions_flyout_open());

        let out = shell.handle_event(&shortcut, &mut ctx, &mut delegate);
        assert!(out.handled);
        assert!(!shell.is_tab_actions_flyout_open());

        shell.set_vertical_tabs(true);
        let out = shell.handle_event(&shortcut, &mut ctx, &mut delegate);
        assert!(out.handled);
        assert!(shell.is_tab_actions_flyout_open());

        let out = shell.handle_event(&shortcut, &mut ctx, &mut delegate);
        assert!(out.handled);
        assert!(!shell.is_tab_actions_flyout_open());
    }

    #[test]
    fn tab_actions_flyout_filters_open_and_recently_closed_and_restores_on_click() {
        let (mut shell, gid, slots) = make_shell_with_tabs(3);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));

        let close_btn = workspace_tab_close_node(shell.group_node_key(gid), slots[2].raw());
        let out = shell.handle_event(
            &AppEvent::Click {
                node: close_btn,
                pos: Vec2::new(200.0, 20.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert_eq!(shell.closed_history().len(), 1);
        assert_eq!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .slots
                .len(),
            2
        );

        shell.open_tab_actions_flyout();
        let out = shell.handle_event(
            &AppEvent::Text {
                text: "tiao".to_owned(),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);

        let rows = shell.build_tab_flyout_rows(&delegate);
        let closed_idx = rows
            .iter()
            .position(|r| matches!(r.kind, TabFlyoutRowKind::RecentlyClosed(_)))
            .expect("recently closed row should match pinyin query");
        assert_eq!(rows[closed_idx].title, "调试控制台");
        assert!(!rows[closed_idx].title_char_ranges.is_empty());

        let item_node = tab_actions_flyout_item_node(shell.config.base_key, closed_idx);
        let out = shell.handle_event(
            &AppEvent::Click {
                node: item_node,
                pos: Vec2::new(80.0, 200.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(!shell.is_tab_actions_flyout_open());
        assert_eq!(shell.closed_history().len(), 0);
        assert_eq!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .slots
                .len(),
            3
        );
    }

    #[test]
    fn tab_actions_flyout_respects_can_organize_tabs_manage_workspaces_and_cross_space_jump() {
        let (mut shell, gid, _) = make_shell_with_tabs(2);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let base_key = shell.config.base_key;

        let mut delegate_no_org = FlyoutTestDelegate::new(false);
        shell.open_tab_actions_flyout();
        let org_node = tab_actions_flyout_action_node(base_key, TabActionsTopAction::OrganizeTabs);
        let _ = shell.handle_event(
            &AppEvent::Click {
                node: org_node,
                pos: Vec2::new(40.0, 80.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate_no_org,
        );
        assert!(delegate_no_org.organized_groups.is_empty());

        let mut delegate_org = FlyoutTestDelegate::new(true);
        shell.open_tab_actions_flyout();
        let out = shell.handle_event(
            &AppEvent::Click {
                node: org_node,
                pos: Vec2::new(40.0, 80.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate_org,
        );
        assert!(out.handled);
        assert_eq!(delegate_org.organized_groups, vec![gid]);

        shell.open_tab_actions_flyout();
        let manage_node =
            tab_actions_flyout_action_node(base_key, TabActionsTopAction::ManageWorkspaces);
        let out = shell.handle_event(
            &AppEvent::Click {
                node: manage_node,
                pos: Vec2::new(40.0, 110.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate_org,
        );
        assert!(out.handled);
        assert!(out.manage_workspaces_requested);

        shell.set_external_space_tabs(vec![ExternalSpaceTabEntry {
            space_id: "space-beta".to_owned(),
            space_name: "Beta Workspace".to_owned(),
            tab_id: "tab-42".to_owned(),
            title: "Roadmap 2026".to_owned(),
            subtitle: None,
            keywords: None,
            accent_rgba: None,
        }]);
        shell.open_tab_actions_flyout();
        let _ = shell.handle_event(
            &AppEvent::Text {
                text: "Roadmap".to_owned(),
            },
            &mut ctx,
            &mut delegate_org,
        );
        let rows = shell.build_tab_flyout_rows(&delegate_org);
        let ext_idx = rows
            .iter()
            .position(|r| matches!(r.kind, TabFlyoutRowKind::ExternalSpaceTab(_)))
            .expect("external workspace tab row");
        let ext_node = tab_actions_flyout_item_node(base_key, ext_idx);
        let out = shell.handle_event(
            &AppEvent::Click {
                node: ext_node,
                pos: Vec2::new(40.0, 200.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate_org,
        );
        assert!(out.handled);
        assert_eq!(
            out.cross_space_jump,
            Some(CrossSpaceJumpRequest {
                space_id: "space-beta".to_owned(),
                space_name: "Beta Workspace".to_owned(),
                tab_id: "tab-42".to_owned(),
                title: "Roadmap 2026".to_owned(),
            })
        );
    }

    #[test]
    fn tab_actions_flyout_four_stage_escape_sequence() {
        let (mut shell, _, _) = make_shell_with_tabs(2);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));

        shell.open_tab_actions_flyout();
        let _ = shell.handle_event(
            &AppEvent::Text {
                text: "Alpha".to_owned(),
            },
            &mut ctx,
            &mut delegate,
        );
        let _ = shell.handle_event(
            &AppEvent::Ime {
                update: crate::ImeUpdate {
                    enabled: true,
                    preedit: "xi".to_owned(),
                    cursor_range: Some((2, 2)),
                    commit: None,
                    cancelled: false,
                },
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(shell.tab_actions_flyout_state().search.is_composing());

        let esc = AppEvent::Key {
            key: AppKey::Escape,
            pressed: true,
            modifiers: Modifiers::default(),
        };

        let out1 = shell.handle_event(&esc, &mut ctx, &mut delegate);
        assert!(out1.handled);
        assert!(!shell.tab_actions_flyout_state().search.is_composing());
        assert_eq!(shell.tab_actions_flyout_state().search.query(), "Alpha");
        assert!(shell.is_tab_actions_flyout_open());

        let out2 = shell.handle_event(&esc, &mut ctx, &mut delegate);
        assert!(out2.handled);
        assert!(shell.tab_actions_flyout_state().search.query().is_empty());
        assert!(shell.is_tab_actions_flyout_open());

        let out3 = shell.handle_event(&esc, &mut ctx, &mut delegate);
        assert!(out3.handled);
        assert!(!shell.tab_actions_flyout_state().search.open);
        assert!(shell.is_tab_actions_flyout_open());

        let out4 = shell.handle_event(&esc, &mut ctx, &mut delegate);
        assert!(out4.handled);
        assert_eq!(out4.esc_step, Some(EscCancelStep::CloseTopPopup));
        assert!(!shell.is_tab_actions_flyout_open());
    }

    #[test]
    fn tab_manager_show_tab_list_button_toggle_preserves_ctrl_shift_a() {
        assert!(WorkspaceShellConfig::default().show_tab_list_button);

        let (mut shell, gid, _) = make_shell_with_tabs(2);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let strip_rect = Rect::new(0.0, 0.0, 800.0, 36.0);
        shell.strip_rects.insert(gid, strip_rect);

        let h_on = shell
            .compute_strip_layout_for_group(gid, &delegate)
            .expect("horizontal layout");
        assert!(h_on.tab_list_button_rect.is_some());

        shell.set_vertical_tabs(true);
        let v_group = shell.workspace().root().find_group(gid).expect("group");
        let v_items = shell.build_tab_items(v_group, &delegate);
        let v_rect = Rect::new(0.0, 0.0, 220.0, 500.0);
        let v_on = VerticalTabStripLayout::compute(
            v_rect,
            &v_items,
            0.0,
            shell.config.allow_add_tab,
            shell.config.show_add_dropdown,
            false,
            true,
            true,
            shell.config.show_tab_list_button,
        );
        assert!(v_on.tab_list_button_rect.is_some());

        shell.config_mut().show_tab_list_button = false;
        let v_off = VerticalTabStripLayout::compute(
            v_rect,
            &v_items,
            0.0,
            shell.config.allow_add_tab,
            shell.config.show_add_dropdown,
            false,
            true,
            true,
            shell.config.show_tab_list_button,
        );
        assert!(v_off.tab_list_button_rect.is_none());

        shell.set_vertical_tabs(false);
        let h_off = shell
            .compute_strip_layout_for_group(gid, &delegate)
            .expect("horizontal layout");
        assert!(h_off.tab_list_button_rect.is_none());
        assert!(h_off.tab_rects[0].origin.x < h_on.tab_rects[0].origin.x);

        let shortcut = AppEvent::Command {
            id: CommandId::new(builtin_commands::TAB_SEARCH),
            target: None,
            phase: unbound_input::TriggerPhase::Press,
        };
        let out = shell.handle_event(&shortcut, &mut ctx, &mut delegate);
        assert!(out.handled);
        assert!(shell.is_tab_actions_flyout_open());
    }

    #[test]
    fn tab_manager_horizontal_and_vertical_entries_anchor_toggle_and_lock_hover() {
        let (mut shell, gid, _) = make_shell_with_tabs(3);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let group_key = shell.group_node_key(gid);

        let h_rect = Rect::new(0.0, 0.0, 800.0, 36.0);
        shell.strip_rects.insert(gid, h_rect);
        let h_layout = shell
            .compute_strip_layout_for_group(gid, &delegate)
            .expect("h layout");
        let h_expected_anchor = h_layout.tab_list_button_rect.expect("h tab list rect");
        let h_btn = workspace_tab_list_node(group_key);

        let out = shell.handle_event(
            &AppEvent::Click {
                node: h_btn,
                pos: h_expected_anchor.center(),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(shell.is_tab_actions_flyout_open());
        assert_eq!(
            shell.tab_actions_flyout_state().anchor_override,
            Some(h_expected_anchor)
        );
        assert_eq!(
            shell.tab_actions_flyout_state().tab_list_group_id,
            Some(gid.raw())
        );

        let out = shell.handle_event(
            &AppEvent::Click {
                node: h_btn,
                pos: h_expected_anchor.center(),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(!shell.is_tab_actions_flyout_open());

        shell.set_vertical_tabs(true);
        let v_expanded_rect = Rect::new(0.0, 0.0, 220.0, 500.0);
        shell.strip_rects.insert(gid, v_expanded_rect);
        let v_group = shell.workspace().root().find_group(gid).expect("group");
        let v_items = shell.build_tab_items(v_group, &delegate);
        let v_expanded_layout = VerticalTabStripLayout::compute(
            v_expanded_rect,
            &v_items,
            0.0,
            shell.config.allow_add_tab,
            shell.config.show_add_dropdown,
            false,
            true,
            true,
            true,
        );
        let v_exp_anchor = v_expanded_layout
            .tab_list_button_rect
            .expect("v expanded anchor");
        let v_btn = vertical_tab_list_node(group_key);

        let out = shell.handle_event(
            &AppEvent::Click {
                node: v_btn,
                pos: v_exp_anchor.center(),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(shell.is_tab_actions_flyout_open());
        assert_eq!(
            shell.tab_actions_flyout_state().anchor_override,
            Some(v_exp_anchor)
        );
        let out = shell.handle_event(
            &AppEvent::Click {
                node: v_btn,
                pos: v_exp_anchor.center(),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(!shell.is_tab_actions_flyout_open());

        if shell.workspace.policy().vertical_strip_pinned {
            shell.toggle_vertical_strip_pinned();
        }
        let v_collapsed_rect = Rect::new(0.0, 0.0, VERTICAL_STRIP_COLLAPSED_WIDTH, 500.0);
        shell.strip_rects.insert(gid, v_collapsed_rect);
        let v_collapsed_layout = VerticalTabStripLayout::compute(
            v_collapsed_rect,
            &v_items,
            0.0,
            shell.config.allow_add_tab,
            shell.config.show_add_dropdown,
            true,
            true,
            true,
            true,
        );
        let v_col_anchor = v_collapsed_layout
            .tab_list_button_rect
            .expect("v collapsed anchor");

        let out = shell.handle_event(
            &AppEvent::Click {
                node: v_btn,
                pos: v_col_anchor.center(),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(shell.is_tab_actions_flyout_open());
        assert!(shell.vertical_hover_state.locked_by_overlay);
        assert!(shell.is_vertical_hover_locked());
        assert_eq!(
            shell.tab_actions_flyout_state().anchor_override,
            Some(v_col_anchor)
        );

        let out = shell.handle_event(
            &AppEvent::Click {
                node: v_btn,
                pos: v_col_anchor.center(),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(!shell.is_tab_actions_flyout_open());
        assert!(!shell.vertical_hover_state.locked_by_overlay);
    }

    #[test]
    fn tab_manager_section_collapse_keyboard_and_inline_close_protection() {
        use unbound_widgets::{
            TabFlyoutSection, tab_actions_flyout_item_close_node, tab_actions_flyout_section_node,
        };

        let (mut shell, gid, slots) = make_shell_with_tabs(3);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let base_key = shell.config.base_key;

        let _ = shell.workspace.set_tab_pinned(gid, slots[0], true);
        shell.open_tab_actions_flyout();

        let open_header_node =
            tab_actions_flyout_section_node(base_key, TabFlyoutSection::OpenTabs);
        let out = shell.handle_event(
            &AppEvent::Click {
                node: open_header_node,
                pos: Vec2::new(60.0, 120.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(
            shell
                .tab_actions_flyout_state()
                .is_section_collapsed(TabFlyoutSection::OpenTabs)
        );
        assert!(shell.is_tab_actions_flyout_open());

        let rows_collapsed = shell.build_tab_flyout_rows(&delegate);
        assert_eq!(rows_collapsed.len(), 1);
        shell.tab_actions_flyout_state_mut().highlighted_row = Some(0);
        let out_space = shell.handle_event(
            &AppEvent::Key {
                key: AppKey::Space,
                pressed: true,
                modifiers: Modifiers::default(),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out_space.handled);
        assert!(
            !shell
                .tab_actions_flyout_state()
                .is_section_collapsed(TabFlyoutSection::OpenTabs)
        );

        let out_enter = shell.handle_event(
            &AppEvent::Key {
                key: AppKey::Enter,
                pressed: true,
                modifiers: Modifiers::default(),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out_enter.handled);
        assert!(
            shell
                .tab_actions_flyout_state()
                .is_section_collapsed(TabFlyoutSection::OpenTabs)
        );
        shell
            .tab_actions_flyout_state_mut()
            .toggle_section(TabFlyoutSection::OpenTabs);

        let rows = shell.build_tab_flyout_rows(&delegate);
        let pinned_idx = rows
            .iter()
            .position(|r| matches!(&r.kind, TabFlyoutRowKind::OpenTab(e) if e.pinned))
            .expect("pinned open tab row");
        let non_pinned_idx = rows
            .iter()
            .position(|r| matches!(&r.kind, TabFlyoutRowKind::OpenTab(e) if !e.pinned))
            .expect("non-pinned open tab row");

        let pinned_close_node = tab_actions_flyout_item_close_node(base_key, pinned_idx);
        let _ = shell.handle_event(
            &AppEvent::Click {
                node: pinned_close_node,
                pos: Vec2::new(260.0, 160.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert_eq!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .slots
                .len(),
            3
        );

        let close_node = tab_actions_flyout_item_close_node(base_key, non_pinned_idx);
        let out_close = shell.handle_event(
            &AppEvent::Click {
                node: close_node,
                pos: Vec2::new(260.0, 190.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out_close.handled);
        assert!(shell.is_tab_actions_flyout_open());
        assert_eq!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .slots
                .len(),
            2
        );
        let refreshed = shell.build_tab_flyout_rows(&delegate);
        assert!(
            refreshed
                .iter()
                .filter(|r| matches!(r.kind, TabFlyoutRowKind::OpenTab(_)))
                .count()
                == 2
        );
    }

    #[test]
    fn workspace_spaces_flyout_opens_from_manage_workspaces_and_creates_switches_and_isolates_history()
     {
        let (mut shell, gid, slots) = make_shell_with_tabs(2);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let base_key = shell.config.base_key;

        let close_btn = workspace_tab_close_node(shell.group_node_key(gid), slots[1].raw());
        let out = shell.handle_event(
            &AppEvent::Click {
                node: close_btn,
                pos: Vec2::new(180.0, 20.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert_eq!(shell.closed_history().len(), 1);

        shell.open_tab_actions_flyout();
        let manage_node =
            tab_actions_flyout_action_node(base_key, TabActionsTopAction::ManageWorkspaces);
        let out = shell.handle_event(
            &AppEvent::Click {
                node: manage_node,
                pos: Vec2::new(60.0, 80.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(out.manage_workspaces_requested);
        assert!(!shell.is_tab_actions_flyout_open());
        assert!(shell.is_workspace_spaces_flyout_open());

        let new_btn = workspace_spaces_flyout_new_space_node(base_key);
        let out = shell.handle_event(
            &AppEvent::Click {
                node: new_btn,
                pos: Vec2::new(60.0, 260.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert_eq!(
            shell.workspace_spaces_flyout_state().edit_mode,
            Some(WorkspaceSpaceEditMode::Creating)
        );

        let icon_btn = workspace_spaces_flyout_icon_node(base_key, 2);
        let _ = shell.handle_event(
            &AppEvent::Click {
                node: icon_btn,
                pos: Vec2::new(40.0, 180.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        let color_btn = workspace_spaces_flyout_color_node(base_key, 4);
        let _ = shell.handle_event(
            &AppEvent::Click {
                node: color_btn,
                pos: Vec2::new(80.0, 200.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        let save_btn = workspace_spaces_flyout_save_node(base_key);
        let out = shell.handle_event(
            &AppEvent::Click {
                node: save_btn,
                pos: Vec2::new(120.0, 220.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert_eq!(shell.space_manager().spaces().len(), 2);

        let created_id = shell.space_manager().spaces()[1].id;
        assert_eq!(
            shell.space_manager().spaces()[1].icon,
            WorkspaceSpaceIcon::Code
        );
        assert_eq!(
            shell.space_manager().spaces()[1].accent_color,
            TabGroupColor::Orange
        );

        let item_node = workspace_spaces_flyout_item_node(base_key, created_id.raw());
        let out = shell.handle_event(
            &AppEvent::Click {
                node: item_node,
                pos: Vec2::new(60.0, 120.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(!shell.is_workspace_spaces_flyout_open());
        assert_eq!(shell.active_space_id(), Some(created_id));
        assert_eq!(shell.closed_history().len(), 0);

        let default_id = shell.space_manager().default_space_id();
        let switch_back = shell
            .switch_space_in_place(default_id)
            .expect("switch back to default");
        assert_eq!(switch_back, None);
        assert_eq!(shell.active_space_id(), Some(default_id));
        assert_eq!(shell.closed_history().len(), 1);
    }

    #[test]
    fn workspace_spaces_flyout_prevents_dual_write_when_open_in_other_window() {
        let (mut shell, _, _) = make_shell_with_tabs(1);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let base_key = shell.config.base_key;

        let second_id = shell
            .space_manager_mut()
            .create_space_with_default_tab(
                "Backend",
                WorkspaceSpaceIcon::Folder,
                TabGroupColor::Green,
                ContentId::new(777),
                &WorkspacePolicy::default(),
            )
            .expect("create second space");

        let opened = shell
            .open_space_in_new_window(second_id, WorkspaceWindowId::new(42))
            .expect("open in window 42");
        assert!(matches!(
            opened,
            OpenSpaceInNewWindowOutcome::Opened { space_id, .. } if space_id == second_id
        ));

        shell.open_workspace_spaces_flyout();
        let item_node = workspace_spaces_flyout_item_node(base_key, second_id.raw());
        let out = shell.handle_event(
            &AppEvent::Click {
                node: item_node,
                pos: Vec2::new(60.0, 120.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert_eq!(out.focus_existing_window, Some(WorkspaceWindowId::new(42)));
        assert_ne!(shell.active_space_id(), Some(second_id));
    }

    #[test]
    fn tab_content_inset_resolves_standard_flush_and_custom() {
        assert_eq!(TabContentInset::default(), TabContentInset::Standard);
        assert_eq!(TabContentInset::Standard.resolve(), Edges::xy(24.0, 20.0));
        assert!(!TabContentInset::Standard.is_flush());
        assert_eq!(TabContentInset::Flush.resolve(), Edges::ZERO);
        assert!(TabContentInset::Flush.is_flush());
        let custom = Edges::trbl(12.0, 8.0, 12.0, 8.0);
        assert_eq!(TabContentInset::Custom(custom).resolve(), custom);
        assert_eq!(
            WorkspaceShellConfig::default().default_content_inset,
            TabContentInset::Standard
        );
    }

    #[test]
    fn workspace_shell_isolates_panicking_tab_and_recovers_on_retry_click() {
        use crate::{AppRuntime, Application, EventOutcome};

        struct FaultingDelegate {
            panic_on_cid: Option<ContentId>,
            rendered_healthy: Vec<ContentId>,
        }

        impl WorkspaceDelegate for FaultingDelegate {
            fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
                WorkspaceTabMeta::new(format!("Page {}", content_id.raw()))
            }

            fn render_content(
                &mut self,
                content_id: ContentId,
                _ctx: &WorkspaceContentRenderContext,
                ui: &mut ViewBuilder<'_>,
            ) {
                if self.panic_on_cid == Some(content_id) {
                    ui.container(
                        0xFA01_0001,
                        RawNodeDesc::container()
                            .size(120.0, 80.0)
                            .flags(NodeFlags::CLIP),
                        |_| {
                            panic!("tab content exploded");
                        },
                    );
                } else {
                    self.rendered_healthy.push(content_id);
                    ui.container(
                        0xFA01_0002,
                        RawNodeDesc::container()
                            .size(200.0, 100.0)
                            .fill(u32::from(Token::PRIMARY.raw())),
                        |_| {},
                    );
                }
            }
        }

        struct ShellHostApp {
            shell: WorkspaceWindowShell,
            delegate: FaultingDelegate,
        }

        impl Application for ShellHostApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                let out = self.shell.handle_event(&event, ctx, &mut self.delegate);
                EventOutcome::new(out.dirty)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                self.shell.render(ui, &mut self.delegate);
            }
        }

        let bad_cid = ContentId::new(101);
        let good_cid = ContentId::new(102);
        let mut ws = Workspace::new(
            WorkspaceWindowId::new(1),
            true,
            bad_cid,
            WorkspacePolicy::default(),
        );
        let gid = ws.focused_group_id();
        let _ = ws
            .split_group(gid, unbound_workspace::SplitDirection::Right, good_cid)
            .expect("split healthy sibling pane");

        let shell = WorkspaceWindowShell::new(ws, WorkspaceShellConfig::default());
        let retry_key = shell.content_fault_retry_key(bad_cid);

        let mut rt = AppRuntime::new(
            ShellHostApp {
                shell,
                delegate: FaultingDelegate {
                    panic_on_cid: Some(bad_cid),
                    rendered_healthy: Vec::new(),
                },
            },
            Vec2::new(1280.0, 800.0),
        );

        let _ = rt.frame(0.016);
        assert_eq!(
            rt.app().shell.faulted_content_summary(bad_cid),
            Some("tab content exploded")
        );
        assert_eq!(rt.app().shell.faulted_content_ids(), vec![bad_cid]);
        assert!(rt.app().delegate.rendered_healthy.contains(&good_cid));
        assert!(!rt.app().delegate.rendered_healthy.contains(&bad_cid));

        rt.application_mut().delegate.panic_on_cid = None;
        rt.application_mut().delegate.rendered_healthy.clear();
        rt.invalidate();
        let _ = rt.frame(0.016);
        assert_eq!(
            rt.app().shell.faulted_content_summary(bad_cid),
            Some("tab content exploded")
        );
        assert!(!rt.app().delegate.rendered_healthy.contains(&bad_cid));
        assert!(rt.app().delegate.rendered_healthy.contains(&good_cid));

        let _ = rt.dispatch(AppEvent::Click {
            node: retry_key,
            pos: Vec2::new(100.0, 100.0),
            count: 1,
        });
        assert_eq!(rt.app().shell.faulted_content_summary(bad_cid), None);
        assert!(rt.app().shell.faulted_content_ids().is_empty());

        let _ = rt.frame(0.016);
        assert!(rt.app().delegate.rendered_healthy.contains(&bad_cid));
        assert!(rt.app().delegate.rendered_healthy.contains(&good_cid));
    }

    #[test]
    fn workspace_shell_fault_state_management_apis_are_deterministic() {
        let (mut shell, _, _) = make_shell_with_tabs(2);
        let c1 = ContentId::new(101);
        let c2 = ContentId::new(102);

        assert_eq!(shell.faulted_content_summary(c1), None);
        assert!(shell.faulted_content_ids().is_empty());
        assert!(!shell.clear_content_fault(c1));

        shell.mark_content_faulted(c2, "second pane failed");
        shell.mark_content_faulted(c1, "first pane failed");
        assert_eq!(shell.faulted_content_summary(c1), Some("first pane failed"));
        assert_eq!(
            shell.faulted_content_summary(c2),
            Some("second pane failed")
        );
        assert_eq!(shell.faulted_content_ids(), vec![c1, c2]);

        assert!(shell.clear_content_fault(c1));
        assert!(!shell.clear_content_fault(c1));
        assert_eq!(shell.faulted_content_ids(), vec![c2]);
    }

    #[test]
    fn unpinned_vertical_rail_hover_debounces_120ms_open_200ms_close_locks_and_scrolls() {
        let (mut shell, gid, _) = make_shell_with_tabs(18);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 400.0));
        shell.last_viewport = Rect::new(0.0, 0.0, 1280.0, 400.0);
        shell.set_vertical_tabs(true);
        shell.workspace_mut().policy_mut().vertical_strip_pinned = false;

        let _ = shell.handle_event(
            &AppEvent::PointerMove {
                pos: Vec2::new(20.0, 80.0),
                hovered: None,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!shell.is_vertical_hover_flyout_open());
        assert!(!shell.advance_vertical_hover(100.0));
        assert!(!shell.is_vertical_hover_flyout_open());
        assert!(shell.advance_vertical_hover(25.0));
        assert!(shell.is_vertical_hover_flyout_open());

        shell.open_tab_actions_flyout();
        assert!(shell.is_vertical_hover_locked());
        let _ = shell.handle_event(
            &AppEvent::PointerMove {
                pos: Vec2::new(600.0, 80.0),
                hovered: None,
            },
            &mut ctx,
            &mut delegate,
        );
        let _ = shell.advance_vertical_hover(500.0);
        assert!(shell.is_vertical_hover_flyout_open());

        shell.close_tab_actions_flyout();
        assert!(!shell.is_vertical_hover_locked());
        let _ = shell.advance_vertical_hover(150.0);
        assert!(shell.is_vertical_hover_flyout_open());
        let _ = shell.advance_vertical_hover(60.0);
        assert!(!shell.is_vertical_hover_flyout_open());

        let strip_rect = Rect::new(0.0, 0.0, 220.0, 400.0);
        shell.strip_rects.insert(gid, strip_rect);
        let group = shell.workspace().root().find_group(gid).expect("group");
        let items = shell.build_tab_items(group, &delegate);
        let v_layout = VerticalTabStripLayout::compute(
            strip_rect, &items, 0.0, true, false, false, true, true, true,
        );
        assert!(v_layout.max_scroll_y > 0.0);
        shell.last_vertical_strip_layout = Some(v_layout);

        let wheel_out = shell.handle_event(
            &AppEvent::Wheel {
                pos: Vec2::new(100.0, 200.0),
                delta: Vec2::new(0.0, -3.0),
                target: None,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(wheel_out.handled);
        assert!(shell.tab_scroll_offset(gid) > 0.0);

        let scroll_node = vertical_tab_scroll_area_node(shell.group_node_key(gid));
        let scroll_out = shell.handle_event(
            &AppEvent::ScrollChanged {
                target: scroll_node,
                offset: Vec2::new(0.0, 24.0),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(scroll_out.handled);
        assert!((shell.tab_scroll_offset(gid) - 24.0).abs() < 1e-3);
    }

    #[test]
    fn slow_drag_400ms_preview_auto_groups_and_opens_color_group_editor_popover() {
        let (mut shell, gid, slots) = make_shell_with_tabs(3);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        shell.set_vertical_tabs(true);
        let strip_rect = Rect::new(0.0, 0.0, 220.0, 600.0);
        shell.strip_rects.insert(gid, strip_rect);
        let group = shell.workspace().root().find_group(gid).expect("group");
        let items = shell.build_tab_items(group, &delegate);
        let v_layout = VerticalTabStripLayout::compute(
            strip_rect, &items, 0.0, true, false, false, true, true, true,
        );
        let s0_rect = v_layout.tab_rects[0];
        let s1_rect = v_layout.tab_rects[1];
        shell.last_vertical_strip_layout = Some(v_layout);

        let card0 = workspace_tab_card_node(shell.group_node_key(gid), slots[0].raw());
        let start_pos = Vec2::new(
            s0_rect.origin.x + 40.0,
            s0_rect.origin.y + s0_rect.size.y * 0.5,
        );
        let target_center = Vec2::new(
            s1_rect.origin.x + 40.0,
            s1_rect.origin.y + s1_rect.size.y * 0.5,
        );

        ctx.time = 1.0;
        let _ = shell.handle_event(
            &AppEvent::PointerDown {
                pos: start_pos,
                target: Some(card0),
                button: PointerButton::Left,
                click_count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        let _ = shell.handle_event(
            &AppEvent::PointerMove {
                pos: target_center,
                hovered: None,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(shell.group_merge_preview().is_none());
        assert!(
            shell
                .slow_drag_remaining_dwell_ms()
                .is_some_and(|ms| ms > 0)
        );

        ctx.time = 1.45;
        let _ = shell.handle_event(&AppEvent::Tick { dt: 0.45 }, &mut ctx, &mut delegate);
        let preview = shell
            .group_merge_preview()
            .expect("must enter group_merge_preview after 400ms");
        assert_eq!(preview.dragged_slot_id, slots[0].raw());
        assert_eq!(preview.target_slot_id, slots[1].raw());
        assert_eq!(
            preview.rgba,
            TabGroupColor::presets()[0].rgba(shell.is_dark_mode())
        );
        assert_eq!(shell.slow_drag_remaining_dwell_ms(), Some(0));

        let _ = shell.handle_event(
            &AppEvent::PointerUp {
                pos: target_center,
                target: None,
                button: PointerButton::Left,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(shell.has_open_color_group_editor());
        let g = shell.workspace().root().find_group(gid).expect("group");
        assert_eq!(g.color_groups.len(), 1);
        let cg_id = g.color_groups[0].id;
        assert_eq!(
            g.find_slot(slots[0]).expect("s0").color_group_id,
            Some(cg_id)
        );
        assert_eq!(
            g.find_slot(slots[1]).expect("s1").color_group_id,
            Some(cg_id)
        );

        let _ = shell.handle_event(
            &AppEvent::Click {
                node: shell.color_group_editor_ungroup_key(),
                pos: Vec2::new(80.0, 120.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!shell.has_open_color_group_editor());
        assert!(
            shell
                .workspace()
                .root()
                .find_group(gid)
                .expect("group")
                .color_groups
                .is_empty()
        );
    }

    #[test]
    fn multi_window_bridge_mode_syncs_dual_tab_preview_without_short_circuit() {
        let (mut shell, gid, slots) = make_shell_with_tabs(3);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let shared_coord = Arc::new(Mutex::new(WorkspaceDragCoordinator::new()));
        shell = shell.with_shared_drag_coordinator(Arc::clone(&shared_coord));
        shell.set_drag_bridge_mode(WorkspaceShellDragBridgeMode::MultiWindowHostBridge);
        shell.set_vertical_tabs(true);
        let strip_rect = Rect::new(0.0, 0.0, 220.0, 600.0);
        shell.strip_rects.insert(gid, strip_rect);
        let group = shell.workspace().root().find_group(gid).expect("group");
        let items = shell.build_tab_items(group, &delegate);
        let v_layout = VerticalTabStripLayout::compute(
            strip_rect, &items, 0.0, true, false, false, true, true, false,
        );
        let s0_rect = v_layout.tab_rects[0];
        let s1_rect = v_layout.tab_rects[1];
        shell.last_vertical_strip_layout = Some(v_layout);
        let bounds = LayoutRect::new(0.0, 0.0, 1280.0, 800.0);
        let entry = shell.live_window_entry(bounds);

        let card0 = workspace_tab_card_node(shell.group_node_key(gid), slots[0].raw());
        let start_pos = Vec2::new(
            s0_rect.origin.x + 40.0,
            s0_rect.origin.y + s0_rect.size.y * 0.5,
        );
        let target_center = Vec2::new(
            s1_rect.origin.x + 40.0,
            s1_rect.origin.y + s1_rect.size.y * 0.5,
        );

        ctx.time = 1.0;
        let _ = shell.handle_event(
            &AppEvent::PointerDown {
                pos: start_pos,
                target: Some(card0),
                button: PointerButton::Left,
                click_count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        let _ = shell.handle_event(
            &AppEvent::PointerMove {
                pos: target_center,
                hovered: None,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(
            shell
                .drain_drag_commands()
                .iter()
                .any(|c| matches!(c, WorkspaceShellDragCommand::Begin { .. }))
        );

        {
            let mut coord = shared_coord.lock().expect("coord lock");
            let params = LiveTabDragStartParams {
                source_window: shell.workspace().window_id(),
                slot_id: slots[0],
                press_cursor: Point2D::new(f64::from(start_pos.x), f64::from(start_pos.y)),
                duplicate_requested: false,
                is_singleton: false,
                next_window_id: shell.workspace().window_id().raw().saturating_add(1),
            };
            let _ = coord.begin_live_tab_drag(
                vec![entry],
                params,
                shell.workspace().policy().drag.clone(),
                1000,
                1.0,
            );
            let _ = coord.update_live_tab_drag_at(
                Point2D::new(f64::from(target_center.x), f64::from(target_center.y)),
                WorkspaceDragModifiers::default(),
                1000,
            );
            let _ = coord.update_live_tab_drag_at(
                Point2D::new(f64::from(target_center.x), f64::from(target_center.y)),
                WorkspaceDragModifiers::default(),
                1450,
            );
        }

        ctx.time = 1.45;
        let _ = shell.handle_event(
            &AppEvent::PointerMove {
                pos: target_center,
                hovered: None,
            },
            &mut ctx,
            &mut delegate,
        );
        let preview = shell
            .group_merge_preview()
            .expect("MultiWindowHostBridge must mirror dual-tab group_merge_preview");
        assert_eq!(preview.dragged_slot_id, slots[0].raw());
        assert_eq!(preview.target_slot_id, slots[1].raw());
        assert_eq!(
            preview.rgba,
            TabGroupColor::presets()[0].rgba(shell.is_dark_mode())
        );
    }

    #[test]
    fn slow_drag_stationary_dwell_schedules_timer_and_lights_up_preview() {
        let (mut shell, gid, slots) = make_shell_with_tabs(3);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        shell.set_vertical_tabs(true);
        let strip_rect = Rect::new(0.0, 0.0, 220.0, 600.0);
        shell.strip_rects.insert(gid, strip_rect);
        let group = shell.workspace().root().find_group(gid).expect("group");
        let items = shell.build_tab_items(group, &delegate);
        let v_layout = VerticalTabStripLayout::compute(
            strip_rect, &items, 0.0, true, false, false, true, true, false,
        );
        let s0_rect = v_layout.tab_rects[0];
        let s1_rect = v_layout.tab_rects[1];
        shell.last_vertical_strip_layout = Some(v_layout);

        let card0 = workspace_tab_card_node(shell.group_node_key(gid), slots[0].raw());
        let start_pos = Vec2::new(
            s0_rect.origin.x + 40.0,
            s0_rect.origin.y + s0_rect.size.y * 0.5,
        );
        let target_center = Vec2::new(
            s1_rect.origin.x + 40.0,
            s1_rect.origin.y + s1_rect.size.y * 0.5,
        );

        ctx.time = 2.0;
        let _ = shell.handle_event(
            &AppEvent::PointerDown {
                pos: start_pos,
                target: Some(card0),
                button: PointerButton::Left,
                click_count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        let _ = shell.handle_event(
            &AppEvent::PointerMove {
                pos: target_center,
                hovered: None,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(shell.group_merge_preview().is_none());
        let rem = shell
            .slow_drag_remaining_dwell_ms()
            .expect("must report remaining dwell ms when hovering center zone");
        assert!(rem > 0 && rem <= 400);
        assert!(shell.slow_drag_dwell_timer.is_some());

        ctx.time = 2.0 + (rem as f64) / 1000.0;
        let tick_out = shell.handle_event(
            &AppEvent::Tick {
                dt: (rem as f32) / 1000.0,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(tick_out.dirty.contains(DirtyFlags::PAINT));
        let preview = shell
            .group_merge_preview()
            .expect("stationary dwell wake must light up dual-tab preview");
        assert_eq!(preview.dragged_slot_id, slots[0].raw());
        assert_eq!(preview.target_slot_id, slots[1].raw());
        assert!(shell.slow_drag_dwell_timer.is_none());
    }

    #[test]
    fn color_group_editor_all_five_edge_menu_actions_dispatch_real_callbacks() {
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));

        let (mut shell, gid, slots) = make_shell_with_tabs(2);
        let cg_id = shell
            .workspace_mut()
            .create_color_group(gid, &[slots[0]], "Work", TabGroupColor::Blue)
            .expect("cg");
        assert!(shell.open_color_group_editor_for(gid, cg_id, Vec2::new(60.0, 60.0)));
        let _ = shell.handle_event(
            &AppEvent::Click {
                node: shell.color_group_editor_new_tab_key(),
                pos: Vec2::new(80.0, 120.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!shell.has_open_color_group_editor());
        let g = shell.workspace().root().find_group(gid).expect("group");
        assert_eq!(g.slots.len(), 3);
        assert_eq!(g.color_group_slot_ids(cg_id).len(), 2);

        assert!(shell.open_color_group_editor_for(gid, cg_id, Vec2::new(60.0, 60.0)));
        let _ = shell.handle_event(
            &AppEvent::Click {
                node: shell.color_group_editor_move_to_new_window_key(),
                pos: Vec2::new(80.0, 120.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!shell.has_open_color_group_editor());
        let reqs = shell.drain_new_window_menu_requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].color_group_id, Some(cg_id));
        assert_eq!(reqs[0].group_slot_ids.len(), 2);
        assert_eq!(reqs[0].content_ids.len(), 2);

        assert!(shell.open_color_group_editor_for(gid, cg_id, Vec2::new(60.0, 60.0)));
        let _ = shell.handle_event(
            &AppEvent::Click {
                node: shell.color_group_editor_ungroup_key(),
                pos: Vec2::new(80.0, 120.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!shell.has_open_color_group_editor());
        let g = shell.workspace().root().find_group(gid).expect("group");
        assert!(g.color_groups.is_empty());
        assert_eq!(g.slots.len(), 3);

        let cg_close = shell
            .workspace_mut()
            .create_color_group(gid, &[slots[0]], "Temp", TabGroupColor::Green)
            .expect("cg_close");
        assert!(shell.open_color_group_editor_for(gid, cg_close, Vec2::new(60.0, 60.0)));
        let _ = shell.handle_event(
            &AppEvent::Click {
                node: shell.color_group_editor_close_group_key(),
                pos: Vec2::new(80.0, 120.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!shell.has_open_color_group_editor());
        let g = shell.workspace().root().find_group(gid).expect("group");
        assert!(g.color_groups.is_empty());
        assert_eq!(g.slots.len(), 2);

        let cg_del = shell
            .workspace_mut()
            .create_color_group(gid, &[slots[1]], "Trash", TabGroupColor::Red)
            .expect("cg_del");
        assert!(shell.open_color_group_editor_for(gid, cg_del, Vec2::new(60.0, 60.0)));
        let _ = shell.handle_event(
            &AppEvent::Click {
                node: shell.color_group_editor_delete_group_key(),
                pos: Vec2::new(80.0, 120.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!shell.has_open_color_group_editor());
        let g = shell.workspace().root().find_group(gid).expect("group");
        assert!(g.color_groups.is_empty());
        assert_eq!(g.slots.len(), 1);
    }

    #[test]
    fn color_group_header_add_edit_buttons_and_right_click_new_group_open_editor() {
        let (mut shell, gid, slots) = make_shell_with_tabs(2);
        let mut delegate = TestDelegate::new();
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let group_key = shell.group_node_key(gid);

        let mut out = WorkspaceShellEventOutcome::default();
        shell.execute_context_action(
            ShellContextAction::AddToNewColorGroup {
                group_id: gid,
                slot_id: slots[0],
            },
            &mut delegate,
            &mut out,
        );
        assert!(shell.has_open_color_group_editor());
        let cg_id = shell
            .workspace()
            .root()
            .find_group(gid)
            .expect("group")
            .color_groups[0]
            .id;

        shell.color_group_editor = None;
        let add_node = workspace_color_group_add_node(group_key, cg_id.raw());
        let res = shell.handle_event(
            &AppEvent::Click {
                node: add_node,
                pos: Vec2::new(180.0, 60.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(res.handled);
        let member_count = shell
            .workspace()
            .root()
            .find_group(gid)
            .expect("group")
            .color_group_slot_ids(cg_id)
            .len();
        assert_eq!(member_count, 2);

        let edit_node = workspace_color_group_edit_node(group_key, cg_id.raw());
        let res = shell.handle_event(
            &AppEvent::Click {
                node: edit_node,
                pos: Vec2::new(200.0, 60.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(res.handled);
        assert!(shell.has_open_color_group_editor());
    }

    #[test]
    fn workspace_switcher_pill_and_three_state_hibernation_transitions_work_in_shell() {
        let (mut shell, _, _) = make_shell_with_tabs(2);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let default_id = shell.space_manager().default_space_id();

        let pill_key = shell.workspace_switcher_pill_key();
        let out = shell.handle_event(
            &AppEvent::Click {
                node: pill_key,
                pos: Vec2::new(40.0, 18.0),
                count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(out.handled);
        assert!(shell.is_workspace_spaces_flyout_open());

        let ws2_id = shell
            .space_manager_mut()
            .create_space_with_default_tab(
                "Review",
                WorkspaceSpaceIcon::Code,
                TabGroupColor::Teal,
                ContentId::new(888),
                &WorkspacePolicy::default(),
            )
            .expect("create space");
        assert_eq!(
            shell.space_hibernation_state(ws2_id),
            Some(WorkspaceHibernationState::ColdSnapshot)
        );

        let _ = shell.switch_space_in_place(ws2_id).expect("switch");
        assert_eq!(
            shell.space_hibernation_state(default_id),
            Some(WorkspaceHibernationState::WarmSuspended)
        );
        assert_eq!(
            shell.space_hibernation_state(ws2_id),
            Some(WorkspaceHibernationState::Active(
                shell.workspace().window_id()
            ))
        );
        let transitions = shell.drain_space_lifecycle_transitions();
        assert!(
            transitions.contains(&WorkspaceLifecycleTransition::Suspended {
                space_id: default_id,
                previous_window_id: shell.workspace().window_id(),
            })
        );
        assert!(
            transitions.contains(&WorkspaceLifecycleTransition::ColdHydrated {
                space_id: ws2_id,
                window_id: shell.workspace().window_id(),
            })
        );
    }

    #[test]
    fn build_tab_items_passes_through_widget_icon_with_fluent_icon_fallback() {
        struct IconDelegate;
        impl WorkspaceDelegate for IconDelegate {
            fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
                match content_id.raw() {
                    101 => WorkspaceTabMeta::new("WidgetIconOnly").with_widget_icon(
                        unbound_widgets::WidgetIcon::fluent(unbound_icons::FluentIcon::Documents),
                    ),
                    102 => WorkspaceTabMeta::new("FallbackIcon")
                        .with_icon(unbound_icons::FluentIcon::Terminal),
                    103 => WorkspaceTabMeta::new("WidgetIconWins")
                        .with_icon(unbound_icons::FluentIcon::Home)
                        .with_widget_icon(unbound_widgets::WidgetIcon::fluent(
                            unbound_icons::FluentIcon::Settings,
                        )),
                    _ => WorkspaceTabMeta::new("Plain"),
                }
            }

            fn render_content(
                &mut self,
                _content_id: ContentId,
                _ctx: &WorkspaceContentRenderContext,
                _ui: &mut ViewBuilder<'_>,
            ) {
            }
        }

        let (shell, gid, _) = make_shell_with_tabs(4);
        let group = shell.workspace().root().find_group(gid).expect("group");
        let items = shell.build_tab_items(group, &IconDelegate);
        assert_eq!(items.len(), 4);
        assert_eq!(
            items[0].icon,
            unbound_widgets::WidgetIcon::fluent(unbound_icons::FluentIcon::Documents)
        );
        assert_eq!(
            items[1].icon,
            unbound_widgets::WidgetIcon::fluent(unbound_icons::FluentIcon::Terminal)
        );
        assert_eq!(
            items[2].icon,
            unbound_widgets::WidgetIcon::fluent(unbound_icons::FluentIcon::Settings)
        );
        assert_eq!(items[3].icon, unbound_widgets::WidgetIcon::None);
    }

    #[test]
    fn build_tab_items_with_assets_resolves_external_texture_handle_to_gpu_slot() {
        let mut hub = crate::assets::AssetHub::new();
        let ready_handle = hub.upload_external_rgba8(16, 16, true, vec![255; 16 * 16 * 4]);
        let pending_handle = hub.upload_external_rgba8(16, 16, true, vec![128; 16 * 16 * 4]);
        hub.commit_external_texture_slot(ready_handle, Ok(77));

        struct ExternalIconDelegate {
            ready_raw: u64,
            pending_raw: u64,
        }
        impl WorkspaceDelegate for ExternalIconDelegate {
            fn tab_meta(&self, content_id: ContentId) -> WorkspaceTabMeta {
                match content_id.raw() {
                    101 => WorkspaceTabMeta::new("ReadySystemFolder").with_widget_icon(
                        unbound_widgets::WidgetIcon::external_texture(self.ready_raw),
                    ),
                    102 => WorkspaceTabMeta::new("PendingSystemFolder").with_widget_icon(
                        unbound_widgets::WidgetIcon::external_texture(self.pending_raw),
                    ),
                    103 => WorkspaceTabMeta::new("FluentColorFallback").with_widget_icon(
                        unbound_widgets::WidgetIcon::fluent_color(
                            unbound_icons::FluentColorIcon::Folder,
                        ),
                    ),
                    _ => WorkspaceTabMeta::new("Plain"),
                }
            }

            fn render_content(
                &mut self,
                _content_id: ContentId,
                _ctx: &WorkspaceContentRenderContext,
                _ui: &mut ViewBuilder<'_>,
            ) {
            }
        }

        let delegate = ExternalIconDelegate {
            ready_raw: ready_handle.0,
            pending_raw: pending_handle.0,
        };
        let (shell, gid, _) = make_shell_with_tabs(3);
        let group = shell.workspace().root().find_group(gid).expect("group");
        let items = shell.build_tab_items_with_assets(group, &delegate, Some(&hub));
        assert_eq!(items.len(), 3);
        assert_eq!(
            items[0].icon,
            unbound_widgets::WidgetIcon::external_texture(77),
            "Ready external texture handle must resolve to its GPU Bindless slot"
        );
        assert_eq!(
            items[1].icon,
            unbound_widgets::WidgetIcon::None,
            "Pending external texture handle must degrade to WidgetIcon::None"
        );
        assert_eq!(
            items[2].icon,
            unbound_widgets::WidgetIcon::fluent_color(unbound_icons::FluentColorIcon::Folder),
            "Non-external icons must pass through unchanged"
        );
    }

    #[test]
    fn pointer_state_tracks_tab_cards_close_buttons_and_clears_on_release_or_cancel() {
        let (mut shell, gid, slots) = make_shell_with_tabs(2);
        let mut delegate = TestDelegate::new();
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        let group_key = shell.group_node_key(gid);
        let card1 = workspace_tab_card_node(group_key, slots[1].raw());
        let close1 = workspace_tab_close_node(group_key, slots[1].raw());
        let add_btn = workspace_tab_add_node(group_key);

        let out = shell.handle_event(
            &AppEvent::PointerMove {
                pos: Vec2::new(180.0, 20.0),
                hovered: Some(card1),
            },
            &mut ctx,
            &mut delegate,
        );
        assert_eq!(shell.hovered_tab_strip_node, Some(card1));
        assert!(out.dirty.contains(DirtyFlags::PAINT));

        let out = shell.handle_event(
            &AppEvent::PointerDown {
                pos: Vec2::new(180.0, 20.0),
                target: Some(card1),
                button: PointerButton::Left,
                click_count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert_eq!(shell.pressed_tab_strip_node, Some(card1));
        assert!(shell.tab_drag.is_some());
        assert!(out.dirty.contains(DirtyFlags::PAINT));

        let out = shell.handle_event(
            &AppEvent::PointerUp {
                pos: Vec2::new(180.0, 20.0),
                target: Some(card1),
                button: PointerButton::Left,
            },
            &mut ctx,
            &mut delegate,
        );
        assert_eq!(shell.pressed_tab_strip_node, None);
        assert!(out.dirty.contains(DirtyFlags::PAINT));

        let _ = shell.handle_event(
            &AppEvent::PointerMove {
                pos: Vec2::new(220.0, 20.0),
                hovered: Some(close1),
            },
            &mut ctx,
            &mut delegate,
        );
        assert_eq!(shell.hovered_tab_strip_node, Some(close1));
        assert_eq!(shell.hovered_close_slot(), Some((gid, slots[1])));

        let out = shell.handle_event(
            &AppEvent::PointerDown {
                pos: Vec2::new(220.0, 20.0),
                target: Some(close1),
                button: PointerButton::Left,
                click_count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert_eq!(shell.pressed_tab_strip_node, Some(close1));
        assert!(shell.tab_drag.is_none());
        assert!(out.dirty.contains(DirtyFlags::PAINT));

        let out = shell.handle_event(&AppEvent::WindowFocused(false), &mut ctx, &mut delegate);
        assert_eq!(shell.hovered_tab_strip_node, None);
        assert_eq!(shell.pressed_tab_strip_node, None);
        assert_eq!(shell.hovered_close_slot(), None);
        assert!(out.dirty.contains(DirtyFlags::PAINT));

        let _ = shell.handle_event(
            &AppEvent::PointerMove {
                pos: Vec2::new(300.0, 20.0),
                hovered: Some(add_btn),
            },
            &mut ctx,
            &mut delegate,
        );
        let _ = shell.handle_event(
            &AppEvent::PointerDown {
                pos: Vec2::new(300.0, 20.0),
                target: Some(add_btn),
                button: PointerButton::Left,
                click_count: 1,
            },
            &mut ctx,
            &mut delegate,
        );
        assert_eq!(shell.hovered_tab_strip_node, Some(add_btn));
        assert_eq!(shell.pressed_tab_strip_node, Some(add_btn));
        let _ = shell.handle_event(
            &AppEvent::DragEnd {
                node: add_btn,
                pos: Vec2::new(300.0, 20.0),
                button: PointerButton::Left,
            },
            &mut ctx,
            &mut delegate,
        );
        assert_eq!(shell.pressed_tab_strip_node, None);
    }

    #[test]
    fn workspace_shell_auto_reveals_active_tab_on_overflow_and_preserves_manual_scroll() {
        use crate::{AppRuntime, Application};

        #[derive(Default)]
        struct DriveState {
            activate: Option<(WorkspaceNodeId, SlotId)>,
            manual_scroll: Option<(WorkspaceNodeId, f32)>,
        }

        struct AutoRevealHostApp {
            shell: WorkspaceWindowShell,
            delegate: TestDelegate,
        }

        impl Application for AutoRevealHostApp {
            type State = DriveState;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                DriveState::default()
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                let out = self.shell.handle_event(&event, ctx, &mut self.delegate);
                EventOutcome::new(out.dirty)
            }
            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                if let Some((gid, sid)) = state.activate {
                    let _ = self.shell.workspace_mut().activate_tab(gid, sid);
                }
                if let Some((gid, scroll)) = state.manual_scroll {
                    self.shell.tab_scroll_offsets.insert(gid, scroll);
                }
                self.shell.render(ui, &mut self.delegate);
            }
        }

        let mut ws = Workspace::new(
            WorkspaceWindowId::new(1),
            true,
            ContentId::new(1),
            WorkspacePolicy::default(),
        );
        let gid = ws.focused_group_id();
        let mut slots = vec![ws.root().find_group(gid).unwrap().slots[0].id];
        for id in 2..=16 {
            let sid = ws.add_tab(gid, ContentId::new(id), false).unwrap();
            slots.push(sid);
        }

        let cfg = WorkspaceShellConfig {
            enable_shell_fusion: true,
            allow_add_tab: true,
            show_add_dropdown: true,
            ..Default::default()
        };
        let shell = WorkspaceWindowShell::new(ws, cfg);
        let mut rt = AppRuntime::new(
            AutoRevealHostApp {
                shell,
                delegate: TestDelegate::new(),
            },
            Vec2::new(1440.0, 900.0),
        );

        let assert_active_tab_in_semantics = |rt: &AppRuntime<AutoRevealHostApp>, label: &str| {
            let found = rt
                .semantics()
                .iter()
                .any(|(_, n)| n.role == Role::Tab && n.selected && n.label == label);
            assert!(found, "激活标签 `{label}` 必须在语义树中可见且带选中态");
        };

        rt.invalidate();
        let _ = rt.frame(0.016);
        let layout_end = rt.app().shell.last_fused_layout().expect("fused layout");
        assert!(layout_end.tab_strip.is_overflowing);
        assert!(rt.app().shell.tab_scroll_offset(gid) > 0.0);
        assert!(layout_end.tab_strip.tab_rects[15].size.x >= 99.0);
        assert_active_tab_in_semantics(&rt, "Tab 16");

        rt.state_mut().activate = Some((gid, slots[0]));
        rt.state_mut().manual_scroll = None;
        rt.invalidate();
        let _ = rt.frame(0.016);
        assert_eq!(rt.app().shell.tab_scroll_offset(gid), 0.0);
        let layout_start = rt.app().shell.last_fused_layout().expect("fused layout");
        assert!(layout_start.tab_strip.tab_rects[0].size.x >= 99.0);
        assert_active_tab_in_semantics(&rt, "Tab 1");

        rt.state_mut().activate = None;
        rt.state_mut().manual_scroll = Some((gid, 120.0));
        rt.invalidate();
        let _ = rt.frame(0.016);
        assert!((rt.app().shell.tab_scroll_offset(gid) - 120.0).abs() < 0.5);

        rt.state_mut().activate = Some((gid, slots[12]));
        rt.state_mut().manual_scroll = None;
        rt.invalidate();
        let _ = rt.frame(0.016);
        let layout_mid = rt.app().shell.last_fused_layout().expect("fused layout");
        assert!(layout_mid.tab_strip.tab_rects[12].size.x >= 99.0);
        assert_active_tab_in_semantics(&rt, "Tab 13");
    }

    #[test]
    fn tab_actions_flyout_space_without_arrow_does_not_collapse_or_swallow() {
        use unbound_widgets::TabFlyoutSection;

        let (mut shell, _gid, _slots) = make_shell_with_tabs(3);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));

        shell.open_tab_actions_flyout();
        assert!(shell.tab_actions_flyout_state().open);
        assert_eq!(shell.tab_actions_flyout_state().highlighted_row, None);
        let space_out = shell.handle_event(
            &AppEvent::Key {
                key: AppKey::Space,
                pressed: true,
                modifiers: Modifiers::default(),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(!space_out.handled);
        assert!(
            !shell
                .tab_actions_flyout_state()
                .is_section_collapsed(TabFlyoutSection::OpenTabs)
        );

        let down_out = shell.handle_event(
            &AppEvent::Key {
                key: AppKey::Down,
                pressed: true,
                modifiers: Modifiers::default(),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(down_out.handled);
        assert_eq!(shell.tab_actions_flyout_state().highlighted_row, Some(0));
        let toggle_out = shell.handle_event(
            &AppEvent::Key {
                key: AppKey::Space,
                pressed: true,
                modifiers: Modifiers::default(),
            },
            &mut ctx,
            &mut delegate,
        );
        assert!(toggle_out.handled);
        assert!(
            shell
                .tab_actions_flyout_state()
                .is_section_collapsed(TabFlyoutSection::OpenTabs)
        );
    }

    #[test]
    fn same_group_tab_reorder_animates_and_settles_on_tick() {
        let (mut shell, gid, slots) = make_shell_with_tabs(3);
        let mut delegate = FlyoutTestDelegate::new(false);
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));

        let items_initial = vec![
            WorkspaceTabVisualItem::new(slots[0].0, "Tab 1"),
            WorkspaceTabVisualItem::new(slots[1].0, "Tab 2"),
            WorkspaceTabVisualItem::new(slots[2].0, "Tab 3"),
        ];
        let rects = vec![
            Rect::new(0.0, 0.0, 140.0, 36.0),
            Rect::new(140.0, 0.0, 140.0, 36.0),
            Rect::new(280.0, 0.0, 140.0, 36.0),
        ];
        let initial_offsets = shell.sync_group_tab_reorder_offsets(
            gid,
            &items_initial,
            &rects,
            0.0,
            0.0,
            TabStripMotionMode::Fused,
        );
        assert!(initial_offsets.is_empty());
        assert!(!shell.is_tab_reorder_animating());

        let items_reordered = vec![
            WorkspaceTabVisualItem::new(slots[0].0, "Tab 1"),
            WorkspaceTabVisualItem::new(slots[2].0, "Tab 3"),
            WorkspaceTabVisualItem::new(slots[1].0, "Tab 2"),
        ];
        let offsets = shell.sync_group_tab_reorder_offsets(
            gid,
            &items_reordered,
            &rects,
            0.0,
            0.0,
            TabStripMotionMode::Fused,
        );
        assert_eq!(offsets.len(), 3);
        assert!((offsets[0]).abs() < 0.01);
        assert!((offsets[1] - 140.0).abs() < 0.01);
        assert!((offsets[2] + 140.0).abs() < 0.01);
        assert!(shell.is_tab_reorder_animating());

        let tick_out =
            shell.handle_event(&AppEvent::Tick { dt: 1.0 / 60.0 }, &mut ctx, &mut delegate);
        assert!(tick_out.dirty.contains(DirtyFlags::PAINT));

        for _ in 0..120 {
            let _ = shell.handle_event(&AppEvent::Tick { dt: 1.0 / 60.0 }, &mut ctx, &mut delegate);
        }
        assert!(!shell.is_tab_reorder_animating());

        let idle_tick =
            shell.handle_event(&AppEvent::Tick { dt: 1.0 / 60.0 }, &mut ctx, &mut delegate);
        assert!(!idle_tick.dirty.contains(DirtyFlags::PAINT));
    }
}
