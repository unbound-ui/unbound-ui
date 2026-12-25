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
pub mod control_behavior;
pub mod dag_table;
pub mod diff;
pub mod dock_shell;
pub mod docking_overlay;
pub mod drag_hud;
pub mod draw_list;
pub mod ergonomics;
pub mod floating_panel_frame;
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
pub mod progress_telemetry;
pub mod recent_asset_card;
pub mod reorder;
pub mod scene_collector;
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
pub mod status_bar;
pub mod style_patch;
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

pub use control_behavior::{
    ActivationKey, ControlBehavior, ControlBehaviorOutcome, ControlPointerInput, KeyTransition,
};
pub use recent_asset_card::{
    RECENT_ASSET_CARD_BADGE_HEIGHT, RECENT_ASSET_CARD_DEFAULT_HEIGHT,
    RECENT_ASSET_CARD_DEFAULT_WIDTH, RECENT_ASSET_CARD_PADDING, RECENT_ASSET_CARD_RADIUS,
    RECENT_ASSET_CARD_REMOVE_INSET, RECENT_ASSET_CARD_REMOVE_SIZE, RECENT_ASSET_CARD_THUMB_HEIGHT,
    RECENT_ASSET_CARD_THUMB_RADIUS, RECENT_ASSET_STRIP_DEFAULT_GAP,
    RECENT_ASSET_STRIP_DEFAULT_HEIGHT, RecentAssetCardDesc, RecentAssetCardLayout,
    RecentAssetCardState, RecentAssetCardWidget, RecentAssetStatus, ThumbnailCardDesc,
    ThumbnailCardWidget, compute_recent_asset_card_layout,
    compute_recent_asset_strip_content_width, emit_recent_asset_card,
    emit_recent_asset_card_with_shaper, recent_asset_card_remove_node,
    recent_asset_strip_item_node,
};
pub use status_bar::{
    ResponsiveStatusBarDesc, STATUS_BAR_DEFAULT_HEIGHT, STATUS_BAR_POPOVER_GAP,
    STATUS_BAR_POPOVER_MIN_WIDTH, STATUS_BAR_POPOVER_PADDING, STATUS_BAR_POPOVER_ROW_HEIGHT,
    StatusBarAlign, StatusBarEvent, StatusBarItem, StatusBarLayout, StatusBarPriority,
    StatusBarSlot, StatusBarState, StatusBarTone, compute_status_bar_layout,
    emit_responsive_status_bar, emit_responsive_status_bar_overflow_popover, status_bar_item_node,
    status_bar_overflow_button_node, status_bar_overflow_popover_node, status_bar_root_node,
};

pub use style_patch::{
    StylePatch, WidgetStyleDefaults, WidgetStyleKind, resolve_four_level_f32,
    resolve_four_level_token, resolve_patch_with_defaults,
};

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
pub use progress_telemetry::{
    ETA_UNAVAILABLE, ProgressTelemetry, ProgressTelemetrySnapshot, ProgressUnit, format_count,
    format_duration_compact, format_eta, format_rate, format_rate_for_locale,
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
    TabActionsFlyoutState, TabActionsFlyoutWidget, TabActionsTopAction, TabFlyoutKeyActivation,
    TabFlyoutRow, TabFlyoutRowKind, TabFlyoutSection, collect_recently_closed_entries,
    flyout_search_box_desc, format_recently_closed_subtitle, format_relative_closed_time,
    resolve_tab_actions_flyout_item_close_index, resolve_tab_actions_flyout_section_node,
    resolve_tab_search_shortcut_label, tab_actions_flyout_action_node,
    tab_actions_flyout_item_close_node, tab_actions_flyout_item_node,
    tab_actions_flyout_overlay_node, tab_actions_flyout_scroll_node,
    tab_actions_flyout_search_node, tab_actions_flyout_section_node,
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
    TITLE_BAR_OVERFLOW_ROW_PADDING_X, TITLE_BAR_SUBMENU_GAP, TitleBarActionContextCommand,
    TitleBarActionItem, TitleBarActionKind, TitleBarActionsConfig, TitleBarActionsLabels,
    TitleBarActionsState, TitleBarActionsStripLayout, TitleBarOverflowPopoverLayout,
    TitleBarOverflowRowLayout, TitleBarOverflowSubmenu, TitleBarUpdatePopoverModel,
    TitleBarUpdateState, build_title_bar_action_context_menu, build_title_bar_update_popover_model,
    compute_title_bar_actions_strip_layout, compute_title_bar_overflow_popover_layout,
    compute_title_bar_submenu_rect, cycle_theme_preference_three_state, language_dropdown_height,
    language_dropdown_items, normalize_theme_preference_three_state, theme_preference_icon,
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
    vertical_tab_header_action_node, vertical_tab_list_node, vertical_tab_pin_toggle_node,
    vertical_tab_resize_edge_node, vertical_tab_scroll_area_node,
};
pub use workspace_chrome::{
    COLOR_GROUP_EDITOR_POPOVER_HEIGHT, COLOR_GROUP_EDITOR_POPOVER_WIDTH, ChromeCollapseConfig,
    ChromeCollapseInput, ChromeCollapsePhase, ChromeCollapseState, ColorGroupEditorAction,
    ColorGroupEditorPopoverGeometry, ColorGroupEditorPopoverWidget, ColorGroupHeaderLayout,
    DEFAULT_CHROME_COLLAPSE_DWELL_MS, DEFAULT_CHROME_COLLAPSE_FADE_MS,
    DEFAULT_CHROME_EDGE_TRIGGER_DP, DEFAULT_CHROME_SLIDE_IN_MS, FusedTitleBarLayout,
    NestedFrameMetrics, TitleBarInlineSlotSpec, WORKSPACE_ADD_BUTTON_WIDTH,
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
    WORKSPACE_Z_WINDOW_CONTENT_OVERLAY_OFFSET, WorkspaceContentOverlayScrim,
    WorkspaceDockingPreviewMotionState, WorkspaceDockingPreviewSpec, WorkspaceDockingPreviewWidget,
    WorkspaceGroupMergePreview, WorkspacePaneFrameWidget, WorkspaceTabColorGroupTag,
    WorkspaceTabStripHit, WorkspaceTabStripLayout, WorkspaceTabStripWidget, WorkspaceTabVisualItem,
    WorkspaceZLayer, compute_fused_title_bar_layout,
    compute_fused_title_bar_layout_with_inline_slot, format_unnamed_nested_title,
    resolve_title_bar_inline_slot, workspace_color_group_add_node,
    workspace_color_group_contrast_fg, workspace_color_group_edit_node,
    workspace_color_group_editor_close_group_node, workspace_color_group_editor_delete_group_node,
    workspace_color_group_editor_input_node, workspace_color_group_editor_move_to_new_window_node,
    workspace_color_group_editor_new_tab_node, workspace_color_group_editor_overlay_node,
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
        live_motion,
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

use unbound_input::{FocusNode, FocusScope, FocusVisualPolicy, Router};
use unbound_math::Rect;
use unbound_text::GlyphQuad;

pub use scene_collector::{
    ContainerCornerGuard, ContainerCornerScope, LayerTierOverflowRecord, OverlaySurface,
    OverlaySurfaceAuditRecord, RedactionConfig, RedactionMode, SceneCollector, WidgetHarness,
    WidgetOutput, build_focus_adorner_primitives, build_focus_adorner_primitives_from_theme,
    build_focus_adorner_primitives_with_metrics, intersect_clip_nodes, transform_clip_node,
};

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
    CheckBoxWithDescriptionDesc, CheckBoxWithDescriptionTone, emit_checkbox_with_description,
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
    ConflictResolution, DeviceFilter, ShortcutCommitOutcome, ShortcutDispatchOutcome,
    ShortcutManagerDesc, ShortcutManagerLabels, ShortcutManagerState, ShortcutScope,
    ShortcutScopeBinding, ShortcutScopeKind, ShortcutScopeStack, VIEWPORT_SHORTCUT_CONTEXT,
    emit_shortcut_manager, emit_shortcut_manager_with_shaper, shortcut_manager_conflict_btn_node,
    shortcut_manager_device_btn_node, shortcut_manager_reset_all_node, shortcut_manager_row_node,
    shortcut_manager_row_reset_node, shortcut_manager_search_node,
};
pub use task_hud::{
    DEFAULT_TASK_HISTORY_LIMIT, TaskAction, TaskActivityItem, TaskDedupPolicy, TaskFilter,
    TaskHudControlStates, TaskHudDesc, TaskHudDirtyHint, TaskHudEvent, TaskHudHitTarget,
    TaskHudMetrics, TaskHudPlacement, TaskHudState, TaskHudWidgetState, TaskId, TaskProgress,
    TaskStatus, TaskTransferStats, UpsertOutcome, decode_task_hud_hit, emit_task_hud,
    emit_task_hud_overlay, task_hud_cancel_key, task_hud_clear_key, task_hud_dismiss_key,
    task_hud_hide_key, task_hud_open_key, task_hud_retry_key, task_hud_toggle_key,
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
    ALERT_CLOSE_SIZE, ALERT_ICON_SIZE, ALERT_PADDING, ALERT_RADIUS, AlertDesc, Severity,
    alert_copy_node, emit_alert,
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
    COMMAND_EMPTY_STATE_HEIGHT, COMMAND_EMPTY_WITH_ACTIONS_HEIGHT, COMMAND_GROUP_HEADER_HEIGHT,
    COMMAND_INPUT, COMMAND_PALETTE_EMPTY_PRIMARY_ACTION_ID,
    COMMAND_PALETTE_EMPTY_SECONDARY_ACTION_ID, COMMAND_ROW, Command, CommandPaletteDesc,
    CommandPaletteDisplayRow, CommandPaletteState, CommandPaletteTokens, MatchKind,
    command_palette_empty_primary_node, command_palette_empty_secondary_node,
    emit_command_group_header, emit_command_palette, emit_command_palette_empty_state,
    emit_command_row, emit_command_row_at_rect, emit_command_row_at_rect_with_text_ctx,
    score_command,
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
pub use dock_shell::{
    DOCK_SHELL_DEFAULT_BOTTOM_SIZE, DOCK_SHELL_DEFAULT_SIDE_SIZE, DOCK_SHELL_MAX_VIEWPORT_RATIO,
    DOCK_SHELL_MIN_BOTTOM_SIZE, DOCK_SHELL_MIN_SIDE_SIZE, DOCK_SHELL_RESIZE_HANDLE_THICKNESS,
    DOCK_SHELL_UNDOCKED_DEFAULT_SIZE, DOCK_SHELL_WIDE_BREAKPOINT, DockShellConfig, DockShellDesc,
    DockShellFocusHandoff, DockShellFocusPolicy, DockShellLayout, DockShellMode, DockShellState,
    DockShellTransition, dock_shell_resize_handle_node, dock_shell_root_node,
    emit_dock_shell_chrome, plan_dock_shell_focus_handoff,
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
    AlignX, AlignY, FocusContract, PointerModifiers, TextCtx, UiWidget, WidgetEventHandling,
    WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome, WidgetTickOutcome,
};
pub use file_drop::{FileDropDesc, FileDropState, drop_point, emit_file_drop};
pub use floating_panel_frame::{
    DEFAULT_FLOATING_MARGIN, DEFAULT_FLOATING_PANEL_HEIGHT, DEFAULT_FLOATING_PANEL_WIDTH,
    DEFAULT_FLOATING_TWO_COLUMN_BREAKPOINT, FLOATING_PANEL_CLOSE_BUTTON_SIZE,
    FLOATING_PANEL_HEADER_HEIGHT, FLOATING_PANEL_RADIUS, FloatingOffset,
    FloatingPanelContentLayout, FloatingPanelEvent, FloatingPanelFrameDesc,
    FloatingPanelFrameState, FloatingPanelLayoutMode, FloatingPlacementConfig, SafeInsets,
    ViewportSize, clamp_floating_offset, emit_floating_panel_frame,
    floating_panel_close_button_node, floating_panel_drag_handle_node,
};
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
    input_dropdown_footer_action_node, input_dropdown_keyboard_node, input_dropdown_overlay_key,
    input_dropdown_row_node, input_dropdown_row_remove_node, input_dropdown_scroll_node,
    input_dropdown_shortcut_popover_key,
};
pub use layer_contract::{LayerDepth, LayerTier};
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
    FixedRowVirtualWindow, MountedKey, NESTED_HOVER_BRIDGE_TOLERANCE, NestedHoverPopoverState,
    OverlayAnchor, OverlayEntry, OverlayEscapeFilter, OverlayEscapeOutcome, OverlayGroupId,
    OverlayKind, OverlayLayerKind, OverlayMotionKind, OverlayPaddingPreset, OverlayStack,
    POPUP_GAP, PlacedPopup, Placement, PopupPlacement, ResolvedOverlayMotion,
    TOOLTIP_VIEWPORT_MARGIN, nested_hover_bridge_rect, place_adaptive_popup, place_combo_popup,
    place_tooltip_in_window,
};
pub use pagination::{
    PAGINATION_MAX_PAGE_SLOTS, PAGINATION_SLOT_GAP, PAGINATION_SLOT_PAD, PAGINATION_TOTAL_SLOTS,
    PaginationDesc, PaginationState, PaginationStyle, emit_pagination,
};
pub use panel_stack::{
    ChevronPlacement, ChevronVisibility, DragHandleVisibility, HeaderTrailingVisibility,
    PANEL_STACK_BODY_SKIP_EPSILON, PANEL_STACK_CARD_GAP, PANEL_STACK_CHEVRON_SIZE,
    PANEL_STACK_CORNER_RADIUS, PANEL_STACK_DEFAULT_FLEX_MIN_HEIGHT,
    PANEL_STACK_DEFAULT_FLEX_WEIGHT, PANEL_STACK_DRAG_HANDLE_SIZE, PANEL_STACK_HEADER_BALANCED,
    PANEL_STACK_HEADER_COMPACT, PANEL_STACK_HEADER_SPACIOUS, PANEL_STACK_ICON_SIZE,
    PANEL_STACK_MENU_COLLAPSE_ALL, PANEL_STACK_MENU_EXCLUSIVE, PANEL_STACK_MENU_EXPAND_ALL,
    PANEL_STACK_MENU_RESET_ORDER, PanelSizing, PanelStackDensity, PanelStackHeaderAction,
    PanelStackHeaderState, PanelStackHeaderWidget, PanelStackItem, PanelStackLabels,
    PanelStackMenuAction, PanelStackMenuContext, PanelStackPointerOutcome, PanelStackState,
    PanelStackTrailingChevronWidget, PanelStackVariant, build_panel_stack_context_menu,
    build_panel_stack_context_menu_footer, compute_chevron_opacity, emit_panel_stack_header,
    emit_panel_stack_trailing_chevron, is_panel_stack_dragging, parse_panel_reorder_command,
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
    ActivePropertyScrub, PropertyAxis, PropertyAxisRect, PropertyDesc, PropertyEditEvent,
    PropertyGridDesc, PropertyGridState, PropertyGridTokens, PropertyKind, PropertyRowLayout,
    PropertySection, PropertyValue, emit_property_grid, euler_deg_to_quat, property_axis_node,
    quat_to_euler_deg,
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
    AUTO_SCROLL_ANCHOR_RADIUS, AUTO_SCROLL_BASE_SPEED, AUTO_SCROLL_DEADZONE_RADIUS,
    AUTO_SCROLL_DRAG_THRESHOLD, AUTO_SCROLL_POWER_EXPONENT, AUTO_SCROLL_SAFETY_MAX_SPEED,
    AnchoredZoomStep, AutoScrollAxes, AutoScrollDirection,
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
    ColumnSkeletonHint, DEFAULT_LOADING_DELAY_MS, DEFAULT_LOADING_MIN_VISIBLE_MS,
    LOADING_ENTRANCE_OFFSET_Y, LoadingGateConfig, LoadingGatePhase, LoadingGateState,
    LoadingPlaceholder, LoadingRevealMode, LoadingTier, LoadingTierPolicy, LoadingVisualStrategy,
    SKELETON_ACTIVE_DUTY, SKELETON_DEFAULT_WAVE_SPAN_PX, SKELETON_PERIOD, SKELETON_SHIMMER,
    SKELETON_SHIMMER_BAND_PX, SKELETON_SHIMMER_EXPONENT, SkeletonBlockSpec, SkeletonColumnSpec,
    SkeletonContract, SkeletonDerivable, SkeletonDesc, SkeletonPreset, SkeletonState,
    SkeletonViewport,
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
    TAB_ADD_SPLIT_DIVIDER_W, TAB_ADD_WIDTH, TAB_CLOSE, TAB_CLOSE_HIT_SIZE, TAB_LIST_BUTTON_WIDTH,
    TAB_MAX_WIDTH, TAB_MIN_WIDTH, TAB_SCROLL_BUTTON_WIDTH, TAB_SHELL_CORNER_RADIUS,
    TAB_SHELL_ITEM_HEIGHT, TAB_SHELL_LEFT_INSET, TAB_SHELL_TOP_INSET, TAB_STRIP_HEIGHT,
    TAB_TEAR_OFF_THRESHOLD, TabDragSession, TabItem, TabViewEvent, TabViewStyle, TabWidthMode,
    TabsDesc, TabsKey, TabsState, TabsTokens, emit_tab, emit_tab_close, emit_tabs_add,
    emit_tabs_add_dropdown, emit_tabs_strip, emit_tabs_with_action_control_states,
    emit_tabs_with_control_states, emit_tabs_with_split_add_control_states, reduce_tabs_key,
    tab_add_dropdown_node, tab_add_node, tab_close_node, tab_item_node, tab_leading_action_node,
    tab_list_dropdown_node, tab_scroll_left_node, tab_scroll_right_node, tab_trailing_action_node,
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
    TreeContextMenuLabel, TreeHitClickOutcome, TreeIndentPolicy, TreeRevealOptions, TreeRow,
    TreeRowAction, TreeRowBadge, TreeRowIcon, TreeRowLabelSpan, TreeRowOptions,
    TreeRowRenderEffect, TreeRowStatusDot, TreeSelectionModifiers, TreeSkeletonRowLayout,
    TreeViewContextAction, TreeViewDensity, TreeViewDesc, TreeViewDropTarget, TreeViewEvent,
    TreeViewRow, TreeViewState, TreeViewTokens, build_tree_context_menu_items,
    default_tree_context_menu_label, emit_tree_background, emit_tree_background_with_hit,
    emit_tree_horizontal_scrollbar, emit_tree_row, emit_tree_row_divider, emit_tree_row_with_icon,
    emit_tree_row_with_options, emit_tree_scrollbar, emit_tree_skeleton_row, resolve_tree_row_hit,
    resolve_tree_trailing_action_hit, tree_chevron_points, tree_row_depth_badge_rect,
    tree_row_label_max_width, tree_row_label_x, tree_row_label_x_with_scroll,
    tree_row_trailing_icon_rect, tree_toggle_node, tree_trailing_action_node,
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
    CUSTOM_VIEWPORT_DEFAULT_Z, CUSTOM_VIEWPORT_RADIUS, CustomViewportDesc, HitTest, ViewportId,
    ViewportInputArbiter, ViewportOverlayRegion, ViewportPointerAction, ViewportPointerOutcome,
    ViewportWheelOutcome, clamp_render_scale, compute_viewport_physical_extent,
    emit_custom_viewport,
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
    CanvasViewportSpec, CanvasWorldKind, DividerPath, DividerTarget, InteractionPolicy,
    MAX_STAGE_PANES, STAGE_MAX_WEIGHT, STAGE_MIN_PANE_HEIGHT_DP, STAGE_MIN_PANE_WIDTH_DP,
    STAGE_MIN_WEIGHT, STAGE_NARROW_FOCUS_THRESHOLD_DP, STAGE_SIBLING_OVERLAP_TOLERANCE_PX,
    SolvedDivider, SolvedPaneRect, SolvedStageLayout, SolvedWipeOverlay, SplitChild, SplitNode,
    StageAxis, StageBand, StageLayout, StagePaneId, StagePreset, ViewportBackdropEffect,
    ViewportEffect, ViewportFilterMode, ViewportStage, ViewportTilingMode, WIPE_OVERLAY_DEFAULT_Z,
    WipeDragController, WipeDragStep, WipeOverlaySpec, compute_overview_red_box,
    paint_wipe_overlay,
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
pub use live_motion::{
    ALL_LIVE_MOTION_RENDERERS, LiveMotionClock, LiveMotionFallbackPalette, LiveMotionFrameSchedule,
    LiveMotionLayerCache, LiveMotionRenderContext, LiveMotionRenderer,
    build_live_motion_push_constants, resolve_live_motion_renderer,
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
/// Focus Adorner Pass 中统一渲染 Win11 双层高对比度焦点框（外层 2px [`unbound_theme::Token::FOCUS_RING`] +
/// 内层 1px [`unbound_theme::Token::FOCUS_RING_INNER`]），并自动执行布局裁剪逃逸、滚动视口裁剪、贴边轻推与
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

pub use tree_search_filter::{
    TreeFilterMode, TreeFilterSnapshot, TreeNodeMatch, TreeNodeMatchKind, TreeSearchFilter,
};

#[cfg(test)]
mod keyboard_semantics_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_input::{HitRegion, PointerConfig};
    use unbound_math::Vec2;

    /// 创建一个包含归属于 `node` 的正方形命中区域的路由器。
    fn router_with(node: u64) -> Router {
        let mut router = Router::new(PointerConfig::default());
        router.set_regions(vec![HitRegion::new(
            node,
            unbound_input::HitLayer::Flow,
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
        assert_eq!(std_spec.concentric_radii(), (4.5, 5.5));

        let comp_spec = FocusVisualSpec::composite(rect, 4.0);
        assert_eq!(comp_spec.margin.outset(), (7.0, 3.0));
        assert_eq!(comp_spec.concentric_radii(), (4.5, 5.5));

        let slider_spec = FocusVisualSpec::slider(rect, 4.0);
        assert_eq!(slider_spec.margin.outset(), (7.0, 0.0));
        assert_eq!(slider_spec.concentric_radii(), (3.0, 4.0));

        let sharp_spec = FocusVisualSpec::standard(rect, 0.0);
        assert_eq!(sharp_spec.concentric_radii(), (0.0, 0.0));
    }
}
