//! 标准控件库：所有组件共同遵循的语义词汇表。
//!
//! 本 crate 位于引擎能力层与应用程序层之间。它负责*控件*语义——纯描述符、
//! 派生自输入路由器的视觉状态与场景发射——但不涉及窗口管理、布局求解或应用状态。
//!
//! 本 crate 中的所有控件均遵守三条原则：
//!
//! 1. **禁止交互布尔标志。** 控件绝不存储“我是否悬停”。[`ControlState::resolve`]
//!    每帧从 [`unbound_input::Router`] 派生交互阶段，因此指针在捕获状态下离开控件时仍保持*按下*。
//! 2. **无闭包、无类型擦除。** 控件是纯数据结构体加纯函数，将 `(descriptor, state)`
//!    转换为图元、命中区域与语义节点。
//! 3. **颜色皆为令牌，绝非字面量。** 控件仅引用 [`unbound_theme::Token`] 槽位；
//!    具体颜色由主题决定。因此切换主题绝不会重新上传任何图元。
//!
//! [`app-guest`](../../app_guest) 仍仅依赖 [`unbound_abi`]，因此客体应用无需引入引擎即可宿主这些控件。

// 基础设施模块：场景差分、图元打包辅助工具与默认标题栏描述符。它们没有独立的
// `emit_*` 发射器，不属于业务组件，因此不纳入展示目录。
pub mod avoidance;
pub mod canonical;
pub mod catalog;
pub mod column_header_bar;
pub mod dag_table;
pub mod diff;
pub mod docking_overlay;
pub mod drag_hud;
pub mod draw_list;
pub mod ergonomics;
pub mod guidance;
pub mod i18n;
pub mod icon_renderer;
pub mod inline_badge_strip;
pub mod input_dropdown;
pub mod inventory;
pub mod layer_contract;
pub mod layout_transition;
pub mod marquee;
pub mod notice;
pub mod path_picker;
pub mod primitive;
pub mod procedural_grid;
pub mod reorder;
pub mod search_box;
pub mod selection_indicator;
pub mod shell;
pub mod shell_chrome_tabs;
pub mod shortcut_hint_popover;
#[cfg(feature = "parity-fixtures")]
pub mod slot_fixture;
pub mod snapshot;
pub mod soft_wrap;
pub mod splitter_bar;
pub mod surface_chrome;
pub mod surface_fill;
pub mod tab_actions_flyout;
pub mod tab_hover_preview;
pub mod tab_strip_actions;
pub mod tiling;
pub mod title_bar;
pub mod title_bar_actions;
pub mod tree_search_filter;
pub mod update_banner;
pub mod update_status_badge;
pub mod vertical_tab_strip;
pub mod workspace_chrome;
pub mod workspace_spaces_flyout;

pub use layout_transition::{
    ReorderSuppressionSignal, ReorderSuppressionTracker, WidgetLayoutTransition,
    WidgetLayoutTransitionSnapshot, stable_layout_item_key, stable_layout_item_key_u64,
    stable_layout_item_keys_from_labels, stable_layout_row_keys_from_cells,
    to_container_local_rect,
};

pub use selection_indicator::{
    SELECTION_INDICATOR_HEIGHT, SELECTION_INDICATOR_INSET_X, SELECTION_INDICATOR_MIN_HEIGHT,
    SELECTION_INDICATOR_MIN_TEXT_INSET, SELECTION_INDICATOR_OPACITY_DISABLED,
    SELECTION_INDICATOR_OPACITY_HIDDEN, SELECTION_INDICATOR_OPACITY_VISIBLE,
    SELECTION_INDICATOR_PRESSED_HEIGHT, SELECTION_INDICATOR_RADIUS,
    SELECTION_INDICATOR_VERTICAL_MARGIN, SELECTION_INDICATOR_WIDTH, SelectionIndicatorState,
    push_selection_indicator, push_selection_indicator_at, selection_indicator_height,
    selection_indicator_primitive, selection_indicator_primitive_at, selection_indicator_rect,
    selection_indicator_rect_at,
};

pub use snapshot::{
    DEFAULT_FEATHER_EXTENT_DP, DEFAULT_MAX_MULTI_SELECT_SAMPLES, DEFAULT_SNAPSHOT_ENVELOPE_SIZE,
    DragSnapshotComposite, DragSnapshotCompositeConfig, DragSnapshotLayerStyle,
    ElementPrimitiveSnapshot, compose_drag_snapshot,
};

#[cfg(feature = "parity-fixtures")]
pub use slot_fixture::{
    AnnotatedScrollBarFixtureOutput, AppBarButtonFixtureOutput, AppBarToggleButtonFixtureOutput,
    CANONICAL_APP_BAR_BUTTON_GLYPH, CANONICAL_APP_BAR_BUTTON_HEIGHT,
    CANONICAL_APP_BAR_BUTTON_LABEL, CANONICAL_APP_BAR_BUTTON_WIDTH,
    CANONICAL_APP_BAR_TOGGLE_BUTTON_GLYPH, CANONICAL_APP_BAR_TOGGLE_BUTTON_HEIGHT,
    CANONICAL_APP_BAR_TOGGLE_BUTTON_LABEL, CANONICAL_APP_BAR_TOGGLE_BUTTON_WIDTH,
    CANONICAL_COMMAND_ITEMS, CANONICAL_COMMAND_MORE_GLYPH, CANONICAL_EXPANDER_BODY,
    CANONICAL_EXPANDER_CHEVRON_DOWN, CANONICAL_EXPANDER_CHEVRON_UP,
    CANONICAL_EXPANDER_CONTENT_HEIGHT, CANONICAL_EXPANDER_HEADER, CANONICAL_EXPANDER_HEADER_HEIGHT,
    CANONICAL_EXPANDER_WIDTH, CANONICAL_FLIP_PAGES, CANONICAL_FLYOUT_HEIGHT, CANONICAL_FLYOUT_TEXT,
    CANONICAL_FLYOUT_WIDTH, CANONICAL_FONT_ICON_FONT_SIZE, CANONICAL_FONT_ICON_GLYPH,
    CANONICAL_FONT_ICON_SIZE, CANONICAL_GRID_ITEMS, CANONICAL_IMAGE_SIZE,
    CANONICAL_INFOBAR_CLOSE_GLYPH, CANONICAL_INFOBAR_HEIGHT, CANONICAL_INFOBAR_ICON_GLYPH,
    CANONICAL_INFOBAR_MESSAGE, CANONICAL_INFOBAR_TITLE, CANONICAL_INFOBAR_WIDTH,
    CANONICAL_LIST_ITEMS, CANONICAL_MENU_FLYOUT_ITEM_HEIGHT, CANONICAL_MENU_FLYOUT_ITEMS,
    CANONICAL_MENU_FLYOUT_WIDTH, CANONICAL_MENU_ITEMS, CANONICAL_PATH_ITEMS,
    CANONICAL_PATH_SEPARATOR, CANONICAL_PERSON_PICTURE_INITIALS, CANONICAL_PERSON_PICTURE_SIZE,
    CANONICAL_PIP_SIZE_NORMAL, CANONICAL_PIP_SIZE_SELECTED, CANONICAL_PIP_SPACING,
    CANONICAL_PIPS_COUNT, CANONICAL_PIPS_SELECTED_INDEX, CANONICAL_PIVOT_CONTENT,
    CANONICAL_PIVOT_HEADER_HEIGHT, CANONICAL_PIVOT_HEIGHT, CANONICAL_PIVOT_ITEMS,
    CANONICAL_PIVOT_WIDTH, CANONICAL_REFRESH_TEXT, CANONICAL_ROW_ITEMS, CANONICAL_SEGMENTED_ITEMS,
    CANONICAL_SPLIT_VIEW_CONTENT_TEXT, CANONICAL_SPLIT_VIEW_HEIGHT, CANONICAL_SPLIT_VIEW_PANE_TEXT,
    CANONICAL_SPLIT_VIEW_PANE_WIDTH, CANONICAL_SPLIT_VIEW_WIDTH, CANONICAL_TAB_CLOSE_GLYPH,
    CANONICAL_TAB_CONTENT, CANONICAL_TAB_ITEMS, CANONICAL_TIME_COLUMNS,
    CANONICAL_TIME_PICKER_HEIGHT, CANONICAL_TIME_PICKER_WIDTH, CANONICAL_TITLE_BAR_SUBTITLE,
    CANONICAL_TITLE_BAR_TITLE, CANONICAL_TREE_CHILD, CANONICAL_TREE_ROOT, CommandBarFixtureOutput,
    ExpanderFixtureOutput, FixtureState, FlipViewFixtureOutput, FlyoutFixtureOutput,
    FontIconFixtureOutput, GridFixtureOutput, ImageFixtureOutput, InfoBarFixtureOutput,
    ListRowsFixtureOutput, MenuBarFixtureOutput, MenuFlyoutFixtureOutput, PathFixtureOutput,
    PersonPictureFixtureOutput, PipsPagerFixtureOutput, PivotFixtureOutput, RefreshFixtureOutput,
    STANDARD_FLIP_HEIGHT, STANDARD_FLIP_WIDTH, STANDARD_FONT_SIZE, STANDARD_GRID_CELL_RADIUS,
    STANDARD_GRID_HEIGHT, STANDARD_GRID_WIDTH, STANDARD_LIST_ITEM_HEIGHT, STANDARD_PILL_HEIGHT,
    STANDARD_PILL_RADIUS, STANDARD_PILL_WIDTH, STANDARD_REFRESH_HEIGHT,
    STANDARD_REFRESH_INDICATOR_SIZE, STANDARD_REFRESH_WIDTH, STANDARD_SCROLL_BAR_HEIGHT,
    STANDARD_SCROLL_BAR_TRACK_WIDTH, STANDARD_SCROLL_BAR_WIDTH, STANDARD_STACK_SPACING,
    STANDARD_TREE_INDENT, STANDARD_TREE_ITEM_HEIGHT, SplitViewFixtureOutput, TabViewFixtureOutput,
    TextRowsFixtureOutput, TimePickerFixtureOutput, TitleBarFixtureOutput, TreeFixtureOutput,
    apply_recursive_disabled_propagation, emit_canonical_annotated_scroll_bar_fixture,
    emit_canonical_app_bar_button_fixture, emit_canonical_app_bar_toggle_button_fixture,
    emit_canonical_command_bar_fixture, emit_canonical_expander_fixture,
    emit_canonical_flip_view_fixture, emit_canonical_flyout_fixture,
    emit_canonical_font_icon_fixture, emit_canonical_grid_fixture, emit_canonical_image_fixture,
    emit_canonical_info_bar_fixture, emit_canonical_list_rows_fixture,
    emit_canonical_menu_bar_fixture, emit_canonical_menu_flyout_fixture,
    emit_canonical_path_fixture, emit_canonical_person_picture_fixture,
    emit_canonical_pips_pager_fixture, emit_canonical_pivot_fixture,
    emit_canonical_refresh_fixture, emit_canonical_segmented_fixture,
    emit_canonical_split_view_fixture, emit_canonical_tab_view_fixture,
    emit_canonical_text_rows_fixture, emit_canonical_time_picker_fixture,
    emit_canonical_title_bar_fixture, emit_canonical_tree_fixture, remap_token_to_disabled,
};

/// WinUI 3 控件禁用态统一不透明度（`0.36`）。
pub const WINUI_DISABLED_OPACITY: f32 = 0.36;

pub use unbound_math::RectAnchor;

pub use avoidance::{
    AvoidanceDirection, AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig,
    AvoidancePlacementState, AvoidanceRectAnimator, AvoidanceRole, AvoidanceShrinkAxes,
    AvoidanceSolution, AvoidanceSolvedItem, DEFAULT_AVOIDANCE_ANIMATION_SPEED,
    DEFAULT_AVOIDANCE_DIRECTIONS, DEFAULT_AVOIDANCE_GAP, DragBarrierPolicy, DragConstraintResult,
    ExclusionZone, LayeredAvoidanceSolver, MAX_DEGRADED_VARIANTS,
    OverflowPolicy as AvoidanceOverflowPolicy, solve_drag_constraint,
};
pub use avoidance::{
    DEFAULT_DRAWER_SIDE_HYSTERESIS_HALF_WIDTH, DEFAULT_EDGE_SNAP_THRESHOLD,
    DRAGGING_AVOIDANCE_PRIORITY, DrawerExpandSide, EdgeAnchor, EdgeAnchoredOffset,
    FloatingRailDrawerGeometry, FloatingRailDrawerLayout, build_draggable_avoidance_item,
};
pub use column_header_bar::{
    COLUMN_DEFAULT_MAX_WIDTH, COLUMN_DEFAULT_MIN_WIDTH, COLUMN_DIVIDER_WIDTH,
    COLUMN_FILTER_BUTTON_WIDTH, COLUMN_HEADER_BAR_HEIGHT, COLUMN_RESIZE_HANDLE_WIDTH,
    ColumnHeaderAlign, ColumnHeaderBarDesc, ColumnHeaderBarLayout, ColumnHeaderBarState,
    ColumnHeaderCellLayout, ColumnHeaderEvent, ColumnHeaderHitKind, ColumnHeaderSpec,
    ColumnResizeDrag, column_header_sub_node, compute_column_header_layout, emit_column_header_bar,
    emit_column_header_bar_chrome, emit_column_header_bar_text_layer,
};
pub use dag_table::{
    DAG_LANE_COLUMN_AUTO_MAX_WIDTH, DAG_LANE_COLUMN_MIN_WIDTH, DAG_LANE_COLUMN_PADDING_X,
    DAG_LANE_PITCH_BALANCED, DAG_LANE_PITCH_COMPACT, DAG_NODE_RADIUS_STANDARD,
    DAG_ROW_CHROME_PRIMITIVE_COUNT, DAG_ROW_HEIGHT_BALANCED, DAG_ROW_HEIGHT_COMPACT,
    DAG_STROKE_WIDTH_HIGH_CONTRAST, DAG_STROKE_WIDTH_STANDARD, DagPassthroughScratch,
    DagTableDensity, DagTableDesc, DagTableEvent, DagTableRow, DagTableState, MergedPassThroughRun,
    RowEmphasis, SelectionMode as DagSelectionMode, SelectionModifiers, dag_lane_resize_node,
    dag_row_node, emit_dag_table, merge_passthrough_runs, merge_passthrough_runs_into,
    recommended_lane_column_width,
};
pub use drag_hud::{
    DRAG_COMPOSITE_CURSOR_OFFSET, DRAG_COMPOSITE_HUD_GAP_DP, DRAG_COMPOSITE_HUD_MAX_GAP_DP,
    DRAG_COMPOSITE_HUD_MIN_GAP_DP, DRAG_COMPOSITE_SHADOW_PAD_DP, DRAG_COUNT_BADGE_GAP_DP,
    DRAG_COUNT_BADGE_HEIGHT_DP, DRAG_COUNT_BADGE_MAX_DISPLAY, DRAG_COUNT_BADGE_MIN_WIDTH_DP,
    DRAG_HUD_BORDER_WIDTH, DRAG_HUD_CORNER_RADIUS, DRAG_HUD_CURSOR_OFFSET, DRAG_HUD_MAX_WIDTH,
    DRAG_HUD_MIN_WIDTH, DRAG_HUD_SINGLE_LINE_HEIGHT, DRAG_HUD_THREE_LINE_HEIGHT,
    DRAG_HUD_TWO_LINE_HEIGHT, DragCompositeLayout, DragCompositeLayoutConfig, DragCompositePreview,
    DragCompositeQuadrant, DragCompositeWidget, DragCountBadgeLayout, DragFeedbackHudLayout,
    DragFeedbackHudSpec, DragFeedbackHudWidget, DragHudLabels, DragHudPlacement, DragHudTokens,
    DragHudTone, DragPreviewSource, ExternalDropHint, build_drag_hud_layout,
    build_drag_hud_layout_with_labels, emit_drag_composite,
    emit_drag_composite_with_surface_override, emit_drag_feedback_hud,
    emit_drag_feedback_hud_with_surface_override, emit_drag_feedback_hud_with_text,
    format_drag_count_badge, position_drag_hud_rect,
};
pub use draw_list::{
    CanvasTileDraw, CanvasTileLayerDesc, CanvasTileTexture, Draw2dColor, Draw2dCommand,
    Draw2dListDesc, emit_canvas_tile_layer, emit_canvas_tile_layer_in_layer, emit_draw_list,
    emit_draw_list_in_layer, emit_draw_list_in_layer_with_text, emit_draw_list_with_text,
    triangulate_polygon,
};
pub use font_icon::{FontIconDesc, emit_font_icon, emit_font_icon_with_shaper};
pub use icon_renderer::{
    IconDrawCommand, IconEmitContext, IconMotionBinding, SymbolShaper, SystemIconExtractor,
    emit_animated_icon_source, emit_icon_source, emit_icon_source_with_shaper,
    snap_icon_rect_to_physical_pixels,
};
pub use inline_badge_strip::{
    INLINE_BADGE_DEFAULT_GAP, INLINE_BADGE_DEFAULT_MAX_COLUMN_RATIO,
    INLINE_BADGE_DEFAULT_MAX_WIDTH, INLINE_BADGE_DOT_GAP, INLINE_BADGE_DOT_SIZE,
    INLINE_BADGE_HEIGHT, INLINE_BADGE_HORIZONTAL_PADDING, INLINE_BADGE_OVERFLOW_HIT_MASK,
    InlineBadgeItem, InlineBadgeOverflow, InlineBadgePlaced, InlineBadgeStripDesc,
    InlineBadgeStripLayout, emit_inline_badge_strip, inline_badge_overflow_node,
    measure_inline_badge_strip,
};
pub use primitive::{
    OutlineWidthRole, OutsetOutlineSpec, concentric_outset_radii, concentric_outset_radius,
    outset_outline_from_theme, outset_outline_radii_from_theme, outset_outline_radii_with_metrics,
    outset_outline_with_metrics, resolve_concentric_outset_radii, resolve_concentric_outset_radius,
};
pub use reorder::{
    DEFAULT_GROUP_FALLBACK_TITLE, DragFinish, DragPhase, DragUpdate, DropPlacement,
    ITEM_KEY_PREFIX, LinearDropPosition, LinearOrderNode, LinearOrderOverlay,
    LinearReconcileResult, LinearReconciledNode, MAX_USER_NODES_PER_CONTAINER,
    NAV_MAX_USER_GROUP_DEPTH, PersistedReorderLayout, REORDER_AUTO_SCROLL_EDGE_DP,
    REORDER_AUTO_SCROLL_MAX_SPEED_DP_PER_SEC, REORDER_DRAG_THRESHOLD_DP, REORDER_DROP_AFTER_RATIO,
    REORDER_DROP_BEFORE_RATIO, REORDER_INSERTION_LINE_THICKNESS_DP, ReconcileResult,
    ReconciledNode, ReorderAutoScrollConfig, ReorderAxis, ReorderDragSession, ReorderDropTarget,
    ReorderLayoutOverlay, ReorderMenuAction, ReorderMenuEntry, ReorderMenuLabels,
    ReorderMenuTargetKind, ReorderMoveDirection, ReorderNode, SETTINGS_MAX_USER_GROUP_DEPTH,
    SanitizeConfig, SourceItem, USER_GROUP_PREFIX, USER_SEPARATOR_PREFIX, UserGroupKind,
    UserNodeIdAllocator, build_reorder_context_menu, compute_drop_placement,
    compute_drop_placement_in_rect, compute_edge_auto_scroll_delta,
    compute_edge_auto_scroll_velocity, derive_disambiguated_keys, derive_item_key,
    format_user_group_id, format_user_separator_id, is_user_group_id, is_user_node_id,
    is_user_separator_id, isolate_business_key, parse_user_group_seq, parse_user_separator_seq,
    reconcile_hierarchical, reconcile_linear, sanitize_linear_overlay, sanitize_reorder_overlay,
    sanitize_title,
};
pub use shell::{
    AppBrandBadgeDesc, FeatureCardDesc, HeroBackdropDesc, ICON_BADGE_SIZE, IconButtonDesc,
    ShellIconDesc, WidgetIcon, emit_brand_badge, emit_feature_card, emit_hero_backdrop,
    emit_icon_button, icon_badge_rect, push_icon_badge_command, push_widget_icon_command,
    push_widget_icon_command_with_opacity,
};
pub use shell_chrome_tabs::{
    SHELL_CHROME_ACTIVE_FONT_WEIGHT, SHELL_CHROME_CLOSE_GLYPH_SIZE, SHELL_CHROME_CLOSE_HIT_SIZE,
    SHELL_CHROME_CLOSE_RADIUS, SHELL_CHROME_COMPACT_MIN_TOP_INSET, SHELL_CHROME_CORNER_RADIUS,
    SHELL_CHROME_DIVIDER_HEIGHT, SHELL_CHROME_DIVIDER_WIDTH, SHELL_CHROME_FONT_SIZE,
    SHELL_CHROME_ICON_LABEL_GAP, SHELL_CHROME_ICON_LEFT_INSET, SHELL_CHROME_ICON_SIZE,
    SHELL_CHROME_INACTIVE_FONT_WEIGHT, SHELL_CHROME_INACTIVE_RADIUS, SHELL_CHROME_ITEM_HEIGHT,
    SHELL_CHROME_LEFT_INSET, SHELL_CHROME_TOP_INSET, ShellChromeTabTokens,
    emit_shell_chrome_close_button_primitives, emit_shell_chrome_close_glyph,
    emit_shell_chrome_concave_flares, emit_shell_chrome_tab_card_surface,
    emit_shell_chrome_tab_divider, shell_chrome_attached_top_inset, shell_chrome_card_fill,
    shell_chrome_card_radii, shell_chrome_text_style,
};
pub use surface_chrome::{
    OverlayElevationTier, ResolvedSurfaceChrome, SurfaceChrome, SurfaceContext, SurfaceOverride,
    SurfaceRecipe, SurfaceRole, SurfaceStyle,
};
pub use surface_fill::{
    CheckerboardDesc, GradientDirection, GradientSurfaceDesc, checkerboard_cell_parity,
    emit_checkerboard, emit_gradient_surface,
};
pub use tab_actions_flyout::{
    CrossSpaceJumpRequest, ExternalSpaceTabEntry, OpenTabFlyoutEntry, RecentlyClosedFlyoutEntry,
    TAB_ACTIONS_FLYOUT_BLUR, TAB_ACTIONS_FLYOUT_PADDING, TAB_ACTIONS_FLYOUT_RADIUS,
    TAB_ACTIONS_FLYOUT_WIDTH, TAB_ACTIONS_RESULT_ROW_HEIGHT, TAB_ACTIONS_ROW_HEIGHT,
    TAB_ACTIONS_SEARCH_HEIGHT, TAB_ACTIONS_SECTION_HEADER_HEIGHT, TabActionsFlyoutGeometry,
    TabActionsFlyoutState, TabActionsFlyoutWidget, TabActionsTopAction, TabFlyoutRow,
    TabFlyoutRowKind, collect_recently_closed_entries, flyout_search_box_desc,
    tab_actions_flyout_action_node, tab_actions_flyout_item_node, tab_actions_flyout_overlay_node,
    tab_actions_flyout_scroll_node, tab_actions_flyout_search_node,
};
pub use tab_hover_preview::{
    HoverPreviewPhase, HoverPreviewSession, HoverPreviewSessionConfig, HoverPreviewStepInput,
    HoverPreviewTarget, HoverPreviewTransition, TAB_HOVER_PREVIEW_BRIDGE_GRACE_MS,
    TAB_HOVER_PREVIEW_DELAY_MS, TAB_HOVER_PREVIEW_WARMUP_MS, TAB_PREVIEW_CARD_PADDING,
    TAB_PREVIEW_CARD_RADIUS, TAB_PREVIEW_CARD_SHADOW, TAB_PREVIEW_CARD_WIDTH,
    TabHoverPreviewCardDesc, TabHoverPreviewCardLayout, TabPreviewHostMode, TabPreviewMedia,
    TabPreviewTier, emit_tab_hover_preview_card,
};
pub use tab_strip_actions::{
    TAB_STRIP_ACTION_BUTTON_HEIGHT, TAB_STRIP_ACTION_BUTTON_WIDTH, TAB_STRIP_ACTION_DIVIDER_GAP,
    TAB_STRIP_ACTION_DIVIDER_H, TAB_STRIP_ACTION_DIVIDER_W, TAB_STRIP_ACTION_GAP,
    TAB_STRIP_ACTION_RADIUS, TabStripAction, TabStripActionButtonSpec,
    emit_tab_strip_action_button, emit_tab_strip_divider,
};
pub use tiling::{
    MAX_TILING_INSTANCES, TiledImageDesc, TilingBasis, TilingMode, TilingRange,
    compute_tiling_range, emit_tiled_image,
};
pub use title_bar::{
    TITLE_BAR_CAPTION_WIDTH, TITLE_BAR_CLOSE_ID, TITLE_BAR_DRAG_ID, TITLE_BAR_FUSED_HEIGHT,
    TITLE_BAR_HEIGHT, TITLE_BAR_MAXIMIZE_ID, TITLE_BAR_MIN_DRAG_WIDTH, TITLE_BAR_MINIMIZE_ID,
    TitleBarBackdropMode, TitleBarChrome, TitleBarDesc, TitleBarHeight, WindowCaptionButton,
    WindowCaptionButtonControlStates, WindowCaptionButtonEntry, WindowCaptionButtons,
    WindowCaptionButtonsLayout, WindowCaptionButtonsOutput, WindowCaptionFrameHitContract,
    WindowCaptionKind, WindowCaptionLabels, emit_window_caption_buttons,
};
pub use title_bar_actions::{
    TITLE_BAR_ACTION_ALWAYS_ON_TOP, TITLE_BAR_ACTION_BUTTON_SIZE, TITLE_BAR_ACTION_GAP,
    TITLE_BAR_ACTION_LANGUAGE, TITLE_BAR_ACTION_THEME_MODE, TITLE_BAR_ACTION_UPDATE,
    TITLE_BAR_CTX_ID_OPEN_OVERFLOW, TITLE_BAR_CTX_ID_RESET_DEFAULTS,
    TITLE_BAR_CTX_ID_TOGGLE_PIN_PREFIX, TITLE_BAR_CTX_ID_TRIGGER_PREFIX,
    TITLE_BAR_LANGUAGE_ITEM_HEIGHT, TITLE_BAR_LANGUAGE_PADDING_Y, TITLE_BAR_OVERFLOW_HEADER_HEIGHT,
    TITLE_BAR_OVERFLOW_ICON_SIZE, TITLE_BAR_OVERFLOW_PADDING, TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE,
    TITLE_BAR_OVERFLOW_POPOVER_WIDTH, TITLE_BAR_OVERFLOW_ROW_HEIGHT,
    TITLE_BAR_OVERFLOW_ROW_PADDING_X, TitleBarActionContextCommand, TitleBarActionItem,
    TitleBarActionKind, TitleBarActionsConfig, TitleBarActionsLabels, TitleBarActionsState,
    TitleBarActionsStripLayout, TitleBarOverflowPopoverLayout, TitleBarOverflowRowLayout,
    TitleBarUpdateState, build_title_bar_action_context_menu,
    compute_title_bar_actions_strip_layout, compute_title_bar_overflow_popover_layout,
    cycle_theme_preference_three_state, language_dropdown_height, language_dropdown_items,
    normalize_theme_preference_three_state, theme_preference_icon,
};
pub use unbound_dag_layout::{
    DEFAULT_PALETTE_SLOTS, DagEdgeSegment, DagInputNode, DagLayoutEngine, DagLayoutResult,
    DagNodeGlyph, DagNodeId, DagOpenTail, DagRowLayout, EdgeStyle, LaneColorSlot, LaneIndex,
};
pub use unbound_gpu::{
    HdrAlphaMode, HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams, HdrNormalMode,
    HdrToneMapOp,
};
pub use unbound_icons::{
    DuotonePreset, DuotonePresetCategory, FluentColorCategory, FluentColorIcon, FluentIcon,
    IconFilterMode, IconRenderOptions, IconSource, IconVariant,
};
pub use unbound_theme::{
    CornerContext, CornerOverride, CornerPreset, CornerRadiusScale, CornerRole, CornerSettings,
    OutlineMetrics, OutlineSettings, ResolvedCorner, ThemeState, WindowCornerTier,
};
pub use update_banner::{
    UPDATE_BANNER_DEFAULT_HEIGHT, UpdateBannerAction, UpdateBannerDesc, UpdateBannerLabels,
    UpdateBannerLayout, UpdateBannerPartStates, UpdateBannerState, emit_update_banner,
    emit_update_banner_with_shaper, update_banner_action_for_hit, update_banner_dismiss_node,
    update_banner_primary_node, update_banner_secondary_node,
};
pub use update_status_badge::{
    UPDATE_STATUS_BADGE_DEFAULT_SIZE, UpdateStatusBadgeDesc, UpdateStatusBadgeState,
    emit_update_status_badge,
};
pub use vertical_tab_strip::{
    VERTICAL_COLOR_GROUP_ACTION_SIZE, VERTICAL_COLOR_GROUP_BAR_WIDTH,
    VERTICAL_COLOR_GROUP_HEADER_HEIGHT, VERTICAL_PINNED_TILE_COMPACT_SIZE,
    VERTICAL_PINNED_TILE_GAP, VERTICAL_PINNED_TILE_SIZE, VERTICAL_STRIP_COLLAPSED_WIDTH,
    VERTICAL_STRIP_DEFAULT_WIDTH, VERTICAL_STRIP_DIVIDER_HEIGHT, VERTICAL_STRIP_FLYOUT_BLUR,
    VERTICAL_STRIP_HEADER_HEIGHT, VERTICAL_STRIP_HOVER_CLOSE_DELAY_MS,
    VERTICAL_STRIP_HOVER_OPEN_DELAY_MS, VERTICAL_STRIP_MAX_WIDTH, VERTICAL_STRIP_MIN_WIDTH,
    VERTICAL_TAB_ROW_GAP, VERTICAL_TAB_ROW_HEIGHT, VerticalColorGroupHeaderControls,
    VerticalTabStripHoverState, VerticalTabStripLayout, VerticalTabStripWidget,
    vertical_tab_flyout_overlay_node, vertical_tab_footer_action_node,
    vertical_tab_header_action_node, vertical_tab_pin_toggle_node, vertical_tab_resize_edge_node,
    vertical_tab_scroll_area_node,
};
pub use workspace_chrome::{
    COLOR_GROUP_EDITOR_POPOVER_HEIGHT, COLOR_GROUP_EDITOR_POPOVER_WIDTH, ChromeCollapseConfig,
    ChromeCollapseInput, ChromeCollapsePhase, ChromeCollapseState, ColorGroupEditorPopoverGeometry,
    ColorGroupEditorPopoverWidget, ColorGroupHeaderLayout, DEFAULT_CHROME_COLLAPSE_DWELL_MS,
    DEFAULT_CHROME_COLLAPSE_FADE_MS, DEFAULT_CHROME_EDGE_TRIGGER_DP, DEFAULT_CHROME_SLIDE_IN_MS,
    FusedTitleBarLayout, NestedFrameMetrics, TitleBarInlineSlotSpec, WORKSPACE_ADD_BUTTON_WIDTH,
    WORKSPACE_ADD_DROPDOWN_WIDTH, WORKSPACE_COLOR_GROUP_BAR_HEIGHT,
    WORKSPACE_COLOR_GROUP_HEADER_GAP, WORKSPACE_COLOR_GROUP_HEADER_MAX_WIDTH,
    WORKSPACE_COLOR_GROUP_HEADER_MIN_WIDTH, WORKSPACE_COLOR_GROUP_PALETTE_LEN,
    WORKSPACE_DOCK_PREVIEW_BORDER_WIDTH_DP, WORKSPACE_DOCK_PREVIEW_FILL_OPACITY_SCALE,
    WORKSPACE_DOCK_PREVIEW_INSET_DP, WORKSPACE_DOCK_PREVIEW_MOTION_SECS,
    WORKSPACE_DOCK_PREVIEW_NEST_INNER_INSET_DP, WORKSPACE_OVERFLOW_BUTTON_HEIGHT,
    WORKSPACE_OVERFLOW_BUTTON_WIDTH, WORKSPACE_PINNED_DIVIDER_GAP, WORKSPACE_PINNED_TAB_WIDTH,
    WORKSPACE_SCROLL_BUTTON_WIDTH, WORKSPACE_STRIP_BUTTON_GAP, WORKSPACE_TAB_LIST_BUTTON_WIDTH,
    WORKSPACE_TAB_MAX_WIDTH, WORKSPACE_TAB_MIN_WIDTH, WORKSPACE_Z_DOCKING_OVERLAY,
    WORKSPACE_Z_FUSED_TAB_STRIP, WORKSPACE_Z_MODAL_POPUP, WORKSPACE_Z_PANE,
    WORKSPACE_Z_TITLE_BAR_CONTROLS, WORKSPACE_Z_WINDOW_CONTENT_OVERLAY,
    WorkspaceContentOverlayScrim, WorkspaceDockingPreviewMotionState, WorkspaceDockingPreviewSpec,
    WorkspaceDockingPreviewWidget, WorkspacePaneFrameWidget, WorkspaceTabColorGroupTag,
    WorkspaceTabStripHit, WorkspaceTabStripLayout, WorkspaceTabStripWidget, WorkspaceTabVisualItem,
    WorkspaceZLayer, compute_fused_title_bar_layout,
    compute_fused_title_bar_layout_with_inline_slot, format_unnamed_nested_title,
    workspace_color_group_add_node, workspace_color_group_contrast_fg,
    workspace_color_group_edit_node, workspace_color_group_editor_close_group_node,
    workspace_color_group_editor_input_node, workspace_color_group_editor_overlay_node,
    workspace_color_group_editor_swatch_node, workspace_color_group_editor_ungroup_node,
    workspace_color_group_header_node, workspace_color_group_preset_name,
    workspace_color_group_preset_rgba, workspace_overflow_item_node,
    workspace_tab_add_dropdown_node, workspace_tab_add_node, workspace_tab_card_node,
    workspace_tab_close_node, workspace_tab_list_node, workspace_tab_overflow_node,
    workspace_tab_scroll_left_node, workspace_tab_scroll_right_node,
};
pub use workspace_spaces_flyout::{
    WORKSPACE_SPACES_EDITOR_HEIGHT, WORKSPACE_SPACES_FLYOUT_BLUR, WORKSPACE_SPACES_FLYOUT_PADDING,
    WORKSPACE_SPACES_FLYOUT_RADIUS, WORKSPACE_SPACES_FLYOUT_WIDTH, WORKSPACE_SPACES_FOOTER_HEIGHT,
    WORKSPACE_SPACES_HEADER_HEIGHT, WORKSPACE_SPACES_ROW_HEIGHT, WorkspaceSpaceEditMode,
    WorkspaceSpaceFlyoutEntry, WorkspaceSpacesFlyoutGeometry, WorkspaceSpacesFlyoutState,
    WorkspaceSpacesFlyoutWidget, workspace_space_color_label, workspace_space_shell_icon,
    workspace_space_swatch_token, workspace_spaces_flyout_cancel_node,
    workspace_spaces_flyout_color_node, workspace_spaces_flyout_delete_node,
    workspace_spaces_flyout_edit_node, workspace_spaces_flyout_icon_node,
    workspace_spaces_flyout_item_node, workspace_spaces_flyout_name_input_node,
    workspace_spaces_flyout_new_space_node, workspace_spaces_flyout_new_win_node,
    workspace_spaces_flyout_overlay_node, workspace_spaces_flyout_save_node,
    workspace_spaces_flyout_scroll_node,
};

/// 声明所有业务组件模块并派生穷举目录。
///
/// 该宏是组件词汇表的单一事实来源：它同时生成 `pub mod` 声明*和* [`WidgetCatalogId`] 枚举。
/// 由于该枚举未标记 `#[non_exhaustive]`，下游每次对它的 `match`（稳定形状探针、展示覆盖率门禁）
/// 都必须列出所有变体——在此添加模块而未接入这些匹配分支将触发编译错误（`E0004`），而非静默遗漏。
macro_rules! define_widget_catalog {
    (
        modules: [ $( $module:ident ),+ $(,)? ],
        catalog: [ $( $variant:ident => $cat_module:ident ),+ $(,)? ] $(,)?
    ) => {
        $( pub mod $module; )+

        /// 每个业务组件或子组件表面对应一个变体。
        #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
        pub enum WidgetCatalogId {
            $( $variant, )+
        }

        impl WidgetCatalogId {
            /// 按声明顺序列出的所有组件。
            pub const ALL: &'static [Self] = &[ $( Self::$variant ),+ ];
            /// 业务组件总数。
            pub const COUNT: usize = Self::ALL.len();

            /// 实现该组件的源码模块名。
            #[must_use]
            pub const fn module_name(self) -> &'static str {
                match self { $( Self::$variant => stringify!($cat_module), )+ }
            }

            /// [`Self::ALL`] 中位于 `index` 处的组件。
            #[must_use]
            pub const fn from_index(index: usize) -> Self {
                Self::ALL[index]
            }
        }
    };
}

define_widget_catalog! {
    modules: [
        accordion,
        address_bar,
        alert,
        alert_dialog,
        autocomplete,
        avatar,
        badge,
        banner,
        breadcrumb,
        button,
        calendar_date_picker,
        canvas_toolbar,
        carousel,
        cascader,
        chart,
        checkbox,
        code_block,
        code_editor,
        collapsible,
        color_picker,
        color_swatch,
        combobox,
        command_palette,
        containers,
        context_menu,
        custom_viewport,
        curve_editor,
        data_grid,
        date_picker,
        date_picker_wheel,
        date_range_picker,
        descriptions,
        divider,
        dock,
        drawer,
        drop_down_button,
        file_drop,
        form,
        generic_data_table,
        gizmo,
        hex_view,
        hotkey_input,
        hover_card,
        hyperlink_button,
        image,
        masonry,
        menu,
        menubar,
        minimap,
        modal,
        multi_split,
        navigation_view,
        node_graph,
        number_input,
        overlay,
        pagination,
        performance_monitor,
        password_box,
        pin_input,
        pipeline_view,
        pixel_inspector,
        pivot,
        popconfirm,
        popover,
        progress,
        property_grid,
        query_builder,
        radio,
        rating,
        repeat_button,
        rich_text,
        rich_text_line,
        ruler,
        schema_form,
        scroll,
        segmented,
        select,
        shortcut_bar,
        shortcut_hint,
        shortcut_manager,
        skeleton,
        slider,
        spinner,
        split_button,
        split_pane,
        stepper,
        switch,
        table,
        tabs,
        tag_input,
        task_hud,
        terminal_view,
        text_area,
        text_input,
        time_picker,
        timeline,
        timeline_track,
        toast,
        toggle_button,
        toggle_split_button,
        toolbar,
        tooltip,
        tour,
        transfer,
        tree_table,
        tree_view,
        virtual_masonry,
        virtual_views,
        watermark,
        annotated_scroll_bar,
        app_bar,
        blade_view,
        command_bar_flyout,
        grid_view,
        headered_content,
        image_cropper,
        items_view,
        list_box,
        orbit_view,
        radial_gauge,
        range_selector,
        refresh_container,
        rich_edit_box,
        swipe_control,
        teaching_tip,
        scale_osd,
        inline_editable_text,
        elided_text,
        copy_button,
        selectable_text,
        duration_input,
        preset_number_input,
        kbd,
        virtual_grid,
        viewport_2d,
        viewport_stage,
        settings_card,
        settings_expander,
        settings_preview_card,
        corner_preview,
        theme_mode_toggle,
        media_transport_controls,
        markdown_text_block,
        uniform_grid,
        constrained_box,
        dock_panel,
        switch_presenter,
        headered_items_control,
        headered_tree_view,
        property_sizer,
        content_sizer,
        color_picker_button,
        wrap_layout,
        staggered_layout,
        layout_transform_control,
        metadata_control,
        tabbed_command_bar,
        rich_suggest_box,
        data_table_panel,
        canvas_layout,
        stacked_notifications_behavior,
        attached_shadow,
        pipeline_visual,
        radial_gradient_brush,
        transition_helper,
        camera_preview,
        rive_player,
        eyedropper,
        marquee_text,
        adaptive_grid_view,
        drop_shadow_panel,
        headered_text_block,
        opacity_mask_view,
        dock_layout,
        uniform_grid_layout,
        canvas_view,
        token_view,
        image_ex,
        tile_control,
        shield,
        step_bar_wizard,
        checkbox_with_description,
        flip_side,
        analog_clock,
        magnifier,
        excel_column_filter_table,
        splash_screen,
        expression_number_box,
        livecharts_suite,
        shortcut_key_visual,
        grid_panel,
        canvas_panel,
        relative_panel,
        variable_sized_wrap_grid,
        viewbox,
        content_presenter,
        two_pane_view,
        text_block,
        rich_text_block_overflow,
        radio_buttons,
        app_bar_element_container,
        font_icon,
        symbol_icon,
        bitmap_icon,
        path_icon,
        image_icon,
        split_menu_flyout_item,
        items_control,
        items_repeater,
        semantic_zoom,
        scroll_viewer,
        scroll_presenter,
        frame,
        title_bar_widget,
        media_player_element,
        animated_icon,
        animated_visual_player,
        parallax_view,
        web_view_2,
        capture_element,
        swap_chain_panel,
        app_window,
        map_control,
        lottie_visual_source,
        ink_canvas,
        ink_presenter,
        table_view_wasdk,
        chart_wasdk,
        reorderable_list,
        wizard_steps,
        transfer_stage,
        panel_stack,
    ],
    catalog: [
        ExpanderGroup => accordion,
        AddressBar => address_bar,
        InfoBar => alert,
        AlertDialog => alert_dialog,
        AspectRatioBox => masonry,
        AutoSuggestBox => autocomplete,
        PersonPicture => avatar,
        AvatarGroup => avatar,
        InfoBadge => badge,
        Banner => banner,
        BreadcrumbBar => breadcrumb,
        Button => button,
        CalendarDatePicker => calendar_date_picker,
        CanvasToolbar => canvas_toolbar,
        FlipView => carousel,
        Cascader => cascader,
        Chart => chart,
        CheckBox => checkbox,
        Chip => badge,
        CodeBlock => code_block,
        CodeEditor => code_editor,
        Expander => collapsible,
        ColorPicker => color_picker,
        ColorSwatch => color_swatch,
        ComboBoxEditable => combobox,
        CommandPalette => command_palette,
        Containers => containers,
        ContextMenu => context_menu,
        CurveEditor => curve_editor,
        DataGrid => data_grid,
        CalendarView => date_picker,
        DatePicker => date_picker_wheel,
        DateRangePicker => date_range_picker,
        Descriptions => descriptions,
        Divider => divider,
        Dock => dock,
        SplitView => drawer,
        DropDownButton => drop_down_button,
        EmptyState => hover_card,
        FileDrop => file_drop,
        Form => form,
        GenericDataTable => generic_data_table,
        Gizmo => gizmo,
        GradientEditor => curve_editor,
        HotkeyInput => hotkey_input,
        HoverCard => hover_card,
        HyperlinkButton => hyperlink_button,
        FontIcon => font_icon,
        Image => image,
        LoadingOverlay => spinner,
        Masonry => masonry,
        MenuFlyout => menu,
        MenuBar => menubar,
        Minimap => minimap,
        ContentDialog => modal,
        MultiSplit => multi_split,
        NinePatch => image,
        NodeGraph => node_graph,
        NumberBox => number_input,
        Overlay => overlay,
        PipsPager => pagination,
        PasswordBox => password_box,
        PinInput => pin_input,
        PipelineView => pipeline_view,
        Pivot => pivot,
        Popconfirm => popconfirm,
        Flyout => popover,
        ProgressBar => progress,
        PropertyGrid => property_grid,
        QueryBuilder => query_builder,
        RadioButton => radio,
        RatingControl => rating,
        RepeatButton => repeat_button,
        RichTextBlock => rich_text,
        RichTextLine => rich_text_line,
        Ruler => ruler,
        SchemaForm => schema_form,
        ScrollView => scroll,
        SelectorBar => segmented,
        ComboBox => select,
        ShortcutBar => shortcut_bar,
        ShortcutManager => shortcut_manager,
        NavigationView => navigation_view,
        Skeleton => skeleton,
        Slider => slider,
        ProgressRing => spinner,
        SplitButton => split_button,
        SplitPane => split_pane,
        StackPanel => containers,
        StatusBar => toolbar,
        Stepper => stepper,
        ToggleSwitch => switch,
        Table => table,
        TabView => tabs,
        TagInput => tag_input,
        PerformanceMonitor => performance_monitor,
        TaskHud => task_hud,
        TerminalView => terminal_view,
        TextBoxMultiline => text_area,
        TextBox => text_input,
        TimePicker => time_picker,
        Timeline => timeline,
        TimelineTrack => timeline_track,
        Toast => toast,
        ToggleButton => toggle_button,
        ToggleSplitButton => toggle_split_button,
        CommandBar => toolbar,
        ToolTip => tooltip,
        Tour => tour,
        Transfer => transfer,
        TreeTable => tree_table,
        TreeView => tree_view,
        VirtualMasonry => virtual_masonry,
        ListView => virtual_views,
        Watermark => watermark,
        Wrap => containers,
        AnnotatedScrollBar => annotated_scroll_bar,
        AppBarButton => app_bar,
        AppBarSeparator => app_bar,
        AppBarToggleButton => app_bar,
        BladeView => blade_view,
        CommandBarFlyout => command_bar_flyout,
        GridView => grid_view,
        HeaderedContentControl => headered_content,
        ImageCropper => image_cropper,
        ItemsView => items_view,
        ListBox => list_box,
        OrbitView => orbit_view,
        RadialGauge => radial_gauge,
        RangeSelector => range_selector,
        RefreshContainer => refresh_container,
        RichEditBox => rich_edit_box,
        SwipeControl => swipe_control,
        TeachingTip => teaching_tip,
        HexView => hex_view,
        PixelInspector => pixel_inspector,
        Viewport2D => viewport_2d,
        CustomViewport => custom_viewport,
        SettingsCard => settings_card,
        SettingsExpander => settings_expander,
        Grid => grid_panel,
        Canvas => canvas_panel,
        RelativePanel => relative_panel,
        VariableSizedWrapGrid => variable_sized_wrap_grid,
        Viewbox => viewbox,
        ContentPresenter => content_presenter,
        TwoPaneView => two_pane_view,
        TextBlock => text_block,
        RichTextBlockOverflow => rich_text_block_overflow,
        RadioButtons => radio_buttons,
        AppBarElementContainer => app_bar_element_container,
        SymbolIcon => symbol_icon,
        BitmapIcon => bitmap_icon,
        PathIcon => path_icon,
        ImageIcon => image_icon,
        SplitMenuFlyoutItem => split_menu_flyout_item,
        ItemsControl => items_control,
        ItemsRepeater => items_repeater,
        SemanticZoom => semantic_zoom,
        ScrollViewer => scroll_viewer,
        ScrollPresenter => scroll_presenter,
        Frame => frame,
        TitleBar => title_bar_widget,
        MediaTransportControls => media_transport_controls,
        MediaPlayerElement => media_player_element,
        AnimatedIcon => animated_icon,
        AnimatedVisualPlayer => animated_visual_player,
        ParallaxView => parallax_view,
        WebView2 => web_view_2,
        CaptureElement => capture_element,
        SwapChainPanel => swap_chain_panel,
        AppWindow => app_window,
        MapControl => map_control,
        LottieVisualSource => lottie_visual_source,
        InkCanvas => ink_canvas,
        InkPresenter => ink_presenter,
        TableViewWasdk => table_view_wasdk,
        ChartWasdk => chart_wasdk,
        MarkdownTextBlock => markdown_text_block,
        UniformGrid => uniform_grid,
        ConstrainedBox => constrained_box,
        DockPanel => dock_panel,
        SwitchPresenter => switch_presenter,
        HeaderedItemsControl => headered_items_control,
        HeaderedTreeView => headered_tree_view,
        PropertySizer => property_sizer,
        ContentSizer => content_sizer,
        ColorPickerButton => color_picker_button,
        WrapLayout => wrap_layout,
        StaggeredLayout => staggered_layout,
        Segmented => segmented,
        LayoutTransformControl => layout_transform_control,
        MetadataControl => metadata_control,
        TabbedCommandBar => tabbed_command_bar,
        RichSuggestBox => rich_suggest_box,
        DataTablePanel => data_table_panel,
        CanvasLayout => canvas_layout,
        StackedNotificationsBehavior => stacked_notifications_behavior,
        AttachedShadow => attached_shadow,
        PipelineVisual => pipeline_visual,
        RadialGradientBrush => radial_gradient_brush,
        TransitionHelper => transition_helper,
        CameraPreview => camera_preview,
        RivePlayer => rive_player,
        Eyedropper => eyedropper,
        MarqueeText => marquee_text,
        AdaptiveGridView => adaptive_grid_view,
        DropShadowPanel => drop_shadow_panel,
        HeaderedTextBlock => headered_text_block,
        OpacityMaskView => opacity_mask_view,
        DockLayout => dock_layout,
        UniformGridLayout => uniform_grid_layout,
        CanvasView => canvas_view,
        TokenView => token_view,
        ImageEx => image_ex,
        TileControl => tile_control,
        Shield => shield,
        StepBarWizard => step_bar_wizard,
        CheckBoxWithDescription => checkbox_with_description,
        FlipSide => flip_side,
        AnalogClock => analog_clock,
        Magnifier => magnifier,
        ExcelColumnFilterTable => excel_column_filter_table,
        SplashScreen => splash_screen,
        ExpressionNumberBox => expression_number_box,
        LiveChartsSuite => livecharts_suite,
        ShortcutKeyVisual => shortcut_key_visual,
        ShortcutHint => shortcut_hint,
        CornerPreview => corner_preview,
        CopyButton => copy_button,
        WizardSteps => wizard_steps,
        TransferStage => transfer_stage,
        PanelStack => panel_stack,
    ],
}

/// 证明组件确实通过真实发射器生成，而非手绘矩形伪造。
///
/// 构造函数为 `pub(crate)`：只有 `unbound-widgets` 自身能通过目录探针运行真实发射器并铸造见证。
/// 应用程序无法伪造该见证，因此返回见证的展示分支可确定已调用真实组件。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WidgetShowcaseWitness {
    id: WidgetCatalogId,
}

impl WidgetShowcaseWitness {
    pub(crate) const fn new(id: WidgetCatalogId) -> Self {
        Self { id }
    }

    /// 此见证所证明已发射的组件。
    #[must_use]
    pub const fn id(self) -> WidgetCatalogId {
        self.id
    }
}

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_a11y::{A11yNode, Semantics};
use unbound_gpu::data::{
    CLIP_NONE, GpuClipNode, GpuPayload, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimType,
    TRANSFORM_ANIMATED_BIT, TRANSFORM_INDEX_MASK,
};
use unbound_headless::driver::{ClickReport, TestApp};
use unbound_input::{
    ClipRect, FocusId, FocusNode, FocusScope, FocusTree, FocusVisualPolicy, HitRegion,
    PointerEvent, Router, ScopeId, TabNavigationMode, TextInputMode,
};
use unbound_math::{Rect, Vec2, f16, f16_to_f32, f32_to_f16, project_rounded_radii};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_world::{NodeId, UiWorld};

pub use address_bar::{
    ADDRESS_BAR_FONT_SIZE, ADDRESS_BAR_HEIGHT, AddressBarChromeStyle, AddressBarDesc,
    AddressBarDropdownLayout, AddressBarDropdownMode, AddressBarEvent, AddressBarHitKind,
    AddressBarKeyOutcome, AddressBarLayout, AddressBarState, AddressBarTextVisual,
    BreadcrumbDropdownAnchor, BreadcrumbDropdownItem, BreadcrumbDropdownLayout,
    DropdownRowContentLayout, PathSegment, ResolvedBreadcrumbDropdownItem, SearchIconPlacement,
    SegmentLayout, address_bar_breadcrumb_dropdown_overlay_key, address_bar_dropdown_overlay_key,
    address_bar_owns_node, address_bar_sub_node, build_breadcrumb_dropdown_row_rich_text,
    compute_dropdown_row_content_layout, compute_layout, compute_text_edit_visual,
    compute_text_edit_visual_with_blink, emit_address_bar, emit_address_bar_chrome,
    emit_address_bar_chrome_with_shaper, emit_address_bar_dropdown_text_layer,
    emit_address_bar_dropdown_text_overlay, emit_address_bar_dropdown_text_overlay_runs,
    emit_address_bar_dropdown_text_overlay_runs_with_placement, emit_address_bar_text_layer,
    emit_address_bar_text_layer_with_runs, emit_address_bar_with_dropdown,
    emit_address_bar_with_dropdown_and_shaper, emit_address_bar_with_visual,
    resolve_address_bar_segment_hit, resolve_address_bar_sub_node,
};
pub use copy_button::{
    COPY_BUTTON_GUTTER_WIDTH, COPY_BUTTON_HIT_SIZE, COPY_BUTTON_ICON_SIZE, COPY_BUTTON_LABEL_GAP,
    COPY_BUTTON_TEXT_INSET, COPY_BUTTON_TEXT_INSET_WITH_CLOSE, COPY_BUTTON_VISUAL_SIZE,
    COPY_FEEDBACK_DURATION_MS, CopyButtonDesc, CopyButtonEmphasis, CopyButtonState,
    NOTICE_COPY_BUTTON_SIZE, NoticeCopyState, ReadOnlyInputDesc, ReadOnlyInputState,
    copy_gutter_rect, copy_hit_rect, copy_text_column_rect, copy_visual_rect, emit_copy_button,
    emit_read_only_input, format_copyable_notice_text, read_only_copy_node,
};
pub use duration_input::{
    DurationInputDesc, DurationInputState, DurationUnit, duration_spin_down_node,
    duration_spin_up_node, emit_duration_input, format_duration_ms, parse_duration_ms,
};
pub use elided_text::{
    ELLIPSIS, ElideMode, ElideResult, ElidedTextDesc, ElidedTextState, elide_text_with_measure,
    emit_elided_text,
};
pub use generic_data_table::{
    DataColumnSpec, DataTableDropTarget, DataTableEvent, DataTableKey, GenericDataTableDesc,
    GenericDataTableState, SortDirection, emit_generic_data_table,
};
pub use selectable_text::{
    ReadOnlyTextSelection, SELECTABLE_TEXT_HIGHLIGHT_RADIUS, SelectableTextDesc,
    SelectableTextLine, SelectableTextState, build_selection_highlights, clamp_char_boundary,
    emit_selectable_text, hit_test_selectable_lines, inject_selection_highlights,
    notice_selectable_lines, render_selectable_text, selection_line_rects, word_range_at,
};
/// [`GenericDataTableDesc`] 的通用虚拟化数据表别名。
pub type DataTableDesc = GenericDataTableDesc;
/// [`GenericDataTableState`] 的通用虚拟化数据表状态别名。
pub type DataTableState = GenericDataTableState;
pub use inline_editable_text::{
    BlurBehavior, EditTrigger, InlineEditEvent, InlineEditableTextDesc, InlineEditableTextState,
    emit_inline_editable_text,
};
pub use kbd::{
    CONTROL_RADIUS, KbdChordDesc, KbdContent, KbdDesc, KbdSize, KbdVariant, emit_kbd,
    emit_kbd_chord, emit_kbd_with_shaper, emit_kbd_with_text_ctx, normalize_key_label,
};
pub use shortcut_hint::{
    OverflowPolicy, ShortcutHintDegradeLevel, ShortcutHintDesc, ShortcutHintLayout,
    emit_shortcut_hint, emit_shortcut_hint_with_shaper,
};
pub use shortcut_hint_popover::{
    SHORTCUT_HINT_POPOVER_BODY_FONT_SIZE, SHORTCUT_HINT_POPOVER_DESCRIPTION_LINE_HEIGHT,
    SHORTCUT_HINT_POPOVER_DIVIDER_GAP, SHORTCUT_HINT_POPOVER_DIVIDER_HEIGHT,
    SHORTCUT_HINT_POPOVER_MAX_WIDTH, SHORTCUT_HINT_POPOVER_MIN_WIDTH,
    SHORTCUT_HINT_POPOVER_NESTED_SHADOW, SHORTCUT_HINT_POPOVER_PADDING,
    SHORTCUT_HINT_POPOVER_ROW_GAP, SHORTCUT_HINT_POPOVER_ROW_HEIGHT,
    SHORTCUT_HINT_POPOVER_TITLE_FONT_SIZE, SHORTCUT_HINT_POPOVER_TITLE_HEIGHT,
    SHORTCUT_HINT_POPOVER_TRIGGER_ICON_SIZE, SHORTCUT_HINT_POPOVER_TRIGGER_RADIUS,
    ShortcutHintItem, ShortcutHintPopoverDesc, ShortcutHintPopoverLayout,
    ShortcutHintPopoverRowLayout, ShortcutHintPopoverState, compute_shortcut_hint_popover_layout,
    compute_shortcut_hint_popover_layout_with_shaper,
    emit_shortcut_hint_popover_into_output_with_text_ctx,
    emit_shortcut_hint_popover_into_overlay_with_shaper, emit_shortcut_hint_popover_with_shaper,
    emit_shortcut_hint_popover_with_text_ctx, shortcut_hint_popover_overlay_key,
};

pub use constrained_box::{
    ConstrainedBoxDesc, emit_constrained_box, emit_constrained_box_with_shaper,
    solve_constrained_rect,
};
pub use content_sizer::{ContentSizerDesc, emit_content_sizer};
pub use dock_panel::{
    DockPanelDesc, DockPanelEdge, DockPanelItem, emit_dock_panel, emit_dock_panel_with_shaper,
    solve_dock_panel_items,
};
pub use headered_items_control::{
    HeaderedItemsControlDesc, emit_headered_items_control, emit_headered_items_control_with_shaper,
};
pub use headered_tree_view::{
    HeaderedTreeItem, HeaderedTreeViewDesc, emit_headered_tree_view,
    emit_headered_tree_view_with_shaper,
};
pub use property_sizer::{PropertySizerDesc, SizerOrientation, emit_property_sizer};
pub use switch_presenter::{
    SwitchCase, SwitchPresenterDesc, emit_switch_presenter, emit_switch_presenter_with_shaper,
};
pub use uniform_grid::{
    UniformGridDesc, emit_uniform_grid, emit_uniform_grid_with_shaper,
    resolve_uniform_grid_dimensions, solve_uniform_grid_cells,
};

pub use color_picker_button::{
    ColorPickerButtonDesc, emit_color_picker_button, emit_color_picker_button_with_shaper,
};
pub use layout_transform_control::{
    LayoutTransformControlDesc, emit_layout_transform_control,
    emit_layout_transform_control_with_shaper,
};
pub use metadata_control::{
    MetadataControlDesc, MetadataItem, emit_metadata_control, emit_metadata_control_with_shaper,
};
pub use rich_suggest_box::{
    RichSuggestBoxDesc, emit_rich_suggest_box, emit_rich_suggest_box_with_shaper,
};
pub use segmented::{
    emit_segmented, emit_segmented_with_shaper, shape_and_emit_segmented_with_state,
};
pub use staggered_layout::{
    StaggeredLayoutDesc, StaggeredLayoutItem, emit_staggered_layout,
    emit_staggered_layout_with_shaper, solve_staggered_layout,
};
pub use tabbed_command_bar::{
    TabbedCommandBarDesc, TabbedCommandBarTab, emit_tabbed_command_bar,
    emit_tabbed_command_bar_with_shaper,
};
pub use wrap_layout::{
    WrapLayoutDesc, emit_wrap_layout, emit_wrap_layout_with_shaper, solve_wrap_layout_items,
};

pub use attached_shadow::{
    AttachedShadowDesc, emit_attached_shadow, emit_attached_shadow_with_shaper,
};
pub use camera_preview::{CameraPreviewDesc, emit_camera_preview, emit_camera_preview_with_shaper};
pub use canvas_layout::{CanvasLayoutDesc, emit_canvas_layout, emit_canvas_layout_with_shaper};
pub use data_table_panel::{
    DataTablePanelDesc, emit_data_table_panel, emit_data_table_panel_with_shaper,
};
pub use pipeline_visual::{
    PipelineVisualDesc, emit_pipeline_visual, emit_pipeline_visual_with_shaper,
};
pub use radial_gradient_brush::{
    RadialGradientBrushDesc, emit_radial_gradient_brush, emit_radial_gradient_brush_with_shaper,
};
pub use rive_player::{RivePlayerDesc, emit_rive_player, emit_rive_player_with_shaper};
pub use stacked_notifications_behavior::{
    StackedNotificationsBehaviorDesc, emit_stacked_notifications_behavior,
    emit_stacked_notifications_behavior_with_shaper,
};
pub use transition_helper::{
    TransitionHelperDesc, emit_transition_helper, emit_transition_helper_with_shaper,
};

pub use adaptive_grid_view::{
    AdaptiveGridViewDesc, emit_adaptive_grid_view, emit_adaptive_grid_view_with_shaper,
};
pub use canvas_view::{CanvasViewDesc, emit_canvas_view, emit_canvas_view_with_shaper};
pub use dock_layout::{DockLayoutDesc, emit_dock_layout, emit_dock_layout_with_shaper};
pub use drop_shadow_panel::{
    DropShadowPanelDesc, emit_drop_shadow_panel, emit_drop_shadow_panel_with_shaper,
};
pub use eyedropper::{EyedropperDesc, emit_eyedropper, emit_eyedropper_with_shaper};
pub use headered_text_block::{
    HeaderedTextBlockDesc, emit_headered_text_block, emit_headered_text_block_with_shaper,
};
pub use image_ex::{ImageExDesc, emit_image_ex, emit_image_ex_with_shaper};
pub use marquee_text::{MarqueeTextDesc, emit_marquee_text, emit_marquee_text_with_shaper};
pub use opacity_mask_view::{
    OpacityMaskViewDesc, emit_opacity_mask_view, emit_opacity_mask_view_with_shaper,
};
pub use tile_control::{TileControlDesc, emit_tile_control, emit_tile_control_with_shaper};
pub use token_view::{TokenViewDesc, emit_token_view, emit_token_view_with_shaper};
pub use uniform_grid_layout::{
    UniformGridLayoutDesc, emit_uniform_grid_layout, emit_uniform_grid_layout_with_shaper,
};

pub use analog_clock::{AnalogClockDesc, emit_analog_clock, emit_analog_clock_with_shaper};
pub use checkbox_with_description::{
    CheckBoxWithDescriptionDesc, emit_checkbox_with_description,
    emit_checkbox_with_description_with_shaper,
};
pub use excel_column_filter_table::{
    ExcelColumnFilterTableDesc, ExcelFilterColumn, emit_excel_column_filter_table,
    emit_excel_column_filter_table_with_shaper,
};
pub use expression_number_box::{
    ExpressionNumberBoxDesc, emit_expression_number_box, emit_expression_number_box_with_shaper,
    eval_simple_expression,
};
pub use flip_side::{FlipSideDesc, emit_flip_side, emit_flip_side_with_shaper};
pub use livecharts_suite::{
    LiveChartKind, LiveChartsSuiteDesc, emit_livecharts_suite, emit_livecharts_suite_with_shaper,
};
pub use magnifier::{MagnifierDesc, emit_magnifier, emit_magnifier_with_shaper};
pub use shield::{ShieldDesc, emit_shield, emit_shield_with_shaper};
pub use shortcut_key_visual::{
    ShortcutKeyVisualDesc, emit_shortcut_key_visual, emit_shortcut_key_visual_with_shaper,
};
pub use splash_screen::{SplashScreenDesc, emit_splash_screen, emit_splash_screen_with_shaper};
pub use step_bar_wizard::{
    StepBarWizardDesc, emit_step_bar_wizard, emit_step_bar_wizard_with_shaper,
};

pub use markdown_text_block::{
    MARKDOWN_BLOCK_GAP, MARKDOWN_INDENT, MARKDOWN_LINE_HEIGHT, MarkdownAlignment, MarkdownBlock,
    MarkdownInline, MarkdownLayout, MarkdownLink, MarkdownLinkRect, MarkdownTextBlockDesc,
    MarkdownTextBlockState, emit_markdown_text_block, emit_markdown_text_block_colored,
    emit_markdown_text_block_with_text_ctx, markdown_link_node, parse_inline_markdown,
    parse_markdown_document, shape_markdown_code_blocks,
};
pub use media_transport_controls::{
    MEDIA_DEFAULT_FPS, MEDIA_DEFAULT_PLAYBACK_RATES, MEDIA_DEFAULT_STEP_SECONDS, MEDIA_PREVIEW_GAP,
    MEDIA_PROGRESS_THUMB_DIAMETER, MEDIA_PROGRESS_TRACK_ACTIVE_HEIGHT, MEDIA_PROGRESS_TRACK_HEIGHT,
    MEDIA_TRANSPORT_COMPACT_HEIGHT, MEDIA_TRANSPORT_FULL_HEIGHT, MediaProgressBarDesc,
    MediaProgressBarState, MediaRepeatMode, MediaTransportControlsDesc,
    MediaTransportControlsLayout, MediaTransportControlsState, MediaTransportLayout,
    MediaTransportMode, MediaTransportPart, TimeDisplayFormat, TimeDisplayMode,
    compute_contain_preview_size, compute_thumbnail_preview_rect, emit_media_progress_bar,
    emit_media_transport_controls, format_media_time, media_ratio_from_x,
    media_transport_part_node,
};
pub use performance_monitor::{
    AllocatorStatsSnapshot, COMPACT_HUD_SIZE, CapturedPass, CapturedPrimitive,
    CapturedResourcePreview, CpuStageTiming, CustomMetric, DEFAULT_MAX_CAPTURED_PRIMITIVES,
    DEFAULT_OVERDRAW_GRID_COLS, DEFAULT_OVERDRAW_GRID_ROWS, DEFAULT_PERF_BUDGET_MS,
    DEFAULT_PERF_HISTORY_CAP, DEFAULT_PERF_MARGIN, DroppedFrameSpike, EXPANDED_PANEL_MIN_SIZE,
    FrameCaptureSnapshot, GpuStageTiming, MetricAvailability, OverdrawSummary, PerfMetricSection,
    PerfSeverity, PerfStatusBarAction, PerfStatusBarItemDesc, PerfStatusBarItemState,
    PerfStatusBarStyle, PerfStatusLabels, PerfStatusNoisePolicy, PerformanceBaselineSample,
    PerformanceChartMetric, PerformanceDiffReport, PerformanceFrameSample, PerformanceMetricDelta,
    PerformanceMonitorAction, PerformanceMonitorCorner, PerformanceMonitorDesc,
    PerformanceMonitorMode, PerformanceMonitorState, PerformanceRecordingSummary,
    PerformanceSnapshot, RamLedger, ResourceWatermarks, STANDARD_HUD_SIZE, TelemetryMode,
    VramLedgerSnapshot, clamp_performance_monitor_rect, copy_button_key, corner_button_key,
    emit_perf_status_bar_item, emit_perf_status_bar_item_with_shaper, emit_performance_monitor,
    emit_performance_monitor_with_shaper, expand_button_key, format_bytes_compact,
    is_performance_monitor_key, metric_button_key, metric_tab_key, pause_button_key,
    perf_status_flyout_overlay_key, place_performance_monitor,
    place_performance_monitor_with_safe_insets, status_token, toggle_button_key,
};
pub use pipeline_view::{
    PipelineStageItem, PipelineStageStatus, PipelineSubStep, PipelineViewDesc, PipelineViewState,
    emit_pipeline_view,
};
pub use pivot::{
    PIVOT_GAP, PIVOT_HEIGHT, PIVOT_INDICATOR_HEIGHT, PivotDesc, PivotItem, PivotState,
    emit_pivot_item,
};
pub use preset_number_input::{
    NumberPreset, PresetDisplayMode, PresetNumberInputDesc, PresetNumberInputState,
    emit_preset_number_input, emit_preset_number_popup, preset_dropdown_node, preset_item_node,
};
pub use query_builder::{
    FilterPopupState, QueryBuilderDesc, QueryBuilderState, QueryCombinator, QueryGroup, QueryRule,
    emit_query_builder, evaluate_rule,
};
pub use scale_osd::{
    SCALE_OSD_BORDER_WIDTH, SCALE_OSD_BUTTON_DIAMETER, SCALE_OSD_DEFAULT_TIMEOUT_MS,
    SCALE_OSD_FONT_SIZE, SCALE_OSD_HEIGHT, SCALE_OSD_HOVER_LEAVE_TIMEOUT_MS, SCALE_OSD_ICON_SIZE,
    SCALE_OSD_INNER_GAP, SCALE_OSD_MARGIN, SCALE_OSD_PADDING, SCALE_OSD_RESET_CORNER_RADIUS,
    SCALE_OSD_SHADOW_BLUR, SCALE_OSD_WIDTH, ScaleOsdDesc, ScaleOsdState, emit_scale_osd,
    scale_osd_reset_node, scale_osd_zoom_in_node, scale_osd_zoom_out_node,
};
pub use schema_form::{
    DEFAULT_LABEL_MAX_RATIO, DEFAULT_LABEL_MAX_WIDTH, DEFAULT_LABEL_MIN_WIDTH,
    DEFAULT_TRAILING_ACTION_WIDTH, FieldInheritanceState, LABEL_CONTROL_GAP, LABEL_FONT_SIZE,
    SchemaFieldKind, SchemaFieldSpec, SchemaFormDesc, SchemaFormEvent, SchemaFormRowLayout,
    SchemaFormState, SchemaInheritanceLabels, SchemaLabelColumnConfig, SchemaValue,
    TRAILING_ACTION_GAP, emit_schema_form, estimate_label_text_width,
    schema_form_trailing_action_node,
};
pub use shortcut_bar::{
    BindingOrigin, KeybindingManagerState, ShortcutBarDesc, ShortcutEntry, emit_shortcut_bar,
};
pub use shortcut_manager::{
    ConflictResolution, DeviceFilter, ShortcutCommitOutcome, ShortcutManagerDesc,
    ShortcutManagerLabels, ShortcutManagerState, emit_shortcut_manager,
    emit_shortcut_manager_with_shaper, shortcut_manager_conflict_btn_node,
    shortcut_manager_device_btn_node, shortcut_manager_reset_all_node, shortcut_manager_row_node,
    shortcut_manager_row_reset_node, shortcut_manager_search_node,
};
pub use task_hud::{
    TaskActivityItem, TaskDedupPolicy, TaskHudControlStates, TaskHudDesc, TaskHudDirtyHint,
    TaskHudEvent, TaskHudHitTarget, TaskHudMetrics, TaskHudPlacement, TaskHudState,
    TaskHudWidgetState, TaskId, TaskProgress, TaskStatus, TaskTransferStats, UpsertOutcome,
    decode_task_hud_hit, emit_task_hud, emit_task_hud_overlay, task_hud_cancel_key,
    task_hud_clear_key, task_hud_dismiss_key, task_hud_open_key, task_hud_retry_key,
    task_hud_toggle_key,
};
pub use virtual_grid::{
    GridColumnSizing, VirtualGridDesc, VirtualGridState, VirtualGridWindow, emit_virtual_grid,
    emit_virtual_grid_scoped, virtual_grid_cell_node,
};

pub use accordion::{
    AccordionDesc, AccordionSection, AccordionState, AccordionTokens, emit_accordion_body,
    emit_accordion_header,
};
pub use alert::{
    ALERT_ACCENT_WIDTH, ALERT_CLOSE_SIZE, ALERT_ICON_SIZE, ALERT_PADDING, ALERT_RADIUS, AlertDesc,
    Severity, alert_copy_node, emit_alert,
};
pub use alert_dialog::{
    AlertDialogDesc, AlertDialogKey, AlertDialogLayout, AlertDialogOutcome, AlertDialogOutput,
    AlertDialogState, AlertFocus, ConfirmTone, DIALOG_BUTTON_HEIGHT, DIALOG_FOOTER, DIALOG_ICON,
    DIALOG_PADDING, DIALOG_RADIUS, emit_alert_dialog,
};
pub use autocomplete::{AutoCompleteDesc, AutoCompleteState, emit_autocomplete};
pub use avatar::{AvatarDesc, AvatarGroupDesc, Presence, emit_avatar, emit_avatar_group, initials};
pub use badge::{BadgeDesc, BadgeVariant, ChipDesc, emit_badge, emit_chip};
pub use banner::{BannerDesc, banner_copy_node, emit_banner};
pub use breadcrumb::{
    BreadcrumbDesc, BreadcrumbState, BreadcrumbTokens, Crumb, CrumbSlot, emit_crumb,
    emit_crumb_ellipsis, emit_crumb_separator,
};
pub use button::{ButtonDesc, ButtonSize, ButtonTokens, ButtonVariant, ButtonWidget};
pub use canvas_toolbar::{
    CanvasTool, CanvasToolbarDesc, CanvasToolbarOutput, CanvasToolbarState, TOOL_BUTTON, TOOL_GAP,
    TOOLBAR_BLUR, TOOLBAR_HEIGHT, ZOOM_RANGE, ZOOM_WIDTH, emit_canvas_toolbar,
};
pub use carousel::{CarouselDesc, emit_carousel};
pub use cascader::{CascaderDesc, CascaderOption, emit_cascader};
pub use chart::{
    CHART_INSET, CHART_STROKE, ChartDesc, ChartOutput, ChartSeries, ChartState, HOVER_RADIUS,
    SeriesKind, TOOLTIP_SIZE, emit_chart,
};
pub use checkbox::{CheckState, CheckboxDesc, CheckboxTokens};
/// 控件局部缩放倍率的最小安全下限。
pub const WIDGET_ZOOM_MIN: f32 = 0.5;
/// 控件局部缩放倍率的最大安全上限。
pub const WIDGET_ZOOM_MAX: f32 = 3.0;

/// 归一化控件局部缩放倍率：非有限值回退 `1.0`，其余钳制到 `0.5..=3.0`。
#[must_use]
pub fn sanitize_widget_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(WIDGET_ZOOM_MIN, WIDGET_ZOOM_MAX)
    } else {
        1.0
    }
}

pub use code_block::{
    CODE_DEFAULT_FONT_SIZE, CODE_GUTTER, CODE_LINE_HEIGHT, COPY_CONFIRM_SECONDS, CodeBlockDesc,
    CodeBlockState, CodeLanguage, CodeSpan, SyntaxToken, advance_block_comment_state,
    emit_code_block, emit_code_block_colored, highlight_line, highlight_line_for_language,
    highlight_line_to_text_spans, highlight_line_with_language, highlight_line_with_state,
    prescan_block_comments,
};
pub use code_editor::{
    CODE_EDITOR_DEFAULT_FONT_SIZE, CODE_EDITOR_MAX_UNDO_SNAPSHOTS,
    CODE_EDITOR_MAX_UNDO_TOTAL_BYTES, CodeEditorDesc, CodeEditorState, CodeHighlightProvider,
    CodeHighlightSpan, CodeHighlighter, LanguageHighlighter, char_display_cols,
    compute_code_editor_text_view_width, compute_code_editor_wrap_max_cols, emit_code_editor,
    emit_code_editor_colored, gutter_width_for_digits, gutter_width_for_digits_zoomed,
    gutter_width_for_lines, line_visual_cols_up_to, monospace_col_advance,
    render_code_editor_with_blink, render_code_editor_with_colored_glyphs,
};
pub use collapsible::{CollapsibleDesc, CollapsibleState, emit_collapsible};
pub use color_picker::{
    ColorFormat, ColorPart, ColorPickerDesc, ColorPickerLayout, ColorPickerState, Hsva,
    ThemeSettingsState, emit_color_picker, parse_hex, parse_oklch, parse_rgba,
};
pub use color_swatch::{
    ColorSwatchDesc, SWATCH_GAP, SWATCH_RADIUS, SWATCH_SIZE, emit_color_swatch,
};
pub use combobox::{
    ComboItem, ComboboxDesc, ComboboxKey, ComboboxOutcome, ComboboxState, emit_combobox_popup,
    emit_combobox_popup_with_placement, emit_combobox_trigger,
};
pub use command_palette::{
    Command, CommandPaletteDesc, CommandPaletteState, CommandPaletteTokens, MatchKind,
    emit_command_palette, emit_command_row, score_command,
};
pub use containers::{
    CARD_BORDER_WIDTH, CARD_ELEVATIONS, CARD_RADIUS, CardDesc, CardTokens, StackDesc, WRAP_FLAG,
    WrapDesc, emit_border, emit_card, emit_stack,
};
pub use context_menu::{
    ContextClose, ContextKey, ContextMenuDismissReason, ContextMenuKeyAction, ContextMenuService,
    ContextMenuState, MenuComposer, MenuContribution, MenuContributor, MenuDirectionLock,
    MenuHorizontalDirection, MenuInteraction, MenuSection, MenuVerticalDirection, SessionToken,
    compose_contributions,
};
pub use curve_editor::{
    CurveEditorDesc, CurveEditorState, CurveHandle, GradientEditorState, GradientStop,
    emit_curve_editor, emit_gradient_editor,
};
pub use data_grid::{DataGridDesc, DataGridState, emit_data_grid};
pub use date_picker::{
    CALENDAR_CHEVRON_DOWN_GLYPH, CALENDAR_CHEVRON_UP_GLYPH, CalendarCell, CalendarDisplayMode,
    CalendarHitTarget, CalendarSelectionMode, CalendarState, DatePickerDesc, NaiveDate,
    SelectionMode, YearMonth, calendar_cell_node, calendar_header_node, calendar_next_node,
    calendar_prev_node, days_in_month, emit_calendar, emit_calendar_view, is_leap_year,
};
pub use date_range_picker::{
    DateRange, DateRangePickerDesc, DateRangePickerState, emit_date_range_picker,
};
pub use descriptions::{
    DescriptionItem, DescriptionsDesc, DescriptionsState, emit_descriptions,
    emit_descriptions_with_glyphs,
};
pub use divider::{DividerDesc, DividerOrientation, DividerTokens, emit_divider};
pub use dock::{
    DockNode, DockPane, DockTab, DockTokens, DockTree, DockZone, emit_dock_pane, emit_dock_tab,
};
pub use docking_overlay::{
    ALLOWED_FILL_ALPHA, BLOCKED_FILL_ALPHA, DRAG_PROXY_DEFAULT_HEIGHT, DockDragProxy, DockDropKind,
    DockDropSemantic, DockOverlayTokens, HINT_PILL_HEIGHT, HINT_PILL_MAX_WIDTH, HINT_PILL_OFFSET,
    NEST_FILL_ALPHA, PREVIEW_BORDER_WIDTH, clamp_rect_to_bounds, elide_hint_label, emit_drag_proxy,
    emit_drag_proxy_with_text, layout_hint_pill,
};
pub use drawer::{
    DRAWER_BLUR, DRAWER_RADIUS, DrawerDesc, DrawerOutput, DrawerSide, DrawerState, drawer_rect,
    emit_drawer,
};
pub use ergonomics::{
    AlignX, AlignY, PointerModifiers, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent,
    WidgetReduceCtx, WidgetReduceOutcome, WidgetTickOutcome,
};
pub use file_drop::{FileDropDesc, FileDropState, drop_point, emit_file_drop};
pub use form::{
    FORM_FIELD_GAP, FORM_INPUT_HEIGHT, FORM_LABEL_GAP, FORM_LINE, FORM_MESSAGE_GAP, FormDesc,
    FormField, FormFieldDesc, FormFieldLayout, FormLayout, FormState, emit_form_label,
    emit_form_message, emit_form_root, layout_form, required_marker, reveal_field,
};
pub use gizmo::{
    GRIP_SIZE, GizmoDesc, GizmoOutput, ROTATE_GRIP, ROTATE_OFFSET, SIZE_BUBBLE, emit_gizmo,
    grip_rect_for, grip_rect_rotated,
};
pub use guidance::{
    DEFAULT_FOCUS_PULSE_DURATION_SECS, FOCUS_PULSE_BORDER_WIDTH, FOCUS_PULSE_CORNER_RADIUS,
    FOCUS_PULSE_DEFAULT_Z, FOCUS_PULSE_OUTSET_PX, FocusPulseConfig, FocusPulseDismissReason,
    FocusPulseState, MAX_FOCUS_PULSE_DURATION_SECS, MIN_FOCUS_PULSE_DURATION_SECS,
    TargetAnchorRegistry, emit_focus_pulse, emit_focus_pulse_for_target,
};
pub use hex_view::{
    HEX_VIEW_BYTES_PER_ROW, HEX_VIEW_DEFAULT_FONT_SIZE, HEX_VIEW_DEFAULT_LINE_HEIGHT,
    HEX_VIEW_PADDING_X, HEX_VIEW_PADDING_Y, HexDataSource, HexFieldSpan, HexPageReader,
    HexViewDesc, HexViewLayout, HexViewState, emit_hex_view, format_ascii_row, format_hex_offset,
    format_hex_row_bytes, visible_hex_row_range,
};
pub use hotkey_input::{HotkeyInputDesc, HotkeyInputState, emit_hotkey_input};
pub use hover_card::{
    EMPTY_ACTION_SIZE, EMPTY_ICON, EmptyStateDesc, EmptyStateOutput, HOVER_CARD_DELAY_MS,
    HOVER_CARD_GRACE_MS, HOVER_CARD_RADIUS, HoverCardDesc, HoverCardState, emit_empty_state,
    emit_hover_card,
};
pub use image::{
    ExternalTextureFilter, ImageAssetResolver, ImageChannelMask, ImageDesc, ImageFit, ImageSource,
    ImageWidget, NinePatchDesc, ObjectFit, ResolvedImage, emit_image, emit_image_with_assets,
    emit_nine_patch, fit_image,
};
pub use input_dropdown::{
    INPUT_DROPDOWN_BODY_FONT_SIZE, INPUT_DROPDOWN_CAPTION_FONT_SIZE,
    INPUT_DROPDOWN_DEFAULT_ROW_HEIGHT, INPUT_DROPDOWN_FOOTER_DIVIDER_HEIGHT,
    INPUT_DROPDOWN_FOOTER_HEIGHT, INPUT_DROPDOWN_INDICATOR_HEIGHT, INPUT_DROPDOWN_INDICATOR_RADIUS,
    INPUT_DROPDOWN_INDICATOR_WIDTH, INPUT_DROPDOWN_KEYBOARD_BUTTON_SIZE, INPUT_DROPDOWN_PADDING,
    INPUT_DROPDOWN_POPOVER_SHADOW, INPUT_DROPDOWN_ROW_RADIUS, InputDropdownDensity,
    InputDropdownDesc, InputDropdownFooter, InputDropdownItem, InputDropdownLayout,
    InputDropdownShortcutItem, InputDropdownState, InputDropdownStyle,
    compute_input_dropdown_footer_height, compute_input_dropdown_layout,
    compute_shortcut_popover_rect, emit_input_dropdown,
    emit_input_dropdown_footer_and_popover_with_shaper, emit_input_dropdown_row_highlight,
    emit_input_dropdown_row_highlight_styled, emit_input_dropdown_with_shaper,
    input_dropdown_keyboard_node, input_dropdown_overlay_key, input_dropdown_row_node,
    input_dropdown_scroll_node, input_dropdown_shortcut_popover_key,
};
pub use marquee::{
    DEFAULT_MARQUEE_THRESHOLD_DP, FLUENT_MARQUEE_BORDER_WIDTH_DP, FLUENT_MARQUEE_CORNER_RADIUS_DP,
    FLUENT_MARQUEE_FILL_ALPHA, MarqueeMode, MarqueePhase, MarqueeSession, emit_marquee_overlay,
    hit_items_strict, rects_strictly_intersect,
};
pub use masonry::{AspectRatioBoxDesc, MasonryDesc, MasonryItem, emit_masonry};
pub use menu::{
    CONTEXT_MENU_ITEM_HEIGHT, MENU_ACRYLIC_SURFACE_OPACITY, MENU_BACKDROP_BLUR,
    MENU_FOOTER_CAPTION_FONT_SIZE, MENU_FOOTER_DIVIDER_HEIGHT, MENU_FOOTER_HEIGHT,
    MENU_FOOTER_KEYBOARD_BUTTON_SIZE, MENU_ICON_SIZE, MENU_ITEM_HEIGHT, MENU_ITEM_RADIUS,
    MENU_PANEL_PADDING, MENU_QUICK_ACTION_ICON_SIZE, MENU_QUICK_ACTION_LABEL_SIZE,
    MENU_QUICK_ACTION_MIN_WIDTH, MENU_QUICK_BAR_HEIGHT, MENU_RADIUS, MENU_SEPARATOR_HEIGHT,
    MENU_SLIDER_HEADER_HEIGHT, MENU_SLIDER_ITEM_HEIGHT, MENU_SLIDER_MIN_WIDTH,
    MENU_SLIDER_THUMB_DOT, MENU_SLIDER_THUMB_SIZE, MENU_SLIDER_TRACK_HEIGHT, MenuDesc, MenuFooter,
    MenuItem, MenuItemId, MenuItemRenderRow, MenuQuickAction, MenuQuickActionRender,
    MenuSliderSpec, MenuState, MenuWidget, SegmentOption, arbitrate_row_shortcut_aligned,
    emit_menu, emit_menu_with_quick_actions_and_footer_text_ctx,
    emit_menu_with_quick_actions_text_ctx, emit_menu_with_rows,
    emit_menu_with_rows_and_quick_actions, find_menu_item_by_id, find_menu_item_by_path,
    find_menu_item_by_path_mut, find_menu_item_path_by_id, measure_menu_width,
    measure_shortcut_column_width, menu_footer_keyboard_node, menu_footer_shortcut_popover_key,
    menu_item_node, menu_quick_action_node, place_submenu_rect, sanitize_menu_separators,
    set_menu_item_checked_by_id, set_menu_item_segment_by_id, set_menu_item_slider_value_by_id,
    submenu_panel_node,
};
pub use menubar::{
    MenuBarDesc, MenuBarItem, MenuBarKey, MenuBarState, MenuBarTokens, emit_menubar,
    emit_menubar_item, reduce_menubar_key,
};
pub use minimap::{
    MINIMAP_INSET, MinimapDesc, MinimapDisplayMode, MinimapItem, MinimapScrubMode, MinimapState,
    clip_polygon_rect, clip_polygon_unit_square, compute_inside_relative_pan_delta,
    compute_minimap_aspect_rect, compute_norm_scrub_pan, compute_rotated_viewport_polygon,
    emit_minimap, point_in_convex_quad,
};
pub use modal::{
    DraggableModalState, ModalDesc, ModalFocus, ModalOutput, ModalSizePreset, ModalWidget,
    emit_modal,
};
pub use multi_split::{
    MULTI_SPLIT_DIVIDER_SIZE, MULTI_SPLIT_GUTTER_SIZE, MultiSplitDesc, MultiSplitState,
    emit_multi_split, multi_split_gutter_node,
};
pub use navigation_view::{
    NAVIGATION_VIEW_BACK_BUTTON_ID, NAVIGATION_VIEW_BADGE_HEIGHT, NAVIGATION_VIEW_BADGE_WIDTH,
    NAVIGATION_VIEW_CHILD_INDENT, NAVIGATION_VIEW_COMPACT_PANE_LENGTH,
    NAVIGATION_VIEW_COMPACT_THRESHOLD_WIDTH, NAVIGATION_VIEW_CONTENT_CORNER_RADIUS,
    NAVIGATION_VIEW_EXPANDED_THRESHOLD_WIDTH, NAVIGATION_VIEW_HEADER_HEIGHT,
    NAVIGATION_VIEW_INDICATOR_HEIGHT, NAVIGATION_VIEW_INDICATOR_RADIUS,
    NAVIGATION_VIEW_INDICATOR_WIDTH, NAVIGATION_VIEW_ITEM_HEIGHT, NAVIGATION_VIEW_ITEM_MARGIN_Y,
    NAVIGATION_VIEW_OPEN_PANE_LENGTH, NAVIGATION_VIEW_OVERFLOW_BUTTON_ID,
    NAVIGATION_VIEW_OVERLAY_BLUR, NAVIGATION_VIEW_PANE_PADDING, NAVIGATION_VIEW_PANE_TOGGLE_ID,
    NAVIGATION_VIEW_SEARCH_BUTTON_ID, NAVIGATION_VIEW_SECTION_HEADER_HEIGHT,
    NAVIGATION_VIEW_SEPARATOR_HEIGHT, NAVIGATION_VIEW_SETTINGS_ID,
    NAVIGATION_VIEW_TOP_INDICATOR_HEIGHT, NAVIGATION_VIEW_TOP_INDICATOR_WIDTH,
    NAVIGATION_VIEW_TOP_PANE_HEIGHT, NavigationViewBackButtonVisible, NavigationViewDesc,
    NavigationViewDisplayMode, NavigationViewEvent, NavigationViewIcon, NavigationViewItem,
    NavigationViewItemHeader, NavigationViewItemSeparator, NavigationViewLayout,
    NavigationViewMenuItem, NavigationViewOutput, NavigationViewOverflowLabelMode,
    NavigationViewPaneDisplayMode, NavigationViewRow, NavigationViewRowKind, NavigationViewState,
    NavigationViewTitleBarSync, emit_navigation_view, navigation_view_row_node,
};
pub use node_graph::{
    ActiveWire, GraphNodeDesc, GraphWire, NODE_HEADER, NodeGraphOutput, NodeGraphState, PIN_RADIUS,
    PIN_SNAP, PIN_SPACING, PinHit, PinKind, PinSpec, WIRE_WIDTH, emit_node_graph, nearest_input,
};
pub use notice::{
    CustomContentSlot, DEFAULT_COMPACT_PILL_DURATION, DEFAULT_HISTORY_CAPACITY,
    DEFAULT_NOTICE_EXIT_DURATION, DEFAULT_NOTICE_MAX_VISIBLE, DEFAULT_PILL_ANCHOR,
    DEFAULT_STANDARD_CARD_DURATION, DEFAULT_STORM_MAX_PER_WINDOW, DEFAULT_STORM_WINDOW,
    DEFAULT_SYSTEM_STACK_ANCHOR, DEFAULT_TRANSIENT_ANCHOR, DEFAULT_WARNING_DURATION, DedupPolicy,
    NOTICE_ACCENT_BAR_WIDTH, NOTICE_ACTION_GAP, NOTICE_ACTION_HEIGHT, NOTICE_ACTION_MIN_WIDTH,
    NOTICE_ACTION_PAD_X, NOTICE_BODY_LINE_HEIGHT, NOTICE_BODY_SIZE, NOTICE_BUTTON_FONT_SIZE,
    NOTICE_CARD_MIN_HEIGHT, NOTICE_CLOSE_ICON_SIZE, NOTICE_CLOSE_SIZE, NOTICE_COMPACT_PILL_HEIGHT,
    NOTICE_COMPACT_PILL_MAX_WIDTH, NOTICE_COMPACT_PILL_MIN_WIDTH, NOTICE_CONTROL_RADIUS,
    NOTICE_DETAILS_DEFAULT_LABEL, NOTICE_DETAILS_HEIGHT, NOTICE_DETAILS_MIN_WIDTH,
    NOTICE_EXPAND_ROW_HEIGHT, NOTICE_ICON_GAP, NOTICE_ICON_SIZE, NOTICE_MORE_ROW_HEIGHT,
    NOTICE_PAD_X, NOTICE_PAD_Y, NOTICE_RADIUS, NOTICE_SECTION_GAP, NOTICE_STACK_GAP,
    NOTICE_STANDARD_CARD_WIDTH, NOTICE_SYSTEM_BANNER_DEFAULT_WIDTH, NOTICE_SYSTEM_BANNER_MAX_WIDTH,
    NOTICE_SYSTEM_BANNER_MIN_WIDTH, NOTICE_TITLE_BODY_GAP, NOTICE_TITLE_LINE_HEIGHT,
    NOTICE_TITLE_SIZE, NOTICE_VIEWPORT_MARGIN, NoticeAction, NoticeActionEmphasis,
    NoticeActionLayout, NoticeAnchor, NoticeCardLayout, NoticeChannel, NoticeControlStates,
    NoticeCustomSlot, NoticeEntry, NoticeGlyphSet, NoticeHitTarget, NoticeLifecycle, NoticeManager,
    NoticePriority, NoticePushOutcome, NoticeRenderOptions, NoticeRenderOutput, NoticeSeverity,
    NoticeStackLayout, NoticeStormPolicy, NoticeTick, NoticeVariant, NoticeWidgetState,
    NotificationHistoryEntry, NotificationHistoryFilter, NotificationHistoryStore,
    default_archive_to_history, default_notice_duration, default_notice_severity_icon,
    effective_action_emphasis, emit_notice, emit_notice_with_layout, estimate_notice_text_width,
    is_notice_details_only, is_notice_expandable, is_notice_expandable_with,
    is_primary_notice_anchor, layout_notice_actions, layout_notice_card, layout_notice_card_with,
    measure_notice_action_width, measure_notice_height_with, measure_notice_size,
    measure_notice_size_with, measure_notice_width, measure_notice_width_with,
    normalize_notice_actions, notice_action_node, notice_anchor_from_toast_anchor,
    notice_close_node, notice_copy_node, notice_copy_text, notice_custom_slot_node,
    notice_details_node, notice_entry_selectable_lines, notice_expand_label, notice_expand_node,
    notice_max_body_scroll, notice_max_height, wrap_notice_text_ranges,
};
pub use number_input::{
    NUMBER_PADDING, NUMBER_RADIUS, NumberInputDesc, NumberInputState, NumberMode, SPIN_WIDTH,
    emit_number_input, evaluate_expression, format_number, number_text_rect, round_to,
    spin_down_rect, spin_up_rect,
};
pub use overlay::{
    ACRYLIC_OVERLAY_RADIUS, ACRYLIC_OVERLAY_SHADOW, ACRYLIC_SURFACE_GLAZE_OPACITY,
    ANCHORED_FLYOUT_DEFAULT_BLUR, ANCHORED_FLYOUT_DEFAULT_SURFACE_OPACITY, AcrylicPreset,
    AnchoredFlyoutFrame, AnchoredFlyoutStyle, BackdropRequest, DEFAULT_NESTED_HOVER_GRACE_MS,
    FixedRowVirtualWindow, NESTED_HOVER_BRIDGE_TOLERANCE, NestedHoverPopoverState, OverlayEntry,
    OverlayEscapeFilter, OverlayEscapeOutcome, OverlayGroupId, OverlayKind, OverlayLayerKind,
    OverlayMotionKind, OverlayPaddingPreset, OverlayStack, POPUP_GAP, PlacedPopup, Placement,
    PopupPlacement, ResolvedOverlayMotion, TOOLTIP_VIEWPORT_MARGIN, nested_hover_bridge_rect,
    place_adaptive_popup, place_combo_popup, place_tooltip_in_window,
};
pub use pagination::{
    PAGINATION_MAX_PAGE_SLOTS, PAGINATION_SLOT_GAP, PAGINATION_SLOT_PAD, PAGINATION_TOTAL_SLOTS,
    PaginationDesc, PaginationState, PaginationStyle, emit_pagination,
};
pub use panel_stack::{
    DragHandleVisibility, PANEL_STACK_BODY_SKIP_EPSILON, PANEL_STACK_CARD_GAP,
    PANEL_STACK_CHEVRON_SIZE, PANEL_STACK_CORNER_RADIUS, PANEL_STACK_DEFAULT_FLEX_MIN_HEIGHT,
    PANEL_STACK_DEFAULT_FLEX_WEIGHT, PANEL_STACK_DRAG_HANDLE_SIZE, PANEL_STACK_HEADER_BALANCED,
    PANEL_STACK_HEADER_COMPACT, PANEL_STACK_HEADER_SPACIOUS, PANEL_STACK_ICON_SIZE,
    PANEL_STACK_MENU_COLLAPSE_ALL, PANEL_STACK_MENU_EXCLUSIVE, PANEL_STACK_MENU_EXPAND_ALL,
    PANEL_STACK_MENU_RESET_ORDER, PanelSizing, PanelStackDensity, PanelStackHeaderAction,
    PanelStackHeaderState, PanelStackHeaderWidget, PanelStackItem, PanelStackLabels,
    PanelStackMenuAction, PanelStackMenuContext, PanelStackPointerOutcome, PanelStackState,
    PanelStackVariant, build_panel_stack_context_menu, build_panel_stack_context_menu_footer,
    emit_panel_stack_header, is_panel_stack_dragging, parse_panel_reorder_command,
    sanitize_flex_weights,
};
pub use pin_input::{PinInputDesc, PinInputState, emit_pin_input};
pub use popconfirm::{PopconfirmDesc, emit_popconfirm};
pub use popover::{PopoverDesc, PopoverOutput, PopoverWidget, emit_popover};
pub use procedural_grid::{GridPatternMode, ProceduralGridDesc, emit_procedural_grid};
pub use progress::{
    PROGRESS_RATE, ProgressDesc, ProgressKind, ProgressState, ProgressTokens, RING_SEGMENTS,
    emit_progress,
};
pub use property_grid::{
    PropertyDesc, PropertyGridDesc, PropertyGridState, PropertyGridTokens, PropertyKind,
    PropertyRowLayout, PropertySection, PropertyValue, emit_property_grid,
};
pub use radio::{
    RadioDesc, RadioGroupDesc, RadioGroupKey, RadioGroupOutcome, RadioTokens, reduce_radio_group,
};
pub use rating::{
    RATING_STAR_FILLED_GLYPH, RATING_STAR_OUTLINE_GLYPH, RatingDesc, RatingState, emit_rating,
    render_rating_with_text,
};
pub use reorderable_list::{
    REORDER_CARD_STACK_GAP, REORDER_GHOST_BAR_HEIGHT, REORDER_GHOST_BAR_MAX_WIDTH,
    REORDER_GHOST_BAR_RADIUS, REORDER_HANDLE_ACTIVE_OPACITY, REORDER_HANDLE_ICON_GAP,
    REORDER_HANDLE_INSET_X, REORDER_HANDLE_REST_OPACITY, REORDER_HANDLE_SLOT_HEIGHT,
    REORDER_HANDLE_SLOT_WIDTH, REORDER_INSERTION_LINE_HEIGHT, REORDER_TEXT_BASELINE_X,
    ReorderDirection, ReorderGhostBarWidget, ReorderHandleSlotWidget, ReorderInsertionLineWidget,
    ReorderKeyboardGrab, ReorderMove, ReorderOutcome, ReorderableCardDrag,
    ReorderableListController, ReorderableListState, reorder_command_intent_key,
    reorder_ghost_overlay_key, reorder_grab_cancel_key, reorder_grab_toggle_key,
    reorder_handle_key, reorder_insertion_line_key, reorder_item_scope_key,
    reorder_item_wrapper_key, reorder_live_region_key, stable_reorder_item_id,
};
pub use rich_text::{
    BlockKind, HEADING_SCALE, RICH_TEXT_SIZE, RichBlock, RichDocument, RichTextDesc,
    emit_rich_text, parse_markdown,
};
pub use rich_text_line::{
    ColoredGlyphQuad, RICH_TEXT_LINE_DEFAULT_SIZE, RichTextLineDesc, SpanDecoration,
    emit_rich_text_line,
};
pub use ruler::{
    GuideAxis, GuideLine, RULER_BAND, RULER_MIN_STEP, RULER_MINOR_PER_MAJOR, RulerDesc,
    RulerOutput, RulerState, emit_rulers, nice_step,
};
pub use scroll::{
    AUTO_SCROLL_ANCHOR_RADIUS, AUTO_SCROLL_DEADZONE_RADIUS, AUTO_SCROLL_DRAG_THRESHOLD,
    AUTO_SCROLL_MAX_SPEED, AnchoredZoomStep, AutoScrollAxes, AutoScrollDirection,
    DEFAULT_EDGE_AUTOSCROLL_INNER_MAX_SPEED_DP_S, DEFAULT_EDGE_AUTOSCROLL_MARGIN_DP,
    DEFAULT_EDGE_AUTOSCROLL_MIN_SPEED_DP_S, DEFAULT_EDGE_AUTOSCROLL_OUTER_MAX_SPEED_DP_S,
    DEFAULT_SMOOTH_WHEEL_EPSILON, DEFAULT_SMOOTH_WHEEL_OMEGA, EdgeAutoScrollConfig, EdgeScrollAxes,
    LogicalScrollBarDesc, LogicalScrollbar, OverscrollBehavior, PersistKey, SCROLLBAR_EDGE_INSET,
    SCROLLBAR_EXPANDED_OPACITY, SCROLLBAR_HORIZONTAL_THUMB_HIT_MASK,
    SCROLLBAR_HORIZONTAL_TRACK_HIT_MASK, SCROLLBAR_IDLE_OPACITY, SCROLLBAR_THUMB_IDLE_WIDTH,
    SCROLLBAR_THUMB_WIDTH, SCROLLBAR_TRACK_CAPSULE_OPACITY, SCROLLBAR_VERTICAL_THUMB_HIT_MASK,
    SCROLLBAR_VERTICAL_TRACK_HIT_MASK, SCROLLBAR_WIDTH, ScrollAxis, ScrollBarDesc, ScrollBarOutput,
    ScrollBarStyle, ScrollBarVisibility, ScrollPersistence, ScrollPointerEvent, ScrollState,
    ScrollViewDesc, ScrollViewOutput, ScrollViewWidget, ScrollableArea, ScrollbarAxis,
    SmoothWheel2D, SmoothWheelConfig, SmoothWheelHandler, VirtualWindow,
    build_auto_scroll_anchor_output, compute_anchored_zoom_pan,
    compute_anchored_zoom_scroll_offset, compute_auto_scroll_velocity, compute_edge_autoscroll_2d,
    compute_edge_autoscroll_velocity_2d, emit_logical_scrollbar, emit_scroll_view, emit_scrollbar,
    scrollbar_thumb_node, scrollbar_track_node, synthesize_scrollable_area_scrollbars,
    update_virtual_list,
};
pub use search_box::{
    CompletionMode, ResolvedSearchItem, SEARCH_BOX_DEFAULT_COLLAPSE_WIDTH,
    SEARCH_BOX_DEFAULT_HISTORY_CAP, SEARCH_BOX_DISMISS_GUARD_MS, SEARCH_BOX_POINTER_DEADZONE_PX,
    SEARCH_BOX_POPUP_PADDING, SEARCH_BOX_POPUP_RADIUS, SEARCH_BOX_RADIUS, SEARCH_BOX_ROW_HEIGHT,
    SearchBoxDesc, SearchBoxEscapeStage, SearchBoxEvent, SearchBoxKey, SearchBoxMode,
    SearchBoxOutcome, SearchBoxState, SearchBoxVisual, SearchHistoryEntry, SearchItem,
    SearchItemKind, SearchSelectionMode, SearchSource, SearchVisibility,
    build_search_row_rich_text, emit_search_box, emit_search_box_with_shaper, reduce_search_box,
    search_box_clear_node, search_box_history_delete_node, search_box_overlay_key,
    search_box_row_node, search_box_scroll_node,
};
pub use segmented::{
    SegmentedDesc, SegmentedKey, SegmentedState, SegmentedTokens, segmented_slot_node,
};
pub use select::{SelectDesc, SelectState, SelectWidget, emit_select};
pub use skeleton::{
    DEFAULT_LOADING_DELAY_MS, DEFAULT_LOADING_MIN_VISIBLE_MS, LOADING_ENTRANCE_OFFSET_Y,
    LoadingGateConfig, LoadingGatePhase, LoadingGateState, LoadingPlaceholder, LoadingRevealMode,
    LoadingTier, LoadingTierPolicy, LoadingVisualStrategy, SKELETON_ACTIVE_DUTY,
    SKELETON_DEFAULT_WAVE_SPAN_PX, SKELETON_PERIOD, SKELETON_SHIMMER, SKELETON_SHIMMER_BAND_PX,
    SKELETON_SHIMMER_EXPONENT, SkeletonBlockSpec, SkeletonDesc, SkeletonPreset, SkeletonState,
};
pub use slider::{Orientation, SliderDesc, SliderOrientation, SliderTokens};
pub use soft_wrap::{
    SOFT_WRAP_SAFETY_MARGIN_COLS, SoftWrapLayout, SoftWrapMode, SoftWrapStrategy, VirtualImeWrap,
    VisualCursorPos, VisualSubLine, compute_soft_wrap_max_cols, grapheme_display_cols,
    subline_visual_cols_up_to, wrap_line_bytes, wrap_line_str,
};
pub use spinner::{
    LoadingOverlayDesc, SPINNER_PERIOD, SpinnerDesc, SpinnerState, emit_loading_overlay,
    emit_spinner,
};
pub use split_button::{
    DROPDOWN_WIDTH, SplitButtonDesc, SplitButtonState, emit_split_button,
    emit_split_button_with_glyphs,
};
pub use split_pane::{
    SPLIT_DEFAULT_MAX_RATIO, SPLIT_DEFAULT_MIN_PANE_EXTENT, SPLIT_DEFAULT_MIN_RATIO,
    SPLIT_MIN_PANE, SPLIT_OPEN_PANE, SplitKey, SplitLayout, SplitPane, SplitPaneDesc,
    SplitPaneState, SplitPaneTokens, SplitSide, emit_split_pane, emit_split_pane_panes,
    emit_split_pane_with_gutter, reduce_split_key,
};
pub use splitter_bar::{
    SPLIT_DIVIDER, SPLIT_HANDLE, SplitGripStyle, SplitterBar, SplitterBarDesc, SplitterBarState,
    SplitterBarTokens, SplitterLineAlign, emit_splitter_bar, splitter_cursor,
};
pub use stepper::{StepItem, StepStatus, StepperDesc, StepperOrientation, emit_stepper};
pub use switch::{CONTROL_LAYER, SwitchDesc, SwitchLayout, SwitchTokens};
pub use table::{
    AlignX as TableAlignX, ColumnSpec, RowWindow, SortDir, TableDesc, TableRow, TableState,
    TableTokens, emit_table,
};
pub use tabs::{
    TAB_ADD_DROPDOWN_WIDTH, TAB_ADD_GAP, TAB_ADD_HEIGHT, TAB_ADD_SPLIT_DIVIDER_GAP,
    TAB_ADD_SPLIT_DIVIDER_W, TAB_ADD_WIDTH, TAB_CLOSE, TAB_CLOSE_HIT_SIZE, TAB_MAX_WIDTH,
    TAB_MIN_WIDTH, TAB_SHELL_CORNER_RADIUS, TAB_SHELL_ITEM_HEIGHT, TAB_SHELL_LEFT_INSET,
    TAB_SHELL_TOP_INSET, TAB_STRIP_HEIGHT, TAB_TEAR_OFF_THRESHOLD, TabDragSession, TabItem,
    TabViewEvent, TabViewStyle, TabWidthMode, TabsDesc, TabsKey, TabsState, TabsTokens, emit_tab,
    emit_tab_close, emit_tabs_add, emit_tabs_add_dropdown, emit_tabs_strip,
    emit_tabs_with_action_control_states, emit_tabs_with_control_states,
    emit_tabs_with_split_add_control_states, reduce_tabs_key, tab_add_dropdown_node, tab_add_node,
    tab_close_node, tab_item_node, tab_leading_action_node, tab_trailing_action_node,
};
pub use tag_input::{
    TAG_CLOSE, TAG_GAP, TAG_HEIGHT, TAG_INSET, TAG_PADDING, TAG_RADIUS, TagInputDesc,
    TagInputOutcome, TagInputState, TagKey, TagLayout, emit_tag_input, layout_tags,
    render_tag_input_with_blink,
};
pub use terminal_view::{
    ConsoleBuffer, ConsoleFilter, ConsoleLine, LogLevel, LogStream, TERMINAL_LINE_HEIGHT,
    TerminalSearchMatch, TerminalViewDesc, TerminalViewState, emit_terminal_view,
    emit_terminal_view_with_colored_glyphs, emit_terminal_view_with_glyphs,
};
pub use text_area::{
    AREA_PADDING, AREA_RADIUS, AreaLine, TextAreaDesc, TextAreaState, TextAreaVisual,
    emit_text_area, logical_lines,
};
pub use text_input::{
    DEFAULT_CARET_BLINK_MS, TextEditState, TextInputDesc, TextInputEvent, TextInputOutcome,
    TextInputVisual, TextInputWidget, caret_blink_visible, emit_text_input, reduce_text_input,
};
pub use time_picker::{TimePickerDesc, TimePickerState, TimeValue, emit_time_picker};
pub use timeline::{TimelineDesc, TimelineItem, emit_timeline};
pub use timeline_track::{Keyframe, TimelineTrackDesc, TimelineTrackState, emit_timeline_track};
pub use toast::{
    TOAST_ACTION_SIZE, TOAST_CLOSE_ICON_SIZE, TOAST_CLOSE_SIZE, TOAST_COLLAPSED_MAX_HEIGHT,
    TOAST_COLLAPSED_MAX_LINES, TOAST_COMPACT_HEIGHT, TOAST_CONTROL_RADIUS,
    TOAST_DEFAULT_MAX_VISIBLE, TOAST_DETAILS_ONLY_CHARS, TOAST_DURATION_MS,
    TOAST_EXPANDED_MAX_HEIGHT, TOAST_ICON_SIZE, TOAST_MIN_MULTI_HEIGHT, TOAST_MORE_ROW_HEIGHT,
    TOAST_RADIUS, TOAST_SCROLLBAR_WIDTH, TOAST_SLIDE_IN, TOAST_SLIDE_OUT, TOAST_WIDTH, ToastAnchor,
    ToastControlStates, ToastEntry, ToastLayout, ToastLifecycle, ToastOutput, ToastSpring,
    ToastStack, ToastTick, emit_toast, render_toast_with_button_glyphs, severity_duration_ms,
    toast_action_node, toast_close_node, toast_copy_node, toast_details_node, toast_expand_node,
};
pub use toggle_button::{
    ToggleButtonDesc, ToggleButtonState, emit_toggle_button, emit_toggle_button_with_glyphs,
};
pub use toolbar::{
    StatusAlign, StatusBarDesc, StatusSegment, ToolbarDesc, ToolbarItem, ToolbarItemKind,
    ToolbarLayout, ToolbarOverflowMenuItem, ToolbarOverflowMenuLayout, ToolbarState, ToolbarTokens,
    emit_status_bar, emit_status_segment, emit_toolbar, emit_toolbar_item, emit_toolbar_overflow,
    emit_toolbar_overflow_menu,
};
pub use tooltip::{
    TOOLTIP_BORDER_WIDTH, TOOLTIP_DELAY_MS, TOOLTIP_FONT_SIZE, TOOLTIP_LINE_HEIGHT,
    TOOLTIP_MAX_WIDTH, TOOLTIP_PADDING, TOOLTIP_RADIUS, TOOLTIP_SHADOW, TOOLTIP_WARMUP_MS,
    TooltipDelay, TooltipDesc, TooltipLayout, TooltipPadding, TooltipState, TooltipWidget,
    emit_tooltip, wrap_text,
};
pub use tour::{
    TourAction, TourDesc, TourState, TourStep, classify_tour_click, emit_tour, tour_bubble_rect,
};
pub use transfer::{TransferDesc, TransferItem, TransferState, emit_transfer};
pub use transfer_stage::{
    TRANSFER_STAGE_DEFAULT_HEIGHT, TRANSFER_STAGE_FLYER_SLOTS, TRANSFER_STAGE_MIN_WIDTH,
    TRANSFER_STAGE_SHEET_SLOTS, TransferEndpoint, TransferPace, TransferStageDesc,
    TransferStagePhase, TransferStageState, emit_transfer_stage, emit_transfer_stage_with_shaper,
};
pub use tree_table::{
    TREE_TABLE_HEADER_HEIGHT, TREE_TABLE_ROW_HEIGHT, TreeTableDesc, TreeTableRow, TreeTableState,
    emit_tree_table, emit_tree_table_with_glyphs,
};
pub use tree_view::{
    RevealAlign, ScrollBehavior, SubtreeTransition, TREE_CHEVRON_COLLAPSED_ANGLE_DEG,
    TREE_CHEVRON_EXPANDED_ANGLE_DEG, TREE_CHEVRON_MOTION,
    TREE_CONTEXT_MENU_EXPAND_DEPTH_SUBMENU_ID, TREE_CONTEXT_MENU_MAX_INLINE_DEPTH,
    TREE_DIVIDER_HEIGHT, TREE_FONT_SIZE, TREE_FONT_SIZE_DENSE, TREE_ICON_GAP, TREE_ICON_SIZE,
    TREE_INDENT_COMPRESS_CAP_DEPTH, TREE_INDENT_COMPRESS_LINEAR_MAX_DEPTH,
    TREE_LOADING_SKELETON_ROWS, TREE_LOADING_SKELETON_WIDTH_RATIOS, TREE_REVEAL_HORIZONTAL_MARGIN,
    TREE_ROW_COMPACT, TREE_ROW_DENSE, TREE_SUBTREE_COLLAPSE_MOTION, TREE_SUBTREE_EXPAND_MOTION,
    TREE_SUBTREE_FADE_MOTION, TREE_SUBTREE_SLIDE_OFFSET_Y, TREE_TRAILING_ICON_SIZE,
    TreeCollapsingRowLayout, TreeCollapsingSnapshotRow, TreeContextMenuContext,
    TreeContextMenuLabel, TreeIndentPolicy, TreeRevealOptions, TreeRow, TreeRowBadge, TreeRowIcon,
    TreeRowLabelSpan, TreeRowOptions, TreeRowRenderEffect, TreeRowStatusDot, TreeSkeletonRowLayout,
    TreeViewContextAction, TreeViewDensity, TreeViewDesc, TreeViewDropTarget, TreeViewEvent,
    TreeViewRow, TreeViewState, TreeViewTokens, build_tree_context_menu_items,
    default_tree_context_menu_label, emit_tree_background, emit_tree_background_with_hit,
    emit_tree_horizontal_scrollbar, emit_tree_row, emit_tree_row_divider, emit_tree_row_with_icon,
    emit_tree_row_with_options, emit_tree_scrollbar, emit_tree_skeleton_row, resolve_tree_row_hit,
    tree_chevron_points, tree_row_depth_badge_rect, tree_row_label_max_width, tree_row_label_x,
    tree_row_label_x_with_scroll, tree_row_trailing_icon_rect, tree_toggle_node,
};
pub use virtual_masonry::{
    MasonryDropTarget, VirtualMasonryDesc, VirtualMasonryDragState, VirtualMasonryState,
    emit_virtual_masonry,
};
pub use virtual_views::{
    FixedVirtualList, VariableVirtualList, VariableWindow, VirtualRowTokens, emit_virtual_row,
    emit_virtual_row_with_phase,
};
pub use watermark::{WatermarkDesc, emit_watermark};
pub use wizard_steps::{
    WIZARD_STEP_CONNECTOR_CLEARANCE, WIZARD_STEP_CONNECTOR_THICKNESS, WIZARD_STEP_HIT_MIN_WIDTH,
    WIZARD_STEP_MIN_SLOT_WIDTH, WIZARD_STEP_NODE_CENTER_Y, WIZARD_STEP_NODE_DIAMETER,
    WIZARD_STEP_RING_DIAMETER, WIZARD_STEP_TITLE_CURRENT_SIZE, WIZARD_STEP_TITLE_GAP,
    WIZARD_STEP_TITLE_HEIGHT, WIZARD_STEP_TITLE_SIZE, WIZARD_STEPS_HEIGHT,
    WIZARD_STEPS_LOCKED_OPACITY, WIZARD_STEPS_MAX_SLOTS, WizardStep, WizardStepInteraction,
    WizardStepSlot, WizardStepStatus, WizardStepsDesc, WizardStepsKeyOutcome, WizardStepsLayout,
    WizardStepsOverflow, WizardStepsState, emit_wizard_steps, emit_wizard_steps_with_shaper,
    wizard_step_node,
};

pub use calendar_date_picker::{
    CALENDAR_DATE_PICKER_HEIGHT, CalendarDatePickerDesc, CalendarDatePickerState,
    calendar_icon_node, emit_calendar_date_picker,
};
pub use date_picker_wheel::{
    DATE_PICKER_WHEEL_TRIGGER_HEIGHT, DatePickerColumnOrder, DatePickerMonthFormat,
    DatePickerWheelDesc, DatePickerWheelState, WheelColumn, emit_date_picker_wheel,
};
pub use drop_down_button::{
    DROP_DOWN_BUTTON_CHEVRON_INSET, DROP_DOWN_BUTTON_HEIGHT, DROP_DOWN_BUTTON_RADIUS,
    DropDownButtonDesc, DropDownButtonKey, DropDownButtonState, emit_drop_down_button,
};
pub use hyperlink_button::{
    HYPERLINK_BUTTON_HEIGHT, HYPERLINK_RADIUS, HyperlinkButtonDesc, emit_hyperlink_button,
};
pub use password_box::{
    MASK_CHAR, PasswordBoxDesc, PasswordBoxState, emit_password_box, reveal_button_node,
};
pub use repeat_button::{
    DEFAULT_REPEAT_DELAY_MS, DEFAULT_REPEAT_INTERVAL_MS, REPEAT_BUTTON_HEIGHT,
    REPEAT_BUTTON_RADIUS, RepeatButtonDesc, RepeatButtonState, emit_repeat_button,
};
pub use toggle_split_button::{
    TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH, TOGGLE_SPLIT_DROPDOWN_WIDTH, TOGGLE_SPLIT_HEIGHT,
    TOGGLE_SPLIT_ICON_GAP, TOGGLE_SPLIT_ICON_SIZE, TOGGLE_SPLIT_PADDING_X, TOGGLE_SPLIT_RADIUS,
    ToggleSplitButtonDesc, ToggleSplitButtonState, ToggleSplitKey, ToggleSplitPart,
    emit_toggle_split_button, render_toggle_split_button_with_part_states,
    toggle_split_dropdown_node, toggle_split_main_node,
};

pub use animated_icon::{AnimatedIconDesc, AnimatedIconState, emit_animated_icon};
pub use animated_visual_player::{
    AnimatedVisualPlayerDesc, emit_animated_visual_player, emit_animated_visual_player_with_shaper,
};
pub use app_bar_element_container::{
    AppBarElementContainerDesc, emit_app_bar_element_container,
    emit_app_bar_element_container_with_shaper,
};
pub use app_window::{AppWindowDesc, emit_app_window, emit_app_window_with_shaper};
pub use bitmap_icon::{BitmapIconDesc, emit_bitmap_icon};
pub use canonical::{
    BASELINE_COUNT, COMMUNITY_COUNT, ControlCategory, ControlClass, ControlOrigin, ControlRoadmap,
    ControlRoadmapEntry, ControlStatus, EXCLUSIVE_COUNT, EXCLUSIVE_NATIVE_COUNT,
    HOST_OR_HARDWARE_DEPENDENT_COUNT, INTERNAL_PRIMITIVE_COUNT, NO_UPSTREAM_WINUI3_PACKAGE_COUNT,
    OverflowStrategy, ParityCoverage, REFERENCE_BACKED_COUNT, RoadmapTier, WidgetCapabilities,
};
pub use canvas_panel::{
    CanvasChild, CanvasPanelDesc, emit_canvas_panel, emit_canvas_panel_with_shaper,
};
pub use capture_element::{
    CaptureElementDesc, emit_capture_element, emit_capture_element_with_shaper,
};
pub use chart_wasdk::{ChartWasdkDesc, emit_chart_wasdk, emit_chart_wasdk_with_shaper};
pub use content_presenter::{
    ContentPresenterDesc, emit_content_presenter, emit_content_presenter_with_shaper,
};
pub use frame::{
    FrameDesc, NavigationAxis, NavigationTransitionInfo, PageTransitionFrame, PageTransitionState,
    PageTransitionTransform, TransitionMode, emit_frame, emit_frame_with_shaper,
    infer_horizontal_transition, infer_navigation_transition, infer_vertical_transition,
};
pub use grid_panel::{
    GridCell, GridPanelDesc, GridTrack, emit_grid_panel, emit_grid_panel_with_shaper,
    solve_grid_cells,
};
pub use i18n::{BuiltinWidgetLabels, Locale, global_locale, set_global_locale};
pub use image_icon::{ImageIconDesc, emit_image_icon};
pub use ink_canvas::{InkCanvasDesc, emit_ink_canvas, emit_ink_canvas_with_shaper};
pub use ink_presenter::{InkPresenterDesc, emit_ink_presenter};
pub use items_control::{ItemsControlDesc, emit_items_control, emit_items_control_with_shaper};
pub use items_repeater::{ItemsRepeaterDesc, emit_items_repeater, emit_items_repeater_with_shaper};
pub use lottie_visual_source::{
    LottieVisualSourceDesc, emit_lottie_visual_source, emit_lottie_visual_source_with_shaper,
};
pub use map_control::{MapControlDesc, emit_map_control, emit_map_control_with_shaper};
pub use media_player_element::{
    MediaPlayerElementDesc, emit_media_player_element, emit_media_player_element_with_shaper,
};
pub use parallax_view::{ParallaxViewDesc, emit_parallax_view, emit_parallax_view_with_shaper};
pub use path_icon::{PathIconDesc, emit_path_icon};
pub use path_picker::{
    PATH_PICKER_BROWSE_BUTTON_WIDTH, PATH_PICKER_COMPACT_BREAKPOINT,
    PATH_PICKER_DROP_SUMMARY_MIN_WIDTH, PATH_PICKER_DROP_TWO_LINE_MIN_HEIGHT,
    PATH_PICKER_EXPANDED_BREAKPOINT, PATH_PICKER_GAP, PathPickerCompletionEvent,
    PathPickerCompletionState, PathPickerDesc, PathPickerDropRejection, PathPickerDropVisualState,
    PathPickerDropZoneDesc, PathPickerDropdownMode, PathPickerLabels, PathPickerMode,
    PathPickerPayloadCompatibility, PathPickerStandbyOutlineDesc, PathValidationError,
    PathValidationOptions, PathValidationStatus, append_subdir_if_missing,
    emit_path_picker_drop_zone, emit_path_picker_standby_outline,
    evaluate_path_picker_payload_compatibility, evaluate_path_status,
    evaluate_path_status_with_options, format_extension_list, normalize_accept_extensions,
    normalize_path_input, path_matches_accept_extensions, resolve_path_picker_compact,
    validate_path, validate_path_with_options,
};
pub use radio_buttons::{
    RadioButtonsDesc, emit_radio_buttons, emit_radio_buttons_with_shaper, reduce_radio_buttons_key,
};
pub use relative_panel::{
    RelativeAnchor, RelativeChild, RelativePanelDesc, emit_relative_panel,
    emit_relative_panel_with_shaper, solve_relative_children,
};
pub use rich_text_block_overflow::{
    RichTextBlockOverflowDesc, emit_rich_text_block_overflow,
    emit_rich_text_block_overflow_with_shaper,
};
pub use scroll_presenter::{
    ScrollPresenterDesc, emit_scroll_presenter, emit_scroll_presenter_with_shaper,
};
pub use scroll_viewer::{ScrollViewerDesc, emit_scroll_viewer, emit_scroll_viewer_with_shaper};
pub use semantic_zoom::{
    SemanticZoomDesc, SemanticZoomView, emit_semantic_zoom, emit_semantic_zoom_with_shaper,
};
pub use split_menu_flyout_item::{
    SplitMenuFlyoutItemDesc, emit_split_menu_flyout_item, emit_split_menu_flyout_item_with_shaper,
};
pub use swap_chain_panel::{
    SwapChainPanelDesc, emit_swap_chain_panel, emit_swap_chain_panel_with_shaper,
};
pub use symbol_icon::{SymbolIconDesc, emit_symbol_icon, emit_symbol_icon_with_shaper};
pub use table_view_wasdk::{
    TableViewWasdkDesc, emit_table_view_wasdk, emit_table_view_wasdk_with_shaper,
};
pub use text_block::{TextBlockDesc, emit_text_block, emit_text_block_with_shaper};
pub use title_bar_widget::{
    TitleBarWidgetDesc, emit_title_bar_widget, emit_title_bar_widget_with_shaper,
};
pub use two_pane_view::{
    TwoPaneViewDesc, TwoPaneViewMode, emit_two_pane_view, emit_two_pane_view_with_shaper,
    solve_two_pane_rects,
};
pub use variable_sized_wrap_grid::{
    VariableSizedWrapGridDesc, WrapGridTile, emit_variable_sized_wrap_grid,
    emit_variable_sized_wrap_grid_with_shaper, solve_wrap_grid_tiles,
};
pub use viewbox::{
    ViewboxDesc, ViewboxStretch, emit_viewbox, emit_viewbox_with_shaper, solve_viewbox_content_rect,
};
pub use web_view_2::{WebView2Desc, emit_web_view_2, emit_web_view_2_with_shaper};

// 扩展控件（P1 / P2）：WinUI 3 官方核心控件与 Community Toolkit 选补控件。
pub use annotated_scroll_bar::{AnnotatedScrollBarDesc, emit_annotated_scroll_bar};
pub use app_bar::{
    AppBarButtonDesc, AppBarSeparatorDesc, AppBarToggleButtonDesc, emit_app_bar_button,
    emit_app_bar_separator, emit_app_bar_toggle_button,
};
pub use blade_view::{BladeViewDesc, emit_blade_view};
pub use command_bar_flyout::{CommandBarFlyoutDesc, emit_command_bar_flyout};
pub use custom_viewport::{
    CUSTOM_VIEWPORT_DEFAULT_Z, CUSTOM_VIEWPORT_RADIUS, CustomViewportDesc, ViewportId,
    clamp_render_scale, compute_viewport_physical_extent, emit_custom_viewport,
};
pub use grid_view::{GridViewDesc, emit_grid_view, reduce_grid_view_key};
pub use headered_content::{HeaderedContentDesc, emit_headered_content};
pub use image_cropper::{ImageCropperDesc, emit_image_cropper};
pub use items_view::{ItemsLayout, ItemsViewDesc, emit_items_view};
pub use list_box::{ListBoxDesc, emit_list_box, reduce_list_box_key};
pub use orbit_view::{OrbitViewDesc, emit_orbit_view};
pub use pixel_inspector::{
    PixelInspectorDesc, PixelSample, emit_pixel_inspector, emit_pixel_inspector_with_shaper,
};
pub use radial_gauge::{RadialGaugeDesc, emit_radial_gauge};
pub use range_selector::{RangeSelectorDesc, emit_range_selector};
pub use refresh_container::{RefreshContainerDesc, emit_refresh_container};
pub use rich_edit_box::{
    RICH_EDIT_PADDING_X, RICH_EDIT_PADDING_Y, RICH_EDIT_RADIUS, RichEditBoxDesc, emit_rich_edit_box,
};
pub use swipe_control::{SwipeControlDesc, SwipeSide, emit_swipe_control};
pub use teaching_tip::{TeachingTipDesc, TeachingTipTail, emit_teaching_tip};
pub use viewport_2d::{
    VIEWPORT_2D_ABSOLUTE_MIN_ZOOM, VIEWPORT_2D_DEFAULT_MAX_ZOOM, VIEWPORT_2D_DEFAULT_MIN_ZOOM,
    VIEWPORT_2D_DEFAULT_Z, VIEWPORT_2D_PIXEL_GRID_MIN_ZOOM, VIEWPORT_2D_TRANSITION_SECS,
    Viewport2DController, Viewport2DDesc, Viewport2DSnapshot, compute_viewport_2d_min_zoom,
    emit_viewport_2d, emit_viewport_2d_with_shaper,
};
pub use viewport_stage::{
    CanvasViewportSpec, CanvasWorldKind, DividerTarget, InteractionPolicy, MAX_STAGE_PANES,
    STAGE_MAX_WEIGHT, STAGE_MIN_PANE_HEIGHT_DP, STAGE_MIN_PANE_WIDTH_DP, STAGE_MIN_WEIGHT,
    STAGE_NARROW_FOCUS_THRESHOLD_DP, STAGE_SIBLING_OVERLAP_TOLERANCE_PX, SolvedDivider,
    SolvedPaneRect, SolvedStageLayout, StageAxis, StageBand, StageLayout, StagePaneId, StagePreset,
    ViewportBackdropEffect, ViewportEffect, ViewportFilterMode, ViewportStage, ViewportTilingMode,
    compute_overview_red_box,
};

// ---------------------------------------------------------------------------
// WinUI 3 规范名类型别名（扩展期）
//
// 目录枚举已统一使用 WinUI 3 官方规范名；下列别名保留为公开 API 的官方入口，
// 让差分器、展台与后续工单可以直接用规范名书写描述符类型，底层描述符类型名
// 继续沿用历史模块命名。
// ---------------------------------------------------------------------------

/// WinUI 3 `CheckBox` 的规范名别名。
pub type CheckBoxDesc = CheckboxDesc;
/// WinUI 3 `ToggleSwitch` 的规范名别名。
pub type ToggleSwitchDesc = SwitchDesc;
/// WinUI 3 `ToggleSwitch` 布局别名。
pub type ToggleSwitchLayout = SwitchLayout;
/// WinUI 3 `ToggleSwitch` 令牌别名。
pub type ToggleSwitchTokens = SwitchTokens;
/// WinUI 3 `ComboBox`（不可编辑下拉）的规范名别名。
pub type ComboBoxDesc = SelectDesc;
/// WinUI 3 `ComboBox` 状态别名。
pub type ComboBoxState = SelectState;
/// WinUI 3 `ComboBox (IsEditable = true)` 的规范名别名。
pub type ComboBoxEditableDesc = ComboboxDesc;
/// WinUI 3 `TextBox` 的规范名别名。
pub type TextBoxDesc = TextInputDesc;
/// WinUI 3 `TextBox (AcceptsReturn = true)` 的规范名别名。
pub type TextBoxAreaDesc = TextAreaDesc;
/// WinUI 3 `RadioButton` 的规范名别名。
pub type RadioButtonDesc = RadioDesc;
/// WinUI 3 `NumberBox` 的规范名别名。
pub type NumberBoxDesc = NumberInputDesc;
/// WinUI 3 `AutoSuggestBox` 的规范名别名。
pub type AutoSuggestBoxDesc = AutoCompleteDesc;
/// WinUI 3 `RichTextBlock` 的规范名别名。
pub type RichTextBlockDesc = RichTextDesc;
/// WinUI 3 `ProgressBar` 的规范名别名。
pub type ProgressBarDesc = ProgressDesc;
/// WinUI 3 `ProgressRing` 的规范名别名。
pub type ProgressRingDesc = SpinnerDesc;
/// WinUI 3 `InfoBar` 的规范名别名。
pub type InfoBarDesc = AlertDesc;
/// WinUI 3 `InfoBadge` 的规范名别名。
pub type InfoBadgeDesc = BadgeDesc;
/// WinUI 3 `ToolTip` 的规范名别名。
pub type ToolTipDesc = TooltipDesc;
/// WinUI 3 `CommandBar` 的规范名别名。
pub type CommandBarDesc = ToolbarDesc;
/// WinUI 3 `TabView` 的规范名别名。
pub type TabViewDesc = TabsDesc;
/// WinUI 3 `BreadcrumbBar` 的规范名别名。
pub type BreadcrumbBarDesc = BreadcrumbDesc;
/// WinUI 3 `SelectorBar` 的规范名别名。
pub type SelectorBarDesc = SegmentedDesc;
/// WinUI 3 `PipsPager` 的规范名别名。
pub type PipsPagerDesc = PaginationDesc;
/// WinUI 3 `Expander` 的规范名别名。
pub type ExpanderDesc = CollapsibleDesc;
/// WinUI 3 `SplitView` 的规范名别名。
pub type SplitViewDesc = DrawerDesc;
/// WinUI 3 `FlipView` 的规范名别名。
pub type FlipViewDesc = CarouselDesc;
/// WinUI 3 `PersonPicture` 的规范名别名。
pub type PersonPictureDesc = AvatarDesc;
/// WinUI 3 `StackPanel` 的规范名别名。
pub type StackPanelDesc = StackDesc;
/// WinUI 3 `ContentDialog` 的规范名别名。
pub type ContentDialogDesc = ModalDesc;
/// WinUI 3 `Flyout` 的规范名别名。
pub type FlyoutDesc = PopoverDesc;
/// WinUI 3 `MenuFlyout` 的规范名别名。
pub type MenuFlyoutDesc = MenuDesc;
/// WinUI 3 `CalendarView` 的规范名别名。
pub type CalendarViewDesc = DatePickerDesc;
/// WinUI 3 `Border` 的规范名别名。
pub type BorderDesc = CardDesc;

/// Community Toolkit `TableView` 的规范名别名。
pub type TableViewDesc = TableDesc;
/// Community Toolkit `TokenizingTextBox` 的规范名别名。
pub type TokenizingTextBoxDesc = TagInputDesc;
pub use corner_preview::{
    CORNER_PREVIEW_FRAME_RADIUS, CORNER_PREVIEW_HEIGHT, CORNER_PREVIEW_HERO_BASE_RADIUS,
    CORNER_PREVIEW_REFERENCE_MIN_RADIUS, CORNER_PREVIEW_REFERENCE_N_EPSILON, CORNER_PREVIEW_WIDTH,
    CornerPreviewDesc, emit_corner_preview,
};
pub use settings_card::{
    SETTINGS_CARD_CHEVRON_BUTTON_SIZE, SETTINGS_CARD_CHEVRON_SIZE, SETTINGS_CARD_COMPACT_HEIGHT,
    SETTINGS_CARD_DEFAULT_WIDTH, SETTINGS_CARD_DESCRIPTION_FONT_SIZE,
    SETTINGS_CARD_HEADER_FONT_SIZE, SETTINGS_CARD_ICON_GAP, SETTINGS_CARD_ICON_SIZE,
    SETTINGS_CARD_ICON_SLOT_HEIGHT, SETTINGS_CARD_ICON_SLOT_WIDTH,
    SETTINGS_CARD_ICONLESS_TEXT_INSET, SETTINGS_CARD_MIN_HEIGHT, SETTINGS_CARD_PADDING_X,
    SETTINGS_CARD_PADDING_Y, SETTINGS_CARD_RADIUS, SETTINGS_CARD_STATUS_BADGE_SIZE,
    SETTINGS_CARD_TEXT_INSET, SETTINGS_CARD_TOGGLE_MIN_HEIGHT,
    SETTINGS_CARD_TRAILING_EXPANDER_INSET, SETTINGS_CARD_TRAILING_INSET,
    SETTINGS_STATUS_BADGE_ERROR_RGB, SETTINGS_STATUS_BADGE_OK_RGB,
    SETTINGS_STATUS_BADGE_WARNING_RGB, SettingsCardDesc, SettingsCardIconPolicy, SettingsCardState,
    SettingsIconSlot, SettingsIconSlotWidget, emit_settings_card, shape_and_emit_settings_card,
};
pub use settings_expander::{
    EXPANDER_CONTENT_BG_TOKEN, SETTINGS_EXPANDER_HEADER_HEIGHT,
    SETTINGS_EXPANDER_ITEM_ACTION_INSET_RIGHT, SETTINGS_EXPANDER_ITEM_HEIGHT,
    SETTINGS_EXPANDER_ITEM_TEXT_INSET_X, SettingsExpanderDesc, SettingsExpanderItem,
    SettingsExpanderState, shape_and_emit_settings_expander,
};
pub use settings_preview_card::{
    PreviewBackdropVisual, PreviewThemeMode, SETTINGS_PREVIEW_CARD_HEIGHT,
    SETTINGS_PREVIEW_CARD_RADIUS, SETTINGS_PREVIEW_CARD_WIDTH, SETTINGS_PREVIEW_WINDOW_RADIUS,
    SettingsPreviewCardDesc, background_fit_to_object_fit, emit_settings_preview_card,
    render_settings_preview_card_with_assets,
};
pub use theme_mode_toggle::{
    THEME_MODE_TOGGLE_DEFAULT_SIZE, THEME_MODE_TOGGLE_ICON_GAP, THEME_MODE_TOGGLE_LABEL_FONT_SIZE,
    THEME_MODE_TOGGLE_PILL_PADDING_X, THEME_MODE_TOGGLE_RADIUS, ThemeModeToggleDesc,
    emit_theme_mode_toggle,
};
/// Community Toolkit `WrapPanel` 的规范名别名。
pub type WrapPanelDesc = WrapDesc;
/// Community Toolkit `StaggeredPanel` 的规范名别名。
pub type StaggeredPanelDesc = MasonryDesc;
/// Community Toolkit `Shimmer` 的规范名别名。
pub type ShimmerDesc = SkeletonDesc;
/// Community Toolkit `ColorPalette` 的规范名别名。
pub type ColorPaletteDesc = ColorSwatchDesc;
/// Community Toolkit `GridSplitter` 的规范名别名。
pub type GridSplitterDesc = SplitPaneDesc;

/// 无头控件会话渲染使用的默认视口。
pub const DEFAULT_VIEWPORT: (f32, f32) = (1280.0, 720.0);

/// 指针相对于控件的位置阶段。
///
/// 这是控件唯一需要的指针维度。焦点是另一个正交维度（[`ControlState::focused`]）：
/// 通过键盘到达的按钮即使在鼠标悬停于别处时也必须显示焦点环。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerPhase {
    /// 指针不在控件上方。
    #[default]
    Idle,
    /// 指针位于控件上方。
    Hovered,
    /// 指针位于控件上方且按键按下。
    Pressed,
}

/// 单帧内控件的视觉状态。
///
/// 每个字段均为派生值而非存储状态：[`ControlState::resolve`] 与
/// [`ControlState::resolve_with_focus_visible`] 是引擎使用的构造函数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControlState {
    /// 指针相对于控件的位置阶段。
    pub phase: PointerPhase,
    /// 控件是否持有逻辑焦点（驱动文本插入符、聚焦底色与底部强调条）。
    pub focused: bool,
    /// 控件是否处于键盘焦点视觉激活态（仅键盘导航激活，驱动外围双层高对比度焦点框）。
    pub focus_visible: bool,
    /// 控件是否禁用交互。
    pub disabled: bool,
    /// 控件是否处于开启（切换）状态。
    pub selected: bool,
}

impl ControlState {
    /// 从指针路由器与焦点槽位派生控件状态。
    ///
    /// 禁用控件绝不显示指针阶段：它不是交互目标，因此指针不可能悬停其上。
    /// 当未单独提供输入模态时，`focus_visible` 默认跟随 `focused`。
    #[must_use]
    pub fn resolve(
        node_key: u64,
        router: &Router,
        focused_key: Option<u64>,
        disabled: bool,
        selected: bool,
    ) -> Self {
        Self::resolve_with_focus_visible(node_key, router, focused_key, true, disabled, selected)
    }

    /// 从指针路由器、逻辑焦点槽位与键盘焦点可见性标志派生控件状态。
    #[must_use]
    pub fn resolve_with_focus_visible(
        node_key: u64,
        router: &Router,
        focused_key: Option<u64>,
        focus_visual_active: bool,
        disabled: bool,
        selected: bool,
    ) -> Self {
        let phase = if disabled {
            PointerPhase::Idle
        } else if router.pointer().pressed() == Some(node_key) {
            PointerPhase::Pressed
        } else if router.hover() == Some(node_key) {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        };
        let focused = focused_key == Some(node_key);
        Self {
            phase,
            focused,
            focus_visible: focused && focus_visual_active,
            disabled,
            selected,
        }
    }

    /// 依据 [`FocusVisualPolicy`] 解析控件状态：策略仅控制 `focus_visible`（焦点环显现），
    /// 绝不影响 `selected`（选中外框）语义（ADR-0124）。
    #[must_use]
    pub fn resolve_with_focus_policy(
        node_key: u64,
        router: &Router,
        focused_key: Option<u64>,
        keyboard_focus_visible: bool,
        policy: FocusVisualPolicy,
        disabled: bool,
        selected: bool,
    ) -> Self {
        let focus_visual_active = match policy {
            FocusVisualPolicy::Auto => keyboard_focus_visible,
            FocusVisualPolicy::Always => true,
            FocusVisualPolicy::Never => false,
        };
        Self::resolve_with_focus_visible(
            node_key,
            router,
            focused_key,
            focus_visual_active,
            disabled,
            selected,
        )
    }
}

/// Win11 双层高对比度焦点框外层主描边宽度（逻辑像素）。
pub const FOCUS_ADORNER_OUTER_STROKE_WIDTH: f32 = 2.0;
/// Win11 双层高对比度焦点框内层反色衬边宽度（逻辑像素）。
pub const FOCUS_ADORNER_INNER_STROKE_WIDTH: f32 = 1.0;

/// Win11 焦点视觉框的外扩边距档位（对应 WinUI 3 `FocusVisualMargin`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FocusVisualMargin {
    /// 标准控件外扩：四边统一外扩 `3px`（WinUI 3 `FocusVisualMargin="-3"`）。
    #[default]
    Standard,
    /// 图文复合控件外扩：水平外扩 `7px`、垂直外扩 `3px`（WinUI 3 `FocusVisualMargin="-7,-3,-7,-3"`）。
    Composite,
    /// 滑块控件外扩：水平外扩 `7px`、垂直 `0px`（WinUI 3 `FocusVisualMargin="-7,0,-7,0"`）。
    Slider,
}

impl FocusVisualMargin {
    /// 返回默认外框度量下当前档位对应的 `(horizontal_outset, vertical_outset)` 逻辑像素外扩量。
    #[must_use]
    pub const fn outset(self) -> (f32, f32) {
        match self {
            Self::Standard => (3.0, 3.0),
            Self::Composite => (7.0, 3.0),
            Self::Slider => (7.0, 0.0),
        }
    }

    /// 结合全局 [`OutlineMetrics`] 计算双层焦点环的实际 `(horizontal_outset, vertical_outset)` 外扩量（ADR-0124）。
    ///
    /// 外扩量随焦点环双层线宽之和（`focus_ring_outer_width + focus_ring_inner_width`）与
    /// 全局外扩贴合间距（`outset_gap`）同步伸缩，确保焦点环内沿始终位于控件外边界外侧且零布局重排。
    #[must_use]
    pub fn outset_with_metrics(self, metrics: OutlineMetrics) -> (f32, f32) {
        let stroke_total =
            (metrics.focus_ring_outer_width + metrics.focus_ring_inner_width).max(0.0);
        let gap = if metrics.outset_gap.is_finite() {
            metrics.outset_gap.max(0.0)
        } else {
            0.0
        };
        match self {
            Self::Standard => (stroke_total + gap, stroke_total + gap),
            Self::Composite => (4.0 + stroke_total + gap, stroke_total + gap),
            Self::Slider => (4.0 + stroke_total + gap, gap),
        }
    }
}

/// 声明式焦点视觉规格。
///
/// 控件在 [`WidgetOutput::focus_visual`] 中上报此规格，由 [`SceneCollector`] 在独立
/// Focus Adorner Pass 中统一渲染 Win11 双层高对比度焦点框（外层 2px [`Token::FOCUS_RING`] +
/// 内层 1px [`Token::FOCUS_RING_INNER`]），并自动执行布局裁剪逃逸、滚动视口裁剪、贴边轻推与
/// `LayerTier` 顶槽隔离。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FocusVisualSpec {
    /// 焦点视觉包围的目标语义矩形（与控件图元处于同一局部坐标系）。
    pub rect: Rect,
    /// 控件基准圆角半径（逻辑像素，无外框复合控件默认按 `4.0` 传入）。
    pub base_radius: f32,
    /// Win11 外扩边距档位。
    pub margin: FocusVisualMargin,
    /// 是否启用双层高对比度焦点框（`true` 绘制外层 2px + 内层 1px；`false` 仅绘制外层 2px）。
    pub double_layer: bool,
}

impl FocusVisualSpec {
    /// 以标准外扩档位与双层高对比度模式创建焦点视觉规格。
    #[must_use]
    pub const fn new(rect: Rect, base_radius: f32) -> Self {
        Self {
            rect,
            base_radius,
            margin: FocusVisualMargin::Standard,
            double_layer: true,
        }
    }

    /// 创建标准档位（`Standard(-3)`）的双层焦点视觉规格。
    #[must_use]
    pub const fn standard(rect: Rect, base_radius: f32) -> Self {
        Self::new(rect, base_radius)
    }

    /// 创建复合控件档位（`Composite(-7, -3)`）的双层焦点视觉规格。
    #[must_use]
    pub const fn composite(rect: Rect, base_radius: f32) -> Self {
        Self {
            rect,
            base_radius,
            margin: FocusVisualMargin::Composite,
            double_layer: true,
        }
    }

    /// 创建滑块档位（`Slider(-7, 0)`）的双层焦点视觉规格。
    #[must_use]
    pub const fn slider(rect: Rect, base_radius: f32) -> Self {
        Self {
            rect,
            base_radius,
            margin: FocusVisualMargin::Slider,
            double_layer: true,
        }
    }

    /// 指定外扩边距档位。
    #[must_use]
    pub const fn with_margin(mut self, margin: FocusVisualMargin) -> Self {
        self.margin = margin;
        self
    }

    /// 配置是否启用双层高对比度焦点框。
    #[must_use]
    pub const fn with_double_layer(mut self, double_layer: bool) -> Self {
        self.double_layer = double_layer;
        self
    }

    /// 按默认外框度量与默认圆角上下文推导双层焦点环同心圆角 `(r_inner, r_outer)`。
    #[must_use]
    pub fn concentric_radii(&self) -> (f32, f32) {
        self.concentric_radii_with(OutlineMetrics::default(), CornerContext::default())
    }

    /// 结合全局 [`OutlineMetrics`] 与 [`CornerContext`] 推导双层焦点环同心圆角 `(r_inner, r_outer)`（ADR-0124）：
    /// - 当内层圆角为 `0.0` 或处于直角模式（`CornerPreset::Sharp` / `CornerRadiusScale::None`）时强制返回 `(0.0, 0.0)`；
    /// - 否则先经 `corner` 缩放内层半径，再按 `scaled_inner + outset_y` 推导外层半径，
    ///   并令 `r_inner = (r_outer - metrics.focus_ring_outer_width).max(0.0)` 确保双层描边无缝贴合。
    #[must_use]
    pub fn concentric_radii_with(
        &self,
        metrics: OutlineMetrics,
        corner: CornerContext,
    ) -> (f32, f32) {
        let (_, outset_y) = self.margin.outset_with_metrics(metrics);
        let (r_outer, _) =
            primitive::resolve_concentric_outset_radius(self.base_radius, outset_y, corner);
        let outer_stroke = if metrics.focus_ring_outer_width.is_finite() {
            metrics.focus_ring_outer_width.max(0.0)
        } else {
            FOCUS_ADORNER_OUTER_STROKE_WIDTH
        };
        let r_inner = if r_outer > 0.0 {
            (r_outer - outer_stroke).max(0.0)
        } else {
            0.0
        };
        (r_inner, r_outer)
    }

    /// 直接从 [`ThemeState`] 读取外框度量并结合 [`CornerContext`] 推导双层焦点环同心圆角 `(r_inner, r_outer)`。
    #[must_use]
    pub fn concentric_radii_from_theme(
        &self,
        theme: &ThemeState,
        corner: CornerContext,
    ) -> (f32, f32) {
        self.concentric_radii_with(theme.outline_metrics(), corner)
    }
}

/// 场景收集器裁剪作用域的语义类别。
///
/// Focus Adorner 图元逃逸普通布局裁剪（[`Self::Layout`]），但严格服从最近的祖先
/// 滚动视口裁剪（[`Self::ScrollViewport`]），防止滚出可视区的控件产生幽灵焦点框。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClipKind {
    /// 普通布局容器裁剪（如卡片、行容器 `NodeFlags::CLIP`），焦点装饰层可逃逸。
    #[default]
    Layout,
    /// 滚动视口裁剪（`ScrollView` / `VirtualViewport`），焦点装饰层必须严格服从。
    ScrollViewport,
}

/// 控件输出缓冲中的声明式焦点树发射指令。
///
/// 由 [`WidgetOutput`] 与 [`OverlaySurface`] 携带，并在 [`SceneCollector`] 收集阶段
/// 按声明顺序回放写入 [`unbound_input::FocusTree`]。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum FocusEmit {
    /// 打开一个子 [`unbound_input::FocusScope`]。
    BeginScope(FocusScope),
    /// 关闭当前栈顶 [`unbound_input::FocusScope`]。
    EndScope,
    /// 追加一个 [`unbound_input::FocusNode`]。
    Node(FocusNode),
}

/// 控件通过独立浮层通道（Overlay Channel）产出的弹出层表面（ADR-0060）。
///
/// 控件内部所有图元与热区仅使用从 `0` 起算的局部相对深度（例如 `0 = 背景`、
/// `1 = 行高亮`、`2 = 文本/图标`），绝不手写绝对 `popup_z`。合入
/// [`SceneCollector`] 时由收集器集中执行：
/// 1. 按 `key` 分配并复用对应 [`LayerTier`] 的绝对深度基准（跨多步发射共享同一基准）；
/// 2. **裁剪逃逸**：忽略全部祖先 `clip_stack`，仅受自身 `clips` 与 `bounds` 约束；
/// 3. **屏幕空间锚定与不透明度继承**：按祖先 `transform_stack` 平移至屏幕空间并令
///    `transform_idx = 0`，同时继承当前 `opacity_stack`；
/// 4. **门户命中层抬升**：所有热区强制抬升至 [`unbound_input::PORTAL_LAYER`] 并登记逻辑父链；
/// 5. **背板切分同步**：若携带 [`BackdropRequest`]，自动将其 `z` 覆写为最终分配的 `overlay_z`。
#[derive(Clone, Debug)]
pub struct OverlaySurface {
    /// 浮层稳定唯一键（同键跨步发射如外框与文本层会自动共享同一基准 Z）。
    pub key: u64,
    /// 语义浮层类别，决定落入的 [`LayerTier`]（`Menu`/`Popover` → `TransientPopup`，`Toast`/`HoverPreview` → `GlobalNotice`，`Modal` → `ModalStack`，`Tooltip` → `TopMost`）。
    pub kind: crate::overlay::OverlayKind,
    /// 浮层在当前坐标系下的边界矩形。
    pub bounds: Rect,
    /// 使用从 `0` 起算局部相对深度的图元列表。
    pub primitives: Vec<GpuPrimitiveInstance>,
    /// 图元引用的载荷数据。
    pub payloads: Vec<GpuPayload>,
    /// 浮层自身局部裁剪表（脱离祖先裁剪作用域）。
    pub clips: Vec<GpuClipNode>,
    /// 浮层内延迟解析的统一图标指令（由宿主收集器经 [`IconEmitContext`] 统一解析）。
    pub icons: Vec<IconDrawCommand>,
    /// 使用从 `0` 起算局部相对深度的命中热区（收集时强制抬升至 `PORTAL_LAYER`）。
    pub hits: smallvec::SmallVec<[HitRegion; 8]>,
    /// 浮层内子语义节点 `(child_key, A11yNode)`。
    pub a11y: smallvec::SmallVec<[(u64, A11yNode); 4]>,
    /// 浮层内声明式焦点树发射指令。
    pub focus_emits: smallvec::SmallVec<[FocusEmit; 4]>,
    /// 可选毛玻璃背板请求（收集时自动将其 `z` 同步为最终分配的 `overlay_z`）。
    pub backdrop: Option<crate::overlay::BackdropRequest>,
    /// 可选声明式表面材质原语（ADR-0085，收集时由 [`SceneCollector`] 统一解析底板图元与背板模糊）。
    pub surface_chrome: Option<SurfaceChrome>,
    /// 是否自动以 `bounds` 作为浮层内 `CLIP_NONE` 图元与热区的自裁剪边界（默认 `true`）。
    pub clip_to_bounds: bool,
    /// 浮层嵌套层级（`0` 为常规一级浮层，`>= 1` 为二级及以上嵌套弹层，抬升至 `TOP_MOST` Z 域与 `PORTAL_LAYER + nested_level`）。
    pub nested_level: u8,
    /// 浮层内部聚焦控件声明的焦点视觉规格（收集时渲染在当前浮层所属 `LayerTier` 切片顶槽）。
    pub focus_visual: Option<FocusVisualSpec>,
    /// 浮层入场动效语义（默认 [`crate::overlay::OverlayMotionKind::None`]；仅 [`crate::overlay::OverlayMotionKind::PopupSlide`] 由运行时驱动滑出）。
    pub motion: crate::overlay::OverlayMotionKind,
    /// 浮层经自适应定位后的最终落位方向（供 `Placement::Top*` 自动镜像为从底边向上滑出）。
    pub placement: Option<crate::overlay::Placement>,
    /// 由应用运行时注入的当帧滑出入场采样（默认 `None`，表示无活跃滑出过渡）。
    pub slide_sample: Option<unbound_anim::PopupSlideSample>,
    /// 声明为向内同心圆角结算的图元索引与回退基准四角半径 `(prim_idx, fallback_base_radii)`。
    pub concentric_prim_fallbacks: smallvec::SmallVec<[(usize, [f32; 4]); 8]>,
}

impl Default for OverlaySurface {
    fn default() -> Self {
        Self {
            key: 0,
            kind: crate::overlay::OverlayKind::Popover,
            bounds: Rect::ZERO,
            primitives: Vec::new(),
            payloads: Vec::new(),
            clips: Vec::new(),
            icons: Vec::new(),
            hits: smallvec::SmallVec::new(),
            a11y: smallvec::SmallVec::new(),
            focus_emits: smallvec::SmallVec::new(),
            backdrop: None,
            surface_chrome: None,
            clip_to_bounds: true,
            nested_level: 0,
            focus_visual: None,
            motion: crate::overlay::OverlayMotionKind::None,
            placement: None,
            slide_sample: None,
            concentric_prim_fallbacks: smallvec::SmallVec::new(),
        }
    }
}

impl OverlaySurface {
    /// 创建指定键、语义类别与边界矩形的浮层表面。
    #[must_use]
    pub fn new(key: u64, kind: crate::overlay::OverlayKind, bounds: Rect) -> Self {
        Self {
            key,
            kind,
            bounds,
            clip_to_bounds: true,
            ..Self::default()
        }
    }

    /// 创建常驻或半常驻非阻断悬浮面表面（落入 [`LayerTier::GlobalIsland`]，高于流层、低于弹层/模态）。
    #[must_use]
    pub fn floating_chrome(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::FloatingChrome, bounds)
    }

    /// 创建窗口级常驻非模态浮层表面（落入 [`LayerTier::GlobalIsland`]，高于流层、低于弹层/模态）。
    #[must_use]
    pub fn window_overlay(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::WindowOverlay, bounds)
    }

    /// 创建菜单类浮层表面（落入 [`LayerTier::TransientPopup`]）。
    #[must_use]
    pub fn menu(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::Menu, bounds)
    }

    /// 设置浮层入场动效语义。
    #[must_use]
    pub const fn with_motion(mut self, motion: crate::overlay::OverlayMotionKind) -> Self {
        self.motion = motion;
        self
    }

    /// 记录浮层经自适应定位后的最终落位方向（供滑出动效推导接入锚点边）。
    #[must_use]
    pub const fn with_placement(mut self, placement: crate::overlay::Placement) -> Self {
        self.placement = Some(placement);
        self
    }

    /// 注入当帧滑出入场采样（仅影响视觉图元、裁剪与毛玻璃背板，绝不偏移命中热区）。
    #[must_use]
    pub const fn with_slide_sample(mut self, sample: unbound_anim::PopupSlideSample) -> Self {
        self.slide_sample = Some(sample);
        self
    }

    /// 创建锚定弹板类浮层表面（落入 [`LayerTier::TransientPopup`]）。
    #[must_use]
    pub fn popover(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::Popover, bounds)
    }

    /// 创建二级嵌套弹板浮层表面（分配高于常规 `Popover`/`Menu` 的 `TOP_MOST` Z 域与 `PORTAL_LAYER + 1` 命中层，
    /// 防止一级浮层抢占悬停引发闪烁）。
    #[must_use]
    pub fn nested_popover(key: u64, bounds: Rect) -> Self {
        let mut surface = Self::new(key, crate::overlay::OverlayKind::Popover, bounds);
        surface.nested_level = 1;
        surface
    }

    /// 显式设置浮层嵌套层级（`0` 为常规一级，`>= 1` 抬升至更高 Z 域与门户命中层）。
    #[must_use]
    pub const fn with_nested_level(mut self, nested_level: u8) -> Self {
        self.nested_level = nested_level;
        self
    }

    /// 创建模态对话框类浮层表面（落入 [`LayerTier::ModalStack`]）。
    #[must_use]
    pub fn modal(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::Modal, bounds)
    }

    /// 创建顶层交互式非阻断悬停预览表面（落入 [`LayerTier::GlobalNotice`]，保留命中热区以支撑 Interactive Bridge）。
    #[must_use]
    pub fn hover_preview(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::HoverPreview, bounds)
    }

    /// 创建提示类浮层表面（落入 [`LayerTier::TopMost`] Tooltip 子段，严格高于 `ModalStack`、`HoverPreview` 与 `Toast`）。
    #[must_use]
    pub fn tooltip(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::Tooltip, bounds)
    }

    /// 创建通知浮卡表面（落入 [`LayerTier::GlobalNotice`]，同级互不相交堆叠 Toast 共享同一 `split_z` 合批）。
    #[must_use]
    pub fn toast(key: u64, bounds: Rect) -> Self {
        Self::new(key, crate::overlay::OverlayKind::Toast, bounds)
    }

    /// 配置是否自动以 `bounds` 自裁剪。
    #[must_use]
    pub const fn with_clip_to_bounds(mut self, clip_to_bounds: bool) -> Self {
        self.clip_to_bounds = clip_to_bounds;
        self
    }

    /// 附带可选毛玻璃背板请求。
    #[must_use]
    pub fn with_backdrop(mut self, backdrop: crate::overlay::BackdropRequest) -> Self {
        self.backdrop = Some(backdrop);
        self
    }

    /// 附带声明式表面材质原语（ADR-0085）。
    #[must_use]
    pub fn with_surface_chrome(mut self, chrome: SurfaceChrome) -> Self {
        self.surface_chrome = Some(chrome);
        self
    }

    /// 附带浮层内部聚焦控件的声明式焦点视觉规格。
    #[must_use]
    pub const fn with_focus_visual(mut self, spec: FocusVisualSpec) -> Self {
        self.focus_visual = Some(spec);
        self
    }

    /// 合并子控件输出的图元、载荷、局部裁剪节点与延迟图标指令，并在拼接前自动重定位索引。
    pub fn append_child_primitives(&mut self, child: WidgetOutput) {
        let clip_base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        relocate_and_append_primitives(
            &mut self.primitives,
            &mut self.payloads,
            &mut self.clips,
            child.primitives,
            child.payloads,
            child.clips,
        );
        relocate_and_append_icons(&mut self.icons, child.icons, clip_base, 0);
    }

    /// 合并子控件的完整 [`WidgetOutput`] 至当前浮层表面：
    /// 自动重定位图元、载荷与局部裁剪索引，并提升主/子命中热区、主/子无障碍节点与焦点顺序。
    pub fn append_child_output(&mut self, child_key: u64, child: WidgetOutput) {
        let WidgetOutput {
            primitives,
            payloads,
            clips,
            icons,
            hit,
            sub_hits,
            a11y,
            sub_a11y,
            focusable,
            text_input_mode,
            focus_emits,
            focus_visual,
            ..
        } = child;
        let clip_base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        relocate_and_append_primitives(
            &mut self.primitives,
            &mut self.payloads,
            &mut self.clips,
            primitives,
            payloads,
            clips,
        );
        relocate_and_append_icons(&mut self.icons, icons, clip_base, 0);
        if let Some(h) = hit {
            self.hits.push(h);
        }
        self.hits.extend(sub_hits);
        if let Some(node) = a11y {
            self.a11y.push((child_key, node));
        }
        self.a11y.extend(sub_a11y);
        let root_emitted = focus_emits.iter().any(|emit| match emit {
            FocusEmit::BeginScope(scope) => scope.id == ScopeId::from_raw(child_key),
            FocusEmit::Node(node) => node.id == FocusId::new(child_key),
            FocusEmit::EndScope => false,
        });
        if focusable && !root_emitted {
            self.focus_emits.push(FocusEmit::Node(
                FocusNode::new(FocusId::new(child_key)).with_text_input(text_input_mode),
            ));
        }
        self.focus_emits.extend(focus_emits);
        if focus_visual.is_some() {
            self.focus_visual = focus_visual;
        }
    }

    /// 将任意子控件产出的 [`WidgetOutput`] 归一化为从 `0` 起算局部相对深度的 [`OverlaySurface`]。
    ///
    /// 保留子控件内部各图元与热区的相对前后关系，交由 [`SceneCollector`] 统一抬升至对应 [`LayerTier`]。
    #[must_use]
    pub fn from_widget_output(
        key: u64,
        kind: crate::overlay::OverlayKind,
        bounds: Rect,
        mut output: WidgetOutput,
    ) -> Self {
        let min_prim_z = output
            .primitives
            .iter()
            .map(GpuPrimitiveInstance::depth_u16)
            .chain(output.icons.iter().map(|cmd| cmd.options.z))
            .min()
            .unwrap_or(0);
        for prim in &mut output.primitives {
            let rel_z = prim.depth_u16().saturating_sub(min_prim_z);
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(rel_z, prim.opacity());
        }
        for cmd in &mut output.icons {
            cmd.options.z = cmd.options.z.saturating_sub(min_prim_z);
        }
        let mut hits = smallvec::SmallVec::with_capacity(
            output.sub_hits.len() + usize::from(output.hit.is_some()),
        );
        if let Some(mut hit) = output.hit {
            hit.z = hit.z.saturating_sub(u32::from(min_prim_z));
            hits.push(hit);
        }
        for mut sub_hit in output.sub_hits {
            sub_hit.z = sub_hit.z.saturating_sub(u32::from(min_prim_z));
            hits.push(sub_hit);
        }
        let mut a11y = smallvec::SmallVec::with_capacity(
            output.sub_a11y.len() + usize::from(output.a11y.is_some()),
        );
        if let Some(node) = output.a11y {
            a11y.push((key, node));
        }
        a11y.extend(output.sub_a11y);
        let mut focus_emits = smallvec::SmallVec::new();
        let root_emitted = output.focus_emits.iter().any(|emit| match emit {
            FocusEmit::BeginScope(scope) => scope.id == ScopeId::from_raw(key),
            FocusEmit::Node(node) => node.id == FocusId::new(key),
            FocusEmit::EndScope => false,
        });
        if output.focusable && !root_emitted {
            focus_emits.push(FocusEmit::Node(
                FocusNode::new(FocusId::new(key)).with_text_input(output.text_input_mode),
            ));
        }
        focus_emits.extend(output.focus_emits);
        Self {
            key,
            kind,
            bounds,
            primitives: output.primitives,
            payloads: output.payloads,
            clips: output.clips,
            icons: output.icons,
            hits,
            a11y,
            focus_emits,
            backdrop: None,
            surface_chrome: None,
            clip_to_bounds: true,
            nested_level: 0,
            focus_visual: output.focus_visual,
            motion: OverlayMotionKind::None,
            placement: None,
            slide_sample: None,
            concentric_prim_fallbacks: output.concentric_prim_fallbacks,
        }
    }

    /// 追加声明为向内同心圆角结算的图元，并记录回退基准四角半径 `[TL, TR, BR, BL]`。
    ///
    /// 在 [`SceneCollector`] 收集浮层时会于宿主容器圆角作用域内执行单次结算
    /// （先缩放 `R_outer`，再扣逻辑像素 `gap`，保留 `effective_n()`，不设 `CORNER_EXEMPT`）。
    pub fn push_concentric_primitive(
        &mut self,
        prim: GpuPrimitiveInstance,
        fallback_base_radii: [f32; 4],
    ) -> usize {
        let idx = self.primitives.len();
        self.primitives.push(prim);
        self.concentric_prim_fallbacks
            .push((idx, fallback_base_radii));
        idx
    }

    /// 将已压入 `self.primitives[prim_idx]` 的图元标记为向内同心圆角单次结算。
    pub fn mark_concentric_primitive(&mut self, prim_idx: usize, fallback_base_radii: [f32; 4]) {
        self.concentric_prim_fallbacks
            .push((prim_idx, fallback_base_radii));
    }

    /// 注册浮层内带独立键、相对深度命中热区与无障碍节点的子控件。
    pub fn with_sub_control(
        &mut self,
        sub_key: u64,
        hit: HitRegion,
        a11y: A11yNode,
        focusable: bool,
    ) -> &mut Self {
        self.hits.push(hit);
        self.a11y.push((sub_key, a11y));
        if focusable {
            self.focus_emits
                .push(FocusEmit::Node(FocusNode::new(FocusId::new(sub_key))));
        }
        self
    }

    /// 向浮层焦点流追加一个 [`FocusNode`]。
    pub fn push_focus_node(&mut self, node: FocusNode) -> &mut Self {
        self.focus_emits.push(FocusEmit::Node(node));
        self
    }

    /// 在浮层焦点流中打开一个 [`FocusScope`]。
    pub fn begin_focus_scope(&mut self, scope: FocusScope) -> &mut Self {
        self.focus_emits.push(FocusEmit::BeginScope(scope));
        self
    }

    /// 在浮层焦点流中关闭当前 [`FocusScope`]。
    pub fn end_focus_scope(&mut self) -> &mut Self {
        self.focus_emits.push(FocusEmit::EndScope);
        self
    }
}

#[derive(Clone, Debug)]
pub struct WidgetOutput {
    /// 按绘制顺序排列的图元。
    pub primitives: Vec<GpuPrimitiveInstance>,
    /// 图元引用的载荷数据。
    pub payloads: Vec<GpuPayload>,
    /// 控件内部声明的局部裁剪节点表（图元通过局部索引引用，合入全局场景时自动求交并重定位）。
    pub clips: Vec<GpuClipNode>,
    /// 控件内部声明的局部变换表（图元以 1-based 索引引用，`0` 表示继承外层变换作用域；合入场景时自动组合并重定位）。
    pub transforms: Vec<GpuTransform>,
    /// 目标渲染通道（默认 [`PassLayer::Ui`]；设为 [`PassLayer::Canvas`] 时路由至画布世界相机通道）。
    pub pass_layer: PassLayer,
    /// 可拾取表面（若控件接受输入）。
    pub hit: Option<HitRegion>,
    /// 多部件子命中区域（例如确认/取消按钮、关闭按钮、分页项）。
    pub sub_hits: smallvec::SmallVec<[HitRegion; 4]>,
    /// 控件内部声明的可滚动区域（合入 [`SceneCollector`] 后交由运行时统一接管滚轮、滚动条与中键自动滚动）。
    pub scroll_areas: smallvec::SmallVec<[ScrollableArea; 1]>,
    /// 语义节点（若控件可达）。
    pub a11y: Option<A11yNode>,
    /// 多部件子语义节点 `(child_key, A11yNode)`。
    pub sub_a11y: smallvec::SmallVec<[(u64, A11yNode); 4]>,
    /// 控件是否参与键盘 Tab 顺序。
    pub focusable: bool,
    /// 控件根节点聚焦时的文本输入与 IME 模式（默认 [`TextInputMode::None`]）。
    pub text_input_mode: TextInputMode,
    /// 声明式焦点树发射指令（作用域与子节点，由 [`SceneCollector`] 收集并写入 [`FocusTree`]）。
    pub focus_emits: smallvec::SmallVec<[FocusEmit; 4]>,
    /// 控件声明的焦点视觉规格（由 [`SceneCollector`] 在独立 Focus Adorner Pass 统一渲染）。
    pub focus_visual: Option<FocusVisualSpec>,
    /// 控件通过独立浮层通道产出的弹出层表面（ADR-0060，收集时统一执行裁剪逃逸与 Z 域抬升）。
    pub overlays: smallvec::SmallVec<[OverlaySurface; 1]>,
    /// 控件发射的延迟图标绘制指令（ADR-0078，收集时由宿主经共享 [`IconAtlas`] 统一解析）。
    pub icons: Vec<IconDrawCommand>,
    /// 控件声明的表面材质原语列表（ADR-0085，收集时按当前 [`SurfaceContext`] 统一解析）。
    pub surfaces: smallvec::SmallVec<[SurfaceChrome; 1]>,
    /// 控件引用的 64B 扩展 HDR 检视参数表（合入 [`SceneCollector`] 时自动重定位索引）。
    pub inspector_params: Vec<unbound_gpu::GpuInspectorParams>,
    /// 控件声明的纯外扩选框规格表（ADR-0124，收集时结合 [`OutlineMetrics`] 与 [`CornerContext`] 统一重写几何与同心圆角）。
    pub outset_outlines: Vec<OutsetOutlineSpec>,
    /// 声明为向内同心圆角结算的图元索引与回退基准四角半径 `(prim_idx, fallback_base_radii)`。
    pub concentric_prim_fallbacks: smallvec::SmallVec<[(usize, [f32; 4]); 8]>,
    /// 控件显式声明的外容器圆角作用域 `(outer_rect, outer_base_radii)`（供非 `SurfaceChrome` 控件使用）。
    pub concentric_outer: Option<(Rect, [f32; 4])>,
}

impl Default for WidgetOutput {
    fn default() -> Self {
        Self {
            primitives: Vec::new(),
            payloads: Vec::new(),
            clips: Vec::new(),
            transforms: Vec::new(),
            pass_layer: PassLayer::Ui,
            hit: None,
            sub_hits: smallvec::SmallVec::new(),
            scroll_areas: smallvec::SmallVec::new(),
            a11y: None,
            sub_a11y: smallvec::SmallVec::new(),
            focusable: false,
            text_input_mode: TextInputMode::None,
            focus_emits: smallvec::SmallVec::new(),
            focus_visual: None,
            overlays: smallvec::SmallVec::new(),
            icons: Vec::new(),
            surfaces: smallvec::SmallVec::new(),
            inspector_params: Vec::new(),
            outset_outlines: Vec::new(),
            concentric_prim_fallbacks: smallvec::SmallVec::new(),
            concentric_outer: None,
        }
    }
}

impl WidgetOutput {
    /// 追加声明为向内同心圆角结算的图元，并记录回退基准四角半径 `[TL, TR, BR, BL]`。
    pub fn push_concentric_primitive(
        &mut self,
        prim: GpuPrimitiveInstance,
        fallback_base_radii: [f32; 4],
    ) -> usize {
        let idx = self.primitives.len();
        self.primitives.push(prim);
        self.concentric_prim_fallbacks
            .push((idx, fallback_base_radii));
        idx
    }

    /// 将已压入 `self.primitives[prim_idx]` 的图元标记为向内同心圆角单次结算。
    pub fn mark_concentric_primitive(&mut self, prim_idx: usize, fallback_base_radii: [f32; 4]) {
        self.concentric_prim_fallbacks
            .push((prim_idx, fallback_base_radii));
    }

    /// 显式声明向内同心圆角结算所用的外容器矩形与未缩放四角圆角。
    #[must_use]
    pub const fn with_concentric_outer(
        mut self,
        outer_rect: Rect,
        outer_base_radii: [f32; 4],
    ) -> Self {
        self.concentric_outer = Some((outer_rect, outer_base_radii));
        self
    }
    /// 指定当前输出归属的渲染通道（默认 [`PassLayer::Ui`]）。
    #[must_use]
    pub const fn with_pass_layer(mut self, pass_layer: PassLayer) -> Self {
        self.pass_layer = pass_layer;
        self
    }

    /// 附加声明式表面材质原语（ADR-0085）。
    #[must_use]
    pub fn with_surface(mut self, chrome: SurfaceChrome) -> Self {
        self.surfaces.push(chrome);
        self
    }

    /// 向控件输出追加一条 64B 扩展 HDR 检视参数并返回其局部索引。
    #[must_use]
    pub fn push_inspector_params(&mut self, params: unbound_gpu::GpuInspectorParams) -> u32 {
        let idx = u32::try_from(self.inspector_params.len()).unwrap_or(u32::MAX);
        self.inspector_params.push(params);
        idx
    }
    /// 注册带独立键、命中区域、无障碍节点与键盘可聚焦性的子控件（例如行内确认按钮或关闭按钮）。
    pub fn with_sub_control(
        &mut self,
        sub_key: u64,
        hit: HitRegion,
        a11y: A11yNode,
        focusable: bool,
    ) -> &mut Self {
        self.sub_hits.push(hit);
        self.sub_a11y.push((sub_key, a11y));
        if focusable {
            self.focus_emits
                .push(FocusEmit::Node(FocusNode::new(FocusId::new(sub_key))));
        }
        self
    }

    /// 设置控件根节点的文本输入与 IME 模式。
    #[must_use]
    pub const fn with_text_input_mode(mut self, mode: TextInputMode) -> Self {
        self.text_input_mode = mode;
        self
    }

    /// 附带声明式焦点视觉规格，交由 [`SceneCollector`] Focus Adorner Pass 统一渲染。
    #[must_use]
    pub const fn with_focus_visual(mut self, spec: FocusVisualSpec) -> Self {
        self.focus_visual = Some(spec);
        self
    }

    /// 登记一条绑定到 `primitives[spec.prim_index]` 的外扩选框规格（ADR-0124）。
    pub fn record_outset_outline(&mut self, spec: OutsetOutlineSpec) -> &mut Self {
        self.outset_outlines.push(spec);
        self
    }

    /// 向声明式焦点流追加一个 [`FocusNode`]。
    pub fn push_focus_node(&mut self, node: FocusNode) -> &mut Self {
        self.focus_emits.push(FocusEmit::Node(node));
        self
    }

    /// 在声明式焦点流中打开一个 [`FocusScope`]。
    pub fn begin_focus_scope(&mut self, scope: FocusScope) -> &mut Self {
        self.focus_emits.push(FocusEmit::BeginScope(scope));
        self
    }

    /// 在声明式焦点流中关闭当前 [`FocusScope`]。
    pub fn end_focus_scope(&mut self) -> &mut Self {
        self.focus_emits.push(FocusEmit::EndScope);
        self
    }

    /// 在闭合的 [`FocusScope`] 块内发射子焦点节点或嵌套作用域。
    pub fn with_focus_scope<F>(&mut self, scope: FocusScope, build: F) -> &mut Self
    where
        F: FnOnce(&mut Self),
    {
        self.begin_focus_scope(scope);
        build(self);
        self.end_focus_scope();
        self
    }

    /// 注册标准 UI 层命中区域与悬停光标。
    ///
    /// 控件只需给出自身绘制深度 `z`，无需知道 `layer` 常量或浮层基准值：
    /// 位于浮层内时由 `AppRuntime` 按节点 `z_base` 统一抬升 `layer` / `z`；
    /// 命中区域归属（含多部件子区域）也由收集器自动登记，事件因此能沿
    /// 逻辑父链冒泡，控件不必再为「让父级收到事件」额外发射命中区域。
    #[must_use]
    pub fn with_hit_ui(
        mut self,
        node: u64,
        z: u32,
        rect: Rect,
        cursor: unbound_input::CursorKind,
    ) -> Self {
        self.hit = Some(HitRegion::ui(node, z, rect).with_cursor(cursor));
        self
    }

    /// 判断图元是否引用载荷表（字形、图像、贝塞尔曲线、程序化网格、三角形、渐变或棋盘格）。
    #[must_use]
    pub fn primitive_uses_payload(prim: &GpuPrimitiveInstance) -> bool {
        let uses_by_type = matches!(
            prim.prim_type(),
            unbound_gpu::data::PrimType::Glyph
                | unbound_gpu::data::PrimType::GlyphColor
                | unbound_gpu::data::PrimType::Image
                | unbound_gpu::data::PrimType::Curve
                | unbound_gpu::data::PrimType::ProceduralGrid
                | unbound_gpu::data::PrimType::Triangle
                | unbound_gpu::data::PrimType::Arc
        );
        let flags = (prim.prim_type_and_flags >> 16) as u16;
        let has_payload_flag = (flags
            & (unbound_gpu::data::PrimFlags::GRADIENT_ANY.bits()
                | unbound_gpu::data::PrimFlags::CHECKERBOARD.bits()))
            != 0;
        uses_by_type || has_payload_flag
    }

    /// 将子组件生成的图元与载荷追加到目标缓冲区，并自动对使用载荷的图元重定位 `extra_payload_idx`。
    pub fn extend_primitives_and_payloads(
        dst_primitives: &mut Vec<GpuPrimitiveInstance>,
        dst_payloads: &mut Vec<GpuPayload>,
        mut src_primitives: Vec<GpuPrimitiveInstance>,
        src_payloads: Vec<GpuPayload>,
    ) {
        let payload_base = u32::try_from(dst_payloads.len()).unwrap_or(u32::MAX);
        if payload_base != 0 {
            for prim in &mut src_primitives {
                if Self::primitive_uses_payload(prim) {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }
            }
        }
        dst_primitives.extend(src_primitives);
        dst_payloads.extend(src_payloads);
    }

    /// 追加一条局部裁剪节点并返回其局部索引。
    pub fn push_clip(&mut self, node: GpuClipNode) -> u32 {
        let index = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        self.clips.push(node);
        index
    }

    /// 追加一条局部变换记录并返回其 1-based 局部变换索引（`0` 保留给“无局部变换”）。
    pub fn push_transform(&mut self, transform: GpuTransform) -> u32 {
        self.transforms.push(transform);
        u32::try_from(self.transforms.len()).unwrap_or(unbound_gpu::data::TRANSFORM_INDEX_MASK)
    }

    /// 合并另一份 [`WidgetOutput`]，自动重定位载荷、局部裁剪与局部变换索引，并保留命中区域、无障碍与焦点顺序。
    pub fn extend(&mut self, mut other: WidgetOutput) {
        let payload_base = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
        let clip_base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        let transform_base = u32::try_from(self.transforms.len()).unwrap_or(u32::MAX);
        if payload_base != 0 || clip_base != 0 || transform_base != 0 {
            for prim in &mut other.primitives {
                if payload_base != 0 && Self::primitive_uses_payload(prim) {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }
                if clip_base != 0 && prim.clip_idx != CLIP_NONE {
                    prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
                }
                if transform_base != 0 {
                    let raw_idx = prim.transform_index();
                    if raw_idx != 0 {
                        let anim_bit = prim.transform_idx & unbound_gpu::TRANSFORM_ANIMATED_BIT;
                        prim.transform_idx = anim_bit
                            | (raw_idx.saturating_add(transform_base)
                                & unbound_gpu::data::TRANSFORM_INDEX_MASK);
                    }
                }
            }
        }
        if !other.inspector_params.is_empty() {
            let inspector_base = u32::try_from(self.inspector_params.len()).unwrap_or(u32::MAX);
            if inspector_base != 0 {
                for payload in &mut other.payloads {
                    if let Some(idx) = payload.image_extended_inspector_idx() {
                        *payload =
                            payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                    }
                }
                for overlay in &mut other.overlays {
                    for payload in &mut overlay.payloads {
                        if let Some(idx) = payload.image_extended_inspector_idx() {
                            *payload = payload
                                .with_extended_inspector_idx(idx.saturating_add(inspector_base));
                        }
                    }
                }
            }
            self.inspector_params.extend(other.inspector_params);
        }
        self.primitives.extend(other.primitives);
        self.payloads.extend(other.payloads);
        self.clips.extend(other.clips);
        self.transforms.extend(other.transforms);
        let other_root_node = other.hit.as_ref().map(|hit| hit.node);
        if self.hit.is_none() {
            self.hit = other.hit;
        } else if let Some(hit) = other.hit {
            self.sub_hits.push(hit);
        }
        self.sub_hits.extend(other.sub_hits);
        if self.a11y.is_none() {
            self.a11y = other.a11y;
        } else if let Some(node) = other.a11y {
            let sub_key = other_root_node
                .or_else(|| other.sub_a11y.first().map(|(k, _)| k.wrapping_sub(1)))
                .unwrap_or_else(|| {
                    self.hit
                        .as_ref()
                        .map_or(0, |hit| hit.node)
                        .wrapping_add(self.sub_a11y.len() as u64 + 1)
                });
            self.sub_a11y.push((sub_key, node));
        }
        self.sub_a11y.extend(other.sub_a11y);
        if !self.text_input_mode.is_active() && other.text_input_mode.is_active() {
            self.text_input_mode = other.text_input_mode;
        }
        self.focusable |= other.focusable;
        self.focus_emits.extend(other.focus_emits);
        if other.focus_visual.is_some() {
            self.focus_visual = other.focus_visual;
        }
        self.scroll_areas.extend(other.scroll_areas);
        self.overlays.extend(other.overlays);
        relocate_and_append_icons(&mut self.icons, other.icons, clip_base, transform_base);
    }

    /// 仅供目录静态缩略图预览（`catalog::emit_widget`）使用：将 `overlays` 拍平回常规图元列表，
    /// 避免画廊卡片预览内的弹出层逃逸出滚动容器或抢占画廊滚动条的 `PORTAL_LAYER` 命中。
    pub fn flatten_overlays_for_preview(&mut self) {
        if self.overlays.is_empty() {
            return;
        }
        let overlays = core::mem::take(&mut self.overlays);
        let prim_max_z = self
            .primitives
            .iter()
            .map(GpuPrimitiveInstance::depth_u16)
            .max();
        let icon_max_z = self.icons.iter().map(|c| c.options.z).max();
        let base_z = prim_max_z
            .into_iter()
            .chain(icon_max_z)
            .max()
            .unwrap_or(500)
            .min(unbound_abi::LayerTier::FLOW_MAX.saturating_sub(32));
        for mut ov in overlays {
            let payload_base = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
            let clip_base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
            for prim in &mut ov.primitives {
                let z = base_z
                    .saturating_add(1)
                    .saturating_add(prim.depth_u16())
                    .min(unbound_abi::LayerTier::FLOW_MAX);
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, prim.opacity());
                if payload_base != 0 && Self::primitive_uses_payload(prim) {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }
                if clip_base != 0 && prim.clip_idx != CLIP_NONE {
                    prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
                }
            }
            for cmd in &mut ov.icons {
                cmd.options.z = base_z
                    .saturating_add(1)
                    .saturating_add(cmd.options.z)
                    .min(unbound_abi::LayerTier::FLOW_MAX);
            }
            relocate_and_append_icons(&mut self.icons, ov.icons, clip_base, 0);
            self.primitives.extend(ov.primitives);
            self.payloads.extend(ov.payloads);
            self.clips.extend(ov.clips);
            for (sub_key, sub_node) in ov.a11y {
                if self.a11y.is_none() {
                    self.a11y = Some(sub_node);
                } else {
                    self.sub_a11y.push((sub_key, sub_node));
                }
            }
        }
    }

    /// 合并子控件输出的图元、载荷、局部裁剪节点、扩展检视参数、表面材质与延迟图标指令，并在拼接前自动重定位索引。
    pub fn append_child_primitives(&mut self, mut child: WidgetOutput) {
        let clip_base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        if !child.inspector_params.is_empty() {
            let inspector_base = u32::try_from(self.inspector_params.len()).unwrap_or(u32::MAX);
            if inspector_base != 0 {
                for payload in &mut child.payloads {
                    if let Some(idx) = payload.image_extended_inspector_idx() {
                        *payload =
                            payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                    }
                }
            }
            self.inspector_params.extend(child.inspector_params);
        }
        relocate_and_append_primitives(
            &mut self.primitives,
            &mut self.payloads,
            &mut self.clips,
            child.primitives,
            child.payloads,
            child.clips,
        );
        relocate_and_append_icons(&mut self.icons, child.icons, clip_base, 0);
        self.surfaces.extend(child.surfaces);
    }
}

/// 合并子图元、载荷与局部裁剪表，并在拼接前自动重定位 `extra_payload_idx` 与 `clip_idx`。
fn relocate_and_append_primitives(
    dst_primitives: &mut Vec<GpuPrimitiveInstance>,
    dst_payloads: &mut Vec<GpuPayload>,
    dst_clips: &mut Vec<GpuClipNode>,
    mut src_primitives: Vec<GpuPrimitiveInstance>,
    src_payloads: Vec<GpuPayload>,
    src_clips: Vec<GpuClipNode>,
) {
    let payload_base = u32::try_from(dst_payloads.len()).unwrap_or(u32::MAX);
    let clip_base = u32::try_from(dst_clips.len()).unwrap_or(CLIP_NONE - 1);
    if payload_base != 0 || clip_base != 0 {
        for prim in &mut src_primitives {
            if payload_base != 0 && WidgetOutput::primitive_uses_payload(prim) {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
            }
            if clip_base != 0 && prim.clip_idx != CLIP_NONE {
                prim.clip_idx = prim.clip_idx.saturating_add(clip_base);
            }
        }
    }
    dst_primitives.extend(src_primitives);
    dst_payloads.extend(src_payloads);
    dst_clips.extend(src_clips);
}

/// 合并子延迟图标指令表，并在拼接前自动重定位 `clip_idx` 与 `transform_idx`。
fn relocate_and_append_icons(
    dst_icons: &mut Vec<IconDrawCommand>,
    mut src_icons: Vec<IconDrawCommand>,
    clip_base: u32,
    transform_base: u32,
) {
    if clip_base != 0 || transform_base != 0 {
        for cmd in &mut src_icons {
            if clip_base != 0 && cmd.clip_idx != CLIP_NONE {
                cmd.clip_idx = cmd.clip_idx.saturating_add(clip_base);
            }
            if transform_base != 0 {
                let raw_idx = cmd.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK;
                if raw_idx != 0 {
                    let anim_bit = cmd.transform_idx & unbound_gpu::TRANSFORM_ANIMATED_BIT;
                    cmd.transform_idx = anim_bit
                        | (raw_idx.saturating_add(transform_base)
                            & unbound_gpu::data::TRANSFORM_INDEX_MASK);
                }
            }
        }
    }
    dst_icons.extend(src_icons);
}

/// 将外层裁剪节点与控件局部裁剪节点求交，生成合并后的 [`GpuClipNode`]。
///
/// AABB 取精确矩形交集；非退化圆角 SDF 槽位（`radii != [0; 4]`）按外层优先顺序填入
/// `rounded_clip_0` / `rounded_clip_1`，若外层已占满 2 槽则保留外层圆角槽并叠加精确 AABB 交集。
/// 将布局/世界坐标系下的 [`GpuClipNode`] 通过当前活跃的二维仿射变换（如滚动平移）
/// 映射至视口/屏幕裁剪空间，使之与外层裁剪栈及着色器变换后图元坐标严格同源。
use unbound_gpu::{NOOP_ROUNDED_CLIP, is_finite_rounded_clip};

#[must_use]
pub fn transform_clip_node(mut node: GpuClipNode, affine: &unbound_math::Affine2) -> GpuClipNode {
    let [min_x, min_y, max_x, max_y] = node.aabb_clip;
    let aabb_rect = Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(0.0),
        (max_y - min_y).max(0.0),
    );
    let transformed_aabb = affine.transform_rect_bounds(&aabb_rect);
    node.aabb_clip = [
        transformed_aabb.min().x,
        transformed_aabb.min().y,
        transformed_aabb.max().x,
        transformed_aabb.max().y,
    ];
    if is_finite_rounded_clip(node.rounded_clip_0) {
        let r0 = center_half_rect(node.rounded_clip_0);
        node.rounded_clip_0 = affine.transform_rect_bounds(&r0).to_center_half();
    }
    if is_finite_rounded_clip(node.rounded_clip_1) {
        let r1 = center_half_rect(node.rounded_clip_1);
        node.rounded_clip_1 = affine.transform_rect_bounds(&r1).to_center_half();
    }
    node
}

#[must_use]
pub fn intersect_clip_nodes(outer: &GpuClipNode, inner: &GpuClipNode) -> GpuClipNode {
    let aabb = [
        outer.aabb_clip[0].max(inner.aabb_clip[0]),
        outer.aabb_clip[1].max(inner.aabb_clip[1]),
        outer.aabb_clip[2].min(inner.aabb_clip[2]),
        outer.aabb_clip[3].min(inner.aabb_clip[3]),
    ];
    let mut node = GpuClipNode::from_aabb(aabb);
    type RoundedClipSlot = ([f32; 4], [u16; 4], f32);
    let mut slots: [Option<RoundedClipSlot>; 2] = [None, None];
    let mut count = 0usize;
    for (rect, radii, corner_n) in [
        (outer.rounded_clip_0, outer.radii_0, outer.corner_n[0]),
        (outer.rounded_clip_1, outer.radii_1, outer.corner_n[1]),
        (inner.rounded_clip_0, inner.radii_0, inner.corner_n[0]),
        (inner.rounded_clip_1, inner.radii_1, inner.corner_n[1]),
    ] {
        if radii != [0; 4] && count < 2 {
            slots[count] = Some((rect, radii, corner_n));
            count += 1;
        }
    }
    if let Some((rect, radii, corner_n)) = slots[0] {
        node.rounded_clip_0 = rect;
        node.radii_0 = radii;
        node.corner_n[0] = corner_n;
    }
    if let Some((rect, radii, corner_n)) = slots[1] {
        node.rounded_clip_1 = rect;
        node.radii_1 = radii;
        node.corner_n[1] = corner_n;
    }
    if outer.is_corner_exempt() || inner.is_corner_exempt() {
        node.set_corner_exempt(true);
    }
    node
}

/// 当帧经 [`SurfaceChrome::resolve`] 解析的浮层主底板审计记录（供 `OverlayStackAudit` 校验无幽灵透明底板）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct OverlaySurfaceAuditRecord {
    /// 所属节点键。
    pub node: u64,
    /// 浮层主底板矩形。
    pub rect: Rect,
    /// `SurfaceChrome::resolve` 解析后的主底板原始填充不透明度（不含外层动效倍率）。
    pub resolved_fill_opacity: f32,
    /// 主底板最终解析绘制深度 `z`（用于校验常规流 `< PORTAL_Z_BASE` 禁挂及 `BackdropRequest.z` 对齐）。
    pub z: u16,
}

/// 将多个控件的输出收集到同一帧中。
///
/// 收集器还为每个控件记录其拥有的图元半开区间。该映射使*局部*重绘成为可能：
/// 悬停若仅改变五个图元，只需重写 `primitives[start..end]` 并上传这些字节，而非重传整个场景。
#[derive(Default)]
pub struct SceneCollector {
    /// 按绘制顺序排列的图元（在 `finalize_canvas_layer` 之后头部包含 `canvas_primitive_count` 个画布图元）。
    pub primitives: Vec<GpuPrimitiveInstance>,
    /// 收集阶段暂存的 [`PassLayer::Canvas`] 图元，帧末合入 `primitives` 头部。
    pub canvas_primitives: Vec<GpuPrimitiveInstance>,
    /// 归属 [`PassLayer::Canvas`] 的前导图元数量。
    pub canvas_primitive_count: u32,
    /// 画布图元按控件标识索引的局部区间。
    canvas_node_spans: FxHashMap<u64, (u32, u32)>,
    /// 变换表。
    pub transforms: Vec<GpuTransform>,
    /// 裁剪节点表。
    pub clips: Vec<GpuClipNode>,
    /// 图元引用的载荷数据。
    pub payloads: Vec<GpuPayload>,
    /// 当前帧全部 64B 扩展 HDR 检视参数表（索引与 `GpuPayload::_reserved[1]` 一一对应）。
    pub inspector_params: Vec<unbound_gpu::GpuInspectorParams>,
    /// 可拾取表面列表。
    pub regions: Vec<HitRegion>,
    /// 命中区域键 → 所属控件节点键。
    ///
    /// 多部件控件的 `sub_hits` 常用 `node ^ (1 << 63)` 一类合成键，它们不在
    /// 世界树中；运行时据此把这类命中映射回逻辑父链，使子部件同样参与冒泡。
    pub hit_owners: Vec<(u64, u64)>,
    /// 控件自带浮层表面（`OverlaySurface`）内命中节点到浮层键的归属映射。
    pub overlay_hit_owners: Vec<(u64, u64)>,
    /// 语义树。
    pub semantics: Semantics,
    /// 真正承载语义节点的控件键集合。
    ///
    /// 这里必须**显式登记**而不能用「语义树里是否存在该键」来反推：
    /// 语义根本身也占据一个键，若拿它做成员判断，任何恰好撞上该键的控件都会被
    /// 误判成语义节点，进而让语义根成为自己的子节点——遍历时陷入死循环。
    ///
    /// 登记时排除语义根，因此这里只含有真实控件的键。
    semantic_nodes: FxHashSet<u64>,
    /// 上一次完成语义层级重建时的语义控件键集合，用于 O(1) 判定键集是否变化。
    prev_semantic_nodes: FxHashSet<u64>,
    /// 本帧是否登记过不在 `prev_semantic_nodes` 中的新语义键。
    semantic_key_added_this_frame: bool,
    /// 是否已完成至少一次语义层级重建。
    semantic_hierarchy_initialized: bool,
    /// `rebuild_semantic_hierarchy` 复用缓冲区：`(child, parent)` 链接列表。
    sem_links_scratch: Vec<(u64, u64)>,
    /// `rebuild_semantic_hierarchy` 复用缓冲区：父键到分组索引的映射。
    sem_index_scratch: FxHashMap<u64, usize>,
    /// `rebuild_semantic_hierarchy` 复用缓冲区：按父键聚合的子节点列表。
    sem_groups_scratch: Vec<(u64, Vec<u64>)>,
    /// `rebuild_semantic_hierarchy` 复用缓冲区：已归属世界树的全部语义子节点集合。
    sem_moved_scratch: FxHashSet<u64>,
    /// `rebuild_semantic_hierarchy` 复用缓冲区：非世界树语义子节点去重集合。
    sem_seen_extra_scratch: FxHashSet<u64>,
    /// `rebuild_semantic_hierarchy` 复用缓冲区：暂存旧子列表以规避借用冲突。
    sem_existing_scratch: Vec<u64>,
    /// 本帧采集构建的声明式焦点拓扑树（供帧末交由 [`unbound_input::FocusManager::reconcile`] 调和）。
    pub focus_tree: FocusTree,
    /// 本帧收集到的全部可滚动区域（按绘制顺序排列，涵盖控件输出与壳层显式注册）。
    pub scroll_areas: Vec<ScrollableArea>,
    /// 按控件标识索引的各自图元区间。
    pub node_spans: FxHashMap<u64, (u32, u32)>,
    /// 本帧浮层产生的背景模糊请求。
    pub backdrops: Vec<crate::overlay::BackdropRequest>,
    /// 本帧由 `SurfaceChrome` 产出并与 `backdrops` 绑定的前景底板槽位，供超限自动降级使用。
    backdrop_surface_bindings: Vec<BackdropSurfaceBinding>,
    /// 当前帧表面材质解析上下文（ADR-0085，由宿主每帧同步）。
    surface_context: SurfaceContext,
    /// 当前帧全局圆角解析上下文（由宿主每帧同步，收集阶段自动作用于图元、裁剪、背板与命中热区）。
    corner_context: CornerContext,
    /// 当前帧全局外框与焦点标准化只读度量（ADR-0124，驱动 FocusRing 与内置控件 `outset_outline`）。
    outline_metrics: OutlineMetrics,
    /// 当前帧焦点环视觉显示策略（仅控制焦点环显隐，绝不影响选中外框，ADR-0124）。
    focus_visual_policy: FocusVisualPolicy,
    /// 当前激活的裁剪作用域栈（携带 `ClipKind` 以区分布局裁剪与滚动视口裁剪）。
    clip_stack: Vec<ClipStackEntry>,
    /// 当前激活的容器圆角几何上下文栈（与 `clip_stack` 正交，仅用于显式向内同心派生）。
    container_stack: Vec<ContainerCornerScope>,
    /// 缓存裁剪栈中最近的祖先滚动视口裁剪 `(clip_idx, world_bounds)`，随 `push_clip`/`pop_clip` 同步维护。
    top_scroll_clip: Option<(u32, Rect)>,
    /// 各控件对应的 Focus Adorner 图元半开区间（固定 2 槽：`[inner, outer]`）。
    focus_adorner_spans: FxHashMap<u64, (u32, u32)>,
    /// 各控件收集时的 Focus Adorner 与增量更新上下文（供 `update_owner_primitives` 同步重算）。
    focus_adorner_contexts: FxHashMap<u64, FocusAdornerContext>,
    /// 声明为 `self_focusable == true` 的焦点作用域容器几何与装饰上下文（仅在 `self_focusable` 为真时写入）。
    self_focusable_scope_adorners: FxHashMap<u64, (Rect, FocusAdornerContext)>,
    /// 当前激活的变换作用域栈（分别维护视觉累积仿射与命中测试累积仿射，支持纯视觉动画不偏移命中热区）。
    transform_stack: Vec<TransformStackEntry>,
    /// 当前激活的不透明度作用域栈（按嵌套层累乘后的归一化值 `0.0..=1.0`）。
    opacity_stack: Vec<f32>,
    /// 可选视口逻辑矩形（供浮层边界参考）。
    viewport: Option<Rect>,
    /// 本帧浮层基准 Z 下限（例如处于模态层内部时，使嵌套弹层抬升至模态层之上）。
    overlay_z_floor: u16,
    /// 本帧已分配的 `overlay.key -> overlay_z` 映射表（确保同浮层跨步发射共享基准 Z）。
    overlay_z_alloc: FxHashMap<u64, u16>,
    /// 本帧 `LayerTier::GlobalIsland` 下一个分配槽位序号（步进 128，上限 `GLOBAL_ISLAND_MAX - 127`）。
    next_window_overlay_slot: u16,
    /// 当帧经 `SurfaceChrome::resolve` 解析的浮层主底板审计记录（供 `OverlayStackAudit` 校验无幽灵透明底板）。
    pub overlay_surface_audits: Vec<OverlaySurfaceAuditRecord>,
    /// 本帧 `LayerTier::TransientPopup` 下一个分配槽位序号。
    next_popup_slot: u16,
    /// 本帧 `LayerTier::ModalStack` 下一个分配槽位序号。
    next_modal_slot: u16,
    /// 本帧 `LayerTier::TopMost` / `GlobalNotice` 下一个分配槽位序号。
    next_topmost_slot: u16,
    /// 本帧 `OverlayKind::Toast` 各合批分层已占用的屏幕空间边界与对应 `LayerTier::GlobalNotice` 基准深度（ADR-0106）。
    toast_tier_rects: Vec<(u16, Vec<Rect>)>,
    /// 当前发射节点根 `(z_base, LayerTier)` 激活的层级上界守卫（`None` 表示不启用外部基准限制）。
    active_z_guard: Option<(u16, unbound_abi::LayerTier)>,
    /// 本帧被层级上界守卫捕获并钳制的越界诊断记录。
    layer_tier_overflows: Vec<LayerTierOverflowRecord>,
    /// 当前激活的不透明表面作用域嵌套深度（ADR-0128）。
    opaque_surface_depth: u32,
}

/// 当 `opaque_surface == true` 时置位 `PrimFlags::OPAQUE_SURFACE`。
///
/// 着色器（`common.glsl`）已按单通道 `DIRECT_RGBA_FILL` / `DIRECT_RGBA_BORDER` 豁免直接色，
/// 保留此标志位可确保混合「直接色填充 + 主题令牌边框/阴影」的图元仍正确采样不透明 LUT。
#[inline]
fn apply_opaque_surface_flag_to(prim: &mut GpuPrimitiveInstance, opaque_surface: bool) {
    if !opaque_surface {
        return;
    }
    prim.prim_type_and_flags |=
        u32::from(unbound_gpu::data::PrimFlags::OPAQUE_SURFACE.bits()) << 16;
}

/// RAII 作用域守卫，确保提前返回或 panic 展开时无损恢复 `opaque_surface_depth`。
struct OpaqueSurfaceScopeGuard<'c> {
    collector: &'c mut SceneCollector,
    prev_depth: u32,
}

impl Drop for OpaqueSurfaceScopeGuard<'_> {
    fn drop(&mut self) {
        self.collector.opaque_surface_depth = self.prev_depth;
    }
}

/// 记录由 `SurfaceChrome` 产出并与 `backdrops` 绑定的前景底板图元槽位，
/// 供帧末同帧去重 `split_z` 超出 `MAX_BACKDROP_TIERS` 时原地将超限高层安全降级为不透明实底。
#[derive(Copy, Clone, Debug)]
struct BackdropSurfaceBinding {
    /// 主底板图元在 `primitives`（或 `canvas_primitives`）中的索引。
    base_primitive_idx: usize,
    /// 可选 1px 顶部微高光图元索引（降级为 `Solid` 时隐藏）。
    highlight_primitive_idx: Option<usize>,
    /// 对应 `overlay_surface_audits` 审计记录索引（降级时同步刷新 `resolved_fill_opacity`）。
    audit_idx: Option<usize>,
    /// 图元是否位于 `canvas_primitives`。
    is_canvas: bool,
    /// 表面语义角色（决定 `Solid` 回退填充令牌：`Overlay -> ACRYLIC_FALLBACK`，`Panel -> SURFACE_RAISED`）。
    role: SurfaceRole,
    /// 调用方是否显式指定了 `fill_override`（保留自定义填充令牌，仅恢复实底不透明度）。
    has_fill_override: bool,
    /// 表面自身淡入淡出透明度（不含 `recipe.fill_opacity` 与外层作用域缩放，用于刷新审计记录）。
    chrome_opacity: f32,
    /// 叠加上下文不透明度作用域后的最终基础透明度（不含 `recipe.fill_opacity` 衰减）。
    effective_opacity: f32,
    /// 对应 `BackdropRequest` 在 `SceneCollector::backdrops` 中的索引。
    backdrop_idx: usize,
}

/// 裁剪作用域栈条目：记录裁剪表索引、屏幕空间有效视觉边界、命中测试有效裁剪边界及裁剪语义类别。
#[derive(Copy, Clone, Debug)]
struct ClipStackEntry {
    index: u32,
    bounds: Rect,
    hit_bounds: Option<Rect>,
    kind: ClipKind,
}

/// 变换作用域栈条目：记录变换表索引、视觉累积仿射与命中测试累积仿射（纯视觉变换不污染 `hit_affine`）。
#[derive(Copy, Clone, Debug)]
struct TransformStackEntry {
    index: u32,
    visual_affine: unbound_math::Affine2,
    hit_affine: Option<unbound_math::Affine2>,
}

/// 单个控件收集时的 Focus Adorner 与局部增量更新上下文。
#[derive(Copy, Clone, Debug)]
struct FocusAdornerContext {
    /// 最近祖先滚动视口裁剪（无滚动祖先时为 `None`，表示 `CLIP_NONE`）。
    scroll_clip: Option<(u32, Rect)>,
    /// 控件自身的常规图元裁剪索引（供 `update_owner_primitives` 重定位控件主体图元）。
    active_clip_idx: Option<u32>,
    /// 收集时的累积变换索引（供 `update_owner_primitives` 重定位控件主体图元）。
    active_transform_idx: Option<u32>,
    /// 收集时的累积仿射变换（用于将 `FocusVisualSpec::rect` 投影至屏幕空间）。
    active_transform: Option<unbound_math::Affine2>,
    /// 焦点内层 1px 衬边所属的 `LayerTier` 顶槽深度。
    z_inner: u16,
    /// 焦点外层 2px 主描边所属的 `LayerTier` 顶槽深度。
    z_outer: u16,
    /// 收集时继承的累积不透明度。
    opacity: f32,
}

/// 构造单个控件的 Win11 双层高对比度 Focus Adorner 图元对 `[inner, outer]`（默认度量与默认圆角）。
///
/// 供未经过 [`SceneCollector`] 的独立渲染宿主直接复用与主场景收集器一致的外扩几何、
/// 向内描边同心圆角与双层 Token 契约；如需接入全局 [`OutlineMetrics`] 与 [`CornerContext`]，
/// 请调用 [`build_focus_adorner_primitives_with_metrics`] 或 [`build_focus_adorner_primitives_from_theme`]。
#[must_use]
pub fn build_focus_adorner_primitives(
    spec: FocusVisualSpec,
    z_inner: u16,
    z_outer: u16,
    clip_idx: u32,
    opacity: f32,
) -> [GpuPrimitiveInstance; 2] {
    build_focus_adorner_primitives_with_metrics(
        spec,
        OutlineMetrics::default(),
        CornerContext::default(),
        z_inner,
        z_outer,
        clip_idx,
        opacity,
    )
}

/// 结合全局 [`OutlineMetrics`] 与 [`CornerContext`] 构造双层高对比度 Focus Adorner 图元对 `[inner, outer]`（ADR-0124）。
#[must_use]
pub fn build_focus_adorner_primitives_with_metrics(
    spec: FocusVisualSpec,
    metrics: OutlineMetrics,
    corner: CornerContext,
    z_inner: u16,
    z_outer: u16,
    clip_idx: u32,
    opacity: f32,
) -> [GpuPrimitiveInstance; 2] {
    let (margin_x, margin_y) = spec.margin.outset_with_metrics(metrics);
    let outer_rect = Rect::new(
        spec.rect.origin.x - margin_x,
        spec.rect.origin.y - margin_y,
        spec.rect.size.x + margin_x * 2.0,
        spec.rect.size.y + margin_y * 2.0,
    );
    build_focus_adorner_primitives_for_outer_rect(
        spec, outer_rect, metrics, corner, z_inner, z_outer, clip_idx, opacity,
    )
}

/// 直接从 [`ThemeState`] 读取外框度量并结合 [`CornerContext`] 构造双层 Focus Adorner 图元对 `[inner, outer]`。
#[must_use]
pub fn build_focus_adorner_primitives_from_theme(
    spec: FocusVisualSpec,
    theme: &ThemeState,
    corner: CornerContext,
    z_inner: u16,
    z_outer: u16,
    clip_idx: u32,
    opacity: f32,
) -> [GpuPrimitiveInstance; 2] {
    build_focus_adorner_primitives_with_metrics(
        spec,
        theme.outline_metrics(),
        corner,
        z_inner,
        z_outer,
        clip_idx,
        opacity,
    )
}

/// 基于已结算的外框矩形、[`OutlineMetrics`] 与 [`CornerContext`] 构造双层 Focus Adorner 图元对 `[inner, outer]`。
#[expect(clippy::too_many_arguments)]
fn build_focus_adorner_primitives_for_outer_rect(
    spec: FocusVisualSpec,
    outer_rect: Rect,
    metrics: OutlineMetrics,
    corner: CornerContext,
    z_inner: u16,
    z_outer: u16,
    clip_idx: u32,
    opacity: f32,
) -> [GpuPrimitiveInstance; 2] {
    let outer_stroke_width = if metrics.focus_ring_outer_width.is_finite() {
        metrics.focus_ring_outer_width.max(0.0)
    } else {
        FOCUS_ADORNER_OUTER_STROKE_WIDTH
    };
    let inner_stroke_width = if metrics.focus_ring_inner_width.is_finite() {
        metrics.focus_ring_inner_width.max(0.0)
    } else {
        FOCUS_ADORNER_INNER_STROKE_WIDTH
    };
    // GPU `PrimType::Stroke` 向内绘制 `border_width` 像素，因此内层衬边外沿紧贴外层主描边内沿。
    let inner_rect = Rect::new(
        outer_rect.origin.x + outer_stroke_width,
        outer_rect.origin.y + outer_stroke_width,
        (outer_rect.size.x - outer_stroke_width * 2.0).max(0.0),
        (outer_rect.size.y - outer_stroke_width * 2.0).max(0.0),
    );
    let (r_inner, r_outer) = spec.concentric_radii_with(metrics, corner);
    let effective_n = corner.settings.effective_n();
    let base_opacity = opacity.clamp(0.0, 1.0);

    let mut inner = primitive::instance(
        inner_rect,
        [r_inner; 4],
        Token::NONE,
        Token::FOCUS_RING_INNER,
        inner_stroke_width,
        0.0,
        unbound_gpu::data::PrimType::Stroke,
        unbound_gpu::data::SubElement::FocusRing,
        z_inner,
    );
    inner.set_corner_n(effective_n);
    inner.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        z_inner,
        if spec.double_layer { base_opacity } else { 0.0 },
    );
    inner.clip_idx = clip_idx;
    inner.transform_idx = 0;

    let mut outer = primitive::instance(
        outer_rect,
        [r_outer; 4],
        Token::NONE,
        Token::FOCUS_RING,
        outer_stroke_width,
        0.0,
        unbound_gpu::data::PrimType::Stroke,
        unbound_gpu::data::SubElement::FocusRing,
        z_outer,
    );
    outer.set_corner_n(effective_n);
    outer.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_outer, base_opacity);
    outer.clip_idx = clip_idx;
    outer.transform_idx = 0;

    [inner, outer]
}

/// 在场景收集上下文中结算变换、滚动视口贴边轻推并构造 Focus Adorner 图元对 `[inner, outer]`。
fn build_focus_adorner_primitives_in_context(
    spec: FocusVisualSpec,
    ctx: FocusAdornerContext,
    metrics: OutlineMetrics,
    corner: CornerContext,
) -> [GpuPrimitiveInstance; 2] {
    let world_rect = match ctx.active_transform {
        Some(affine) => affine.transform_rect_bounds(&spec.rect),
        None => spec.rect,
    };
    let (margin_x, margin_y) = spec.margin.outset_with_metrics(metrics);
    let mut outer_rect = Rect::new(
        world_rect.origin.x - margin_x,
        world_rect.origin.y - margin_y,
        world_rect.size.x + margin_x * 2.0,
        world_rect.size.y + margin_y * 2.0,
    );

    let clip_idx = if let Some((scroll_clip_idx, scroll_rect)) = ctx.scroll_clip {
        // 当控件主体完全位于滚动视口内、仅外扩焦点框触边时向内轻推（Clamp / Nudge）防缺边；
        // 当控件主体已部分滚出视口时不做轻推，严格服从滚动视口裁剪。
        const EPS: f32 = 1e-3;
        let body_fully_inside = world_rect.min().x >= scroll_rect.min().x - EPS
            && world_rect.min().y >= scroll_rect.min().y - EPS
            && world_rect.max().x <= scroll_rect.max().x + EPS
            && world_rect.max().y <= scroll_rect.max().y + EPS;
        if body_fully_inside {
            let min_x = outer_rect.min().x.max(scroll_rect.min().x);
            let min_y = outer_rect.min().y.max(scroll_rect.min().y);
            let max_x = outer_rect.max().x.min(scroll_rect.max().x);
            let max_y = outer_rect.max().y.min(scroll_rect.max().y);
            outer_rect = Rect::new(
                min_x,
                min_y,
                (max_x - min_x).max(0.0),
                (max_y - min_y).max(0.0),
            );
        }
        scroll_clip_idx
    } else {
        CLIP_NONE
    };

    build_focus_adorner_primitives_for_outer_rect(
        spec,
        outer_rect,
        metrics,
        corner,
        ctx.z_inner,
        ctx.z_outer,
        clip_idx,
        ctx.opacity,
    )
}

/// 单次层级（`LayerTier`）上界越界钳制诊断记录（ADR-0060 / ADR-0147 防穿透硬不变量）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LayerTierOverflowRecord {
    /// 触发越界钳制的节点或控件稳定键。
    pub key: u64,
    /// 节点根 `z_base` 所属的 [`unbound_abi::LayerTier`]。
    pub band: unbound_abi::LayerTier,
    /// 节点根基准深度 `z_base`。
    pub z_base: u16,
    /// 叠加局部偏移后尝试输出的原始深度（`> band.max()`）。
    pub attempted_z: u16,
    /// 钳制后的最终深度（`== band.max()`）。
    pub clamped_z: u16,
}

/// 判断全局圆角上下文是否处于默认恒等态（`scale == 1.0` 且标准圆弧 `n == 2.0`）。
#[inline]
fn is_identity_corner_context(corner: CornerContext) -> bool {
    !corner.settings.is_sharp()
        && (corner.settings.effective_radius_scale() - 1.0).abs() <= f32::EPSILON
        && (corner.settings.effective_n() - 2.0).abs() <= f32::EPSILON
}

/// 容器圆角几何上下文栈条目，记录父容器逻辑矩形、已按 `CornerContext` 缩放一次的四角圆角半径与超椭圆曲率指数。
///
/// 与 `clip_stack` 正交维护，仅用于显式（opt-in）向内同心圆角派生，绝不隐式改写未声明同心语义的子图元。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContainerCornerScope {
    /// 父容器逻辑矩形（与子图元处于同一坐标系，坐标边差 `gap` 已含内描边宽度 `bw`）。
    pub rect: Rect,
    /// 父容器已按当前 `CornerContext` 缩放一次的四角圆角半径（`[TL, TR, BR, BL]`）。
    pub scaled_radii: [f32; 4],
    /// 父容器当前生效的超椭圆曲率指数（`effective_n()`）。
    pub corner_n: f32,
}

impl ContainerCornerScope {
    /// 基于基准未缩放四角圆角与当前 [`CornerContext`] 构建容器作用域条目（仅缩放一次 `R_outer`）。
    #[must_use]
    pub fn from_base(rect: Rect, base_radii: [f32; 4], corner: CornerContext) -> Self {
        let scaled_radii = if corner.settings.is_sharp() {
            [0.0; 4]
        } else {
            corner.apply_to_radii(base_radii, false)
        };
        Self {
            rect,
            scaled_radii,
            corner_n: corner.settings.effective_n(),
        }
    }

    /// 相对于本容器作用域推导子矩形的向内同心四角圆角（不二次缩放 `R_outer`，保留 `effective_n()`）。
    #[must_use]
    pub fn resolve_inner(
        self,
        child_rect: Rect,
        fallback_base_radii: [f32; 4],
        corner: CornerContext,
    ) -> unbound_theme::ResolvedCorner {
        corner.resolve_concentric_inner_from_scaled(
            [
                self.rect.origin.x,
                self.rect.origin.y,
                self.rect.size.x,
                self.rect.size.y,
            ],
            self.scaled_radii,
            [
                child_rect.origin.x,
                child_rect.origin.y,
                child_rect.size.x,
                child_rect.size.y,
            ],
            fallback_base_radii,
        )
    }
}

/// [`SceneCollector`] 容器圆角作用域 RAII 守卫，析构时自动弹出对应作用域（对齐 ADR-0147 栈范式）。
pub struct ContainerCornerGuard<'a> {
    collector: &'a mut SceneCollector,
}

impl Drop for ContainerCornerGuard<'_> {
    fn drop(&mut self) {
        let _ = self.collector.pop_container_corner();
    }
}

impl core::ops::Deref for ContainerCornerGuard<'_> {
    type Target = SceneCollector;

    fn deref(&self) -> &Self::Target {
        self.collector
    }
}

impl core::ops::DerefMut for ContainerCornerGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.collector
    }
}

/// 将全局圆角上下文应用到单个 GPU 图元实例（豁免 `PrimFlags::CORNER_EXEMPT` 与非圆角图元）。
fn apply_corner_to_primitive(prim: &mut GpuPrimitiveInstance, corner: CornerContext) {
    apply_corner_to_primitive_in_scope(prim, corner, None);
}

/// 统一圆角结算点：当 `concentric` 为 `Some((scope, fallback_base_radii))` 时执行单次向内同心结算
/// （复用已缩放一次的 `scope.scaled_radii`，扣除逻辑像素 `gap`，保留 `effective_n()`，不设 `CORNER_EXEMPT`）；
/// 为 `None` 时执行既有全局圆角缩放。
fn apply_corner_to_primitive_in_scope(
    prim: &mut GpuPrimitiveInstance,
    corner: CornerContext,
    concentric: Option<(ContainerCornerScope, [f32; 4])>,
) {
    if prim.is_corner_exempt() {
        return;
    }
    let effective_n = corner.settings.effective_n();
    match prim.prim_type() {
        PrimType::ConcaveCorner => {
            if corner.settings.is_sharp() {
                prim.corner_radii = [0; 4];
            } else {
                // ConcaveCorner 的 `radii[2]` 与 `prim.size`/圆心几何强耦合，禁止单独缩放尺寸，仅同步曲率指数。
                prim.set_corner_n(effective_n);
            }
        }
        PrimType::RoundedRect | PrimType::Image | PrimType::Stroke | PrimType::Shadow => {
            if let Some((scope, fallback_base_radii)) = concentric {
                let child_rect = Rect::new(
                    prim.local_pos[0],
                    prim.local_pos[1],
                    prim.size[0],
                    prim.size[1],
                );
                let resolved = scope.resolve_inner(child_rect, fallback_base_radii, corner);
                prim.corner_radii = f16::pack_radii(resolved.radii);
                prim.set_corner_n(resolved.corner_n);
            } else {
                let radii = f16::unpack_radii(prim.corner_radii);
                let scaled = corner.apply_to_radii(radii, false);
                prim.corner_radii = f16::pack_radii(scaled);
                prim.set_corner_n(effective_n);
            }
        }
        PrimType::Glyph
        | PrimType::GlyphColor
        | PrimType::Curve
        | PrimType::Line
        | PrimType::ProceduralGrid
        | PrimType::Triangle
        | PrimType::Arc => {}
    }
}

/// 将全局圆角上下文应用到单个 GPU 裁剪节点（缩放 `radii_0`/`radii_1` 并同步 `corner_n`；
/// 当槽位半径归零时同步重置对应 `rounded_clip_*` 为无操作哨兵）。
fn apply_corner_to_clip(clip: &mut GpuClipNode, corner: CornerContext) {
    if clip.is_corner_exempt() {
        return;
    }
    let effective_n = corner.settings.effective_n();
    if clip.radii_0 != [0; 4] {
        let r0 = f16::unpack_radii(clip.radii_0);
        clip.radii_0 = f16::pack_radii(corner.apply_to_radii(r0, false));
    }
    if clip.radii_0 == [0; 4] {
        clip.rounded_clip_0 = NOOP_ROUNDED_CLIP;
    }
    if clip.radii_1 != [0; 4] {
        let r1 = f16::unpack_radii(clip.radii_1);
        clip.radii_1 = f16::pack_radii(corner.apply_to_radii(r1, false));
    }
    if clip.radii_1 == [0; 4] {
        clip.rounded_clip_1 = NOOP_ROUNDED_CLIP;
    }
    clip.set_corner_n_pair(effective_n, effective_n);
}

/// 将全局圆角上下文应用到单条背板模糊请求。
fn apply_corner_to_backdrop(backdrop: &mut crate::overlay::BackdropRequest, corner: CornerContext) {
    backdrop.corner_radii = corner.apply_to_radii(backdrop.corner_radii, false);
    backdrop.corner_n = corner.settings.effective_n();
}

/// 将全局圆角上下文应用到单个命中区域（缩放 `Shape::Rounded` 与 `ClipRect` 半径并写入 `corner_n`）。
fn apply_corner_to_hit(hit: &mut HitRegion, corner: CornerContext) {
    let effective_n = corner.settings.effective_n();
    if let unbound_input::Shape::Rounded { radii, corner_n } = &mut hit.shape {
        *radii = corner.apply_to_radii(*radii, false);
        *corner_n = effective_n;
    }
    if let Some(clip) = hit.clip.as_mut() {
        if clip.radii != [0.0; 4] {
            clip.radii = corner.apply_to_radii(clip.radii, false);
        }
        clip.corner_n = effective_n;
    }
}

/// 将裁剪槽位的 `(centre, half-extent)` 形式还原为矩形。
fn center_half_rect(slot: [f32; 4]) -> Rect {
    Rect::new(
        slot[0] - slot[2],
        slot[1] - slot[3],
        slot[2] * 2.0,
        slot[3] * 2.0,
    )
}

impl SceneCollector {
    /// 创建语义树以 `root` 为根的空收集器。
    #[must_use]
    pub fn new(root: u64) -> Self {
        Self {
            semantics: Semantics::new(root),
            surface_context: SurfaceContext::default().with_supports_backdrop(true),
            ..Self::default()
        }
    }

    /// 设置当前帧表面材质解析上下文（ADR-0085），并同步其携带的 [`CornerContext`]。
    pub const fn set_surface_context(&mut self, ctx: SurfaceContext) {
        self.surface_context = ctx;
        self.corner_context = ctx.corner;
    }

    /// 返回当前帧表面材质解析上下文。
    #[must_use]
    pub const fn surface_context(&self) -> SurfaceContext {
        self.surface_context
    }

    /// 设置当前帧全局圆角解析上下文，并同步至 [`SurfaceContext::corner`]。
    pub const fn set_corner_context(&mut self, ctx: CornerContext) {
        self.corner_context = ctx;
        self.surface_context.corner = ctx;
    }

    /// 返回当前帧全局圆角解析上下文。
    #[must_use]
    pub const fn corner_context(&self) -> CornerContext {
        self.corner_context
    }

    /// 设置当前帧全局外框与焦点标准化只读度量（ADR-0124）。
    pub const fn set_outline_metrics(&mut self, metrics: OutlineMetrics) {
        self.outline_metrics = metrics;
    }

    /// 通过 [`OutlineSettings`] 同步当前帧全局外框与焦点度量（自动钳制超界与非有限值）。
    pub fn set_outline_settings(&mut self, settings: OutlineSettings) {
        self.outline_metrics = settings.metrics();
    }

    /// 从 [`ThemeState`] 同步当前帧全局外框与焦点度量（ADR-0124）。
    pub fn set_outline_from_theme(&mut self, theme: &ThemeState) {
        self.outline_metrics = theme.outline_metrics();
    }

    /// 返回当前帧全局外框与焦点标准化只读度量。
    #[must_use]
    pub const fn outline_metrics(&self) -> OutlineMetrics {
        self.outline_metrics
    }

    /// 设置当前帧焦点环视觉显示策略（仅控制焦点环显隐，绝不影响选中外框，ADR-0124）。
    pub const fn set_focus_visual_policy(&mut self, policy: FocusVisualPolicy) {
        self.focus_visual_policy = policy;
    }

    /// 返回当前帧焦点环视觉显示策略。
    #[must_use]
    pub const fn focus_visual_policy(&self) -> FocusVisualPolicy {
        self.focus_visual_policy
    }

    /// 按当前帧 [`OutlineMetrics`] 与 [`CornerContext`] 原地结算 `output.outset_outlines` 中的外扩选框图元。
    fn apply_outset_outlines(&self, output: &mut WidgetOutput, corner_ctx: CornerContext) {
        if output.outset_outlines.is_empty() {
            return;
        }
        let outline_metrics = self.outline_metrics;
        for spec in &output.outset_outlines {
            let resolved_inner_radii = spec
                .inner_prim_index
                .and_then(|idx| output.primitives.get(idx))
                .map(|inner| f16::unpack_radii(inner.corner_radii));
            if let Some(primitive) = output.primitives.get_mut(spec.prim_index) {
                if let Some(inner_radii) = resolved_inner_radii {
                    primitive::apply_outset_outline_spec_resolved(
                        primitive,
                        *spec,
                        inner_radii,
                        outline_metrics,
                        corner_ctx,
                    );
                } else {
                    primitive::apply_outset_outline_spec(
                        primitive,
                        *spec,
                        outline_metrics,
                        corner_ctx,
                    );
                }
            }
        }
    }

    /// 设置当前节点子树根 `z_base` 及其上界守卫 `LayerTier`，使后续收集的图元、背板与命中热区严格受限于该 `band.max()`。
    pub const fn set_active_z_guard(&mut self, guard: Option<(u16, unbound_abi::LayerTier)>) {
        self.active_z_guard = guard;
    }

    /// 设置当前节点子树根 `z_base`，按 [`unbound_abi::LayerTier::classify`] 推导上界守卫。
    pub const fn set_active_z_base(&mut self, z_base: Option<u16>) {
        self.active_z_guard = match z_base {
            Some(z) => Some((z, unbound_abi::LayerTier::classify(z))),
            None => None,
        };
    }

    /// 追加单条背板模糊请求；自动应用当前 [`CornerContext`]，并在存在激活 `LayerTier` 上界守卫时执行钳制。
    pub fn push_backdrop(&mut self, mut request: BackdropRequest) {
        apply_corner_to_backdrop(&mut request, self.corner_context);
        self.push_resolved_backdrop(request);
    }

    /// 追加已由 [`SurfaceChrome::resolve`] 应用过圆角上下文的背板模糊请求，避免二次缩放。
    ///
    /// 自动应用当前变换作用域偏移/仿射、与当前裁剪栈有效视口区域求交（裁空则跳过提交）、
    /// 乘算当前作用域不透明度，并在存在激活 `LayerTier` 上界守卫时执行钳制。
    fn push_resolved_backdrop(&mut self, mut request: BackdropRequest) {
        if let Some(entry) = self.transform_stack.last().copied() {
            request.rect = entry.visual_affine.transform_rect_bounds(&request.rect);
        }
        if let Some(entry) = self.clip_stack.last().copied() {
            request.rect = request.rect.intersect(&entry.bounds);
        }
        if request.rect.is_empty() {
            return;
        }
        let active_opacity = self.current_opacity();
        if active_opacity < 0.9999 {
            request.opacity = (request.opacity * active_opacity).clamp(0.0, 1.0);
        }
        if let Some((z_base, band)) = self.active_z_guard {
            request.z = self.clamp_z_for_guard(request.node, z_base, band, request.z);
        }
        self.backdrops.push(request);
    }

    /// 返回本帧被层级（`LayerTier`）上界守卫捕获并钳制的越界诊断记录切片。
    #[must_use]
    pub fn layer_tier_overflows(&self) -> &[LayerTierOverflowRecord] {
        &self.layer_tier_overflows
    }

    /// 将任意 `u16` 绘制深度钳制在指定 `band.max()` 之内，越界时记录诊断。
    fn clamp_z_for_guard(
        &mut self,
        key: u64,
        z_base: u16,
        band: unbound_abi::LayerTier,
        z: u16,
    ) -> u16 {
        let band_max = band.max();
        if z > band_max {
            self.layer_tier_overflows.push(LayerTierOverflowRecord {
                key,
                band,
                z_base,
                attempted_z: z,
                clamped_z: band_max,
            });
            band_max
        } else {
            z
        }
    }

    /// 将任意 `u16` 绘制深度钳制在 `z_base` 所属 [`unbound_abi::LayerTier::max`] 之内，越界时记录诊断。
    fn clamp_z_for_base(&mut self, key: u64, z_base: u16, z: u16) -> u16 {
        self.clamp_z_for_guard(key, z_base, unbound_abi::LayerTier::classify(z_base), z)
    }

    /// 将任意 `u32` 命中深度钳制在指定 `band.max()` 之内，越界时记录诊断。
    fn clamp_hit_z_for_guard(
        &mut self,
        key: u64,
        z_base: u16,
        band: unbound_abi::LayerTier,
        z: u32,
    ) -> u32 {
        let band_max = band.max();
        if z > u32::from(band_max) {
            self.layer_tier_overflows.push(LayerTierOverflowRecord {
                key,
                band,
                z_base,
                attempted_z: u16::try_from(z).unwrap_or(u16::MAX),
                clamped_z: band_max,
            });
            u32::from(band_max)
        } else {
            z
        }
    }

    /// 将任意 `u32` 命中深度钳制在 `z_base` 所属 [`unbound_abi::LayerTier::max`] 之内，越界时记录诊断。
    fn clamp_hit_z_for_base(&mut self, key: u64, z_base: u16, z: u32) -> u32 {
        self.clamp_hit_z_for_guard(key, z_base, unbound_abi::LayerTier::classify(z_base), z)
    }

    /// 获取本帧采集构建的 [`FocusTree`] 只读引用，供帧末执行 `FocusManager::reconcile`。
    #[must_use]
    pub const fn focus_tree(&self) -> &FocusTree {
        &self.focus_tree
    }

    /// 获取本帧 [`FocusTree`] 可变引用。
    #[must_use]
    pub fn focus_tree_mut(&mut self) -> &mut FocusTree {
        &mut self.focus_tree
    }

    /// 在焦点拓扑树中打开一个子 [`FocusScope`]。
    pub fn begin_focus_scope(&mut self, scope: FocusScope) {
        self.focus_tree.begin_scope(scope);
    }

    /// 仅在 `scope.self_focusable == true` 时记录容器几何与当前 [`FocusAdornerContext`]，
    /// 供帧末 Focus Adorner Pass 在缺乏显式 `WidgetOutput::focus_visual` 时兜底自动补画。
    pub fn record_self_focusable_scope_rect(&mut self, scope: FocusScope, rect: Rect) {
        if !scope.self_focusable {
            return;
        }
        let key = scope.id.as_focus_id().raw();
        if key == 0 {
            return;
        }
        let focus_band = if let Some((_, band)) = self.active_z_guard {
            band
        } else {
            unbound_abi::LayerTier::Flow
        };
        let z_outer = focus_band.max();
        let z_inner = z_outer.saturating_sub(1);
        let focus_ctx = FocusAdornerContext {
            scroll_clip: self.active_scroll_clip(),
            active_clip_idx: self.clip_stack.last().map(|entry| entry.index),
            active_transform_idx: self.transform_stack.last().map(|entry| entry.index),
            active_transform: self.transform_stack.last().map(|entry| entry.visual_affine),
            z_inner,
            z_outer,
            opacity: self.current_opacity(),
        };
        self.self_focusable_scope_adorners
            .insert(key, (rect, focus_ctx));
    }

    /// 在 Focus Adorner Pass 末尾为当前键盘聚焦的自聚焦容器兜底补画双层焦点指示器。
    ///
    /// 严格满足全部守卫条件才发射图元：
    /// 1. `show_focus_ring == true`（隔绝指针点击态与失活窗口）；
    /// 2. `focus_visual_policy != FocusVisualPolicy::Never`；
    /// 3. `!self.focus_adorner_spans.contains_key(&focused_id.raw())`（避免与显式上报双画）；
    /// 4. 目标不属于文本输入家族（`!self.focus_tree.text_input_mode(focused_id).is_active()`）；
    /// 5. 对应 `scope_id.as_focus_id() == focused_id` 且已登记非零矩形。
    pub fn apply_self_focusable_scope_adorner_fallback(
        &mut self,
        focused_id: FocusId,
        show_focus_ring: bool,
        base_radius: f32,
    ) -> bool {
        if !show_focus_ring || self.focus_visual_policy == FocusVisualPolicy::Never {
            return false;
        }
        let key = focused_id.raw();
        if key == 0 || self.focus_adorner_spans.contains_key(&key) {
            return false;
        }
        if self.focus_tree.text_input_mode(focused_id).is_active() {
            return false;
        }
        let Some(&(rect, focus_ctx)) = self.self_focusable_scope_adorners.get(&key) else {
            return false;
        };
        if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return false;
        }
        let mut adorner_prims = build_focus_adorner_primitives_in_context(
            FocusVisualSpec::new(rect, base_radius),
            focus_ctx,
            self.outline_metrics,
            self.corner_context,
        );
        let opaque_surface = self.opaque_surface_depth > 0;
        for prim in &mut adorner_prims {
            apply_opaque_surface_flag_to(prim, opaque_surface);
        }
        let a_start = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
        self.primitives.extend(adorner_prims);
        let a_end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
        self.focus_adorner_contexts.insert(key, focus_ctx);
        self.focus_adorner_spans.insert(key, (a_start, a_end));
        true
    }

    /// 在焦点拓扑树中关闭当前栈顶 [`FocusScope`]。
    pub fn end_focus_scope(&mut self) {
        self.focus_tree.end_scope();
    }

    /// 向当前栈顶作用域追加一个 [`FocusNode`]。
    pub fn push_focus_node(&mut self, node: FocusNode) {
        self.focus_tree.push_node(node);
    }

    /// 回放一组声明式 [`FocusEmit`] 指令，并自动兜底闭合未配对的局部作用域以防止污染后续兄弟节点；
    /// 若提供宿主键 `owner_key`，同时将全部子 [`FocusNode`] 与 [`FocusScope`] 标识写入 `hit_owners`。
    fn replay_focus_emits(
        &mut self,
        owner_key: Option<u64>,
        emits: impl IntoIterator<Item = FocusEmit>,
    ) {
        let mut open_depth: usize = 0;
        for emit in emits {
            match emit {
                FocusEmit::BeginScope(scope) => {
                    if let Some(owner) = owner_key {
                        let scope_raw = scope.id.as_focus_id().raw();
                        if scope_raw != 0 {
                            self.hit_owners.push((scope_raw, owner));
                        }
                    }
                    self.focus_tree.begin_scope(scope);
                    open_depth = open_depth.saturating_add(1);
                }
                FocusEmit::EndScope => {
                    if open_depth > 0 {
                        self.focus_tree.end_scope();
                        open_depth -= 1;
                    }
                }
                FocusEmit::Node(node) => {
                    if let Some(owner) = owner_key {
                        let node_raw = node.id.raw();
                        if node_raw != 0 {
                            self.hit_owners.push((node_raw, owner));
                        }
                    }
                    self.focus_tree.push_node(node);
                }
            }
        }
        for _ in 0..open_depth {
            self.focus_tree.end_scope();
        }
    }

    /// 清空每帧绘制、命中、裁剪与辅助缓冲（不动 `Semantics` 持久化状态）。
    fn clear_frame_buffers(&mut self) {
        self.primitives.clear();
        self.canvas_primitives.clear();
        self.canvas_primitive_count = 0;
        self.canvas_node_spans.clear();
        self.transforms.clear();
        self.clips.clear();
        self.payloads.clear();
        self.inspector_params.clear();
        self.regions.clear();
        self.hit_owners.clear();
        self.overlay_hit_owners.clear();
        self.focus_tree.clear();
        self.scroll_areas.clear();
        self.node_spans.clear();
        self.backdrops.clear();
        self.backdrop_surface_bindings.clear();
        self.clip_stack.clear();
        self.container_stack.clear();
        self.top_scroll_clip = None;
        self.focus_adorner_spans.clear();
        self.focus_adorner_contexts.clear();
        self.self_focusable_scope_adorners.clear();
        self.transform_stack.clear();
        self.opacity_stack.clear();
        self.viewport = None;
        self.overlay_z_floor = 0;
        self.overlay_z_alloc.clear();
        self.next_window_overlay_slot = 0;
        self.overlay_surface_audits.clear();
        self.next_popup_slot = 0;
        self.next_modal_slot = 0;
        self.next_topmost_slot = 0;
        self.toast_tier_rects.clear();
        self.active_z_guard = None;
        self.layer_tier_overflows.clear();
        self.opaque_surface_depth = 0;
        self.semantic_nodes.clear();
    }

    /// 为新的一帧重置收集器，复用既有内存分配（含完整重置语义树）。
    pub fn reset(&mut self, root: u64) {
        self.clear_frame_buffers();
        self.prev_semantic_nodes.clear();
        self.semantic_key_added_this_frame = false;
        self.semantic_hierarchy_initialized = false;
        self.semantics.reset(root);
        // 语义根节点必须存在：AccessKit 的树以它为根，语义路径也从它起步。
        // 若根节点已存在则保留其元数据（标题/窗口边界），仅在缺席时补建默认窗口根。
        // 根不登记进 `semantic_nodes`：它是语义树本身的根，不是某个控件。
        if self.semantics.get(root).is_none() {
            self.semantics.upsert(
                root,
                A11yNode::new(accesskit::Role::Window, String::new(), Rect::ZERO),
            );
        }
    }

    /// 结束当前帧的语义增量 Diff，裁剪本帧未再访问的失活语义节点。
    pub fn end_semantic_frame(&mut self) {
        let _ = self.semantics.end_frame();
    }

    /// 开启新一帧的增量场景收集：清空渲染与命中缓冲，但保留 `Semantics` 树状态以支持真增量更新。
    pub fn begin_frame(&mut self, root: u64) {
        self.clear_frame_buffers();
        self.semantic_key_added_this_frame = false;
        if self.semantics.root() != root {
            self.prev_semantic_nodes.clear();
            self.semantic_hierarchy_initialized = false;
        }
        self.semantics.begin_frame(root);
    }

    /// 登记一个控件的语义节点。
    ///
    /// 与 [`Semantics::upsert`] 的区别在于：本方法会把键记入 `semantic_nodes`，
    /// 使该控件在后续的层级重建中被识别为「承载语义」的世界节点。
    /// 语义根不经过本方法登记。
    pub fn upsert_semantic(&mut self, key: u64, node: A11yNode) {
        if self.semantic_nodes.insert(key) && !self.prev_semantic_nodes.contains(&key) {
            self.semantic_key_added_this_frame = true;
        }
        self.semantics.upsert(key, node);
    }

    /// 该键是否承载语义节点（不含语义根）。
    #[must_use]
    pub fn has_semantic_node(&self, key: u64) -> bool {
        self.semantic_nodes.contains(&key)
    }

    /// 仅当世界树拓扑变化、语义节点键集变化或尚未完成初始化时重建语义层级。
    ///
    /// 返回 `true` 表示执行了重建，`false` 表示命中 O(1) 跳过路径。
    pub fn rebuild_semantic_hierarchy_if_needed(
        &mut self,
        world: &UiWorld,
        topology_changed: bool,
    ) -> bool {
        let semantic_set_changed = self.semantic_key_added_this_frame
            || self.semantic_nodes.len() != self.prev_semantic_nodes.len();
        if self.semantic_hierarchy_initialized && !topology_changed && !semantic_set_changed {
            return false;
        }
        self.rebuild_semantic_hierarchy(world);
        true
    }

    /// 依据世界树的层级关系重建语义树的父子结构。
    ///
    /// 语义节点的键与控件键一致；世界树里的纯布局容器（行、列、内边距盒）没有
    /// 语义节点，其子孙会自动上浮到**最近的语义祖先**之下。这样 Agent 看到的
    /// 层级与界面上的视觉嵌套一致，而不是一棵扁平的节点列表。
    ///
    /// 必须在全部控件推入之后调用：此时世界树与语义节点都已齐备。
    pub fn rebuild_semantic_hierarchy(&mut self, world: &UiWorld) {
        if self.semantics.is_empty() {
            return;
        }
        let root = self.semantics.root();
        // 语义子节点 → 语义父键（复用内部缓冲避免每帧堆分配）。
        let mut links = std::mem::take(&mut self.sem_links_scratch);
        links.clear();
        self.collect_semantic_links(world, world.root(), root, &mut links);
        if links.is_empty() {
            self.sem_links_scratch = links;
            self.prev_semantic_nodes.clear();
            self.prev_semantic_nodes
                .extend(self.semantic_nodes.iter().copied());
            self.semantic_key_added_this_frame = false;
            self.semantic_hierarchy_initialized = true;
            return;
        }
        // 按父键分组。分组顺序必须让父节点先于子节点写入：
        // `set_children` 会把子节点从旧父节点摘下，顺序颠倒会让子节点的父链
        // 被后写入的父节点清掉。
        self.sem_index_scratch.clear();
        for (_, children) in &mut self.sem_groups_scratch {
            children.clear();
        }
        let mut group_count = 0usize;
        for &(child, parent) in &links {
            let index = match self.sem_index_scratch.get(&parent) {
                Some(&index) => index,
                None => {
                    let index = group_count;
                    if index < self.sem_groups_scratch.len() {
                        self.sem_groups_scratch[index].0 = parent;
                        self.sem_groups_scratch[index].1.clear();
                    } else {
                        self.sem_groups_scratch.push((parent, Vec::new()));
                    }
                    self.sem_index_scratch.insert(parent, index);
                    group_count += 1;
                    index
                }
            };
            self.sem_groups_scratch[index].1.push(child);
        }
        self.sem_moved_scratch.clear();
        for (_, children) in &self.sem_groups_scratch[..group_count] {
            self.sem_moved_scratch.extend(children.iter().copied());
        }
        for idx in 0..group_count {
            let parent = self.sem_groups_scratch[idx].0;
            // 保留已挂在 `parent` 下的非世界树语义子节点（如 `sub_a11y` / `overlay.a11y`），
            // 避免 `set_children` 覆写子列表时将其从树中摘离沦为孤立节点。
            // `sem_moved_scratch` 已涵盖全部世界树子节点，配合 `sem_seen_extra_scratch` 消除 O(N^2) 检查。
            self.sem_seen_extra_scratch.clear();
            self.sem_existing_scratch.clear();
            self.sem_existing_scratch
                .extend_from_slice(self.semantics.children_of(parent));
            let children = &mut self.sem_groups_scratch[idx].1;
            for &child in &self.sem_existing_scratch {
                if !self.sem_moved_scratch.contains(&child)
                    && self.semantics.is_frame_alive(child)
                    && self.semantics.get(child).is_some()
                    && self.sem_seen_extra_scratch.insert(child)
                {
                    children.push(child);
                }
            }
            self.semantics.set_children(parent, children);
        }
        self.sem_links_scratch = links;
        self.prev_semantic_nodes.clear();
        self.prev_semantic_nodes
            .extend(self.semantic_nodes.iter().copied());
        self.semantic_key_added_this_frame = false;
        self.semantic_hierarchy_initialized = true;
    }

    /// 递归收集语义节点与其最近语义祖先的对应关系。
    fn collect_semantic_links(
        &self,
        world: &UiWorld,
        id: NodeId,
        ancestor: u64,
        links: &mut Vec<(u64, u64)>,
    ) {
        for child in world.children(id) {
            let Some(data) = world.get(child) else {
                continue;
            };
            let key = data.desc.key;
            if key == self.semantics.root() {
                // 世界节点恰好占用了语义根键：它不是语义节点，语义根另有其人。
                // 把它当成普通语义节点会产出「根是根的子节点」的自环。
                // 按纯布局容器的规则处理，让其子孙上浮到最近的语义祖先。
                self.collect_semantic_links(world, child, ancestor, links);
                continue;
            }
            if self.has_semantic_node(key) {
                links.push((key, ancestor));
                self.collect_semantic_links(world, child, key, links);
            } else {
                // 纯布局容器自身没有语义，其子孙上浮到最近的语义祖先。
                self.collect_semantic_links(world, child, ancestor, links);
            }
        }
    }

    /// 为随后推入的所有控件开启普通布局裁剪作用域（[`ClipKind::Layout`]），直至调用 [`Self::pop_clip`]。
    ///
    /// `node` 描述新的裁剪区域；当存在父作用域时，其圆角槽位会折叠进 `rounded_clip_1`，
    /// 有效边界取两者的交集。返回的索引供子图元引用。
    pub fn push_clip(&mut self, node: GpuClipNode, world_bounds: Rect) -> u32 {
        self.push_clip_with_kind(node, world_bounds, ClipKind::Layout)
    }

    /// 为随后推入的所有控件开启滚动视口裁剪作用域（[`ClipKind::ScrollViewport`]），直至调用 [`Self::pop_clip`]。
    ///
    /// Focus Adorner 图元会严格服从最近的滚动视口裁剪边界，不会在控件滚出视口后产生幽灵悬浮框。
    pub fn push_scroll_clip(&mut self, node: GpuClipNode, world_bounds: Rect) -> u32 {
        self.push_clip_with_kind(node, world_bounds, ClipKind::ScrollViewport)
    }

    /// 开启纯视觉裁剪作用域（仅作用于图元、毛玻璃背板与焦点装饰，绝不裁切 `HitRegion`），
    /// 适用于弹层滑出等纯视觉入场动画，配合 [`Self::pop_clip`] 平衡出栈。
    pub fn push_visual_clip(&mut self, node: GpuClipNode, world_bounds: Rect) -> u32 {
        self.push_clip_internal(node, world_bounds, ClipKind::Layout, false)
    }

    /// 按显式 [`ClipKind`] 开启裁剪作用域，直至调用 [`Self::pop_clip`]。
    pub fn push_clip_with_kind(
        &mut self,
        node: GpuClipNode,
        world_bounds: Rect,
        kind: ClipKind,
    ) -> u32 {
        self.push_clip_internal(node, world_bounds, kind, true)
    }

    fn push_clip_internal(
        &mut self,
        mut node: GpuClipNode,
        world_bounds: Rect,
        kind: ClipKind,
        affects_hit: bool,
    ) -> u32 {
        apply_corner_to_clip(&mut node, self.corner_context);
        let mut bounds = world_bounds;
        if let Some(entry) = self.transform_stack.last().copied() {
            node = transform_clip_node(node, &entry.visual_affine);
            bounds = entry.visual_affine.transform_rect_bounds(&bounds);
        }
        let parent_hit_bounds = self.clip_stack.last().and_then(|entry| entry.hit_bounds);
        let hit_bounds = if affects_hit {
            let own_hit = match self
                .transform_stack
                .last()
                .and_then(|entry| entry.hit_affine)
            {
                Some(affine) => affine.transform_rect_bounds(&world_bounds),
                None => world_bounds,
            };
            Some(match parent_hit_bounds {
                Some(parent) => own_hit.intersect(&parent),
                None => own_hit,
            })
        } else {
            parent_hit_bounds
        };
        if let Some(&parent_entry) = self.clip_stack.last() {
            let parent_idx = parent_entry.index;
            let parent_bounds = parent_entry.bounds;
            bounds = bounds.intersect(&parent_bounds);
            let [min_x, min_y, max_x, max_y] = node.aabb_clip;
            let own = Rect::new(
                min_x,
                min_y,
                (max_x - min_x).max(0.0),
                (max_y - min_y).max(0.0),
            );
            let folded = own.intersect(&bounds);
            node.aabb_clip = [
                folded.min().x,
                folded.min().y,
                folded.max().x,
                folded.max().y,
            ];
            if let Some(parent) = self.clips.get(parent_idx as usize) {
                node.rounded_clip_1 = parent.rounded_clip_0;
                node.radii_1 = parent.radii_0;
                node.corner_n[1] = parent.corner_n[0];
                // 第四个圆角祖先会被丢弃：将其圆弧折叠进保留的槽位，
                // 使 3 层以上嵌套仍保持外层圆角而非退化为直角。
                // 无操作槽位的圆角半径为零，因此投影不会影响保留槽位。
                let kept_rect = center_half_rect(node.rounded_clip_1);
                let dropped_rect = center_half_rect(parent.rounded_clip_1);
                let kept_radii = node.radii_1.map(f16_to_f32);
                let dropped_radii = parent.radii_1.map(f16_to_f32);
                node.radii_1 =
                    project_rounded_radii(kept_rect, kept_radii, dropped_rect, dropped_radii)
                        .map(f32_to_f16);
            }
        }
        let index = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
        self.clips.push(node);
        self.clip_stack.push(ClipStackEntry {
            index,
            bounds,
            hit_bounds,
            kind,
        });
        if kind == ClipKind::ScrollViewport {
            self.top_scroll_clip = Some((index, bounds));
        }
        index
    }

    /// 返回当前裁剪栈中最近的祖先滚动视口裁剪 `(clip_idx, world_bounds)`；若无滚动祖先则返回 `None`。
    #[must_use]
    pub const fn active_scroll_clip(&self) -> Option<(u32, Rect)> {
        self.top_scroll_clip
    }

    /// 关闭最内层裁剪作用域。
    pub fn pop_clip(&mut self) {
        if matches!(
            self.clip_stack.pop(),
            Some(entry) if entry.kind == ClipKind::ScrollViewport
        ) {
            self.top_scroll_clip = self
                .clip_stack
                .iter()
                .rev()
                .find(|entry| entry.kind == ClipKind::ScrollViewport)
                .map(|entry| (entry.index, entry.bounds));
        }
    }

    /// 压入容器圆角几何上下文作用域（基准未缩放圆角在此按 `corner_context` 缩放一次，与 `clip_stack` 正交）。
    pub fn push_container_corner(
        &mut self,
        rect: Rect,
        base_radii: [f32; 4],
    ) -> ContainerCornerScope {
        let scope = ContainerCornerScope::from_base(rect, base_radii, self.corner_context);
        self.container_stack.push(scope);
        scope
    }

    /// 压入已按 `corner_context` 缩放一次的容器圆角几何上下文作用域（避免重复缩放）。
    pub fn push_container_corner_scaled(
        &mut self,
        rect: Rect,
        scaled_radii: [f32; 4],
        corner_n: f32,
    ) -> ContainerCornerScope {
        let scope = ContainerCornerScope {
            rect,
            scaled_radii,
            corner_n,
        };
        self.container_stack.push(scope);
        scope
    }

    /// 弹出最内层容器圆角几何上下文作用域。
    pub fn pop_container_corner(&mut self) -> Option<ContainerCornerScope> {
        self.container_stack.pop()
    }

    /// 返回当前最内层容器圆角几何上下文作用域（若存在）。
    #[must_use]
    pub fn current_container_corner(&self) -> Option<ContainerCornerScope> {
        self.container_stack.last().copied()
    }

    /// 在对称 closure 作用域内压入容器圆角几何上下文，退出时自动弹出（与 `clip_stack` 正交）。
    pub fn with_container_corner<R>(
        &mut self,
        rect: Rect,
        base_radii: [f32; 4],
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let mut guard = self.container_corner_guard(rect, base_radii);
        f(&mut guard)
    }

    /// 压入容器圆角几何上下文并返回 RAII 守卫，守卫析构时自动弹出对应作用域。
    #[must_use]
    pub fn container_corner_guard(
        &mut self,
        rect: Rect,
        base_radii: [f32; 4],
    ) -> ContainerCornerGuard<'_> {
        let _ = self.push_container_corner(rect, base_radii);
        ContainerCornerGuard { collector: self }
    }

    /// 基于当前最内层容器圆角作用域推导子矩形的向内同心圆角；无激活作用域时回退至普通角色缩放。
    #[must_use]
    pub fn resolve_concentric_inner(
        &self,
        child_rect: Rect,
        fallback_base_radii: [f32; 4],
    ) -> unbound_theme::ResolvedCorner {
        if let Some(scope) = self.current_container_corner() {
            scope.resolve_inner(child_rect, fallback_base_radii, self.corner_context)
        } else {
            self.corner_context
                .resolve_radii(fallback_base_radii, false)
        }
    }

    /// 通过单一结算点 [`apply_corner_to_primitive_in_scope`] 将向内同心圆角一次性写入图元
    /// （先缩放 `R_outer` 再扣逻辑 `gap`，保留 `effective_n()`，绝不二次缩放、绝不复用 `CORNER_EXEMPT`）。
    pub fn apply_concentric_inner_to_primitive(
        &self,
        prim: &mut GpuPrimitiveInstance,
        fallback_base_radii: [f32; 4],
    ) {
        apply_corner_to_primitive_in_scope(
            prim,
            self.corner_context,
            self.current_container_corner()
                .map(|scope| (scope, fallback_base_radii)),
        );
    }

    /// 统一结算图元列表的圆角：对 `fallbacks` 声明的索引在 `outer` 容器圆角作用域内执行单次向内同心结算，
    /// 其余图元仅在 `apply_default_corner` 为 `true` 时执行常规全局圆角缩放。
    fn settle_primitives_with_concentric(
        &mut self,
        primitives: &mut [GpuPrimitiveInstance],
        fallbacks: &[(usize, [f32; 4])],
        outer: Option<(Rect, [f32; 4])>,
        apply_default_corner: bool,
    ) {
        if fallbacks.is_empty() {
            if apply_default_corner {
                let corner_ctx = self.corner_context;
                for primitive in primitives {
                    apply_corner_to_primitive(primitive, corner_ctx);
                }
            }
            return;
        }
        let apply_in_scope = |collector: &Self, prims: &mut [GpuPrimitiveInstance]| {
            if !apply_default_corner {
                // 无需触碰非同心图元时直接按索引 O(M) 结算。
                for &(idx, fallback) in fallbacks {
                    if let Some(primitive) = prims.get_mut(idx) {
                        collector.apply_concentric_inner_to_primitive(primitive, fallback);
                    }
                }
                return;
            }
            let corner_ctx = collector.corner_context;
            let mut sorted: smallvec::SmallVec<[(usize, [f32; 4]); 8]> =
                fallbacks.iter().copied().collect();
            sorted.sort_unstable_by_key(|&(i, _)| i);
            let mut cursor = 0usize;
            for (idx, primitive) in prims.iter_mut().enumerate() {
                while cursor < sorted.len() && sorted[cursor].0 < idx {
                    cursor += 1;
                }
                if cursor < sorted.len() && sorted[cursor].0 == idx {
                    collector.apply_concentric_inner_to_primitive(primitive, sorted[cursor].1);
                    cursor += 1;
                } else {
                    apply_corner_to_primitive(primitive, corner_ctx);
                }
            }
        };
        if let Some((outer_rect, outer_base_radii)) = outer {
            self.with_container_corner(outer_rect, outer_base_radii, |c| {
                apply_in_scope(c, primitives);
            });
        } else {
            apply_in_scope(self, primitives);
        }
    }

    /// 为随后推入的所有控件开启变换作用域，直至调用 [`Self::pop_transform`]。
    ///
    /// 作用域平移量为所有激活作用域之和，因此子节点只需引用最内层变换索引。
    /// 表的槽位 `0` 始终为单位变换。
    pub fn push_transform(&mut self, transform: GpuTransform) -> u32 {
        self.push_transform_internal(transform, true)
    }

    /// 开启纯视觉变换作用域（仅平移/变换图元、毛玻璃背板与嵌套视觉裁剪，绝不偏移 `HitRegion`），
    /// 适用于弹层滑出等纯视觉过渡动画，配合 [`Self::pop_transform`] 平衡出栈。
    pub fn push_visual_transform(&mut self, transform: GpuTransform) -> u32 {
        self.push_transform_internal(transform, false)
    }

    fn push_transform_internal(&mut self, transform: GpuTransform, affects_hit: bool) -> u32 {
        if self.transforms.is_empty() {
            self.transforms.push(GpuTransform::IDENTITY);
        }
        let flags = transform.flags;
        let local_affine = transform.to_affine();
        let parent = self.transform_stack.last().copied();
        let visual_affine = if let Some(parent_entry) = parent {
            parent_entry.visual_affine.then(&local_affine)
        } else {
            local_affine
        };
        let parent_hit = parent.and_then(|entry| entry.hit_affine);
        let hit_affine = if affects_hit {
            Some(match parent_hit {
                Some(parent_affine) => parent_affine.then(&local_affine),
                None => local_affine,
            })
        } else {
            parent_hit
        };
        let mut gpu = GpuTransform::from_affine(visual_affine);
        gpu.flags = flags;
        let index = u32::try_from(self.transforms.len()).unwrap_or(CLIP_NONE - 1);
        self.transforms.push(gpu);
        self.transform_stack.push(TransformStackEntry {
            index,
            visual_affine,
            hit_affine,
        });
        index
    }

    /// 关闭最内层变换作用域。
    pub fn pop_transform(&mut self) {
        self.transform_stack.pop();
    }

    /// 开启嵌套不透明度作用域（与外层作用域累乘后应用于后续所有图元）。
    pub fn push_opacity(&mut self, opacity: f32) {
        let local = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let parent = self.current_opacity();
        self.opacity_stack.push((parent * local).clamp(0.0, 1.0));
    }

    /// 关闭最内层不透明度作用域。
    pub fn pop_opacity(&mut self) {
        self.opacity_stack.pop();
    }

    /// 返回当前最内层不透明度作用域的累积不透明度（无作用域时为 `1.0`）。
    #[must_use]
    pub fn current_opacity(&self) -> f32 {
        self.opacity_stack.last().copied().unwrap_or(1.0)
    }

    /// 返回当前是否处于不透明表面作用域内（[`Self::with_opaque_surface`]）。
    #[inline]
    #[must_use]
    pub const fn in_opaque_surface_scope(&self) -> bool {
        self.opaque_surface_depth > 0
    }

    /// 开启一层可嵌套的不透明表面作用域（ADR-0128）。
    ///
    /// 须与 [`Self::pop_opaque_surface`] 成对调用；业务与控件代码优先使用 panic 安全的 [`Self::with_opaque_surface`]。
    #[inline]
    pub fn push_opaque_surface(&mut self) {
        self.opaque_surface_depth = self.opaque_surface_depth.saturating_add(1);
    }

    /// 关闭最内层不透明表面作用域（下界钳制在 `0`）。
    #[inline]
    pub fn pop_opaque_surface(&mut self) {
        self.opaque_surface_depth = self.opaque_surface_depth.saturating_sub(1);
    }

    /// 进入可嵌套的不透明表面作用域（ADR-0128）。
    ///
    /// 在 `f` 执行期间发射的图元（含常规控件、表面、叠加层、预构建场景与焦点饰框）会自动置位
    /// `PrimFlags::OPAQUE_SURFACE`，使其在透明云母窗口中采样未校准的不透明副主题 LUT；
    /// 退出作用域（含提前返回或 panic 展开）时自动恢复外层嵌套深度。
    pub fn with_opaque_surface<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let guard = OpaqueSurfaceScopeGuard {
            prev_depth: self.opaque_surface_depth,
            collector: self,
        };
        guard.collector.opaque_surface_depth = guard.prev_depth.saturating_add(1);
        f(guard.collector)
    }

    /// 返回当前最内层变换作用域累积的屏幕空间平移偏移量。
    #[must_use]
    pub fn active_offset(&self) -> Vec2 {
        self.transform_stack
            .last()
            .and_then(|entry| entry.hit_affine)
            .map_or(Vec2::ZERO, |affine| Vec2::new(affine.tx, affine.ty))
    }

    /// Return the composed 2D affine transform of the active transform scope.
    #[must_use]
    pub fn active_transform(&self) -> unbound_math::Affine2 {
        self.transform_stack
            .last()
            .map_or(unbound_math::Affine2::IDENTITY, |entry| entry.visual_affine)
    }

    /// 追加单个控件的输出，并预留固定数量的图元槽位，使动态字形串不会导致后续控件的区间偏移。
    ///
    /// 未使用槽位以全透明实例填充，因此增减字符仅改变实际绘制的槽位而不会整体移动场景。
    /// 当输出超出预留数量时，区间长度向上取整到下一个 2 的幂。
    pub fn push_with_capacity(
        &mut self,
        key: u64,
        mut output: WidgetOutput,
        reserved_slots: usize,
    ) {
        let target = if output.primitives.len() > reserved_slots {
            output.primitives.len().next_power_of_two()
        } else {
            reserved_slots
        };
        output
            .primitives
            .resize_with(target, GpuPrimitiveInstance::default);
        self.push(key, output);
    }

    /// 注册一个由框架底层基础设施托管的可滚动区域（自动应用当前变换与裁剪上下文）。
    pub fn register_scroll_area(&mut self, mut desc: ScrollableArea) {
        if desc.layer != unbound_input::PORTAL_LAYER {
            if let Some(affine) = self
                .transform_stack
                .last()
                .and_then(|entry| entry.hit_affine)
            {
                desc.viewport = affine.transform_rect_bounds(&desc.viewport);
                if let Some(host) = desc.scrollbar_host_rect {
                    desc.scrollbar_host_rect = Some(affine.transform_rect_bounds(&host));
                }
            }
            if desc.clip_idx == CLIP_NONE {
                if let Some(entry) = self.clip_stack.last().copied() {
                    let clip_idx = entry.index;
                    desc.clip_idx = clip_idx;
                }
            }
        }
        self.scroll_areas.push(desc);
    }

    /// 取出本帧收集到的全部可滚动区域。
    pub fn take_scroll_areas(&mut self) -> Vec<ScrollableArea> {
        std::mem::take(&mut self.scroll_areas)
    }

    /// 追加一份自包含的预构建场景（例如外壳自绘的场景表）。
    ///
    /// 预构建场景的载荷、变换、裁剪索引都从 0 起算，而收集器把这些表拼成单一的
    /// 全局数组。直接按切片拼接会让整段文本读到前序控件的 UV——每段文字都渲染成
    /// 其它文字的乱码混合。这里统一重定位三类索引后再追加。
    ///
    /// `transforms` 须自带索引 0 的单位变换，与收集器的约定一致。
    pub fn append_scene(
        &mut self,
        primitives: &[GpuPrimitiveInstance],
        transforms: &[GpuTransform],
        clips: &[GpuClipNode],
        payloads: &[GpuPayload],
    ) {
        let payload_base = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
        let transform_base = u32::try_from(self.transforms.len()).unwrap_or(u32::MAX);
        let clip_base = u32::try_from(self.clips.len()).unwrap_or(u32::MAX);
        let corner = self.corner_context;
        let opaque_surface = self.opaque_surface_depth > 0;
        self.primitives.extend(primitives.iter().map(|primitive| {
            let mut primitive = *primitive;
            apply_corner_to_primitive(&mut primitive, corner);
            apply_opaque_surface_flag_to(&mut primitive, opaque_surface);
            primitive.extra_payload_idx = primitive.extra_payload_idx.saturating_add(payload_base);
            let animated = primitive.transform_idx & TRANSFORM_ANIMATED_BIT;
            let index = (primitive.transform_idx & TRANSFORM_INDEX_MASK)
                .saturating_add(transform_base)
                & TRANSFORM_INDEX_MASK;
            primitive.transform_idx = animated | index;
            if primitive.clip_idx != CLIP_NONE {
                primitive.clip_idx = primitive.clip_idx.saturating_add(clip_base);
            }
            primitive
        }));
        self.transforms.extend_from_slice(transforms);
        self.clips.extend(clips.iter().map(|clip| {
            let mut clip = *clip;
            apply_corner_to_clip(&mut clip, corner);
            clip
        }));
        self.payloads.extend_from_slice(payloads);
    }

    /// 将平铺图像输出推入场景收集器，确保屏幕空间 `viewport` 裁剪框不被瓦片局部旋转 `local_tf` 二次变换。
    ///
    /// `desc.viewport` 定义在未施加瓦片局部旋转的父/视口坐标系下，因此先于 `local_tf`
    /// 推入裁剪作用域，再推入 `local_tf` 提交瓦片图元，使 45°/90°/自由角度与偏心平移下的裁剪框保持精确。
    pub fn push_tiled_image(&mut self, key: u64, desc: &TiledImageDesc) {
        let (mut out, local_tf) = emit_tiled_image(desc);
        if out.primitives.is_empty() {
            return;
        }
        let has_viewport_clip = !out.clips.is_empty();
        if has_viewport_clip {
            let clip_node = out.clips[0];
            out.clips.clear();
            for prim in &mut out.primitives {
                prim.clip_idx = CLIP_NONE;
            }
            self.push_clip(clip_node, desc.viewport);
        }
        if let Some(affine) = local_tf {
            self.push_transform(GpuTransform::from_affine(affine));
        }
        self.push(key, out);
        if local_tf.is_some() {
            self.pop_transform();
        }
        if has_viewport_clip {
            self.pop_clip();
        }
    }

    /// 追加单个控件的输出并记录其拥有的图元区间。
    /// 按标准 Fluent 选框原语在指定视口裁剪范围内追加橡皮筋叠加层。
    pub fn push_marquee_overlay(
        &mut self,
        key: u64,
        marquee_viewport_rect: Rect,
        viewport_clip: Rect,
        accent: unbound_math::Color,
        z: f32,
    ) {
        let out = emit_marquee_overlay(marquee_viewport_rect, viewport_clip, accent, z);
        if !out.primitives.is_empty() {
            self.push(key, out);
        }
    }

    /// 零 Taffy 节点直接向 [`SceneCollector`] 批量发射画布瓦片直通层（ADR-0020 / ADR-0063）。
    pub fn push_canvas_tile_layer(
        &mut self,
        key: u64,
        bounds: Rect,
        tiles: &[CanvasTileDraw],
        z_base: u16,
        clip: bool,
    ) {
        self.push_canvas_tile_layer_in_layer(key, bounds, tiles, z_base, clip, PassLayer::Ui);
    }

    /// 零 Taffy 节点向 [`SceneCollector`] 的指定渲染通道与 chunk 原点发射画布瓦片直通层。
    pub fn push_canvas_tile_layer_in_layer(
        &mut self,
        key: u64,
        bounds: Rect,
        tiles: &[CanvasTileDraw],
        z_base: u16,
        clip: bool,
        pass_layer: PassLayer,
    ) {
        let out = emit_canvas_tile_layer_in_layer(bounds, tiles, z_base, clip, pass_layer, [0, 0]);
        if !out.primitives.is_empty() {
            self.push(key, out);
        }
    }

    /// 当前激活裁剪栈顶的裁剪表索引（无裁剪时返回 `CLIP_NONE`）。
    #[must_use]
    pub fn active_clip_index(&self) -> u32 {
        self.clip_stack
            .last()
            .map_or(CLIP_NONE, |entry| entry.index)
    }

    /// 当前激活变换栈顶的变换表索引（无变换时返回 `0`，即单位变换）。
    #[must_use]
    pub fn active_transform_index(&self) -> u32 {
        self.transform_stack.last().map_or(0, |entry| entry.index)
    }

    /// 当前激活不透明度栈的累乘不透明度。
    #[must_use]
    pub fn active_opacity(&self) -> f32 {
        self.current_opacity()
    }

    /// 当前激活的层级（`LayerTier`）上界守卫（若有）。
    #[must_use]
    pub const fn active_z_guard(&self) -> Option<(u16, unbound_abi::LayerTier)> {
        self.active_z_guard
    }

    /// 原地修补已有动画槽位对应的图元与载荷切片（CPU Tier 2 零 `view()` 快路径，ADR-0107）。
    ///
    /// 当且仅当新发射的 `output` 与既定切片长度完全匹配（且不含外部变换/裁剪/浮层/表面/聚焦环等结构变化）时，
    /// 按记录时的 `clip_idx`、`transform_idx`、`opacity`、`z_guard`、`corner_context` 与 `payload_range`
    /// 原地覆写并返回 `true`；否则不修改任何缓冲并返回 `false`，由调用方无感退回 Tier 1 / 全帧重建。
    #[expect(clippy::too_many_arguments)]
    pub fn patch_retained_slot(
        &mut self,
        span_key: u64,
        prim_range: (usize, usize),
        payload_range: (usize, usize),
        clip_idx: u32,
        transform_idx: u32,
        opacity: f32,
        z_guard: Option<(u16, unbound_abi::LayerTier)>,
        mut output: WidgetOutput,
    ) -> bool {
        if output.pass_layer != PassLayer::Ui
            || !output.surfaces.is_empty()
            || !output.transforms.is_empty()
            || !output.clips.is_empty()
            || !output.overlays.is_empty()
            || !output.inspector_params.is_empty()
            || output.focus_visual.is_some()
        {
            return false;
        }
        if prim_range.1 < prim_range.0
            || prim_range.1 > self.primitives.len()
            || payload_range.1 < payload_range.0
            || payload_range.1 > self.payloads.len()
        {
            return false;
        }
        if output.primitives.len() != (prim_range.1 - prim_range.0)
            || output.payloads.len() != (payload_range.1 - payload_range.0)
        {
            return false;
        }

        let concentric_outer = output.concentric_outer;
        self.settle_primitives_with_concentric(
            &mut output.primitives,
            &output.concentric_prim_fallbacks,
            concentric_outer,
            true,
        );
        self.apply_outset_outlines(&mut output, self.corner_context);
        if opacity < 0.9999 {
            for primitive in &mut output.primitives {
                let scaled = (primitive.opacity() * opacity).clamp(0.0, 1.0);
                primitive.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), scaled);
            }
        }
        if transform_idx != 0 {
            for primitive in &mut output.primitives {
                if primitive.transform_idx == 0 {
                    primitive.transform_idx = transform_idx;
                }
            }
        }
        if clip_idx != CLIP_NONE {
            for primitive in &mut output.primitives {
                if primitive.clip_idx == CLIP_NONE {
                    primitive.clip_idx = clip_idx;
                }
            }
        }
        if let Some((z_base, band)) = z_guard {
            for primitive in &mut output.primitives {
                let raw_z = primitive.depth_u16();
                let clamped_z = self.clamp_z_for_guard(span_key, z_base, band, raw_z);
                if clamped_z != raw_z {
                    primitive.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(clamped_z, primitive.opacity());
                }
            }
        }
        let payload_base = u32::try_from(payload_range.0).unwrap_or(u32::MAX);
        if payload_base != 0 {
            for primitive in &mut output.primitives {
                primitive.extra_payload_idx =
                    primitive.extra_payload_idx.saturating_add(payload_base);
            }
        }

        self.primitives[prim_range.0..prim_range.1].copy_from_slice(&output.primitives);
        self.payloads[payload_range.0..payload_range.1].copy_from_slice(&output.payloads);
        true
    }

    /// 将暂存的 [`PassLayer::Canvas`] 图元合入 `primitives` 头部，并返回其数量。
    pub fn finalize_canvas_layer(&mut self) -> u32 {
        let canvas_count = u32::try_from(self.canvas_primitives.len()).unwrap_or(u32::MAX);
        self.canvas_primitive_count = canvas_count;
        if canvas_count == 0 {
            self.canvas_node_spans.clear();
            return 0;
        }
        for (start, end) in self.node_spans.values_mut() {
            *start = start.saturating_add(canvas_count);
            *end = end.saturating_add(canvas_count);
        }
        for (start, end) in self.focus_adorner_spans.values_mut() {
            *start = start.saturating_add(canvas_count);
            *end = end.saturating_add(canvas_count);
        }
        for (key, span) in self.canvas_node_spans.drain() {
            self.node_spans.insert(key, span);
        }
        let canvas_offset = canvas_count as usize;
        for binding in &mut self.backdrop_surface_bindings {
            if binding.is_canvas {
                binding.is_canvas = false;
            } else {
                binding.base_primitive_idx =
                    binding.base_primitive_idx.saturating_add(canvas_offset);
                if let Some(hl_idx) = binding.highlight_primitive_idx.as_mut() {
                    *hl_idx = hl_idx.saturating_add(canvas_offset);
                }
            }
        }
        let mut combined = core::mem::take(&mut self.canvas_primitives);
        combined.append(&mut self.primitives);
        self.primitives = combined;
        canvas_count
    }

    /// 校验并执行单帧多段后景切分上限（`MAX_BACKDROP_TIERS = 4`，ADR-0069）。
    ///
    /// 当本帧去重后的正 `split_z` 数量不超过 `MAX_BACKDROP_TIERS` 时零开销直接返回 `0`；
    /// 超出上限时严禁把更高 `split_z` 的 `BackdropRequest` 合并进第 4 段 `tiers[3]` 提前合成，
    /// 而是原地将超限高层对应的 `SurfaceChrome` 底板降级为 `SurfaceStyle::Solid` 不透明实底
    /// （完整保留尺寸、圆角、描边、阴影与深度 `z`），并移除超限 `BackdropRequest`，返回被降级的请求条数。
    pub fn enforce_backdrop_tier_budget(&mut self) -> usize {
        let mut distinct_pos_z: Vec<u16> = self
            .backdrops
            .iter()
            .map(|b| b.z)
            .filter(|&z| z > 0)
            .collect();
        distinct_pos_z.sort_unstable();
        distinct_pos_z.dedup();
        if distinct_pos_z.len() <= unbound_gpu::MAX_BACKDROP_TIERS {
            return 0;
        }
        let max_allowed_z = distinct_pos_z[unbound_gpu::MAX_BACKDROP_TIERS - 1];
        for binding in self.backdrop_surface_bindings.drain(..) {
            let is_overflow = self
                .backdrops
                .get(binding.backdrop_idx)
                .is_some_and(|b| b.z > max_allowed_z);
            if !is_overflow {
                continue;
            }
            let fallback = unbound_theme::SurfaceRecipe::resolve(
                self.surface_context.theme,
                SurfaceStyle::Solid,
                binding.role,
                self.surface_context.system_transparency_enabled,
            );
            let new_opacity = (fallback.fill_opacity * binding.effective_opacity).clamp(0.0, 1.0);
            let target_prims = if binding.is_canvas {
                &mut self.canvas_primitives
            } else {
                &mut self.primitives
            };
            if let Some(base) = target_prims.get_mut(binding.base_primitive_idx) {
                if !binding.has_fill_override {
                    base.fill_token_or_uv = u32::from(fallback.fill_token.raw());
                }
                let z = base.depth_u16();
                base.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, new_opacity);
            }
            if let Some(hl_idx) = binding.highlight_primitive_idx
                && let Some(hl) = target_prims.get_mut(hl_idx)
            {
                let z = hl.depth_u16();
                hl.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, 0.0);
            }
            if let Some(audit_idx) = binding.audit_idx
                && let Some(audit) = self.overlay_surface_audits.get_mut(audit_idx)
            {
                audit.resolved_fill_opacity =
                    (fallback.fill_opacity * binding.chrome_opacity).clamp(0.0, 1.0);
            }
        }
        let before = self.backdrops.len();
        self.backdrops.retain(|b| b.z <= max_allowed_z);
        before.saturating_sub(self.backdrops.len())
    }

    /// 追加控件输出，并默认将热区归属到 `key` 自身。
    pub fn push(&mut self, key: u64, output: WidgetOutput) {
        self.push_with_owner(key, key, output);
    }

    /// 单趟融合图元后处理并直接写入目标图元缓冲（透明/变换/裁剪/Z守卫/载荷重定位 + `max_z` 统计）。
    #[expect(clippy::too_many_arguments)]
    #[inline]
    fn finalize_and_push_primitive(
        &mut self,
        mut primitive: GpuPrimitiveInstance,
        is_canvas: bool,
        span_key: u64,
        scale_opacity: bool,
        active_opacity: f32,
        local_transform_base: Option<u32>,
        active_transform_idx: Option<u32>,
        local_clip_base: Option<u32>,
        active_clip_idx: Option<u32>,
        z_guard: Option<(u16, unbound_abi::LayerTier)>,
        payload_base: u32,
        max_z: &mut u16,
    ) {
        let raw_z = primitive.depth_u16();
        let final_z = if let Some((z_base, band)) = z_guard {
            self.clamp_z_for_guard(span_key, z_base, band, raw_z)
        } else {
            raw_z
        };
        if scale_opacity {
            let scaled = (primitive.opacity() * active_opacity).clamp(0.0, 1.0);
            primitive.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(final_z, scaled);
        } else if final_z != raw_z {
            primitive.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(final_z, primitive.opacity());
        }
        if final_z > *max_z {
            *max_z = final_z;
        }

        if let Some(base) = local_transform_base {
            let raw_idx = primitive.transform_index();
            if raw_idx != 0 {
                let anim_bit = primitive.transform_idx & unbound_gpu::TRANSFORM_ANIMATED_BIT;
                let mapped =
                    base.saturating_add(raw_idx - 1) & unbound_gpu::data::TRANSFORM_INDEX_MASK;
                primitive.transform_idx = anim_bit | mapped;
            } else if let Some(transform_idx) = active_transform_idx {
                primitive.transform_idx = transform_idx;
            }
        } else if let Some(transform_idx) =
            active_transform_idx.filter(|_| primitive.transform_idx == 0)
        {
            primitive.transform_idx = transform_idx;
        }

        if primitive.clip_idx == CLIP_NONE {
            if let Some(clip_idx) = active_clip_idx {
                primitive.clip_idx = clip_idx;
            }
        } else if let Some(clip_base) = local_clip_base {
            primitive.clip_idx = primitive.clip_idx.saturating_add(clip_base);
        }

        if payload_base != 0 {
            primitive.extra_payload_idx = primitive.extra_payload_idx.saturating_add(payload_base);
        }

        apply_opaque_surface_flag_to(&mut primitive, self.opaque_surface_depth > 0);

        if is_canvas {
            self.canvas_primitives.push(primitive);
        } else {
            self.primitives.push(primitive);
        }
    }

    /// 追加控件输出：以 `span_key` 索引节点图元范围、语义与焦点，同时将全部命中热区归属至 `owner_key`。
    ///
    /// 适用于 `TreeView` 行、`Dock` 标签、`CommandPalette` 候选项等在控件内部发射子图元的场景：
    /// 维持既有 `node_spans[&span_key]` 契约，并确保 `hit_owners` 指向已登记在 `seen_keys` 中的宿主控件键。
    pub fn push_with_owner(&mut self, span_key: u64, owner_key: u64, mut output: WidgetOutput) {
        let active_opacity = self.current_opacity();
        let scale_opacity = active_opacity < 0.9999;
        let active_transform = self
            .transform_stack
            .last()
            .map(|entry| (entry.index, entry.visual_affine));
        let active_transform_idx = active_transform.map(|(idx, _)| idx);

        let local_transform_base = if output.transforms.is_empty() {
            None
        } else {
            if self.transforms.is_empty() {
                self.transforms.push(GpuTransform::IDENTITY);
            }
            let base = u32::try_from(self.transforms.len()).unwrap_or(u32::MAX);
            for local_tf in &output.transforms {
                let composed = if let Some((_, parent_affine)) = active_transform {
                    let mut gpu =
                        GpuTransform::from_affine(parent_affine.then(&local_tf.to_affine()));
                    gpu.flags = local_tf.flags;
                    gpu
                } else {
                    *local_tf
                };
                self.transforms.push(composed);
            }
            Some(base)
        };
        if let Some((_, affine)) = active_transform {
            if let Some(node) = output.a11y.as_mut() {
                node.bounds = affine.transform_rect_bounds(&node.bounds);
            }
        }

        let active_clip = self
            .clip_stack
            .last()
            .copied()
            .map(|entry| (entry.index, entry.bounds));
        let active_clip_idx = active_clip.map(|(idx, _)| idx);
        let local_clip_base = if output.clips.is_empty() {
            None
        } else {
            let base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
            let outer = active_clip
                .filter(|&(idx, _)| idx != CLIP_NONE)
                .and_then(|(idx, _)| self.clips.get(idx as usize).copied());
            for local_clip in &output.clips {
                let mut local_clip = *local_clip;
                apply_corner_to_clip(&mut local_clip, self.corner_context);
                let transformed = match active_transform {
                    Some((_, affine)) => transform_clip_node(local_clip, &affine),
                    None => local_clip,
                };
                let merged = match outer {
                    Some(ref outer_node) => intersect_clip_nodes(outer_node, &transformed),
                    None => transformed,
                };
                self.clips.push(merged);
            }
            Some(base)
        };

        if let Some((_, clip_rect)) = active_clip {
            if let Some(node) = output.a11y.as_mut() {
                node.bounds = node.bounds.intersect(&clip_rect);
            }
        }

        let z_guard = self.active_z_guard;
        if let Some((z_base, band)) = z_guard {
            if let Some(hit) = output.hit.as_mut() {
                hit.z = self.clamp_hit_z_for_guard(hit.node, z_base, band, hit.z);
            }
            for sub_hit in &mut output.sub_hits {
                sub_hit.z = self.clamp_hit_z_for_guard(sub_hit.node, z_base, band, sub_hit.z);
            }
        }

        if let Some(hit) = output.hit.as_mut() {
            apply_corner_to_hit(hit, self.corner_context);
            self.scope_hit(hit);
            self.hit_owners.push((hit.node, owner_key));
        }
        for sub_hit in &mut output.sub_hits {
            apply_corner_to_hit(sub_hit, self.corner_context);
            self.scope_hit(sub_hit);
            self.hit_owners.push((sub_hit.node, owner_key));
        }

        // 每个 widget 都从零开始索引*自己的* `payloads` 切片，而收集器把
        // 所有 widget 的 payload 拼成一个全局数组，因此追加图元前必须重定位
        // 这些索引。否则第二个标签的字形会读到第一个标签的 UV，每段文字
        // 都会渲染成其它文字的乱码混合。
        let payload_base = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
        let corner_ctx = self.corner_context;
        let apply_corner = !is_identity_corner_context(corner_ctx);
        let is_canvas = output.pass_layer == PassLayer::Canvas;
        let expected_additional = output.primitives.len() + output.surfaces.len() * 2;
        let start = if is_canvas {
            self.canvas_primitives.reserve(expected_additional);
            u32::try_from(self.canvas_primitives.len()).unwrap_or(u32::MAX)
        } else {
            self.primitives.reserve(expected_additional);
            u32::try_from(self.primitives.len()).unwrap_or(u32::MAX)
        };

        let mut max_z: u16 = 0;

        // 先按顺序直写 `surfaces` 解析图元（省去中间 `surface_primitives` 搬移），再单趟写入 `output.primitives`。
        let concentric_outer = if output.concentric_prim_fallbacks.is_empty() {
            None
        } else {
            output.concentric_outer.or_else(|| {
                output
                    .surfaces
                    .iter()
                    .find(|c| c.role == SurfaceRole::Overlay)
                    .or_else(|| output.surfaces.first())
                    .map(|c| (c.rect, c.corner_radii))
            })
        };
        if !output.surfaces.is_empty() {
            for mut chrome in output.surfaces.drain(..) {
                if chrome.node == 0 {
                    chrome.node = owner_key;
                }
                let resolved = chrome.resolve(self.surface_context);
                let mut audit_idx = None;
                if chrome.role == SurfaceRole::Overlay
                    && chrome.rect.width() > 0.0
                    && chrome.rect.height() > 0.0
                    && let Some(bg) = resolved.primitives.iter().find(|p| {
                        p.prim_type() == unbound_gpu::PrimType::RoundedRect
                            && p.fill_token_or_uv != 0
                    })
                {
                    let visible_in_clip = self
                        .clip_stack
                        .last()
                        .is_none_or(|entry| chrome.rect.intersects(&entry.bounds));
                    if visible_in_clip {
                        audit_idx = Some(self.overlay_surface_audits.len());
                        self.overlay_surface_audits.push(OverlaySurfaceAuditRecord {
                            node: chrome.node,
                            rect: chrome.rect,
                            resolved_fill_opacity: bg.opacity(),
                            z: bg.depth_u16(),
                        });
                    }
                }
                let prim_start = if is_canvas {
                    self.canvas_primitives.len()
                } else {
                    self.primitives.len()
                };
                let prim_count = resolved.primitives.len();
                for primitive in resolved.primitives {
                    self.finalize_and_push_primitive(
                        primitive,
                        is_canvas,
                        span_key,
                        scale_opacity,
                        active_opacity,
                        local_transform_base,
                        active_transform_idx,
                        local_clip_base,
                        active_clip_idx,
                        z_guard,
                        payload_base,
                        &mut max_z,
                    );
                }
                if let Some(idx) = audit_idx {
                    let slice = if is_canvas {
                        &self.canvas_primitives[prim_start..prim_start + prim_count]
                    } else {
                        &self.primitives[prim_start..prim_start + prim_count]
                    };
                    if let Some(emitted_bg) = slice.iter().find(|p| {
                        p.prim_type() == unbound_gpu::PrimType::RoundedRect
                            && p.fill_token_or_uv != 0
                    }) && let Some(rec) = self.overlay_surface_audits.get_mut(idx)
                    {
                        rec.z = emitted_bg.depth_u16();
                    }
                }
                if let Some(backdrop) = resolved.backdrop {
                    let prev_bd_len = self.backdrops.len();
                    self.push_resolved_backdrop(backdrop);
                    if self.backdrops.len() > prev_bd_len && prim_count > 0 {
                        let chrome_opacity = if chrome.opacity.is_finite() {
                            chrome.opacity.clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        let effective_opacity = if scale_opacity {
                            (chrome_opacity * active_opacity).clamp(0.0, 1.0)
                        } else {
                            chrome_opacity
                        };
                        self.backdrop_surface_bindings.push(BackdropSurfaceBinding {
                            base_primitive_idx: prim_start,
                            highlight_primitive_idx: (prim_count > 1).then_some(prim_start + 1),
                            audit_idx,
                            is_canvas,
                            role: chrome.role,
                            has_fill_override: chrome.fill_override.is_some(),
                            chrome_opacity,
                            effective_opacity,
                            backdrop_idx: prev_bd_len,
                        });
                    }
                }
            }
        }

        self.settle_primitives_with_concentric(
            &mut output.primitives,
            &output.concentric_prim_fallbacks,
            concentric_outer,
            apply_corner,
        );
        self.apply_outset_outlines(&mut output, corner_ctx);
        for primitive in output.primitives {
            self.finalize_and_push_primitive(
                primitive,
                is_canvas,
                span_key,
                scale_opacity,
                active_opacity,
                local_transform_base,
                active_transform_idx,
                local_clip_base,
                active_clip_idx,
                z_guard,
                payload_base,
                &mut max_z,
            );
        }

        if is_canvas {
            let end = u32::try_from(self.canvas_primitives.len()).unwrap_or(u32::MAX);
            // 仅当本次提交包含图元，或该键尚未登记区间时更新，避免同键无图元命中区覆盖既有底板区间。
            if end > start || !self.canvas_node_spans.contains_key(&span_key) {
                self.canvas_node_spans.insert(span_key, (start, end));
            }
        } else {
            let end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
            // 仅当本次提交包含图元，或该键尚未登记区间时更新，避免同键无图元命中区覆盖既有底板区间。
            if end > start || !self.node_spans.contains_key(&span_key) {
                self.node_spans.insert(span_key, (start, end));
            }
        }

        // 仅当控件可聚焦或携带焦点装饰时记录 `focus_adorner_contexts`，避免大量静态装饰控件污染哈希表。
        if output.focusable || output.focus_visual.is_some() {
            let focus_band = if let Some((_, band)) = z_guard {
                band
            } else {
                unbound_abi::LayerTier::classify(max_z)
            };
            let z_outer = focus_band.max();
            let z_inner = z_outer.saturating_sub(1);
            let focus_ctx = FocusAdornerContext {
                scroll_clip: self.active_scroll_clip(),
                active_clip_idx,
                active_transform_idx,
                active_transform: active_transform.map(|(_, affine)| affine),
                z_inner,
                z_outer,
                opacity: active_opacity,
            };
            self.focus_adorner_contexts.insert(span_key, focus_ctx);

            if self.focus_visual_policy != FocusVisualPolicy::Never {
                if let Some(focus_spec) = output.focus_visual.filter(|_| !is_canvas) {
                    let mut adorner_prims = build_focus_adorner_primitives_in_context(
                        focus_spec,
                        focus_ctx,
                        self.outline_metrics,
                        self.corner_context,
                    );
                    let opaque_surface = self.opaque_surface_depth > 0;
                    for prim in &mut adorner_prims {
                        apply_opaque_surface_flag_to(prim, opaque_surface);
                    }
                    let a_start = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                    self.primitives.extend(adorner_prims);
                    let a_end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                    self.focus_adorner_spans.insert(span_key, (a_start, a_end));
                }
            }
        }
        if !output.inspector_params.is_empty() {
            let inspector_base = u32::try_from(self.inspector_params.len()).unwrap_or(u32::MAX);
            if inspector_base != 0 {
                for payload in &mut output.payloads {
                    if let Some(idx) = payload.image_extended_inspector_idx() {
                        *payload =
                            payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                    }
                }
                for overlay in &mut output.overlays {
                    for payload in &mut overlay.payloads {
                        if let Some(idx) = payload.image_extended_inspector_idx() {
                            *payload = payload
                                .with_extended_inspector_idx(idx.saturating_add(inspector_base));
                        }
                    }
                }
            }
            self.inspector_params.extend(output.inspector_params);
        }
        self.payloads.extend(output.payloads);
        if let Some(hit) = output.hit {
            self.regions.push(hit);
        }
        self.regions.extend(output.sub_hits);
        if let Some(node) = output.a11y {
            self.upsert_semantic(span_key, node);
        }
        for (sub_key, mut sub_node) in output.sub_a11y {
            if let Some((_, affine)) = active_transform {
                sub_node.bounds = affine.transform_rect_bounds(&sub_node.bounds);
            }
            if let Some(entry) = self.clip_stack.last().copied() {
                let clip_rect = entry.bounds;
                sub_node.bounds = sub_node.bounds.intersect(&clip_rect);
            }
            self.upsert_semantic(sub_key, sub_node);
            if span_key != sub_key
                && (span_key == self.semantics.root() || self.semantics.get(span_key).is_some())
            {
                self.semantics.reparent(sub_key, span_key);
            }
        }
        let root_emitted = output.focus_emits.iter().any(|emit| match emit {
            FocusEmit::BeginScope(scope) => scope.id == ScopeId::from_raw(span_key),
            FocusEmit::Node(node) => node.id == FocusId::new(span_key),
            FocusEmit::EndScope => false,
        });
        if output.focusable && !root_emitted {
            if span_key != 0 {
                self.hit_owners.push((span_key, owner_key));
            }
            self.focus_tree.push_node(
                FocusNode::new(FocusId::new(span_key)).with_text_input(output.text_input_mode),
            );
        }
        self.replay_focus_emits(Some(owner_key), output.focus_emits);
        let mut last_overlay_z = None;
        for overlay in output.overlays {
            let oz =
                self.push_overlay_surface(owner_key, overlay, active_transform, active_opacity);
            last_overlay_z = Some(oz);
        }
        for mut area in output.scroll_areas {
            if area.layer == unbound_input::PORTAL_LAYER {
                if let Some(oz) = last_overlay_z {
                    area.z = oz.saturating_add(100);
                }
            } else {
                if let Some((_, affine)) = active_transform {
                    area.viewport = affine.transform_rect_bounds(&area.viewport);
                    if let Some(host) = area.scrollbar_host_rect {
                        area.scrollbar_host_rect = Some(affine.transform_rect_bounds(&host));
                    }
                }
                if area.clip_idx == CLIP_NONE {
                    if let Some((clip_idx, _)) = active_clip {
                        area.clip_idx = clip_idx;
                    }
                } else if let Some(clip_base) = local_clip_base {
                    area.clip_idx = area.clip_idx.saturating_add(clip_base);
                }
            }
            self.scroll_areas.push(area);
        }
    }

    /// 设置当前帧的逻辑视口矩形，供浮层定位与边界校验使用。
    pub fn set_viewport(&mut self, viewport: Rect) {
        self.viewport = Some(viewport);
    }

    /// 返回当前帧的逻辑视口矩形（若已设置）。
    #[must_use]
    pub const fn viewport(&self) -> Option<Rect> {
        self.viewport
    }

    /// 设置当前浮层基准 Z 下限（例如在模态容器内部发射下拉菜单时确保其压在模态层之上）。
    pub fn set_overlay_z_floor(&mut self, z_floor: u16) {
        self.overlay_z_floor = z_floor;
    }

    /// 查询本帧指定浮层键已分配的绝对深度基准。
    #[must_use]
    pub fn allocated_overlay_z(&self, overlay_key: u64) -> Option<u16> {
        self.overlay_z_alloc.get(&overlay_key).copied()
    }

    /// 按语义类别、嵌套层级、屏幕空间边界与稳定键为浮层表面分配（或复用）符合 [`unbound_abi::LayerTier`] 契约的绝对深度基准。
    fn allocate_overlay_z(
        &mut self,
        overlay_key: u64,
        kind: crate::overlay::OverlayKind,
        nested_level: u8,
        screen_bounds: Rect,
    ) -> u16 {
        use unbound_abi::LayerTier;
        if overlay_key != 0 {
            if let Some(&existing) = self.overlay_z_alloc.get(&overlay_key) {
                return existing;
            }
        }
        let z = match kind {
            crate::overlay::OverlayKind::FloatingChrome
            | crate::overlay::OverlayKind::WindowOverlay => {
                const STRIDE: u16 = LayerTier::GLOBAL_ISLAND_STRIDE;
                const SUBBAND_MAX: u16 = LayerTier::GLOBAL_ISLAND_MAX.saturating_sub(STRIDE - 1);
                let slot = self.next_window_overlay_slot;
                self.next_window_overlay_slot = self.next_window_overlay_slot.saturating_add(1);
                LayerTier::GLOBAL_ISLAND_BASE
                    .saturating_add(slot.saturating_mul(STRIDE))
                    .min(SUBBAND_MAX)
            }
            crate::overlay::OverlayKind::Menu | crate::overlay::OverlayKind::Popover
                if nested_level > 0 =>
            {
                let slot = self.next_popup_slot;
                self.next_popup_slot = self.next_popup_slot.saturating_add(1);
                let nested_offset =
                    u16::from(nested_level).saturating_mul(LayerTier::TRANSIENT_POPUP_STRIDE);
                LayerTier::TRANSIENT_POPUP_BASE
                    .saturating_add(nested_offset)
                    .saturating_add(slot.saturating_mul(LayerTier::TRANSIENT_POPUP_STRIDE))
                    .min(LayerTier::TRANSIENT_POPUP_MAX.saturating_sub(100))
                    .max(
                        self.overlay_z_floor
                            .saturating_add(LayerTier::TRANSIENT_POPUP_STRIDE),
                    )
            }
            crate::overlay::OverlayKind::Menu | crate::overlay::OverlayKind::Popover => {
                let slot = self.next_popup_slot;
                self.next_popup_slot = self.next_popup_slot.saturating_add(1);
                let band_z = LayerTier::TRANSIENT_POPUP_BASE
                    .saturating_add(slot.saturating_mul(LayerTier::TRANSIENT_POPUP_STRIDE))
                    .min(LayerTier::TRANSIENT_POPUP_MAX.saturating_sub(100));
                if self.overlay_z_floor >= LayerTier::TRANSIENT_POPUP_BASE {
                    self.overlay_z_floor
                        .saturating_add(LayerTier::TRANSIENT_POPUP_STRIDE)
                        .saturating_add(slot.saturating_mul(LayerTier::TRANSIENT_POPUP_STRIDE))
                        .min(LayerTier::GLOBAL_NOTICE_BASE.saturating_sub(100))
                        .max(band_z)
                } else {
                    band_z
                }
            }
            crate::overlay::OverlayKind::Modal => {
                let slot = self.next_modal_slot;
                self.next_modal_slot = self.next_modal_slot.saturating_add(1);
                LayerTier::MODAL_STACK_BASE
                    .saturating_add(slot.saturating_mul(LayerTier::MODAL_STACK_STRIDE))
                    .min(LayerTier::MODAL_STACK_MAX.saturating_sub(100))
                    .max(self.overlay_z_floor.saturating_add(100))
            }
            crate::overlay::OverlayKind::HoverPreview => LayerTier::GLOBAL_NOTICE_BASE,
            crate::overlay::OverlayKind::Tooltip => {
                let slot = self.next_topmost_slot;
                self.next_topmost_slot = self.next_topmost_slot.saturating_add(1);
                LayerTier::TOP_MOST_TOOLTIP_BASE
                    .saturating_add(slot.saturating_mul(LayerTier::TOP_MOST_STRIDE))
                    .min(LayerTier::TOP_MOST_MAX)
            }
            crate::overlay::OverlayKind::Toast => {
                // ADR-0106 / ADR-0147：互不相交的同级堆叠 Toast 共享同一 `LayerTier::GlobalNotice` 基准 `split_z`，
                // 确保 N 张堆叠卡片仅消耗 1 段场景切分与 1 轮全屏 Dual-Kawase 模糊金字塔，且高于普通浮层、低于模态。
                let mut reused_z = None;
                for (tier_z, rects) in &mut self.toast_tier_rects {
                    if !rects
                        .iter()
                        .any(|existing| existing.intersects(&screen_bounds))
                    {
                        rects.push(screen_bounds);
                        reused_z = Some(*tier_z);
                        break;
                    }
                }
                if let Some(tier_z) = reused_z {
                    tier_z
                } else {
                    let slot = self.next_topmost_slot;
                    self.next_topmost_slot = self.next_topmost_slot.saturating_add(1);
                    let notice_subband_max = LayerTier::GLOBAL_NOTICE_MAX
                        .saturating_sub(LayerTier::GLOBAL_NOTICE_STRIDE);
                    let tier_z = LayerTier::GLOBAL_NOTICE_BASE
                        .saturating_add(slot.saturating_mul(LayerTier::GLOBAL_NOTICE_STRIDE))
                        .min(notice_subband_max);
                    self.toast_tier_rects.push((tier_z, vec![screen_bounds]));
                    tier_z
                }
            }
        };
        if overlay_key != 0 {
            self.overlay_z_alloc.insert(overlay_key, z);
        }
        z
    }

    /// 收集单个浮层表面：执行 Z 域抬升、裁剪逃逸、屏幕空间锚定、不透明度继承、门户命中层抬升与背板同步。
    fn push_overlay_surface(
        &mut self,
        owner_key: u64,
        mut overlay: OverlaySurface,
        active_transform: Option<(u32, unbound_math::Affine2)>,
        active_opacity: f32,
    ) -> u16 {
        // 1. 屏幕空间锚定：若存在祖先变换，仅按锚点平移到屏幕空间并保持 `transform_idx = 0`（避免缩放扭曲弹层）。
        let delta = if let Some((_, affine)) = active_transform {
            let origin_box = Rect::new(overlay.bounds.origin.x, overlay.bounds.origin.y, 0.0, 0.0);
            let projected = affine.transform_rect_bounds(&origin_box).origin;
            Vec2::new(
                projected.x - overlay.bounds.origin.x,
                projected.y - overlay.bounds.origin.y,
            )
        } else {
            Vec2::ZERO
        };
        let has_delta = delta.x.abs() > 1e-4 || delta.y.abs() > 1e-4;
        if has_delta {
            overlay.bounds = overlay.bounds.translate(delta);
        }
        let slide_sample = overlay.slide_sample;
        let slide_offset = slide_sample.map_or(Vec2::ZERO, |s| s.offset);
        let visual_delta = delta + slide_offset;
        let has_visual_delta = visual_delta.x.abs() > 1e-4 || visual_delta.y.abs() > 1e-4;
        let visual_opacity = slide_sample.map_or(active_opacity, |s| {
            (active_opacity * s.opacity).clamp(0.0, 1.0)
        });
        let slide_clip_rect = slide_sample
            .and_then(|s| s.clip_rect)
            .map(|r| if has_delta { r.translate(delta) } else { r });
        let slide_clip_node = slide_clip_rect.map(|r| GpuClipNode::from_aabb(r.to_min_max_array()));

        let overlay_z = self.allocate_overlay_z(
            overlay.key,
            overlay.kind,
            overlay.nested_level,
            overlay.bounds,
        );
        let had_explicit_backdrop = overlay.backdrop.is_some();
        let concentric_outer = overlay
            .surface_chrome
            .as_ref()
            .map(|c| (c.rect, c.corner_radii));
        self.settle_primitives_with_concentric(
            &mut overlay.primitives,
            &overlay.concentric_prim_fallbacks,
            concentric_outer,
            true,
        );

        let mut overlay_chrome_meta: Option<(usize, Option<usize>, SurfaceRole, bool, f32)> = None;
        if let Some(mut chrome) = overlay.surface_chrome.take() {
            if chrome.node == 0 {
                chrome.node = overlay.key;
            }
            let resolved = chrome.resolve(self.surface_context);
            let mut audit_idx = None;
            if chrome.role == SurfaceRole::Overlay
                && chrome.rect.width() > 0.0
                && chrome.rect.height() > 0.0
                && let Some(bg) = resolved.primitives.iter().find(|p| {
                    p.prim_type() == unbound_gpu::PrimType::RoundedRect && p.fill_token_or_uv != 0
                })
            {
                let abs_bg_z = self.clamp_z_for_base(
                    overlay.key,
                    overlay_z,
                    overlay_z.saturating_add(bg.depth_u16()),
                );
                audit_idx = Some(self.overlay_surface_audits.len());
                self.overlay_surface_audits.push(OverlaySurfaceAuditRecord {
                    node: chrome.node,
                    rect: chrome.rect,
                    resolved_fill_opacity: bg.opacity(),
                    z: abs_bg_z,
                });
            }
            let resolved_prim_count = resolved.primitives.len();
            if !resolved.primitives.is_empty() {
                let mut merged = Vec::with_capacity(resolved_prim_count + overlay.primitives.len());
                merged.extend(resolved.primitives);
                merged.extend(overlay.primitives);
                overlay.primitives = merged;
            }
            if overlay.backdrop.is_none() && resolved.backdrop.is_some() {
                overlay.backdrop = resolved.backdrop;
                if resolved_prim_count > 0 {
                    let chrome_opacity = if chrome.opacity.is_finite() {
                        chrome.opacity.clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    overlay_chrome_meta = Some((
                        resolved_prim_count,
                        audit_idx,
                        chrome.role,
                        chrome.fill_override.is_some(),
                        chrome_opacity,
                    ));
                }
            }
        }

        // 2. 裁剪逃逸：完全忽略祖先 `self.clip_stack`，仅重定位浮层自身局部裁剪、可选 `bounds` 自裁剪与滑出阴影保护裁剪。
        let local_clip_base = if overlay.clips.is_empty() {
            None
        } else {
            let base = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
            for mut clip in overlay.clips {
                apply_corner_to_clip(&mut clip, self.corner_context);
                if has_visual_delta {
                    clip.aabb_clip[0] += visual_delta.x;
                    clip.aabb_clip[1] += visual_delta.y;
                    clip.aabb_clip[2] += visual_delta.x;
                    clip.aabb_clip[3] += visual_delta.y;
                    if is_finite_rounded_clip(clip.rounded_clip_0) {
                        clip.rounded_clip_0[0] += visual_delta.x;
                        clip.rounded_clip_0[1] += visual_delta.y;
                    }
                    if is_finite_rounded_clip(clip.rounded_clip_1) {
                        clip.rounded_clip_1[0] += visual_delta.x;
                        clip.rounded_clip_1[1] += visual_delta.y;
                    }
                }
                let final_clip = match slide_clip_node {
                    Some(ref sc) => intersect_clip_nodes(sc, &clip),
                    None => clip,
                };
                self.clips.push(final_clip);
            }
            Some(base)
        };
        let self_clip_idx = if overlay.clip_to_bounds
            && overlay.bounds.width() > 0.0
            && overlay.bounds.height() > 0.0
        {
            let moving_bounds = if slide_sample.is_some() {
                overlay.bounds.translate(slide_offset)
            } else {
                overlay.bounds
            };
            let clipped_bounds = match slide_clip_rect {
                Some(sc) => moving_bounds.intersect(&sc),
                None => moving_bounds,
            };
            let idx = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
            self.clips.push(GpuClipNode::from_aabb([
                clipped_bounds.min().x,
                clipped_bounds.min().y,
                clipped_bounds.max().x,
                clipped_bounds.max().y,
            ]));
            Some(idx)
        } else if let Some(sc) = slide_clip_node {
            let idx = u32::try_from(self.clips.len()).unwrap_or(CLIP_NONE - 1);
            self.clips.push(sc);
            Some(idx)
        } else {
            None
        };

        // 3. 重定位图元：局部相对深度叠加至 `overlay_z`，继承 `visual_opacity`，清除祖先变换索引并重定位 payload。
        let payload_base = u32::try_from(self.payloads.len()).unwrap_or(u32::MAX);
        for primitive in &mut overlay.primitives {
            if has_visual_delta {
                primitive.local_pos[0] += visual_delta.x;
                primitive.local_pos[1] += visual_delta.y;
            }
            primitive.transform_idx = 0;
            if primitive.clip_idx == CLIP_NONE {
                if let Some(cidx) = self_clip_idx {
                    primitive.clip_idx = cidx;
                }
            } else if let Some(cbase) = local_clip_base {
                primitive.clip_idx = primitive.clip_idx.saturating_add(cbase);
            }
            let raw_abs_z = overlay_z.saturating_add(primitive.depth_u16());
            let abs_z = self.clamp_z_for_base(overlay.key, overlay_z, raw_abs_z);
            let scaled_opacity = if visual_opacity < 0.9999 {
                (primitive.opacity() * visual_opacity).clamp(0.0, 1.0)
            } else {
                primitive.opacity()
            };
            primitive.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(abs_z, scaled_opacity);
            if payload_base != 0 {
                primitive.extra_payload_idx =
                    primitive.extra_payload_idx.saturating_add(payload_base);
            }
        }
        let opaque_surface = self.opaque_surface_depth > 0;
        if opaque_surface {
            for primitive in &mut overlay.primitives {
                apply_opaque_surface_flag_to(primitive, true);
            }
        }
        let overlay_prim_start = self.primitives.len();
        self.primitives.extend(overlay.primitives);
        self.payloads.extend(overlay.payloads);
        if self.focus_visual_policy != FocusVisualPolicy::Never {
            if let Some(focus_spec) = overlay.focus_visual {
                let band = unbound_abi::LayerTier::classify(overlay_z);
                let slice_max = overlay_z
                    .saturating_add(band.stride().saturating_sub(1))
                    .min(band.max());
                let overlay_focus_ctx = FocusAdornerContext {
                    scroll_clip: self_clip_idx.map(|idx| (idx, overlay.bounds)),
                    active_clip_idx: self_clip_idx,
                    active_transform_idx: None,
                    active_transform: if has_visual_delta {
                        Some(unbound_math::Affine2::translation(visual_delta))
                    } else {
                        None
                    },
                    z_inner: slice_max.saturating_sub(1),
                    z_outer: slice_max,
                    opacity: visual_opacity,
                };
                let mut adorner_prims = build_focus_adorner_primitives_in_context(
                    focus_spec,
                    overlay_focus_ctx,
                    self.outline_metrics,
                    self.corner_context,
                );
                if opaque_surface {
                    for prim in &mut adorner_prims {
                        apply_opaque_surface_flag_to(prim, true);
                    }
                }
                let a_start = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                self.primitives.extend(adorner_prims);
                let a_end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                if overlay.key != 0 {
                    self.focus_adorner_contexts
                        .insert(overlay.key, overlay_focus_ctx);
                    self.focus_adorner_spans
                        .insert(overlay.key, (a_start, a_end));
                } else if !self.focus_adorner_spans.contains_key(&owner_key) {
                    self.focus_adorner_contexts
                        .insert(owner_key, overlay_focus_ctx);
                    self.focus_adorner_spans.insert(owner_key, (a_start, a_end));
                }
            }
        }

        // 4. 门户命中层抬升：忽略祖先裁剪，强制进入 `PORTAL_LAYER` 并登记逻辑父链归属。
        for mut hit in overlay.hits {
            apply_corner_to_hit(&mut hit, self.corner_context);
            if has_delta {
                hit.bounds = hit.bounds.translate(delta);
                if let Some(clip) = hit.clip.as_mut() {
                    clip.rect = clip.rect.translate(delta);
                }
            }
            if overlay.clip_to_bounds
                && overlay.bounds.width() > 0.0
                && overlay.bounds.height() > 0.0
            {
                hit.bounds = hit.bounds.intersect(&overlay.bounds);
                hit.clip = Some(match hit.clip.take() {
                    Some(existing) => ClipRect {
                        rect: existing.rect.intersect(&overlay.bounds),
                        radii: existing.radii,
                        corner_n: existing.corner_n,
                    },
                    None => ClipRect::new(overlay.bounds),
                });
            }
            hit.layer = unbound_input::PORTAL_LAYER
                .saturating_add(overlay.nested_level)
                .min(unbound_input::DEBUG_LAYER.saturating_sub(1));
            let raw_hit_z = u32::from(overlay_z).saturating_add(hit.z);
            hit.z = self.clamp_hit_z_for_base(hit.node, overlay_z, raw_hit_z);
            self.hit_owners.push((hit.node, owner_key));
            if overlay.key != 0 {
                self.overlay_hit_owners.push((hit.node, overlay.key));
            }
            self.regions.push(hit);
        }

        // 5. 毛玻璃背板同步：遵循 ADR-0060 逃逸祖先裁剪栈，应用活跃偏移与滑出位移、可选 `overlay.bounds`
        // 与滑出阴影保护裁剪求交（裁空则跳过提交）及透明度乘算，并将 `backdrop.z` 覆写为 `overlay_z` 以精准对齐切分点。
        if let Some(mut backdrop) = overlay.backdrop {
            if had_explicit_backdrop {
                apply_corner_to_backdrop(&mut backdrop, self.corner_context);
            }
            if has_visual_delta {
                backdrop.rect = backdrop.rect.translate(visual_delta);
            }
            if overlay.clip_to_bounds
                && overlay.bounds.width() > 0.0
                && overlay.bounds.height() > 0.0
            {
                let moving_bounds = if slide_sample.is_some() {
                    overlay.bounds.translate(slide_offset)
                } else {
                    overlay.bounds
                };
                backdrop.rect = backdrop.rect.intersect(&moving_bounds);
            }
            if let Some(sc) = slide_clip_rect {
                backdrop.rect = backdrop.rect.intersect(&sc);
            }
            if !backdrop.rect.is_empty() {
                if visual_opacity < 0.9999 {
                    backdrop.opacity = (backdrop.opacity * visual_opacity).clamp(0.0, 1.0);
                }
                backdrop.z = self.clamp_z_for_base(overlay.key, overlay_z, overlay_z);
                let bd_idx = self.backdrops.len();
                self.backdrops.push(backdrop);
                if let Some((prim_count, audit_idx, role, has_fill_override, chrome_opacity)) =
                    overlay_chrome_meta
                {
                    let effective_opacity = if visual_opacity < 0.9999 {
                        (chrome_opacity * visual_opacity).clamp(0.0, 1.0)
                    } else {
                        chrome_opacity
                    };
                    self.backdrop_surface_bindings.push(BackdropSurfaceBinding {
                        base_primitive_idx: overlay_prim_start,
                        highlight_primitive_idx: (prim_count > 1).then_some(overlay_prim_start + 1),
                        audit_idx,
                        is_canvas: false,
                        role,
                        has_fill_override,
                        chrome_opacity,
                        effective_opacity,
                        backdrop_idx: bd_idx,
                    });
                }
            }
        }

        // 6. 浮层语义节点与焦点顺序（脱离祖先裁剪）。
        for (sub_key, mut sub_node) in overlay.a11y {
            if has_delta {
                sub_node.bounds = sub_node.bounds.translate(delta);
            }
            self.upsert_semantic(sub_key, sub_node);
            if owner_key != sub_key
                && (owner_key == self.semantics.root() || self.semantics.get(owner_key).is_some())
            {
                self.semantics.reparent(sub_key, owner_key);
            }
        }
        let has_explicit_overlay_scope = overlay.key != 0
            && overlay.focus_emits.iter().any(|emit| {
                matches!(
                    emit,
                    FocusEmit::BeginScope(scope) if scope.id == ScopeId::from_raw(overlay.key)
                )
            });
        let wrap_overlay_scope = overlay.key != 0
            && !has_explicit_overlay_scope
            && (!overlay.focus_emits.is_empty()
                || overlay.kind == crate::overlay::OverlayKind::Modal);
        if wrap_overlay_scope {
            self.hit_owners.push((overlay.key, owner_key));
            let mut scope = FocusScope::new(ScopeId::from_raw(overlay.key));
            if overlay.kind == crate::overlay::OverlayKind::Modal {
                scope = scope.with_navigation(TabNavigationMode::Cycle);
            }
            self.focus_tree.begin_scope(scope);
        }
        self.replay_focus_emits(Some(owner_key), overlay.focus_emits);
        if wrap_overlay_scope {
            self.focus_tree.end_scope();
        }
        overlay_z
    }

    /// 在当前激活的裁剪与变换作用域下注册独立命中区域（例如滚动条滑块），不拥有任何图元。
    pub fn push_hit(&mut self, mut hit: HitRegion) {
        apply_corner_to_hit(&mut hit, self.corner_context);
        if let Some((z_base, band)) = self.active_z_guard {
            hit.z = self.clamp_hit_z_for_guard(hit.node, z_base, band, hit.z);
        }
        self.scope_hit(&mut hit);
        self.regions.push(hit);
    }

    /// 将当前激活的变换与裁剪作用域折叠进命中区域边界。
    fn scope_hit(&self, hit: &mut HitRegion) {
        if let Some(affine) = self
            .transform_stack
            .last()
            .and_then(|entry| entry.hit_affine)
        {
            hit.bounds = affine.transform_rect_bounds(&hit.bounds);
            if let Some(clip) = hit.clip.as_mut() {
                clip.rect = affine.transform_rect_bounds(&clip.rect);
            }
        }
        if let Some(clip_rect) = self.clip_stack.last().and_then(|entry| entry.hit_bounds) {
            hit.bounds = hit.bounds.intersect(&clip_rect);
            hit.clip = Some(match hit.clip.take() {
                Some(existing) => ClipRect {
                    rect: existing.rect.intersect(&clip_rect),
                    radii: existing.radii,
                    corner_n: existing.corner_n,
                },
                None => ClipRect::new(clip_rect),
            });
        }
    }

    /// 单个控件拥有的图元切片。
    #[must_use]
    pub fn span(&self, key: u64) -> Option<&[GpuPrimitiveInstance]> {
        let (start, end) = *self.node_spans.get(&key)?;
        let start = usize::try_from(start).ok()?;
        let end = usize::try_from(end).ok()?;
        self.primitives.get(start..end)
    }

    /// 单个控件拥有的 Focus Adorner 图元切片（固定 2 槽：`[inner, outer]`）。
    #[must_use]
    pub fn focus_adorner_span(&self, key: u64) -> Option<&[GpuPrimitiveInstance]> {
        let (start, end) = *self.focus_adorner_spans.get(&key)?;
        let start = usize::try_from(start).ok()?;
        let end = usize::try_from(end).ok()?;
        self.primitives.get(start..end)
    }

    /// 局部增量更新单个控件已收集的图元区间，并同步刷新/重算其 Focus Adorner 槽位。
    ///
    /// 当目标 `key` 存在且新旧控件图元数量一致（满足 `Stable Shape`）时就地覆写图元并返回 `true`；
    /// 同步处理 `focus_visual` 的出现、几何变更与清除（清除时原地将装饰槽位不透明度置零，避免数组搬移）。
    pub fn update_owner_primitives(&mut self, key: u64, mut output: WidgetOutput) -> bool {
        let Some(&(start, end)) = self.node_spans.get(&key) else {
            return false;
        };
        let (Ok(start_idx), Ok(end_idx)) = (usize::try_from(start), usize::try_from(end)) else {
            return false;
        };
        let expected_len = end_idx.saturating_sub(start_idx);
        if output.primitives.len() != expected_len || end_idx > self.primitives.len() {
            return false;
        }
        let ctx = self
            .focus_adorner_contexts
            .get(&key)
            .copied()
            .unwrap_or(FocusAdornerContext {
                scroll_clip: None,
                active_clip_idx: None,
                active_transform_idx: None,
                active_transform: None,
                z_inner: unbound_abi::LayerTier::FLOW_MAX.saturating_sub(1),
                z_outer: unbound_abi::LayerTier::FLOW_MAX,
                opacity: 1.0,
            });

        let apply_corner = !is_identity_corner_context(self.corner_context);
        let concentric_outer = output.concentric_outer;
        self.settle_primitives_with_concentric(
            &mut output.primitives,
            &output.concentric_prim_fallbacks,
            concentric_outer,
            apply_corner,
        );
        self.apply_outset_outlines(&mut output, self.corner_context);
        if ctx.opacity < 0.9999 {
            for primitive in &mut output.primitives {
                let scaled = (primitive.opacity() * ctx.opacity).clamp(0.0, 1.0);
                primitive.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), scaled);
            }
        }
        if let Some(transform_idx) = ctx.active_transform_idx {
            for primitive in &mut output.primitives {
                if primitive.transform_idx == 0 {
                    primitive.transform_idx = transform_idx;
                }
            }
        }
        if let Some(clip_idx) = ctx.active_clip_idx {
            for primitive in &mut output.primitives {
                if primitive.clip_idx == CLIP_NONE {
                    primitive.clip_idx = clip_idx;
                }
            }
        }

        self.primitives[start_idx..end_idx].copy_from_slice(&output.primitives);

        let effective_focus_visual = if self.focus_visual_policy == FocusVisualPolicy::Never {
            None
        } else {
            output.focus_visual
        };
        match effective_focus_visual {
            Some(spec) => {
                let adorner_prims = build_focus_adorner_primitives_in_context(
                    spec,
                    ctx,
                    self.outline_metrics,
                    self.corner_context,
                );
                if let Some(&(a_start, a_end)) = self.focus_adorner_spans.get(&key) {
                    if let (Ok(as_idx), Ok(ae_idx)) =
                        (usize::try_from(a_start), usize::try_from(a_end))
                    {
                        if ae_idx.saturating_sub(as_idx) == adorner_prims.len()
                            && ae_idx <= self.primitives.len()
                        {
                            self.primitives[as_idx..ae_idx].copy_from_slice(&adorner_prims);
                            return true;
                        }
                    }
                }
                let a_start = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                self.primitives.extend(adorner_prims);
                let a_end = u32::try_from(self.primitives.len()).unwrap_or(u32::MAX);
                self.focus_adorner_spans.insert(key, (a_start, a_end));
            }
            None => {
                if let Some(&(a_start, a_end)) = self.focus_adorner_spans.get(&key) {
                    if let (Ok(as_idx), Ok(ae_idx)) =
                        (usize::try_from(a_start), usize::try_from(a_end))
                    {
                        if ae_idx <= self.primitives.len() {
                            for prim in &mut self.primitives[as_idx..ae_idx] {
                                prim.z_and_opacity =
                                    GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), 0.0);
                            }
                        }
                    }
                }
            }
        }
        true
    }
}

/// 控件描述符：决定控件场景的纯数据。
///
/// 该 trait 使同一个测试工具（[`WidgetHarness`]）能驱动任意控件：
/// 描述符只需回答“我在哪里”和“在此状态下我长什么样”，别无其他。
pub trait WidgetDesc {
    /// 控件的交互矩形。
    fn rect(&self) -> Rect;

    /// 控件实例的稳定标识。
    ///
    /// 该标识必须在重建后保持不变：路由器捕获它，焦点槽位指向它，语义树也以它为键。
    fn key(&self) -> u64;

    /// 控件是否禁用交互。
    fn disabled(&self) -> bool {
        false
    }

    /// 控件是否处于开启（切换）状态。
    fn selected(&self) -> bool {
        false
    }

    /// 为给定状态发射控件的场景输出。
    ///
    /// `glyphs` 携带控件绘制的已排版文本；发射器可调整其位置，但绝不重新排版。
    fn emit(&self, state: ControlState, glyphs: &mut [GlyphQuad]) -> WidgetOutput;
}

/// 围绕单个控件的无头交互会话。
///
/// 测试工具持有交互会话，在每次输入事件后从路由器重新派生视觉状态，
/// 仅当状态确实改变时才重新发射控件——与窗口应用的重绘策略一致。
pub struct WidgetHarness<D: WidgetDesc> {
    /// 共享交互会话。
    pub app: TestApp,
    /// 待测描述符。
    pub desc: D,
    /// 控件绘制的已排版字形。
    pub glyphs: Vec<GlyphQuad>,
    /// 最近一次发射的输出。
    pub output: WidgetOutput,
    /// 当前烘焙在 `output` 中的状态。
    baked: ControlState,
}

impl<D: WidgetDesc> WidgetHarness<D> {
    /// 使用默认视口创建会话。
    #[must_use]
    pub fn new(desc: D, glyphs: Vec<GlyphQuad>) -> Self {
        Self::with_viewport(desc, glyphs, DEFAULT_VIEWPORT)
    }

    /// 使用显式视口创建会话。
    #[must_use]
    pub fn with_viewport(desc: D, glyphs: Vec<GlyphQuad>, viewport: (f32, f32)) -> Self {
        let mut harness = Self {
            app: TestApp::new(viewport),
            desc,
            glyphs,
            output: WidgetOutput::default(),
            baked: ControlState::default(),
        };
        harness.rebuild();
        harness
    }

    /// 控件标识。
    #[must_use]
    pub fn node_key(&self) -> u64 {
        self.desc.key()
    }

    /// 从路由器与焦点槽位派生的状态。
    #[must_use]
    pub fn state(&self) -> ControlState {
        ControlState::resolve(
            self.desc.key(),
            &self.app.router,
            self.app.focused_key(),
            self.desc.disabled(),
            self.desc.selected(),
        )
    }

    /// 发射控件并将结果安装到会话中。
    pub fn rebuild(&mut self) {
        let state = self.state();
        self.output = self.desc.emit(state, &mut self.glyphs);
        self.install();
        self.baked = state;
    }

    /// 当视觉状态发生变化时重新发射控件。
    ///
    /// 返回场景是否被重建。
    pub fn sync(&mut self) -> bool {
        let state = self.state();
        if state == self.baked {
            return false;
        }
        self.rebuild();
        true
    }

    fn install(&mut self) {
        let key = self.desc.key();
        let mut semantics = Semantics::new(key);
        if let Some(node) = self.output.a11y.clone() {
            semantics.upsert(key, node);
        }
        let regions = self.output.hit.clone().into_iter().collect();
        self.app.install(regions, semantics);
    }

    /// 控件中心在窗口像素中的坐标。
    #[must_use]
    pub fn screen_center(&self) -> Vec2 {
        self.app.canvas_to_screen(self.desc.rect().center())
    }

    /// 将指针移动到控件上方。
    pub fn hover(&mut self) {
        self.hover_at(self.screen_center());
    }

    /// 将指针移动到指定窗口坐标。
    pub fn hover_at(&mut self, screen: Vec2) {
        self.app.move_to(screen);
        self.sync();
    }

    /// 在当前指针位置按下左键。
    pub fn press(&mut self) {
        self.app.pointer_down();
        self.sync();
    }

    /// 在当前指针位置释放左键。
    pub fn release(&mut self) -> Vec<PointerEvent> {
        let events = self.app.pointer_up();
        self.sync();
        events
    }

    /// 一步完成悬停、按下并释放控件。
    pub fn click(&mut self) -> ClickReport {
        let report = self.app.click(self.screen_center());
        self.sync();
        report
    }

    /// 赋予控件键盘焦点。
    pub fn focus(&mut self) {
        self.app.set_focus_key(self.desc.key());
        self.sync();
    }

    /// 移除控件键盘焦点。
    pub fn blur(&mut self) {
        self.app.clear_focus();
        self.sync();
    }
}

pub use tree_search_filter::{
    TreeFilterMode, TreeFilterSnapshot, TreeNodeMatch, TreeNodeMatchKind, TreeSearchFilter,
};

#[cfg(test)]
mod keyboard_semantics_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_input::PointerConfig;

    /// 创建一个包含归属于 `node` 的正方形命中区域的路由器。
    fn router_with(node: u64) -> Router {
        let mut router = Router::new(PointerConfig::default());
        router.set_regions(vec![HitRegion::new(
            node,
            1,
            0,
            Rect::new(0.0, 0.0, 100.0, 100.0),
        )]);
        router
    }

    #[test]
    fn the_pointer_phase_follows_the_router() {
        let mut router = router_with(7);
        router.pointer_move(Vec2::new(10.0, 10.0));
        let state = ControlState::resolve(7, &router, None, false, false);
        assert_eq!(state.phase, PointerPhase::Hovered);

        router.pointer_move(Vec2::new(500.0, 500.0));
        let state = ControlState::resolve(7, &router, None, false, false);
        assert_eq!(state.phase, PointerPhase::Idle);
    }

    #[test]
    fn a_captured_pointer_stays_pressed_after_it_leaves() {
        let mut router = router_with(7);
        router.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        // 指针已被捕获，因此移出区域不得结束按下状态。
        router.pointer_move(Vec2::new(500.0, 500.0));
        let state = ControlState::resolve(7, &router, None, false, false);
        assert_eq!(state.phase, PointerPhase::Pressed);
    }

    #[test]
    fn a_disabled_control_never_shows_a_pointer_phase() {
        let mut router = router_with(7);
        router.pointer_down(Vec2::new(10.0, 10.0), 0.0);
        let state = ControlState::resolve(7, &router, None, true, false);
        assert_eq!(state.phase, PointerPhase::Idle);
        assert!(state.disabled);
    }

    #[test]
    fn the_focus_slot_is_orthogonal_to_the_pointer_phase() {
        let mut router = router_with(7);
        router.pointer_move(Vec2::new(10.0, 10.0));
        let state = ControlState::resolve(7, &router, Some(7), false, false);
        assert_eq!(state.phase, PointerPhase::Hovered);
        assert!(state.focused);

        // 焦点落在其他控件上时不影响指针阶段。
        let state = ControlState::resolve(7, &router, Some(9), false, false);
        assert_eq!(state.phase, PointerPhase::Hovered);
        assert!(!state.focused);
    }

    #[test]
    fn the_collector_records_a_span_per_widget() {
        let mut collector = SceneCollector::new(1);
        let first = WidgetOutput {
            primitives: vec![GpuPrimitiveInstance::default(); 3],
            ..WidgetOutput::default()
        };
        let second = WidgetOutput {
            primitives: vec![GpuPrimitiveInstance::default(); 2],
            ..WidgetOutput::default()
        };
        collector.push(10, first);
        collector.push(20, second);

        assert_eq!(collector.node_spans.get(&10), Some(&(0, 3)));
        assert_eq!(collector.node_spans.get(&20), Some(&(3, 5)));
        assert_eq!(
            collector.span(20).map(<[GpuPrimitiveInstance]>::len),
            Some(2)
        );
        assert_eq!(collector.span(30), None);
    }

    #[test]
    fn a_focusable_widget_joins_the_tab_order() {
        let mut collector = SceneCollector::new(1);
        let output = WidgetOutput {
            focusable: true,
            ..WidgetOutput::default()
        };
        collector.push(10, output);
        assert!(collector.focus_tree().is_focusable(FocusId::new(10)));
        assert_eq!(collector.focus_tree().node_count(), 1);
    }

    /// 构造带圆角半径的裁剪节点，采用着色器圆角槽位使用的 `(centre, half-extent)` 形式。
    fn rounded_clip(rect: Rect, radius: f32) -> GpuClipNode {
        let mut node = GpuClipNode::from_aabb(rect.to_min_max_array());
        node.rounded_clip_0 = rect.to_center_half();
        node.radii_0 = [f32_to_f16(radius); 4];
        node
    }

    #[test]
    fn a_third_nested_rounded_clip_is_folded_not_dropped() {
        let mut collector = SceneCollector::new(1);
        let outer = Rect::new(0.0, 0.0, 200.0, 200.0);
        let middle = Rect::new(10.0, 10.0, 180.0, 180.0);
        let inner = Rect::new(20.0, 20.0, 160.0, 160.0);

        collector.push_clip(rounded_clip(outer, 40.0), outer);
        collector.push_clip(rounded_clip(middle, 16.0), middle);
        let index = collector.push_clip(rounded_clip(inner, 8.0), inner);

        let node = collector.clips[index as usize];
        // 最内层容器在槽位 0 中保留自身圆角半径。
        assert_eq!(node.rounded_clip_0, inner.to_center_half());
        // 中间层容器保留自身槽位，但其圆角现在也受外层圆弧约束：
        // 中间层位于 40px 圆弧内缩 10px 处，因此有效半径从 16px 增至 30px。
        assert_eq!(node.rounded_clip_1, middle.to_center_half());
        let folded = f16_to_f32(node.radii_1[0]);
        assert!(
            (folded - 30.0).abs() < 0.05,
            "outer arc must raise the kept radius: {folded}"
        );
        assert!(
            folded < 40.0,
            "the folded radius never exceeds the outer one"
        );
    }

    /// 每个 widget 从零索引自己的 payload 切片，而收集器持有拼接后的
    /// 全局表。第二个标签绝不能采样到第一个标签的字形 UV。
    #[test]
    fn payload_indices_are_rebased_for_every_widget() {
        let widget = |indices: &[u32]| WidgetOutput {
            primitives: indices
                .iter()
                .map(|&index| GpuPrimitiveInstance {
                    extra_payload_idx: index,
                    ..Default::default()
                })
                .collect(),
            payloads: indices.iter().map(|_| GpuPayload::default()).collect(),
            ..Default::default()
        };

        let mut collector = SceneCollector::new(0);
        collector.push(1, widget(&[0, 1]));
        collector.push(2, widget(&[0, 1, 2]));

        assert_eq!(collector.payloads.len(), 5);
        let indices: Vec<u32> = collector
            .primitives
            .iter()
            .map(|p| p.extra_payload_idx)
            .collect();
        assert_eq!(indices, vec![0, 1, 2, 3, 4]);
    }

    /// 外壳自绘的整份场景同样从 0 起算索引。收集器里已有背板等图元时，
    /// 直接拼接会让每个字形都采样到别人的 UV，必须整体重定位。
    #[test]
    fn appended_scenes_are_rebased_after_existing_primitives() {
        let mut collector = SceneCollector::new(0);
        // 先模拟云母背板：占用载荷 0、变换 0 与裁剪 0。
        collector.push(
            1,
            WidgetOutput {
                primitives: vec![GpuPrimitiveInstance::default()],
                payloads: vec![GpuPayload::default()],
                ..Default::default()
            },
        );
        collector.push_transform(GpuTransform::IDENTITY);
        collector.push_clip(GpuClipNode::default(), Rect::ZERO);

        let scene = [
            GpuPrimitiveInstance {
                extra_payload_idx: 3,
                transform_idx: 1,
                clip_idx: 2,
                ..Default::default()
            },
            GpuPrimitiveInstance {
                extra_payload_idx: 0,
                transform_idx: TRANSFORM_ANIMATED_BIT | 1,
                clip_idx: CLIP_NONE,
                ..Default::default()
            },
        ];
        collector.append_scene(
            &scene,
            &[GpuTransform::IDENTITY],
            &[GpuClipNode::default()],
            &[GpuPayload::default()],
        );

        let rebased = collector.primitives[1];
        assert_eq!(rebased.extra_payload_idx, 4);
        // `push_transform` 会在空表里补上槽位 0 的单位变换，因此基准为 2。
        assert_eq!(rebased.transform_idx, 3);
        assert_eq!(rebased.clip_idx, 3);
        // 动画标志位必须保留；`CLIP_NONE` 不得被加上偏移。
        let animated = collector.primitives[2];
        assert_eq!(animated.extra_payload_idx, 1);
        assert_eq!(animated.transform_idx, TRANSFORM_ANIMATED_BIT | 3);
        assert_eq!(animated.clip_idx, CLIP_NONE);
    }

    #[test]
    fn widget_output_extend_relocates_local_clips_and_preserves_clip_none() {
        let mut first = WidgetOutput::default();
        let c0 = first.push_clip(GpuClipNode::from_aabb([0.0, 0.0, 100.0, 100.0]));
        assert_eq!(c0, 0);
        first.primitives.push(GpuPrimitiveInstance {
            clip_idx: c0,
            ..Default::default()
        });

        let mut second = WidgetOutput::default();
        let s0 = second.push_clip(GpuClipNode::from_aabb([10.0, 10.0, 80.0, 80.0]));
        let s1 = second.push_clip(GpuClipNode::from_aabb([20.0, 20.0, 60.0, 60.0]));
        assert_eq!(s0, 0);
        assert_eq!(s1, 1);
        second.primitives.push(GpuPrimitiveInstance {
            clip_idx: s0,
            ..Default::default()
        });
        second.primitives.push(GpuPrimitiveInstance {
            clip_idx: CLIP_NONE,
            ..Default::default()
        });
        second.primitives.push(GpuPrimitiveInstance {
            clip_idx: s1,
            ..Default::default()
        });

        first.extend(second);

        assert_eq!(first.clips.len(), 3);
        assert_eq!(first.primitives[0].clip_idx, 0);
        assert_eq!(first.primitives[1].clip_idx, 1);
        assert_eq!(first.primitives[2].clip_idx, CLIP_NONE);
        assert_eq!(first.primitives[3].clip_idx, 2);
    }

    #[test]
    fn intersect_clip_nodes_handles_aabb_single_rounded_and_full_slots() {
        // 1. 纯 AABB 与纯 AABB 求精确矩形交集。
        let outer_aabb = GpuClipNode::from_aabb([0.0, 10.0, 200.0, 300.0]);
        let inner_aabb = GpuClipNode::from_aabb([50.0, 0.0, 150.0, 250.0]);
        let merged_aabb = intersect_clip_nodes(&outer_aabb, &inner_aabb);
        assert_eq!(merged_aabb.aabb_clip, [50.0, 10.0, 150.0, 250.0]);
        assert_eq!(merged_aabb.radii_0, [0; 4]);
        assert_eq!(merged_aabb.radii_1, [0; 4]);

        // 2. 单圆角外层 + 纯 AABB 内层：保留外层圆角槽并收紧 AABB。
        let outer_r = Rect::new(0.0, 0.0, 200.0, 200.0);
        let outer_rounded = rounded_clip(outer_r, 12.0);
        let inner_rect = GpuClipNode::from_aabb([20.0, 30.0, 180.0, 190.0]);
        let merged_single = intersect_clip_nodes(&outer_rounded, &inner_rect);
        assert_eq!(merged_single.aabb_clip, [20.0, 30.0, 180.0, 190.0]);
        assert_eq!(merged_single.rounded_clip_0, outer_rounded.rounded_clip_0);
        assert_eq!(merged_single.radii_0, outer_rounded.radii_0);
        assert_eq!(merged_single.radii_1, [0; 4]);

        // 3. 双圆角满槽外层 + 圆角内层：保留外层 2 个圆角槽并叠加精确 AABB 交集。
        let outer_r1 = Rect::new(10.0, 10.0, 180.0, 180.0);
        let mut outer_full = rounded_clip(outer_r, 16.0);
        outer_full.rounded_clip_1 = outer_r1.to_center_half();
        outer_full.radii_1 = [f32_to_f16(8.0); 4];
        let inner_r = Rect::new(20.0, 25.0, 120.0, 100.0);
        let inner_rounded = rounded_clip(inner_r, 6.0);
        let merged_full = intersect_clip_nodes(&outer_full, &inner_rounded);
        assert_eq!(merged_full.aabb_clip, [20.0, 25.0, 140.0, 125.0]);
        assert_eq!(merged_full.rounded_clip_0, outer_full.rounded_clip_0);
        assert_eq!(merged_full.radii_0, outer_full.radii_0);
        assert_eq!(merged_full.rounded_clip_1, outer_full.rounded_clip_1);
        assert_eq!(merged_full.radii_1, outer_full.radii_1);
    }

    #[test]
    fn scene_collector_transforms_push_clip_and_local_clips_under_scroll_transform() {
        let mut collector = SceneCollector::new(1);
        let viewport = Rect::new(0.0, 100.0, 800.0, 600.0);
        let vp_clip = GpuClipNode::from_aabb([0.0, 100.0, 800.0, 700.0]);
        collector.push_clip(vp_clip, viewport);

        // 模拟向下滚动 2000px（transform.translation.y = -2000）
        let mut scroll_tf = GpuTransform::IDENTITY;
        scroll_tf.translation = [0.0, -2000.0];
        collector.push_transform(scroll_tf);

        // 1. 子容器调用 push_clip（布局坐标 y = 2150..2350，滚动后位于视口内 y = 150..350）
        let child_world = Rect::new(20.0, 2150.0, 200.0, 200.0);
        let child_clip = rounded_clip(child_world, 8.0);
        let pushed_idx = collector.push_clip(child_clip, child_world);
        let pushed = collector.clips[pushed_idx as usize];
        assert_eq!(pushed.aabb_clip, [20.0, 150.0, 220.0, 350.0]);
        assert!((pushed.rounded_clip_0[1] - 250.0).abs() < 1e-3);
        collector.pop_clip();

        // 2. 子控件通过 WidgetOutput::clips 声明局部裁剪（布局坐标 y = 2600..2800，滚动后应与视口底边 700 求交得 600..700）
        let mut out = WidgetOutput::default();
        let local_idx = out.push_clip(GpuClipNode::from_aabb([10.0, 2600.0, 300.0, 2800.0]));
        let prim = GpuPrimitiveInstance {
            clip_idx: local_idx,
            ..Default::default()
        };
        out.primitives.push(prim);
        collector.push(99, out);

        let prim_clip_idx = collector.primitives[0].clip_idx as usize;
        assert_eq!(
            collector.clips[prim_clip_idx].aabb_clip,
            [10.0, 600.0, 300.0, 700.0]
        );

        collector.pop_transform();
        collector.pop_clip();
    }

    #[test]
    fn scene_collector_push_intersects_and_relocates_local_clips() {
        let mut collector = SceneCollector::new(0);
        let outer_rect = Rect::new(10.0, 10.0, 200.0, 200.0);
        let outer_idx = collector.push_clip(rounded_clip(outer_rect, 8.0), outer_rect);
        assert_eq!(outer_idx, 0);

        let mut out = WidgetOutput::default();
        let local_idx = out.push_clip(GpuClipNode::from_aabb([0.0, 40.0, 180.0, 160.0]));
        out.primitives.push(GpuPrimitiveInstance {
            clip_idx: local_idx,
            ..Default::default()
        });
        out.primitives.push(GpuPrimitiveInstance {
            clip_idx: CLIP_NONE,
            ..Default::default()
        });

        collector.push(42, out);

        assert_eq!(collector.clips.len(), 2);
        // 局部裁剪图元重定位到索引 1，且与外层求交保留圆角槽。
        assert_eq!(collector.primitives[0].clip_idx, 1);
        assert_eq!(collector.clips[1].aabb_clip, [10.0, 40.0, 180.0, 160.0]);
        assert_eq!(collector.clips[1].radii_0, collector.clips[0].radii_0);
        // `CLIP_NONE` 图元沿用外层栈顶索引 0。
        assert_eq!(collector.primitives[1].clip_idx, outer_idx);
    }

    #[test]
    fn scene_collector_push_with_owner_preserves_span_key_and_maps_hit_owners() {
        let mut collector = SceneCollector::new(0);
        let owner_key = 0x7000;
        let span_key = 0x7001;
        let sub_key = 0x7002;
        let rect = Rect::new(10.0, 10.0, 100.0, 28.0);
        let mut out = WidgetOutput {
            primitives: vec![GpuPrimitiveInstance::default()],
            hit: Some(HitRegion::ui(span_key, 1, rect)),
            ..Default::default()
        };
        out.sub_hits.push(HitRegion::ui(sub_key, 2, rect));

        collector.push_with_owner(span_key, owner_key, out);

        assert_eq!(collector.node_spans.get(&span_key), Some(&(0, 1)));
        assert!(!collector.node_spans.contains_key(&owner_key));
        assert!(collector.hit_owners.contains(&(span_key, owner_key)));
        assert!(collector.hit_owners.contains(&(sub_key, owner_key)));
    }

    #[test]
    fn overlay_surface_append_child_output_relocates_indices_and_promotes_metadata() {
        let bounds = Rect::new(0.0, 0.0, 320.0, 240.0);
        let mut surface = OverlaySurface::popover(0x100, bounds);
        // 预先写入 2 条载荷与 1 条裁剪节点，验证合并时偏移量精确累加。
        surface.payloads.push(GpuPayload::default());
        surface.payloads.push(GpuPayload::default());
        surface
            .clips
            .push(GpuClipNode::from_aabb([0.0, 0.0, 320.0, 240.0]));

        let child_key = 0x200;
        let sub_hit_key = 0x201;
        let sub_a11y_key = 0x202;
        let sub_focus_key = 0x203;
        let child_rect = Rect::new(10.0, 12.0, 120.0, 28.0);
        let sub_rect = Rect::new(110.0, 14.0, 20.0, 20.0);

        let mut child = WidgetOutput::default();
        let local_clip = child.push_clip(GpuClipNode::from_aabb([10.0, 12.0, 130.0, 40.0]));
        assert_eq!(local_clip, 0);
        child.payloads.push(GpuPayload::default());
        let glyph_prim = GpuPrimitiveInstance {
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                unbound_gpu::data::PrimType::Glyph,
                unbound_gpu::data::BlendMode::Normal,
                0,
            ),
            extra_payload_idx: 0,
            clip_idx: local_clip,
            ..Default::default()
        };
        child.primitives.push(glyph_prim);

        let unclipped_prim = GpuPrimitiveInstance {
            clip_idx: CLIP_NONE,
            ..Default::default()
        };
        child.primitives.push(unclipped_prim);

        child.hit = Some(HitRegion::ui(child_key, 2, child_rect));
        child.sub_hits.push(HitRegion::ui(sub_hit_key, 3, sub_rect));
        child.a11y = Some(A11yNode::new(
            accesskit::Role::TextInput,
            "Search",
            child_rect,
        ));
        child.sub_a11y.push((
            sub_a11y_key,
            A11yNode::new(accesskit::Role::Button, "Clear", sub_rect),
        ));
        child.focusable = true;
        child.push_focus_node(FocusNode::new(FocusId::new(sub_focus_key)));

        surface.append_child_output(child_key, child);

        assert_eq!(surface.primitives.len(), 2);
        assert_eq!(surface.payloads.len(), 3);
        assert_eq!(surface.clips.len(), 2);
        // 第一个图元为 Glyph 且引用局部裁剪 0：重定位后载荷索引应为 2、裁剪索引应为 1。
        assert_eq!(surface.primitives[0].extra_payload_idx, 2);
        assert_eq!(surface.primitives[0].clip_idx, 1);
        // 第二个图元无局部裁剪：仍保持 CLIP_NONE。
        assert_eq!(surface.primitives[1].clip_idx, CLIP_NONE);

        // 主/子命中热区、主/子无障碍节点与焦点顺序全部按序提升。
        assert_eq!(surface.hits.len(), 2);
        assert_eq!(surface.hits[0].node, child_key);
        assert_eq!(surface.hits[1].node, sub_hit_key);

        assert_eq!(surface.a11y.len(), 2);
        assert_eq!(surface.a11y[0].0, child_key);
        assert_eq!(surface.a11y[1].0, sub_a11y_key);

        assert_eq!(
            surface.focus_emits.as_slice(),
            &[
                FocusEmit::Node(FocusNode::new(FocusId::new(child_key))),
                FocusEmit::Node(FocusNode::new(FocusId::new(sub_focus_key))),
            ]
        );
    }

    #[test]
    fn overlay_surface_append_child_output_skips_unfocusable_root_but_keeps_sub_focus() {
        let mut surface = OverlaySurface::popover(0x300, Rect::new(0.0, 0.0, 200.0, 120.0));
        let mut child = WidgetOutput {
            focusable: false,
            ..Default::default()
        };
        child.push_focus_node(FocusNode::new(FocusId::new(0x302)));

        surface.append_child_output(0x301, child);

        assert_eq!(
            surface.focus_emits.as_slice(),
            &[FocusEmit::Node(FocusNode::new(FocusId::new(0x302)))]
        );
    }

    #[test]
    fn scene_collector_rebases_extended_inspector_indices_across_outputs() {
        let mut collector = SceneCollector::new(1);
        let hdr_a = HdrInspectorParams {
            exposure_ev: 1.0,
            source_srgb: false,
            ..HdrInspectorParams::default()
        };
        let hdr_b = HdrInspectorParams {
            exposure_ev: -1.5,
            source_srgb: true,
            ..HdrInspectorParams::default()
        };
        let desc_a = ImageDesc::new(Rect::new(0.0, 0.0, 64.0, 64.0), Vec2::new(64.0, 64.0), 1)
            .with_hdr_inspector(hdr_a);
        let desc_b = ImageDesc::new(Rect::new(80.0, 0.0, 64.0, 64.0), Vec2::new(64.0, 64.0), 2)
            .with_hdr_inspector(hdr_b);

        collector.push(10, emit_image(10, &desc_a, ControlState::default()));
        collector.push(11, emit_image(11, &desc_b, ControlState::default()));

        assert_eq!(collector.inspector_params.len(), 2);
        assert_eq!(collector.inspector_params[0], hdr_a.to_gpu_params());
        assert_eq!(collector.inspector_params[1], hdr_b.to_gpu_params());
        assert_eq!(
            collector.payloads[0].image_extended_inspector_idx(),
            Some(0)
        );
        assert_eq!(
            collector.payloads[1].image_extended_inspector_idx(),
            Some(1)
        );

        collector.reset(1);
        assert!(collector.inspector_params.is_empty());
    }

    #[test]
    fn widget_output_extend_and_append_child_rebase_inspector_params() {
        let hdr_a = HdrInspectorParams {
            exposure_ev: 0.75,
            source_srgb: false,
            ..HdrInspectorParams::default()
        };
        let hdr_b = HdrInspectorParams {
            exposure_ev: -1.25,
            source_srgb: true,
            ..HdrInspectorParams::default()
        };
        let hdr_c = HdrInspectorParams {
            exposure_ev: 2.0,
            source_srgb: false,
            ..HdrInspectorParams::default()
        };

        let desc_a = ImageDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0), Vec2::new(32.0, 32.0), 1)
            .with_hdr_inspector(hdr_a);
        let desc_b = ImageDesc::new(Rect::new(40.0, 0.0, 32.0, 32.0), Vec2::new(32.0, 32.0), 2)
            .with_hdr_inspector(hdr_b);
        let desc_c = ImageDesc::new(Rect::new(80.0, 0.0, 32.0, 32.0), Vec2::new(32.0, 32.0), 3)
            .with_hdr_inspector(hdr_c);

        let mut base = emit_image(20, &desc_a, ControlState::default());
        let mut ext = emit_image(21, &desc_b, ControlState::default());
        let mut overlay = OverlaySurface::popover(22, Rect::new(0.0, 0.0, 64.0, 64.0));
        overlay.payloads.push(
            GpuPayload::image_with_channel(
                [0.0, 0.0],
                [1.0, 1.0],
                unbound_gpu::data::ImageChannelMask::Rgba,
                true,
            )
            .with_extended_inspector_idx(0),
        );
        ext.overlays.push(overlay);

        base.extend(ext);
        assert_eq!(base.inspector_params.len(), 2);
        assert_eq!(base.inspector_params[0], hdr_a.to_gpu_params());
        assert_eq!(base.inspector_params[1], hdr_b.to_gpu_params());
        assert_eq!(base.payloads[0].image_extended_inspector_idx(), Some(0));
        assert_eq!(base.payloads[1].image_extended_inspector_idx(), Some(1));
        assert_eq!(
            base.overlays[0].payloads[0].image_extended_inspector_idx(),
            Some(1)
        );

        let child = emit_image(23, &desc_c, ControlState::default());
        base.append_child_primitives(child);
        assert_eq!(base.inspector_params.len(), 3);
        assert_eq!(base.inspector_params[2], hdr_c.to_gpu_params());
        assert_eq!(base.payloads[2].image_extended_inspector_idx(), Some(2));
    }

    #[test]
    fn control_state_splits_logical_focus_and_focus_visible() {
        let router = Router::default();
        let pointer_focus =
            ControlState::resolve_with_focus_visible(42, &router, Some(42), false, false, false);
        assert!(pointer_focus.focused);
        assert!(!pointer_focus.focus_visible);

        let keyboard_focus =
            ControlState::resolve_with_focus_visible(42, &router, Some(42), true, false, false);
        assert!(keyboard_focus.focused);
        assert!(keyboard_focus.focus_visible);

        let unfocused =
            ControlState::resolve_with_focus_visible(42, &router, Some(99), true, false, false);
        assert!(!unfocused.focused);
        assert!(!unfocused.focus_visible);
    }

    #[test]
    fn focus_visual_spec_concentric_radii_and_margin_tiers() {
        let rect = Rect::new(20.0, 20.0, 120.0, 32.0);
        let std_spec = FocusVisualSpec::standard(rect, 4.0);
        assert_eq!(std_spec.margin.outset(), (3.0, 3.0));
        assert_eq!(std_spec.concentric_radii(), (5.0, 7.0));

        let comp_spec = FocusVisualSpec::composite(rect, 4.0);
        assert_eq!(comp_spec.margin.outset(), (7.0, 3.0));
        assert_eq!(comp_spec.concentric_radii(), (5.0, 7.0));

        let slider_spec = FocusVisualSpec::slider(rect, 4.0);
        assert_eq!(slider_spec.margin.outset(), (7.0, 0.0));
        assert_eq!(slider_spec.concentric_radii(), (2.0, 4.0));

        let sharp_spec = FocusVisualSpec::standard(rect, 0.0);
        assert_eq!(sharp_spec.concentric_radii(), (0.0, 0.0));
    }

    #[test]
    fn focus_adorner_emits_dual_layer_and_escapes_layout_clip() {
        let mut collector = SceneCollector::new(1);
        let layout_rect = Rect::new(10.0, 10.0, 100.0, 40.0);
        let layout_clip_idx = collector.push_clip(
            GpuClipNode::from_aabb(layout_rect.to_min_max_array()),
            layout_rect,
        );

        let ctrl_rect = Rect::new(20.0, 14.0, 88.0, 32.0);
        let mut out =
            WidgetOutput::default().with_focus_visual(FocusVisualSpec::standard(ctrl_rect, 4.0));
        out.primitives
            .push(primitive::surface(ctrl_rect, 4.0, Token::CONTROL_FILL, 10));
        collector.push(100, out);
        collector.pop_clip();

        // 控件本体图元受普通 Layout 裁剪约束。
        let body = collector.span(100).expect("body span must exist");
        assert_eq!(body.len(), 1);
        assert_eq!(body[0].clip_idx, layout_clip_idx);

        // Focus Adorner 逃逸 Layout 裁剪（无滚动祖先时为 CLIP_NONE），并输出双层高对比度描边。
        let adorner = collector
            .focus_adorner_span(100)
            .expect("focus adorner span must exist");
        assert_eq!(adorner.len(), 2);
        let inner = adorner[0];
        let outer = adorner[1];

        assert_eq!(inner.prim_type(), unbound_gpu::data::PrimType::Stroke);
        assert_eq!(outer.prim_type(), unbound_gpu::data::PrimType::Stroke);
        assert_eq!(inner.clip_idx, CLIP_NONE);
        assert_eq!(outer.clip_idx, CLIP_NONE);
        assert_eq!(
            inner.border_token_or_tex as u16,
            Token::FOCUS_RING_INNER.raw()
        );
        assert_eq!(outer.border_token_or_tex as u16, Token::FOCUS_RING.raw());
        assert!((unbound_math::f16_to_f32(inner.border_width) - 1.0).abs() < 1e-4);
        assert!((unbound_math::f16_to_f32(outer.border_width) - 2.0).abs() < 1e-4);
        assert!((inner.opacity() - 1.0).abs() < 1e-3);
        assert!((outer.opacity() - 1.0).abs() < 1e-3);

        // 校验外扩矩形与内层紧贴外层 2px 描边内侧。
        assert_eq!(outer.local_pos, [17.0, 11.0]);
        assert_eq!(outer.size, [94.0, 38.0]);
        assert_eq!(inner.local_pos, [19.0, 13.0]);
        assert_eq!(inner.size, [90.0, 34.0]);

        // 校验几何真同心圆角 r_outer = 7.0, r_inner = 5.0（r_outer - r_inner == 2.0）。
        assert!((unbound_math::f16_to_f32(inner.corner_radii[0]) - 5.0).abs() < 0.05);
        assert!((unbound_math::f16_to_f32(outer.corner_radii[0]) - 7.0).abs() < 0.05);
    }

    #[test]
    fn focus_adorner_nudges_inside_scroll_viewport_and_clips_when_partially_scrolled_out() {
        let mut collector = SceneCollector::new(1);
        let viewport = Rect::new(0.0, 0.0, 200.0, 120.0);
        let scroll_clip_idx = collector.push_scroll_clip(
            GpuClipNode::from_aabb(viewport.to_min_max_array()),
            viewport,
        );

        // 在滚动视口内部再嵌套一层普通 Layout 裁剪，验证 Focus Adorner 跳过 Layout 并绑定 ScrollViewport。
        let card_rect = Rect::new(100.0, 10.0, 100.0, 32.0);
        let layout_clip_idx = collector.push_clip(
            GpuClipNode::from_aabb(card_rect.to_min_max_array()),
            card_rect,
        );
        assert_ne!(scroll_clip_idx, layout_clip_idx);

        // 场景 A：控件主体完全位于滚动视口内，但右边缘紧贴 x=200，外扩 +3px 触边，应向内轻推至 x=200。
        let flush_right_ctrl = Rect::new(120.0, 10.0, 80.0, 32.0);
        let out_a = WidgetOutput::default()
            .with_focus_visual(FocusVisualSpec::standard(flush_right_ctrl, 4.0));
        collector.push(201, out_a);

        // 场景 B：控件主体已部分滚出滚动视口底部（max_y=130 > 120），不做轻推，按滚动视口正常裁剪。
        let half_out_ctrl = Rect::new(20.0, 98.0, 80.0, 32.0);
        let out_b = WidgetOutput::default()
            .with_focus_visual(FocusVisualSpec::standard(half_out_ctrl, 4.0));
        collector.push(202, out_b);

        collector.pop_clip();
        collector.pop_clip();

        let adorner_a = collector.focus_adorner_span(201).expect("adorner A");
        assert_eq!(adorner_a[1].clip_idx, scroll_clip_idx);
        // 轻推后外框右边界严格钳制在 viewport.max().x = 200.0（左边界 120-3=117，宽度 200-117=83）。
        assert_eq!(adorner_a[1].local_pos, [117.0, 7.0]);
        assert_eq!(adorner_a[1].size, [83.0, 38.0]);

        let adorner_b = collector.focus_adorner_span(202).expect("adorner B");
        assert_eq!(adorner_b[1].clip_idx, scroll_clip_idx);
        // 部分滚出时不轻推，保留自然外扩高度 32 + 6 = 38，由 scroll_clip_idx 裁剪。
        assert_eq!(adorner_b[1].local_pos, [17.0, 95.0]);
        assert_eq!(adorner_b[1].size, [86.0, 38.0]);
    }

    #[test]
    fn focus_adorner_isolates_z_band_and_overlay_slices() {
        let mut collector = SceneCollector::new(1);

        // Flow 层控件
        let flow_rect = Rect::new(10.0, 10.0, 80.0, 32.0);
        let mut flow_out =
            WidgetOutput::default().with_focus_visual(FocusVisualSpec::standard(flow_rect, 4.0));
        flow_out
            .primitives
            .push(primitive::surface(flow_rect, 4.0, Token::CONTROL_FILL, 12));

        // Popup 浮层内部聚焦控件（挂载于同一个 WidgetOutput 的 overlays）
        let popup_bounds = Rect::new(10.0, 50.0, 160.0, 100.0);
        let popup_item_rect = Rect::new(14.0, 54.0, 152.0, 32.0);
        let mut popup_surface = OverlaySurface::popover(301, popup_bounds);
        popup_surface
            .primitives
            .push(primitive::surface(popup_bounds, 8.0, Token::OVERLAY_BG, 0));
        let item_out = WidgetOutput::default()
            .with_focus_visual(FocusVisualSpec::standard(popup_item_rect, 4.0));
        popup_surface.append_child_output(302, item_out);
        flow_out.overlays.push(popup_surface);

        // 第二个更上层的 Popup 浮层
        let popup2_surface = OverlaySurface::popover(303, Rect::new(20.0, 60.0, 140.0, 80.0));
        flow_out.overlays.push(popup2_surface);

        collector.push(300, flow_out);

        let flow_adorner = collector.focus_adorner_span(300).expect("flow adorner");
        assert_eq!(
            flow_adorner[0].depth_u16(),
            unbound_abi::LayerTier::FLOW_MAX - 1
        );
        assert_eq!(
            flow_adorner[1].depth_u16(),
            unbound_abi::LayerTier::FLOW_MAX
        );
        assert!(flow_adorner[1].depth_u16() < unbound_abi::LayerTier::TRANSIENT_POPUP_BASE);

        let popup1_z = collector.allocated_overlay_z(301).expect("popup1 z");
        let popup2_z = collector.allocated_overlay_z(303).expect("popup2 z");
        let popup1_adorner = collector.focus_adorner_span(301).expect("popup1 adorner");
        assert!(popup1_adorner[0].depth_u16() > popup1_z);
        assert!(popup1_adorner[1].depth_u16() < popup2_z);
        assert!(popup1_adorner[1].depth_u16() < unbound_abi::LayerTier::MODAL_STACK_BASE);
    }

    #[test]
    fn focus_adorner_syncs_on_update_owner_primitives_and_canvas_finalize() {
        let mut collector = SceneCollector::new(1);
        let rect_a = Rect::new(30.0, 30.0, 100.0, 32.0);

        // 先推入一个画布图元（测试 finalize_canvas_layer 平移 focus_adorner_spans）
        let mut canvas_out = WidgetOutput::default().with_pass_layer(PassLayer::Canvas);
        canvas_out.primitives.push(primitive::surface(
            Rect::new(0.0, 0.0, 20.0, 20.0),
            0.0,
            Token::CANVAS_NODE,
            1,
        ));
        collector.push(400, canvas_out);

        // 初始未聚焦的 UI 控件
        let mut ui_out = WidgetOutput::default();
        ui_out
            .primitives
            .push(primitive::surface(rect_a, 4.0, Token::CONTROL_FILL, 10));
        collector.push(401, ui_out);
        assert!(collector.focus_adorner_span(401).is_none());

        // 增量更新：获得焦点（None -> Some）
        let mut focused_out =
            WidgetOutput::default().with_focus_visual(FocusVisualSpec::composite(rect_a, 4.0));
        focused_out
            .primitives
            .push(primitive::surface(rect_a, 4.0, Token::CONTROL_HOVER, 10));
        assert!(collector.update_owner_primitives(401, focused_out));
        let len_after_focus = collector.primitives.len();
        let adorner = collector.focus_adorner_span(401).expect("adorner added");
        assert_eq!(adorner[1].local_pos, [23.0, 27.0]);
        assert!((adorner[0].opacity() - 1.0).abs() < 1e-3);
        assert!((adorner[1].opacity() - 1.0).abs() < 1e-3);

        // 增量更新：切换为单层模式与 Slider 档位（原地覆写，不增长图元数组）
        let mut single_out = WidgetOutput::default()
            .with_focus_visual(FocusVisualSpec::slider(rect_a, 4.0).with_double_layer(false));
        single_out
            .primitives
            .push(primitive::surface(rect_a, 4.0, Token::CONTROL_HOVER, 10));
        assert!(collector.update_owner_primitives(401, single_out));
        assert_eq!(collector.primitives.len(), len_after_focus);
        let adorner = collector.focus_adorner_span(401).expect("adorner updated");
        assert_eq!(adorner[1].local_pos, [23.0, 30.0]);
        assert!((adorner[0].opacity() - 0.0).abs() < 1e-3);
        assert!((adorner[1].opacity() - 1.0).abs() < 1e-3);

        // 合并画布层后，focus_adorner_span 索引同步平移并保持一致
        let canvas_count = collector.finalize_canvas_layer();
        assert_eq!(canvas_count, 1);
        let shifted = collector
            .focus_adorner_span(401)
            .expect("adorner span after canvas finalize");
        assert_eq!(
            shifted[1].border_token_or_tex as u16,
            Token::FOCUS_RING.raw()
        );

        // 增量更新：失去焦点（Some -> None，原地清零不透明度）
        let mut unfocused_out = WidgetOutput::default();
        unfocused_out
            .primitives
            .push(primitive::surface(rect_a, 4.0, Token::CONTROL_FILL, 10));
        assert!(collector.update_owner_primitives(401, unfocused_out));
        let hidden = collector
            .focus_adorner_span(401)
            .expect("adorner slot retained");
        assert!((hidden[0].opacity() - 0.0).abs() < 1e-3);
        assert!((hidden[1].opacity() - 0.0).abs() < 1e-3);
    }

    #[test]
    fn scene_collector_incremental_semantic_diff_across_frames() {
        let mut collector = SceneCollector::default();

        // 第 1 帧：首次建立语义树并发出完整快照（带 TreeInfo）。
        collector.begin_frame(1);
        collector.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Button,
                "Confirm",
                Rect::new(0.0, 0.0, 80.0, 28.0),
            )
            .clickable(),
        );
        collector.upsert_semantic(
            11,
            A11yNode::new(
                accesskit::Role::Button,
                "Cancel",
                Rect::new(90.0, 0.0, 80.0, 28.0),
            )
            .clickable(),
        );
        collector.end_semantic_frame();
        let u1 = collector
            .semantics
            .take_accessibility_update(1.5, "Dialog", (400.0, 200.0))
            .expect("frame 1 full tree");
        assert!(u1.tree.is_some());
        assert_eq!(u1.nodes.len(), 3);

        // 第 2 帧：节点完全未变，reset 不应清空语义树，导出应返回 None。
        collector.begin_frame(1);
        collector.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Button,
                "Confirm",
                Rect::new(0.0, 0.0, 80.0, 28.0),
            )
            .clickable(),
        );
        collector.upsert_semantic(
            11,
            A11yNode::new(
                accesskit::Role::Button,
                "Cancel",
                Rect::new(90.0, 0.0, 80.0, 28.0),
            )
            .clickable(),
        );
        collector.end_semantic_frame();
        assert!(
            collector
                .semantics
                .take_accessibility_update(1.5, "Dialog", (400.0, 200.0))
                .is_none()
        );

        // 第 3 帧：仅保留节点 10，节点 11 失活裁剪，仅下发父节点增量（不带 TreeInfo）。
        collector.begin_frame(1);
        collector.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Button,
                "Confirm",
                Rect::new(0.0, 0.0, 80.0, 28.0),
            )
            .clickable(),
        );
        collector.end_semantic_frame();
        assert!(collector.semantics.get(11).is_none());
        let u3 = collector
            .semantics
            .take_accessibility_update(1.5, "Dialog", (400.0, 200.0))
            .expect("frame 3 parent delta");
        assert!(u3.tree.is_none());
        assert_eq!(u3.nodes.len(), 1);
        assert_eq!(u3.nodes[0].0, accesskit::NodeId(1));
    }

    #[test]
    fn collector_begin_frame_preserves_semantics_and_skips_unchanged_hierarchy() {
        let loc = core::panic::Location::caller();
        let mut world = UiWorld::new();
        let root = world.root();
        let group = world.insert(root, unbound_abi::RawNodeDesc::container().key(10), loc);
        let _btn_a = world.insert(group, unbound_abi::RawNodeDesc::container().key(20), loc);
        let _btn_b = world.insert(group, unbound_abi::RawNodeDesc::container().key(30), loc);

        let mut collector = SceneCollector::new(1);
        collector.begin_frame(1);
        collector.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Group,
                "Toolbar",
                Rect::new(0.0, 0.0, 200.0, 40.0),
            ),
        );
        collector.upsert_semantic(
            20,
            A11yNode::new(
                accesskit::Role::Button,
                "Run",
                Rect::new(0.0, 0.0, 80.0, 32.0),
            ),
        );
        collector.upsert_semantic(
            30,
            A11yNode::new(
                accesskit::Role::Button,
                "Stop",
                Rect::new(90.0, 0.0, 80.0, 32.0),
            ),
        );
        assert!(collector.rebuild_semantic_hierarchy_if_needed(&world, true));
        assert!(!collector.semantics.end_frame());

        assert_eq!(collector.semantics.children_of(1), &[10]);
        assert_eq!(collector.semantics.children_of(10), &[20, 30]);
        let initial = collector
            .semantics
            .take_update()
            .expect("first frame must emit full AccessKit snapshot");
        assert!(initial.tree.is_some());
        assert!(collector.semantics.is_initialized());

        // 第二帧使用 begin_frame：语义树状态保留，且层级未变化时命中 O(1) 跳过路径。
        collector.begin_frame(1);
        assert!(collector.semantics.is_initialized());
        collector.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Group,
                "Toolbar",
                Rect::new(0.0, 0.0, 200.0, 40.0),
            ),
        );
        collector.upsert_semantic(
            20,
            A11yNode::new(
                accesskit::Role::Button,
                "Run",
                Rect::new(0.0, 0.0, 80.0, 32.0),
            ),
        );
        collector.upsert_semantic(
            30,
            A11yNode::new(
                accesskit::Role::Button,
                "Stop",
                Rect::new(90.0, 0.0, 80.0, 32.0),
            ),
        );
        assert!(!collector.rebuild_semantic_hierarchy_if_needed(&world, false));
        assert!(!collector.semantics.end_frame());
        assert!(collector.semantics.take_update().is_none());

        // 对比全量重建结果，确保与增量跳过路径产出的父子层级完全一致。
        let mut baseline = SceneCollector::new(1);
        baseline.reset(1);
        baseline.upsert_semantic(
            10,
            A11yNode::new(
                accesskit::Role::Group,
                "Toolbar",
                Rect::new(0.0, 0.0, 200.0, 40.0),
            ),
        );
        baseline.upsert_semantic(
            20,
            A11yNode::new(
                accesskit::Role::Button,
                "Run",
                Rect::new(0.0, 0.0, 80.0, 32.0),
            ),
        );
        baseline.upsert_semantic(
            30,
            A11yNode::new(
                accesskit::Role::Button,
                "Stop",
                Rect::new(90.0, 0.0, 80.0, 32.0),
            ),
        );
        baseline.rebuild_semantic_hierarchy(&world);
        assert_eq!(
            collector.semantics.children_of(1),
            baseline.semantics.children_of(1)
        );
        assert_eq!(
            collector.semantics.children_of(10),
            baseline.semantics.children_of(10)
        );
    }

    #[test]
    fn concentric_outset_radius_enforces_sharp_zero_and_scales_superellipse() {
        let sharp_preset = CornerContext::new(CornerSettings {
            preset: CornerPreset::Sharp,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        });
        assert_eq!(concentric_outset_radius(8.0, 2.0, sharp_preset), 0.0);
        assert_eq!(
            resolve_concentric_outset_radii([8.0; 4], 2.0, sharp_preset).0,
            [0.0; 4]
        );

        let none_scale = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::None,
            ..CornerSettings::default()
        });
        assert_eq!(concentric_outset_radius(8.0, 2.0, none_scale), 0.0);
        assert_eq!(
            resolve_concentric_outset_radii([8.0, 4.0, 8.0, 4.0], 3.0, none_scale).0,
            [0.0; 4]
        );

        let xiaomi_generous = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        });
        // 内层 0.0 角在宽松超椭圆模式下仍严格保持 0.0，其余角按 base * 1.5 + expand 同心外扩。
        let (radii, corner_n) =
            resolve_concentric_outset_radii([8.0, 4.0, 0.0, 0.0], 3.5, xiaomi_generous);
        assert!((radii[0] - 15.5).abs() < 1e-4);
        assert!((radii[1] - 9.5).abs() < 1e-4);
        assert_eq!(radii[2], 0.0);
        assert_eq!(radii[3], 0.0);
        assert!((corner_n - xiaomi_generous.settings.effective_n()).abs() < 1e-4);
        assert!((corner_n - 3.0).abs() < 0.05);

        // 非有限输入安全退回 0.0。
        assert_eq!(
            concentric_outset_radius(f32::NAN, 2.0, xiaomi_generous),
            0.0
        );
        assert_eq!(
            concentric_outset_radius(4.0, f32::INFINITY, xiaomi_generous),
            4.0
        );
    }

    #[test]
    fn focus_ring_and_outset_outline_read_theme_state_and_keep_dual_track_isolation() {
        let mut theme = ThemeState::default();
        assert!(theme.set_outline_settings(OutlineSettings {
            primary_width: 3.0,
            outset_gap: 1.5,
        }));
        let xiaomi_generous = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        });

        let mut collector = SceneCollector::new(1);
        collector.set_outline_from_theme(&theme);
        collector.set_corner_context(xiaomi_generous);

        // 1. ItemsView：选中外框（单层 Token::PRIMARY）与键盘焦点环（双层高对比度）同帧共存。
        let items_desc = ItemsViewDesc::new(Rect::new(10.0, 20.0, 320.0, 120.0), 6)
            .grid(3)
            .selected(2);
        let item_rect = items_desc.item_rect(2).expect("selected item 2");
        let focused_ctrl = ControlState {
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        };
        let items_out = emit_items_view(101, &items_desc, focused_ctrl, &mut []);
        collector.push(101, items_out);

        let body = collector.span(101).expect("items view body span");
        // 卡片本体保持静态 1.0px 结构边（零布局重排不变量）。
        let selected_card = body[1 + 2 * 2];
        assert_eq!(selected_card.border_width, f32_to_f16(1.0));
        // 选中外框读取 ThemeState::outline_metrics()：width=3.0, outset_gap=1.5 => expand=4.5。
        let outline = body[1 + 2 * 2 + 1];
        assert_eq!(outline.prim_type(), PrimType::Stroke);
        assert_eq!(outline.border_token_or_tex, u32::from(Token::PRIMARY.raw()));
        assert!((f16_to_f32(outline.border_width) - 3.0).abs() < 0.02);
        assert!((outline.opacity() - 1.0).abs() < 0.01);
        assert!((outline.local_pos[0] - (item_rect.origin.x - 4.5)).abs() < 1e-3);
        assert!((outline.local_pos[1] - (item_rect.origin.y - 4.5)).abs() < 1e-3);
        assert!((outline.size[0] - (item_rect.size.x + 9.0)).abs() < 1e-3);
        assert!((outline.size[1] - (item_rect.size.y + 9.0)).abs() < 1e-3);
        // 严格同心圆角：内层卡片 ITEMS_VIEW_RADIUS(4.0) * 1.5 = 6.0，外扩 4.5 => 10.5，且继承 XiaomiAlive n=3.0。
        let expected_item_r = 4.0 * 1.5 + 4.5;
        assert!((f16_to_f32(outline.corner_radii[0]) - expected_item_r).abs() < 0.08);
        assert!((outline.corner_n() - xiaomi_generous.settings.effective_n()).abs() < 0.05);

        // 2. FocusRing 双层线宽按 focus_ring_scale=1.5 同步缩放（外层 3.0px、内层 1.5px，外扩 4.5+1.5=6.0px）。
        let adorner = collector
            .focus_adorner_span(101)
            .expect("items view focus adorner");
        assert_eq!(adorner.len(), 2);
        let inner_ring = adorner[0];
        let outer_ring = adorner[1];
        assert_eq!(
            (inner_ring.prim_type_and_flags >> 16)
                & u32::from(unbound_gpu::data::PrimFlags::SUB_ELEMENT_MASK.0),
            unbound_gpu::data::SubElement::FocusRing as u32
        );
        assert_eq!(
            (outer_ring.prim_type_and_flags >> 16)
                & u32::from(unbound_gpu::data::PrimFlags::SUB_ELEMENT_MASK.0),
            unbound_gpu::data::SubElement::FocusRing as u32
        );
        assert_eq!(
            inner_ring.border_token_or_tex as u16,
            Token::FOCUS_RING_INNER.raw()
        );
        assert_eq!(
            outer_ring.border_token_or_tex as u16,
            Token::FOCUS_RING.raw()
        );
        assert!((f16_to_f32(inner_ring.border_width) - 1.5).abs() < 0.02);
        assert!((f16_to_f32(outer_ring.border_width) - 3.0).abs() < 0.02);
        // 容器圆角 8.0 * 1.5 = 12.0，外扩 6.0 => r_outer=18.0, r_inner=15.0。
        assert!((f16_to_f32(outer_ring.corner_radii[0]) - 18.0).abs() < 0.1);
        assert!((f16_to_f32(inner_ring.corner_radii[0]) - 15.0).abs() < 0.1);
        assert!((outer_ring.corner_n() - xiaomi_generous.settings.effective_n()).abs() < 0.05);
        assert!((inner_ring.corner_n() - xiaomi_generous.settings.effective_n()).abs() < 0.05);

        // 3. FocusVisualPolicy::Never 仅抑制焦点环，绝不隐藏选中外框。
        let mut policy_collector = SceneCollector::new(1);
        policy_collector.set_outline_from_theme(&theme);
        policy_collector.set_corner_context(xiaomi_generous);
        policy_collector.set_focus_visual_policy(FocusVisualPolicy::Never);
        policy_collector.push(
            102,
            emit_items_view(102, &items_desc, focused_ctrl, &mut []),
        );
        assert!(policy_collector.focus_adorner_span(102).is_none());
        let policy_body = policy_collector.span(102).expect("policy body span");
        let policy_outline = policy_body[1 + 2 * 2 + 1];
        assert!((policy_outline.opacity() - 1.0).abs() < 0.01);
        assert_eq!(
            policy_outline.border_token_or_tex,
            u32::from(Token::PRIMARY.raw())
        );

        // ControlState::resolve_with_focus_policy 同样保持 selected 与 focus_visible 正交隔离。
        let router = Router::default();
        let auto_hidden = ControlState::resolve_with_focus_policy(
            9,
            &router,
            Some(9),
            false,
            FocusVisualPolicy::Auto,
            false,
            true,
        );
        assert!(auto_hidden.selected);
        assert!(!auto_hidden.focus_visible);
        let always_visible = ControlState::resolve_with_focus_policy(
            9,
            &router,
            Some(9),
            false,
            FocusVisualPolicy::Always,
            false,
            true,
        );
        assert!(always_visible.selected);
        assert!(always_visible.focus_visible);
    }

    #[test]
    fn focused_switch_and_sharp_mode_follow_theme_outline_metrics_in_scene() {
        let mut theme = ThemeState::default();
        assert!(theme.set_outline_settings(OutlineSettings {
            primary_width: 4.0,
            outset_gap: 2.0,
        }));
        let sharp_corner = CornerContext::new(CornerSettings {
            preset: CornerPreset::Sharp,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        });

        let mut collector = SceneCollector::new(1);
        collector.set_outline_from_theme(&theme);
        collector.set_corner_context(sharp_corner);

        let switch_desc = SwitchDesc::new(Rect::new(20.0, 20.0, 88.0, 28.0), "Toggle");
        let switch_out = crate::switch::emit_switch(
            201,
            &switch_desc,
            ControlState {
                focused: true,
                focus_visible: true,
                ..ControlState::default()
            },
            &[],
            SwitchTokens::standard(),
        );
        collector.push(201, switch_out);

        let adorner = collector
            .focus_adorner_span(201)
            .expect("switch focus adorner");
        // primary_width=4.0 => focus_ring_scale=2.0 => outer=4.0, inner=2.0；
        // Composite 档位：outset_x = 4.0 + 6.0 + 2.0 = 12.0，outset_y = 6.0 + 2.0 = 8.0。
        assert!((f16_to_f32(adorner[0].border_width) - 2.0).abs() < 0.02);
        assert!((f16_to_f32(adorner[1].border_width) - 4.0).abs() < 0.02);
        assert_eq!(adorner[1].local_pos, [8.0, 12.0]);
        assert_eq!(adorner[1].size, [112.0, 44.0]);
        // Sharp 直角模式下焦点环圆角严格归 0.0。
        assert_eq!(adorner[0].corner_radii, [0; 4]);
        assert_eq!(adorner[1].corner_radii, [0; 4]);

        // 同场景下选中态 FeatureCard（LightFocus 0.75x => 3.0px）在 Sharp 模式下圆角同样严格归 0.0。
        let card_rect = Rect::new(20.0, 80.0, 240.0, 72.0);
        let card_desc = FeatureCardDesc::new("Title", "Subtitle", FluentIcon::Sparkles)
            .with_rect(card_rect)
            .selected(true);
        let card_out = emit_feature_card(202, &card_desc, ControlState::default(), &[], &[]);
        collector.push(202, card_out);
        let card_span = collector.span(202).expect("feature card span");
        let card_outline = card_span
            .iter()
            .find(|p| p.prim_type() == PrimType::Stroke)
            .expect("feature card outset outline");
        // LightFocus = 4.0 * 0.75 = 3.0，outset_gap = 2.0 => expand = 5.0。
        assert!((f16_to_f32(card_outline.border_width) - 3.0).abs() < 0.02);
        assert!((card_outline.local_pos[0] - (card_rect.origin.x - 5.0)).abs() < 1e-3);
        assert!((card_outline.local_pos[1] - (card_rect.origin.y - 5.0)).abs() < 1e-3);
        assert_eq!(card_outline.corner_radii, [0; 4]);
    }

    #[test]
    fn apply_corner_to_clip_resets_rounded_clip_to_sentinel_when_zeroed() {
        let zero_modes = [
            CornerContext::new(CornerSettings {
                preset: CornerPreset::Sharp,
                radius_scale: CornerRadiusScale::Standard,
                ..CornerSettings::default()
            }),
            CornerContext::new(CornerSettings {
                radius_scale: CornerRadiusScale::None,
                ..CornerSettings::default()
            }),
        ];
        for corner in zero_modes {
            let outer_rect = Rect::new(10.0, 20.0, 300.0, 120.0);
            let inner_rect = Rect::new(20.0, 30.0, 260.0, 90.0);
            let mut clip = rounded_clip(outer_rect, 6.0);
            clip.rounded_clip_1 = inner_rect.to_center_half();
            clip.radii_1 = [f32_to_f16(4.0); 4];

            apply_corner_to_clip(&mut clip, corner);
            assert_eq!(clip.radii_0, [0; 4]);
            assert_eq!(clip.radii_1, [0; 4]);
            assert_eq!(clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(clip.rounded_clip_1, NOOP_ROUNDED_CLIP);

            // 豁免圆角节点保持原有有限圆角矩形与半径不变。
            let mut exempt = rounded_clip(outer_rect, 6.0);
            exempt.set_corner_exempt(true);
            let before_rect = exempt.rounded_clip_0;
            let before_radii = exempt.radii_0;
            apply_corner_to_clip(&mut exempt, corner);
            assert_eq!(exempt.rounded_clip_0, before_rect);
            assert_eq!(exempt.radii_0, before_radii);
        }
    }

    #[test]
    fn transform_clip_node_transforms_finite_rounded_slots_even_when_radii_zero() {
        let rect0 = Rect::new(16.0, 320.0, 280.0, 68.0);
        let rect1 = Rect::new(24.0, 340.0, 260.0, 48.0);
        let mut node = GpuClipNode::from_aabb(rect0.to_min_max_array());
        node.rounded_clip_0 = rect0.to_center_half();
        node.rounded_clip_1 = rect1.to_center_half();
        node.radii_0 = [0; 4];
        node.radii_1 = [0; 4];

        let affine = unbound_math::Affine2::translation(Vec2::new(0.0, -200.0));
        let transformed = transform_clip_node(node, &affine);
        assert_eq!(transformed.aabb_clip, [16.0, 120.0, 296.0, 188.0]);
        assert_eq!(
            transformed.rounded_clip_0,
            Rect::new(16.0, 120.0, 280.0, 68.0).to_center_half()
        );
        assert_eq!(
            transformed.rounded_clip_1,
            Rect::new(24.0, 140.0, 260.0, 48.0).to_center_half()
        );

        // 哨兵槽位保持无操作哨兵，不会被仿射变换污染。
        let sentinel_node = GpuClipNode::from_aabb(rect0.to_min_max_array());
        let transformed_sentinel = transform_clip_node(sentinel_node, &affine);
        assert_eq!(transformed_sentinel.rounded_clip_0, NOOP_ROUNDED_CLIP);
        assert_eq!(transformed_sentinel.rounded_clip_1, NOOP_ROUNDED_CLIP);
    }

    #[test]
    fn sharp_mode_under_scroll_keeps_clip_nodes_and_expander_content_visible() {
        let zero_modes = [
            CornerContext::new(CornerSettings {
                preset: CornerPreset::Sharp,
                radius_scale: CornerRadiusScale::Standard,
                ..CornerSettings::default()
            }),
            CornerContext::new(CornerSettings {
                radius_scale: CornerRadiusScale::None,
                ..CornerSettings::default()
            }),
        ];

        for corner in zero_modes {
            let mut collector = SceneCollector::new(1);
            collector.set_corner_context(corner);

            // 视口 y = 100..700，向下滚动 240px。
            let viewport = Rect::new(0.0, 100.0, 800.0, 600.0);
            collector.push_scroll_clip(
                GpuClipNode::from_aabb(viewport.to_min_max_array()),
                viewport,
            );
            let mut scroll_tf = GpuTransform::IDENTITY;
            scroll_tf.translation = [0.0, -240.0];
            collector.push_transform(scroll_tf);

            // 1. 模拟滚动容器中的折叠设置卡（SettingsExpander 外框与展开体嵌套裁剪）。
            let expander_rect = Rect::new(24.0, 400.0, 600.0, 220.0);
            let card_clip_idx = collector.push_clip_with_kind(
                rounded_clip(expander_rect, 4.0),
                expander_rect,
                ClipKind::Layout,
            );
            let card_clip = collector.clips[card_clip_idx as usize];
            assert_eq!(card_clip.aabb_clip, [24.0, 160.0, 624.0, 380.0]);
            assert_eq!(card_clip.radii_0, [0; 4]);
            assert_eq!(card_clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(card_clip.rounded_clip_1, NOOP_ROUNDED_CLIP);

            let body_rect = Rect::new(24.0, 468.0, 600.0, 152.0);
            let body_clip_idx = collector.push_clip_with_kind(
                rounded_clip(body_rect, 3.0),
                body_rect,
                ClipKind::Layout,
            );
            let body_clip = collector.clips[body_clip_idx as usize];
            assert_eq!(body_clip.aabb_clip, [24.0, 228.0, 624.0, 380.0]);
            assert_eq!(body_clip.radii_0, [0; 4]);
            assert_eq!(body_clip.radii_1, [0; 4]);
            assert_eq!(body_clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(body_clip.rounded_clip_1, NOOP_ROUNDED_CLIP);

            // 内部内容图元位于展开体内，经滚动变换后落在 body_clip.aabb_clip 内，且无残留未平移圆角矩形。
            let mut inner_out = WidgetOutput::default();
            inner_out.primitives.push(GpuPrimitiveInstance {
                clip_idx: CLIP_NONE,
                local_pos: [40.0, 480.0],
                size: [200.0, 24.0],
                ..Default::default()
            });
            collector.push(501, inner_out);
            let inner_prim = collector.span(501).expect("expander inner primitive")[0];
            assert_eq!(inner_prim.clip_idx, body_clip_idx);
            let scrolled_y = inner_prim.local_pos[1] + scroll_tf.translation[1];
            assert!(scrolled_y >= body_clip.aabb_clip[1] && scrolled_y < body_clip.aabb_clip[3]);

            collector.pop_clip();
            collector.pop_clip();

            // 2. 控件局部裁剪（SceneCollector::push）在直角 + 滚动下同步重置哨兵并平移 AABB。
            let local_rect = Rect::new(32.0, 500.0, 300.0, 80.0);
            let mut local_out = WidgetOutput::default();
            let local_idx = local_out.push_clip(rounded_clip(local_rect, 8.0));
            local_out.primitives.push(GpuPrimitiveInstance {
                clip_idx: local_idx,
                local_pos: [40.0, 510.0],
                size: [120.0, 30.0],
                ..Default::default()
            });
            collector.push(502, local_out);
            let pushed_local_clip =
                collector.clips[collector.span(502).expect("local clip prim")[0].clip_idx as usize];
            assert_eq!(pushed_local_clip.aabb_clip, [32.0, 260.0, 332.0, 340.0]);
            assert_eq!(pushed_local_clip.radii_0, [0; 4]);
            assert_eq!(pushed_local_clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(pushed_local_clip.rounded_clip_1, NOOP_ROUNDED_CLIP);

            // 3. Overlay delta 平移路径：常规圆角裁剪归零为哨兵；豁免零半径有限槽位同步施加 delta 平移。
            let overlay_bounds = Rect::new(40.0, 520.0, 220.0, 120.0);
            let mut overlay = OverlaySurface::popover(601, overlay_bounds);
            let sharp_overlay_clip = rounded_clip(overlay_bounds, 8.0);
            let mut exempt_finite_clip = GpuClipNode::from_aabb(overlay_bounds.to_min_max_array());
            exempt_finite_clip.rounded_clip_0 = overlay_bounds.to_center_half();
            exempt_finite_clip.rounded_clip_1 =
                Rect::new(48.0, 528.0, 200.0, 100.0).to_center_half();
            exempt_finite_clip.set_corner_exempt(true);
            overlay.clips.push(sharp_overlay_clip);
            overlay.clips.push(exempt_finite_clip);
            overlay.primitives.push(GpuPrimitiveInstance {
                clip_idx: 0,
                ..Default::default()
            });
            overlay.primitives.push(GpuPrimitiveInstance {
                clip_idx: 1,
                ..Default::default()
            });
            let clips_before_overlay = collector.clips.len();
            let mut host_out = WidgetOutput::default();
            host_out.overlays.push(overlay);
            collector.push(503, host_out);

            let resolved_sharp_overlay = collector.clips[clips_before_overlay];
            assert_eq!(
                resolved_sharp_overlay.aabb_clip,
                [40.0, 280.0, 260.0, 400.0]
            );
            assert_eq!(resolved_sharp_overlay.radii_0, [0; 4]);
            assert_eq!(resolved_sharp_overlay.rounded_clip_0, NOOP_ROUNDED_CLIP);

            let resolved_exempt_overlay = collector.clips[clips_before_overlay + 1];
            assert_eq!(
                resolved_exempt_overlay.aabb_clip,
                [40.0, 280.0, 260.0, 400.0]
            );
            assert_eq!(
                resolved_exempt_overlay.rounded_clip_0,
                Rect::new(40.0, 280.0, 220.0, 120.0).to_center_half()
            );
            assert_eq!(
                resolved_exempt_overlay.rounded_clip_1,
                Rect::new(48.0, 288.0, 200.0, 100.0).to_center_half()
            );

            collector.pop_transform();
            collector.pop_clip();
        }
    }

    #[test]
    fn apply_corner_to_clip_normalizes_preexisting_zero_radii_finite_slots() {
        let finite_0 = [100.0, 120.0, 80.0, 40.0];
        let finite_1 = [110.0, 130.0, 60.0, 30.0];

        // 常规（非豁免）节点即使原本 radii_0/radii_1 就为 0，有限槽位也必须归一为哨兵。
        for preset in [CornerPreset::CssRound, CornerPreset::Sharp] {
            let corner = CornerContext::new(CornerSettings {
                preset,
                radius_scale: CornerRadiusScale::Standard,
                ..CornerSettings::default()
            });
            let mut clip = GpuClipNode::from_aabb([20.0, 80.0, 180.0, 160.0]);
            clip.rounded_clip_0 = finite_0;
            clip.rounded_clip_1 = finite_1;
            clip.radii_0 = [0; 4];
            clip.radii_1 = [0; 4];
            apply_corner_to_clip(&mut clip, corner);
            assert_eq!(clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(clip.rounded_clip_1, NOOP_ROUNDED_CLIP);
        }

        // 显式豁免节点保持原样不被归一化。
        let mut exempt = GpuClipNode::from_aabb([20.0, 80.0, 180.0, 160.0]).with_corner_exempt();
        exempt.rounded_clip_0 = finite_0;
        exempt.rounded_clip_1 = finite_1;
        apply_corner_to_clip(
            &mut exempt,
            CornerContext::new(CornerSettings {
                preset: CornerPreset::Sharp,
                ..CornerSettings::default()
            }),
        );
        assert_eq!(exempt.rounded_clip_0, finite_0);
        assert_eq!(exempt.rounded_clip_1, finite_1);
    }

    #[test]
    fn push_backdrop_applies_transform_clip_intersection_and_opacity() {
        let mut collector = SceneCollector::new(1);
        let clip_bounds = Rect::new(50.0, 100.0, 200.0, 150.0);
        collector.push_clip(
            GpuClipNode::from_aabb(clip_bounds.to_min_max_array()),
            clip_bounds,
        );
        let mut tf = GpuTransform::IDENTITY;
        tf.translation = [10.0, -20.0];
        collector.push_transform(tf);
        collector.push_opacity(0.5);
        collector.push_opacity(0.8);

        let mut req =
            BackdropRequest::new(101, Rect::new(30.0, 100.0, 180.0, 100.0), 24.0).expect("valid");
        req.opacity = 0.5;
        collector.push_backdrop(req);

        assert_eq!(collector.backdrops.len(), 1);
        let pushed = collector.backdrops[0];
        // 平移后为 (40..220, 80..180)，与裁剪区 (50..250, 100..250) 求交得 (50..220, 100..180)。
        assert_eq!(pushed.rect, Rect::new(50.0, 100.0, 170.0, 80.0));
        // 原始不透明度 0.5 乘以嵌套累积透明度 (0.5 * 0.8 = 0.4) 得 0.2。
        assert!((pushed.opacity - 0.2).abs() < 1e-5);

        collector.pop_opacity();
        collector.pop_opacity();
        collector.pop_transform();
        collector.pop_clip();
    }

    #[test]
    fn push_backdrop_skips_when_clipped_empty_or_touching_edge() {
        let mut collector = SceneCollector::new(1);
        let clip_bounds = Rect::new(50.0, 100.0, 200.0, 150.0);
        collector.push_clip(
            GpuClipNode::from_aabb(clip_bounds.to_min_max_array()),
            clip_bounds,
        );
        let mut tf = GpuTransform::IDENTITY;
        tf.translation = [0.0, -60.0];
        collector.push_transform(tf);

        // 平移后 y 为 40..90，与裁剪区 y=100..250 完全分离，应跳过提交。
        let disjoint =
            BackdropRequest::new(201, Rect::new(60.0, 100.0, 100.0, 50.0), 20.0).expect("valid");
        collector.push_backdrop(disjoint);

        // 平移后 y 为 40..100，仅与裁剪区顶边相触（交集高度为 0），应跳过提交。
        let touching =
            BackdropRequest::new(202, Rect::new(60.0, 100.0, 100.0, 60.0), 20.0).expect("valid");
        collector.push_backdrop(touching);

        assert!(collector.backdrops.is_empty());

        collector.pop_transform();
        collector.pop_clip();
    }

    #[test]
    fn push_surface_chrome_backdrop_avoids_double_transform_and_syncs_clip_opacity() {
        let mut collector = SceneCollector::new(1);
        let clip_bounds = Rect::new(100.0, 100.0, 200.0, 120.0);
        collector.push_clip(
            GpuClipNode::from_aabb(clip_bounds.to_min_max_array()),
            clip_bounds,
        );
        let mut tf = GpuTransform::IDENTITY;
        tf.translation = [0.0, -12.0];
        collector.push_transform(tf);
        collector.push_opacity(0.6);

        let mut out = WidgetOutput::default();
        out.surfaces.push(SurfaceChrome::overlay(
            Rect::new(100.0, 100.0, 160.0, 100.0),
            900,
        ));
        collector.push(301, out);

        assert_eq!(collector.backdrops.len(), 1);
        let pushed = collector.backdrops[0];
        // 仅平移一次得 (100..260, 88..188)，与裁剪区 (100..300, 100..220) 求交得 (100..260, 100..188)。
        assert_eq!(pushed.rect, Rect::new(100.0, 100.0, 160.0, 88.0));
        assert!((pushed.opacity - 0.6).abs() < 1e-5);

        collector.pop_opacity();
        collector.pop_transform();
        collector.pop_clip();
    }

    #[test]
    fn push_overlay_surface_backdrop_applies_offset_bounds_clip_opacity_and_skips_empty() {
        let mut collector = SceneCollector::new(1);
        // 祖先窄裁剪区用于验证 ADR-0060 浮层背板逃逸祖先裁剪，仅受自身 `overlay.bounds` 约束。
        let tiny_ancestor_clip = Rect::new(0.0, 0.0, 20.0, 20.0);
        collector.push_clip(
            GpuClipNode::from_aabb(tiny_ancestor_clip.to_min_max_array()),
            tiny_ancestor_clip,
        );
        let mut tf = GpuTransform::IDENTITY;
        tf.translation = [15.0, -12.0];
        collector.push_transform(tf);
        collector.push_opacity(0.25);

        // 1. 部分相交场景：背板超出 `overlay.bounds` 顶边，应用偏移后与平移后的 `overlay.bounds` 求交并乘算透明度。
        let overlay_bounds = Rect::new(100.0, 100.0, 160.0, 100.0);
        let oversized_backdrop_rect = Rect::new(100.0, 80.0, 160.0, 100.0);
        let mut backdrop = BackdropRequest::new(401, oversized_backdrop_rect, 24.0).expect("valid");
        backdrop.opacity = 0.8;
        let overlay = OverlaySurface::popover(401, overlay_bounds).with_backdrop(backdrop);
        let mut host = WidgetOutput::default();
        host.overlays.push(overlay);
        collector.push(400, host);

        assert_eq!(collector.backdrops.len(), 1);
        let pushed = collector.backdrops[0];
        // 平移后 overlay.bounds 为 (115..275, 88..188)，backdrop 为 (115..275, 68..168)，求交得 (115..275, 88..168)。
        assert_eq!(pushed.rect, Rect::new(115.0, 88.0, 160.0, 80.0));
        // 原始不透明度 0.8 乘以作用域透明度 0.25 得 0.2。
        assert!((pushed.opacity - 0.2).abs() < 1e-5);
        assert_eq!(
            pushed.z,
            collector
                .allocated_overlay_z(401)
                .expect("allocated overlay z")
        );

        // 2. 裁空边界场景：背板完全落在 `overlay.bounds` 之外且 `clip_to_bounds = true`，应跳过提交。
        let outside_backdrop =
            BackdropRequest::new(402, Rect::new(100.0, 20.0, 160.0, 60.0), 24.0).expect("valid");
        let outside_overlay =
            OverlaySurface::popover(402, overlay_bounds).with_backdrop(outside_backdrop);
        let mut host_empty = WidgetOutput::default();
        host_empty.overlays.push(outside_overlay);
        collector.push(403, host_empty);
        assert_eq!(collector.backdrops.len(), 1);

        // 3. 零不透明度边界场景：透明度钳制为 0.0。
        collector.push_opacity(0.0);
        let zero_backdrop = BackdropRequest::new(404, overlay_bounds, 24.0).expect("valid");
        let zero_overlay =
            OverlaySurface::popover(404, overlay_bounds).with_backdrop(zero_backdrop);
        let mut host_zero = WidgetOutput::default();
        host_zero.overlays.push(zero_overlay);
        collector.push(405, host_zero);
        assert_eq!(collector.backdrops.len(), 2);
        assert_eq!(collector.backdrops[1].opacity, 0.0);

        collector.pop_opacity();
        collector.pop_opacity();
        collector.pop_transform();
        collector.pop_clip();
    }

    #[test]
    fn visual_clip_and_transform_sync_backdrop_without_drifting_hit_region() {
        let mut collector = SceneCollector::new(1);
        let panel_rect = Rect::new(80.0, 120.0, 200.0, 160.0);
        let shadow_clip = Rect::new(48.0, 120.0, 264.0, 192.0);
        collector.push_visual_clip(
            GpuClipNode::from_aabb(shadow_clip.to_min_max_array()),
            shadow_clip,
        );
        collector.push_visual_transform(GpuTransform::from_affine(
            unbound_math::Affine2::translation(Vec2::new(0.0, -12.0)),
        ));
        collector.push_opacity(0.5);

        // 内部嵌套常规容器裁剪（模拟 Select / 溢出菜单的 `NodeFlags::CLIP`）：
        // 视觉裁剪随平移与锚点边求交，而命中裁剪保持终态落位矩形不变。
        collector.push_clip(
            GpuClipNode::from_aabb(panel_rect.to_min_max_array()),
            panel_rect,
        );
        let item_rect = Rect::new(80.0, 240.0, 200.0, 40.0);
        let out = WidgetOutput {
            hit: Some(HitRegion::new(501, 2, 100, item_rect)),
            ..Default::default()
        };
        collector.push(501, out);
        let backdrop = BackdropRequest::new(500, panel_rect, 24.0).expect("valid backdrop");
        collector.push_backdrop(backdrop);

        collector.pop_clip();
        collector.pop_opacity();
        collector.pop_transform();
        collector.pop_clip();

        assert_eq!(collector.regions.len(), 1);
        assert_eq!(collector.regions[0].bounds, item_rect);
        assert_eq!(collector.backdrops.len(), 1);
        // 背板向上平移 12dp 并与顶边 y=120 求交，高度收缩 12dp 且透明度减半。
        assert_eq!(
            collector.backdrops[0].rect,
            Rect::new(80.0, 120.0, 200.0, 148.0)
        );
        assert!((collector.backdrops[0].opacity - 0.5).abs() < 1e-5);
    }

    #[test]
    fn enforce_backdrop_tier_budget_downgrades_overflow_high_surfaces_to_solid() {
        let mut collector = SceneCollector::new(1);
        collector.set_surface_context(SurfaceContext {
            theme: unbound_theme::ThemeKind::Light,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });

        // 故意乱序推入 6 个不同 z 的亚克力表面（含 Panel 与 Overlay），验证按升序保留最低 4 层、降级更高 2 层。
        let specs = [
            (
                60u64,
                SurfaceRole::Overlay,
                1600u16,
                Rect::new(60.0, 60.0, 220.0, 140.0),
                12.0_f32,
            ),
            (
                10u64,
                SurfaceRole::Panel,
                100u16,
                Rect::new(10.0, 10.0, 200.0, 120.0),
                8.0_f32,
            ),
            (
                50u64,
                SurfaceRole::Overlay,
                1400u16,
                Rect::new(50.0, 50.0, 210.0, 130.0),
                10.0_f32,
            ),
            (
                20u64,
                SurfaceRole::Panel,
                200u16,
                Rect::new(20.0, 20.0, 200.0, 120.0),
                8.0_f32,
            ),
            (
                40u64,
                SurfaceRole::Overlay,
                1200u16,
                Rect::new(40.0, 40.0, 200.0, 120.0),
                8.0_f32,
            ),
            (
                30u64,
                SurfaceRole::Overlay,
                300u16,
                Rect::new(30.0, 30.0, 200.0, 120.0),
                8.0_f32,
            ),
        ];
        for (node, role, z, rect, radius) in specs {
            let chrome = SurfaceChrome::new(role, rect, z)
                .with_node(node)
                .with_radius(radius)
                .with_border_width(2.0);
            collector.push(node, WidgetOutput::default().with_surface(chrome));
        }

        // 记录降级前的圆角与描边编码，校验降级为 Solid 后几何、圆角与描边 100% 保留。
        let before_50 = collector.primitives[collector.node_spans[&50u64].0 as usize];
        let before_60 = collector.primitives[collector.node_spans[&60u64].0 as usize];
        assert_ne!(before_50.corner_radii, [0; 4]);
        assert_ne!(before_60.corner_radii, [0; 4]);
        assert_ne!(before_50.border_width, 0);
        assert_ne!(before_60.border_width, 0);

        let downgraded = collector.enforce_backdrop_tier_budget();
        assert_eq!(downgraded, 2);
        assert_eq!(collector.backdrops.len(), unbound_gpu::MAX_BACKDROP_TIERS);
        let mut kept_z: Vec<u16> = collector.backdrops.iter().map(|b| b.z).collect();
        kept_z.sort_unstable();
        assert_eq!(kept_z, vec![100, 200, 300, 1200]);

        // 超限高层（z = 1400, 1600）已降级为不透明 Solid，保留尺寸、圆角、描边与深度 z。
        for (node, expected_z, expected_rect, before_prim) in [
            (
                50u64,
                1400u16,
                Rect::new(50.0, 50.0, 210.0, 130.0),
                before_50,
            ),
            (
                60u64,
                1600u16,
                Rect::new(60.0, 60.0, 220.0, 140.0),
                before_60,
            ),
        ] {
            let (s, e) = collector.node_spans[&node];
            let base = collector.primitives[s as usize];
            assert_eq!(base.depth_u16(), expected_z);
            assert_eq!(
                base.fill_token_or_uv,
                u32::from(Token::ACRYLIC_FALLBACK.raw())
            );
            assert!((base.opacity() - 1.0).abs() < 1e-3);
            assert_eq!(
                base.local_pos,
                [expected_rect.origin.x, expected_rect.origin.y]
            );
            assert_eq!(base.size, [expected_rect.size.x, expected_rect.size.y]);
            assert_eq!(base.corner_radii, before_prim.corner_radii);
            assert_eq!(base.border_width, before_prim.border_width);
            assert_eq!(base.border_token_or_tex, before_prim.border_token_or_tex);
            // 降级为 Solid 后顶部 1px 亚克力高光条透明度归零。
            if e - s > 1 {
                assert_eq!(collector.primitives[s as usize + 1].opacity(), 0.0);
            }
            let audit = collector
                .overlay_surface_audits
                .iter()
                .find(|a| a.node == node)
                .expect("overlay audit record");
            assert!((audit.resolved_fill_opacity - 1.0).abs() < 1e-3);
        }

        // 未超限低层（z = 1200）保持原亚克力前景透明度不变。
        let (s40, _) = collector.node_spans[&40u64];
        let base40 = collector.primitives[s40 as usize];
        assert_eq!(
            base40.fill_token_or_uv,
            u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
        );
        assert!(base40.opacity() < 0.5);

        // 幂等性：再次调用必须返回 0。
        assert_eq!(collector.enforce_backdrop_tier_budget(), 0);
    }

    #[test]
    fn enforce_backdrop_tier_budget_is_noop_when_distinct_tiers_within_limit() {
        let mut collector = SceneCollector::new(1);
        collector.set_surface_context(SurfaceContext::default().with_supports_backdrop(true));
        // 6 个表面共享 4 个去重 split_z：不应发生任何降级。
        for (idx, z) in [100u16, 100, 200, 300, 1200, 1200].into_iter().enumerate() {
            let node = 100 + idx as u64;
            let chrome = SurfaceChrome::overlay(Rect::new(idx as f32 * 40.0, 20.0, 120.0, 80.0), z)
                .with_node(node);
            collector.push(node, WidgetOutput::default().with_surface(chrome));
        }
        assert_eq!(collector.enforce_backdrop_tier_budget(), 0);
        assert_eq!(collector.backdrops.len(), 6);
    }

    #[test]
    fn scene_collector_with_opaque_surface_supports_nesting_and_stamps_all_paths() {
        let mut collector = SceneCollector::new(1);
        let flag_bit = unbound_gpu::data::PrimFlags::OPAQUE_SURFACE.bits();
        let has_opaque_flag = |prim: &GpuPrimitiveInstance| {
            (((prim.prim_type_and_flags >> 16) as u16) & flag_bit) != 0
        };

        // 1. 作用域外不置位。
        assert!(!collector.in_opaque_surface_scope());
        let mut out_outside = WidgetOutput::default();
        out_outside.primitives.push(primitive::surface(
            Rect::new(0.0, 0.0, 80.0, 32.0),
            4.0,
            Token::SURFACE,
            10,
        ));
        collector.push(10, out_outside);

        // 2. 嵌套作用域内 push / append_scene / overlay / canvas 均置位 OPAQUE_SURFACE。
        collector.with_opaque_surface(|c| {
            assert!(c.in_opaque_surface_scope());
            let mut outer = WidgetOutput::default();
            outer.primitives.push(primitive::surface(
                Rect::new(0.0, 40.0, 80.0, 32.0),
                4.0,
                Token::CARD_BG,
                11,
            ));
            c.push(11, outer);

            c.with_opaque_surface(|inner| {
                assert!(inner.in_opaque_surface_scope());
                let appended = [primitive::surface(
                    Rect::new(0.0, 80.0, 80.0, 32.0),
                    4.0,
                    Token::CONTROL_FILL,
                    12,
                )];
                inner.append_scene(&appended, &[GpuTransform::IDENTITY], &[], &[]);

                let mut canvas_out = WidgetOutput::default().with_pass_layer(PassLayer::Canvas);
                canvas_out.primitives.push(primitive::surface(
                    Rect::new(0.0, 120.0, 80.0, 32.0),
                    4.0,
                    Token::SURFACE,
                    13,
                ));
                inner.push(13, canvas_out);

                let mut ov = OverlaySurface::menu(99, Rect::new(10.0, 10.0, 60.0, 40.0));
                ov.primitives.push(primitive::surface(
                    Rect::new(10.0, 10.0, 60.0, 40.0),
                    4.0,
                    Token::SURFACE_RAISED,
                    14,
                ));
                let mut host = WidgetOutput::default();
                host.overlays.push(ov);
                inner.push(14, host);
            });

            // 内层退出后外层仍处于作用域内。
            assert!(c.in_opaque_surface_scope());
            let mut after_inner = WidgetOutput::default();
            after_inner.primitives.push(primitive::surface(
                Rect::new(0.0, 160.0, 80.0, 32.0),
                4.0,
                Token::SURFACE,
                15,
            ));
            c.push(15, after_inner);
        });

        // 3. 外层退出后准确恢复。
        assert!(!collector.in_opaque_surface_scope());
        let mut after_outer = WidgetOutput::default();
        after_outer.primitives.push(primitive::surface(
            Rect::new(0.0, 200.0, 80.0, 32.0),
            4.0,
            Token::SURFACE,
            16,
        ));
        collector.push(16, after_outer);

        assert!(!has_opaque_flag(&collector.primitives[0])); // 作用域外
        assert!(has_opaque_flag(&collector.primitives[1])); // 外层 push
        assert!(has_opaque_flag(&collector.primitives[2])); // 内层 append_scene
        assert!(has_opaque_flag(&collector.primitives[3])); // 内层 overlay
        assert!(has_opaque_flag(&collector.primitives[4])); // 内层退出后外层 push
        assert!(!has_opaque_flag(&collector.primitives[5])); // 外层退出后 push
        assert_eq!(collector.canvas_primitives.len(), 1);
        assert!(has_opaque_flag(&collector.canvas_primitives[0])); // 内层 canvas
    }

    #[test]
    fn scene_collector_with_opaque_surface_restores_depth_on_panic() {
        let mut collector = SceneCollector::new(1);
        let flag_bit = unbound_gpu::data::PrimFlags::OPAQUE_SURFACE.bits();
        let has_opaque_flag = |prim: &GpuPrimitiveInstance| {
            (((prim.prim_type_and_flags >> 16) as u16) & flag_bit) != 0
        };

        let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            collector.with_opaque_surface(|c| {
                assert!(c.in_opaque_surface_scope());
                let mut inside = WidgetOutput::default();
                inside.primitives.push(primitive::surface(
                    Rect::new(0.0, 0.0, 40.0, 20.0),
                    0.0,
                    Token::SURFACE,
                    10,
                ));
                c.push(10, inside);
                panic!("simulated failure inside SceneCollector opaque surface scope");
            });
        }));
        assert!(panic_res.is_err());
        assert!(!collector.in_opaque_surface_scope());

        let mut after = WidgetOutput::default();
        after.primitives.push(primitive::surface(
            Rect::new(0.0, 24.0, 40.0, 20.0),
            0.0,
            Token::SURFACE,
            11,
        ));
        collector.push(11, after);

        assert!(has_opaque_flag(&collector.primitives[0]));
        assert!(!has_opaque_flag(&collector.primitives[1]));
    }
}
