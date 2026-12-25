//! Chrome 风格可视化 UI 调试工具（DevTools）Direct-Rect 面板与画布高亮发射器。
//!
//! 本模块采用与 [`unbound_widgets::performance_monitor`] 一致的纯函数 Direct-Rect 发射架构：
//! * 不依赖 `UiWorld` 或 Taffy 布局节点，帧末可直接将产出的图元与热区合入 `SceneCollector`；
//! * 严格遵守零私有图集不变式，所有文本塑形均通过外部传入的 `shaper` 回调完成；
//! * 面板所有热区强制落入 [`DEBUG_LAYER`]（`255`）与 [`super::DEVTOOLS_KEY_BASE`] 命名空间，
//!   树区与详情区热区同时通过 [`HitRegion::with_clip`] 裁剪，并通过
//!   [`DevToolsPanelOutput::tree_primitive_range`] 与
//!   [`DevToolsPanelOutput::detail_primitive_range`] 暴露图元范围供宿主绑定 `GpuClipNode`；
//! * 画布高亮覆盖层绘制深度严格位于 `65_000..=65_199`，且零热区、零闪烁动画（ADR-0071）。

use core::ops::Range;

use unbound_anim::{LayoutItemSnapshot, LayoutTransitionAxis};
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuClipNode, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
    pack_rgba8,
};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{ClipRect, CursorKind, DEBUG_LAYER, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_widgets::layout_transition::{
    ReorderSuppressionSignal, WidgetLayoutTransitionSnapshot, to_container_local_rect,
};

use super::list_transitions::{
    apply_flip_rect_offset, event_entry_stable_key, style_group_stable_key, style_prop_stable_key,
};
use unbound_text::search::{SearchField, SearchMatcher};
use unbound_text::{GlyphQuad, SpanColor};
use unbound_theme::Token;

use unbound_widgets::badge::BadgeVariant;
use unbound_widgets::button::{ButtonTokens, ButtonVariant};
use unbound_widgets::ergonomics::{AlignX, AlignY, TextCtx};
use unbound_widgets::menu::{
    MENU_PANEL_PADDING, MenuDesc, MenuItem, MenuItemRenderRow, place_submenu_rect,
};
use unbound_widgets::primitive::{
    glyphs as emit_glyphs, glyphs_colored, instance, outlined, surface,
};
use unbound_widgets::scroll::{
    ScrollAxis, ScrollBarDesc, ScrollbarAxis, scrollbar_thumb_node, scrollbar_track_node,
};
use unbound_widgets::surface_chrome::SurfaceContext;
use unbound_widgets::{
    BadgeDesc, ButtonDesc, ControlState, IconDrawCommand, MenuState, PointerPhase, SPLIT_HANDLE,
    ScrollPersistence, ScrollableArea, SplitGripStyle, SplitterBarDesc, SplitterBarState,
    SplitterLineAlign, TabItem, TabStripAction, TabViewStyle, TabWidthMode, TabsDesc, TabsState,
    TabsTokens, TextEditState, TextInputDesc, TextInputVisual, ToggleButtonDesc, ToggleButtonState,
    TreeRowBadge, TreeRowIcon, TreeRowLabelSpan, TreeRowOptions, TreeRowStatusDot, TreeViewTokens,
    WidgetOutput, tree_row_label_x_with_scroll,
};

use super::console_emit::{
    console_sub_toolbar_height, emit_console_sub_toolbar, emit_console_workspace,
};
use super::frame_emit::{FramePanelLayout, compute_frame_shell_layout, emit_frame_panel};
use super::perf_emit::{PERF_SUB_TOOLBAR_HEIGHT, emit_perf_sub_toolbar, emit_perf_workspace};
use super::tree_bridge::{build_elements_tree_forest, elements_tree_desc};
use super::vram_emit::{VramPreviewBinding, compute_vram_panel_layout, emit_vram_panel};
use super::widget_adapter::{
    DevToolsFocusVisualEntry, DevToolsTreeRowSpec, DevToolsWidgetAdapter, FocusPayload,
    estimate_headless_text_width, measure_text_line, shape_text_line,
};
use super::{
    BoxModelMetrics, DEVTOOLS_MAX_SPLIT_RATIO, DEVTOOLS_MIN_BOTTOM_HEIGHT, DEVTOOLS_MIN_LEFT_WIDTH,
    DEVTOOLS_MIN_RIGHT_WIDTH, DEVTOOLS_MIN_SPLIT_RATIO, DEVTOOLS_RESIZE_KEYBOARD_STEP_PX,
    DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO, DevToolsContextMenuState, DevToolsDockSide,
    DevToolsEventFilter, DevToolsNodeItem, DevToolsPanel, DevToolsSelectableSpan,
    DevToolsSelectedDetail, DevToolsSnapshot, DevToolsSpanSection, DevToolsState, DevToolsStrings,
    DevToolsTab, DevToolsTextSelection, ExplodedZBand, PseudoStateKind, StylePropertyGroup,
    ancestor_chain_indices, devtools_breadcrumb_node_key, devtools_clear_overrides_key,
    devtools_close_button_key, devtools_console_scroll_key, devtools_context_menu_key,
    devtools_context_submenu_key, devtools_copy_screenshot_key, devtools_copy_source_key,
    devtools_copy_summary_key, devtools_detail_scroll_key, devtools_dock_menu_key,
    devtools_dock_option_key, devtools_dock_toggle_key, devtools_event_filter_key,
    devtools_event_jump_key, devtools_event_row_key, devtools_events_clear_key,
    devtools_events_pause_key, devtools_exploded_view_button_key, devtools_force_state_toggle_key,
    devtools_forced_pseudo_state_key, devtools_panel_add_button_key,
    devtools_panel_add_menu_item_key, devtools_panel_add_menu_key, devtools_panel_key,
    devtools_panel_tab_close_key, devtools_panel_tab_key, devtools_panel_tabs_strip_key,
    devtools_perf_scroll_key, devtools_pick_button_key, devtools_resize_handle_key,
    devtools_search_box_key, devtools_search_clear_key, devtools_search_next_key,
    devtools_search_prev_key, devtools_selectable_span_key, devtools_splitter_handle_key,
    devtools_style_filter_box_key, devtools_tab_key, devtools_target_window_button_key,
    devtools_target_window_item_key, devtools_target_window_menu_key,
    devtools_toggle_box_model_key, devtools_toggle_hit_regions_key,
    devtools_toggle_layout_bounds_key, devtools_toggle_violations_key, devtools_tree_row_key,
    devtools_tree_scroll_key, devtools_tree_toggle_key, devtools_violation_row_key,
};

/// 画布高亮覆盖层基准深度（位于 `LayerTier::TopMost` 最大值 `64_895` 之上，区间 `65_000..=65_199`）。
pub const DEVTOOLS_HIGHLIGHT_Z_BASE: u16 = 65_000;
/// 画布高亮覆盖层最大深度。
pub const DEVTOOLS_HIGHLIGHT_Z_MAX: u16 = 65_199;
/// DevTools 交互面板基准深度（位于高亮覆盖层之上，区间 `65_200..=65_535`）。
pub const DEVTOOLS_PANEL_Z_BASE: u16 = 65_200;
/// DevTools 交互面板最大深度。
pub const DEVTOOLS_PANEL_Z_MAX: u16 = 65_535;

/// DevTools 面板强类型单调递增 Z 阶梯枚举（全部映射在 `DEVTOOLS_PANEL_Z_BASE..=DEVTOOLS_PANEL_Z_MAX`）。
///
/// 彻底取代分散在各面板中的手写 `z_handle + N` 魔法偏移，从类型层面消除顶栏下拉与子面板下拉层级倒挂，
/// 同时为 `DEVTOOLS_PANEL_Z_MAX - 1..=DEVTOOLS_PANEL_Z_MAX` 的双层 FocusRing 保留顶部余量。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DevToolsZLayer {
    /// 面板主底板背景（`65_200`）。
    PanelBg,
    /// 可滚动内容区图元与文本（`65_216`）。
    Content,
    /// 顶栏、子工具栏与面包屑等面板 Chrome（`65_240`）。
    Chrome,
    /// 抽屉边缘缩放手柄与窗格分隔拖拽柄（`65_264`）。
    Handle,
    /// 面板内部子下拉菜单（如 Frame 历史/通道/对比菜单、VRAM 分类/排序/通道菜单，`65_296`）。
    SubDropdown,
    /// 顶部工具栏主下拉菜单（停靠方向、多窗口目标、`+` 面板开关，`65_328`）。
    ToolbarDropdown,
    /// DevTools 独立上下文右键菜单及级联子菜单（`65_360`）。
    ContextMenu,
    /// 快捷键速查浮层（`65_392`）。
    ShortcutsOverlay,
    /// 非阻断 Toast 轻提示（`65_424`）。
    Toast,
    /// 悬停 Tooltip（`65_456`，严格低于 `65_534..=65_535` 的 FocusRing）。
    Tooltip,
}

impl DevToolsZLayer {
    /// 按严格递增顺序排列的全部 DevTools Z 阶梯。
    pub const ALL: [Self; 10] = [
        Self::PanelBg,
        Self::Content,
        Self::Chrome,
        Self::Handle,
        Self::SubDropdown,
        Self::ToolbarDropdown,
        Self::ContextMenu,
        Self::ShortcutsOverlay,
        Self::Toast,
        Self::Tooltip,
    ];

    /// 返回该阶梯对应的稳定绘制深度（严格落入 `DEVTOOLS_PANEL_Z_BASE..=DEVTOOLS_PANEL_Z_MAX`）。
    #[must_use]
    pub const fn z(self) -> u16 {
        match self {
            Self::PanelBg => DEVTOOLS_PANEL_Z_BASE,
            Self::Content => DEVTOOLS_PANEL_Z_BASE + 16,
            Self::Chrome => DEVTOOLS_PANEL_Z_BASE + 40,
            Self::Handle => DEVTOOLS_PANEL_Z_BASE + 64,
            Self::SubDropdown => DEVTOOLS_PANEL_Z_BASE + 96,
            Self::ToolbarDropdown => DEVTOOLS_PANEL_Z_BASE + 128,
            Self::ContextMenu => DEVTOOLS_PANEL_Z_BASE + 160,
            Self::ShortcutsOverlay => DEVTOOLS_PANEL_Z_BASE + 192,
            Self::Toast => DEVTOOLS_PANEL_Z_BASE + 224,
            Self::Tooltip => DEVTOOLS_PANEL_Z_BASE + 256,
        }
    }
}

/// 顶部工具栏统一恒定高度（逻辑像素，四面板 Elements / Console / Performance / VRAM 统一为 36px）。
pub const DEVTOOLS_TOOLBAR_HEIGHT: f32 = 36.0;
/// 顶部工具栏高度（逻辑像素，模块内部别名）。
pub(super) const TOOLBAR_HEIGHT: f32 = DEVTOOLS_TOOLBAR_HEIGHT;
/// 内联过滤搜索栏高度（逻辑像素）。
const SEARCH_BAR_HEIGHT: f32 = 32.0;
/// 工具栏下拉菜单单行高度（逻辑像素）。
const DROPDOWN_ITEM_H: f32 = 28.0;
/// 详情区标签栏高度（逻辑像素）。
const TAB_BAR_HEIGHT: f32 = 28.0;
const BREADCRUMB_BAR_HEIGHT: f32 = 24.0;
/// Elements 树单行高度（逻辑像素）。
const TREE_ROW_HEIGHT: f32 = 24.0;
/// Elements 树区上下内边距（逻辑像素）。
const TREE_PADDING_Y: f32 = 4.0;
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
/// 文本选区半透明蓝高亮背景（`rgba(56, 132, 255, 0.35)`）。
const SELECTION_HIGHLIGHT_RGBA: [u8; 4] = [56, 132, 255, 89];
/// Chrome DevTools 风格深色上下文/下拉菜单色板与几何常量。
const CONTEXT_MENU_ITEM_H: f32 = 24.0;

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
    /// 本帧展开的二级级联子菜单外框矩形（未展开时为 `None`）。
    pub context_submenu_rect: Option<Rect>,
    /// 本帧展开的二级级联子菜单各条目矩形列表。
    pub context_submenu_item_rects: Vec<Rect>,
    /// VRAM 面板独立窗口（Undocked）零拷贝预览纹理逻辑绑定描述符。
    pub vram_preview_binding: Option<VramPreviewBinding>,
    /// VRAM 面板预览 `PrimType::Image` 图元在 `output.primitives` 中的下标（供宿主回填瞬态槽位）。
    pub vram_preview_primitive_index: Option<usize>,
    /// 双预览槽位逻辑绑定（`[0]` 主槽/左槽，`[1]` 对比副槽/右槽；供 `Frame` 与 `Vram` 共用）。
    pub preview_slots: [Option<unbound_gpu::PreviewSlotBinding>; 2],
    /// 双预览槽位 `PrimType::Image` 图元在 `output.primitives` 中的索引（供宿主回填真实 Bindless 槽位）。
    pub preview_primitive_indices: [Option<usize>; 2],
    /// `Frame` 面板事件树总内容高度（供 `frame_events_scroll` 钳制）。
    pub frame_events_content_height: f32,
    /// `Frame` 面板检查器总内容高度（供 `frame_inspector_scroll` 钳制）。
    pub frame_inspector_content_height: f32,
    /// `Frame` 面板三档响应式布局几何矩形（仅 `active_panel == DevToolsPanel::Frame` 时为 `Some`）。
    pub frame_layout: Option<FramePanelLayout>,
    /// 本帧当前激活面板动态发射的无头焦点树指令与焦点环视觉规格（编译期 `#[must_use]` 防丢弃）。
    pub focus_payload: FocusPayload,
}

/// 按当前激活面板动态组装 DevTools 焦点作用域与可见控件的 [`FocusPayload`]。
///
/// 严禁为隐藏面板静态注入搜索框节点：仅当前激活面板动态发射其可见搜索/过滤框 `FocusNode`
/// 及对应的 [`unbound_widgets::FocusVisualSpec`]，同时保留子控件通过 [`DevToolsWidgetAdapter`]
/// 合流上来的焦点视觉规格。
pub(super) fn finalize_devtools_focus_payload(
    layout: &DevToolsPanelLayout,
    state: &DevToolsState,
    out: &WidgetOutput,
    child_payload: FocusPayload,
) -> FocusPayload {
    let mut payload = FocusPayload::new();
    if layout.panel_rect.size.x <= 1.0 || layout.panel_rect.size.y <= 1.0 {
        return payload;
    }

    payload.begin_scope(
        unbound_input::FocusScope::new(super::DEVTOOLS_FOCUS_SCOPE_ID)
            .with_self_focusable(true)
            .with_landmark(state.active_panel != super::DevToolsPanel::Vram),
    );
    payload.push_visual(
        super::DEVTOOLS_PANEL_FOCUS_ID,
        unbound_widgets::FocusVisualSpec::new(layout.panel_rect, 0.0),
        None,
    );

    let find_hit_rect = |key: u64| -> Option<Rect> {
        out.sub_hits
            .iter()
            .find(|h| h.node == key)
            .map(|h| h.bounds)
            .filter(|r| r.size.x > 1.0 && r.size.y > 1.0)
    };

    let mut declared_ids = vec![super::DEVTOOLS_PANEL_FOCUS_ID];
    let push_search_node = |payload: &mut FocusPayload,
                            declared_ids: &mut Vec<unbound_input::FocusId>,
                            focus_id: unbound_input::FocusId,
                            rect: Option<Rect>,
                            clip_rect: Option<Rect>| {
        declared_ids.push(focus_id);
        payload.push_node(
            unbound_input::FocusNode::new(focus_id)
                .with_text_input(unbound_input::TextInputMode::active(true)),
        );
        if let Some(r) = rect {
            payload.push_visual(
                focus_id,
                unbound_widgets::FocusVisualSpec::new(r, 4.0),
                clip_rect,
            );
        }
    };

    match state.active_panel {
        DevToolsPanel::Elements => {
            let search_rect = find_hit_rect(super::devtools_search_box_key()).or_else(|| {
                (layout.search_rect.size.x > 1.0 && layout.search_rect.size.y > 1.0)
                    .then_some(layout.search_rect)
            });
            push_search_node(
                &mut payload,
                &mut declared_ids,
                super::DEVTOOLS_SEARCH_FOCUS_ID,
                search_rect,
                None,
            );

            // Elements 元素树地标分区：虚拟列表容器级单 FocusNode（配合 ActiveDescendant + BringIntoView）。
            if layout.tree_rect.size.x > 1.0 && layout.tree_rect.size.y > 1.0 {
                payload.begin_scope(
                    unbound_input::FocusScope::new(super::DEVTOOLS_ELEMENTS_TREE_SCOPE_ID)
                        .with_landmark(true),
                );
                declared_ids.push(super::DEVTOOLS_ELEMENTS_TREE_FOCUS_ID);
                payload.push_node(unbound_input::FocusNode::new(
                    super::DEVTOOLS_ELEMENTS_TREE_FOCUS_ID,
                ));
                payload.push_visual(
                    super::DEVTOOLS_ELEMENTS_TREE_FOCUS_ID,
                    unbound_widgets::FocusVisualSpec::new(layout.tree_rect, 2.0),
                    None,
                );
                payload.end_scope();
            }

            // Elements 详情区地标分区（涵盖样式过滤框、盒模型与事件列表容器）。
            if layout.detail_rect.size.x > 1.0 && layout.detail_rect.size.y > 1.0 {
                payload.begin_scope(
                    unbound_input::FocusScope::new(super::DEVTOOLS_ELEMENTS_DETAIL_SCOPE_ID)
                        .with_landmark(true),
                );
                let clip = Some(layout.detail_rect);
                if state.active_tab == DevToolsTab::StylesAndLayout {
                    if let Some(filter_rect) = find_hit_rect(super::devtools_style_filter_box_key())
                    {
                        push_search_node(
                            &mut payload,
                            &mut declared_ids,
                            super::DEVTOOLS_STYLE_FILTER_FOCUS_ID,
                            Some(filter_rect),
                            clip,
                        );
                    }
                    declared_ids.push(super::DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID);
                    payload.push_node(
                        unbound_input::FocusNode::new(super::DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID)
                            .with_activation(unbound_input::ActivationPolicy::Button),
                    );
                    if child_payload
                        .find_visual(super::DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID)
                        .is_none()
                    {
                        payload.push_visual(
                            super::DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID,
                            unbound_widgets::FocusVisualSpec::new(layout.detail_rect, 4.0),
                            clip,
                        );
                    }
                } else if state.active_tab == DevToolsTab::EventsAndHealth {
                    declared_ids.push(super::DEVTOOLS_ELEMENTS_EVENTS_LIST_FOCUS_ID);
                    payload.push_node(unbound_input::FocusNode::new(
                        super::DEVTOOLS_ELEMENTS_EVENTS_LIST_FOCUS_ID,
                    ));
                    payload.push_visual(
                        super::DEVTOOLS_ELEMENTS_EVENTS_LIST_FOCUS_ID,
                        unbound_widgets::FocusVisualSpec::new(layout.detail_rect, 2.0),
                        clip,
                    );
                }
                payload.end_scope();
            }
        }
        DevToolsPanel::Console => {
            let console_search_rect = find_hit_rect(super::devtools_console_search_box_key());
            push_search_node(
                &mut payload,
                &mut declared_ids,
                super::DEVTOOLS_CONSOLE_SEARCH_FOCUS_ID,
                console_search_rect,
                None,
            );
            // Console 虚拟化日志列表地标分区：容器级单 FocusNode（配合 ActiveDescendant + BringIntoView）。
            if layout.detail_rect.size.x > 1.0 && layout.detail_rect.size.y > 1.0 {
                payload.begin_scope(
                    unbound_input::FocusScope::new(super::DEVTOOLS_CONSOLE_LIST_SCOPE_ID)
                        .with_landmark(true),
                );
                declared_ids.push(super::DEVTOOLS_CONSOLE_LIST_FOCUS_ID);
                payload.push_node(unbound_input::FocusNode::new(
                    super::DEVTOOLS_CONSOLE_LIST_FOCUS_ID,
                ));
                payload.push_visual(
                    super::DEVTOOLS_CONSOLE_LIST_FOCUS_ID,
                    unbound_widgets::FocusVisualSpec::new(layout.detail_rect, 2.0),
                    None,
                );
                payload.end_scope();
            }
        }
        DevToolsPanel::Vram => {
            let vram_search_rect = find_hit_rect(super::devtools_vram_search_box_key());
            push_search_node(
                &mut payload,
                &mut declared_ids,
                super::DEVTOOLS_VRAM_SEARCH_FOCUS_ID,
                vram_search_rect,
                None,
            );
        }
        DevToolsPanel::Frame => {
            let has_child_search = child_payload.focus_emits.iter().any(|e| {
                matches!(
                    e,
                    unbound_widgets::FocusEmit::Node(n) if n.id == super::DEVTOOLS_FRAME_SEARCH_FOCUS_ID
                )
            });
            if !has_child_search {
                let frame_search_rect = find_hit_rect(super::devtools_frame_search_box_key());
                push_search_node(
                    &mut payload,
                    &mut declared_ids,
                    super::DEVTOOLS_FRAME_SEARCH_FOCUS_ID,
                    frame_search_rect,
                    None,
                );
            }
        }
        DevToolsPanel::Performance => {
            // Performance 面板无专属搜索框，严禁发射其他隐藏面板的搜索框节点。
            // 声明 Performance 主工作区/Pass/图元列表容器级单焦点地标。
            if layout.detail_rect.size.x > 1.0 && layout.detail_rect.size.y > 1.0 {
                payload.begin_scope(
                    unbound_input::FocusScope::new(super::DEVTOOLS_PERF_LIST_SCOPE_ID)
                        .with_landmark(true),
                );
                declared_ids.push(super::DEVTOOLS_PERF_LIST_FOCUS_ID);
                payload.push_node(unbound_input::FocusNode::new(
                    super::DEVTOOLS_PERF_LIST_FOCUS_ID,
                ));
                payload.push_visual(
                    super::DEVTOOLS_PERF_LIST_FOCUS_ID,
                    unbound_widgets::FocusVisualSpec::new(layout.detail_rect, 2.0),
                    None,
                );
                payload.end_scope();
            }
        }
    }

    // 完整消费并透传子控件适配器合流上来的 focus_emits（去重已声明节点，过滤重复根作用域）。
    let mut skipped_root_scope_depth = 0usize;
    let mut child_scope_depth = 0usize;
    for emit in child_payload.focus_emits {
        match emit {
            unbound_widgets::FocusEmit::BeginScope(scope) => {
                if scope.id == super::DEVTOOLS_FOCUS_SCOPE_ID {
                    skipped_root_scope_depth = skipped_root_scope_depth.saturating_add(1);
                } else {
                    child_scope_depth = child_scope_depth.saturating_add(1);
                    payload.begin_scope(scope);
                }
            }
            unbound_widgets::FocusEmit::EndScope => {
                if skipped_root_scope_depth > 0 {
                    skipped_root_scope_depth -= 1;
                } else if child_scope_depth > 0 {
                    child_scope_depth -= 1;
                    payload.end_scope();
                }
            }
            unbound_widgets::FocusEmit::Node(node) => {
                if !declared_ids.contains(&node.id) {
                    declared_ids.push(node.id);
                    payload.push_node(node);
                }
            }
        }
    }
    while child_scope_depth > 0 {
        payload.end_scope();
        child_scope_depth -= 1;
    }

    // 保留子控件适配器合流上来的额外视觉规格（不覆盖已显式绑定的焦点节点）。
    for DevToolsFocusVisualEntry {
        focus_id,
        spec,
        clip_rect,
    } in child_payload.focus_visuals
    {
        if payload.find_visual(focus_id).is_none() {
            payload.push_visual(focus_id, spec, clip_rect);
        }
    }

    payload.end_scope();
    payload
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

    if state.active_panel == DevToolsPanel::Frame {
        return compute_frame_shell_layout(viewport, state);
    }
    if state.active_panel == DevToolsPanel::Vram {
        return compute_vram_panel_layout(state, viewport);
    }

    if matches!(
        state.active_panel,
        DevToolsPanel::Performance | DevToolsPanel::Console
    ) {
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
            let handle_w = SPLIT_HANDLE.min(panel_rect.size.x);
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
            let splitter_h = SPLIT_HANDLE.min(body_h);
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
                let h = SPLIT_HANDLE.min(panel_rect.size.y);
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
            let splitter_w = SPLIT_HANDLE.min(panel_rect.size.x);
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

/// 按 `style_filter` 经由 `SearchMatcher` 过滤选中节点的样式分组列表（保留标题或属性名/值匹配的非空分组）。
fn filter_style_groups<'a>(
    groups: &'a [StylePropertyGroup],
    style_filter: &str,
) -> Vec<(&'a str, Vec<&'a super::StyleProperty>)> {
    let query = style_filter.trim();
    let matcher = SearchMatcher::new();
    let mut result = Vec::with_capacity(groups.len());
    for group in groups {
        if query.is_empty() || matcher.match_text(&group.title, query).is_some() {
            if !group.properties.is_empty() {
                result.push((group.title.as_str(), group.properties.iter().collect()));
            }
            continue;
        }
        let matched: Vec<_> = group
            .properties
            .iter()
            .filter(|prop| {
                let fields = [
                    SearchField::new(&prop.name, 100),
                    SearchField::new(&prop.value, 80),
                ];
                matcher.match_fields(&fields, query).is_some()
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
            let filtered = filter_style_groups(&detail.style_groups, state.style_filter());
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
            // Rendering 诊断叠层复选开关组。
            h += 10.0 + SECTION_HEADER_HEIGHT + 4.0 + 3.0 * (OVERLAY_TOGGLE_ROW_HEIGHT + 4.0);
            h
        }
    }
}

/// 构建 Elements 样式属性过滤列表的 ADR-0129 FLIP 布局快照（返回 `(dataset_epoch, snapshot)`）。
pub(crate) fn build_elements_styles_layout_snapshot(
    detail_rect: Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
) -> Option<(u64, WidgetLayoutTransitionSnapshot)> {
    if detail_rect.size.x <= 2.0 || detail_rect.size.y <= 2.0 {
        return None;
    }
    let detail = snapshot.selected.as_ref()?;
    let x = detail_rect.origin.x + DETAIL_PADDING;
    let w = (detail_rect.size.x - DETAIL_PADDING * 2.0).max(0.0);
    let scroll_y = state.detail_scroll.offset().y;
    let scroll_offset = Vec2::new(0.0, scroll_y);
    let mut y = detail_rect.origin.y + DETAIL_PADDING - scroll_y;
    y += STYLE_FILTER_BAR_HEIGHT + 6.0;
    if state.show_force_state_bar {
        y += FORCE_STATE_BAR_HEIGHT + 6.0;
    }
    y += BOX_MODEL_DIAGRAM_HEIGHT
        + 8.0
        + SOURCE_ROW_HEIGHT
        + 8.0
        + SECTION_HEADER_HEIGHT
        + 4.0
        + 4.0 * DETAIL_ROW_HEIGHT
        + 6.0;

    let filtered_groups = filter_style_groups(&detail.style_groups, state.style_filter());
    let mut items = Vec::new();
    for (group_title, props) in filtered_groups {
        let header_rect = Rect::new(x, y, w, SECTION_HEADER_HEIGHT);
        items.push(LayoutItemSnapshot::new(
            style_group_stable_key(group_title),
            to_container_local_rect(header_rect, detail_rect.origin, scroll_offset),
            true,
        ));
        y += SECTION_HEADER_HEIGHT + 4.0;
        for prop in props {
            let row_rect = Rect::new(x, y, w, DETAIL_ROW_HEIGHT);
            items.push(LayoutItemSnapshot::new(
                style_prop_stable_key(group_title, &prop.name),
                to_container_local_rect(row_rect, detail_rect.origin, scroll_offset),
                true,
            ));
            y += DETAIL_ROW_HEIGHT;
        }
        y += 6.0;
    }
    Some((
        detail.key,
        WidgetLayoutTransitionSnapshot {
            viewport_rect: detail_rect,
            scroll_offset,
            axis: LayoutTransitionAxis::Vertical,
            items,
            suppression: ReorderSuppressionSignal::none(),
        },
    ))
}

/// 构建 Elements 事件追踪过滤列表的 ADR-0129 FLIP 布局快照。
pub(crate) fn build_elements_events_layout_snapshot(
    detail_rect: Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
) -> Option<WidgetLayoutTransitionSnapshot> {
    if detail_rect.size.x <= 2.0 || detail_rect.size.y <= 2.0 {
        return None;
    }
    let x = detail_rect.origin.x + DETAIL_PADDING;
    let w = (detail_rect.size.x - DETAIL_PADDING * 2.0).max(0.0);
    let scroll_y = state.detail_scroll.offset().y;
    let scroll_offset = Vec2::new(0.0, scroll_y);
    let mut y = detail_rect.origin.y + DETAIL_PADDING - scroll_y;
    y += EVENTS_CONTROL_BAR_HEIGHT
        + 4.0
        + EVENTS_FILTER_BAR_HEIGHT
        + 6.0
        + SECTION_HEADER_HEIGHT
        + 4.0;

    let filtered_indices = state.filtered_event_indices(&snapshot.event_trace);
    let mut items = Vec::with_capacity(filtered_indices.len());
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
        items.push(LayoutItemSnapshot::new(
            event_entry_stable_key(orig_idx, entry),
            to_container_local_rect(card_rect, detail_rect.origin, scroll_offset),
            true,
        ));
        y += card_h + 4.0;
    }
    Some(WidgetLayoutTransitionSnapshot {
        viewport_rect: detail_rect,
        scroll_offset,
        axis: LayoutTransitionAxis::Vertical,
        items,
        suppression: ReorderSuppressionSignal::none(),
    })
}

/// 无头测试入口：使用 CJK 双宽感知回退度量发射 DevTools 交互面板（不依赖字体光栅化）。
#[must_use]
pub fn emit_devtools_panel(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
) -> DevToolsPanelOutput {
    emit_devtools_panel_with_surface_context(
        snapshot,
        state,
        SurfaceContext::default().with_supports_backdrop(false),
    )
}

/// 无头/主题矩阵入口：按显式宿主 [`SurfaceContext`] 发射 DevTools 交互面板（强制 `supports_backdrop = false`）。
#[must_use]
pub fn emit_devtools_panel_with_surface_context(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    surface_ctx: SurfaceContext,
) -> DevToolsPanelOutput {
    let emitter = SpanTextEmitter::headless(state.text_selection)
        .with_surface_context(surface_ctx.with_supports_backdrop(false));
    emit_devtools_panel_inner(snapshot, state, emitter)
}

/// 生产主入口：直通框架 [`TextCtx`] 与宿主真实 [`SurfaceContext`] 完整发射 DevTools 可交互面板。
///
/// 所有文本均通过 [`TextCtx::shape_line`] 与 [`TextCtx::measure_line`] 排版，彻底消除手工偏移；
/// 所有热区强制落入 [`DEBUG_LAYER`]（`255`）与 [`super::DEVTOOLS_KEY_BASE`] 命名空间，
/// 所有图元绘制深度严格位于 `65_200..=65_535`。
pub fn emit_devtools_panel_with_text_ctx(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    text_ctx: &mut TextCtx<'_>,
    surface_ctx: SurfaceContext,
) -> DevToolsPanelOutput {
    let emitter = SpanTextEmitter::with_text_ctx(state.text_selection, text_ctx)
        .with_surface_context(surface_ctx.with_supports_backdrop(false));
    emit_devtools_panel_inner(snapshot, state, emitter)
}

/// 仅单元测试使用的自定义塑形探针入口（用于断言发射的文本字符串与字形位置）。
#[cfg(test)]
pub(crate) fn emit_devtools_panel_with_shaper<F>(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    mut shaper: F,
) -> DevToolsPanelOutput
where
    F: FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>,
{
    let emitter = SpanTextEmitter::with_shaper(state.text_selection, &mut shaper);
    emit_devtools_panel_inner(snapshot, state, emitter)
}

fn emit_devtools_panel_inner(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    mut emitter: SpanTextEmitter<'_, '_>,
) -> DevToolsPanelOutput {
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
            context_submenu_rect: None,
            context_submenu_item_rects: Vec::new(),
            vram_preview_binding: None,
            vram_preview_primitive_index: None,
            preview_slots: [None, None],
            preview_primitive_indices: [None, None],
            frame_events_content_height: 0.0,
            frame_inspector_content_height: 0.0,
            frame_layout: None,
            focus_payload: FocusPayload::new(),
        };
    }

    if state.active_panel == DevToolsPanel::Frame {
        return emit_frame_panel(snapshot, state, emitter, DEVTOOLS_PANEL_Z_BASE);
    }

    let z_bg = DevToolsZLayer::PanelBg.z();
    let z_content = DevToolsZLayer::Content.z();
    let z_content_text = z_content + 4;
    let z_chrome = DevToolsZLayer::Chrome.z();
    let z_chrome_text = z_chrome + 4;
    let z_handle = DevToolsZLayer::Handle.z();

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

    // 2. 边缘拖拽调宽/调高手柄（Undocked 模式下不发射，统一经 emit_splitter_bar 渲染）。
    emit_dock_resize_splitter(&layout, state, z_handle, &mut out, &mut emitter);

    // 3. 顶部工具栏（Pick + 顶层 Elements / Performance Tab + 右侧工具图标组 + Close）。
    let mut tooltip_targets: Vec<(u64, Rect, &'static str)> = Vec::new();
    let toolbar_anchors = emit_toolbar(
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

        // 注册 Console 工作区显式瞬态滚动容器（ADR-0062）并发射原生叠加滚动条。
        out.scroll_areas.push(state.console_scrollable_area(
            devtools_console_scroll_key(),
            layout.detail_rect,
            console_content_height,
        ));
        let console_scroll_y = if state.console_follow_tail {
            (console_content_height - layout.detail_rect.size.y).max(0.0)
        } else {
            state.console_scroll.offset().y
        };
        emitter
            .focus_payload
            .extend(emit_devtools_vertical_scrollbar(
                &mut out,
                devtools_console_scroll_key(),
                layout.detail_rect,
                console_content_height,
                console_scroll_y,
                state.hovered_key,
                z_content_text + 6,
            ));

        emit_toolbar_active_dropdown(
            state,
            toolbar_anchors,
            snapshot.viewport,
            DevToolsZLayer::ToolbarDropdown.z(),
            &mut out,
            &mut emitter,
        );

        let (
            context_menu_rect,
            context_menu_item_rects,
            context_submenu_rect,
            context_submenu_item_rects,
        ) = if state.context_menu.open && !state.context_menu.items.is_empty() {
            emit_context_menu(
                &state.context_menu,
                snapshot.viewport,
                DevToolsZLayer::ContextMenu.z(),
                &mut out,
                &mut emitter,
            )
        } else {
            (Rect::ZERO, Vec::new(), None, Vec::new())
        };

        if !state.dock_menu_open
            && !state.target_menu_open
            && !state.panel_add_menu_open
            && !state.context_menu.open
            && let Some(hovered_key) = state.hovered_key
            && let Some(&(_, anchor_rect, label)) =
                tooltip_targets.iter().find(|(k, _, _)| *k == hovered_key)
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

        if state.shortcuts_overlay_open {
            emit_shortcuts_overlay(
                state,
                layout.panel_rect,
                DevToolsZLayer::ShortcutsOverlay.z(),
                &mut out,
                &mut emitter,
            );
        }

        let focus_payload =
            finalize_devtools_focus_payload(&layout, state, &out, emitter.focus_payload);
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
            context_menu_rect,
            context_menu_item_rects,
            context_submenu_rect,
            context_submenu_item_rects,
            vram_preview_binding: None,
            vram_preview_primitive_index: None,
            preview_slots: [None, None],
            preview_primitive_indices: [None, None],
            frame_events_content_height: 0.0,
            frame_inspector_content_height: 0.0,
            frame_layout: None,
            focus_payload,
        };
    }

    // VRAM 顶层面板独立主工作区路径。
    if state.active_panel == DevToolsPanel::Vram {
        return emit_vram_panel(
            &layout,
            toolbar_anchors,
            snapshot,
            state,
            z_bg,
            z_chrome,
            z_chrome_text,
            z_content,
            z_content_text,
            z_handle,
            out,
            emitter,
            &tooltip_targets,
        );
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

        // 注册 Performance 工作区显式瞬态滚动容器（ADR-0062）并发射原生叠加滚动条。
        out.scroll_areas.push(state.perf_scrollable_area(
            devtools_perf_scroll_key(),
            layout.detail_rect,
            perf_content_height,
        ));
        emitter
            .focus_payload
            .extend(emit_devtools_vertical_scrollbar(
                &mut out,
                devtools_perf_scroll_key(),
                layout.detail_rect,
                perf_content_height,
                state.perf_scroll_y,
                state.hovered_key,
                z_content_text + 6,
            ));

        emit_toolbar_active_dropdown(
            state,
            toolbar_anchors,
            snapshot.viewport,
            DevToolsZLayer::ToolbarDropdown.z(),
            &mut out,
            &mut emitter,
        );

        let (
            context_menu_rect,
            context_menu_item_rects,
            context_submenu_rect,
            context_submenu_item_rects,
        ) = if state.context_menu.open && !state.context_menu.items.is_empty() {
            emit_context_menu(
                &state.context_menu,
                snapshot.viewport,
                DevToolsZLayer::ContextMenu.z(),
                &mut out,
                &mut emitter,
            )
        } else {
            (Rect::ZERO, Vec::new(), None, Vec::new())
        };

        if state.shortcuts_overlay_open {
            emit_shortcuts_overlay(
                state,
                layout.panel_rect,
                DevToolsZLayer::ShortcutsOverlay.z(),
                &mut out,
                &mut emitter,
            );
        }

        if !state.dock_menu_open
            && !state.target_menu_open
            && !state.panel_add_menu_open
            && !state.context_menu.open
            && !state.shortcuts_overlay_open
            && let Some(hovered_key) = state.hovered_key
            && let Some(&(_, anchor_rect, label)) =
                tooltip_targets.iter().find(|(k, _, _)| *k == hovered_key)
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

        let focus_payload =
            finalize_devtools_focus_payload(&layout, state, &out, emitter.focus_payload);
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
            context_menu_rect,
            context_menu_item_rects,
            context_submenu_rect,
            context_submenu_item_rects,
            vram_preview_binding: None,
            vram_preview_primitive_index: None,
            preview_slots: [None, None],
            preview_primitive_indices: [None, None],
            frame_events_content_height: 0.0,
            frame_inspector_content_height: 0.0,
            frame_layout: None,
            focus_payload,
        };
    }

    // 注册显式瞬态滚动容器元数据（ADR-0062），树区由 `emit_tree_pane` 测算内容宽后注册双向滚动。
    let tree_scroll_area_idx = out.scroll_areas.len();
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

    // 6. Elements 树区（通用 TreeView：Dense 24px + 水平滚动 + 缩进参考线 + 垂直/水平滚动条）。
    let tree_start = out.primitives.len();
    let tree_content_width = emit_tree_pane(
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
    if let Some(area) = out.scroll_areas.get_mut(tree_scroll_area_idx) {
        *area = ScrollableArea::both(
            devtools_tree_scroll_key(),
            layout.tree_rect,
            Vec2::new(
                tree_content_width.max(layout.tree_rect.size.x),
                tree_content_height.max(layout.tree_rect.size.y),
            ),
            ScrollPersistence::Ephemeral,
        );
    }

    // 7. 树区与详情区分隔拖拽手柄。
    emit_internal_splitter(
        devtools_splitter_handle_key(),
        layout.splitter_rect,
        if state.dock.is_horizontal_split() {
            ScrollAxis::Horizontal
        } else {
            ScrollAxis::Vertical
        },
        state.hovered_key == Some(devtools_splitter_handle_key()),
        state.splitting,
        "Elements tree and details splitter",
        (
            f64::from(state.split_ratio * 100.0),
            f64::from(DEVTOOLS_MIN_SPLIT_RATIO * 100.0),
            f64::from(DEVTOOLS_MAX_SPLIT_RATIO * 100.0),
            Some(f64::from(DEVTOOLS_SPLITTER_KEYBOARD_STEP_RATIO * 100.0)),
        ),
        z_handle,
        &mut out,
        &mut emitter,
    );

    // 8. 详情区 3 个 Tab 按钮。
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
    emitter
        .focus_payload
        .extend(emit_devtools_vertical_scrollbar(
            &mut out,
            devtools_detail_scroll_key(),
            layout.detail_rect,
            detail_content_height,
            state.detail_scroll.offset().y,
            state.hovered_key,
            z_content_text + 6,
        ));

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

    // 12. 工具栏停靠模式、多窗口目标选择器与 `+` 面板勾选下拉菜单。
    emit_toolbar_active_dropdown(
        state,
        toolbar_anchors,
        snapshot.viewport,
        DevToolsZLayer::ToolbarDropdown.z(),
        &mut out,
        &mut emitter,
    );

    // 13. DevTools 独立右键菜单（位于 DEBUG_LAYER 顶层，自动做视口边界夹紧）。
    let (
        context_menu_rect,
        context_menu_item_rects,
        context_submenu_rect,
        context_submenu_item_rects,
    ) = if state.context_menu.open && !state.context_menu.items.is_empty() {
        emit_context_menu(
            &state.context_menu,
            snapshot.viewport,
            DevToolsZLayer::ContextMenu.z(),
            &mut out,
            &mut emitter,
        )
    } else {
        (Rect::ZERO, Vec::new(), None, Vec::new())
    };

    if state.shortcuts_overlay_open {
        emit_shortcuts_overlay(
            state,
            layout.panel_rect,
            DevToolsZLayer::ShortcutsOverlay.z(),
            &mut out,
            &mut emitter,
        );
    }

    // 14. 轻量 Fluent 2 浮动 Tooltip（仅在无下拉/右键菜单展开且悬停顶栏或搜索栏图标按钮时显示）。
    if !state.dock_menu_open
        && !state.target_menu_open
        && !state.panel_add_menu_open
        && !state.context_menu.open
        && !state.shortcuts_overlay_open
        && let Some(hovered_key) = state.hovered_key
        && let Some(&(_, anchor_rect, label)) =
            tooltip_targets.iter().find(|(k, _, _)| *k == hovered_key)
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

    let focus_payload =
        finalize_devtools_focus_payload(&layout, state, &out, emitter.focus_payload);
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
        context_submenu_rect,
        context_submenu_item_rects,
        vram_preview_binding: None,
        vram_preview_primitive_index: None,
        preview_slots: [None, None],
        preview_primitive_indices: [None, None],
        frame_events_content_height: 0.0,
        frame_inspector_content_height: 0.0,
        frame_layout: None,
        focus_payload,
    }
}

/// 无头测试入口：使用 CJK 双宽感知回退度量发射画布高亮覆盖层（四层盒模型 + 布局边界 + 热区线框 + 静态违规双层红框）。
#[must_use]
pub fn emit_devtools_highlight_overlay(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
) -> WidgetOutput {
    emit_devtools_highlight_overlay_inner(snapshot, state, None)
}

/// 生产主入口：直通框架 [`TextCtx`] 完整发射画布高亮覆盖层（深度严格位于 `65_000..=65_199`，零热区、零闪烁动画）。
///
/// * 当 `state.show_layout_bounds` 为真时，对全树可见节点绘制淡青色 1px 布局边界线框（限量防止卡顿）；
/// * 当 `state.show_hit_regions` 为真时，对 `snapshot.hit_region_rects` 绘制淡紫色 1px 命中热区线框；
/// * 当 `state.show_violations` 为真时，对 `snapshot.violations` 绘制静态高对比双层红框；
/// * 当 `state.show_box_model` 为真且存在高亮目标时，绘制四层盒模型半透明彩色填充与浮动尺寸/源码标牌。
pub fn emit_devtools_highlight_overlay_with_text_ctx(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    emit_devtools_highlight_overlay_inner(snapshot, state, Some(text_ctx))
}

fn emit_devtools_highlight_overlay_inner(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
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
            let clip_idx = if let Some(clip) = node.clip_rect {
                if clip.is_empty() || r.intersect(&clip).is_empty() {
                    continue;
                }
                push_highlight_clip_rect(&mut out.clips, clip)
            } else {
                CLIP_NONE
            };
            let prim_start = out.primitives.len();
            push_rgba_outline(
                &mut out.primitives,
                r,
                LAYOUT_BOUNDS_BORDER_RGBA,
                1.0,
                DEVTOOLS_HIGHLIGHT_Z_BASE + 3,
            );
            if clip_idx != CLIP_NONE {
                for prim in &mut out.primitives[prim_start..] {
                    prim.clip_idx = clip_idx;
                }
            }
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
    if state.active_panel == DevToolsPanel::Frame {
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
                    let badge_w =
                        (measure_text_line(text_ctx.as_deref_mut(), &badge_text, 10.5, 600).x
                            + 14.0)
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
                    let quads = shape_text_line(
                        text_ctx.as_deref_mut(),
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
            emit_box_model_highlight(&target, snapshot.viewport, &mut out, text_ctx);
        }
    }

    // 强制保证覆盖层零热区，不阻挡任何应用交互或拾取。
    out.hit = None;
    out.sub_hits.clear();
    out
}

/// 爆炸视图 3D 盒模型高亮与 2D 投影标签的共享投影上下文。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ExplodedHighlightProjection {
    /// 列主序（column-major）`view_proj` 矩阵，将宿主本地 3D 逻辑坐标 `(x, y, z, 1)` 映射到 Vulkan NDC。
    pub view_proj: [[f32; 4]; 4],
    /// 宿主内容区在全窗口逻辑坐标系中的视口矩形（用于 NDC → 2D 屏幕坐标换算与标签夹紧）。
    pub host_content_vp: Rect,
    /// 相邻逻辑层的 Z 轴间距（逻辑像素，范围 `[0.0, 96.0]`）。
    pub z_spacing: f32,
    /// 高亮相对目标平面的微小正向 Z 偏移，避免与组件表面发生深度冲突（默认 `0.25`）。
    pub z_epsilon: f32,
}

impl ExplodedHighlightProjection {
    /// 默认 3D 高亮正向平面偏移（`z_target + epsilon`）。
    pub const DEFAULT_Z_EPSILON: f32 = 0.25;

    /// 构造默认正交恒等投影上下文（将 `host_content_vp` 本地坐标无失真映射至自身屏幕区域，便于测试与 2D 退化）。
    #[must_use]
    pub fn identity_for_viewport(host_content_vp: Rect, z_spacing: f32) -> Self {
        let sx = if host_content_vp.size.x > 1e-3 {
            2.0 / host_content_vp.size.x
        } else {
            0.0
        };
        let sy = if host_content_vp.size.y > 1e-3 {
            2.0 / host_content_vp.size.y
        } else {
            0.0
        };
        Self {
            // 列主序：ndc_x = x * sx - 1.0, ndc_y = y * sy - 1.0, ndc_z = 0.5, w = 1.0
            view_proj: [
                [sx, 0.0, 0.0, 0.0],
                [0.0, sy, 0.0, 0.0],
                [0.0, 0.0, 0.0, 0.0],
                [-1.0, -1.0, 0.5, 1.0],
            ],
            host_content_vp,
            z_spacing,
            z_epsilon: Self::DEFAULT_Z_EPSILON,
        }
    }
}

/// 注入 3D 爆炸段的高亮图元批次（与目标逻辑层号一一对应，保证零命中区）。
#[derive(Clone, Debug, Default)]
pub struct ExplodedWorldHighlights {
    /// 3D 目标平面高亮图元输出（`hit = None`、`sub_hits` 为空）。
    pub output: WidgetOutput,
    /// 与 `output.primitives` 严格一一对应的逻辑层号侧表（写入 `ExplodedLayerBuf`）。
    pub prim_layers: Vec<u16>,
    /// 本批次高亮使用的相对平面正向偏移 `z_epsilon`。
    pub z_epsilon: f32,
}

/// 爆炸视图双通道检查器高亮拆分输出。
#[derive(Clone, Debug, Default)]
pub struct ExplodedHighlightOutput {
    /// 3D 目标平面框体（Selected + Hover 双目标分层同显与诊断线框），注入 `[0..exploded_3d_count)` 尾部。
    pub world_space_highlights: ExplodedWorldHighlights,
    /// 2D 屏幕空间单焦点防遮挡信息浮标（含 `L{layer} · {ZBand}`），注入 `[exploded_3d_count..total)` 2D 调试段。
    pub screen_space_labels: WidgetOutput,
    /// 当前 2D 浮标对应的投影后 2D 屏幕外接框（screen-space AABB）。
    pub projected_label_anchor: Option<Rect>,
    /// 当前 2D 浮标最终排版文本（含 `L{layer} · {ZBand}`）。
    pub label_text: Option<String>,
}

/// 将目标 3D 盒模型矩形（位于 `z = layer * z_spacing + z_epsilon`）的四个角点经 `view_proj` 投影至
/// `host_content_vp` 2D 屏幕空间并求取外接框（screen-space AABB）。
#[must_use]
pub fn project_exploded_box_screen_aabb(
    box_rect: Rect,
    exploded_layer: u16,
    projection: &ExplodedHighlightProjection,
) -> Option<Rect> {
    let vp = projection.host_content_vp;
    if vp.size.x <= 1.0 || vp.size.y <= 1.0 {
        return None;
    }
    let z = f32::from(exploded_layer) * projection.z_spacing + projection.z_epsilon;
    let corners = [
        (box_rect.origin.x, box_rect.origin.y),
        (box_rect.max().x, box_rect.origin.y),
        (box_rect.max().x, box_rect.max().y),
        (box_rect.origin.x, box_rect.max().y),
    ];
    let m = projection.view_proj;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut valid_count = 0usize;

    for (x, y) in corners {
        let cx = m[0][0] * x + m[1][0] * y + m[2][0] * z + m[3][0];
        let cy = m[0][1] * x + m[1][1] * y + m[2][1] * z + m[3][1];
        let cw = m[0][3] * x + m[1][3] * y + m[2][3] * z + m[3][3];
        if !cw.is_finite() || cw <= 1e-5 {
            continue;
        }
        let nx = cx / cw;
        let ny = cy / cw;
        if !nx.is_finite() || !ny.is_finite() {
            continue;
        }
        let sx = vp.origin.x + (nx * 0.5 + 0.5) * vp.size.x;
        let sy = vp.origin.y + (ny * 0.5 + 0.5) * vp.size.y;
        min_x = min_x.min(sx);
        min_y = min_y.min(sy);
        max_x = max_x.max(sx);
        max_y = max_y.max(sy);
        valid_count += 1;
    }

    if valid_count == 0 || !min_x.is_finite() || !min_y.is_finite() {
        return None;
    }
    Some(Rect::new(
        min_x,
        min_y,
        (max_x - min_x).max(0.0),
        (max_y - min_y).max(0.0),
    ))
}

/// 无头测试入口：发射爆炸视图双通道 3D/2D 拆分高亮（`world_space_highlights` + `screen_space_labels`）。
#[must_use]
pub fn emit_devtools_exploded_highlight_overlay(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    projection: &ExplodedHighlightProjection,
) -> ExplodedHighlightOutput {
    emit_devtools_exploded_highlight_overlay_inner(snapshot, state, projection, None)
}

/// 生产主入口：直通 [`TextCtx`] 发射爆炸视图双通道 3D/2D 拆分高亮。
///
/// * `world_space_highlights` 携带每图元对应的 `exploded_layer` 与 `z_epsilon`，保持无命中区，
///   并支持 Selected（稳定高对比外框与轻度填充）与 Hover（四层盒模型 + `2.0px` 高对比边线）双目标分层同显；
/// * `screen_space_labels` 仅发射 1 枚当前焦点（Hover 优先，无 Hover 时为 Selected）的 2D 清晰标签，
///   在组件名与尺寸后补充 `L{layer} · {ZBand}`，并按 3D 盒模型四角经 `view_proj` 投影后的 2D 屏幕外接框顶/底边锚定夹紧。
#[must_use]
pub fn emit_devtools_exploded_highlight_overlay_with_text_ctx(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    projection: &ExplodedHighlightProjection,
    text_ctx: &mut TextCtx<'_>,
) -> ExplodedHighlightOutput {
    emit_devtools_exploded_highlight_overlay_inner(snapshot, state, projection, Some(text_ctx))
}

fn emit_devtools_exploded_highlight_overlay_inner(
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    projection: &ExplodedHighlightProjection,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> ExplodedHighlightOutput {
    let mut world = ExplodedWorldHighlights {
        output: WidgetOutput::default(),
        prim_layers: Vec::new(),
        z_epsilon: projection.z_epsilon,
    };
    let mut labels = WidgetOutput::default();
    let mut projected_label_anchor = None;
    let mut label_text = None;

    if projection.host_content_vp.size.x <= 1.0 || projection.host_content_vp.size.y <= 1.0 {
        return ExplodedHighlightOutput {
            world_space_highlights: world,
            screen_space_labels: labels,
            projected_label_anchor,
            label_text,
        };
    }

    // 1. 可选布局边界线框（按节点各自 exploded_layer 注入 3D 爆炸段）。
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
            let before = world.output.primitives.len();
            push_rgba_outline(
                &mut world.output.primitives,
                r,
                LAYOUT_BOUNDS_BORDER_RGBA,
                1.5,
                DEVTOOLS_HIGHLIGHT_Z_BASE + 3,
            );
            world
                .prim_layers
                .resize(world.output.primitives.len(), node.exploded_layer);
            if world.output.primitives.len() > before {
                drawn += 1;
            }
        }
    }

    // 2. 可选静态违规双层红框（查节点 exploded_layer，未找到时回落 0 层）。
    if state.show_violations {
        for violation in &snapshot.violations {
            let r = violation.rect;
            if r.size.x <= 0.0 || r.size.y <= 0.0 {
                continue;
            }
            let layer = snapshot
                .nodes
                .iter()
                .find(|n| n.key == violation.node_key)
                .map_or(0, |n| n.exploded_layer);
            let halo_rect = r.inflate(2.0);
            push_rgba_rect(
                &mut world.output.primitives,
                halo_rect,
                VIOLATION_HALO_FILL_RGBA,
                0.0,
                DEVTOOLS_HIGHLIGHT_Z_BASE,
            );
            push_rgba_outline(
                &mut world.output.primitives,
                halo_rect,
                VIOLATION_HALO_BORDER_RGBA,
                2.0,
                DEVTOOLS_HIGHLIGHT_Z_BASE + 1,
            );
            push_rgba_outline(
                &mut world.output.primitives,
                r,
                VIOLATION_SOLID_BORDER_RGBA,
                2.0,
                DEVTOOLS_HIGHLIGHT_Z_BASE + 2,
            );
            world
                .prim_layers
                .resize(world.output.primitives.len(), layer);
        }
    }

    // 3. Selected + Hover 双目标分层同显（3D 目标平面框体）+ 单焦点 2D 投影清晰标签。
    if state.show_box_model && state.active_panel == DevToolsPanel::Elements {
        let (selected_target, hovered_target) = resolve_exploded_targets(snapshot, state);

        match (selected_target.as_ref(), hovered_target.as_ref()) {
            (Some(sel), Some(hov)) if sel.key != hov.key => {
                // Selected：稳定 1.5px 高对比外框与轻度填充，保持已选中节点的 3D 空间锚点。
                emit_selected_stable_box_3d(sel, &mut world);
                // Hover：完整四层盒模型 + 2.0px 高对比边线，避免透视缩小后 1px 线框断裂。
                emit_box_model_geometry_only(hov, 2.0, &mut world);
            }
            (Some(sel), _) => {
                // 仅 Selected 或 Selected == Hovered 时合并为单一 2.0px 完整四层盒模型。
                emit_box_model_geometry_only(sel, 2.0, &mut world);
            }
            (None, Some(hov)) => {
                emit_box_model_geometry_only(hov, 2.0, &mut world);
            }
            (None, None) => {}
        }

        // 2D 清晰信息标签：默认单焦点（Hover 优先，无 Hover 时回退 Selected）。
        if let Some(focus) = hovered_target.as_ref().or(selected_target.as_ref()) {
            let anchor_3d = if focus.box_model.margin_rect.size.x > 0.0
                || focus.box_model.margin_rect.size.y > 0.0
            {
                focus.box_model.margin_rect
            } else {
                focus.box_model.border_rect
            };
            let screen_aabb =
                project_exploded_box_screen_aabb(anchor_3d, focus.exploded_layer, projection)
                    .unwrap_or_else(|| {
                        Rect::new(
                            projection.host_content_vp.origin.x + anchor_3d.origin.x,
                            projection.host_content_vp.origin.y + anchor_3d.origin.y,
                            anchor_3d.size.x,
                            anchor_3d.size.y,
                        )
                    });
            projected_label_anchor = Some(screen_aabb);
            let formatted = format_exploded_label_text(focus);
            emit_projected_2d_label(
                &formatted,
                screen_aabb,
                projection.host_content_vp,
                &mut labels,
                text_ctx,
            );
            label_text = Some(formatted);
        }
    }

    // 双通道强制零命中区，绝不干扰 3D 射线拾取或 HUD 2D 预拦截。
    world.output.hit = None;
    world.output.sub_hits.clear();
    labels.hit = None;
    labels.sub_hits.clear();

    ExplodedHighlightOutput {
        world_space_highlights: world,
        screen_space_labels: labels,
        projected_label_anchor,
        label_text,
    }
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
    clip_rect: Option<Rect>,
    exploded_layer: u16,
    z_band: ExplodedZBand,
}

fn target_from_selected(selected: &DevToolsSelectedDetail) -> HighlightTarget<'_> {
    HighlightTarget {
        key: selected.key,
        tag: selected.tag.as_str(),
        label: selected.label.as_str(),
        display_name: selected.display_name.as_deref(),
        semantic_id: selected.semantic_id.as_deref(),
        source_loc: selected.source_loc.as_str(),
        box_model: selected.box_model,
        clip_rect: selected.clip_rect,
        exploded_layer: selected.exploded_layer,
        z_band: selected.z_band,
    }
}

fn target_from_node(node: &DevToolsNodeItem) -> HighlightTarget<'_> {
    HighlightTarget {
        key: node.key,
        tag: node.tag.as_str(),
        label: node.label.as_str(),
        display_name: node.display_name.as_deref(),
        semantic_id: node.semantic_id.as_deref(),
        source_loc: "",
        box_model: BoxModelMetrics::from_border_rect(node.world_rect, [0.0; 4], [0.0; 4], [0.0; 4]),
        clip_rect: node.clip_rect,
        exploded_layer: node.exploded_layer,
        z_band: node.z_band,
    }
}

/// 同时解析爆炸视图所需的 Selected 与 Hover 两个独立高亮目标（支持双目标分层同显）。
fn resolve_exploded_targets<'a>(
    snapshot: &'a DevToolsSnapshot,
    state: &DevToolsState,
) -> (Option<HighlightTarget<'a>>, Option<HighlightTarget<'a>>) {
    let selected = snapshot.selected.as_ref().map(target_from_selected);
    let hovered_key = state.hovered_tree_key.or(snapshot.hovered_node_key);
    let hovered = hovered_key.and_then(|key| {
        if let Some(sel) = snapshot.selected.as_ref() {
            if sel.key == key {
                return Some(target_from_selected(sel));
            }
        }
        snapshot
            .nodes
            .iter()
            .find(|n| n.key == key)
            .map(target_from_node)
    });
    (selected, hovered)
}

/// 在 3D 目标平面发射已选中节点的稳定高亮外框（`1.5px`）与轻度填充。
fn emit_selected_stable_box_3d(target: &HighlightTarget<'_>, world: &mut ExplodedWorldHighlights) {
    let rect = target.box_model.border_rect;
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
        return;
    }
    let z_fill = DEVTOOLS_HIGHLIGHT_Z_BASE + 8;
    let z_line = DEVTOOLS_HIGHLIGHT_Z_BASE + 9;
    push_rgba_rect(
        &mut world.output.primitives,
        rect,
        [59, 130, 246, 42],
        0.0,
        z_fill,
    );
    push_rgba_outline(
        &mut world.output.primitives,
        rect,
        [59, 130, 246, 235],
        1.5,
        z_line,
    );
    world
        .prim_layers
        .resize(world.output.primitives.len(), target.exploded_layer);
}

/// 仅发射四层盒模型 3D 几何（不含 2D 文字浮标），边线厚度支持 `1.5–2.0px` 高对比防断裂。
fn emit_box_model_geometry_only(
    target: &HighlightTarget<'_>,
    line_thickness: f32,
    world: &mut ExplodedWorldHighlights,
) {
    let bm = target.box_model;
    let z_fill = DEVTOOLS_HIGHLIGHT_Z_BASE + 10;
    let z_line = DEVTOOLS_HIGHLIGHT_Z_BASE + 18;
    let stroke = line_thickness.clamp(1.5, 2.0);

    push_rgba_ring(
        &mut world.output.primitives,
        bm.margin_rect,
        bm.border_rect,
        MARGIN_FILL_RGBA,
        z_fill,
    );
    push_rgba_ring(
        &mut world.output.primitives,
        bm.border_rect,
        bm.padding_rect,
        BORDER_FILL_RGBA,
        z_fill + 1,
    );
    push_rgba_ring(
        &mut world.output.primitives,
        bm.padding_rect,
        bm.content_rect,
        PADDING_FILL_RGBA,
        z_fill + 2,
    );
    if bm.content_rect.size.x > 0.0 && bm.content_rect.size.y > 0.0 {
        push_rgba_rect(
            &mut world.output.primitives,
            bm.content_rect,
            CONTENT_FILL_RGBA,
            0.0,
            z_fill + 3,
        );
    }

    if bm.margin_rect != bm.border_rect {
        push_rgba_outline(
            &mut world.output.primitives,
            bm.margin_rect,
            MARGIN_BORDER_RGBA,
            stroke,
            z_line,
        );
    }
    if bm.border_rect.size.x > 0.0 && bm.border_rect.size.y > 0.0 {
        push_rgba_outline(
            &mut world.output.primitives,
            bm.border_rect,
            BORDER_BORDER_RGBA,
            stroke,
            z_line + 1,
        );
    }
    if bm.padding_rect != bm.border_rect
        && bm.padding_rect.size.x > 0.0
        && bm.padding_rect.size.y > 0.0
    {
        push_rgba_outline(
            &mut world.output.primitives,
            bm.padding_rect,
            PADDING_BORDER_RGBA,
            stroke,
            z_line + 2,
        );
    }
    if bm.content_rect.size.x > 0.0 && bm.content_rect.size.y > 0.0 {
        push_rgba_outline(
            &mut world.output.primitives,
            bm.content_rect,
            CONTENT_BORDER_RGBA,
            stroke,
            z_line + 3,
        );
    }
    world
        .prim_layers
        .resize(world.output.primitives.len(), target.exploded_layer);
}

fn format_highlight_identity(target: &HighlightTarget<'_>) -> String {
    let display = target.display_name.map(str::trim).filter(|s| !s.is_empty());
    let semantic = target.semantic_id.map(str::trim).filter(|s| !s.is_empty());
    if let Some(name) = display {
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
    }
}

/// 格式化爆炸视图 2D 投影浮标文本（补充 `L{layer} · {ZBand}`）。
fn format_exploded_label_text(target: &HighlightTarget<'_>) -> String {
    let identity = format_highlight_identity(target);
    let size = target.box_model.border_rect.size;
    let base = format!(
        "{identity}  {:.0}x{:.0}  L{} · {}",
        size.x,
        size.y,
        target.exploded_layer,
        target.z_band.label()
    );
    if target.source_loc.is_empty() {
        base
    } else {
        let short_loc = shorten_source_loc(target.source_loc);
        format!("{base}  {short_loc}")
    }
}

/// 在 2D 调试段以投影后屏幕外接框顶/底边锚定并夹紧于 `host_content_vp` 发射清晰信息浮标。
fn emit_projected_2d_label(
    label: &str,
    screen_aabb: Rect,
    host_content_vp: Rect,
    out: &mut WidgetOutput,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) {
    let z_tip = DEVTOOLS_HIGHLIGHT_Z_BASE + 30;
    let tip_h = 22.0;
    let est_w = (measure_text_line(text_ctx.as_deref_mut(), label, 11.0, 500).x + 16.0)
        .clamp(84.0, (host_content_vp.size.x - 8.0).max(84.0));

    let min_x = host_content_vp.origin.x + 4.0;
    let min_y = host_content_vp.origin.y + 4.0;
    let max_x = (host_content_vp.max().x - est_w - 4.0).max(min_x);
    let max_y = (host_content_vp.max().y - tip_h - 4.0).max(min_y);

    let tip_x = screen_aabb.origin.x.clamp(min_x, max_x);
    let preferred_y = screen_aabb.origin.y - tip_h - 4.0;
    let tip_y = if preferred_y >= min_y {
        preferred_y.min(max_y)
    } else {
        (screen_aabb.max().y + 4.0).clamp(min_y, max_y)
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
        let quads = shape_text_line(
            text_ctx,
            label,
            text_rect,
            11.0,
            500,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_glyphs(
            &quads,
            Token::HUD_TEXT,
            z_tip + 2,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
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
                return Some(target_from_selected(selected));
            }
        }
        if let Some(node) = snapshot.nodes.iter().find(|n| n.key == key) {
            return Some(target_from_node(node));
        }
    }

    snapshot.selected.as_ref().map(target_from_selected)
}

/// 将屏幕裁剪矩形写入 `clips` 并返回其索引（若与队尾完全一致则直接复用，减少重复裁剪节点）。
fn push_highlight_clip_rect(clips: &mut Vec<GpuClipNode>, rect: Rect) -> u32 {
    let node = GpuClipNode::from_aabb([rect.origin.x, rect.origin.y, rect.max().x, rect.max().y]);
    if let Some((last_idx, last)) = clips.iter().enumerate().next_back() {
        if *last == node {
            return u32::try_from(last_idx).unwrap_or(CLIP_NONE);
        }
    }
    let idx = u32::try_from(clips.len()).unwrap_or(CLIP_NONE);
    if idx != CLIP_NONE {
        clips.push(node);
    }
    idx
}

/// 在画布上发射四层盒模型非重叠色带、线框与视口钳制浮动标签标牌。
fn emit_box_model_highlight(
    target: &HighlightTarget<'_>,
    viewport: Vec2,
    out: &mut WidgetOutput,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) {
    let bm = target.box_model;
    let clip_idx = if let Some(clip) = target.clip_rect {
        if clip.is_empty()
            || (bm.border_rect.intersect(&clip).is_empty()
                && bm.margin_rect.intersect(&clip).is_empty())
        {
            // 目标已完全滚出滚动/裁剪视口，不绘制越界漂浮高亮框或标牌。
            return;
        }
        push_highlight_clip_rect(&mut out.clips, clip)
    } else {
        CLIP_NONE
    };
    let z_fill = DEVTOOLS_HIGHLIGHT_Z_BASE + 10;
    let z_line = DEVTOOLS_HIGHLIGHT_Z_BASE + 18;
    let z_tip = DEVTOOLS_HIGHLIGHT_Z_BASE + 30;
    let box_prim_start = out.primitives.len();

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
    if clip_idx != CLIP_NONE {
        for prim in &mut out.primitives[box_prim_start..] {
            prim.clip_idx = clip_idx;
        }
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
    let est_w = (measure_text_line(text_ctx.as_deref_mut(), &label, 11.0, 500).x + 16.0)
        .clamp(84.0, (viewport.x - 8.0).max(84.0));
    let raw_anchor = if bm.margin_rect.size.x > 0.0 || bm.margin_rect.size.y > 0.0 {
        bm.margin_rect
    } else {
        bm.border_rect
    };
    let anchor = match target.clip_rect {
        Some(clip) => {
            let clipped = raw_anchor.intersect(&clip);
            if clipped.is_empty() {
                raw_anchor
            } else {
                clipped
            }
        }
        None => raw_anchor,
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
        let quads = shape_text_line(
            text_ctx,
            &label,
            text_rect,
            11.0,
            500,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_glyphs(
            &quads,
            Token::HUD_TEXT,
            z_tip + 2,
            &mut out.primitives,
            &mut out.payloads,
        );
    }
}

/// 通过唯一原语 `emit_splitter_bar` 发射抽屉外边缘拖拽柄（贴边对齐、无抓手、`idle_visible = true`）。
///
/// 覆盖 Elements / Performance / Console / Frame / VRAM 全部 5 类面板；`Undocked` 模式下跳过。
pub(super) fn emit_dock_resize_splitter(
    layout: &DevToolsPanelLayout,
    state: &DevToolsState,
    z: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let rect = layout.resize_handle_rect;
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 || state.dock == DevToolsDockSide::Undocked {
        return;
    }
    let (axis, align, value_now, value_min) = match state.dock {
        DevToolsDockSide::Right => (
            ScrollAxis::Horizontal,
            SplitterLineAlign::StartEdge,
            f64::from(layout.panel_rect.size.x),
            f64::from(DEVTOOLS_MIN_RIGHT_WIDTH),
        ),
        DevToolsDockSide::Left => (
            ScrollAxis::Horizontal,
            SplitterLineAlign::EndEdge,
            f64::from(layout.panel_rect.size.x),
            f64::from(DEVTOOLS_MIN_LEFT_WIDTH),
        ),
        DevToolsDockSide::Bottom => (
            ScrollAxis::Vertical,
            SplitterLineAlign::StartEdge,
            f64::from(layout.panel_rect.size.y),
            f64::from(DEVTOOLS_MIN_BOTTOM_HEIGHT),
        ),
        DevToolsDockSide::Undocked => return,
    };
    let value_max = (value_now * 2.0).max(value_min + 400.0);
    let key = devtools_resize_handle_key();
    let hovered = state.hovered_key == Some(key);
    let phase = if state.resizing {
        PointerPhase::Pressed
    } else if hovered {
        PointerPhase::Hovered
    } else {
        PointerPhase::Idle
    };
    let desc = SplitterBarDesc::new(rect, axis)
        .with_align(align)
        .with_grip_style(SplitGripStyle::None)
        .with_idle_visible(true)
        .with_hit_layer(DEBUG_LAYER)
        .with_z(z)
        .with_a11y_label("Resize DevTools panel")
        .with_numeric_range(
            value_now,
            value_min,
            value_max,
            Some(f64::from(DEVTOOLS_RESIZE_KEYBOARD_STEP_PX)),
        )
        .with_value_text(format!("{:.0} px", value_now.round()));
    let bar_state = SplitterBarState {
        dragging: state.resizing,
        snapped: false,
        drag_origin: None,
    };
    let control = ControlState {
        phase,
        focus_visible: true,
        ..ControlState::default()
    };
    let fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_splitter_bar(key, &desc, bar_state, control, z)
    };
    emitter.focus_payload.extend(fp);
}

/// 通过唯一原语 `emit_splitter_bar` 发射面板内部分割条（`Center` 对齐、`Dots` 抓手、`idle_visible = true`）。
///
/// 覆盖 Elements（树/详情）、VRAM（列表/预览）与 Frame（左/右双分割条）。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_internal_splitter(
    key: u64,
    rect: Rect,
    axis: ScrollAxis,
    hovered: bool,
    dragging: bool,
    a11y_label: &str,
    numeric_range: (f64, f64, f64, Option<f64>),
    z: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
        return;
    }
    let phase = if dragging {
        PointerPhase::Pressed
    } else if hovered {
        PointerPhase::Hovered
    } else {
        PointerPhase::Idle
    };
    let (value_now, value_min, value_max, value_step) = numeric_range;
    let desc = SplitterBarDesc::new(rect, axis)
        .with_align(SplitterLineAlign::Center)
        .with_grip_style(SplitGripStyle::Dots)
        .with_idle_visible(true)
        .with_hit_layer(DEBUG_LAYER)
        .with_z(z)
        .with_a11y_label(a11y_label)
        .with_numeric_range(value_now, value_min, value_max, value_step);
    let bar_state = SplitterBarState {
        dragging,
        snapped: false,
        drag_origin: None,
    };
    let control = ControlState {
        phase,
        focus_visible: true,
        ..ControlState::default()
    };
    let fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_splitter_bar(key, &desc, bar_state, control, z)
    };
    emitter.focus_payload.extend(fp);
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

/// 构造 DevTools 激活态软主色按钮令牌（`PRIMARY_SOFT` 填充 + `PRIMARY` 前景，无外描边）。
#[must_use]
pub(super) fn soft_primary_button_tokens() -> ButtonTokens {
    ButtonTokens {
        fill: Token::PRIMARY_SOFT,
        fill_hover: Token::PRIMARY_SOFT,
        fill_pressed: Token::PRIMARY_SOFT,
        fill_disabled: Token::DISABLED,
        border: Token::NONE,
        label: Token::PRIMARY,
        label_disabled: Token::ON_DISABLED,
        focus_ring: Token::FOCUS_RING,
    }
}

/// 构造 DevTools 激活态错误色按钮令牌（`ERROR_SOFT` 填充 + `ERROR` 前景，无外描边）。
#[must_use]
pub(super) fn soft_danger_button_tokens() -> ButtonTokens {
    ButtonTokens {
        fill: Token::ERROR_SOFT,
        fill_hover: Token::ERROR_SOFT,
        fill_pressed: Token::ERROR_SOFT,
        fill_disabled: Token::DISABLED,
        border: Token::NONE,
        label: Token::ERROR,
        label_disabled: Token::ON_DISABLED,
        focus_ring: Token::FOCUS_RING,
    }
}

/// 通过 [`DevToolsWidgetAdapter`] 发射框架原生 `Button`（自动兼容 `TextCtx` 与测试 `shaper` 探针）。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_native_button(
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    key: u64,
    desc: &ButtonDesc,
    state: ControlState,
    label: &str,
    font_size: f32,
    weight: u16,
    z_base: u16,
    hit_clip: Option<ClipRect>,
) {
    let mut glyphs = if label.is_empty() {
        Vec::new()
    } else {
        emitter.shape_line(
            label,
            Rect::new(
                0.0,
                0.0,
                desc.rect.width().max(1.0),
                desc.rect.height().max(1.0),
            ),
            font_size,
            weight,
            AlignX::Left,
            AlignY::Top,
        )
    };
    let fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_button_with_glyphs(key, desc, state, &mut glyphs, z_base, hit_clip)
    };
    emitter.focus_payload.extend(fp);
}

/// 通过 [`DevToolsWidgetAdapter`] 以显式颜色令牌发射框架原生 `Button`。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_native_button_with_tokens(
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    key: u64,
    desc: &ButtonDesc,
    state: ControlState,
    tokens: ButtonTokens,
    label: &str,
    font_size: f32,
    weight: u16,
    z_base: u16,
    hit_clip: Option<ClipRect>,
) {
    let mut glyphs = if label.is_empty() {
        Vec::new()
    } else {
        emitter.shape_line(
            label,
            Rect::new(
                0.0,
                0.0,
                desc.rect.width().max(1.0),
                desc.rect.height().max(1.0),
            ),
            font_size,
            weight,
            AlignX::Left,
            AlignY::Top,
        )
    };
    let fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_button_with_tokens_and_glyphs(
            key,
            desc,
            state,
            tokens,
            &mut glyphs,
            z_base,
            hit_clip,
        )
    };
    emitter.focus_payload.extend(fp);
}

/// 通过 [`DevToolsWidgetAdapter`] 发射框架原生 `ToggleButton`。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_native_toggle_button(
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    key: u64,
    desc: &ToggleButtonDesc,
    pressed: bool,
    control: ControlState,
    label: &str,
    font_size: f32,
    weight: u16,
    z_base: u16,
    hit_clip: Option<ClipRect>,
) {
    let glyphs = if label.is_empty() {
        Vec::new()
    } else {
        emitter.shape_line(
            label,
            desc.rect,
            font_size,
            weight,
            AlignX::Center,
            AlignY::Middle,
        )
    };
    let toggle_state = ToggleButtonState::new(pressed);
    let fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_toggle_button_with_glyphs(
            key,
            desc,
            &toggle_state,
            control,
            &glyphs,
            z_base,
            hit_clip,
        )
    };
    emitter.focus_payload.extend(fp);
}

/// 通过 [`DevToolsWidgetAdapter`] 发射框架原生 `Badge`（自动居中字形并按真实宽度渲染）。
pub(super) fn emit_native_badge(
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    desc: &BadgeDesc,
    label: &str,
    font_size: f32,
    weight: u16,
    z_base: u16,
) {
    let glyphs = if label.is_empty() {
        Vec::new()
    } else {
        emitter.shape_line(
            label,
            desc.rect,
            font_size,
            weight,
            AlignX::Center,
            AlignY::Middle,
        )
    };
    let fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_badge_with_glyphs(desc, &glyphs, z_base)
    };
    emitter.focus_payload.extend(fp);
}

/// 通过 [`DevToolsWidgetAdapter`] 发射框架原生 `TextInput`。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_native_text_input(
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    key: u64,
    desc: &TextInputDesc,
    control: ControlState,
    edit: &TextEditState,
    visual: &TextInputVisual,
    display_text: &str,
    text_rect: Rect,
    font_size: f32,
    weight: u16,
    z_base: u16,
    hit_clip: Option<ClipRect>,
) {
    let mut glyphs = if display_text.is_empty() {
        Vec::new()
    } else {
        emitter.shape_line(
            display_text,
            text_rect,
            font_size,
            weight,
            AlignX::Left,
            AlignY::Middle,
        )
    };
    let fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_text_input_with_glyphs(
            key,
            desc,
            control,
            edit,
            visual,
            &mut glyphs,
            z_base,
            hit_clip,
        )
    };
    emitter.focus_payload.extend(fp);
}

/// 通过 [`DevToolsWidgetAdapter`] 发射框架原生 `Toast`（不透明浮层底板、严重级别状态条与预塑形字形）。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_native_toast(
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    node: u64,
    entry: &unbound_widgets::ToastEntry,
    rect: Rect,
    text: &str,
    font_size: f32,
    weight: u16,
    z_base: u16,
) {
    // 使用 ToastEntry::content_rect 避开左侧 16px 语义图标与右侧关闭按钮区。
    let content = entry.content_rect(rect);
    let text_rect = Rect::new(content.origin.x, rect.origin.y, content.size.x, rect.size.y);
    let glyphs = if text.is_empty() {
        Vec::new()
    } else {
        emitter.shape_line(
            text,
            text_rect,
            font_size,
            weight,
            AlignX::Left,
            AlignY::Middle,
        )
    };
    let fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_toast_with_glyphs(node, entry, rect, &glyphs, ControlState::default(), z_base)
    };
    emitter.focus_payload.extend(fp);
}

/// 通过 [`DevToolsWidgetAdapter`] 发射框架原生自动换行且不越框的 `Tooltip`。
pub(super) fn emit_native_tooltip(
    anchor_key: u64,
    anchor_rect: Rect,
    label: &str,
    bounds: Rect,
    z_tip: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    if label.is_empty() || anchor_rect.size.x <= 0.0 || anchor_rect.size.y <= 0.0 {
        return;
    }
    let tooltip_node = anchor_key.wrapping_add(0x0000_0000_0090_0000);
    let max_bubble_w =
        (bounds.size.x - 16.0).clamp(96.0, unbound_widgets::tooltip::TOOLTIP_MAX_WIDTH);
    let max_text_w = (max_bubble_w - 18.0).max(64.0);
    let lines = super::widget_adapter::wrap_text_lines(
        emitter.text_ctx_mut(),
        label,
        unbound_widgets::tooltip::TOOLTIP_FONT_SIZE,
        500,
        max_text_w,
    );
    if lines.is_empty() {
        return;
    }
    let mut widest = 0.0_f32;
    for line in &lines {
        let w = emitter.measure_width(line, unbound_widgets::tooltip::TOOLTIP_FONT_SIZE, 500);
        widest = widest.max(w);
    }
    let content_w = widest.ceil().clamp(24.0, max_text_w);
    let content_h = (lines.len() as f32) * unbound_widgets::tooltip::TOOLTIP_LINE_HEIGHT;
    let desc =
        unbound_widgets::TooltipDesc::rich(anchor_rect, bounds, Vec2::new(content_w, content_h))
            .with_label(label)
            .with_placement(unbound_widgets::overlay::Placement::Bottom)
            .with_max_width(max_bubble_w);
    let layout = desc.layout();
    let tip_fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        let (_entry, fp) = adapter.emit_tooltip(
            tooltip_node,
            anchor_key,
            &desc,
            ControlState::default(),
            z_tip,
        );
        fp
    };
    emitter.focus_payload.extend(tip_fp);
    let text_z = z_tip
        .saturating_add(4)
        .clamp(DEVTOOLS_PANEL_Z_BASE, DEVTOOLS_PANEL_Z_MAX);
    for (idx, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let line_rect = Rect::new(
            layout.content_rect.origin.x,
            layout.content_rect.origin.y
                + (idx as f32) * unbound_widgets::tooltip::TOOLTIP_LINE_HEIGHT,
            layout.content_rect.size.x,
            unbound_widgets::tooltip::TOOLTIP_LINE_HEIGHT,
        );
        emitter.push_plain(
            out,
            line,
            line_rect,
            unbound_widgets::tooltip::TOOLTIP_FONT_SIZE,
            500,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_PRIMARY,
            text_z,
        );
    }
}

/// 通过原生 `Button` 发射无边框 Fluent 2 Subtle 风格图标按钮，并注册 Tooltip 锚点。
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
    _z_icon: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltip_targets: &mut Vec<(u64, Rect, &'static str)>,
) {
    let desc = ButtonDesc::new(rect, "")
        .with_variant(ButtonVariant::Subtle)
        .with_shell_icon(icon)
        .with_icon_size(icon_size)
        .with_radius(4.0);
    let control = ControlState {
        phase: if menu_open || hovered {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        },
        ..ControlState::default()
    };
    if active {
        emit_native_button_with_tokens(
            out,
            emitter,
            key,
            &desc,
            control,
            soft_primary_button_tokens(),
            "",
            11.0,
            500,
            z_bg + 2,
            None,
        );
    } else {
        let mut tokens = ButtonVariant::Subtle.tokens();
        tokens.label = if menu_open || hovered {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        emit_native_button_with_tokens(
            out,
            emitter,
            key,
            &desc,
            control,
            tokens,
            "",
            11.0,
            500,
            z_bg + 2,
            None,
        );
    }
    tooltip_targets.push((key, rect, tooltip));
}

/// 发射 Fluent 2 风格顶部工具栏（左侧 Pick + 顶层面板 Tab，右侧 Subtle 工具图标组 + Close）。
///
/// 顶栏下拉菜单锚点集合（停靠菜单、目标窗口菜单、末位 `+` 面板菜单及 Tab 栏区域）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(super) struct ToolbarEmitAnchors {
    pub dock_btn_rect: Rect,
    pub target_btn_rect: Rect,
    pub add_tab_btn_rect: Rect,
    pub panel_tabs_rect: Rect,
}

/// 依据顶部工具栏几何与当前 `DevToolsState` 估算顶部面板 `Tabs` 可用区域矩形（供水平滚轮单源复用）。
#[must_use]
pub fn estimate_panel_tabs_rect(toolbar_rect: Rect, state: &DevToolsState) -> Rect {
    if toolbar_rect.size.x <= 2.0 || toolbar_rect.size.y <= 2.0 {
        return Rect::ZERO;
    }
    let ultra_narrow = toolbar_rect.size.x < 280.0;
    let pad_x = if ultra_narrow { 3.0 } else { 6.0 };
    let gap = if ultra_narrow { 2.0 } else { 3.0 };
    let icon_btn_w = if ultra_narrow { 20.0 } else { 26.0 };
    let mut right_cursor = toolbar_rect.max().x - pad_x;
    // 1. Close
    right_cursor = (right_cursor - icon_btn_w).max(toolbar_rect.origin.x) - gap;
    // 2. Dock
    let dock_w = if ultra_narrow { 22.0 } else { 34.0 };
    right_cursor = (right_cursor - dock_w).max(toolbar_rect.origin.x) - gap;
    // 3. Target Window
    if state.target_windows.len() > 1 || state.dock == DevToolsDockSide::Undocked {
        let target_w = if toolbar_rect.size.x >= 480.0 {
            96.0
        } else if ultra_narrow {
            22.0
        } else {
            32.0
        };
        right_cursor = (right_cursor - target_w).max(toolbar_rect.origin.x) - gap;
    }
    // 4. Elements-only Health + BoxModel + divider
    if state.active_panel == DevToolsPanel::Elements {
        let div_margin = if ultra_narrow { 2.0 } else { 3.0 };
        right_cursor = (right_cursor - div_margin * 2.0 - 1.0 - icon_btn_w * 2.0 - gap * 2.0)
            .max(toolbar_rect.origin.x);
    }
    let left_limit = right_cursor.max(toolbar_rect.origin.x + pad_x);
    let sep_pad = if ultra_narrow { 2.0 } else { 4.0 };
    let mut cur_x = toolbar_rect.origin.x + pad_x + icon_btn_w + gap + icon_btn_w;
    if cur_x + sep_pad * 2.0 + 1.0 < left_limit {
        cur_x += sep_pad * 2.0 + 1.0;
    }
    Rect::new(
        cur_x,
        toolbar_rect.origin.y,
        (left_limit - cur_x).max(0.0),
        toolbar_rect.size.y,
    )
}

/// 构建 DevTools 顶部面板栏的原生 [`TabsDesc`]（供渲染与水平滚轮溢出计算共享同一真源）。
#[must_use]
pub fn build_panel_tabs_desc(
    tabs_rect: Rect,
    toolbar_width: f32,
    state: &DevToolsState,
    unread_error_count: u32,
    unread_warn_count: u32,
) -> (TabsDesc, Vec<DevToolsPanel>) {
    let strings = &DevToolsStrings::for_locale(state.locale);
    let panels = state.normalized_open_panels();
    let closable = panels.len() > 1;
    let ultra_narrow = toolbar_width < 280.0;
    let min_width = if ultra_narrow { 56.0 } else { 72.0 };
    let show_icons = toolbar_width >= 440.0;
    let console_badge_count = if unread_error_count > 0 {
        unread_error_count
    } else {
        unread_warn_count
    };
    let badge_token = if unread_error_count > 0 {
        Token::ERROR
    } else {
        Token::WARNING
    };
    let items: Vec<TabItem> = panels
        .iter()
        .copied()
        .map(|panel| {
            let mut item = TabItem::new(
                devtools_panel_tab_key(panel),
                panel.localized_label(strings),
            );
            if !closable {
                item = item.fixed();
            }
            if show_icons {
                item = item.with_icon(panel.icon());
            }
            if panel == DevToolsPanel::Console
                && console_badge_count > 0
                && show_icons
                && ultra_narrow
            {
                item = item.with_icon_badge(Some((FluentIcon::Dot, Some(badge_token))));
            }
            item
        })
        .collect();
    let mut desc = TabsDesc::new(tabs_rect, &[])
        .with_items(items)
        .with_style(TabViewStyle::ShellChrome)
        .with_shell_bottom_divider(true)
        .with_width_mode(TabWidthMode::Adaptive {
            min_width,
            max_width: 144.0,
        })
        .with_addable(true);
    desc.closable = closable;
    (desc, panels)
}

/// 供 `frame_emit.rs` 等独立面板复用的统一顶部工具栏发射入口。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_top_panel_toolbar(
    toolbar_rect: Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltip_targets: &mut Vec<(u64, Rect, &'static str)>,
) -> ToolbarEmitAnchors {
    emit_toolbar(
        &toolbar_rect,
        snapshot,
        state,
        z_bg,
        z_text,
        out,
        emitter,
        tooltip_targets,
    )
}

#[expect(clippy::too_many_arguments)]
fn emit_toolbar(
    toolbar_rect: &Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
    tooltip_targets: &mut Vec<(u64, Rect, &'static str)>,
) -> ToolbarEmitAnchors {
    if toolbar_rect.size.x <= 2.0 || toolbar_rect.size.y <= 2.0 {
        return ToolbarEmitAnchors::default();
    }

    // 顶栏底板（SURFACE_SUNKEN），使紧凑 ShellChrome 激活标签卡片在亮/暗色模式下均有清晰阶梯对比。
    out.primitives
        .push(surface(*toolbar_rect, 0.0, Token::SURFACE_SUNKEN, z_bg));

    let strings = &DevToolsStrings::for_locale(state.locale);
    let ultra_narrow = toolbar_rect.size.x < 280.0;
    let pad_x = if ultra_narrow { 3.0 } else { 6.0 };
    let gap = if ultra_narrow { 2.0 } else { 3.0 };
    let icon_btn_w = if ultra_narrow { 20.0 } else { 26.0 };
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
        emitter,
        tooltip_targets,
    );
    right_cursor = close_rect.origin.x - gap;

    // 2. Dock 停靠菜单按钮（当前停靠方向图标 + 小号 ChevronDown，彻底移除 ASCII " v"）。
    let show_dock_chevron = !ultra_narrow;
    let dock_w = if show_dock_chevron { 34.0 } else { 22.0 };
    let dock_btn_rect = Rect::new(
        (right_cursor - dock_w).max(toolbar_rect.origin.x),
        btn_y,
        dock_w,
        icon_btn_h,
    );
    let dock_key = devtools_dock_toggle_key();
    let dock_hovered = is_hovered(dock_key);
    let dock_desc = ButtonDesc::new(dock_btn_rect, "")
        .with_variant(ButtonVariant::Subtle)
        .with_shell_icon(dock_side_icon(state.dock))
        .with_icon_size(14.0)
        .with_dropdown_chevron(show_dock_chevron)
        .with_radius(4.0);
    let mut dock_tokens = ButtonVariant::Subtle.tokens();
    dock_tokens.label = if state.dock_menu_open || dock_hovered {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    emit_native_button_with_tokens(
        out,
        emitter,
        dock_key,
        &dock_desc,
        ControlState {
            phase: if state.dock_menu_open || dock_hovered {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            ..ControlState::default()
        },
        dock_tokens,
        "",
        11.0,
        500,
        z_bg + 2,
        None,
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
            (emitter.measure_width(&target_label, 10.5, 500) + 34.0).clamp(72.0, 142.0)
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
        let target_desc = ButtonDesc::new(
            target_btn_rect,
            if wide_target {
                target_label.as_str()
            } else {
                ""
            },
        )
        .with_variant(ButtonVariant::Subtle)
        .with_shell_icon(FluentIcon::Window)
        .with_icon_size(if wide_target { 13.0 } else { 14.0 })
        .with_dropdown_chevron(!ultra_narrow)
        .with_radius(4.0);
        let mut target_tokens = ButtonVariant::Subtle.tokens();
        target_tokens.label = if state.target_menu_open || target_hovered {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        emit_native_button_with_tokens(
            out,
            emitter,
            target_key,
            &target_desc,
            ControlState {
                phase: if state.target_menu_open || target_hovered {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            target_tokens,
            if wide_target {
                target_label.as_str()
            } else {
                ""
            },
            11.0,
            500,
            z_bg + 2,
            None,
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
            emitter,
            tooltip_targets,
        );
        if !snapshot.violations.is_empty() {
            let badge_rect = Rect::new(
                (health_rect.max().x - 11.0).max(health_rect.origin.x),
                health_rect.origin.y + 1.0,
                11.0_f32.min(health_rect.size.x),
                11.0_f32.min(health_rect.size.y),
            );
            let badge_desc = BadgeDesc::new(badge_rect, "Violations")
                .variant(BadgeVariant::Error)
                .with_dot();
            emit_native_badge(out, emitter, &badge_desc, "", 9.0, 600, z_text + 1);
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
            emitter,
            tooltip_targets,
        );
        right_cursor = box_rect.origin.x - gap;
    }

    // 5. 瞬态 Copied 提示标签（4px 圆角中性柔底 + 微描边，有足够弹性空间时显示）。
    if let Some((msg, ttl)) = state.copy_feedback.as_ref()
        && *ttl > 0
        && !msg.is_empty()
    {
        let pill_w = (emitter.measure_width(msg, 10.5, 500) + 14.0).clamp(44.0, 88.0);
        let pill_x = right_cursor - pill_w;
        if pill_x > toolbar_rect.origin.x + pad_x + 150.0 {
            let pill_h = (icon_btn_h - 4.0).max(16.0);
            let pill_y = toolbar_rect.origin.y + (toolbar_rect.size.y - pill_h) * 0.5;
            let pill_rect = Rect::new(pill_x, pill_y, pill_w, pill_h);
            let badge_desc = BadgeDesc::new(pill_rect, msg).subtle_rect();
            emit_native_badge(out, emitter, &badge_desc, msg, 10.5, 500, z_bg + 2);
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
        state.pick_mode.is_element(),
        false,
        is_hovered(pick_key),
        strings.tooltip_pick,
        z_bg,
        z_text,
        out,
        emitter,
        tooltip_targets,
    );
    cur_x = pick_rect.max().x + gap;

    // 1b. 3D 爆炸视图开关图标按钮（紧邻 Pick 右侧，遵守 ADR-0078 单色 FluentIcon::Package）。
    let exploded_key = devtools_exploded_view_button_key();
    let exploded_rect = Rect::new(cur_x, btn_y, icon_btn_w, icon_btn_h);
    emit_toolbar_icon_button(
        exploded_key,
        exploded_rect,
        FluentIcon::Package,
        15.0,
        state.exploded_view_active,
        false,
        is_hovered(exploded_key),
        strings.tooltip_exploded_view,
        z_bg,
        z_text,
        out,
        emitter,
        tooltip_targets,
    );
    cur_x = exploded_rect.max().x + gap;

    // 1c. 审查拦截锁开关图标按钮（单色 FluentIcon::Lock，显式切换视口事件拦截态）。
    let intercept_key = crate::devtools_inspect_intercept_button_key();
    let intercept_rect = Rect::new(cur_x, btn_y, icon_btn_w, icon_btn_h);
    emit_toolbar_icon_button(
        intercept_key,
        intercept_rect,
        FluentIcon::Lock,
        15.0,
        state.inspect_intercept_mode,
        false,
        is_hovered(intercept_key),
        strings.tooltip_inspect_intercept,
        z_bg,
        z_text,
        out,
        emitter,
        tooltip_targets,
    );
    cur_x = intercept_rect.max().x;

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

    // 3. 原生组件化顶层面板 Tab 栏（经由 DevToolsWidgetAdapter::emit_panel_tabs 复用 tabs.rs：
    //    紧凑 TabViewStyle::ShellChrome + shell_bottom_divider + Adaptive 自适应宽度 + 36px 零膨胀 + 末位 `+` 菜单 + 水平溢出滚轮）。
    let avail_tabs = (left_limit - cur_x).max(0.0);
    let panel_tabs_rect = Rect::new(
        cur_x,
        toolbar_rect.origin.y,
        avail_tabs,
        toolbar_rect.size.y,
    );
    // 工具栏底边 1px DIVIDER 仅覆盖标签区左右两侧，标签区内部由 shell_bottom_divider 绕过激活卡片与外凹角无缝衔接。
    let divider_y = toolbar_rect.max().y - 1.0;
    if panel_tabs_rect.size.x <= 2.0 {
        out.primitives.push(surface(
            Rect::new(toolbar_rect.origin.x, divider_y, toolbar_rect.size.x, 1.0),
            0.0,
            Token::DIVIDER,
            z_bg + 1,
        ));
    } else {
        let left_div_w = (panel_tabs_rect.origin.x - toolbar_rect.origin.x).max(0.0);
        if left_div_w > 0.0 {
            out.primitives.push(surface(
                Rect::new(toolbar_rect.origin.x, divider_y, left_div_w, 1.0),
                0.0,
                Token::DIVIDER,
                z_bg + 1,
            ));
        }
        let right_div_x = panel_tabs_rect.max().x;
        let right_div_w = (toolbar_rect.max().x - right_div_x).max(0.0);
        if right_div_w > 0.0 {
            out.primitives.push(surface(
                Rect::new(right_div_x, divider_y, right_div_w, 1.0),
                0.0,
                Token::DIVIDER,
                z_bg + 1,
            ));
        }
    }
    let unread_err = snapshot.console_stats.unread_error_count;
    let unread_warn = snapshot.console_stats.unread_warn_count;
    let console_badge_count = if unread_err > 0 {
        unread_err
    } else {
        unread_warn
    };
    let console_badge_text = if console_badge_count > 99 {
        "99+".to_owned()
    } else if console_badge_count > 0 {
        console_badge_count.to_string()
    } else {
        String::new()
    };
    let console_badge_w = if console_badge_count > 0 && toolbar_rect.size.x >= 280.0 {
        (emitter.measure_width(&console_badge_text, 9.5, 700) + 10.0)
            .ceil()
            .clamp(18.0, 32.0)
    } else {
        0.0
    };

    let (mut tabs_desc, open_panels) = build_panel_tabs_desc(
        panel_tabs_rect,
        toolbar_rect.size.x,
        state,
        unread_err,
        unread_warn,
    );
    let mut tabs_state = state.panel_tabs_state.clone();
    tabs_state.active = state.active_panel_tab_index();
    tabs_state.scroll_x = tabs_state.scroll_x.clamp(0.0, tabs_desc.max_scroll());
    if !open_panels.is_empty() {
        let raw_r = tabs_desc.raw_tab_rect(tabs_state.active, tabs_state.scroll_x);
        let strip_left = tabs_desc.raw_tab_rect(0, 0.0).origin.x;
        let strip_right = strip_left + tabs_desc.strip_width();
        if raw_r.max().x > strip_right {
            tabs_state.scroll_x = (tabs_state.scroll_x + (raw_r.max().x - strip_right))
                .clamp(0.0, tabs_desc.max_scroll());
        } else if raw_r.origin.x < strip_left {
            tabs_state.scroll_x = (tabs_state.scroll_x - (strip_left - raw_r.origin.x))
                .clamp(0.0, tabs_desc.max_scroll());
        }
    }
    tabs_state.snap(&tabs_desc);

    // 极窄宽下若 Console 带未读角标且具备前置图标，退化为 TabItem::with_icon_badge 图标角标；
    // 判定阈值显式计入左侧内边距(8px) + 前置图标(12+4px) + 标题实测宽 + 4px 安全间距，杜绝胶囊叠字。
    let console_label_w = emitter.measure_width(strings.panel_console, 11.5, 500);
    let mut console_uses_icon_badge = false;
    let mut console_fits_pill = false;
    if console_badge_count > 0
        && let Some(console_idx) = open_panels
            .iter()
            .position(|&p| p == DevToolsPanel::Console)
    {
        let tab_r = tabs_desc.tab_rect(console_idx, tabs_state.scroll_x);
        let right_edge = tabs_desc
            .close_rect(console_idx, tabs_state.scroll_x)
            .map_or(tab_r.max().x - 4.0, |cr| cr.origin.x - 3.0);
        let icon_reserve = if tabs_desc.items[console_idx].icon.is_some() {
            16.0
        } else {
            0.0
        };
        let min_pill_span = 8.0 + icon_reserve + console_label_w + 4.0 + console_badge_w;
        console_fits_pill = console_badge_w > 0.0
            && tab_r.width() >= 72.0
            && (right_edge - tab_r.origin.x) >= min_pill_span;
        if !console_fits_pill && tabs_desc.items[console_idx].icon.is_some() {
            let badge_token = if unread_err > 0 {
                Token::ERROR
            } else {
                Token::WARNING
            };
            tabs_desc.items[console_idx].icon_badge = Some((FluentIcon::Dot, Some(badge_token)));
            console_uses_icon_badge = true;
        }
    }

    let add_btn_key = devtools_panel_add_button_key();
    let add_control = ControlState {
        phase: if state.panel_add_menu_open || is_hovered(add_btn_key) {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        },
        ..ControlState::default()
    };
    let tabs_fp = if emitter.text_ctx_mut().is_some() {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_panel_tabs(
            devtools_panel_tabs_strip_key(),
            &tabs_desc,
            &tabs_state,
            &open_panels,
            |idx| {
                let key = devtools_panel_tab_key(open_panels[idx]);
                ControlState {
                    phase: if is_hovered(key) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                }
            },
            |idx| {
                let key = devtools_panel_tab_close_key(open_panels[idx]);
                ControlState {
                    phase: if is_hovered(key) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                }
            },
            add_control,
            z_bg + 2,
        )
    } else {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, None, surface_ctx);
        adapter.emit_panel_tabs_with_shaper(
            devtools_panel_tabs_strip_key(),
            &tabs_desc,
            &tabs_state,
            &open_panels,
            |idx| {
                let key = devtools_panel_tab_key(open_panels[idx]);
                ControlState {
                    phase: if is_hovered(key) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                }
            },
            |idx| {
                let key = devtools_panel_tab_close_key(open_panels[idx]);
                ControlState {
                    phase: if is_hovered(key) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                }
            },
            add_control,
            z_bg + 2,
            |text, rect, size, weight, ax, ay| emitter.shape_line(text, rect, size, weight, ax, ay),
        )
    };
    emitter.focus_payload.extend(tabs_fp);

    // 注册各标签关闭按钮与末位 `+` 按钮 Tooltip，并提取 `+` 按钮锚点矩形。
    for (idx, &panel) in open_panels.iter().enumerate() {
        if let Some(cr) = tabs_desc.close_rect(idx, tabs_state.scroll_x) {
            tooltip_targets.push((
                devtools_panel_tab_close_key(panel),
                cr,
                strings.tooltip_panel_close,
            ));
        }
    }
    let add_tab_btn_rect = tabs_desc
        .trailing_action_rects_scrolled(tabs_state.scroll_x)
        .into_iter()
        .find_map(|(action, rect)| matches!(action, TabStripAction::NewTab { .. }).then_some(rect))
        .unwrap_or(Rect::ZERO);
    if add_tab_btn_rect.size.x > 0.0 && add_tab_btn_rect.size.y > 0.0 {
        tooltip_targets.push((add_btn_key, add_tab_btn_rect, strings.tooltip_panel_add));
    }

    // Console 未读计数角标：常规宽度叠加原生 BadgeDesc 胶囊于 tab_rect 与 close_rect 间隙，
    // 极窄无图标宽度退化为紧凑圆点角标。
    if console_badge_count > 0
        && !console_uses_icon_badge
        && let Some(console_idx) = open_panels
            .iter()
            .position(|&p| p == DevToolsPanel::Console)
    {
        let tab_r = tabs_desc.tab_rect(console_idx, tabs_state.scroll_x);
        if tab_r.width() > 0.0 {
            let variant = if unread_err > 0 {
                BadgeVariant::Error
            } else {
                BadgeVariant::Warning
            };
            let right_edge = tabs_desc
                .close_rect(console_idx, tabs_state.scroll_x)
                .map_or(tab_r.max().x - 4.0, |cr| cr.origin.x - 3.0);
            if console_fits_pill {
                let bh = 16.0;
                let badge_rect = Rect::new(
                    (right_edge - console_badge_w).max(tab_r.origin.x),
                    tab_r.origin.y + (tab_r.size.y - bh) * 0.5,
                    console_badge_w,
                    bh,
                );
                let badge_desc = BadgeDesc::new(badge_rect, &console_badge_text).variant(variant);
                emit_native_badge(
                    out,
                    emitter,
                    &badge_desc,
                    &console_badge_text,
                    9.5,
                    700,
                    z_text + 1,
                );
            } else {
                let dot_rect = Rect::new(
                    (right_edge - 8.0).max(tab_r.origin.x),
                    tab_r.origin.y + 3.0,
                    10.0,
                    10.0,
                );
                let badge_desc = BadgeDesc::new(dot_rect, &console_badge_text)
                    .variant(variant)
                    .with_dot();
                emit_native_badge(out, emitter, &badge_desc, "", 9.0, 600, z_text + 1);
            }
        }
    }

    ToolbarEmitAnchors {
        dock_btn_rect,
        target_btn_rect,
        add_tab_btn_rect,
        panel_tabs_rect,
    }
}

/// 统一发射当前激活的顶栏下拉菜单（Dock / TargetWindow / `+` PanelAddMenu 互斥）。
pub(super) fn emit_toolbar_active_dropdown(
    state: &DevToolsState,
    anchors: ToolbarEmitAnchors,
    viewport: Vec2,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    if state.dock_menu_open {
        let anchor = Vec2::new(
            anchors.dock_btn_rect.origin.x,
            anchors.dock_btn_rect.max().y + 2.0,
        );
        emit_dock_dropdown_menu(state, anchor, viewport, z_menu, out, emitter);
    } else if state.target_menu_open && !state.target_windows.is_empty() {
        let anchor = Vec2::new(
            anchors.target_btn_rect.origin.x,
            anchors.target_btn_rect.max().y + 2.0,
        );
        emit_target_window_dropdown_menu(state, anchor, viewport, z_menu, out, emitter);
    } else if state.panel_add_menu_open {
        let anchor = Vec2::new(
            anchors.add_tab_btn_rect.origin.x,
            anchors.add_tab_btn_rect.max().y + 2.0,
        );
        emit_panel_add_dropdown_menu(state, anchor, viewport, z_menu, out, emitter);
    }
}

/// 发射顶栏末位 `+` 按钮弹出的 5 面板勾选菜单（原生 `MenuDesc`，含图标、勾选态与末项禁取消保护）。
pub(super) fn emit_panel_add_dropdown_menu(
    state: &DevToolsState,
    anchor: Vec2,
    viewport: Vec2,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let strings = &DevToolsStrings::for_locale(state.locale);
    let open_panels = state.normalized_open_panels();
    let only_one_open = open_panels.len() <= 1;
    let items: Vec<(u64, String, bool, bool, Option<FluentIcon>)> = DevToolsPanel::ALL
        .iter()
        .copied()
        .map(|panel| {
            let checked = open_panels.contains(&panel);
            let enabled = !(checked && only_one_open);
            (
                devtools_panel_add_menu_item_key(panel),
                panel.localized_label(strings).to_owned(),
                checked,
                enabled,
                Some(panel.icon()),
            )
        })
        .collect();
    emit_toolbar_dropdown_list_with_enabled(
        devtools_panel_add_menu_key(),
        &items,
        state.hovered_key,
        anchor,
        viewport,
        168.0,
        z_menu,
        out,
        emitter,
    );
}

/// 发射工具栏停靠模式下拉菜单（Undock / Left / Bottom / Right，使用主题语义 Token 与矢量图标）。
pub(super) fn emit_dock_dropdown_menu(
    state: &DevToolsState,
    anchor: Vec2,
    viewport: Vec2,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let strings = &DevToolsStrings::for_locale(state.locale);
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
pub(super) fn emit_target_window_dropdown_menu(
    state: &DevToolsState,
    anchor: Vec2,
    viewport: Vec2,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let strings = &DevToolsStrings::for_locale(state.locale);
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

/// 通过原生不透明 `Menu` 发射工具栏下拉菜单（真实 `TextCtx` 测宽、实色底板零透底穿字、视口边界夹紧）。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_toolbar_dropdown_list(
    bg_key: u64,
    items: &[(u64, String, bool, Option<FluentIcon>)],
    hovered_key: Option<u64>,
    anchor: Vec2,
    viewport: Vec2,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let full: Vec<(u64, String, bool, bool, Option<FluentIcon>)> = items
        .iter()
        .map(|(k, l, active, icon)| (*k, l.clone(), *active, true, *icon))
        .collect();
    emit_toolbar_dropdown_list_with_enabled(
        bg_key,
        &full,
        hovered_key,
        anchor,
        viewport,
        184.0,
        z_menu,
        out,
        emitter,
    );
}

/// 通过原生 `Menu` 发射支持禁用项与自定义最小宽度的下拉菜单（统一经由 `SurfaceChrome::overlay` 解析材质）。
#[expect(clippy::too_many_arguments)]
pub(super) fn emit_toolbar_dropdown_list_with_enabled(
    bg_key: u64,
    items: &[(u64, String, bool, bool, Option<FluentIcon>)],
    hovered_key: Option<u64>,
    anchor: Vec2,
    viewport: Vec2,
    min_width: f32,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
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
    let max_label_w = items
        .iter()
        .map(|(_, label, _, _, _)| emitter.measure_width(label, 12.0, 500))
        .fold(0.0_f32, f32::max);
    let menu_w = (max_label_w + 84.0)
        .ceil()
        .clamp(min_width.max(88.0), 320.0)
        .min((vw - 8.0).max(88.0));
    let menu_h = MENU_PANEL_PADDING * 2.0 + (items.len() as f32) * DROPDOWN_ITEM_H;
    let max_x = (vw - menu_w - 4.0).max(4.0);
    let max_y = (vh - menu_h - 4.0).max(4.0);
    let ax = if anchor.x.is_finite() { anchor.x } else { 4.0 };
    let ay = if anchor.y.is_finite() { anchor.y } else { 4.0 };
    let menu_rect = Rect::new(ax.clamp(4.0, max_x), ay.clamp(4.0, max_y), menu_w, menu_h);

    let menu_items: Vec<MenuItem> = items
        .iter()
        .map(|(_, label, active, enabled, icon)| {
            let mut mi = MenuItem::action(label.clone()).checked(*active);
            if !*enabled {
                mi = mi.disabled();
            }
            if let Some(ic) = *icon {
                mi = mi.with_icon(unbound_widgets::WidgetIcon::fluent(ic));
            }
            mi
        })
        .collect();
    let desc = MenuDesc::new(menu_rect, menu_items).with_item_height(DROPDOWN_ITEM_H);
    let label_inset_x = desc.label_inset_x();
    let mut state = MenuState::default();
    let mut row_glyphs: Vec<Vec<GlyphQuad>> = Vec::with_capacity(items.len());
    let mut item_keys: Vec<Option<u64>> = Vec::with_capacity(items.len());
    for (idx, (item_key, label, active, enabled, _)) in items.iter().enumerate() {
        if *enabled && hovered_key == Some(*item_key) {
            state.highlighted = Some(idx);
        }
        let item_rect = desc.item_rect(idx);
        let text_rect = Rect::new(
            item_rect.origin.x + label_inset_x,
            item_rect.origin.y,
            (item_rect.size.x - label_inset_x - 10.0).max(0.0),
            item_rect.size.y,
        );
        row_glyphs.push(emitter.shape_line(
            label,
            text_rect,
            11.5,
            if *active { 600 } else { 400 },
            AlignX::Left,
            AlignY::Middle,
        ));
        item_keys.push(if *enabled { Some(*item_key) } else { None });
    }
    let rows: Vec<MenuItemRenderRow<'_>> = items
        .iter()
        .enumerate()
        .map(|(idx, (item_key, _, _, enabled, _))| MenuItemRenderRow {
            label_glyphs: &row_glyphs[idx],
            shortcut_glyphs: &[],
            phase: if *enabled && hovered_key == Some(*item_key) {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
        })
        .collect();
    let menu_fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        let (_entry, fp) = adapter.emit_menu_with_rows_and_keys(
            bg_key,
            bg_key,
            &desc,
            &state,
            ControlState::default(),
            &rows,
            &item_keys,
            z_menu,
        );
        fp
    };
    emitter.focus_payload.extend(menu_fp);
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
    emitter: &mut SpanTextEmitter<'_, '_>,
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
    let search_desc = TextInputDesc::new(input_rect)
        .with_placeholder(DevToolsStrings::for_locale(state.locale).search_placeholder);
    let search_visual = TextInputVisual::default();
    emit_native_text_input(
        out,
        emitter,
        devtools_search_box_key(),
        &search_desc,
        ControlState {
            phase: if input_hovered {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
            focused: state.search_focused,
            ..ControlState::default()
        },
        &state.search_edit,
        &search_visual,
        "",
        input_rect,
        11.0,
        400,
        z_bg + 2,
        None,
    );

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

    let strings = &DevToolsStrings::for_locale(state.locale);
    let has_query = !state.search_query().trim().is_empty();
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
            let btn_desc = ButtonDesc::new(btn_rect, "")
                .with_variant(ButtonVariant::Subtle)
                .with_shell_icon(icon)
                .with_icon_size(12.0)
                .with_radius(4.0);
            let mut tokens = ButtonVariant::Subtle.tokens();
            tokens.label = if hovered {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            };
            emit_native_button_with_tokens(
                out,
                emitter,
                btn_key,
                &btn_desc,
                ControlState {
                    phase: if hovered {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                },
                tokens,
                "",
                10.5,
                500,
                z_text + 1,
                None,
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

    let edit_text = state.search_edit.text();
    let (display_text, color) = if edit_text.is_empty() {
        (strings.search_placeholder, Token::TEXT_SECONDARY)
    } else {
        (edit_text, Token::TEXT_PRIMARY)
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
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> f32 {
    if tree_rect.size.x <= 2.0 || tree_rect.size.y <= 2.0 {
        return 0.0;
    }

    if visible_indices.is_empty() {
        let strings = &DevToolsStrings::for_locale(state.locale);
        let empty_msg = if state.search_query().trim().is_empty() {
            strings.tree_empty_no_nodes
        } else {
            strings.tree_empty_no_matches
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
        return tree_rect.size.x;
    }

    let strings = &DevToolsStrings::for_locale(state.locale);
    let desc = elements_tree_desc(*tree_rect, z_row);
    let (forest, _) = build_elements_tree_forest(snapshot, state);
    let mut view_state = state.elements_tree.clone();
    view_state.set_viewport_height(tree_rect.size.y);
    view_state.set_viewport_width(tree_rect.size.x);
    let search_active = !state.search_query().trim().is_empty();
    let mut expanded_keys = rustc_hash::FxHashSet::default();
    for node in &snapshot.nodes {
        if node.has_children && (search_active || state.is_node_expanded(node)) {
            expanded_keys.insert(node.key);
        }
    }
    view_state.sync_expanded(&expanded_keys);
    view_state.rebuild(&forest.roots, |pid| forest.children_of(pid));

    // 建立 node.key -> snapshot.nodes 索引，并为每一可见行预测真实内容宽度以驱动水平滚动条。
    let mut key_to_idx = rustc_hash::FxHashMap::default();
    for &node_idx in visible_indices {
        key_to_idx.insert(snapshot.nodes[node_idx].key, node_idx);
    }

    let font_size = desc.font_size();
    for &node_idx in visible_indices {
        let node = &snapshot.nodes[node_idx];
        let row_label = format_elements_row_full_label(node, state, strings);
        let label_w = emitter.measure_width(&row_label, font_size, 500);
        let badge_w =
            (format!("{}p", node.primitive_count).len() as f32 * 6.0 + 18.0).clamp(28.0, 56.0);
        let dots_w = (if node.has_violation { 12.0 } else { 0.0 })
            + (if state.has_any_override_for(node.key) {
                12.0
            } else {
                0.0
            });
        view_state.set_row_width(node.key, label_w + badge_w + dots_w + 16.0);
    }
    let content_width = view_state.content_width_for_desc(&desc);
    view_state.set_content_width(content_width);

    let max_scroll_y = (content_height - tree_rect.size.y).max(0.0);
    let raw_scroll_y = state.tree_scroll.offset().y;
    let scroll_y = if raw_scroll_y.is_finite() {
        raw_scroll_y.clamp(0.0, max_scroll_y)
    } else {
        0.0
    };
    view_state.set_scroll_offset(scroll_y);

    let scroll_x = view_state.scroll_offset_x().max(0.0);
    let visible_rows = view_state.visible_rows(&desc);
    let clip = ClipRect::new(*tree_rect);
    let mut selectable_entries: Vec<(Rect, String, String)> =
        Vec::with_capacity(visible_rows.len());

    let tokens = TreeViewTokens {
        background: Token::SURFACE_SUNKEN,
        ..TreeViewTokens::standard()
    };

    let tree_fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_tree_view(
            devtools_tree_scroll_key(),
            &desc,
            &view_state,
            &visible_rows,
            tokens,
            z_row,
            state.hovered_key,
            |row| {
                let &node_idx = key_to_idx.get(&row.row.id)?;
                let node = &snapshot.nodes[node_idx];
                let is_selected = state.selected_key == Some(node.key);
                let is_hovered = state.hovered_tree_key == Some(node.key)
                    || snapshot.hovered_node_key == Some(node.key)
                    || state.hovered_key == Some(devtools_tree_row_key(node_idx));
                let is_hidden_override = state.hidden_nodes.contains(&node.key);
                let has_override = state.has_any_override_for(node.key);

                let row_label = format_elements_row_full_label(node, state, strings);
                let label_spans = build_elements_label_spans(
                    node,
                    state,
                    strings,
                    is_selected,
                    is_hidden_override,
                );

                let mut dots = Vec::with_capacity(2);
                if has_override {
                    dots.push(TreeRowStatusDot::new(Token::WARNING));
                }
                if node.has_violation {
                    dots.push(TreeRowStatusDot::new(Token::ERROR));
                }

                let label_x = tree_row_label_x_with_scroll(&desc, row.row.depth, false, scroll_x);
                let span_rect = Rect::new(
                    label_x,
                    row.rect.origin.y,
                    (row.rect.max().x - label_x - 8.0).max(8.0),
                    row.rect.size.y,
                );
                selectable_entries.push((span_rect, node.tag.clone(), row_label.clone()));

                let mut options = TreeRowOptions::default()
                    .with_label(row_label.clone())
                    .with_label_spans(label_spans)
                    .with_trailing_badge(Some(TreeRowBadge::new(
                        format!("{}p", node.primitive_count),
                        Token::TEXT_SECONDARY,
                        Token::SURFACE_RAISED,
                    )))
                    .with_status_dots(dots);
                if node.is_hidden || is_hidden_override {
                    options = options.with_opacity(0.6);
                }

                Some(DevToolsTreeRowSpec {
                    row_key: devtools_tree_row_key(node_idx),
                    toggle_key: devtools_tree_toggle_key(node_idx),
                    icon: TreeRowIcon::None,
                    plain_label: row_label,
                    options,
                    selected: is_selected,
                    control: ControlState {
                        phase: if is_hovered {
                            PointerPhase::Hovered
                        } else {
                            PointerPhase::Idle
                        },
                        selected: is_selected,
                        ..ControlState::default()
                    },
                })
            },
        )
    };
    emitter.focus_payload.extend(tree_fp);

    // 保留 Elements 行文本选中/复制桥接（仅注册 Span 与选区高亮，不重复绘制字形）。
    for (span_rect, tag, row_label) in selectable_entries {
        emitter.register_selectable_span_without_glyphs(
            out,
            &row_label,
            span_rect,
            font_size,
            400,
            AlignX::Left,
            AlignY::Middle,
            z_text,
            DevToolsSpanSection::TreeRow,
            Some(&tag),
            Some(&row_label),
            Some(clip),
        );
    }

    content_width
}

/// 组装 Elements 树单行完整纯文本（含隐藏与伪状态徽标，供宽度测算与选中复制）。
fn format_elements_row_full_label(
    node: &DevToolsNodeItem,
    state: &DevToolsState,
    strings: &DevToolsStrings,
) -> String {
    let mut row_label = format_tree_row_label(node);
    if state.hidden_nodes.contains(&node.key) {
        row_label.push(' ');
        row_label.push_str(strings.hidden_badge);
    }
    let forced_labels = state.forced_state_for(node.key).active_labels();
    if !forced_labels.is_empty() {
        row_label.push_str(" [");
        row_label.push_str(&forced_labels.join(" "));
        row_label.push(']');
    }
    row_label
}

/// 构造 Elements 树单行多色语法分段（`<Tag>`、`#semantic_id`、名称与尺寸、隐藏/伪状态标记）。
fn build_elements_label_spans(
    node: &DevToolsNodeItem,
    state: &DevToolsState,
    strings: &DevToolsStrings,
    is_selected: bool,
    is_hidden_override: bool,
) -> Vec<TreeRowLabelSpan> {
    let muted = node.is_hidden || is_hidden_override;
    let tag_color = if is_selected {
        Token::ON_SELECTION
    } else if muted {
        Token::TEXT_DISABLED
    } else {
        Token::PRIMARY
    };
    let primary_color = if is_selected {
        Token::ON_SELECTION
    } else if muted {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let secondary_color = if is_selected {
        Token::ON_SELECTION
    } else if muted {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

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

    let mut spans = Vec::with_capacity(6);
    if let Some(name) = display {
        let short_name = truncate_ascii_or_chars(name, 24);
        spans.push(TreeRowLabelSpan::new(
            format!("{short_name} "),
            primary_color,
        ));
        spans.push(TreeRowLabelSpan::new(format!("<{}>", node.tag), tag_color));
        if let Some(sem) = semantic {
            let short_sem = truncate_ascii_or_chars(sem, 20);
            spans.push(TreeRowLabelSpan::new(
                format!(" #{short_sem}"),
                secondary_color,
            ));
        }
        spans.push(TreeRowLabelSpan::new(format!("  {w}x{h}"), secondary_color));
    } else if let Some(sem) = semantic {
        let short_sem = truncate_ascii_or_chars(sem, 24);
        spans.push(TreeRowLabelSpan::new(format!("<{}>", node.tag), tag_color));
        spans.push(TreeRowLabelSpan::new(
            format!(" #{short_sem}"),
            secondary_color,
        ));
        spans.push(TreeRowLabelSpan::new(format!("  {w}x{h}"), secondary_color));
    } else {
        spans.push(TreeRowLabelSpan::new(node.tag.clone(), tag_color));
        if !node.label.is_empty() {
            let short = truncate_ascii_or_chars(&node.label, 24);
            spans.push(TreeRowLabelSpan::new(
                format!(" \"{short}\""),
                primary_color,
            ));
        }
        spans.push(TreeRowLabelSpan::new(format!("  {w}x{h}"), secondary_color));
    }

    if is_hidden_override {
        spans.push(TreeRowLabelSpan::new(
            format!(" {}", strings.hidden_badge),
            secondary_color,
        ));
    }
    let forced_labels = state.forced_state_for(node.key).active_labels();
    if !forced_labels.is_empty() {
        spans.push(TreeRowLabelSpan::new(
            format!(" [{}]", forced_labels.join(" ")),
            secondary_color,
        ));
    }
    spans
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

/// 发射详情区 3 个标签页切换按钮（Styles / A11y / Events）。
fn emit_tab_bar(
    tab_bar_rect: &Rect,
    state: &DevToolsState,
    z_bg: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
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

    let strings = &DevToolsStrings::for_locale(state.locale);
    let count = DevToolsTab::ALL.len() as f32;
    let tab_w = tab_bar_rect.size.x / count;
    let active_idx = DevToolsTab::ALL
        .iter()
        .position(|&t| t == state.active_tab)
        .unwrap_or(0);
    let labels: [&str; 3] = [strings.tab_styles, strings.tab_a11y, strings.tab_events];
    let strip_desc = TabsDesc::new(*tab_bar_rect, &labels).with_tab_width(tab_w);
    let mut strip_tokens = TabsTokens::standard();
    strip_tokens.strip = Token::NONE;
    strip_tokens.border = Token::NONE;
    strip_tokens.tab_active = Token::PRIMARY_SOFT;
    strip_tokens.tab = Token::NONE;
    strip_tokens.indicator = Token::PRIMARY;
    let tabs_fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        adapter.emit_tabs_strip(
            &strip_desc,
            &TabsState::new(active_idx),
            strip_tokens,
            z_bg + 1,
        )
    };
    emitter.focus_payload.extend(tabs_fp);

    emitter.focus_payload.begin_scope(
        unbound_input::FocusScope::new(super::DEVTOOLS_ELEMENTS_TABS_SCOPE_ID).with_roving(
            unbound_input::RovingPolicy::Linear {
                orientation: unbound_input::RovingOrientation::Horizontal,
                wrap: true,
                activation: unbound_input::RovingActivation::ManualActivate,
            },
        ),
    );
    for (i, tab) in DevToolsTab::ALL.iter().copied().enumerate() {
        let x = tab_bar_rect.origin.x + (i as f32) * tab_w;
        let rect = Rect::new(x, tab_bar_rect.origin.y, tab_w, tab_bar_rect.size.y);
        let active = state.active_tab == tab;
        let hovered = state.hovered_key == Some(devtools_tab_key(tab));
        let short_label = match tab {
            DevToolsTab::StylesAndLayout => strings.tab_styles,
            DevToolsTab::A11y => strings.tab_a11y,
            DevToolsTab::EventsAndHealth => strings.tab_events,
        };
        let btn_desc = ButtonDesc::new(rect, short_label)
            .with_variant(ButtonVariant::Subtle)
            .with_radius(0.0);
        let mut tokens = ButtonVariant::Subtle.tokens();
        tokens.label = if active {
            Token::PRIMARY
        } else if hovered {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        emit_native_button_with_tokens(
            out,
            emitter,
            devtools_tab_key(tab),
            &btn_desc,
            ControlState {
                phase: if hovered && !active {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            tokens,
            short_label,
            11.0,
            if active { 600 } else { 500 },
            z_text,
            None,
        );
    }
    emitter.focus_payload.end_scope();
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
    emitter: &mut SpanTextEmitter<'_, '_>,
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
            &DevToolsStrings::for_locale(state.locale),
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
            &DevToolsStrings::for_locale(state.locale),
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
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let strings = &DevToolsStrings::for_locale(state.locale);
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
            let reset_w = (emitter.measure_width(strings.clear_overrides, 10.0, 600) + 16.0)
                .clamp(46.0, 88.0)
                .min(w * 0.34);
            let reset_rect = Rect::new(
                (right_edge - reset_w).max(x),
                y + 1.0,
                reset_w,
                (STYLE_FILTER_BAR_HEIGHT - 2.0).max(12.0),
            );
            let reset_desc = ButtonDesc::new(reset_rect, strings.clear_overrides)
                .with_variant(ButtonVariant::Subtle)
                .with_radius(4.0);
            emit_native_button_with_tokens(
                out,
                emitter,
                devtools_clear_overrides_key(),
                &reset_desc,
                ControlState {
                    phase: if state.hovered_key == Some(devtools_clear_overrides_key()) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                },
                soft_danger_button_tokens(),
                strings.clear_overrides,
                10.0,
                600,
                z_base + 1,
                Some(clip),
            );
            right_edge = reset_rect.origin.x - gap;
        }

        let hov_w = (emitter.measure_width(strings.force_state_btn, 10.5, 600) + 14.0)
            .clamp(38.0, 56.0)
            .min((w * 0.25).max(28.0));
        let hov_rect = Rect::new(
            (right_edge - hov_w).max(x),
            y + 1.0,
            hov_w,
            (STYLE_FILTER_BAR_HEIGHT - 2.0).max(12.0),
        );
        let forced = state.forced_state_for(detail.key);
        let hov_active = state.show_force_state_bar || forced.any();
        let hov_desc = ToggleButtonDesc::new(hov_rect, strings.force_state_btn, hov_active);
        emit_native_toggle_button(
            out,
            emitter,
            devtools_force_state_toggle_key(),
            &hov_desc,
            hov_active,
            ControlState {
                phase: if state.hovered_key == Some(devtools_force_state_toggle_key()) {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            strings.force_state_btn,
            10.5,
            600,
            z_base + 1,
            Some(clip),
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
            let style_edit_text = state.style_filter_edit.text();
            let display_text = if style_edit_text.is_empty() {
                strings.style_filter_placeholder
            } else {
                style_edit_text
            };
            let has_filter_text = !style_edit_text.is_empty();
            let clear_w = if has_filter_text { 20.0 } else { 0.0 };
            let filter_desc =
                TextInputDesc::new(filter_rect).with_placeholder(strings.style_filter_placeholder);
            emit_native_text_input(
                out,
                emitter,
                devtools_style_filter_box_key(),
                &filter_desc,
                ControlState {
                    phase: if state.hovered_key == Some(devtools_style_filter_box_key()) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    focused: state.style_filter_focused,
                    ..ControlState::default()
                },
                &state.style_filter_edit,
                &TextInputVisual::default(),
                display_text,
                Rect::new(
                    filter_rect.origin.x + 6.0,
                    filter_rect.origin.y,
                    (filter_rect.size.x - 12.0 - clear_w).max(0.0),
                    filter_rect.size.y,
                ),
                10.5,
                400,
                z_base + 1,
                Some(clip),
            );
            if has_filter_text {
                let clear_key = crate::devtools_style_filter_clear_key();
                let clear_rect = Rect::new(
                    filter_rect.max().x - clear_w,
                    filter_rect.origin.y + 1.0,
                    (clear_w - 2.0).max(16.0),
                    (filter_rect.size.y - 2.0).max(16.0),
                );
                let clear_desc = ButtonDesc::new(clear_rect, "")
                    .with_variant(ButtonVariant::Subtle)
                    .with_shell_icon(FluentIcon::Close)
                    .with_icon_size(12.0)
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
                    11.0,
                    600,
                    z_base + 2,
                    Some(clip),
                );
            }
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
                let key = devtools_forced_pseudo_state_key(kind);
                let toggle_desc = ToggleButtonDesc::new(pill_rect, kind.label(), checked);
                emit_native_toggle_button(
                    out,
                    emitter,
                    key,
                    &toggle_desc,
                    checked,
                    ControlState {
                        phase: if state.hovered_key == Some(key) {
                            PointerPhase::Hovered
                        } else {
                            PointerPhase::Idle
                        },
                        ..ControlState::default()
                    },
                    kind.label(),
                    9.5,
                    if checked { 600 } else { 500 },
                    z_base + 1,
                    Some(clip),
                );
            }
        }
        y += FORCE_STATE_BAR_HEIGHT + 6.0;
    }

    // 1. 四层盒模型嵌套矩形图（附着精确焦点环几何）。
    let diagram_rect = Rect::new(x, y, w, BOX_MODEL_DIAGRAM_HEIGHT);
    if rect_intersects_y(diagram_rect, *detail_rect) {
        emitter.focus_payload.push_visual(
            super::DEVTOOLS_ELEMENTS_BOX_MODEL_FOCUS_ID,
            unbound_widgets::FocusVisualSpec::new(diagram_rect, 4.0),
            Some(*detail_rect),
        );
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
        let summary_w = 58.0_f32.min((w * 0.2).max(40.0));
        let copy_w = 46.0_f32.min((w * 0.16).max(34.0));
        let screenshot_w = 78.0_f32.min((w * 0.28).max(52.0));
        let screenshot_rect = Rect::new(
            (source_row.max().x - screenshot_w - 3.0).max(source_row.origin.x),
            source_row.origin.y + 3.0,
            screenshot_w,
            (SOURCE_ROW_HEIGHT - 6.0).max(0.0),
        );
        let summary_rect = Rect::new(
            (screenshot_rect.origin.x - summary_w - 4.0).max(source_row.origin.x),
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
        let display_loc = elide_source_loc_front(emitter, loc_text, loc_rect.size.x, 10.5, 400);
        emitter.push_selectable(
            out,
            display_loc.as_str(),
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
        let copy_label = if copied { strings.copied } else { strings.copy };
        let copy_desc = ButtonDesc::new(copy_rect, copy_label)
            .with_variant(ButtonVariant::Secondary)
            .with_radius(4.0);
        emit_native_button(
            out,
            emitter,
            devtools_copy_source_key(),
            &copy_desc,
            ControlState {
                phase: if state.hovered_key == Some(devtools_copy_source_key()) {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            copy_label,
            10.0,
            600,
            z_base + 1,
            Some(clip),
        );

        let summary_copied = state.last_copied_summary.is_some();
        let summary_label = if summary_copied {
            strings.copied
        } else {
            strings.summary
        };
        let summary_desc = ButtonDesc::new(summary_rect, summary_label)
            .with_variant(ButtonVariant::Secondary)
            .with_radius(4.0);
        emit_native_button(
            out,
            emitter,
            devtools_copy_summary_key(),
            &summary_desc,
            ControlState {
                phase: if state.hovered_key == Some(devtools_copy_summary_key()) {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            summary_label,
            10.0,
            600,
            z_base + 1,
            Some(clip),
        );

        let screenshot_disabled = detail.box_model.border_rect.is_empty()
            || detail.clip_rect.is_some_and(|c| c.is_empty());
        let screenshot_desc = ButtonDesc::new(screenshot_rect, strings.copy_screenshot)
            .with_variant(ButtonVariant::Secondary)
            .with_radius(4.0);
        emit_native_button(
            out,
            emitter,
            devtools_copy_screenshot_key(),
            &screenshot_desc,
            ControlState {
                phase: if state.hovered_key == Some(devtools_copy_screenshot_key())
                    && !screenshot_disabled
                {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                disabled: screenshot_disabled,
                ..ControlState::default()
            },
            strings.copy_screenshot,
            10.0,
            600,
            z_base + 1,
            Some(clip),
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

    // 3. 按 `style_filter` 实时过滤后的样式属性分组列表（含 10x10 颜色小方块预览与 ADR-0129 FLIP 位移）。
    let filtered_groups = filter_style_groups(&detail.style_groups, state.style_filter());
    for (group_title, props) in filtered_groups {
        let header_rect = apply_flip_rect_offset(
            Rect::new(x, y, w, SECTION_HEADER_HEIGHT),
            state
                .list_transitions
                .elements_styles
                .item_transform(style_group_stable_key(group_title)),
        );
        if rect_intersects_y(header_rect, *detail_rect) {
            out.primitives
                .push(surface(header_rect, 3.0, Token::SURFACE_RAISED, z_base));
            emitter.push_plain(
                out,
                group_title,
                Rect::new(
                    header_rect.origin.x + 6.0,
                    header_rect.origin.y,
                    (w - 12.0).max(0.0),
                    SECTION_HEADER_HEIGHT,
                ),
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
            let row_rect = apply_flip_rect_offset(
                Rect::new(x, y, w, DETAIL_ROW_HEIGHT),
                state.style_prop_transform(group_title, &prop.name),
            );
            if rect_intersects_y(row_rect, *detail_rect) {
                let rx = row_rect.origin.x;
                let ry = row_rect.origin.y;
                let name_w = (w * 0.42).clamp(64.0, 140.0);
                let name_rect = Rect::new(rx + 6.0, ry, (name_w - 6.0).max(0.0), DETAIL_ROW_HEIGHT);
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

                let mut val_x = rx + name_w + 4.0;
                if let Some(rgba) = prop.swatch_rgba {
                    let swatch_rect =
                        Rect::new(val_x, ry + (DETAIL_ROW_HEIGHT - 10.0) * 0.5, 10.0, 10.0);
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
                let val_rect = Rect::new(
                    val_x,
                    ry,
                    (rx + w - val_x - 4.0).max(0.0),
                    DETAIL_ROW_HEIGHT,
                );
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
    emitter: &mut SpanTextEmitter<'_, '_>,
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
    emitter: &mut SpanTextEmitter<'_, '_>,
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
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    let a11y = selected.and_then(|s| s.a11y.as_ref());
    let Some(info) = a11y else {
        if let Some(gap) = selected.and_then(|s| s.missing_a11y_reason) {
            let hint = match gap {
                crate::A11yGapKind::Interactive => strings.a11y_missing_interactive_hint,
                crate::A11yGapKind::Focusable => strings.a11y_missing_focusable_hint,
                crate::A11yGapKind::InteractiveAndFocusable => strings.a11y_missing_both_hint,
            };
            let box_rect = Rect::new(x, detail_rect.origin.y + DETAIL_PADDING, w, 52.0);
            out.primitives.push(outlined(
                box_rect,
                4.0,
                Token::ERROR_SOFT,
                Token::ERROR,
                1.0,
                0.0,
                z_base,
            ));
            emitter.push_selectable(
                out,
                strings.a11y_missing_warning_title,
                Rect::new(x + 8.0, box_rect.origin.y + 6.0, (w - 16.0).max(0.0), 18.0),
                11.0,
                600,
                AlignX::Left,
                AlignY::Middle,
                Token::ERROR,
                z_text,
                DevToolsSpanSection::A11y,
                Some("a11y_missing_semantics"),
                Some(strings.a11y_missing_warning_title),
                false,
                Some(clip),
            );
            emitter.push_selectable(
                out,
                hint,
                Rect::new(x + 8.0, box_rect.origin.y + 26.0, (w - 16.0).max(0.0), 20.0),
                10.0,
                400,
                AlignX::Left,
                AlignY::Middle,
                Token::TEXT_PRIMARY,
                z_text,
                DevToolsSpanSection::A11y,
                Some("a11y_missing_hint"),
                Some(hint),
                false,
                Some(clip),
            );
            return;
        }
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

/// 发射 `Events & Health` 标签页：Pause/Resume + Clear + 分类过滤胶囊 + 可展开事件冒泡轨迹 + 可点击跳转违规列表 + 渲染诊断叠层复选开关组。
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
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    // 0. 录制控制栏（Pause/Resume + Clear）。
    let ctrl_rect = Rect::new(x, y, w, EVENTS_CONTROL_BAR_HEIGHT);
    if rect_intersects_y(ctrl_rect, *detail_rect) {
        let pause_label = if state.events_paused {
            strings.events_resume
        } else {
            strings.events_pause
        };
        let pause_w = (emitter.measure_width(pause_label, 10.5, 500) + 16.0).clamp(52.0, 88.0);
        let pause_rect = Rect::new(x, y, pause_w.min(w * 0.45), EVENTS_CONTROL_BAR_HEIGHT);
        let mut pause_desc = ToggleButtonDesc::new(pause_rect, pause_label, state.events_paused);
        pause_desc.radius = 4.0;
        emit_native_toggle_button(
            out,
            emitter,
            devtools_events_pause_key(),
            &pause_desc,
            state.events_paused,
            ControlState {
                phase: if state.hovered_key == Some(devtools_events_pause_key()) {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                },
                ..ControlState::default()
            },
            pause_label,
            10.5,
            600,
            z_base + 1,
            Some(clip),
        );

        let clear_w =
            (emitter.measure_width(strings.events_clear, 10.5, 500) + 18.0).clamp(48.0, 92.0);
        let clear_x = pause_rect.max().x + 6.0;
        let clear_w_clamped = clear_w.min((x + w - clear_x).max(0.0));
        if clear_w_clamped > 16.0 {
            let clear_rect = Rect::new(clear_x, y, clear_w_clamped, EVENTS_CONTROL_BAR_HEIGHT);
            let clear_desc = ButtonDesc::new(clear_rect, strings.events_clear)
                .with_variant(ButtonVariant::Secondary)
                .with_radius(4.0);
            emit_native_button(
                out,
                emitter,
                devtools_events_clear_key(),
                &clear_desc,
                ControlState {
                    phase: if state.hovered_key == Some(devtools_events_clear_key()) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                },
                strings.events_clear,
                10.5,
                500,
                z_base + 1,
                Some(clip),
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
            let key = devtools_event_filter_key(filter);
            let chip_label = filter.label(strings);
            let mut toggle_desc = ToggleButtonDesc::new(chip_rect, chip_label, active);
            toggle_desc.radius = 8.0;
            emit_native_toggle_button(
                out,
                emitter,
                key,
                &toggle_desc,
                active,
                ControlState {
                    phase: if state.hovered_key == Some(key) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                },
                chip_label,
                9.5,
                if active { 600 } else { 500 },
                z_base + 1,
                Some(clip),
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
            let card_rect = apply_flip_rect_offset(
                Rect::new(x, y, w, card_h),
                state.event_trace_transform(orig_idx, entry),
            );
            if rect_intersects_y(card_rect, *detail_rect) {
                let cx = card_rect.origin.x;
                let cy = card_rect.origin.y;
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
                    Rect::new(cx + 6.0, cy + 2.0, (w - 12.0).max(0.0), 15.0),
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
                    Rect::new(cx + 6.0, cy + 17.0, (w - 12.0).max(0.0), 15.0),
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
                        Rect::new(cx + 8.0, cy + 34.0, (w - 16.0).max(0.0), 16.0),
                        9.5,
                        400,
                        AlignX::Left,
                        AlignY::Middle,
                        Token::TEXT_SECONDARY,
                        z_text,
                    );
                    let jump_w = (emitter.measure_width(strings.inspect_target, 10.0, 600) + 16.0)
                        .clamp(78.0, (w - 16.0).max(78.0));
                    let jump_rect = Rect::new(cx + 8.0, cy + 53.0, jump_w, 20.0);
                    let jump_key = devtools_event_jump_key(orig_idx);
                    let jump_desc = ButtonDesc::new(jump_rect, strings.inspect_target)
                        .with_variant(ButtonVariant::Secondary)
                        .with_radius(4.0);
                    let mut jump_tokens = soft_primary_button_tokens();
                    jump_tokens.border = Token::PRIMARY;
                    emit_native_button_with_tokens(
                        out,
                        emitter,
                        jump_key,
                        &jump_desc,
                        ControlState {
                            phase: if state.hovered_key == Some(jump_key) {
                                PointerPhase::Hovered
                            } else {
                                PointerPhase::Idle
                            },
                            ..ControlState::default()
                        },
                        jump_tokens,
                        strings.inspect_target,
                        10.0,
                        600,
                        z_base + 1,
                        Some(clip),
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
        y += DETAIL_ROW_HEIGHT;
    } else {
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

    y += 10.0;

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
}

/// DevTools 底栏响应式 [`unbound_widgets::ResponsiveStatusBarDesc`] 稳定节点键基址（位于 `DEVTOOLS_KEY_BASE` 保留段内）。
pub const DEVTOOLS_STATUS_BAR_BASE_ID: u64 = crate::DEVTOOLS_KEY_BASE | 0x0000_0000_9800_0000;

/// 构建 DevTools 底栏响应式状态条描述符（按 `P0`/`P1`/`P2` 优先级随容器宽度折叠）。
#[must_use]
pub fn build_devtools_status_bar_desc(
    rect: Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_chrome: u16,
) -> unbound_widgets::ResponsiveStatusBarDesc {
    let fps_tone = if snapshot.perf.fps >= 55.0 {
        unbound_widgets::StatusBarTone::Success
    } else if snapshot.perf.fps >= 30.0 {
        unbound_widgets::StatusBarTone::Warning
    } else {
        unbound_widgets::StatusBarTone::Danger
    };
    let dock_label = match state.dock {
        DevToolsDockSide::Right => "Right",
        DevToolsDockSide::Left => "Left",
        DevToolsDockSide::Bottom => "Bottom",
        DevToolsDockSide::Undocked => "Undocked",
    };

    let items = vec![
        unbound_widgets::StatusBarItem::new("devtools.nodes", "Nodes")
            .with_value(snapshot.nodes.len().to_string())
            .with_priority(unbound_widgets::StatusBarPriority::P0)
            .with_align(unbound_widgets::StatusBarAlign::End),
        unbound_widgets::StatusBarItem::new("devtools.fps", "FPS")
            .with_value(format!("{:.0}", snapshot.perf.fps))
            .with_priority(unbound_widgets::StatusBarPriority::P1)
            .with_align(unbound_widgets::StatusBarAlign::End)
            .with_tone(fps_tone),
        unbound_widgets::StatusBarItem::new("devtools.viewport", "VP")
            .with_value(format!(
                "{:.0}x{:.0}",
                snapshot.viewport.x, snapshot.viewport.y
            ))
            .with_priority(unbound_widgets::StatusBarPriority::P2)
            .with_align(unbound_widgets::StatusBarAlign::End),
        unbound_widgets::StatusBarItem::new("devtools.dock", "Dock")
            .with_value(dock_label)
            .with_priority(unbound_widgets::StatusBarPriority::P2)
            .with_align(unbound_widgets::StatusBarAlign::End),
    ];

    unbound_widgets::ResponsiveStatusBarDesc::new(rect, items)
        .with_z_index(z_chrome)
        .with_popover_z_index(DevToolsZLayer::ToolbarDropdown.z())
        .with_chrome(false, false)
        .with_hit_layer(DEBUG_LAYER)
        .with_a11y_label("DevTools status bar")
        .with_overflow_a11y_label("More DevTools status items")
}

/// 发射底栏祖先面包屑路径条（`Root > ... > Selected`）与右侧响应式 [`unbound_widgets::StatusBar`] 标准控件。
fn emit_breadcrumb_bar(
    rect: &Rect,
    snapshot: &DevToolsSnapshot,
    state: &DevToolsState,
    z_chrome: u16,
    z_text: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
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

    // 将底栏右侧划分给标准响应式 StatusBar（按 P0/P1/P2 自动折叠并提供 `+N` 溢出 Popover）。
    let status_w = (rect.size.x * 0.34).clamp(112.0, 320.0).min(rect.size.x);
    let status_rect = Rect::new(
        rect.max().x - status_w,
        rect.origin.y,
        status_w,
        rect.size.y,
    );
    let status_desc = build_devtools_status_bar_desc(status_rect, snapshot, state, z_chrome);
    let status_layout = unbound_widgets::emit_responsive_status_bar(
        out,
        DEVTOOLS_STATUS_BAR_BASE_ID,
        &status_desc,
        &state.status_bar,
    );
    for slot in &status_layout.visible_slots {
        let item = &status_desc.items[slot.item_index];
        emitter.push_plain(
            out,
            &item.display_text(),
            Rect::new(
                slot.rect.origin.x + 4.0,
                slot.rect.origin.y,
                (slot.rect.size.x - 8.0).max(0.0),
                slot.rect.size.y,
            ),
            10.5,
            400,
            AlignX::Left,
            AlignY::Middle,
            item.tone.text_token(),
            z_text,
        );
    }
    if let Some(btn_rect) = status_layout.overflow_button_rect {
        let badge = format!(
            "{}{}",
            status_desc.overflow_label_prefix,
            status_layout.overflow_indices.len()
        );
        emitter.push_plain(
            out,
            &badge,
            btn_rect,
            10.5,
            600,
            AlignX::Center,
            AlignY::Middle,
            if state.status_bar.overflow_open {
                Token::PRIMARY
            } else {
                Token::TEXT_PRIMARY
            },
            z_text,
        );
    }
    if state.status_bar.overflow_open {
        let z_pop_text = status_desc.popover_z_index.saturating_add(2);
        for &(item_idx, row_rect) in &status_layout.overflow_item_rects {
            let item = &status_desc.items[item_idx];
            emitter.push_plain(
                out,
                &item.display_text(),
                Rect::new(
                    row_rect.origin.x + 8.0,
                    row_rect.origin.y,
                    (row_rect.size.x - 16.0).max(0.0),
                    row_rect.size.y,
                ),
                11.0,
                400,
                AlignX::Left,
                AlignY::Middle,
                item.tone.text_token(),
                z_pop_text,
            );
        }
    }

    let crumb_max_x = (status_rect.origin.x - 4.0).max(rect.origin.x);
    let crumb_avail_w = (crumb_max_x - rect.origin.x).max(0.0);

    let selected_key = state
        .selected_key
        .or_else(|| snapshot.selected.as_ref().map(|d| d.key));
    let chain = ancestor_chain_indices(&snapshot.nodes, selected_key);
    if chain.is_empty() {
        if crumb_avail_w > 16.0 {
            let strings = &DevToolsStrings::for_locale(state.locale);
            emitter.push_plain(
                out,
                strings.breadcrumb_no_selection,
                Rect::new(
                    rect.origin.x + 8.0,
                    rect.origin.y,
                    (crumb_avail_w - 12.0).max(0.0),
                    rect.size.y,
                ),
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

    let max_items = ((crumb_avail_w / 60.0).floor() as usize).clamp(2, 8);
    let visible_chain: Vec<usize> = if chain.len() <= max_items {
        chain
    } else {
        let mut items = Vec::with_capacity(max_items);
        items.push(chain[0]);
        let tail_count = max_items.saturating_sub(1);
        let tail_start = chain.len().saturating_sub(tail_count);
        items.extend_from_slice(&chain[tail_start..]);
        items
    };

    let mut x = rect.origin.x + 6.0;
    let right_limit = crumb_max_x;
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
        let weight = if is_selected { 600 } else { 400 };
        let est_w = (emitter.measure_width(&item_text, 10.5, weight) + 14.0)
            .ceil()
            .clamp(32.0, 148.0);
        let avail_w = (right_limit - x).max(0.0);
        if avail_w < 24.0 {
            break;
        }
        let btn_w = est_w.min(avail_w);
        let btn_rect = Rect::new(x, btn_y, btn_w, btn_h);
        let crumb_key = devtools_breadcrumb_node_key(node_idx);
        let crumb_desc = ButtonDesc::new(btn_rect, "")
            .with_variant(ButtonVariant::Subtle)
            .with_radius(4.0);
        let hovered = state.hovered_key == Some(crumb_key);
        if is_selected {
            emit_native_button_with_tokens(
                out,
                emitter,
                crumb_key,
                &crumb_desc,
                ControlState {
                    phase: if hovered {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                },
                soft_primary_button_tokens(),
                "",
                10.5,
                600,
                z_text + 1,
                None,
            );
        } else {
            emit_native_button(
                out,
                emitter,
                crumb_key,
                &crumb_desc,
                ControlState {
                    phase: if hovered {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                    ..ControlState::default()
                },
                "",
                10.5,
                400,
                z_text + 1,
                None,
            );
        }
        emitter.push_selectable(
            out,
            &item_text,
            Rect::new(
                btn_rect.origin.x + 5.0,
                btn_rect.origin.y,
                (btn_rect.size.x - 10.0).max(0.0),
                btn_rect.size.y,
            ),
            10.5,
            weight,
            AlignX::Left,
            AlignY::Middle,
            if is_selected {
                Token::PRIMARY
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
    emitter: &mut SpanTextEmitter<'_, '_>,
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

/// 通过原生 [`DevToolsWidgetAdapter`] 为 DevTools 可滚动面板发射垂直 Win11 按需叠加滚动条。
///
/// 滚动条热区统一抬升至 [`DEBUG_LAYER`]，图元与热区绘制深度位于面板内容之上、弹窗/手柄之下，
/// 且发射在 `tree_primitive_range` / `detail_primitive_range` 之外以避免被内容裁剪框裁切。
pub(super) fn emit_devtools_vertical_scrollbar(
    out: &mut WidgetOutput,
    owner_key: u64,
    viewport_rect: Rect,
    content_height: f32,
    scroll_offset_y: f32,
    hovered_key: Option<u64>,
    z_scrollbar: u16,
) -> FocusPayload {
    if viewport_rect.size.x <= 4.0
        || viewport_rect.size.y <= 4.0
        || content_height <= viewport_rect.size.y + 0.5
    {
        return FocusPayload::default();
    }
    let thumb_key = scrollbar_thumb_node(owner_key, ScrollbarAxis::Vertical);
    let track_key = scrollbar_track_node(owner_key, ScrollbarAxis::Vertical);
    let hovered = hovered_key == Some(thumb_key) || hovered_key == Some(track_key);
    let mut desc = ScrollBarDesc::vertical(viewport_rect, content_height, scroll_offset_y);
    desc.z = z_scrollbar;
    desc.layer = DEBUG_LAYER;
    desc.hovered = hovered;
    let mut adapter = DevToolsWidgetAdapter::headless(out);
    let (_bar_out, bar_fp) = adapter.emit_scrollbar(owner_key, &desc, z_scrollbar);
    bar_fp
}

/// DevTools 文本整形回调类型别名（仅供 `emit_console_panel_standalone` 兼容入口与单元测试使用）。
type TextShaperFn<'a> = &'a mut dyn FnMut(&str, Rect, f32, u16, AlignX, AlignY) -> Vec<GlyphQuad>;

/// DevTools 文本排版后端（生产直通 `TextCtx`，无头测试回退至 CJK 双宽感知估算）。
enum TextBackend<'a, 't> {
    TextCtx(&'a mut TextCtx<'t>),
    Headless,
    Shaper(TextShaperFn<'a>),
}

/// 带可选中文本跨度登记与半透明蓝选区高亮的文本发射器。
pub(super) struct SpanTextEmitter<'a, 't> {
    pub(super) spans: Vec<DevToolsSelectableSpan>,
    pub(super) focus_payload: FocusPayload,
    selection: Option<DevToolsTextSelection>,
    surface_ctx: SurfaceContext,
    backend: TextBackend<'a, 't>,
}

impl<'a, 't> SpanTextEmitter<'a, 't> {
    /// 构造直通框架 [`TextCtx`] 的生产文本发射器。
    pub(super) fn with_text_ctx(
        selection: Option<DevToolsTextSelection>,
        text_ctx: &'a mut TextCtx<'t>,
    ) -> Self {
        Self {
            spans: Vec::new(),
            focus_payload: FocusPayload::new(),
            selection,
            surface_ctx: SurfaceContext::default().with_supports_backdrop(false),
            backend: TextBackend::TextCtx(text_ctx),
        }
    }

    /// 构造无头测试文本发射器（使用 CJK 双宽感知回退宽度估算）。
    pub(super) fn headless(selection: Option<DevToolsTextSelection>) -> Self {
        Self {
            spans: Vec::new(),
            focus_payload: FocusPayload::new(),
            selection,
            surface_ctx: SurfaceContext::default().with_supports_backdrop(false),
            backend: TextBackend::Headless,
        }
    }

    /// 构造基于自定义塑形回调的文本发射器（供 `emit_console_panel_standalone` 与单元测试复用）。
    pub(super) fn with_shaper(
        selection: Option<DevToolsTextSelection>,
        shaper: TextShaperFn<'a>,
    ) -> Self {
        Self {
            spans: Vec::new(),
            focus_payload: FocusPayload::new(),
            selection,
            surface_ctx: SurfaceContext::default().with_supports_backdrop(false),
            backend: TextBackend::Shaper(shaper),
        }
    }

    /// 绑定宿主透传的 [`SurfaceContext`]（强制关闭 `supports_backdrop`）。
    pub(super) const fn with_surface_context(mut self, surface_ctx: SurfaceContext) -> Self {
        self.surface_ctx = surface_ctx.with_supports_backdrop(false);
        self
    }

    /// 返回当前 DevTools 发射帧生效的 [`SurfaceContext`]。
    #[must_use]
    pub(super) const fn surface_context(&self) -> SurfaceContext {
        self.surface_ctx
    }

    /// 测量单行文本逻辑宽度（优先调用真实 [`TextCtx::measure_line`]，无头回退至 CJK 双宽感知估算）。
    pub(super) fn measure_width(&mut self, text: &str, size: f32, weight: u16) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        match &mut self.backend {
            TextBackend::TextCtx(ctx) => ctx.measure_line(text, size, weight).x,
            TextBackend::Headless | TextBackend::Shaper(_) => {
                estimate_headless_text_width(text, size)
            }
        }
    }

    pub(super) fn text_ctx_mut(&mut self) -> Option<&mut TextCtx<'t>> {
        match &mut self.backend {
            TextBackend::TextCtx(ctx) => Some(*ctx),
            TextBackend::Headless | TextBackend::Shaper(_) => None,
        }
    }

    pub(super) fn shape_line(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
    ) -> Vec<GlyphQuad> {
        self.shape(text, rect, size, weight, align_x, align_y)
    }

    fn shape(
        &mut self,
        text: &str,
        rect: Rect,
        size: f32,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
    ) -> Vec<GlyphQuad> {
        match &mut self.backend {
            TextBackend::TextCtx(ctx) => ctx.shape_line(text, rect, size, weight, align_x, align_y),
            TextBackend::Headless => Vec::new(),
            TextBackend::Shaper(f) => (f)(text, rect, size, weight, align_x, align_y),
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
        let quads = self.shape(text, rect, size, weight, align_x, align_y);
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
        let quads = self.shape(text, rect, size, weight, align_x, align_y);
        emit_glyphs(&quads, color, z, &mut out.primitives, &mut out.payloads);
    }

    /// 发射可选中文本跨度：计算每字符精确 X 坐标表、绘制选区高亮背景并按需发射 `CursorKind::Text` 热区。
    #[expect(clippy::too_many_arguments)]
    pub(super) fn push_selectable(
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
        let quads = self.shape(text, rect, size, weight, align_x, align_y);
        let char_xs = compute_char_x_offsets(text, &quads, rect, size, align_x);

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

    /// 仅注册可选中文本跨度与选区高亮底色，不重复发射字形（用于已由 `TreeView` 渲染文字的树行）。
    #[expect(clippy::too_many_arguments)]
    pub(super) fn register_selectable_span_without_glyphs(
        &mut self,
        out: &mut WidgetOutput,
        text: &str,
        rect: Rect,
        size: f32,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
        z_text: u16,
        tab_section: DevToolsSpanSection,
        key_label: Option<&str>,
        value_text: Option<&str>,
        _clip: Option<ClipRect>,
    ) {
        if rect.size.x <= 2.0 || rect.size.y <= 2.0 || text.is_empty() {
            return;
        }
        let quads = self.shape(text, rect, size, weight, align_x, align_y);
        let char_xs = compute_char_x_offsets(text, &quads, rect, size, align_x);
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
        if let Some(sel) = self.selection
            && sel.span_id == span_id
            && !sel.is_empty()
            && let Some(sel_rect) = span.selection_rect(sel.anchor, sel.focus)
        {
            push_rgba_rect(
                &mut out.primitives,
                sel_rect,
                SELECTION_HIGHLIGHT_RGBA,
                2.0,
                z_text.saturating_sub(1),
            );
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

/// 发射 DevTools 外壳 `?` 快捷键速查浮层（渲染于 `DEBUG_LAYER`，零宿主 `UiWorld` 污染）。
fn emit_shortcuts_overlay(
    state: &DevToolsState,
    panel_rect: Rect,
    z_base: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) {
    if panel_rect.size.x < 120.0 || panel_rect.size.y < 100.0 {
        return;
    }
    let strings = &DevToolsStrings::for_locale(state.locale);
    let rows: [(&str, &str); 9] = [
        ("Ctrl+[ / Ctrl+]", "Switch DevTools panel"),
        ("F6 / Tab", "Cycle panel landmarks & controls"),
        ("?", "Toggle shortcuts cheat-sheet"),
        ("Ctrl+F", "Focus active panel search"),
        ("H", "Hide / show selected element (Elements)"),
        (
            "Home / End / PgUp / PgDn",
            "Jump in Elements / Performance / Console",
        ),
        (
            "Ctrl+E / Ctrl+Shift+F / Ctrl+R",
            "Record / Capture / Refresh (Performance)",
        ),
        (
            "Shift+Click / Ctrl+Click",
            "Range / Discrete multi-select (Console)",
        ),
        (
            "Shift+F10 / Right-Click / Esc",
            "Open context menu / Dismiss overlay",
        ),
    ];
    let card_w = (panel_rect.size.x - 32.0).clamp(240.0, 440.0);
    let row_h = 20.0;
    let card_h = (56.0 + rows.len() as f32 * row_h + 24.0).min(panel_rect.size.y - 24.0);
    let card_x = panel_rect.origin.x + (panel_rect.size.x - card_w) * 0.5;
    let card_y = panel_rect.origin.y + (panel_rect.size.y - card_h) * 0.5;
    let card_rect = Rect::new(card_x, card_y, card_w, card_h);

    out.primitives.push(outlined(
        card_rect,
        8.0,
        Token::SURFACE_RAISED,
        Token::DIVIDER,
        1.0,
        0.0,
        z_base,
    ));
    emitter.push_plain(
        out,
        strings.shortcuts_overlay_title,
        Rect::new(card_x + 14.0, card_y + 10.0, card_w - 28.0, 22.0),
        13.0,
        600,
        AlignX::Left,
        AlignY::Middle,
        Token::TEXT_PRIMARY,
        z_base + 1,
    );
    out.primitives.push(surface(
        Rect::new(card_x + 12.0, card_y + 36.0, card_w - 24.0, 1.0),
        0.0,
        Token::DIVIDER,
        z_base + 1,
    ));

    let mut y = card_y + 44.0;
    let max_y = card_rect.max().y - 24.0;
    for (keys, desc) in rows {
        if y + row_h > max_y {
            break;
        }
        let key_w = (card_w * 0.44).clamp(96.0, 190.0);
        emitter.push_plain(
            out,
            keys,
            Rect::new(card_x + 14.0, y, key_w, row_h),
            10.5,
            600,
            AlignX::Left,
            AlignY::Middle,
            Token::PRIMARY,
            z_base + 1,
        );
        emitter.push_plain(
            out,
            desc,
            Rect::new(
                card_x + 14.0 + key_w + 6.0,
                y,
                (card_w - 34.0 - key_w).max(40.0),
                row_h,
            ),
            10.5,
            400,
            AlignX::Left,
            AlignY::Middle,
            Token::TEXT_SECONDARY,
            z_base + 1,
        );
        y += row_h;
    }

    emitter.push_plain(
        out,
        strings.shortcuts_overlay_hint,
        Rect::new(card_x + 14.0, card_rect.max().y - 22.0, card_w - 28.0, 16.0),
        10.0,
        400,
        AlignX::Right,
        AlignY::Middle,
        Token::TEXT_DISABLED,
        z_base + 1,
    );
}

/// 在 `DEBUG_LAYER` 顶层通过原生不透明级联 `Menu` 发射上下文菜单（含可选二级子菜单），
/// 自动测宽、视口边界夹紧，并将全部热区/A11y/Focus 键映射至 `is_devtools_key()`。
pub(super) fn emit_context_menu(
    menu: &DevToolsContextMenuState,
    viewport: Vec2,
    z_menu: u16,
    out: &mut WidgetOutput,
    emitter: &mut SpanTextEmitter<'_, '_>,
) -> (Rect, Vec<Rect>, Option<Rect>, Vec<Rect>) {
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
    let max_label_w = menu
        .items
        .iter()
        .map(|item| {
            let w = emitter.measure_width(&item.label, 11.5, 400);
            if item.has_submenu() { w + 20.0 } else { w }
        })
        .fold(0.0_f32, f32::max);
    let desired_w = (max_label_w + 40.0).ceil().clamp(180.0, 320.0);
    let menu_w = desired_w.min((vw - 8.0).max(120.0));

    let sep_count = menu
        .items
        .iter()
        .enumerate()
        .filter(|(idx, item)| *idx > 0 && item.separator_before)
        .count();
    let action_count = menu.items.len();
    let menu_h = MENU_PANEL_PADDING * 2.0
        + (action_count as f32) * CONTEXT_MENU_ITEM_H
        + (sep_count as f32) * unbound_widgets::menu::MENU_SEPARATOR_HEIGHT;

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

    let (desc, item_keys, logical_to_menu_idx) = menu.to_menu_desc(menu_rect, CONTEXT_MENU_ITEM_H);
    let label_inset_x = desc.label_inset_x();
    let mut root_state = MenuState::default();
    if let Some(hov) = menu.hovered_index
        && let Some(&mapped) = logical_to_menu_idx.get(hov)
    {
        root_state.highlighted = Some(mapped);
    }
    if let Some(open_parent) = menu.open_submenu_logical_index
        && let Some(&mapped) = logical_to_menu_idx.get(open_parent)
    {
        root_state.open_path.push(mapped);
    }

    let mut row_glyphs: Vec<Vec<GlyphQuad>> = Vec::with_capacity(desc.items.len());
    for (m_idx, mi) in desc.items.iter().enumerate() {
        if mi.separator {
            row_glyphs.push(Vec::new());
            continue;
        }
        let item_rect = desc.item_rect(m_idx);
        let right_reserve = if mi.has_submenu() { 24.0 } else { 10.0 };
        let text_rect = Rect::new(
            item_rect.origin.x + label_inset_x,
            item_rect.origin.y,
            (item_rect.size.x - label_inset_x - right_reserve).max(0.0),
            item_rect.size.y,
        );
        row_glyphs.push(emitter.shape_line(
            &mi.label,
            text_rect,
            11.0,
            400,
            AlignX::Left,
            AlignY::Middle,
        ));
    }
    let rows: Vec<MenuItemRenderRow<'_>> = desc
        .items
        .iter()
        .enumerate()
        .map(|(m_idx, mi)| MenuItemRenderRow {
            label_glyphs: &row_glyphs[m_idx],
            shortcut_glyphs: &[],
            phase: if !mi.disabled
                && (root_state.highlighted == Some(m_idx)
                    || root_state.open_path.first() == Some(&m_idx))
            {
                PointerPhase::Hovered
            } else {
                PointerPhase::Idle
            },
        })
        .collect();
    let item_rects: Vec<Rect> = logical_to_menu_idx
        .iter()
        .map(|&m_idx| desc.item_rect(m_idx))
        .collect();

    // 若二级级联子菜单展开，经 `place_submenu_rect` 定位并同步塑形行字形。
    let mut submenu_rect_out = None;
    let mut submenu_item_rects_out = Vec::new();
    type SubmenuRenderBundle = (
        unbound_widgets::MenuDesc,
        MenuState,
        Vec<Vec<GlyphQuad>>,
        Vec<Option<u64>>,
    );
    let mut sub_bundle: Option<SubmenuRenderBundle> = None;

    if let Some(parent_logical_idx) = menu.open_submenu_logical_index
        && let Some(parent_item) = menu.items.get(parent_logical_idx)
        && !parent_item.submenu.is_empty()
        && let Some(&parent_rect) = item_rects.get(parent_logical_idx)
    {
        let sub_max_label_w = parent_item
            .submenu
            .iter()
            .map(|c| emitter.measure_width(&c.label, 11.5, 400))
            .fold(0.0_f32, f32::max);
        let sub_w = (sub_max_label_w + 36.0)
            .ceil()
            .clamp(140.0, 260.0)
            .min((vw - 8.0).max(110.0));
        let sub_sep_count = parent_item
            .submenu
            .iter()
            .enumerate()
            .filter(|(idx, c)| *idx > 0 && c.separator_before)
            .count();
        let sub_h = MENU_PANEL_PADDING * 2.0
            + (parent_item.submenu.len() as f32) * CONTEXT_MENU_ITEM_H
            + (sub_sep_count as f32) * unbound_widgets::menu::MENU_SEPARATOR_HEIGHT;
        let viewport_rect = Rect::new(4.0, 4.0, (vw - 8.0).max(1.0), (vh - 8.0).max(1.0));
        let sub_rect = place_submenu_rect(parent_rect, Vec2::new(sub_w, sub_h), viewport_rect);
        if let Some((sub_desc, sub_keys, sub_logical_to_menu)) =
            menu.to_submenu_desc(parent_logical_idx, sub_rect, CONTEXT_MENU_ITEM_H)
        {
            let sub_inset_x = sub_desc.label_inset_x();
            let mut sub_state = MenuState::default();
            if let Some(sub_hov) = menu.submenu_hovered_index
                && let Some(&mapped) = sub_logical_to_menu.get(sub_hov)
            {
                sub_state.highlighted = Some(mapped);
            }
            let mut sub_glyphs: Vec<Vec<GlyphQuad>> = Vec::with_capacity(sub_desc.items.len());
            for (m_idx, mi) in sub_desc.items.iter().enumerate() {
                if mi.separator {
                    sub_glyphs.push(Vec::new());
                    continue;
                }
                let r = sub_desc.item_rect(m_idx);
                let text_rect = Rect::new(
                    r.origin.x + sub_inset_x,
                    r.origin.y,
                    (r.size.x - sub_inset_x - 10.0).max(0.0),
                    r.size.y,
                );
                sub_glyphs.push(emitter.shape_line(
                    &mi.label,
                    text_rect,
                    11.0,
                    400,
                    AlignX::Left,
                    AlignY::Middle,
                ));
            }
            submenu_rect_out = Some(sub_rect);
            submenu_item_rects_out = sub_logical_to_menu
                .iter()
                .map(|&m_idx| sub_desc.item_rect(m_idx))
                .collect();
            sub_bundle = Some((sub_desc, sub_state, sub_glyphs, sub_keys));
        }
    }

    let ctx_fp = {
        let surface_ctx = emitter.surface_context();
        let mut adapter = DevToolsWidgetAdapter::new(out, emitter.text_ctx_mut(), surface_ctx);
        if let Some((ref sub_desc, ref sub_state, ref sub_glyphs, ref sub_keys)) = sub_bundle {
            let sub_rows: Vec<MenuItemRenderRow<'_>> = sub_desc
                .items
                .iter()
                .enumerate()
                .map(|(m_idx, mi)| MenuItemRenderRow {
                    label_glyphs: &sub_glyphs[m_idx],
                    shortcut_glyphs: &[],
                    phase: if !mi.disabled && sub_state.highlighted == Some(m_idx) {
                        PointerPhase::Hovered
                    } else {
                        PointerPhase::Idle
                    },
                })
                .collect();
            adapter.emit_cascading_menu(
                devtools_context_menu_key(),
                &desc,
                &root_state,
                &rows,
                &item_keys,
                Some((
                    devtools_context_submenu_key(),
                    sub_desc,
                    sub_state,
                    &sub_rows,
                    sub_keys,
                )),
                z_menu,
            )
        } else {
            adapter.emit_cascading_menu(
                devtools_context_menu_key(),
                &desc,
                &root_state,
                &rows,
                &item_keys,
                None,
                z_menu,
            )
        }
    };
    emitter.focus_payload.extend(ctx_fp);
    (
        menu_rect,
        item_rects,
        submenu_rect_out,
        submenu_item_rects_out,
    )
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

/// 按可用像素宽度对源码路径做前部省略号截断，优先保留末尾文件名与行列号并确保不超出绘制区。
fn elide_source_loc_front(
    emitter: &mut SpanTextEmitter<'_, '_>,
    text: &str,
    max_width: f32,
    size: f32,
    weight: u16,
) -> String {
    const ELLIPSIS: &str = "\u{2026}";
    if text.is_empty() || max_width <= 2.0 {
        return String::new();
    }
    if emitter.measure_width(text, size, weight) <= max_width {
        return text.to_owned();
    }
    if emitter.measure_width(ELLIPSIS, size, weight) > max_width {
        return String::new();
    }

    let char_starts: Vec<usize> = text.char_indices().map(|(idx, _)| idx).collect();
    let mut lo = 1usize;
    let mut hi = char_starts.len();
    let mut best_start: Option<usize> = None;
    let mut candidate = String::with_capacity(text.len() + ELLIPSIS.len());

    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        candidate.clear();
        candidate.push_str(ELLIPSIS);
        candidate.push_str(text.get(char_starts[mid]..).unwrap_or(""));
        if emitter.measure_width(&candidate, size, weight) <= max_width {
            best_start = Some(char_starts[mid]);
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }

    let Some(start) = best_start else {
        return ELLIPSIS.to_owned();
    };
    let suffix = text.get(start..).unwrap_or("");
    // 若截断点落在目录名中间且后续仍有路径分隔符，则对齐至分隔符起点（如 `…\unbound-app\src\lib.rs:7233:17`）。
    let aligned_suffix = match suffix.find(['/', '\\']) {
        Some(sep_pos) if sep_pos > 0 && sep_pos + 1 < suffix.len() => {
            suffix.get(sep_pos..).unwrap_or(suffix)
        }
        _ => suffix,
    };
    format!("{ELLIPSIS}{aligned_suffix}")
}

#[cfg(test)]
mod tests {
    use super::emit_devtools_panel_with_shaper;
    use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags};
    use unbound_icons::{FluentIcon, IconSource};
    use unbound_input::DEBUG_LAYER;
    use unbound_math::{Rect, Vec2};
    use unbound_text::GlyphQuad;
    use unbound_theme::{ThemeKind, ThemeSet, Token};

    use super::{
        DEVTOOLS_HIGHLIGHT_Z_BASE, DEVTOOLS_HIGHLIGHT_Z_MAX, DEVTOOLS_PANEL_Z_BASE,
        DEVTOOLS_PANEL_Z_MAX, compute_char_x_offsets, compute_panel_layout,
        emit_devtools_highlight_overlay, emit_devtools_panel,
    };
    use crate::{
        A11yNodeInfo, BoxModelMetrics, DEVTOOLS_MIN_RIGHT_WIDTH, DevToolsDockSide,
        DevToolsEventFilter, DevToolsHitTarget, DevToolsNodeItem, DevToolsPanel,
        DevToolsSelectedDetail, DevToolsSnapshot, DevToolsState, DevToolsStrings, DevToolsTab,
        DevToolsTargetWindow, EventTraceEntry, PerfSummary, PerformanceSubView, PseudoStateKind,
        StyleProperty, StylePropertyGroup, ViolationEntry, decode_devtools_key,
        devtools_close_button_key, devtools_dock_menu_key, devtools_dock_option_key,
        devtools_dock_toggle_key, devtools_exploded_view_button_key, devtools_panel_tab_key,
        devtools_pick_button_key, devtools_search_box_key, devtools_search_clear_key,
        devtools_search_next_key, devtools_search_prev_key, devtools_toggle_box_model_key,
        devtools_toggle_violations_key, is_devtools_key,
    };
    use unbound_i18n::Locale;
    use unbound_widgets::ergonomics::AlignX;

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
            clip_rect: None,
            primitive_count: 3,
            has_violation: key % 10 == 0,
            is_hidden: false,
            is_portal: false,
            exploded_layer: 0,
            z_band: crate::ExplodedZBand::Flow,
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
            clip_rect: None,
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
            missing_a11y_reason: None,
            primitive_count: 4,
            exploded_layer: 0,
            z_band: crate::ExplodedZBand::Flow,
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
    fn all_three_tabs_emit_primitives_and_upgraded_interactive_hits() {
        assert_eq!(DevToolsTab::ALL.len(), 3);
        let snapshot = make_rich_snapshot(8);
        let mut state = DevToolsState::new();
        state.open = true;
        state.selected_key = Some(2);
        state.show_force_state_bar = true;
        state.expanded_event_index = Some(0);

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

                // 向下滚动以覆盖底部的 Rendering 诊断叠层开关组。
                state
                    .detail_scroll
                    .set_offset_unclamped(Vec2::new(0.0, 260.0));
                let scrolled_events = emit_devtools_panel(&snapshot, &state);
                assert!(scrolled_events.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::ToggleLayoutBoundsButton)
                        && h.clip.is_some()
                }));
                assert!(scrolled_events.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::ToggleHitRegionsButton)
                        && h.clip.is_some()
                }));
                assert!(scrolled_events.output.sub_hits.iter().any(|h| {
                    decode_devtools_key(h.node) == Some(DevToolsHitTarget::ToggleViolationsButton)
                        && h.clip.is_some()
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
        use crate::{DevToolsSpanSection, DevToolsTextSelection};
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
        use unbound_gpu::{TlsfBlockSegment, TlsfBlockState, TlsfTopologySnapshot};
        use unbound_widgets::performance_monitor::{
            CapturedPass, CapturedPrimitive, CapturedResourcePreview, FrameCaptureSnapshot,
            MetricAvailability, OverdrawSummary, RamLedger, TelemetryMode, VramLedgerSnapshot,
        };
        use unbound_widgets::scroll::ScrollPersistence;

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
        }

        // 2. 窄停靠栏（Right 380px）堆叠流式布局与 48 格紧凑 TLSF 色带。
        state.dock = DevToolsDockSide::Right;
        state.panel_size = 380.0;
        state.active_perf_view = PerformanceSubView::MemoryVram;
        let narrow_mem = emit_devtools_panel(&snapshot, &state);
        assert!(narrow_mem.detail_primitive_range.len() >= 48);
        assert!(narrow_mem.detail_content_height > 200.0);

        // 3. Frame 面板选中图元时，画布高亮覆盖层必须绘制其 bounds 包围盒。
        state.active_panel = DevToolsPanel::Frame;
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
            state.search_edit.set_text("Item");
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
                DevToolsPanel::Frame => {
                    assert!(emitted_icons.contains(&FluentIcon::Layers));
                }
                DevToolsPanel::Vram => {
                    assert!(emitted_icons.contains(&FluentIcon::GpuChip));
                    assert!(emitted_icons.contains(&FluentIcon::Search));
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
            ("exploded_view", devtools_exploded_view_button_key()),
            (
                "elements_tab",
                devtools_panel_tab_key(DevToolsPanel::Elements),
            ),
            ("panel_add", crate::devtools_panel_add_button_key()),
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
        state.pick_mode = crate::DevToolsPickMode::Element;
        state.exploded_view_active = true;
        state.show_box_model = true;
        state.show_violations = true;

        let emitted = emit_devtools_panel(&snapshot, &state);
        let primary_raw = u32::from(Token::PRIMARY.raw());
        let primary_soft_raw = u32::from(Token::PRIMARY_SOFT.raw());
        let error_raw = u32::from(Token::ERROR.raw());

        for (name, key) in [
            ("pick", devtools_pick_button_key()),
            ("exploded_view", devtools_exploded_view_button_key()),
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
    fn exploded_view_toolbar_button_sits_adjacent_to_pick_with_monochrome_icon_and_active_sync() {
        let snapshot = make_rich_snapshot(4);
        let mut state = DevToolsState::new();
        state.open = true;
        state.dock = DevToolsDockSide::Right;
        state.panel_size = 420.0;
        state.exploded_view_active = false;

        let inactive_emitted = emit_devtools_panel(&snapshot, &state);
        let pick_rect = find_hit_rect(&inactive_emitted, devtools_pick_button_key());
        let exploded_rect = find_hit_rect(&inactive_emitted, devtools_exploded_view_button_key());
        let elements_tab_rect = find_hit_rect(
            &inactive_emitted,
            devtools_panel_tab_key(DevToolsPanel::Elements),
        );
        assert!(
            exploded_rect.origin.x >= pick_rect.max().x - 1e-3,
            "exploded view button ({exploded_rect:?}) must sit immediately to the right of PickButton ({pick_rect:?})"
        );
        assert!(
            exploded_rect.max().x <= elements_tab_rect.origin.x + 1e-3,
            "exploded view button ({exploded_rect:?}) must precede Elements tab ({elements_tab_rect:?})"
        );
        assert_eq!(
            decode_devtools_key(devtools_exploded_view_button_key()),
            Some(DevToolsHitTarget::ToggleExplodedViewButton)
        );

        // 遵守 ADR-0078：仅发射单色 FluentIcon::Package 图标。
        let exploded_icons: Vec<FluentIcon> = inactive_emitted
            .output
            .icons
            .iter()
            .filter(|cmd| rect_inside(cmd.rect, exploded_rect))
            .filter_map(|cmd| fluent_icon_of(&cmd.source))
            .collect();
        assert_eq!(
            exploded_icons,
            vec![FluentIcon::Package],
            "exploded view toolbar button must emit monochrome FluentIcon::Package"
        );

        let primary_soft_raw = u32::from(Token::PRIMARY_SOFT.raw());
        let inactive_has_soft = inactive_emitted.output.primitives.iter().any(|p| {
            prim_matches_rect(p, exploded_rect)
                && !prim_has_direct_rgba_fill(p)
                && p.fill_token_or_uv == primary_soft_raw
        });
        assert!(
            !inactive_has_soft,
            "inactive exploded view button must not emit Token::PRIMARY_SOFT highlight"
        );

        state.exploded_view_active = true;
        let active_emitted = emit_devtools_panel(&snapshot, &state);
        let active_rect = find_hit_rect(&active_emitted, devtools_exploded_view_button_key());
        let active_has_soft = active_emitted.output.primitives.iter().any(|p| {
            prim_matches_rect(p, active_rect)
                && !prim_has_direct_rgba_fill(p)
                && p.fill_token_or_uv == primary_soft_raw
        });
        assert!(
            active_has_soft,
            "active exploded view button must emit Token::PRIMARY_SOFT highlight"
        );

        for locale in [Locale::EnUs, Locale::ZhCn] {
            let strings = &DevToolsStrings::for_locale(locale);
            assert!(
                !strings.tooltip_exploded_view.contains("Ctrl+Shift+E"),
                "exploded view tooltip for {locale:?} must not hardcode removed Ctrl+Shift+E hint"
            );
        }
    }

    #[test]
    fn devtools_z_layer_is_strictly_monotonic_and_within_panel_band() {
        use super::DevToolsZLayer;
        for pair in DevToolsZLayer::ALL.windows(2) {
            assert!(
                pair[0] < pair[1],
                "enum ordering must be strictly monotonic: {:?} < {:?}",
                pair[0],
                pair[1]
            );
            assert!(
                pair[0].z() < pair[1].z(),
                "Z mapping must be strictly monotonic: {:?} ({}) < {:?} ({})",
                pair[0],
                pair[0].z(),
                pair[1],
                pair[1].z()
            );
        }
        for layer in DevToolsZLayer::ALL {
            let z = layer.z();
            assert!(
                (DEVTOOLS_PANEL_Z_BASE..DEVTOOLS_PANEL_Z_MAX.saturating_sub(1)).contains(&z),
                "DevToolsZLayer::{layer:?} ({z}) must sit below FocusRing in DEVTOOLS_PANEL_Z_BASE..DEVTOOLS_PANEL_Z_MAX-1"
            );
        }
    }

    #[test]
    fn frame_panel_dock_dropdown_z_strictly_exceeds_sub_dropdown_z() {
        use super::{DevToolsZLayer, emit_devtools_panel_with_surface_context};
        use unbound_widgets::SurfaceContext;
        let mut snapshot = make_rich_snapshot(4);
        snapshot.viewport = Vec2::new(1280.0, 800.0);
        let mut state = DevToolsState::new();
        state.open = true;
        state.dock = DevToolsDockSide::Right;
        state.active_panel = DevToolsPanel::Frame;
        state.dock_menu_open = true;
        state.frame.texture.channel_dropdown_open = true;

        let emitted = emit_devtools_panel_with_surface_context(
            &snapshot,
            &state,
            SurfaceContext {
                theme: ThemeKind::Light,
                style: unbound_widgets::surface_chrome::SurfaceStyle::Acrylic,
                system_transparency_enabled: true,
                supports_backdrop: true,
                ..SurfaceContext::default()
            },
        );
        let dock_menu_rect = find_hit_rect(&emitted, devtools_dock_menu_key());
        let dock_bg = emitted
            .output
            .primitives
            .iter()
            .find(|p| prim_matches_rect(p, dock_menu_rect))
            .expect("Frame panel dock dropdown must emit opaque background primitive");
        assert_eq!(
            dock_bg.fill_token_or_uv,
            u32::from(Token::ACRYLIC_FALLBACK.raw())
        );
        assert_eq!(dock_bg.opacity(), 1.0);
        assert!(
            dock_bg.depth_u16() >= DevToolsZLayer::ToolbarDropdown.z(),
            "dock dropdown Z ({}) must be >= ToolbarDropdown ({})",
            dock_bg.depth_u16(),
            DevToolsZLayer::ToolbarDropdown.z()
        );
        assert!(
            DevToolsZLayer::ToolbarDropdown.z() > DevToolsZLayer::SubDropdown.z(),
            "ToolbarDropdown must strictly exceed SubDropdown"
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
            u32::from(Token::ACRYLIC_FALLBACK.raw()),
            "dock dropdown background must degrade to opaque solid ACRYLIC_FALLBACK when supports_backdrop is false"
        );
        assert_eq!(
            menu_bg.opacity(),
            1.0,
            "dock dropdown background must be fully opaque (no 8% ghost translucent fill)"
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

        for locale in [Locale::EnUs, Locale::ZhCn] {
            let strings = &DevToolsStrings::for_locale(locale);
            let hover_cases = [
                (devtools_pick_button_key(), strings.tooltip_pick),
                (
                    devtools_exploded_view_button_key(),
                    strings.tooltip_exploded_view,
                ),
                (devtools_dock_toggle_key(), strings.tooltip_dock),
                (devtools_close_button_key(), strings.tooltip_close),
                (devtools_search_clear_key(), strings.tooltip_search_clear),
            ];

            for (target_key, expected_tip) in hover_cases {
                let mut state = DevToolsState::new();
                state.open = true;
                state.locale = locale;
                state.search_edit.set_text("Item");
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
        let en = &DevToolsStrings::for_locale(Locale::EnUs);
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
            state.search_edit.set_text(empty_query);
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
        active_state.search_edit.set_text("Item");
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

    #[test]
    fn a11y_tab_renders_red_error_box_for_unannotated_interactive_node() {
        let mut snap = make_rich_snapshot(3);
        if let Some(sel) = snap.selected.as_mut() {
            sel.a11y = None;
            sel.missing_a11y_reason = Some(crate::A11yGapKind::InteractiveAndFocusable);
        }
        let state = DevToolsState {
            active_panel: DevToolsPanel::Elements,
            active_tab: DevToolsTab::A11y,
            selected_key: Some(2),
            ..Default::default()
        };

        let out = emit_devtools_panel(&snap, &state);
        let error_soft_raw = u32::from(Token::ERROR_SOFT.raw());
        let has_error_box = out
            .output
            .primitives
            .iter()
            .any(|p| !prim_has_direct_rgba_fill(p) && p.fill_token_or_uv == error_soft_raw);
        assert!(
            has_error_box,
            "missing-a11y interactive node must render Token::ERROR_SOFT warning box"
        );
        let strings = &DevToolsStrings::for_locale(Locale::EnUs);
        assert!(
            out.selectable_spans
                .iter()
                .any(|s| s.text == strings.a11y_missing_warning_title),
            "A11y tab must emit missing-semantics warning title span"
        );
    }

    #[test]
    fn source_loc_row_elides_front_and_preserves_full_copy_value() {
        let full_loc =
            r"C:\Users\developer\workspace\unbound-ui\crates\unbound-app\src\lib.rs:7233:17";
        let mut snapshot = make_rich_snapshot(4);
        snapshot.selected = Some(DevToolsSelectedDetail {
            source_loc: full_loc.to_owned(),
            ..snapshot.selected.unwrap()
        });
        let mut state = DevToolsState::new();
        state.open = true;

        let emitted = emit_devtools_panel(&snapshot, &state);
        let source_span = emitted
            .selectable_spans
            .iter()
            .find(|s| s.tab_section == crate::DevToolsSpanSection::StylesSource)
            .expect("source location selectable span must be emitted");

        assert_eq!(source_span.value_text.as_deref(), Some(full_loc));
        assert!(
            source_span.text.starts_with('\u{2026}'),
            "long source path should be front-elided with ellipsis, got {:?}",
            source_span.text
        );
        assert!(
            source_span.text.ends_with("lib.rs:7233:17"),
            "elided source path must preserve trailing filename and line:col, got {:?}",
            source_span.text
        );
        assert!(
            source_span.text.len() < full_loc.len(),
            "elided display text should be shorter than full path"
        );
    }

    #[test]
    fn highlight_overlay_clips_partially_visible_node_and_skips_scrolled_out_node() {
        let mut snapshot = make_rich_snapshot(3);
        let viewport_clip = Rect::new(0.0, 100.0, 400.0, 300.0);

        // 1. 部分滚出视口：节点 y=80..120 与视口 y=100..400 相交于 y=100..120，盒模型图元必须挂接裁剪框且零热区。
        let partial_rect = Rect::new(40.0, 80.0, 120.0, 40.0);
        snapshot.nodes[1].world_rect = partial_rect;
        snapshot.nodes[1].clip_rect = Some(viewport_clip);
        if let Some(sel) = snapshot.selected.as_mut() {
            sel.box_model =
                BoxModelMetrics::from_border_rect(partial_rect, [4.0; 4], [1.0; 4], [6.0; 4]);
            sel.clip_rect = Some(viewport_clip);
        }

        let mut state = DevToolsState::new();
        state.selected_key = Some(2);
        state.show_box_model = true;
        state.show_layout_bounds = true;
        state.show_violations = false;

        let out = emit_devtools_highlight_overlay(&snapshot, &state);
        assert!(out.hit.is_none());
        assert!(out.sub_hits.is_empty());
        assert!(
            !out.clips.is_empty(),
            "partially visible highlight must register a GPU clip node"
        );
        assert_eq!(out.clips[0].aabb_clip, [0.0, 100.0, 400.0, 400.0]);
        let clipped_box_prims = out
            .primitives
            .iter()
            .filter(|p| {
                let z = p.depth_u16();
                (DEVTOOLS_HIGHLIGHT_Z_BASE + 10..DEVTOOLS_HIGHLIGHT_Z_BASE + 30).contains(&z)
                    && p.clip_idx == 0
            })
            .count();
        assert!(
            clipped_box_prims > 0,
            "box model fill/outline primitives must reference the scroll clip"
        );

        // 2. 完全滚出视口：节点 y=20..60 与视口 y=100..400 无交集，不应发射任何越界盒模型图元或标牌。
        let offscreen_rect = Rect::new(40.0, 20.0, 120.0, 40.0);
        snapshot.nodes[1].world_rect = offscreen_rect;
        snapshot.nodes[1].clip_rect = Some(viewport_clip);
        if let Some(sel) = snapshot.selected.as_mut() {
            sel.box_model =
                BoxModelMetrics::from_border_rect(offscreen_rect, [0.0; 4], [0.0; 4], [0.0; 4]);
            sel.clip_rect = Some(viewport_clip);
        }
        state.show_layout_bounds = false;
        let out_offscreen = emit_devtools_highlight_overlay(&snapshot, &state);
        assert!(
            out_offscreen.primitives.is_empty(),
            "completely scrolled-out node must not emit floating highlight primitives"
        );
        assert!(out_offscreen.hit.is_none());
        assert!(out_offscreen.sub_hits.is_empty());
    }

    #[test]
    fn panel_tabs_height_zero_inflation_narrow_tightening_and_console_badge() {
        let mut snapshot = make_rich_snapshot(6);
        snapshot.console_stats.unread_error_count = 3;
        let mut state = DevToolsState::new();
        state.open = true;
        state.panel_size = 640.0;

        let out = emit_devtools_panel(&snapshot, &state);
        assert!(
            (out.layout.toolbar_rect.size.y - super::TOOLBAR_HEIGHT).abs() < 1e-3,
            "toolbar height must remain locked at 36px"
        );
        // Every PanelTab / PanelTabClose / PanelAddButton hit must stay within the 36px toolbar band.
        let mut tab_hits = 0usize;
        let mut close_hits = 0usize;
        let mut add_hits = 0usize;
        for h in &out.output.sub_hits {
            match decode_devtools_key(h.node) {
                Some(DevToolsHitTarget::PanelTab(_)) => {
                    tab_hits += 1;
                    assert!(h.bounds.size.y <= super::TOOLBAR_HEIGHT + 0.5);
                }
                Some(DevToolsHitTarget::PanelTabClose(_)) => {
                    close_hits += 1;
                    assert!(h.bounds.size.y <= super::TOOLBAR_HEIGHT + 0.5);
                }
                Some(DevToolsHitTarget::PanelAddButton) => {
                    add_hits += 1;
                    assert!(h.bounds.size.y <= super::TOOLBAR_HEIGHT + 0.5);
                }
                _ => {}
            }
        }
        assert_eq!(tab_hits, 5);
        assert_eq!(close_hits, 5);
        assert_eq!(add_hits, 1);

        // Narrow (< 280px) tightens Adaptive min_width to 56.0 and enables horizontal overflow.
        let narrow_toolbar = Rect::new(0.0, 0.0, 260.0, super::TOOLBAR_HEIGHT);
        let narrow_tabs_rect = super::estimate_panel_tabs_rect(narrow_toolbar, &state);
        let (narrow_desc, panels) =
            super::build_panel_tabs_desc(narrow_tabs_rect, narrow_toolbar.size.x, &state, 3, 0);
        assert_eq!(panels.len(), 5);
        assert_eq!(
            narrow_desc.width_mode,
            unbound_widgets::TabWidthMode::Adaptive {
                min_width: 56.0,
                max_width: 144.0,
            }
        );
        assert!(
            narrow_desc.max_scroll() > 0.0,
            "5 panels inside 260px toolbar must overflow horizontally"
        );
        // Wide (>= 280px) uses min_width 72.0 and displays Console unread badge.
        let wide_toolbar = Rect::new(0.0, 0.0, 640.0, super::TOOLBAR_HEIGHT);
        let wide_tabs_rect = super::estimate_panel_tabs_rect(wide_toolbar, &state);
        let (wide_desc, _) =
            super::build_panel_tabs_desc(wide_tabs_rect, wide_toolbar.size.x, &state, 3, 0);
        assert_eq!(
            wide_desc.width_mode,
            unbound_widgets::TabWidthMode::Adaptive {
                min_width: 72.0,
                max_width: 144.0,
            }
        );
        assert_eq!(
            narrow_desc.style,
            unbound_widgets::TabViewStyle::ShellChrome
        );
        assert!(narrow_desc.shell_bottom_divider);
        assert_eq!(wide_desc.style, unbound_widgets::TabViewStyle::ShellChrome);
        assert!(wide_desc.shell_bottom_divider);
        assert!((wide_tabs_rect.origin.y - wide_toolbar.origin.y).abs() < 1e-3);
        assert!((wide_tabs_rect.size.y - wide_toolbar.size.y).abs() < 1e-3);
        assert_eq!(wide_desc.items.len(), 5);
        assert!(wide_desc.addable);
    }

    #[test]
    fn panel_tabs_shell_chrome_sunken_toolbar_non_piercing_divider_and_pivot_preserved() {
        use crate::DevToolsAction;

        let snapshot = make_rich_snapshot(6);
        let vp = snapshot.viewport;
        let mut state = DevToolsState::new();
        state.open = true;
        state.panel_size = 760.0;

        let sunken_raw = u32::from(Token::SURFACE_SUNKEN.raw());
        let chrome_raw = u32::from(Token::CHROME_SURFACE.raw());
        let divider_raw = u32::from(Token::DIVIDER.raw());
        let header_raw = u32::from(Token::HEADER_BG.raw());

        for active_panel in [DevToolsPanel::Elements, DevToolsPanel::Console] {
            state.apply_action(DevToolsAction::SelectPanel(active_panel), vp);
            let emitted = emit_devtools_panel(&snapshot, &state);
            let toolbar_rect = emitted.layout.toolbar_rect;
            assert!((toolbar_rect.size.y - super::TOOLBAR_HEIGHT).abs() < 1e-3);

            // 1. 顶栏底板使用 SURFACE_SUNKEN。
            let has_sunken_toolbar = emitted.output.primitives.iter().any(|p| {
                prim_matches_rect(p, toolbar_rect)
                    && !prim_has_direct_rgba_fill(p)
                    && p.fill_token_or_uv == sunken_raw
            });
            assert!(
                has_sunken_toolbar,
                "toolbar background for {active_panel:?} must use Token::SURFACE_SUNKEN"
            );

            // 2. 激活标签卡片高度为 32px（36px - 4px 紧凑顶留白），底边贴齐 toolbar_rect.max().y，且底面为 CHROME_SURFACE。
            let active_tab_rect = find_hit_rect(&emitted, devtools_panel_tab_key(active_panel));
            assert!(
                (active_tab_rect.size.y - 32.0).abs() < 1e-3,
                "compact ShellChrome active tab height must be 32px, got {}",
                active_tab_rect.size.y
            );
            assert!(
                (active_tab_rect.max().y - toolbar_rect.max().y).abs() < 1e-3,
                "active ShellChrome tab must align flush with toolbar bottom"
            );
            let has_active_chrome_surface = emitted.output.primitives.iter().any(|p| {
                prim_matches_rect(p, active_tab_rect)
                    && !prim_has_direct_rgba_fill(p)
                    && p.fill_token_or_uv == chrome_raw
                    && p.opacity() > 0.5
            });
            assert!(
                has_active_chrome_surface,
                "active ShellChrome tab for {active_panel:?} must emit Token::CHROME_SURFACE card"
            );

            // 3. 底边 1px DIVIDER 在工具栏左右两侧补齐，且任何可见底线均不穿过激活标签卡片或其左右 8px 外凹角。
            let divider_y = toolbar_rect.max().y - 1.0;
            let visible_bottom_dividers: Vec<Rect> = emitted
                .output
                .primitives
                .iter()
                .filter(|p| {
                    !prim_has_direct_rgba_fill(p)
                        && p.fill_token_or_uv == divider_raw
                        && p.opacity() > 0.5
                        && (p.local_pos[1] - divider_y).abs() < 0.5
                        && (p.size[1] - 1.0).abs() < 0.5
                        && p.size[0] > 0.5
                })
                .map(prim_rect)
                .collect();
            assert!(
                visible_bottom_dividers
                    .iter()
                    .any(|r| (r.origin.x - toolbar_rect.origin.x).abs() < 0.5),
                "left toolbar bottom divider segment must start at toolbar left edge"
            );
            assert!(
                visible_bottom_dividers
                    .iter()
                    .any(|r| (r.max().x - toolbar_rect.max().x).abs() < 0.5),
                "right toolbar bottom divider segment must reach toolbar right edge"
            );
            let flare_left = active_tab_rect.origin.x - 8.0;
            let flare_right = active_tab_rect.max().x + 8.0;
            for r in &visible_bottom_dividers {
                let overlaps_active_span =
                    r.origin.x < flare_right - 0.5 && r.max().x > flare_left + 0.5;
                assert!(
                    !overlaps_active_span,
                    "bottom 1px DIVIDER {r:?} must not pierce active tab + 8px concave flares ({flare_left}..{flare_right}) for {active_panel:?}"
                );
            }

            // 4. Elements 详情区底部二级 Pivot 标签栏（「样式 / 无障碍 / 事件」）行为与样式零回归。
            if active_panel == DevToolsPanel::Elements {
                let has_pivot_header = emitted.output.primitives.iter().any(|p| {
                    prim_matches_rect(p, emitted.layout.tab_bar_rect)
                        && !prim_has_direct_rgba_fill(p)
                        && p.fill_token_or_uv == header_raw
                });
                assert!(
                    has_pivot_header,
                    "secondary detail Pivot tab bar must keep Token::HEADER_BG strip"
                );
                for tab in DevToolsTab::ALL {
                    let tab_hit = find_hit_rect(&emitted, crate::devtools_tab_key(tab));
                    assert!(
                        tab_hit.size.x > 0.0 && tab_hit.size.y > 0.0,
                        "secondary Pivot tab {tab:?} must keep valid hit rect"
                    );
                }
            }
        }
    }

    #[test]
    fn panel_close_neighbors_sole_panel_guard_and_add_menu_toggle() {
        use crate::{DevToolsAction, DevToolsLayoutSnapshot};

        let snapshot = make_rich_snapshot(6);
        let vp = snapshot.viewport;
        let mut state = DevToolsState::new();
        state.open = true;
        state.panel_size = 640.0;

        // Close active middle panel (Console at index 1) -> switches to right neighbor (Performance).
        state.apply_action(DevToolsAction::SelectPanel(DevToolsPanel::Console), vp);
        state.apply_action(DevToolsAction::ClosePanel(DevToolsPanel::Console), vp);
        assert_eq!(state.active_panel, DevToolsPanel::Performance);
        assert_eq!(state.open_panels.len(), 4);

        // Close active last panel (Vram) -> switches to left neighbor (Frame).
        state.apply_action(DevToolsAction::SelectPanel(DevToolsPanel::Vram), vp);
        state.apply_action(DevToolsAction::ClosePanel(DevToolsPanel::Vram), vp);
        assert_eq!(state.active_panel, DevToolsPanel::Frame);

        // Close until only 1 panel remains (Elements).
        state.apply_action(DevToolsAction::ClosePanel(DevToolsPanel::Frame), vp);
        state.apply_action(DevToolsAction::ClosePanel(DevToolsPanel::Performance), vp);
        assert_eq!(state.open_panels, vec![DevToolsPanel::Elements]);
        assert_eq!(state.active_panel, DevToolsPanel::Elements);

        // Closing the sole remaining panel is a no-op.
        state.apply_action(DevToolsAction::ClosePanel(DevToolsPanel::Elements), vp);
        assert_eq!(state.open_panels, vec![DevToolsPanel::Elements]);

        // Sole remaining panel hides close button in emitted hits.
        let out_sole = emit_devtools_panel(&snapshot, &state);
        let close_count = out_sole
            .output
            .sub_hits
            .iter()
            .filter(|h| {
                matches!(
                    decode_devtools_key(h.node),
                    Some(DevToolsHitTarget::PanelTabClose(_))
                )
            })
            .count();
        assert_eq!(close_count, 0, "sole remaining tab must hide close button");

        // Open '+' add menu -> sole panel item is disabled (cannot uncheck), other 4 items enabled.
        state.apply_action(DevToolsAction::TogglePanelAddMenu, vp);
        assert!(state.panel_add_menu_open);
        let out_menu = emit_devtools_panel(&snapshot, &state);
        assert!(
            out_menu
                .output
                .sub_hits
                .iter()
                .any(|h| decode_devtools_key(h.node)
                    == Some(DevToolsHitTarget::PanelAddMenuItem(DevToolsPanel::Console))),
            "add menu must expose clickable Console item"
        );
        assert!(
            !out_menu
                .output
                .sub_hits
                .iter()
                .any(|h| decode_devtools_key(h.node)
                    == Some(DevToolsHitTarget::PanelAddMenuItem(DevToolsPanel::Elements))),
            "sole remaining Elements item must be disabled in add menu"
        );

        // Toggling Console re-opens and activates it, closing the add menu.
        state.apply_action(
            DevToolsAction::TogglePanelVisible(DevToolsPanel::Console),
            vp,
        );
        assert!(!state.panel_add_menu_open);
        assert_eq!(state.active_panel, DevToolsPanel::Console);
        assert!(state.open_panels.contains(&DevToolsPanel::Console));

        // Layout snapshot round-trip preserves open_panels & active_panel, and Default works.
        let snap = state.layout_snapshot();
        assert_eq!(snap.active_panel, DevToolsPanel::Console);
        assert_eq!(snap.open_panels, state.open_panels);
        let mut restored = DevToolsState::new();
        restored.apply_layout_snapshot(&snap, vp);
        assert_eq!(restored.active_panel, DevToolsPanel::Console);
        assert_eq!(restored.open_panels, snap.open_panels);
        let def = DevToolsLayoutSnapshot::default();
        assert_eq!(def.open_panels, DevToolsPanel::ALL.to_vec());
        assert_eq!(def.active_panel, DevToolsPanel::Elements);
    }

    #[test]
    fn cross_topic_guardrails_keyspace_layer_z_idle_redraw_and_adr0024_default() {
        use crate::{DevToolsAction, is_devtools_focus_id};

        let snapshot = make_rich_snapshot(6);
        let vp = snapshot.viewport;

        // 1. ADR-0024 default TreeView density zero-regression (Standard = 36px).
        let default_tree = unbound_widgets::TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, 240.0));
        assert_eq!(
            default_tree.density,
            unbound_widgets::TreeViewDensity::Standard
        );
        assert!((default_tree.density.row_height() - 36.0).abs() < 1e-3);

        // 2. Across all 5 panels + open PanelAddMenu:
        //    100% keys satisfy is_devtools_key(), layer == DEBUG_LAYER, Z within DEVTOOLS_PANEL_Z_BASE..=MAX,
        //    and no leaked container Tabs fallback hit.
        let mut state = DevToolsState::new();
        state.open = true;
        state.panel_size = 760.0;
        for &panel in &DevToolsPanel::ALL {
            state.apply_action(DevToolsAction::SelectPanel(panel), vp);
            state.panel_add_menu_open = true;
            let out = emit_devtools_panel(&snapshot, &state);
            if let Some(panel_hit) = &out.output.hit {
                assert!(is_devtools_key(panel_hit.node));
                assert_eq!(panel_hit.layer, DEBUG_LAYER);
                assert_ne!(
                    decode_devtools_key(panel_hit.node),
                    Some(DevToolsHitTarget::PanelTabsStrip)
                );
            }
            for h in &out.output.sub_hits {
                assert!(
                    is_devtools_key(h.node),
                    "non-devtools hit key {:#x} leaked on panel {panel:?}",
                    h.node
                );
                assert_eq!(h.layer, DEBUG_LAYER);
                assert!(
                    (u32::from(DEVTOOLS_PANEL_Z_BASE)..=u32::from(DEVTOOLS_PANEL_Z_MAX))
                        .contains(&h.z),
                    "hit z_index {} out of panel range on panel {panel:?}",
                    h.z
                );
                assert_ne!(
                    decode_devtools_key(h.node),
                    Some(DevToolsHitTarget::PanelTabsStrip),
                    "Tabs container fallback hit must be cleared"
                );
            }
            for &(a11y_key, _) in &out.output.sub_a11y {
                assert!(
                    is_devtools_key(a11y_key),
                    "non-devtools a11y id {:#x} leaked on panel {panel:?}",
                    a11y_key
                );
            }
            for emit_cmd in &out.focus_payload.focus_emits {
                match emit_cmd {
                    unbound_widgets::FocusEmit::Node(node) => {
                        let fid = node.id.raw();
                        assert!(
                            is_devtools_key(fid) || is_devtools_focus_id(node.id),
                            "non-devtools focus node id {fid:#x} leaked on panel {panel:?}"
                        );
                    }
                    unbound_widgets::FocusEmit::BeginScope(scope) => {
                        let sid = scope.id.raw();
                        assert!(
                            is_devtools_key(sid)
                                || is_devtools_focus_id(unbound_input::FocusId::new(sid))
                                || (sid & 0xFFFF_FFFF_0000_0000) == 0xDE07_0001_0000_0000,
                            "non-devtools focus scope id {sid:#x} leaked on panel {panel:?}"
                        );
                    }
                    unbound_widgets::FocusEmit::EndScope => {}
                }
            }
            state.panel_add_menu_open = false;
        }

        // 3. ADR-0071 idle zero-redraw guardrail: at rest and after panel transitions, !is_animating().
        assert!(!state.is_animating(), "DevToolsState must be idle at rest");
        state.apply_action(DevToolsAction::ClosePanel(DevToolsPanel::Vram), vp);
        state.apply_action(DevToolsAction::TogglePanelVisible(DevToolsPanel::Vram), vp);
        assert!(
            !state.is_animating(),
            "DevToolsState must remain idle after panel close/reopen without continuous redraw"
        );
    }

    #[test]
    fn devtools_status_bar_collapses_low_priority_items_and_opens_overflow_popover() {
        let mut snapshot = DevToolsSnapshot {
            viewport: Vec2::new(1280.0, 800.0),
            ..DevToolsSnapshot::default()
        };
        snapshot.perf.fps = 60.0;
        let mut state = DevToolsState::new();
        state.open = true;

        // 宽底栏：P0/P1/P2 全部可见，无 `+N` 溢出按钮
        let wide_desc = super::build_devtools_status_bar_desc(
            Rect::new(0.0, 776.0, 420.0, 24.0),
            &snapshot,
            &state,
            100,
        );
        let wide_layout = unbound_widgets::compute_status_bar_layout(&wide_desc);
        assert_eq!(wide_layout.visible_slots.len(), 4);
        assert!(wide_layout.overflow_indices.is_empty());
        assert!(wide_layout.overflow_button_rect.is_none());

        // 窄底栏：P2 项（Viewport / Dock）自动折叠进 `+N` 溢出菜单，P0 项保持可见
        let narrow_desc = super::build_devtools_status_bar_desc(
            Rect::new(0.0, 776.0, 140.0, 24.0),
            &snapshot,
            &state,
            100,
        );
        let narrow_layout = unbound_widgets::compute_status_bar_layout(&narrow_desc);
        assert!(!narrow_layout.overflow_indices.is_empty());
        assert!(narrow_layout.overflow_button_rect.is_some());

        // 切换溢出 Popover 打开并验证无障碍节点与 Esc 关闭
        assert_eq!(
            state.toggle_status_bar_overflow(),
            unbound_widgets::StatusBarEvent::OverflowToggled(true)
        );
        let mut out = unbound_widgets::WidgetOutput::default();
        let _ = unbound_widgets::emit_responsive_status_bar(
            &mut out,
            super::DEVTOOLS_STATUS_BAR_BASE_ID,
            &narrow_desc,
            &state.status_bar,
        );
        assert!(
            out.sub_a11y
                .iter()
                .all(|&(id, _)| crate::is_devtools_key(id))
        );
        assert!(out.sub_a11y.len() >= 3);
        assert_eq!(
            state.dismiss_status_bar_overflow(),
            unbound_widgets::StatusBarEvent::OverflowDismissed
        );
        assert!(!state.status_bar.overflow_open);
    }
}
