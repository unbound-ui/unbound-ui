//! DevTools 检查器及调试循环的运行时侧实现。
//!
//! 检查器刻意*不是*应用布局树中的控件：它在帧末直接读取运行时使用的同一份
//! [`UiWorld`]、[`Semantics`]、[`SceneCollector`] 与 [`ThemeLut`]，
//! 生成只读 [`DevToolsSnapshot`] 并委托 `unbound-widgets::devtools` 纯函数发射器绘制
//! 画布四层盒模型高亮层与可交互停靠面板，开关检查器绝不会触发应用重新布局或空闲自激重绘
//! （ADR-0071）。
//!
//! 当开启无头几何体检（`debug_sanitizers`）时，每帧还会被镜像为 [`unbound_headless::Frame`]
//! 并运行五项检查器。违规项以静态高对比双层红框与面板条目呈现。

use std::collections::{HashMap, VecDeque};

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_a11y::{MAX_TREE_DEPTH, Semantics};
use unbound_abi::{
    Dim, DimUnit, Display, LayerTier, NodeFlags, NodeTag, RawNodeDesc, unpack_rgba8,
};
use unbound_devtools::{
    A11yGapKind, A11yNodeInfo, BoxModelMetrics, DevToolsAction, DevToolsNodeItem, DevToolsPanel,
    DevToolsPanelLayout, DevToolsSelectableSpan, DevToolsSelectedDetail, DevToolsSnapshot,
    DevToolsState, EventTraceEntry, PerfSummary, StyleProperty, StylePropertyGroup, ViolationEntry,
    is_devtools_key,
};
use unbound_gpu::data::{
    CLIP_NONE, GpuPayload, GpuPrimitiveInstance, PassLayer, PrimType, SubElement,
};
use unbound_headless::{Diagnostic, Frame, NodeKind, NodeSnapshot, SourceLoc};
use unbound_input::{DEBUG_LAYER, HitRegion, PointerButton, pick_stack};
use unbound_layout::LayoutStats;
use unbound_math::color::{Color, linear_to_srgb};
use unbound_math::{Rect, Vec2, f16};
use unbound_theme::{ThemeLut, Token};
use unbound_widgets::overlay::OverlayEntry;
use unbound_widgets::{
    OverlayElevationTier, OverlayPaddingPreset, PerformanceSnapshot, SceneCollector, SurfaceChrome,
    SurfaceContext, TelemetryMode,
};
use unbound_world::{NodeDebugMeta, NodeId, UiWorld};

use crate::floating_surface::FloatingSurfaceDesc;
use crate::flyout::FlyoutSizing;
use crate::i18n::I18nBundle;
use crate::performance::PerformanceCollector;

/// App Inspector 调试覆盖层的最高绘制深度（锚定于 [`LayerTier::TopMost`] 上界，消除 `u16::MAX` 硬编码）。
pub const INSPECTOR_Z: u16 = LayerTier::TOP_MOST_MAX;
/// App Inspector 侧边检查面板底板绘制深度基准（严格位于 [`LayerTier::TopMost`] 内）。
pub const INSPECTOR_PANEL_Z_BASE: u16 = INSPECTOR_Z - 20;
/// App Inspector 官方非阻断悬浮面通道的稳定浮层节点键。
pub const INSPECTOR_OVERLAY_KEY: u64 = unbound_devtools::devtools_panel_key();

/// 右侧面板默认旧版宽度常量（兼容既有引用，逻辑像素）。
pub const PANEL_WIDTH: f32 = 300.0;
/// 标题条高度常量（兼容既有引用，逻辑像素）。
pub const PANEL_HEADER: f32 = 26.0;
/// 事件冒泡历史保留条数上限。
const MAX_EVENT_TRACE_HISTORY: usize = 200;
/// 节点树单行可读标签最大字符数。
const MAX_NODE_LABEL_CHARS: usize = 48;

/// 从 world 解析出的单帧盒模型。
#[derive(Clone, Debug, PartialEq)]
pub struct InspectorNode {
    pub id: NodeId,
    /// 稳定语义键（`RawNodeDesc::key`）。
    pub key: u64,
    /// 节点构建源码位置。
    pub source: SourceLoc,
    /// 外边距盒（边框盒向外扩展声明的外边距）。
    pub margin: Rect,
    /// 边框盒——节点自身的 `world_rect`。
    pub border: Rect,
    /// 边框盒减去边框宽度。
    pub padding: Rect,
    /// 内边距盒减去内边距。
    pub content: Rect,
}

/// 单帧节点在宿主内容局部坐标系中的已滚动屏幕几何与可见裁剪信息。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NodeScreenEntry {
    /// 节点累积的祖先滚动偏移（遇 Portal 根节点清零）。
    pub accum_scroll: Vec2,
    /// 节点在宿主内容局部坐标系中的已滚动屏幕矩形（`world_rect.translate(-accum_scroll)`）。
    pub screen_rect: Rect,
    /// 沿非 Portal 祖先链与所有 `SCROLL_X | SCROLL_Y | CLIP` 祖先 `screen_rect` 逐级求交得到的可见裁剪框；
    /// `None` 表示无祖先裁剪约束。
    pub visible_clip: Option<Rect>,
    /// 节点是否被祖先裁剪框完全裁空（已滚出视口，不可见）。
    pub clipped_out: bool,
    /// 节点是否位于 Portal 浮层子树内。
    pub is_portal: bool,
}

/// 单帧 `UiWorld` 节点屏幕几何投影表（单遍 `O(N)` 前序遍历计算，复用于快照、盒模型、高亮裁剪与拾取）。
#[derive(Clone, Debug, Default)]
pub struct NodeScreenGeometry {
    entries: FxHashMap<NodeId, NodeScreenEntry>,
}

impl NodeScreenGeometry {
    /// 基于当帧滚动容器偏移表（来自 `ScrollScopeBegin` → `ScrollState::offset()`，严守 ADR-0057），
    /// 单遍 `O(N)` 前序遍历 `UiWorld` 计算每个节点的已滚动屏幕矩形与可见裁剪框。
    #[must_use]
    pub fn compute(world: &UiWorld, scroll_offsets: &FxHashMap<NodeId, Vec2>) -> Self {
        let root = world.root();
        let ids: Vec<NodeId> = world.walk(root).collect();
        let mut entries: FxHashMap<NodeId, NodeScreenEntry> = FxHashMap::default();
        entries.reserve(ids.len());
        let mut child_scroll: FxHashMap<NodeId, Vec2> = FxHashMap::default();
        child_scroll.reserve(ids.len());
        let mut child_clip: FxHashMap<NodeId, (Option<Rect>, bool)> = FxHashMap::default();
        child_clip.reserve(ids.len());

        for id in ids {
            let data = world.node(id);
            let is_root = id == root || data.parent == id;
            let is_portal_root = matches!(data.tag(), NodeTag::Portal)
                || data.desc.has(NodeFlags::PORTAL_ROOT)
                || data.state.contains(unbound_world::NodeState::PORTAL);
            let parent_is_portal = if is_root {
                false
            } else {
                entries.get(&data.parent).is_some_and(|p| p.is_portal)
            };
            let is_portal = parent_is_portal || is_portal_root;

            let (accum_scroll, visible_clip, ancestor_clipped_out) = if is_root || is_portal_root {
                (Vec2::ZERO, None, false)
            } else {
                let scroll = child_scroll
                    .get(&data.parent)
                    .copied()
                    .unwrap_or(Vec2::ZERO);
                let (clip, c_out) = child_clip
                    .get(&data.parent)
                    .copied()
                    .unwrap_or((None, false));
                (scroll, clip, c_out)
            };

            let screen_rect = data.world_rect.translate(-accum_scroll);
            let clipped_out = ancestor_clipped_out
                || visible_clip
                    .is_some_and(|c| c.is_empty() || screen_rect.intersect(&c).is_empty());

            entries.insert(
                id,
                NodeScreenEntry {
                    accum_scroll,
                    screen_rect,
                    visible_clip,
                    clipped_out,
                    is_portal,
                },
            );

            // 滚动容器自身的偏移仅作用于后代，裁剪容器自身的 `screen_rect` 仅裁剪后代。
            let is_scroll =
                data.desc.has(NodeFlags::SCROLL_X) || data.desc.has(NodeFlags::SCROLL_Y);
            let is_clip = is_scroll || data.desc.has(NodeFlags::CLIP);
            let own_scroll = if is_scroll {
                scroll_offsets.get(&id).copied().unwrap_or(Vec2::ZERO)
            } else {
                Vec2::ZERO
            };
            child_scroll.insert(id, accum_scroll + own_scroll);
            let next_clip = if ancestor_clipped_out {
                (Some(Rect::ZERO), true)
            } else if is_clip {
                let merged = match visible_clip {
                    Some(parent_c) => parent_c.intersect(&screen_rect),
                    None => screen_rect,
                };
                (Some(merged), merged.is_empty())
            } else {
                (visible_clip, false)
            };
            child_clip.insert(id, next_clip);
        }

        Self { entries }
    }

    /// 查询节点投影条目。
    #[must_use]
    pub fn get(&self, id: NodeId) -> Option<&NodeScreenEntry> {
        self.entries.get(&id)
    }

    /// 返回节点在宿主内容局部坐标系中的已滚动屏幕矩形（未建表时回退 `world_rect`）。
    #[must_use]
    pub fn screen_rect(&self, world: &UiWorld, id: NodeId) -> Rect {
        self.entries
            .get(&id)
            .map_or_else(|| world.node(id).world_rect, |e| e.screen_rect)
    }

    /// 返回节点写入快照/高亮的可见裁剪框（已完全裁空时返回 `Some(Rect::ZERO)`）。
    #[must_use]
    pub fn snapshot_clip_rect(&self, id: NodeId) -> Option<Rect> {
        let entry = self.entries.get(&id)?;
        if entry.clipped_out {
            Some(Rect::ZERO)
        } else {
            entry.visible_clip
        }
    }
}

/// 待绘制的单条检查器违规项。
#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    pub node: u64,
    pub rect: Rect,
    pub rule: &'static str,
    pub message: String,
}

/// 检查器向单帧贡献的调试覆盖层（保留旧版公开结构体契约）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InspectorScene {
    /// 始终为 [`PassLayer::Debug`]：调用方在主场景之后追加。
    pub layer: PassLayer,
    pub primitives: Vec<GpuPrimitiveInstance>,
    pub payloads: Vec<GpuPayload>,
    /// 指针悬停时拾取到的节点。
    pub node: Option<InspectorNode>,
    pub violations: Vec<Violation>,
    /// 由 host 绘制在面板内的文本（host 拥有字体）。
    pub lines: Vec<String>,
}

impl InspectorScene {
    /// 无任何调试内容可追加时为 true。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.primitives.is_empty()
    }
}

/// 最近一次离散事件的冒泡路径记录（用于 DevTools 面板与无头调试）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventTrace {
    /// 事件类别名称（如 `"Click"`、`"PointerDown"`、`"Wheel"`、`"Key"`）。
    pub kind: &'static str,
    /// 实际依次派发到的逻辑祖先节点链（由内向外）。
    pub path: Vec<u64>,
    /// 若某一级返回 `Propagation::Stop` 终止传播，则记录该节点键。
    pub stopped_at: Option<u64>,
}

/// 检查器状态：启用标志、拾取节点、违规列表、事件追踪与 DevTools 面板交互状态。
#[derive(Clone, Debug, Default)]
pub struct Inspector {
    enabled: bool,
    pick: Option<InspectorNode>,
    violations: Vec<Violation>,
    last_event: Option<EventTrace>,
    event_history: VecDeque<EventTraceEntry>,
    devtools: DevToolsState,
    last_snapshot: Option<DevToolsSnapshot>,
    last_panel_layout: Option<DevToolsPanelLayout>,
    last_tree_content_height: f32,
    last_detail_content_height: f32,
    /// Pick 模式在页面区域按下锁定节点后，吞噬配对按键的 `pointer_up`，防止底层按钮误触发。
    pick_swallow_next_up: Option<PointerButton>,
    /// 面板热区消费 `pointer_down` 后，吞噬配对按键的 `pointer_up`，防止穿透到底层应用。
    panel_swallow_next_up: Option<PointerButton>,
    /// 抽屉边缘拖拽缩放的起始指针位置与初始面板尺寸。
    resize_drag_origin: Option<(Vec2, f32)>,
    /// Elements 树区与详情区分隔条拖拽的起始指针位置与初始分割比例。
    splitter_drag_origin: Option<(Vec2, f32)>,
    /// VRAM 面板按需采集的 L1 显存资源总览快照缓存。
    vram_inventory: Option<unbound_gpu::GpuVramInventorySnapshot>,
    /// VRAM 面板按需采集的 L2 图集装箱子项明细缓存（仅针对展开或选中的页）。
    vram_sub_items: FxHashMap<u64, std::sync::Arc<[unbound_gpu::VramSubItem]>>,
    /// 最近一次采集 VRAM L1 快照的时间戳（毫秒，用于 250ms 节流）。
    vram_last_sample_ms: Option<f64>,
    /// 一次性主动刷新 VRAM 快照请求（在 Freeze 模式下或首次打开无快照时触发单帧采集）。
    vram_refresh_requested: bool,
    /// 最近一帧面板发射产出的统一可滚动区域真源（停靠与独立窗口共享）。
    last_scroll_areas: Vec<unbound_widgets::scroll::ScrollableArea>,
    /// 当前正在拖拽的 DevTools 滚动条滑块会话（停靠与独立窗口共享）。
    scrollbar_drag: Option<DevToolsScrollbarDrag>,
    /// 主视口 `PickMode::Pixel` 当前悬停的宿主物理像素坐标 `[px, py]`。
    hovered_pick_pixel: Option<[u32; 2]>,
    /// 最近一帧 `Frame` 面板事件树总内容高度（供 `frame_events_scroll` 钳制）。
    last_frame_events_content_height: f32,
    /// 最近一帧 `Frame` 面板检查器总内容高度（供 `frame_inspector_scroll` 钳制）。
    last_frame_inspector_content_height: f32,
    /// 最近一帧 `Frame` 面板三档响应式布局几何缓存（供画布点选、滚轮与分隔条拖拽复用）。
    last_frame_layout: Option<unbound_devtools::FramePanelLayout>,
    /// `Frame` 面板宽屏左栏分隔条拖拽起点与初始比例。
    frame_left_splitter_drag: Option<(Vec2, f32)>,
    /// `Frame` 面板宽屏/中屏右栏分隔条拖拽起点与初始比例。
    frame_right_splitter_drag: Option<(Vec2, f32)>,
    /// `Frame` 面板双槽卷帘对比分割线是否处于拖拽态。
    frame_wipe_dragging: bool,
    /// `Frame` 面板共享纹理画布左键拖拽平移的上一指针坐标。
    frame_pan_last_pos: Option<Vec2>,
}

/// DevTools 面板 8 个可滚动区域的原生滑块拖拽会话（停靠与独立窗口共享）。
#[derive(Clone, Debug, PartialEq)]
pub struct DevToolsScrollbarDrag {
    /// 对应可滚动区域的所有者键（`devtools_*_scroll_key()`）。
    pub owner_key: u64,
    /// 拖拽轴向（垂直或水平滚动条）。
    pub axis: unbound_widgets::scroll::ScrollbarAxis,
    /// 拖拽启动时锁定的可滚动区域快照，确保拖拽行程稳定。
    pub area: unbound_widgets::scroll::ScrollableArea,
    /// 拖拽启动时指针在滑块内的轴向偏移（逻辑像素）。
    pub grab_offset: f32,
    /// 拖拽启动时的滑块长度（逻辑像素）。
    pub thumb_len: f32,
}

/// VRAM L1 显存快照自动采样最小节流间隔（毫秒，ADR-0083）。
pub const VRAM_INVENTORY_SAMPLE_INTERVAL_MS: f64 = 250.0;

impl Inspector {
    /// 创建默认关闭的检查器实例。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 请求在下一帧立即采集一帧 L1 VRAM 快照（即使当前处于 Frozen 冻结态）。
    pub fn request_vram_refresh(&mut self) {
        self.vram_refresh_requested = true;
    }

    /// 严格守卫 ADR-0071：仅当 `open && active_panel == DevToolsPanel::Vram` 且未冻结（或存在显式单帧刷新请求）时返回 `true`。
    #[must_use]
    pub fn should_sample_vram(&self, now_ms: f64) -> bool {
        if !self.enabled || self.devtools.active_panel != DevToolsPanel::Vram {
            return false;
        }
        if self.vram_refresh_requested || self.vram_inventory.is_none() {
            return true;
        }
        if self.devtools.vram.frozen {
            return false;
        }
        if let Some(last_ms) = self.vram_last_sample_ms
            && now_ms - last_ms < VRAM_INVENTORY_SAMPLE_INTERVAL_MS
        {
            return false;
        }
        true
    }

    /// 写入最新采集的 L1 显存总览快照与采样时间戳。
    pub fn set_vram_inventory(&mut self, inv: unbound_gpu::GpuVramInventorySnapshot, now_ms: f64) {
        self.vram_inventory = Some(inv);
        self.vram_last_sample_ms = Some(now_ms);
        self.vram_refresh_requested = false;
    }

    /// 只读访问当前缓存的 L1 显存总览快照。
    #[must_use]
    pub const fn vram_inventory(&self) -> Option<&unbound_gpu::GpuVramInventorySnapshot> {
        self.vram_inventory.as_ref()
    }

    /// 写入按需采集的 L2 图集子项明细缓存。
    pub fn set_vram_sub_items(
        &mut self,
        items: FxHashMap<u64, std::sync::Arc<[unbound_gpu::VramSubItem]>>,
    ) {
        self.vram_sub_items = items;
    }

    /// 只读访问当前缓存的 L2 图集子项明细。
    #[must_use]
    pub const fn vram_sub_items(
        &self,
    ) -> &FxHashMap<u64, std::sync::Arc<[unbound_gpu::VramSubItem]>> {
        &self.vram_sub_items
    }

    /// 只读查询指定资源的 L2 图集子项明细。
    #[must_use]
    pub fn vram_sub_items_for(&self, resource_id: u64) -> Option<&[unbound_gpu::VramSubItem]> {
        self.vram_sub_items
            .get(&resource_id)
            .map(std::sync::Arc::as_ref)
    }

    /// 写入或更新指定资源的 L2 图集子项明细缓存。
    pub fn insert_vram_sub_items(
        &mut self,
        resource_id: u64,
        items: Vec<unbound_gpu::VramSubItem>,
    ) {
        self.vram_sub_items
            .insert(resource_id, std::sync::Arc::from(items));
    }

    /// 清空 VRAM L1/L2 缓存（面板关闭或切换至其他页签时释放内存）。
    pub fn clear_vram_cache(&mut self) {
        self.vram_inventory = None;
        self.vram_sub_items.clear();
        self.vram_last_sample_ms = None;
        self.vram_refresh_requested = false;
    }

    /// 冻结态下当底层资源已销毁或代次变更时，将缓存快照中对应资源诚实降级为不可预览。
    pub fn mark_frozen_vram_resource_stale(&mut self, resource_id: u64) {
        if let Some(inv) = self.vram_inventory.as_mut()
            && let Some(res) = inv.resources.iter_mut().find(|r| r.id == resource_id)
        {
            res.previewable = false;
        }
        if let Some(snap) = self.last_snapshot.as_mut()
            && let Some(inv) = snap.vram_inventory.as_mut()
            && let Some(res) = inv.resources.iter_mut().find(|r| r.id == resource_id)
        {
            res.previewable = false;
        }
    }

    /// 切换开关状态；返回新状态，并同步 `DevToolsState::open`。
    pub fn toggle(&mut self) -> bool {
        self.enabled = !self.enabled;
        self.sync_devtools_open();
        self.enabled
    }

    /// 显式设置开关状态，并同步 `DevToolsState::open`。
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.sync_devtools_open();
    }

    /// 关闭检查器并同步清空全部瞬态交互状态。
    pub fn close(&mut self) {
        self.set_enabled(false);
    }

    /// 将 `enabled` 同步到 `DevToolsState`；关闭时清空瞬态交互状态。
    fn sync_devtools_open(&mut self) {
        self.devtools.open = self.enabled;
        if !self.enabled {
            self.devtools.pick_mode = unbound_devtools::DevToolsPickMode::Off;
            self.devtools.inspect_intercept_mode = false;
            self.devtools.search_focused = false;
            self.devtools.style_filter_focused = false;
            self.devtools.resizing = false;
            self.devtools.dock_menu_open = false;
            self.devtools.target_menu_open = false;
            self.devtools.hovered_tree_key = None;
            self.devtools.clear_text_selection();
            self.devtools.panel_has_focus = false;
            self.devtools.close_context_menu();
            self.devtools.frame.search_focused = false;
            self.devtools.frame.history_dropdown_open = false;
            self.devtools.frame.texture.channel_dropdown_open = false;
            self.devtools.frame.texture.compare_dragging = false;
            self.devtools.frame.texture.panning = false;
            self.devtools.frame.texture.diagnostic_mode = unbound_gpu::DiagnosticViewMode::Normal;
            self.devtools.frame.texture.diagnostic_surface =
                unbound_gpu::DiagnosticSurface::FrozenCanvas;
            self.resize_drag_origin = None;
            self.splitter_drag_origin = None;
            self.scrollbar_drag = None;
            self.hovered_pick_pixel = None;
            self.frame_left_splitter_drag = None;
            self.frame_right_splitter_drag = None;
            self.frame_wipe_dragging = false;
            self.frame_pan_last_pos = None;
            self.last_frame_layout = None;
            self.last_scroll_areas.clear();
        }
    }

    /// 返回当前是否已开启检查器 / DevTools。
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// 返回当前是否已开启检查器 / DevTools（[`Self::enabled`] 的语义别名）。
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.enabled
    }

    /// 只读访问 DevTools 面板状态机。
    #[must_use]
    pub const fn devtools(&self) -> &DevToolsState {
        &self.devtools
    }

    /// 可变访问 DevTools 面板状态机。
    pub fn devtools_mut(&mut self) -> &mut DevToolsState {
        &mut self.devtools
    }

    /// 返回最近一帧采集的 DevTools 只读快照。
    #[must_use]
    pub fn last_snapshot(&self) -> Option<&DevToolsSnapshot> {
        self.last_snapshot.as_ref()
    }

    /// 返回最近一帧计算的 DevTools 面板区域切分。
    #[must_use]
    pub const fn last_panel_layout(&self) -> Option<DevToolsPanelLayout> {
        self.last_panel_layout
    }

    /// 返回最近一帧 Elements 树区内容总高度（逻辑像素）。
    #[must_use]
    pub const fn last_tree_content_height(&self) -> f32 {
        self.last_tree_content_height
    }

    /// 返回最近一帧详情区内容总高度（逻辑像素）。
    #[must_use]
    pub const fn last_detail_content_height(&self) -> f32 {
        self.last_detail_content_height
    }

    /// 缓存最近一帧发射产出的快照、面板布局与滚动内容高度，供交互阶段消费。
    pub fn set_last_frame_state(
        &mut self,
        snapshot: DevToolsSnapshot,
        layout: DevToolsPanelLayout,
        tree_content_height: f32,
        detail_content_height: f32,
    ) {
        self.last_snapshot = Some(snapshot);
        self.last_panel_layout = Some(layout);
        self.last_tree_content_height = tree_content_height;
        self.last_detail_content_height = detail_content_height;
    }

    /// 同步本帧面板发射产出的可选中文本跨度列表与右键菜单/级联子菜单布局矩形。
    pub fn sync_emitted_panel_state(
        &mut self,
        selectable_spans: Vec<DevToolsSelectableSpan>,
        context_menu_rect: Rect,
        context_menu_item_rects: Vec<Rect>,
        context_submenu_rect: Option<Rect>,
        context_submenu_item_rects: Vec<Rect>,
    ) {
        self.devtools.selectable_spans = selectable_spans;
        if self.devtools.context_menu.open {
            self.devtools.context_menu.menu_rect = context_menu_rect;
            self.devtools.context_menu.item_rects = context_menu_item_rects;
            self.devtools.context_menu.submenu_rect = context_submenu_rect;
            self.devtools.context_menu.submenu_item_rects = context_submenu_item_rects;
        }
    }

    /// 查询指定节点键在 `UiWorld` 中的声明源码位置（`"file:line:col"`）。
    #[must_use]
    pub fn node_source_loc(&self, world: &UiWorld, node_key: u64) -> Option<String> {
        let id = world.find_key(node_key)?;
        let data = world.get(id)?;
        let file = data.source.file();
        if file.is_empty() {
            return None;
        }
        Some(format!(
            "{}:{}:{}",
            file,
            data.source.line(),
            data.source.column()
        ))
    }

    /// 帧步进钩子（保留既有签名兼容）。
    ///
    /// 按 ADR-0071 空闲零自激重绘红线，违规红框改为静态高对比双层描边，
    /// 不再推进定时闪烁相位或驱动额外重绘。
    pub fn tick(&mut self, _dt: f32) {}

    /// 返回违规框静态高对比不透明度（恒为 `1.0`，满足 ADR-0071 零闪烁红线）。
    #[must_use]
    pub const fn blink_opacity(&self) -> f32 {
        1.0
    }

    /// 读取需要吞噬下一次 Pick 配对 `pointer_up` 的按键。
    #[must_use]
    pub const fn pick_swallow_next_up(&self) -> Option<PointerButton> {
        self.pick_swallow_next_up
    }

    /// 设置需要吞噬下一次 Pick 配对 `pointer_up` 的按键。
    pub fn set_pick_swallow_next_up(&mut self, button: Option<PointerButton>) {
        self.pick_swallow_next_up = button;
    }

    /// 若 `button` 与已记录的 Pick 吞噬按键配对，则消费并返回 `true`。
    pub fn take_pick_swallow_next_up(&mut self, button: PointerButton) -> bool {
        if self.pick_swallow_next_up == Some(button) {
            self.pick_swallow_next_up = None;
            true
        } else {
            false
        }
    }

    /// 清空 Pick 配对 `pointer_up` 吞噬记录（用于指针取消）。
    pub fn clear_pick_swallow_next_up(&mut self) {
        self.pick_swallow_next_up = None;
    }

    /// 读取需要吞噬下一次面板点击配对 `pointer_up` 的按键。
    #[must_use]
    pub const fn panel_swallow_next_up(&self) -> Option<PointerButton> {
        self.panel_swallow_next_up
    }

    /// 设置需要吞噬下一次面板点击配对 `pointer_up` 的按键。
    pub fn set_panel_swallow_next_up(&mut self, button: Option<PointerButton>) {
        self.panel_swallow_next_up = button;
    }

    /// 若 `button` 与已记录的面板吞噬按键配对，则消费并返回 `true`。
    pub fn take_panel_swallow_next_up(&mut self, button: PointerButton) -> bool {
        if self.panel_swallow_next_up == Some(button) {
            self.panel_swallow_next_up = None;
            true
        } else {
            false
        }
    }

    /// 清空面板点击配对 `pointer_up` 吞噬记录（用于指针取消）。
    pub fn clear_panel_swallow_next_up(&mut self) {
        self.panel_swallow_next_up = None;
    }

    /// 返回当前抽屉边缘缩放拖拽的起点与初始面板尺寸。
    #[must_use]
    pub const fn resize_drag_origin(&self) -> Option<(Vec2, f32)> {
        self.resize_drag_origin
    }

    /// 设置抽屉边缘缩放拖拽的起点与初始面板尺寸。
    pub fn set_resize_drag_origin(&mut self, origin: Option<(Vec2, f32)>) {
        self.resize_drag_origin = origin;
    }

    /// 返回当前树/详情分隔条拖拽的起点与初始分割比例。
    #[must_use]
    pub const fn splitter_drag_origin(&self) -> Option<(Vec2, f32)> {
        self.splitter_drag_origin
    }

    /// 设置树/详情分隔条拖拽的起点与初始分割比例。
    pub fn set_splitter_drag_origin(&mut self, origin: Option<(Vec2, f32)>) {
        self.splitter_drag_origin = origin;
    }

    /// 判断当前是否正在拖拽树/详情分隔条。
    #[must_use]
    pub const fn is_dragging_splitter(&self) -> bool {
        self.splitter_drag_origin.is_some()
    }

    /// 返回最近一帧面板发射产出的统一可滚动区域列表。
    #[must_use]
    pub fn last_scroll_areas(&self) -> &[unbound_widgets::scroll::ScrollableArea] {
        &self.last_scroll_areas
    }

    /// 缓存最近一帧面板发射产出的统一可滚动区域列表（停靠与独立窗口共享）。
    pub fn set_last_scroll_areas(&mut self, areas: Vec<unbound_widgets::scroll::ScrollableArea>) {
        self.last_scroll_areas = areas;
    }

    /// 返回当前正在拖拽的 DevTools 滚动条滑块会话。
    #[must_use]
    pub const fn scrollbar_drag(&self) -> Option<&DevToolsScrollbarDrag> {
        self.scrollbar_drag.as_ref()
    }

    /// 设置或清空当前 DevTools 滚动条滑块拖拽会话。
    pub fn set_scrollbar_drag(&mut self, drag: Option<DevToolsScrollbarDrag>) {
        self.scrollbar_drag = drag;
    }

    /// 判断当前是否正在拖拽任意 DevTools 滚动条滑块。
    #[must_use]
    pub const fn is_dragging_scrollbar(&self) -> bool {
        self.scrollbar_drag.is_some()
    }

    /// 取消面板边缘缩放、分隔条、滚动条与 Frame 画布/卷帘拖拽状态。
    pub fn cancel_drags(&mut self) {
        self.devtools.resizing = false;
        self.devtools.frame.texture.compare_dragging = false;
        self.devtools.frame.texture.panning = false;
        self.resize_drag_origin = None;
        self.splitter_drag_origin = None;
        self.scrollbar_drag = None;
        self.frame_left_splitter_drag = None;
        self.frame_right_splitter_drag = None;
        self.frame_wipe_dragging = false;
        self.frame_pan_last_pos = None;
    }

    /// 判断当前是否正在拖拽任意 `Frame` 面板交互控件（左右分隔条、卷帘手柄或画布平移）。
    #[must_use]
    pub const fn is_dragging_frame_control(&self) -> bool {
        self.frame_left_splitter_drag.is_some()
            || self.frame_right_splitter_drag.is_some()
            || self.frame_wipe_dragging
            || self.frame_pan_last_pos.is_some()
    }

    /// 返回主视口 `PickMode::Pixel` 当前悬停的宿主物理像素坐标。
    #[must_use]
    pub const fn hovered_pick_pixel(&self) -> Option<[u32; 2]> {
        self.hovered_pick_pixel
    }

    /// 设置主视口 `PickMode::Pixel` 当前悬停的宿主物理像素坐标，返回是否变化。
    pub fn set_hovered_pick_pixel(&mut self, pixel: Option<[u32; 2]>) -> bool {
        let changed = self.hovered_pick_pixel != pixel;
        self.hovered_pick_pixel = pixel;
        changed
    }

    /// 缓存最近一帧 `Frame` 面板响应式布局与双滚动区内容高度。
    pub fn set_last_frame_metrics(
        &mut self,
        layout: Option<unbound_devtools::FramePanelLayout>,
        events_content_height: f32,
        inspector_content_height: f32,
    ) {
        self.last_frame_layout = layout;
        self.last_frame_events_content_height = events_content_height;
        self.last_frame_inspector_content_height = inspector_content_height;
    }

    /// 只读访问最近一帧 `Frame` 面板三档响应式布局。
    #[must_use]
    pub const fn last_frame_layout(&self) -> Option<&unbound_devtools::FramePanelLayout> {
        self.last_frame_layout.as_ref()
    }

    /// 返回最近一帧 `Frame` 面板事件树内容高度。
    #[must_use]
    pub const fn last_frame_events_content_height(&self) -> f32 {
        self.last_frame_events_content_height
    }

    /// 返回最近一帧 `Frame` 面板检查器内容高度。
    #[must_use]
    pub const fn last_frame_inspector_content_height(&self) -> f32 {
        self.last_frame_inspector_content_height
    }

    /// 返回 `Frame` 面板左栏分隔条拖拽起点与初始比例。
    #[must_use]
    pub const fn frame_left_splitter_drag(&self) -> Option<(Vec2, f32)> {
        self.frame_left_splitter_drag
    }

    /// 设置 `Frame` 面板左栏分隔条拖拽起点与初始比例。
    pub fn set_frame_left_splitter_drag(&mut self, drag: Option<(Vec2, f32)>) {
        self.frame_left_splitter_drag = drag;
    }

    /// 返回 `Frame` 面板右栏分隔条拖拽起点与初始比例。
    #[must_use]
    pub const fn frame_right_splitter_drag(&self) -> Option<(Vec2, f32)> {
        self.frame_right_splitter_drag
    }

    /// 设置 `Frame` 面板右栏分隔条拖拽起点与初始比例。
    pub fn set_frame_right_splitter_drag(&mut self, drag: Option<(Vec2, f32)>) {
        self.frame_right_splitter_drag = drag;
    }

    /// 返回 `Frame` 面板双槽卷帘分割线是否处于拖拽态。
    #[must_use]
    pub const fn is_frame_wipe_dragging(&self) -> bool {
        self.frame_wipe_dragging
    }

    /// 设置 `Frame` 面板双槽卷帘分割线拖拽态。
    pub fn set_frame_wipe_dragging(&mut self, dragging: bool) {
        self.frame_wipe_dragging = dragging;
        self.devtools.frame.texture.compare_dragging = dragging;
    }

    /// 返回 `Frame` 面板画布拖拽平移的上一指针坐标。
    #[must_use]
    pub const fn frame_pan_last_pos(&self) -> Option<Vec2> {
        self.frame_pan_last_pos
    }

    /// 设置 `Frame` 面板画布拖拽平移的上一指针坐标。
    pub fn set_frame_pan_last_pos(&mut self, pos: Option<Vec2>) {
        self.frame_pan_last_pos = pos;
        self.devtools.frame.texture.panning = pos.is_some();
    }

    /// 判断当前是否处于 `Frame` 或 `PickMode::Pixel` 互斥高亮态（需要抑制 Elements 四层盒模型）。
    #[must_use]
    pub fn is_frame_highlight_exclusive(&self) -> bool {
        self.devtools.pick_mode.is_pixel()
            || (self.devtools.active_panel == DevToolsPanel::Frame
                && !self.devtools.pick_mode.is_element())
    }

    /// 发射 `Frame` 与 `PickMode::Pixel` 专属的零热区主视口高亮叠层（Z `65_016..=65_019` 与 `65_024..=65_029`）。
    ///
    /// * Z `65_016..=65_019`：选中 Draw/Pass 事件对应的宿主图元包围盒 / 裁剪框与标牌；
    /// * Z `65_024..=65_029`：物理像素十字准星与坐标标牌（主视口 `PickMode::Pixel` 悬停或 `Frame` 已锁定像素）。
    #[must_use]
    pub fn emit_frame_highlight_overlay(
        &self,
        snapshot: &DevToolsSnapshot,
        host_offset: Vec2,
        scale: f32,
    ) -> unbound_widgets::WidgetOutput {
        self.emit_frame_highlight_overlay_with_surface_context(
            snapshot,
            host_offset,
            scale,
            SurfaceContext::default().with_supports_backdrop(false),
        )
    }

    /// 结合宿主真实 [`SurfaceContext`] 发射 `Frame` 与 `PickMode::Pixel` 专属的零热区主视口高亮叠层。
    #[must_use]
    pub fn emit_frame_highlight_overlay_with_surface_context(
        &self,
        snapshot: &DevToolsSnapshot,
        host_offset: Vec2,
        scale: f32,
        surface_ctx: SurfaceContext,
    ) -> unbound_widgets::WidgetOutput {
        let mut out = unbound_widgets::WidgetOutput::default();
        if !self.enabled || !self.is_frame_highlight_exclusive() {
            return out;
        }
        let safe_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let vp = snapshot.viewport;
        if vp.x <= 1.0 || vp.y <= 1.0 {
            return out;
        }

        // 1. Z 65_016..=65_019：选中事件的 Draw / Scissor 包围盒高亮。
        if self.devtools.active_panel == DevToolsPanel::Frame
            && let Some(event_id) = self.devtools.frame.selected_event_id
            && let Some(capture) = snapshot.active_frame_capture.as_ref()
            && let Some(ev) = capture.events.iter().find(|e| e.event_id == event_id)
            && let Some(frozen) = capture.frozen_scene.as_ref()
        {
            let start = ev.primitive_start as usize;
            let end = start
                .saturating_add(ev.primitive_count as usize)
                .min(frozen.primitives.len());
            if start < end {
                let mut min_x = f32::INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                let mut max_y = f32::NEG_INFINITY;
                for prim in &frozen.primitives[start..end] {
                    if prim.size[0] <= 0.0 || prim.size[1] <= 0.0 {
                        continue;
                    }
                    let px = (prim.chunk_id[0] as f32) * 4096.0 + prim.local_pos[0];
                    let py = (prim.chunk_id[1] as f32) * 4096.0 + prim.local_pos[1];
                    min_x = min_x.min(px);
                    min_y = min_y.min(py);
                    max_x = max_x.max(px + prim.size[0]);
                    max_y = max_y.max(py + prim.size[1]);
                }
                if min_x.is_finite() && max_x > min_x && max_y > min_y {
                    let draw_rect = Rect::new(
                        host_offset.x + min_x,
                        host_offset.y + min_y,
                        max_x - min_x,
                        max_y - min_y,
                    );
                    out.primitives.push(zone(
                        draw_rect,
                        Token::PRIMARY,
                        unbound_devtools::DEVTOOLS_HIGHLIGHT_Z_BASE + 16,
                        0.12,
                    ));
                    push_ring(
                        &mut out.primitives,
                        draw_rect,
                        draw_rect,
                        2.0,
                        Token::PRIMARY,
                        unbound_devtools::DEVTOOLS_HIGHLIGHT_Z_BASE + 17,
                        0.92,
                    );
                    // 若该事件对应首个图元带有非全屏裁剪节点，同步在 Z 65_018 绘出 Scissor 框。
                    if let Some(first_prim) = frozen.primitives.get(start)
                        && first_prim.clip_idx != unbound_gpu::data::CLIP_NONE
                        && let Some(clip) = frozen.clips.get(first_prim.clip_idx as usize)
                    {
                        let clip_w = (clip.aabb_clip[2] - clip.aabb_clip[0]).max(0.0);
                        let clip_h = (clip.aabb_clip[3] - clip.aabb_clip[1]).max(0.0);
                        if clip_w > 0.5 && clip_h > 0.5 {
                            let scissor_rect = Rect::new(
                                host_offset.x + clip.aabb_clip[0],
                                host_offset.y + clip.aabb_clip[1],
                                clip_w,
                                clip_h,
                            );
                            push_ring(
                                &mut out.primitives,
                                scissor_rect,
                                scissor_rect,
                                1.0,
                                Token::WARNING,
                                unbound_devtools::DEVTOOLS_HIGHLIGHT_Z_BASE + 18,
                                0.85,
                            );
                        }
                    }
                }
            }
        }

        // 2. Z 65_024..=65_029：物理像素十字准星与坐标标牌。
        let active_pixel = if self.devtools.pick_mode.is_pixel() {
            self.hovered_pick_pixel
                .or(self.devtools.frame.selected_pixel)
        } else {
            self.devtools.frame.selected_pixel
        };
        if let Some([px, py]) = active_pixel {
            let lx = host_offset.x + (px as f32 + 0.5) / safe_scale;
            let ly = host_offset.y + (py as f32 + 0.5) / safe_scale;
            if lx >= 0.0 && lx <= vp.x && ly >= 0.0 && ly <= vp.y {
                let h_line = Rect::new(0.0, ly - 0.5, vp.x, 1.0);
                let v_line = Rect::new(lx - 0.5, 0.0, 1.0, vp.y);
                out.primitives.push(zone(
                    h_line,
                    Token::ACCENT,
                    unbound_devtools::DEVTOOLS_HIGHLIGHT_Z_BASE + 24,
                    0.85,
                ));
                out.primitives.push(zone(
                    v_line,
                    Token::ACCENT,
                    unbound_devtools::DEVTOOLS_HIGHLIGHT_Z_BASE + 25,
                    0.85,
                ));
                let px_step = (1.0 / safe_scale).max(2.0);
                let pixel_box = Rect::new(lx - px_step * 0.5, ly - px_step * 0.5, px_step, px_step)
                    .inflate(2.0);
                push_ring(
                    &mut out.primitives,
                    pixel_box,
                    pixel_box,
                    1.5,
                    Token::ACCENT,
                    unbound_devtools::DEVTOOLS_HIGHLIGHT_Z_BASE + 26,
                    0.95,
                );
                let badge_w = 88.0f32;
                let badge_h = 20.0f32;
                let badge_x = (lx + 8.0).min((vp.x - badge_w - 4.0).max(4.0));
                let badge_y = if ly >= badge_h + 10.0 {
                    ly - badge_h - 6.0
                } else {
                    (ly + 8.0).min((vp.y - badge_h - 4.0).max(4.0))
                };
                let badge_rect = Rect::new(badge_x, badge_y, badge_w, badge_h);
                let badge_chrome = SurfaceChrome::overlay(
                    badge_rect,
                    unbound_devtools::DEVTOOLS_HIGHLIGHT_Z_BASE + 27,
                )
                .with_radius(4.0)
                .with_elevation(OverlayElevationTier::Tooltip)
                .with_border_token(Token::ACCENT)
                .with_border_width(1.0)
                .with_opacity(0.92);
                let resolved = badge_chrome.resolve(surface_ctx.with_supports_backdrop(false));
                debug_assert!(resolved.backdrop.is_none());
                out.primitives.extend(resolved.primitives);
            }
        }

        out.hit = None;
        out.sub_hits.clear();
        out
    }

    /// 清空当前页面悬停拾取节点；若原先存在拾取目标则返回 `true`。
    pub fn clear_pick(&mut self) -> bool {
        self.pick.take().is_some()
    }

    /// 选中目标节点、退出 Pick 模式并自动展开其全部祖先路径且滚动定位至视口内。
    pub fn select_node_and_expand(&mut self, node_key: u64, viewport: Vec2) {
        self.devtools
            .apply_action(DevToolsAction::SelectNode(node_key), viewport);
        if let Some(snapshot) = self.last_snapshot.as_ref() {
            self.devtools.reveal_elements_node(snapshot, node_key);
        } else {
            self.devtools.pending_elements_reveal = Some(node_key);
        }
    }

    /// 根据违规列表索引跳转选中对应节点并展开其全部祖先路径且滚动定位；索引越界时返回 `false`。
    pub fn jump_to_violation_and_expand(&mut self, index: usize, viewport: Vec2) -> bool {
        let Some(node_key) = self
            .last_snapshot
            .as_ref()
            .and_then(|snap| snap.violations.get(index))
            .map(|v| v.node_key)
        else {
            return false;
        };
        self.devtools
            .apply_action(DevToolsAction::JumpToViolation(node_key), viewport);
        if let Some(snapshot) = self.last_snapshot.as_ref() {
            self.devtools.reveal_elements_node(snapshot, node_key);
        } else {
            self.devtools.pending_elements_reveal = Some(node_key);
        }
        true
    }

    /// 重新拾取全窗口坐标 `window_pos` 下的页面节点（自动排除 `DEBUG_LAYER` 与 DevTools 自身保留键，零自拾取）。
    ///
    /// 查 `regions` 统一使用 `window_pos`（全窗口坐标），回退查 `UiWorld` 使用 `host_pos = window_pos - host_offset`
    /// 与当帧 [`NodeScreenGeometry`]；当命中栈顶层为滚动视口热区本身时，自动穿透细化至最深可见子容器。
    pub fn update(
        &mut self,
        world: &UiWorld,
        regions: &[HitRegion],
        window_pos: Vec2,
        host_offset: Vec2,
        geometry: &NodeScreenGeometry,
    ) {
        let hidden =
            (!self.devtools.hidden_nodes.is_empty()).then_some(&self.devtools.hidden_nodes);
        let id = pick_page_node_id(world, regions, window_pos, host_offset, geometry, hidden);
        self.pick = id.map(|id| describe_with_geometry(world, id, geometry));
    }

    /// 更新页面悬停拾取预览，仅在拾取到的节点键或节点 ID 发生变化时返回 `true`。
    pub fn update_for_page_pick(
        &mut self,
        world: &UiWorld,
        regions: &[HitRegion],
        window_pos: Vec2,
        host_offset: Vec2,
        geometry: &NodeScreenGeometry,
    ) -> bool {
        let prev = self.pick.as_ref().map(|n| (n.id, n.key));
        self.update(world, regions, window_pos, host_offset, geometry);
        let next = self.pick.as_ref().map(|n| (n.id, n.key));
        prev != next
    }

    /// 在页面区域执行元素拾取，返回与 `DevToolsSnapshot` 对齐的稳定节点键（排除 DevTools 自身热区）。
    #[must_use]
    pub fn pick_page_node_key(
        &self,
        world: &UiWorld,
        regions: &[HitRegion],
        window_pos: Vec2,
        host_offset: Vec2,
        geometry: &NodeScreenGeometry,
    ) -> Option<u64> {
        let hidden =
            (!self.devtools.hidden_nodes.is_empty()).then_some(&self.devtools.hidden_nodes);
        match pick_page_target(world, regions, window_pos, host_offset, geometry, hidden)? {
            PagePickTarget::WorldNode(id) => resolve_snapshot_key_for_id(world, id),
            PagePickTarget::OrphanRegionKey(key) => Some(key),
        }
    }

    /// 从检查器报告更新违规列表。
    pub fn set_diagnostics(&mut self, diagnostics: &[Diagnostic]) {
        self.violations.clear();
        self.violations
            .extend(diagnostics.iter().map(|diagnostic| Violation {
                node: diagnostic.node,
                rect: diagnostic.rect,
                rule: diagnostic.rule.name(),
                message: diagnostic.message.clone(),
            }));
    }

    /// 清空违规列表（例如关闭检查器时）。
    pub fn clear_diagnostics(&mut self) {
        self.violations.clear();
    }

    #[must_use]
    pub fn violations(&self) -> &[Violation] {
        &self.violations
    }

    /// 记录最近一次离散事件的冒泡轨迹，同时写入 DevTools 事件历史环形队列。
    ///
    /// 当 `devtools.events_paused` 为 `true` 时暂停写入。
    pub fn record_event(&mut self, trace: EventTrace) {
        if self.devtools.events_paused {
            return;
        }
        let entry = EventTraceEntry {
            event_kind: trace.kind.to_owned(),
            target_key: trace.path.first().copied().unwrap_or(0),
            path: trace.path.clone(),
            stopped_at: trace.stopped_at,
        };
        self.event_history.push_front(entry);
        while self.event_history.len() > MAX_EVENT_TRACE_HISTORY {
            self.event_history.pop_back();
        }
        self.last_event = Some(trace);
    }

    /// 清空全部事件冒泡历史并重置展开详情游标。
    pub fn clear_events(&mut self) {
        self.event_history.clear();
        self.last_event = None;
        self.devtools.expanded_event_index = None;
    }

    /// 收集当前被 `hidden_nodes` 覆写隐藏的全部节点及其后代节点集合（含 `NodeId` 与稳定键）。
    #[must_use]
    pub fn collect_hidden_subtree(&self, world: &UiWorld) -> (FxHashSet<NodeId>, FxHashSet<u64>) {
        let mut hidden_ids = FxHashSet::default();
        let mut hidden_keys = FxHashSet::default();
        if !self.enabled || self.devtools.hidden_nodes.is_empty() {
            return (hidden_ids, hidden_keys);
        }
        let root = world.root();
        let mut synthetic = 1u64 << 63;
        for id in world.walk(root) {
            let data = world.node(id);
            let resolved_key = if data.desc.key == 0 {
                synthetic += 1;
                synthetic
            } else {
                data.desc.key
            };
            let parent_hidden = id != root && hidden_ids.contains(&data.parent);
            if parent_hidden || self.devtools.hidden_nodes.contains(&resolved_key) {
                hidden_ids.insert(id);
                hidden_keys.insert(resolved_key);
                if data.desc.key != 0 {
                    hidden_keys.insert(data.desc.key);
                }
            }
        }
        for &key in &self.devtools.hidden_nodes {
            hidden_keys.insert(key);
        }
        (hidden_ids, hidden_keys)
    }

    /// 读取最近一次记录的事件冒泡轨迹。
    #[must_use]
    pub fn last_event(&self) -> Option<&EventTrace> {
        self.last_event.as_ref()
    }

    /// 读取近期记录的事件冒泡历史（最新条目在前）。
    #[must_use]
    pub fn event_history(&self) -> &VecDeque<EventTraceEntry> {
        &self.event_history
    }

    /// 读取最近一次指针悬停拾取到的节点。
    #[must_use]
    pub fn picked(&self) -> Option<&InspectorNode> {
        self.pick.as_ref()
    }

    /// 四路数据融合采集器：从 `UiWorld`、`Semantics`、`SceneCollector` 与 `ThemeLut`
    /// 构造单帧只读 [`DevToolsSnapshot`]。
    ///
    /// 必须在应用 `view()` 完成且 `collector` 已收集应用图元与语义树之后、
    /// 注入 DevTools 自身图元之前调用，以确保 DevTools 面板自身绝不出现在节点树与图元统计中。
    #[must_use]
    #[expect(clippy::too_many_arguments)]
    pub fn build_snapshot(
        &self,
        world: &UiWorld,
        semantics: &Semantics,
        collector: &SceneCollector,
        theme_lut: &ThemeLut,
        perf_snapshot: &PerformanceSnapshot,
        performance: Option<&PerformanceCollector>,
        layout_stats: &LayoutStats,
        viewport: Vec2,
        i18n: &I18nBundle,
    ) -> DevToolsSnapshot {
        let geometry = NodeScreenGeometry::compute(world, &FxHashMap::default());
        self.build_snapshot_with_tree(
            world,
            semantics,
            collector,
            theme_lut,
            perf_snapshot,
            performance,
            layout_stats,
            viewport,
            i18n,
            &geometry,
            true,
        )
    }

    /// 按需构造单帧 [`DevToolsSnapshot`]：当 `include_element_tree` 为 `false`（例如停留在
    /// `Performance` / `VRAM` 面板且未开启元素拾取与体检叠层）时，直接跳过全量 `UiWorld`
    /// 遍历、节点路径拼接与命中矩形收集，消除 DevTools 观察者效应。
    #[must_use]
    #[expect(clippy::too_many_arguments)]
    pub fn build_snapshot_with_tree(
        &self,
        world: &UiWorld,
        semantics: &Semantics,
        collector: &SceneCollector,
        theme_lut: &ThemeLut,
        perf_snapshot: &PerformanceSnapshot,
        performance: Option<&PerformanceCollector>,
        layout_stats: &LayoutStats,
        viewport: Vec2,
        i18n: &I18nBundle,
        geometry: &NodeScreenGeometry,
        include_element_tree: bool,
    ) -> DevToolsSnapshot {
        let (nodes, selected, total_nodes, hit_region_rects, a11y_gap_violations) =
            if include_element_tree {
                let root = world.root();
                let ids: Vec<NodeId> = world.walk(root).collect();

                // 第一遍：与 `capture_frame` 对齐键映射规则，为无显式键的节点分配确定性高位合成键，
                // 保证违规记录中的 `Violation::node` 与树节点键一一对应。
                let mut keys: FxHashMap<NodeId, u64> = FxHashMap::default();
                keys.reserve(ids.len());
                let mut key_to_id: FxHashMap<u64, NodeId> = FxHashMap::default();
                key_to_id.reserve(ids.len());
                let mut synthetic = 1u64 << 63;
                for &id in &ids {
                    let raw_key = world.node(id).desc.key;
                    let resolved = if raw_key == 0 {
                        synthetic += 1;
                        synthetic
                    } else {
                        raw_key
                    };
                    keys.insert(id, resolved);
                    key_to_id.entry(resolved).or_insert(id);
                }

                let mut violation_keys: FxHashSet<u64> =
                    self.violations.iter().map(|v| v.node).collect();
                let mut a11y_gap_violations: Vec<ViolationEntry> = Vec::new();
                let mut portal_ancestors: FxHashMap<NodeId, bool> = FxHashMap::default();
                portal_ancestors.reserve(ids.len());
                let mut path_map: FxHashMap<NodeId, String> = FxHashMap::default();
                path_map.reserve(ids.len());

                // 第二遍：前序遍历构造扁平节点摘要列表。
                let mut nodes = Vec::with_capacity(ids.len());
                for &id in &ids {
                    let data = world.node(id);
                    let key = keys.get(&id).copied().unwrap_or(0);
                    let parent_key = if id == root {
                        None
                    } else {
                        keys.get(&data.parent).copied()
                    };
                    let has_children = world.children(id).next().is_some();

                    let geo = geometry.get(id);
                    let screen_rect = geo.map_or(data.world_rect, |g| g.screen_rect);
                    let clip_rect = geometry.snapshot_clip_rect(id);
                    let parent_is_portal = if id == root {
                        false
                    } else {
                        portal_ancestors.get(&data.parent).copied().unwrap_or(false)
                    };
                    let is_portal = geo.map_or_else(
                        || {
                            parent_is_portal
                                || matches!(data.tag(), NodeTag::Portal)
                                || data.desc.has(NodeFlags::PORTAL_ROOT)
                        },
                        |g| g.is_portal,
                    );
                    portal_ancestors.insert(id, is_portal);

                    let is_hidden = data.desc.has(NodeFlags::HIDDEN)
                        || data.desc.display_kind() == Display::None
                        || self.devtools.is_node_hidden(key)
                        || (screen_rect.size.x <= 0.0 && screen_rect.size.y <= 0.0);

                    let a11y_node = semantics.get(key);
                    let debug_meta = world.debug_meta(id);
                    let tag = resolve_node_tag(data.tag(), a11y_node, debug_meta);
                    let display_name =
                        resolve_display_name(debug_meta, a11y_node, world.text(id), i18n);
                    let semantic_id = debug_meta
                        .and_then(|m| m.semantic_id.as_deref())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    let label = display_name
                        .clone()
                        .unwrap_or_else(|| resolve_node_label(key, a11y_node, world.text(id)));
                    let segment =
                        resolve_path_segment(semantic_id.as_deref(), display_name.as_deref(), &tag);
                    let tree_path = if id == root {
                        segment
                    } else if let Some(parent_path) = path_map.get(&data.parent) {
                        format!("{parent_path} > {segment}")
                    } else {
                        segment
                    };
                    path_map.insert(id, tree_path.clone());

                    let primitive_count = collector
                        .node_spans
                        .get(&key)
                        .map_or(0, |(start, end)| end.saturating_sub(*start));

                    let missing_a11y_gap = if !is_hidden && a11y_node.is_none() {
                        detect_missing_a11y_gap(&data.desc)
                    } else {
                        None
                    };
                    if let Some(gap) = missing_a11y_gap {
                        violation_keys.insert(key);
                        a11y_gap_violations.push(ViolationEntry {
                            node_key: key,
                            rule: RULE_A11Y_MISSING_SEMANTICS.to_owned(),
                            message: a11y_gap_message(gap).to_owned(),
                            rect: screen_rect,
                        });
                    }

                    nodes.push(DevToolsNodeItem {
                        key,
                        parent_key,
                        depth: data.depth,
                        has_children,
                        tag,
                        label,
                        semantic_id,
                        display_name,
                        tree_path,
                        world_rect: screen_rect,
                        clip_rect,
                        primitive_count,
                        has_violation: violation_keys.contains(&key),
                        is_hidden,
                        is_portal,
                        exploded_layer: 0,
                        z_band: unbound_devtools::ExplodedZBand::Flow,
                    });
                }

                // 当应用采用自绘/直拼场景而未写入 `UiWorld` 子树时，自动从 `Semantics` 与 `HitRegion`
                // 投影结构化节点树，保证 Elements 树与元素拾取在所有视图架构下开箱即用。
                let used_fallback_tree = if nodes.len() <= 1 {
                    let projected = build_projected_fallback_nodes(
                        semantics,
                        collector,
                        &violation_keys,
                        viewport,
                    );
                    if !projected.is_empty() {
                        nodes = projected;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };

                // 选中详情仅由显式选中的节点键驱动，不得用页面悬停拾取缓存充当默认选中。
                let selected_key = self.devtools.selected_key;
                let selected = selected_key.and_then(|key| {
                    if let Some(id) = key_to_id.get(&key).copied().or_else(|| world.find_key(key)) {
                        if !used_fallback_tree || key_to_id.contains_key(&key) {
                            let tree_path = path_map.get(&id).cloned().unwrap_or_default();
                            return Some(build_selected_detail(
                                world,
                                id,
                                key,
                                semantics,
                                collector,
                                theme_lut,
                                i18n,
                                tree_path,
                                geometry.screen_rect(world, id),
                                geometry.snapshot_clip_rect(id),
                            ));
                        }
                    }
                    nodes
                        .iter()
                        .find(|n| n.key == key)
                        .map(|node| build_projected_selected_detail(node, semantics))
                });

                let total_nodes = nodes.len();
                let hit_region_rects: Vec<Rect> = collector
                    .regions
                    .iter()
                    .filter(|r| {
                        r.layer != DEBUG_LAYER
                            && !is_devtools_key(r.node)
                            && r.bounds.size.x > 0.0
                            && r.bounds.size.y > 0.0
                    })
                    .map(|r| r.bounds)
                    .collect();
                (
                    nodes,
                    selected,
                    total_nodes,
                    hit_region_rects,
                    a11y_gap_violations,
                )
            } else {
                (Vec::new(), None, world.len(), Vec::new(), Vec::new())
            };

        let hovered_node_key = self.devtools.hovered_tree_key.or_else(|| {
            self.devtools
                .pick_mode
                .is_element()
                .then(|| self.pick.as_ref().map(|p| p.key))
                .flatten()
        });

        let mut violations: Vec<ViolationEntry> = self
            .violations
            .iter()
            .map(|v| ViolationEntry {
                node_key: v.node,
                rule: v.rule.to_owned(),
                message: v.message.clone(),
                rect: v.rect,
            })
            .collect();
        violations.extend(a11y_gap_violations);

        let total_primitives = collector.primitives.len();
        let perf = PerfSummary {
            fps: perf_snapshot.fps,
            frame_ms: perf_snapshot.frame_ms,
            layout_us: layout_stats.total_us(),
            node_count: total_nodes,
            primitive_count: total_primitives,
        };

        let perf_panel_active = self.devtools.active_panel == DevToolsPanel::Performance;
        let (
            telemetry_mode,
            is_recording,
            ram_ledger,
            vram_ledger,
            tlsf_topology,
            frame_capture,
            last_recording,
        ) = if let Some(collector) = performance {
            if perf_panel_active {
                (
                    collector.mode(),
                    collector.is_recording(),
                    Some(collector.latest_ram_ledger().clone()),
                    Some(collector.latest_vram_ledger().clone()),
                    collector.latest_tlsf_topology().cloned(),
                    None,
                    collector.last_recording_summary().cloned(),
                )
            } else {
                // 处于 Elements 面板时跳过重型性能快照深拷贝，保持零拷贝。
                (
                    collector.mode(),
                    collector.is_recording(),
                    None,
                    None,
                    None,
                    None,
                    None,
                )
            }
        } else {
            (TelemetryMode::Off, false, None, None, None, None, None)
        };

        let console_store = crate::console_capture::ConsoleLogStore::global();
        let console_panel_active = self.devtools.active_panel == DevToolsPanel::Console;
        let console_stats = console_store.stats(self.devtools.console_last_seen_seq);
        let console_entries = if console_panel_active {
            console_store.snapshot_entries()
        } else {
            Vec::new()
        };

        DevToolsSnapshot {
            viewport,
            nodes,
            selected,
            hovered_node_key,
            event_trace: self.event_history.iter().cloned().collect(),
            violations,
            hit_region_rects,
            perf,
            total_nodes,
            total_primitives,
            telemetry_mode,
            is_recording,
            ram_ledger,
            vram_ledger,
            tlsf_topology,
            frame_capture,
            last_recording,
            console_entries,
            console_stats,
            vram_inventory: if self.enabled && self.devtools.active_panel == DevToolsPanel::Vram {
                self.vram_inventory.clone()
            } else {
                None
            },
            vram_sub_items: if self.enabled && self.devtools.active_panel == DevToolsPanel::Vram {
                self.vram_sub_items.clone()
            } else {
                FxHashMap::default()
            },
            ..DevToolsSnapshot::default()
        }
    }

    /// 计算旧版 App Inspector 侧边检查面板的逻辑边界矩形；视口过窄或无效时返回 `None`。
    #[must_use]
    pub fn panel_rect(viewport: Vec2) -> Option<Rect> {
        let width = PANEL_WIDTH.min(viewport.x * 0.45);
        if width < 80.0 || viewport.y <= 0.0 {
            return None;
        }
        let x = viewport.x - width;
        Some(Rect::new(x, 0.0, width, viewport.y))
    }

    /// 当检查器开启时，返回纳入官方非阻断悬浮面通道（`OverlayKind::FloatingChrome`）的浮层条目。
    ///
    /// 该条目不抢占焦点、不触发轻关闭、不消费默认 `Esc`，且绝不抑制宿主窗口托管 Tooltip。
    /// 最终渲染 `LayerTier` 由 `FloatingSurfaceDesc::with_z_band(LayerTier::TopMost)` 在 `layout_pending/flyouts.rs` 中覆盖。
    #[must_use]
    pub fn overlay_entry(&self, viewport: Vec2) -> Option<OverlayEntry> {
        if !self.enabled {
            return None;
        }
        let panel = Self::panel_rect(viewport)?;
        Some(OverlayEntry::floating_chrome(INSPECTOR_OVERLAY_KEY, panel))
    }

    /// 当检查器开启时，构造纳入官方非阻断悬浮面通道的 [`FloatingSurfaceDesc`]（`LayerTier::TopMost`）。
    #[must_use]
    pub fn floating_surface_desc(&self, viewport: Vec2) -> Option<FloatingSurfaceDesc> {
        if !self.enabled {
            return None;
        }
        let panel = Self::panel_rect(viewport)?;
        Some(
            FloatingSurfaceDesc::column(panel.origin)
                .with_sizing(FlyoutSizing::fixed(panel.width(), panel.height()))
                .with_z_band(LayerTier::TopMost)
                .with_padding_preset(OverlayPaddingPreset::Compact)
                .with_safe_margin(0.0),
        )
    }

    /// 构建本帧的旧版检查器覆盖层（保留公开方法契约供单元测试与向后兼容使用）。
    #[must_use]
    pub fn emit(&self, viewport: Vec2) -> InspectorScene {
        self.emit_with_surface_context(viewport, SurfaceContext::default())
    }

    /// 结合指定 [`SurfaceContext`] 构建本帧检查器覆盖层，侧边检查面板底板统一经由 [`SurfaceChrome::overlay`] 解析。
    #[must_use]
    pub fn emit_with_surface_context(
        &self,
        viewport: Vec2,
        surface_ctx: SurfaceContext,
    ) -> InspectorScene {
        let mut scene = InspectorScene {
            layer: PassLayer::Debug,
            violations: self.violations.clone(),
            ..InspectorScene::default()
        };
        if !self.enabled {
            return scene;
        }

        // 先绘制静态高对比违规框，使拾取到的盒模型覆盖其上。
        let opacity = self.blink_opacity();
        for violation in &self.violations {
            push_ring(
                &mut scene.primitives,
                violation.rect,
                violation.rect,
                2.0,
                Token::ERROR,
                INSPECTOR_Z - 8,
                opacity,
            );
        }

        if let Some(node) = &self.pick {
            scene.node = Some(node.clone());
            push_box_model(&mut scene.primitives, node);
            scene.lines.push(format!(
                "{}  key={}  rect={:?}",
                node.source, node.key, node.border
            ));
        } else {
            scene.lines.push("Inspector: hover a node".to_owned());
        }

        scene
            .lines
            .push(format!("violations: {}", self.violations.len()));
        for violation in &self.violations {
            scene.lines.push(format!(
                "[{}] node {} {}",
                violation.rule, violation.node, violation.message
            ));
        }
        if let Some(trace) = &self.last_event {
            let chain = trace
                .path
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(" -> ");
            let stop = trace
                .stopped_at
                .map_or_else(|| "bubble".to_owned(), |id| format!("stop@{id}"));
            scene
                .lines
                .push(format!("event: {} [{}] ({stop})", trace.kind, chain));
        }

        push_panel(&mut scene.primitives, viewport, &scene.lines, surface_ctx);
        scene
    }
}

impl crate::ViewBuilder<'_> {
    /// 将 App Inspector 侧边检查面板挂载至官方非阻断悬浮面通道（[`FloatingSurfaceDesc`] + [`SurfaceChrome::overlay`]）。
    ///
    /// - 检查器关闭或视口过窄时返回 `None`，不占用浮层栈与命中区；
    /// - 经由 [`Self::floating_surface`] 接入 `OverlayKind::FloatingChrome` 与 [`LayerTier::TopMost`]，
    ///   保证不抢占焦点、不抑制宿主托管 Tooltip，且与 `Esc` 退栈仲裁一致。
    #[track_caller]
    pub fn inspector_floating_surface(
        &mut self,
        inspector: &Inspector,
        build: impl FnOnce(&mut Self),
    ) -> Option<NodeId> {
        let desc = inspector.floating_surface_desc(self.ctx.viewport)?;
        self.floating_surface(INSPECTOR_OVERLAY_KEY, desc, build)
    }
}

/// 解析节点在 Elements 树中展示的标签名：优先 `NodeDebugMeta.role_name` → 具体无障碍角色名 → `NodeTag`。
fn resolve_node_tag(
    tag: NodeTag,
    a11y: Option<&unbound_a11y::A11yNode>,
    debug_meta: Option<&NodeDebugMeta>,
) -> String {
    if let Some(role) = debug_meta
        .and_then(|m| m.role_name.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return role.to_owned();
    }
    if let Some(node) = a11y {
        if !matches!(
            node.role,
            accesskit::Role::Unknown | accesskit::Role::GenericContainer
        ) {
            return format!("{:?}", node.role);
        }
    }
    format!("{tag:?}")
}

/// 按优先级解析节点本地化展示名称：
/// `NodeDebugMeta.i18n_key`（经 `i18n.t(key)` 解析且不同于 key）→ `NodeDebugMeta.display_name`
/// → `a11y.label` → `world.text(id)`。
fn resolve_display_name(
    debug_meta: Option<&NodeDebugMeta>,
    a11y: Option<&unbound_a11y::A11yNode>,
    text: Option<&str>,
    i18n: &I18nBundle,
) -> Option<String> {
    if let Some(meta) = debug_meta {
        if let Some(i18n_key) = meta
            .i18n_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(translated) = i18n.lookup(i18n_key).map(str::trim)
                && translated != i18n_key
                && !translated.is_empty()
            {
                return Some(truncate_label(translated, MAX_NODE_LABEL_CHARS));
            }
        }
        if let Some(display_name) = meta
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(truncate_label(display_name, MAX_NODE_LABEL_CHARS));
        }
    }
    if let Some(node) = a11y {
        let trimmed = node.label.trim();
        if !trimmed.is_empty() {
            return Some(truncate_label(trimmed, MAX_NODE_LABEL_CHARS));
        }
    }
    if let Some(raw_text) = text {
        let trimmed = raw_text.trim();
        if !trimmed.is_empty() {
            return Some(truncate_label(trimmed, MAX_NODE_LABEL_CHARS));
        }
    }
    None
}

/// 解析节点在 `tree_path` 中的路径段：优先 `semantic_id` → `display_name` → `tag`。
fn resolve_path_segment(
    semantic_id: Option<&str>,
    display_name: Option<&str>,
    tag: &str,
) -> String {
    if let Some(sem) = semantic_id.map(str::trim).filter(|s| !s.is_empty()) {
        return sem.to_owned();
    }
    if let Some(name) = display_name.map(str::trim).filter(|s| !s.is_empty()) {
        return name.to_owned();
    }
    tag.to_owned()
}

/// 解析节点在 Elements 树中展示的可读标识：优先 A11y `label` → `world.text(id)` 截断 → `#key`。
fn resolve_node_label(
    key: u64,
    a11y: Option<&unbound_a11y::A11yNode>,
    text: Option<&str>,
) -> String {
    if let Some(node) = a11y {
        let trimmed = node.label.trim();
        if !trimmed.is_empty() {
            return truncate_label(trimmed, MAX_NODE_LABEL_CHARS);
        }
    }
    if let Some(raw_text) = text {
        let trimmed = raw_text.trim();
        if !trimmed.is_empty() {
            return truncate_label(trimmed, MAX_NODE_LABEL_CHARS);
        }
    }
    format!("#{key}")
}

/// 按字符数安全截断过长标签文本，避免在 UTF-8 多字节边界处发生切片越界。
fn truncate_label(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

/// 在 `UiWorld` 仅含空根节点的非布局树视图下，从 `Semantics` 语义树与 `SceneCollector::regions`
/// 投影结构化的只读节点列表，保证 Elements 树与拾取详情立即可用。
fn build_projected_fallback_nodes(
    semantics: &Semantics,
    collector: &SceneCollector,
    violation_keys: &FxHashSet<u64>,
    viewport: Vec2,
) -> Vec<DevToolsNodeItem> {
    let mut nodes: Vec<DevToolsNodeItem> = Vec::new();
    let mut seen: FxHashSet<u64> = FxHashSet::default();

    let mut region_bounds: FxHashMap<u64, Rect> = FxHashMap::default();
    for region in &collector.regions {
        if region.layer == DEBUG_LAYER || is_devtools_key(region.node) || region.node == 0 {
            continue;
        }
        region_bounds.entry(region.node).or_insert(region.bounds);
    }

    // 1. 优先从 `Semantics` 语义根做先序 DFS 投影，保留真实父子层级与角色标签。
    let mut root_key: Option<u64> = None;
    if !semantics.is_empty() {
        let sem_root = semantics.root();
        let mut stack: Vec<(u64, Option<u64>, u16)> = vec![(sem_root, None, 0)];
        let mut guard = 0usize;
        let max_visit = semantics.len().saturating_add(64);
        while let Some((id, parent_key, depth)) = stack.pop() {
            if guard > max_visit || !seen.insert(id) {
                continue;
            }
            guard += 1;
            let children = semantics.children_of(id);
            let a11y = semantics.get(id);
            let tag = a11y.map_or_else(|| "Root".to_owned(), |n| format!("{:?}", n.role));
            let label = a11y.map_or_else(
                || format!("#{id:x}"),
                |n| {
                    let trimmed = n.label.trim();
                    if trimmed.is_empty() {
                        format!("#{id:x}")
                    } else {
                        truncate_label(trimmed, 40)
                    }
                },
            );
            let mut world_rect =
                a11y.map_or_else(|| Rect::new(0.0, 0.0, viewport.x, viewport.y), |n| n.bounds);
            if world_rect.size.x <= 0.0 && world_rect.size.y <= 0.0 {
                if let Some(&rb) = region_bounds.get(&id) {
                    world_rect = rb;
                } else if parent_key.is_none() {
                    world_rect = Rect::new(0.0, 0.0, viewport.x, viewport.y);
                }
            }
            let primitive_count = collector
                .node_spans
                .get(&id)
                .map_or(0, |(start, end)| end.saturating_sub(*start));
            let is_hidden = world_rect.size.x <= 0.0 && world_rect.size.y <= 0.0;
            if root_key.is_none() {
                root_key = Some(id);
            }
            let display_name = a11y
                .map(|n| n.label.trim())
                .filter(|s| !s.is_empty())
                .map(|s| truncate_label(s, 40));
            let tree_path = if let Some(pk) = parent_key {
                let seg = display_name.as_deref().unwrap_or(tag.as_str());
                nodes
                    .iter()
                    .find(|n| n.key == pk)
                    .map_or_else(|| seg.to_owned(), |p| format!("{} > {seg}", p.tree_path))
            } else {
                display_name.clone().unwrap_or_else(|| tag.clone())
            };
            nodes.push(DevToolsNodeItem {
                key: id,
                parent_key,
                depth,
                has_children: !children.is_empty(),
                tag,
                label,
                semantic_id: None,
                display_name,
                tree_path,
                world_rect,
                clip_rect: None,
                primitive_count,
                has_violation: violation_keys.contains(&id),
                is_hidden,
                is_portal: false,
                exploded_layer: 0,
                z_band: unbound_devtools::ExplodedZBand::Flow,
            });
            for &child in children.iter().rev() {
                stack.push((child, Some(id), depth.saturating_add(1)));
            }
        }
    }

    // 2. 补充仅存在于 `collector.regions` 中的应用热区（排除 DEBUG_LAYER 与 DevTools 保留键）。
    let mut orphan_regions: Vec<(u64, Rect, bool)> = Vec::new();
    for region in &collector.regions {
        if region.layer == DEBUG_LAYER || is_devtools_key(region.node) || region.node == 0 {
            continue;
        }
        if seen.insert(region.node) {
            orphan_regions.push((
                region.node,
                region.bounds,
                region.layer > unbound_input::HitLayer::Canvas,
            ));
        }
    }

    if !orphan_regions.is_empty() {
        let parent_for_orphans = if let Some(rk) = root_key {
            if let Some(root_item) = nodes.iter_mut().find(|n| n.key == rk) {
                root_item.has_children = true;
            }
            rk
        } else {
            let synthetic_root = (1u64 << 63) | 1;
            nodes.push(DevToolsNodeItem {
                key: synthetic_root,
                parent_key: None,
                depth: 0,
                has_children: true,
                tag: "Root".to_owned(),
                label: "Viewport".to_owned(),
                semantic_id: Some("Viewport".to_owned()),
                display_name: Some("Viewport".to_owned()),
                tree_path: "Viewport".to_owned(),
                world_rect: Rect::new(0.0, 0.0, viewport.x, viewport.y),
                clip_rect: None,
                primitive_count: 0,
                has_violation: false,
                is_hidden: false,
                is_portal: false,
                exploded_layer: 0,
                z_band: unbound_devtools::ExplodedZBand::Flow,
            });
            synthetic_root
        };

        for (key, bounds, is_portal) in orphan_regions {
            let a11y = semantics.get(key);
            let tag = a11y.map_or_else(|| "Region".to_owned(), |n| format!("{:?}", n.role));
            let label = resolve_node_label(key, a11y, None);
            let primitive_count = collector
                .node_spans
                .get(&key)
                .map_or(0, |(start, end)| end.saturating_sub(*start));
            let display_name = a11y
                .map(|n| n.label.trim())
                .filter(|s| !s.is_empty())
                .map(|s| truncate_label(s, MAX_NODE_LABEL_CHARS));
            let seg = display_name.as_deref().unwrap_or(tag.as_str());
            let tree_path = nodes
                .iter()
                .find(|n| n.key == parent_for_orphans)
                .map_or_else(|| seg.to_owned(), |p| format!("{} > {seg}", p.tree_path));
            nodes.push(DevToolsNodeItem {
                key,
                parent_key: Some(parent_for_orphans),
                depth: 1,
                has_children: false,
                tag,
                label,
                semantic_id: None,
                display_name,
                tree_path,
                world_rect: bounds,
                clip_rect: None,
                primitive_count,
                has_violation: violation_keys.contains(&key),
                is_hidden: bounds.size.x <= 0.0 && bounds.size.y <= 0.0,
                is_portal,
                exploded_layer: 0,
                z_band: unbound_devtools::ExplodedZBand::Flow,
            });
        }
    }

    nodes
}

/// 为非 `UiWorld` 回退投影节点构造只读 [`DevToolsSelectedDetail`]。
fn build_projected_selected_detail(
    node: &DevToolsNodeItem,
    semantics: &Semantics,
) -> DevToolsSelectedDetail {
    let box_model =
        BoxModelMetrics::from_border_rect(node.world_rect, [0.0; 4], [0.0; 4], [0.0; 4]);
    let layout_props = vec![
        StyleProperty {
            name: "bounds".to_owned(),
            value: format!(
                "({:.1}, {:.1}) {:.1} x {:.1}",
                node.world_rect.origin.x,
                node.world_rect.origin.y,
                node.world_rect.size.x,
                node.world_rect.size.y
            ),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "source".to_owned(),
            value: "Projected (Semantics / HitRegion)".to_owned(),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "primitives".to_owned(),
            value: node.primitive_count.to_string(),
            swatch_rgba: None,
        },
    ];
    DevToolsSelectedDetail {
        key: node.key,
        tag: node.tag.clone(),
        label: node.label.clone(),
        semantic_id: node.semantic_id.clone(),
        i18n_key: None,
        display_name: node.display_name.clone(),
        tree_path: node.tree_path.clone(),
        source_loc: String::new(),
        box_model,
        clip_rect: node.clip_rect,
        style_groups: vec![StylePropertyGroup {
            title: "Layout".to_owned(),
            properties: layout_props,
        }],
        a11y: build_a11y_info(node.key, semantics),
        missing_a11y_reason: None,
        primitive_count: node.primitive_count,
        exploded_layer: node.exploded_layer,
        z_band: node.z_band,
    }
}

/// 为当前选中节点构造完整的 [`DevToolsSelectedDetail`]。
#[expect(clippy::too_many_arguments)]
fn build_selected_detail(
    world: &UiWorld,
    id: NodeId,
    key: u64,
    semantics: &Semantics,
    collector: &SceneCollector,
    theme_lut: &ThemeLut,
    i18n: &I18nBundle,
    tree_path: String,
    screen_rect: Rect,
    clip_rect: Option<Rect>,
) -> DevToolsSelectedDetail {
    let data = world.node(id);
    let desc = &data.desc;
    let bw = desc.border_width.max(0.0);
    let box_model = BoxModelMetrics::from_border_rect(
        screen_rect,
        [
            desc.margin.top,
            desc.margin.right,
            desc.margin.bottom,
            desc.margin.left,
        ],
        [bw; 4],
        [
            desc.padding.top,
            desc.padding.right,
            desc.padding.bottom,
            desc.padding.left,
        ],
    );
    let source_loc = format!(
        "{}:{}:{}",
        data.source.file(),
        data.source.line(),
        data.source.column()
    );
    let a11y_node = semantics.get(key);
    let debug_meta = world.debug_meta(id);
    let tag = resolve_node_tag(data.tag(), a11y_node, debug_meta);
    let display_name = resolve_display_name(debug_meta, a11y_node, world.text(id), i18n);
    let semantic_id = debug_meta
        .and_then(|m| m.semantic_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let i18n_key = debug_meta
        .and_then(|m| m.i18n_key.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let label = display_name
        .clone()
        .unwrap_or_else(|| resolve_node_label(key, a11y_node, world.text(id)));
    let primitive_count = collector
        .node_spans
        .get(&key)
        .map_or(0, |(start, end)| end.saturating_sub(*start));

    let style_groups = vec![
        build_layout_style_group(desc, screen_rect),
        build_appearance_style_group(desc, theme_lut),
        build_flags_style_group(desc),
    ];
    let a11y = build_a11y_info(key, semantics);
    let is_hidden = desc.has(NodeFlags::HIDDEN) || desc.display_kind() == Display::None;
    let missing_a11y_reason = if !is_hidden && a11y.is_none() {
        detect_missing_a11y_gap(desc)
    } else {
        None
    };

    DevToolsSelectedDetail {
        key,
        tag,
        label,
        semantic_id,
        i18n_key,
        display_name,
        tree_path,
        source_loc,
        box_model,
        clip_rect,
        style_groups,
        a11y,
        missing_a11y_reason,
        primitive_count,
        exploded_layer: 0,
        z_band: unbound_devtools::ExplodedZBand::Flow,
    }
}

/// 构造 `Layout` 样式属性分组。
fn build_layout_style_group(desc: &RawNodeDesc, rect: Rect) -> StylePropertyGroup {
    let mut properties = vec![
        StyleProperty {
            name: "display".to_owned(),
            value: format!("{:?}", desc.display_kind()),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "direction".to_owned(),
            value: format!("{:?}", desc.direction_kind()),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "position".to_owned(),
            value: format!("{:?}", desc.position_kind()),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "size".to_owned(),
            value: format!("{} x {}", format_dim(desc.width), format_dim(desc.height)),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "rect".to_owned(),
            value: format!(
                "({:.1}, {:.1}) {:.1}x{:.1}",
                rect.origin.x, rect.origin.y, rect.size.x, rect.size.y
            ),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "align / justify".to_owned(),
            value: format!("{:?} / {:?}", desc.align_items_kind(), desc.justify_kind()),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "flex".to_owned(),
            value: format!(
                "grow {:.2} / shrink {:.2}",
                desc.flex_grow, desc.flex_shrink
            ),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "z_index".to_owned(),
            value: desc.z_index.to_string(),
            swatch_rgba: None,
        },
    ];
    if desc.gap_row.abs() > 0.001 || desc.gap_column.abs() > 0.001 {
        properties.push(StyleProperty {
            name: "gap".to_owned(),
            value: format!("{:.1}, {:.1}", desc.gap_row, desc.gap_column),
            swatch_rgba: None,
        });
    }
    StylePropertyGroup {
        title: "Layout".to_owned(),
        properties,
    }
}

/// 构造 `Appearance` 样式属性分组（融合 `ThemeLut` 色值与 `Token::name()`）。
fn build_appearance_style_group(desc: &RawNodeDesc, theme_lut: &ThemeLut) -> StylePropertyGroup {
    let (fill_val, fill_swatch) =
        describe_color_field(desc.fill, desc.has(NodeFlags::FILL_RGBA), theme_lut);
    let (border_val, border_swatch) = describe_color_field(
        desc.border_color,
        desc.has(NodeFlags::BORDER_RGBA),
        theme_lut,
    );
    let (text_val, text_swatch) = describe_color_field(desc.text_color, false, theme_lut);

    let r = desc.radius;
    let mut properties = vec![
        StyleProperty {
            name: "fill".to_owned(),
            value: fill_val,
            swatch_rgba: fill_swatch,
        },
        StyleProperty {
            name: "border".to_owned(),
            value: format!("{:.1}px {border_val}", desc.border_width),
            swatch_rgba: border_swatch,
        },
    ];
    if desc.outline_width > 0.0 && desc.resolved_outline_color().is_visible() {
        let (outline_val, outline_swatch) = describe_color_field(
            desc.outline_color,
            desc.has(NodeFlags::OUTLINE_RGBA),
            theme_lut,
        );
        let outline_value = if desc.outline_offset.abs() > 0.001 {
            format!(
                "{:.1}px {outline_val} (offset {:.1}px)",
                desc.outline_width, desc.outline_offset
            )
        } else {
            format!("{:.1}px {outline_val}", desc.outline_width)
        };
        properties.push(StyleProperty {
            name: "outline".to_owned(),
            value: outline_value,
            swatch_rgba: outline_swatch,
        });
    }
    properties.extend([
        StyleProperty {
            name: "text_color".to_owned(),
            value: text_val,
            swatch_rgba: text_swatch,
        },
        StyleProperty {
            name: "radius".to_owned(),
            value: format!("[{:.1}, {:.1}, {:.1}, {:.1}]", r[0], r[1], r[2], r[3]),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "opacity".to_owned(),
            value: format!("{:.2}", desc.opacity),
            swatch_rgba: None,
        },
        StyleProperty {
            name: "font_size".to_owned(),
            value: format!("{:.1}px", desc.font_size),
            swatch_rgba: None,
        },
    ]);
    StylePropertyGroup {
        title: "Appearance".to_owned(),
        properties,
    }
}

/// 构造 `Flags` 样式属性分组，列出所有置位的 `NodeFlags`。
fn build_flags_style_group(desc: &RawNodeDesc) -> StylePropertyGroup {
    const NAMED_FLAGS: [(NodeFlags, &str); 19] = [
        (NodeFlags::CLIP, "CLIP"),
        (NodeFlags::SCROLL_X, "SCROLL_X"),
        (NodeFlags::SCROLL_Y, "SCROLL_Y"),
        (NodeFlags::INTERACTIVE, "INTERACTIVE"),
        (NodeFlags::FOCUSABLE, "FOCUSABLE"),
        (NodeFlags::HIDDEN, "HIDDEN"),
        (NodeFlags::TEXT_ELLIPSIS, "TEXT_ELLIPSIS"),
        (NodeFlags::WRAP, "WRAP"),
        (NodeFlags::ANIMATED, "ANIMATED"),
        (NodeFlags::SUBPIXEL, "SUBPIXEL"),
        (NodeFlags::RELAYOUT_BOUNDARY, "RELAYOUT_BOUNDARY"),
        (NodeFlags::MEASURE_TEXT, "MEASURE_TEXT"),
        (NodeFlags::DRAG_HANDLE, "DRAG_HANDLE"),
        (NodeFlags::VIRTUALIZED, "VIRTUALIZED"),
        (NodeFlags::PORTAL_ROOT, "PORTAL_ROOT"),
        (NodeFlags::FILL_RGBA, "FILL_RGBA"),
        (NodeFlags::BORDER_RGBA, "BORDER_RGBA"),
        (NodeFlags::OUTLINE_RGBA, "OUTLINE_RGBA"),
        (NodeFlags::RECEIVE_ANCESTOR_HOVER, "RECEIVE_ANCESTOR_HOVER"),
    ];

    let active: Vec<&str> = NAMED_FLAGS
        .iter()
        .filter(|(flag, _)| desc.has(*flag))
        .map(|(_, name)| *name)
        .collect();
    let value = if active.is_empty() {
        "none".to_owned()
    } else {
        active.join(" | ")
    };

    StylePropertyGroup {
        title: "Flags".to_owned(),
        properties: vec![StyleProperty {
            name: "flags".to_owned(),
            value,
            swatch_rgba: None,
        }],
    }
}

/// 缺失无障碍语义诊断的统一规则名（与 DevTools 布局诊断面板及控制面 `/inspect` 共用）。
pub(crate) const RULE_A11Y_MISSING_SEMANTICS: &str = "a11y_missing_semantics";

/// 将 [`A11yGapKind`] 格式化为统一的诊断说明文本。
fn a11y_gap_message(gap: A11yGapKind) -> &'static str {
    match gap {
        A11yGapKind::Interactive => {
            "Interactive node has no A11yNode; declare via container_semantic() or declare_semantics()."
        }
        A11yGapKind::Focusable => {
            "Focusable node has no A11yNode; declare via container_semantic() or declare_semantics()."
        }
        A11yGapKind::InteractiveAndFocusable => {
            "Interactive & focusable node has no A11yNode; declare via container_semantic() or declare_semantics()."
        }
    }
}

/// 检测节点是否具备可交互或可聚焦标志（用于在缺失语义节点时向 DevTools 输出缺口诊断，严禁伪造空壳节点）。
fn detect_missing_a11y_gap(desc: &RawNodeDesc) -> Option<A11yGapKind> {
    let interactive = desc.has(NodeFlags::INTERACTIVE);
    let focusable = desc.has(NodeFlags::FOCUSABLE);
    match (interactive, focusable) {
        (true, true) => Some(A11yGapKind::InteractiveAndFocusable),
        (true, false) => Some(A11yGapKind::Interactive),
        (false, true) => Some(A11yGapKind::Focusable),
        (false, false) => None,
    }
}

/// 直接从 `unbound-a11y::Semantics` 投影无障碍节点信息（严守零第二套语义树，ADR-0047）。
fn build_a11y_info(key: u64, semantics: &Semantics) -> Option<A11yNodeInfo> {
    let node = semantics.get(key)?;
    let mut states = Vec::new();
    if semantics.focus() == key {
        states.push("focused".to_owned());
    }
    if node.focusable {
        states.push("focusable".to_owned());
    }
    if node.selected {
        states.push("selected".to_owned());
    }
    if node.disabled {
        states.push("disabled".to_owned());
    }
    if node.read_only {
        states.push("read_only".to_owned());
    }
    if let Some(expanded) = node.expanded {
        states.push(if expanded { "expanded" } else { "collapsed" }.to_owned());
    }
    if let Some(live) = node.live {
        states.push(format!("live:{live:?}"));
    }

    let actions: Vec<String> = node.actions.iter().map(|a| format!("{a:?}")).collect();
    let semantic_path = build_semantic_path(key, semantics);

    Some(A11yNodeInfo {
        role: format!("{:?}", node.role),
        label: node.label.clone(),
        value: node.value.clone(),
        description: node.description.clone(),
        bounds: node.bounds,
        states,
        actions,
        semantic_path,
    })
}

/// 沿 `Semantics::parent_of` 向上回溯构建语义路径（带环保护）。
fn build_semantic_path(key: u64, semantics: &Semantics) -> String {
    let mut segments = Vec::new();
    let mut seen = FxHashSet::default();
    let mut current = Some(key);
    let mut guard = 0usize;
    while let Some(id) = current {
        if guard >= MAX_TREE_DEPTH || !seen.insert(id) {
            break;
        }
        guard += 1;
        if let Some(node) = semantics.get(id) {
            segments.push(format!("{:?}", node.role));
        } else {
            segments.push(format!("#{id}"));
        }
        current = semantics.parent_of(id);
    }
    segments.reverse();
    segments.join(" > ")
}

/// 格式化 `Dim` 维度值。
fn format_dim(dim: Dim) -> String {
    match dim.kind() {
        DimUnit::Auto => "auto".to_owned(),
        DimUnit::Px => format!("{:.1}px", dim.value),
        DimUnit::Percent => format!("{:.1}%", dim.value),
        DimUnit::Fr => format!("{:.2}fr", dim.value),
    }
}

/// 解析颜色字段（支持直接 sRGB RGBA8 与 `Token` 主题令牌查表）。
fn describe_color_field(
    raw: u32,
    is_rgba: bool,
    theme_lut: &ThemeLut,
) -> (String, Option<[u8; 4]>) {
    if is_rgba {
        let rgba = unpack_rgba8(raw);
        return (format_rgba_hex(rgba), Some(rgba));
    }
    if raw == 0 {
        return ("none".to_owned(), None);
    }
    let token = Token::new(raw as u16);
    let rgba = linear_color_to_srgb8(theme_lut.color(token));
    let hex = format_rgba_hex(rgba);
    let label = match token.name() {
        Some(name) => format!("Token::{name} ({hex})"),
        None => format!("Token({}) ({hex})", token.raw()),
    };
    (label, Some(rgba))
}

/// 将线性光 `Color` 转换为 8 位 sRGB RGBA 数组。
fn linear_color_to_srgb8(color: Color) -> [u8; 4] {
    let to_u8 = |v: f32| -> u8 { (v.clamp(0.0, 1.0) * 255.0).round() as u8 };
    [
        to_u8(linear_to_srgb(color.r)),
        to_u8(linear_to_srgb(color.g)),
        to_u8(linear_to_srgb(color.b)),
        to_u8(color.a),
    ]
}

/// 将 RGBA8 格式化为 `#RRGGBBAA` 大写十六进制字符串。
fn format_rgba_hex(rgba: [u8; 4]) -> String {
    format!(
        "#{:02X}{:02X}{:02X}{:02X}",
        rgba[0], rgba[1], rgba[2], rgba[3]
    )
}

/// 从 world 解析单个节点的盒模型（未传入投影表时使用原始 `world_rect`）。
#[must_use]
pub fn describe(world: &UiWorld, id: NodeId) -> InspectorNode {
    describe_with_geometry(world, id, &NodeScreenGeometry::default())
}

/// 从 world 与当帧 [`NodeScreenGeometry`] 解析单个节点的已滚动屏幕盒模型。
#[must_use]
pub fn describe_with_geometry(
    world: &UiWorld,
    id: NodeId,
    geometry: &NodeScreenGeometry,
) -> InspectorNode {
    let data = world.node(id);
    let border = geometry.screen_rect(world, id);
    let bw = data.desc.border_width.max(0.0);
    let padding = inset(border, bw, bw, bw, bw);
    let content = inset(
        padding,
        data.desc.padding.left,
        data.desc.padding.top,
        data.desc.padding.right,
        data.desc.padding.bottom,
    );
    let margin = outset(
        border,
        data.desc.margin.left,
        data.desc.margin.top,
        data.desc.margin.right,
        data.desc.margin.bottom,
    );
    let key = resolve_snapshot_key_for_id(world, id).unwrap_or(data.desc.key);
    InspectorNode {
        id,
        key,
        source: SourceLoc::from_location(data.source),
        margin,
        border,
        padding,
        content,
    }
}

/// 将实时 world 镜像为无头分析器的帧格式。
///
/// ID 直接采用语义键，使诊断中的 `node` 无需侧表即可直接映射回控件。
/// 零键会被分配一个私有高位 ID：0 是检查器的“无节点”哨兵。
#[must_use]
pub fn capture_frame(world: &UiWorld, viewport: Vec2) -> Frame {
    let root = world.root();
    let ids: Vec<NodeId> = world.walk(root).collect();

    // 第一遍：分配 ID。无键节点分配私有高位 ID，
    // 因为 0 是检查器的“无节点”哨兵。
    let mut keys: HashMap<NodeId, u64> = HashMap::with_capacity(ids.len());
    let mut synthetic = 1u64 << 63;
    for id in &ids {
        let key = world.node(*id).desc.key;
        let key = if key == 0 {
            synthetic += 1;
            synthetic
        } else {
            key
        };
        keys.insert(*id, key);
    }

    // 第二遍：构建快照。`walk` 为前序遍历，因此父节点路径在子节点请求前必然就绪。
    let mut paths: HashMap<NodeId, String> = HashMap::with_capacity(ids.len());
    let mut scrollable_ancestors: HashMap<NodeId, bool> = HashMap::with_capacity(ids.len());
    let mut nodes = Vec::with_capacity(ids.len());
    for id in ids {
        let data = world.node(id);
        let key = keys[&id];
        let parent_key = if id == root {
            None
        } else {
            keys.get(&data.parent).copied()
        };
        let parent_path = paths.get(&data.parent).cloned().unwrap_or_default();
        let path = format!("{parent_path}/{:?}#{key}", data.tag());
        paths.insert(id, path.clone());

        let parent_scrollable = if id == root {
            false
        } else {
            scrollable_ancestors
                .get(&data.parent)
                .copied()
                .unwrap_or(false)
        };
        let is_scrollable = parent_scrollable
            || data.desc.has(NodeFlags::SCROLL_X)
            || data.desc.has(NodeFlags::SCROLL_Y);
        scrollable_ancestors.insert(id, is_scrollable);

        let is_portal =
            matches!(data.tag(), NodeTag::Portal) || data.desc.has(NodeFlags::PORTAL_ROOT);

        let kind = if world.text(id).is_some() {
            NodeKind::Text {
                ink: data.world_rect,
                ellipsis: data.desc.has(NodeFlags::TEXT_ELLIPSIS),
            }
        } else if is_portal {
            NodeKind::Portal
        } else if data.desc.has(NodeFlags::INTERACTIVE) {
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            }
        } else {
            NodeKind::Container
        };

        let overlays_siblings = is_portal
            || data.desc.position_kind() == unbound_abi::Position::Absolute
            || data.desc.z_index > 0;

        nodes.push(NodeSnapshot {
            id: key,
            parent: parent_key,
            children: world
                .children(id)
                .filter_map(|child| keys.get(&child).copied())
                .collect(),
            loc: SourceLoc::from_location(data.source),
            path,
            rect: data.world_rect,
            clip: data.clip,
            kind,
            overlays_siblings,
            scrollable: is_scrollable,
            text_colors: None,
        });
    }

    Frame::from_nodes(Rect::new(0.0, 0.0, viewport.x, viewport.y), nodes)
}

/// 扫描实时世界树与 `Semantics`，收集所有可见且缺失 `A11yNode` 的交互/可聚焦节点诊断。
///
/// 与 DevTools 面板复用同一套 [`detect_missing_a11y_gap`] 判定与 `capture_frame` 键/路径口径，
/// 确保 `GET /inspect`、`ctl inspect --json`、MCP `inspect` 与 DevTools 布局诊断 100% 同构。
#[must_use]
pub(crate) fn collect_a11y_gap_diagnostics(
    world: &UiWorld,
    semantics: &Semantics,
) -> Vec<crate::control_plane::InspectDiagnostic> {
    let root = world.root();
    let ids: Vec<NodeId> = world.walk(root).collect();

    let mut keys: HashMap<NodeId, u64> = HashMap::with_capacity(ids.len());
    let mut synthetic = 1u64 << 63;
    for id in &ids {
        let key = world.node(*id).desc.key;
        let key = if key == 0 {
            synthetic += 1;
            synthetic
        } else {
            key
        };
        keys.insert(*id, key);
    }

    let mut paths: HashMap<NodeId, String> = HashMap::with_capacity(ids.len());
    let mut chains: HashMap<NodeId, Vec<u64>> = HashMap::with_capacity(ids.len());
    let mut diagnostics = Vec::new();

    for id in ids {
        let data = world.node(id);
        let key = keys[&id];
        let parent_path = if id == root {
            String::new()
        } else {
            paths.get(&data.parent).cloned().unwrap_or_default()
        };
        let path = format!("{parent_path}/{:?}#{key}", data.tag());
        paths.insert(id, path.clone());

        let mut chain = if id == root {
            Vec::with_capacity(1)
        } else {
            chains.get(&data.parent).cloned().unwrap_or_default()
        };
        chain.push(key);
        chains.insert(id, chain.clone());

        if is_devtools_key(key) {
            continue;
        }

        let is_hidden = data.desc.has(NodeFlags::HIDDEN)
            || data.desc.display_kind() == Display::None
            || (data.world_rect.size.x <= 0.0 && data.world_rect.size.y <= 0.0);
        if is_hidden || semantics.get(key).is_some() {
            continue;
        }

        if let Some(gap) = detect_missing_a11y_gap(&data.desc) {
            let loc = SourceLoc::from_location(data.source);
            diagnostics.push(crate::control_plane::InspectDiagnostic {
                rule: RULE_A11Y_MISSING_SEMANTICS.to_owned(),
                node: key,
                source: format!("{}:{}", loc.file, loc.line),
                path,
                rect: [
                    data.world_rect.origin.x,
                    data.world_rect.origin.y,
                    data.world_rect.origin.x + data.world_rect.size.x,
                    data.world_rect.origin.y + data.world_rect.size.y,
                ],
                chain,
                message: a11y_gap_message(gap).to_owned(),
            });
        }
    }

    diagnostics
}

/// 统一页面拾取结果：要么解析到 `UiWorld` 节点，要么命中自绘/直拼孤立热区键。
enum PagePickTarget {
    WorldNode(NodeId),
    OrphanRegionKey(u64),
}

/// 统一页面拾取核心：
/// - 查 `regions` 使用全窗口坐标 `window_pos` 并严格按 `pick_stack` 的 `(layer, z, index)` 降序；
/// - 过滤 `DEBUG_LAYER`、DevTools 保留键与零键；
/// - 当顶层命中的是 `SCROLL_X | SCROLL_Y` 滚动视口热区本身（无更高 `z` 子热区覆盖）时，
///   穿透该视口热区并在其子树内执行 `deepest_at_in_subtree` 细化查找最深可见子容器；
/// - 未命中任何热区时，以宿主局部坐标 `host_pos = window_pos - host_offset` 回退全树 `deepest_at_in_subtree`。
fn pick_page_target(
    world: &UiWorld,
    regions: &[HitRegion],
    window_pos: Vec2,
    host_offset: Vec2,
    geometry: &NodeScreenGeometry,
    hidden_nodes: Option<&FxHashSet<u64>>,
) -> Option<PagePickTarget> {
    let host_pos = window_pos - host_offset;
    for region in pick_stack(regions, window_pos) {
        if region.layer == DEBUG_LAYER || is_devtools_key(region.node) || region.node == 0 {
            continue;
        }
        if let Some(id) = world.find_key(region.node) {
            let data = world.node(id);
            let is_scroll_viewport =
                data.desc.has(NodeFlags::SCROLL_X) || data.desc.has(NodeFlags::SCROLL_Y);
            if is_scroll_viewport {
                if let Some(deeper) =
                    deepest_at_in_subtree(world, id, host_pos, geometry, hidden_nodes)
                {
                    return Some(PagePickTarget::WorldNode(deeper));
                }
            }
            return Some(PagePickTarget::WorldNode(id));
        }
        return Some(PagePickTarget::OrphanRegionKey(region.node));
    }
    deepest_at_in_subtree(world, world.root(), host_pos, geometry, hidden_nodes)
        .map(PagePickTarget::WorldNode)
}

/// 在排除 `DEBUG_LAYER` 与 DevTools 保留键热区后，按统一拾取管线解析命中的 `UiWorld` 节点 ID。
fn pick_page_node_id(
    world: &UiWorld,
    regions: &[HitRegion],
    window_pos: Vec2,
    host_offset: Vec2,
    geometry: &NodeScreenGeometry,
    hidden_nodes: Option<&FxHashSet<u64>>,
) -> Option<NodeId> {
    let host_pos = window_pos - host_offset;
    for region in pick_stack(regions, window_pos) {
        if region.layer == DEBUG_LAYER || is_devtools_key(region.node) || region.node == 0 {
            continue;
        }
        if let Some(id) = world.find_key(region.node) {
            let data = world.node(id);
            let is_scroll_viewport =
                data.desc.has(NodeFlags::SCROLL_X) || data.desc.has(NodeFlags::SCROLL_Y);
            if is_scroll_viewport {
                if let Some(deeper) =
                    deepest_at_in_subtree(world, id, host_pos, geometry, hidden_nodes)
                {
                    return Some(deeper);
                }
            }
            return Some(id);
        }
    }
    deepest_at_in_subtree(world, world.root(), host_pos, geometry, hidden_nodes)
}

/// 解析世界节点在与 `build_snapshot` / `capture_frame` 一致的键空间中的稳定 `u64` 键。
fn resolve_snapshot_key_for_id(world: &UiWorld, target_id: NodeId) -> Option<u64> {
    let raw = world.get(target_id)?.desc.key;
    if raw != 0 {
        return Some(raw);
    }
    let mut synthetic = 1u64 << 63;
    for id in world.walk(world.root()) {
        let raw_key = world.node(id).desc.key;
        let resolved = if raw_key == 0 {
            synthetic += 1;
            synthetic
        } else {
            raw_key
        };
        if id == target_id {
            return Some(resolved);
        }
    }
    None
}

fn deepest_at_in_subtree(
    world: &UiWorld,
    subtree_root: NodeId,
    host_pos: Vec2,
    geometry: &NodeScreenGeometry,
    hidden_nodes: Option<&FxHashSet<u64>>,
) -> Option<NodeId> {
    let mut best: Option<((bool, i32, u16, usize), NodeId)> = None;
    let mut skip_depth: Option<u16> = None;
    for (order, id) in world.walk(subtree_root).enumerate() {
        let data = world.node(id);
        if let Some(sd) = skip_depth {
            if data.depth > sd {
                continue;
            }
            skip_depth = None;
        }
        let is_hidden = data.desc.has(NodeFlags::HIDDEN)
            || data.desc.display_kind() == Display::None
            || hidden_nodes.is_some_and(|h| data.desc.key != 0 && h.contains(&data.desc.key));
        if is_hidden {
            skip_depth = Some(data.depth);
            continue;
        }
        let entry = geometry.get(id);
        let screen_rect = entry.map_or(data.world_rect, |e| e.screen_rect);
        if screen_rect.size.x <= 0.0 || screen_rect.size.y <= 0.0 {
            continue;
        }
        if entry.is_some_and(|e| e.clipped_out) {
            continue;
        }
        if let Some(clip) = entry.and_then(|e| e.visible_clip) {
            if !clip.contains_point(host_pos) {
                continue;
            }
        }
        if !screen_rect.contains_point(host_pos) {
            continue;
        }
        let is_portal = entry.is_some_and(|e| e.is_portal)
            || matches!(data.tag(), NodeTag::Portal)
            || data.desc.has(NodeFlags::PORTAL_ROOT)
            || data.state.contains(unbound_world::NodeState::PORTAL);
        let rank = (is_portal, data.desc.z_index, data.depth, order);
        if best.is_none_or(|(best_rank, _)| rank > best_rank) {
            best = Some((rank, id));
        }
    }
    best.map(|(_, id)| id)
}

fn inset(rect: Rect, left: f32, top: f32, right: f32, bottom: f32) -> Rect {
    let width = (rect.size.x - left - right).max(0.0);
    let height = (rect.size.y - top - bottom).max(0.0);
    Rect::new(rect.origin.x + left, rect.origin.y + top, width, height)
}

fn outset(rect: Rect, left: f32, top: f32, right: f32, bottom: f32) -> Rect {
    Rect::new(
        rect.origin.x - left,
        rect.origin.y - top,
        rect.size.x + left + right,
        rect.size.y + top + bottom,
    )
}

fn zone(rect: Rect, token: Token, z: u16, opacity: f32) -> GpuPrimitiveInstance {
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [rect.origin.x, rect.origin.y],
        size: [rect.size.x, rect.size.y],
        corner_radii: f16::pack_radii([0.0; 4]),
        border_width: f16::f32_to_f16(0.0),
        shadow_blur: f16::f32_to_f16(0.0),
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(token.raw()),
        border_token_or_tex: 0,
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            unbound_gpu::data::BlendMode::Normal,
            SubElement::Background as u16,
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, opacity),
        extra_payload_idx: 0,
    }
}

/// 构成 `outer` 与 `inner` 之间环形区域的四个条带。
fn push_ring(
    out: &mut Vec<GpuPrimitiveInstance>,
    outer: Rect,
    inner: Rect,
    thickness: f32,
    token: Token,
    z: u16,
    opacity: f32,
) {
    let t = thickness.max(1.0);
    let top = Rect::new(outer.origin.x, outer.origin.y, outer.size.x, t);
    let bottom = Rect::new(
        outer.origin.x,
        outer.origin.y + outer.size.y - t,
        outer.size.x,
        t,
    );
    let left = Rect::new(
        outer.origin.x,
        inner.origin.y.min(outer.max().y),
        t,
        inner.size.y,
    );
    let right = Rect::new(
        outer.origin.x + outer.size.x - t,
        inner.origin.y.min(outer.max().y),
        t,
        inner.size.y,
    );
    out.extend_from_slice(&[
        zone(top, token, z, opacity),
        zone(bottom, token, z, opacity),
        zone(left, token, z, opacity),
        zone(right, token, z, opacity),
    ]);
}

fn push_box_model(out: &mut Vec<GpuPrimitiveInstance>, node: &InspectorNode) {
    let z = INSPECTOR_Z - 4;
    push_ring(out, node.margin, node.border, 1.0, Token::WARNING, z, 1.0);
    push_ring(
        out,
        node.border,
        node.padding,
        1.0,
        Token::ACCENT,
        z + 1,
        1.0,
    );
    push_ring(
        out,
        node.padding,
        node.content,
        1.0,
        Token::SUCCESS,
        z + 2,
        1.0,
    );
    push_ring(
        out,
        node.content,
        node.content,
        1.0,
        Token::PRIMARY,
        z + 3,
        1.0,
    );
}

fn push_panel(
    out: &mut Vec<GpuPrimitiveInstance>,
    viewport: Vec2,
    lines: &[String],
    surface_ctx: SurfaceContext,
) {
    let Some(panel) = Inspector::panel_rect(viewport) else {
        return;
    };
    let x = panel.origin.x;
    let width = panel.width();
    let panel_chrome = SurfaceChrome::overlay(panel, INSPECTOR_PANEL_Z_BASE)
        .with_radius(0.0)
        .with_elevation(OverlayElevationTier::Island);
    let resolved = panel_chrome.resolve(surface_ctx.with_supports_backdrop(false));
    debug_assert!(resolved.backdrop.is_none());
    out.extend(resolved.primitives);
    out.push(zone(
        Rect::new(x, 0.0, width, PANEL_HEADER),
        Token::ACCENT,
        INSPECTOR_PANEL_Z_BASE + 1,
        1.0,
    ));
    // 每行一条色带，使面板在视觉上直观反映报告，即便字体绘制由 host 负责。
    let row = 18.0;
    for (index, _) in lines.iter().enumerate().take(16) {
        let y = PANEL_HEADER + 8.0 + index as f32 * row;
        if y + row > viewport.y {
            break;
        }
        let token = if index == lines.len() - 1 {
            Token::ON_SURFACE
        } else {
            Token::ON_SURFACE_MUTED
        };
        out.push(zone(
            Rect::new(x + 10.0, y + row * 0.5 - 1.0, width - 20.0, 2.0),
            token,
            INSPECTOR_PANEL_Z_BASE + 2,
            0.6,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accesskit::Role;
    use core::panic::Location;
    use rustc_hash::FxHashMap;
    use unbound_a11y::A11yNode;
    use unbound_abi::{Edges, RawNodeDesc};
    use unbound_math::Rect;
    use unbound_theme::{ThemeKind, ThemeSet};

    fn loc() -> &'static Location<'static> {
        Location::caller()
    }

    fn world_with_button() -> (UiWorld, NodeId, NodeId) {
        let mut world = UiWorld::new();
        let root = world.root();
        if let Some(data) = world.get_mut(root) {
            data.desc = RawNodeDesc::container().size(800.0, 600.0).key(1);
        }
        let button = {
            let mut desc = RawNodeDesc::container()
                .size(120.0, 32.0)
                .padding(Edges::all(8.0))
                .border(u32::from(Token::OUTLINE.raw()), 1.0)
                .margin(Edges::all(4.0))
                .key(42);
            desc.fill = u32::from(Token::PRIMARY.raw());
            desc.flags |= NodeFlags::INTERACTIVE.bits();
            world.insert(root, desc, loc())
        };
        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(button, Rect::new(100.0, 100.0, 120.0, 32.0));
        world.apply_rects(&rects);
        (world, root, button)
    }

    #[test]
    fn picking_resolves_the_hit_stack_to_a_world_node() {
        let (world, _, button) = world_with_button();
        let mut inspector = Inspector::new();
        inspector.set_enabled(true);
        let region = HitRegion::new(
            42,
            unbound_input::HitLayer::Flow,
            1,
            Rect::new(100.0, 100.0, 120.0, 32.0),
        );
        inspector.update(
            &world,
            &[region],
            Vec2::new(110.0, 110.0),
            Vec2::ZERO,
            &NodeScreenGeometry::default(),
        );
        let picked = inspector.picked().expect("button picked");
        assert_eq!(picked.id, button);
        assert_eq!(picked.key, 42);
        assert_eq!(
            picked.padding,
            Rect::new(101.0, 101.0, 118.0, 30.0),
            "padding box = border box inset by border width"
        );
        assert_eq!(
            picked.content,
            Rect::new(109.0, 109.0, 102.0, 14.0),
            "content box = padding box inset by padding"
        );
    }

    #[test]
    fn the_debug_pass_is_emitted_above_the_scene() {
        let (world, _, _) = world_with_button();
        let mut inspector = Inspector::new();
        inspector.set_enabled(true);
        let region = HitRegion::new(
            42,
            unbound_input::HitLayer::Flow,
            1,
            Rect::new(100.0, 100.0, 120.0, 32.0),
        );
        inspector.update(
            &world,
            &[region],
            Vec2::new(110.0, 110.0),
            Vec2::ZERO,
            &NodeScreenGeometry::default(),
        );
        let scene = inspector.emit(Vec2::new(800.0, 600.0));
        assert_eq!(scene.layer, PassLayer::Debug);
        assert!(!scene.is_empty());
        assert!(
            scene
                .primitives
                .iter()
                .all(|p| p.depth_u16() >= INSPECTOR_Z - 20)
        );
        assert!(scene.lines.iter().any(|line| line.contains("key=42")));
    }

    #[test]
    fn diagnostics_render_static_high_contrast_error_boxes() {
        let mut inspector = Inspector::new();
        inspector.set_enabled(true);
        inspector.set_diagnostics(&[Diagnostic {
            rule: unbound_headless::Rule::NoNaNOrInf,
            node: 42,
            loc: SourceLoc::default(),
            path: "Root/Button#42".to_owned(),
            rect: Rect::new(10.0, 10.0, 20.0, 20.0),
            chain: vec![1, 42],
            message: "NaN width".to_owned(),
        }]);
        let before = inspector.blink_opacity();
        inspector.tick(0.1);
        assert_eq!(before, 1.0);
        assert_eq!(inspector.blink_opacity(), 1.0);

        let scene = inspector.emit(Vec2::new(800.0, 600.0));
        assert_eq!(scene.violations.len(), 1);
        assert!(scene.lines.iter().any(|line| line.contains("NoNaNOrInf")));
    }

    #[test]
    fn toggle_and_set_enabled_sync_devtools_state_and_clear_transients() {
        let mut inspector = Inspector::new();
        assert!(!inspector.enabled());
        assert!(!inspector.devtools().open);

        assert!(inspector.toggle());
        assert!(inspector.devtools().open);
        inspector.devtools_mut().pick_mode = unbound_devtools::DevToolsPickMode::Element;
        inspector.devtools_mut().search_focused = true;
        inspector.devtools_mut().resizing = true;
        inspector.devtools_mut().hovered_tree_key = Some(42);

        inspector.set_enabled(false);
        assert!(!inspector.enabled());
        assert!(!inspector.devtools().open);
        assert!(!inspector.devtools().pick_mode.is_active());
        assert!(!inspector.devtools().search_focused);
        assert!(!inspector.devtools().resizing);
        assert_eq!(inspector.devtools().hovered_tree_key, None);
    }

    #[test]
    fn build_snapshot_fuses_world_a11y_scene_and_theme_data() {
        let (world, _, _) = world_with_button();
        let mut collector = SceneCollector::new(1);
        collector.reset(1);
        collector.node_spans.insert(42, (2, 7));
        collector.upsert_semantic(
            42,
            A11yNode::new(
                Role::Button,
                "Save Changes",
                Rect::new(100.0, 100.0, 120.0, 32.0),
            )
            .clickable(),
        );
        collector.rebuild_semantic_hierarchy(&world);

        let theme_set = ThemeSet::default_set();
        let theme_lut = ThemeLut::from_palette(theme_set.palette(ThemeKind::Dark));
        let perf = PerformanceSnapshot {
            fps: 60.0,
            frame_ms: 4.5,
            ..PerformanceSnapshot::default()
        };
        let layout_stats = LayoutStats {
            nodes_visited: 2,
            boundaries_solved: 1,
            taffy_us: 120,
            sync_us: 30,
        };

        let mut inspector = Inspector::new();
        inspector.set_enabled(true);
        inspector.devtools_mut().selected_key = Some(42);
        inspector.record_event(EventTrace {
            kind: "Click",
            path: vec![42, 1],
            stopped_at: Some(42),
        });

        let i18n = I18nBundle::new("en-US");
        let snapshot = inspector.build_snapshot(
            &world,
            &collector.semantics,
            &collector,
            &theme_lut,
            &perf,
            None,
            &layout_stats,
            Vec2::new(800.0, 600.0),
            &i18n,
        );

        assert_eq!(snapshot.total_nodes, 2);
        assert_eq!(snapshot.perf.layout_us, 150);
        assert_eq!(snapshot.event_trace.len(), 1);
        assert_eq!(snapshot.event_trace[0].target_key, 42);

        let btn = snapshot
            .nodes
            .iter()
            .find(|n| n.key == 42)
            .expect("button in snapshot");
        assert_eq!(btn.tag, "Button");
        assert_eq!(btn.label, "Save Changes");
        assert_eq!(btn.primitive_count, 5);
        assert_eq!(btn.parent_key, Some(1));

        let detail = snapshot.selected.expect("selected button detail");
        assert_eq!(detail.key, 42);
        assert_eq!(detail.primitive_count, 5);
        assert!(detail.source_loc.contains(':'));
        assert_eq!(detail.box_model.padding, [8.0, 8.0, 8.0, 8.0]);
        assert_eq!(detail.box_model.margin, [4.0, 4.0, 4.0, 4.0]);

        let appearance = detail
            .style_groups
            .iter()
            .find(|g| g.title == "Appearance")
            .expect("Appearance group");
        let fill_prop = appearance
            .properties
            .iter()
            .find(|p| p.name == "fill")
            .expect("fill property");
        assert!(fill_prop.value.starts_with("Token::PRIMARY"));
        assert!(fill_prop.swatch_rgba.is_some());

        let a11y = detail.a11y.expect("A11y projection");
        assert_eq!(a11y.role, "Button");
        assert_eq!(a11y.label, "Save Changes");
        assert!(a11y.semantic_path.contains("Button"));
        assert!(a11y.actions.iter().any(|a| a == "Click"));
    }

    #[test]
    fn the_headless_frame_mirror_uses_semantic_keys() {
        let (world, root, button) = world_with_button();
        let frame = capture_frame(&world, Vec2::new(800.0, 600.0));
        assert_eq!(frame.nodes.len(), 2);
        let root_key = world.node(root).desc.key;
        let button_key = world.node(button).desc.key;
        assert!(frame.nodes.iter().any(|node| node.id == root_key));
        let node = frame
            .nodes
            .iter()
            .find(|node| node.id == button_key)
            .expect("button mirrored");
        assert!(node.kind.is_interactive());
        assert_eq!(node.parent, Some(root_key));
    }

    #[test]
    fn page_picking_filters_out_debug_layer_and_devtools_keys() {
        let (world, _, button) = world_with_button();
        let mut inspector = Inspector::new();
        inspector.set_enabled(true);

        // 在应用按钮上方叠加 DevTools DEBUG_LAYER 面板热区，拾取必须忽略它并命中底层按钮。
        let regions = vec![
            HitRegion::new(
                42,
                unbound_input::HitLayer::Flow,
                1,
                Rect::new(100.0, 100.0, 120.0, 32.0),
            ),
            HitRegion::new(
                unbound_devtools::devtools_panel_key(),
                DEBUG_LAYER,
                65_200,
                Rect::new(0.0, 0.0, 800.0, 600.0),
            ),
            HitRegion::new(
                unbound_devtools::devtools_pick_button_key(),
                unbound_input::HitLayer::Flow,
                99_999,
                Rect::new(100.0, 100.0, 120.0, 32.0),
            ),
        ];

        assert!(inspector.update_for_page_pick(
            &world,
            &regions,
            Vec2::new(110.0, 110.0),
            Vec2::ZERO,
            &NodeScreenGeometry::default()
        ));
        assert!(!inspector.update_for_page_pick(
            &world,
            &regions,
            Vec2::new(115.0, 112.0),
            Vec2::ZERO,
            &NodeScreenGeometry::default()
        ));
        let picked = inspector
            .picked()
            .expect("button picked through devtools layer");
        assert_eq!(picked.id, button);
        assert_eq!(picked.key, 42);
        assert_eq!(
            inspector.pick_page_node_key(
                &world,
                &regions,
                Vec2::new(110.0, 110.0),
                Vec2::ZERO,
                &NodeScreenGeometry::default()
            ),
            Some(42)
        );
    }

    #[test]
    fn swallow_flags_and_jump_to_violation_expand_ancestors() {
        let mut inspector = Inspector::new();
        inspector.set_enabled(true);
        inspector.set_pick_swallow_next_up(Some(PointerButton::Left));
        inspector.set_panel_swallow_next_up(Some(PointerButton::Left));
        assert!(!inspector.take_pick_swallow_next_up(PointerButton::Right));
        assert!(inspector.take_pick_swallow_next_up(PointerButton::Left));
        assert!(!inspector.take_pick_swallow_next_up(PointerButton::Left));
        assert!(!inspector.take_panel_swallow_next_up(PointerButton::Right));
        assert!(inspector.take_panel_swallow_next_up(PointerButton::Left));
        assert!(!inspector.take_panel_swallow_next_up(PointerButton::Left));

        let snapshot = DevToolsSnapshot {
            viewport: Vec2::new(800.0, 600.0),
            nodes: vec![
                DevToolsNodeItem {
                    key: 1,
                    parent_key: None,
                    depth: 0,
                    has_children: true,
                    tag: "Box".to_owned(),
                    label: "Root".to_owned(),
                    semantic_id: None,
                    display_name: None,
                    tree_path: String::new(),
                    world_rect: Rect::new(0.0, 0.0, 800.0, 600.0),
                    clip_rect: None,
                    primitive_count: 1,
                    has_violation: false,
                    is_hidden: false,
                    is_portal: false,
                    exploded_layer: 0,
                    z_band: unbound_devtools::ExplodedZBand::Flow,
                },
                DevToolsNodeItem {
                    key: 2,
                    parent_key: Some(1),
                    depth: 1,
                    has_children: true,
                    tag: "Box".to_owned(),
                    label: "Panel".to_owned(),
                    semantic_id: None,
                    display_name: None,
                    tree_path: String::new(),
                    world_rect: Rect::new(0.0, 0.0, 400.0, 300.0),
                    clip_rect: None,
                    primitive_count: 1,
                    has_violation: false,
                    is_hidden: false,
                    is_portal: false,
                    exploded_layer: 0,
                    z_band: unbound_devtools::ExplodedZBand::Flow,
                },
                DevToolsNodeItem {
                    key: 3,
                    parent_key: Some(2),
                    depth: 2,
                    has_children: false,
                    tag: "Button".to_owned(),
                    label: "Leaf".to_owned(),
                    semantic_id: None,
                    display_name: None,
                    tree_path: String::new(),
                    world_rect: Rect::new(10.0, 10.0, 80.0, 30.0),
                    clip_rect: None,
                    primitive_count: 1,
                    has_violation: true,
                    is_hidden: false,
                    is_portal: false,
                    exploded_layer: 0,
                    z_band: unbound_devtools::ExplodedZBand::Flow,
                },
            ],
            violations: vec![ViolationEntry {
                node_key: 3,
                rule: "clip_overflow".to_owned(),
                message: "overflow".to_owned(),
                rect: Rect::new(10.0, 10.0, 80.0, 30.0),
            }],
            ..DevToolsSnapshot::default()
        };
        inspector.set_last_frame_state(snapshot, DevToolsPanelLayout::default(), 100.0, 100.0);

        assert!(inspector.jump_to_violation_and_expand(0, Vec2::new(800.0, 600.0)));
        assert_eq!(inspector.devtools().selected_key, Some(3));
        assert!(inspector.devtools().expanded_keys.contains(&1));
        assert!(inspector.devtools().expanded_keys.contains(&2));
        assert!(!inspector.jump_to_violation_and_expand(5, Vec2::new(800.0, 600.0)));
    }

    #[test]
    fn non_pick_hover_does_not_hijack_highlight_and_unkeyed_describe_matches_snapshot() {
        let mut world = UiWorld::new();
        let root = world.root();
        if let Some(data) = world.get_mut(root) {
            data.desc = RawNodeDesc::container().size(800.0, 600.0).key(1);
        }
        // 插入无显式键（raw_key == 0）的普通容器节点。
        let unkeyed = world.insert(root, RawNodeDesc::container().size(200.0, 100.0), loc());
        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(unkeyed, Rect::new(50.0, 50.0, 200.0, 100.0));
        world.apply_rects(&rects);

        let mut collector = SceneCollector::new(1);
        collector.reset(1);
        let theme_set = ThemeSet::default_set();
        let theme_lut = ThemeLut::from_palette(theme_set.palette(ThemeKind::Dark));
        let perf = PerformanceSnapshot::default();
        let layout_stats = LayoutStats::default();

        let mut inspector = Inspector::new();
        inspector.set_enabled(true);
        inspector.devtools_mut().selected_key = Some(1);
        inspector.update(
            &world,
            &[],
            Vec2::new(100.0, 80.0),
            Vec2::ZERO,
            &NodeScreenGeometry::default(),
        );
        let (picked_id, picked_key) = {
            let picked = inspector.picked().expect("unkeyed container picked");
            (picked.id, picked.key)
        };
        assert_eq!(picked_id, unkeyed);
        assert_ne!(picked_key, 0, "unkeyed node must receive synthetic key");

        let i18n = I18nBundle::new("en-US");
        // 非 Pick 模式下，页面悬停不得劫持 snapshot.hovered_node_key。
        let snap_locked = inspector.build_snapshot(
            &world,
            &collector.semantics,
            &collector,
            &theme_lut,
            &perf,
            None,
            &layout_stats,
            Vec2::new(800.0, 600.0),
            &i18n,
        );
        assert_eq!(snap_locked.hovered_node_key, None);
        assert!(snap_locked.nodes.iter().any(|n| n.key == picked_key));

        // 开启 Pick 模式后，hovered_node_key 必须精确匹配快照中该无键节点的合成键。
        inspector.devtools_mut().pick_mode = unbound_devtools::DevToolsPickMode::Element;
        let snap_pick = inspector.build_snapshot(
            &world,
            &collector.semantics,
            &collector,
            &theme_lut,
            &perf,
            None,
            &layout_stats,
            Vec2::new(800.0, 600.0),
            &i18n,
        );
        assert_eq!(snap_pick.hovered_node_key, Some(picked_key));
    }

    #[test]
    fn build_snapshot_never_falls_back_selected_to_pick_and_gates_hover_on_element_pick_mode() {
        let mut world = UiWorld::new();
        let root = world.root();
        let btn = world.insert(
            root,
            RawNodeDesc::container().size(160.0, 40.0).key(42),
            loc(),
        );
        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(btn, Rect::new(40.0, 40.0, 160.0, 40.0));
        world.apply_rects(&rects);

        let mut collector = SceneCollector::new(1);
        collector.reset(1);
        let theme_set = ThemeSet::default_set();
        let theme_lut = ThemeLut::from_palette(theme_set.palette(ThemeKind::Dark));
        let perf = PerformanceSnapshot::default();
        let layout_stats = LayoutStats::default();
        let i18n = I18nBundle::new("en-US");

        let mut inspector = Inspector::new();
        inspector.set_enabled(true);
        inspector.update(
            &world,
            &[],
            Vec2::new(80.0, 60.0),
            Vec2::ZERO,
            &NodeScreenGeometry::default(),
        );
        assert_eq!(inspector.picked().map(|p| p.key), Some(42));

        // 非拾取态下且未显式选中节点时，快照不得把 pick 回退为 selected 或 hovered_node_key。
        let snap_off = inspector.build_snapshot(
            &world,
            &collector.semantics,
            &collector,
            &theme_lut,
            &perf,
            None,
            &layout_stats,
            Vec2::new(800.0, 600.0),
            &i18n,
        );
        assert!(snap_off.selected.is_none());
        assert_eq!(snap_off.hovered_node_key, None);

        // 像素拾取模式下同样不得泄漏元素悬停键。
        inspector.devtools_mut().pick_mode = unbound_devtools::DevToolsPickMode::Pixel;
        let snap_pixel = inspector.build_snapshot(
            &world,
            &collector.semantics,
            &collector,
            &theme_lut,
            &perf,
            None,
            &layout_stats,
            Vec2::new(800.0, 600.0),
            &i18n,
        );
        assert!(snap_pixel.selected.is_none());
        assert_eq!(snap_pixel.hovered_node_key, None);

        // 仅在元素拾取模式下暴露 hovered_node_key，且未点击前仍不擅自填充 selected。
        inspector.devtools_mut().pick_mode = unbound_devtools::DevToolsPickMode::Element;
        let snap_elem = inspector.build_snapshot(
            &world,
            &collector.semantics,
            &collector,
            &theme_lut,
            &perf,
            None,
            &layout_stats,
            Vec2::new(800.0, 600.0),
            &i18n,
        );
        assert!(snap_elem.selected.is_none());
        assert_eq!(snap_elem.hovered_node_key, Some(42));
    }

    #[test]
    fn build_snapshot_injects_performance_collector_telemetry() {
        let mut world = UiWorld::new();
        let root = world.root();
        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        world.apply_rects(&rects);

        let mut collector = SceneCollector::new(1);
        collector.reset(1);
        let theme_set = ThemeSet::default_set();
        let theme_lut = ThemeLut::from_palette(theme_set.palette(ThemeKind::Dark));
        let layout_stats = LayoutStats::default();
        let i18n = I18nBundle::new("en-US");

        let mut perf_collector = PerformanceCollector::new();
        perf_collector
            .set_consumer_active(crate::performance::TelemetryConsumer::DevToolsPerf, true);
        perf_collector.start_recording(Some("trace".to_owned()), 100.0);
        perf_collector.store_tlsf_topology(unbound_gpu::TlsfTopologySnapshot {
            generation: 7,
            capacity_bytes: 1024 * 1024,
            used_bytes: 256 * 1024,
            free_bytes: 768 * 1024,
            largest_free_bytes: 768 * 1024,
            ..unbound_gpu::TlsfTopologySnapshot::default()
        });
        let mut inspector = Inspector::new();
        inspector.set_enabled(true);
        // Elements 面板默认保持重型性能快照字段为 None，避免每帧深拷贝。
        let elements_snap = inspector.build_snapshot(
            &world,
            &collector.semantics,
            &collector,
            &theme_lut,
            perf_collector.snapshot(),
            Some(&perf_collector),
            &layout_stats,
            Vec2::new(800.0, 600.0),
            &i18n,
        );
        assert_eq!(elements_snap.telemetry_mode, TelemetryMode::Recording);
        assert!(elements_snap.is_recording);
        assert!(elements_snap.ram_ledger.is_none());
        assert!(elements_snap.vram_ledger.is_none());
        assert!(elements_snap.tlsf_topology.is_none());
        assert!(elements_snap.frame_capture.is_none());
        assert!(elements_snap.last_recording.is_none());

        // 切换至 Performance 面板后填充完整性能快照。
        inspector.devtools_mut().active_panel = DevToolsPanel::Performance;
        let snap = inspector.build_snapshot(
            &world,
            &collector.semantics,
            &collector,
            &theme_lut,
            perf_collector.snapshot(),
            Some(&perf_collector),
            &layout_stats,
            Vec2::new(800.0, 600.0),
            &i18n,
        );

        assert_eq!(snap.telemetry_mode, TelemetryMode::Recording);
        assert!(snap.is_recording);
        assert!(snap.ram_ledger.is_some());
        assert!(snap.vram_ledger.is_some());
        assert_eq!(snap.tlsf_topology.as_ref().map(|t| t.generation), Some(7));
        assert!(snap.frame_capture.is_none());
    }

    #[test]
    fn appearance_style_group_displays_outline_property_when_enabled() {
        let theme_set = ThemeSet::default_set();
        let theme_lut = ThemeLut::from_palette(theme_set.palette(ThemeKind::Dark));

        let plain = RawNodeDesc::default();
        let plain_group = build_appearance_style_group(&plain, &theme_lut);
        assert!(
            plain_group.properties.iter().all(|p| p.name != "outline"),
            "outline property must be omitted when outline_width == 0.0"
        );

        let rgba_desc = RawNodeDesc::container()
            .outline_rgba([0, 120, 212, 255], 2.0)
            .outline_offset(1.5);
        let rgba_group = build_appearance_style_group(&rgba_desc, &theme_lut);
        let outline_prop = rgba_group
            .properties
            .iter()
            .find(|p| p.name == "outline")
            .expect("outline property must appear when outline_width > 0.0");
        assert!(outline_prop.value.starts_with("2.0px "));
        assert!(outline_prop.value.contains("offset 1.5px"));
        assert_eq!(outline_prop.swatch_rgba, Some([0, 120, 212, 255]));
        let flags_group = build_flags_style_group(&rgba_desc);
        assert!(flags_group.properties[0].value.contains("OUTLINE_RGBA"));

        let token_desc = RawNodeDesc::container().outline(Token::ACCENT.raw(), 3.0);
        let token_group = build_appearance_style_group(&token_desc, &theme_lut);
        let token_prop = token_group
            .properties
            .iter()
            .find(|p| p.name == "outline")
            .expect("token outline property must appear");
        assert!(token_prop.value.starts_with("3.0px "));
        assert!(!token_prop.value.contains("offset"));
        assert!(token_prop.swatch_rgba.is_some());
    }

    #[test]
    fn node_screen_geometry_applies_scroll_offsets_clips_and_portal_reset() {
        let mut world = UiWorld::new();
        let root = world.root();
        if let Some(d) = world.get_mut(root) {
            d.desc = RawNodeDesc::container().size(800.0, 600.0).key(1);
        }
        let mut scroll_desc = RawNodeDesc::container().size(400.0, 300.0).key(10);
        scroll_desc.flags |= (NodeFlags::SCROLL_X | NodeFlags::SCROLL_Y).bits();
        let scroll_id = world.insert(root, scroll_desc, loc());

        let visible_child = world.insert(
            scroll_id,
            RawNodeDesc::container().size(120.0, 40.0).key(11),
            loc(),
        );
        let partial_child = world.insert(
            scroll_id,
            RawNodeDesc::container().size(120.0, 40.0).key(12),
            loc(),
        );
        let offscreen_child = world.insert(
            scroll_id,
            RawNodeDesc::container().size(120.0, 40.0).key(13),
            loc(),
        );
        let mut portal_desc = RawNodeDesc::container().size(150.0, 80.0).key(20);
        portal_desc.flags |= NodeFlags::PORTAL_ROOT.bits();
        let portal_id = world.insert(scroll_id, portal_desc, loc());
        let portal_child = world.insert(
            portal_id,
            RawNodeDesc::container().size(100.0, 30.0).key(21),
            loc(),
        );

        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(scroll_id, Rect::new(50.0, 100.0, 400.0, 300.0));
        // `apply_rects` 接收相对父节点的局部坐标；以下局部坐标对应 world_rect 分别为 (90, 260)、(90, 200)、(90, 140)。
        // 向下滚 120、向右滚 30 后：
        // visible_child -> (60, 140, 120, 40) 完全在视口 (50, 100, 400, 300) 内
        rects.insert(visible_child, Rect::new(40.0, 160.0, 120.0, 40.0));
        // partial_child -> (60, 80, 120, 40) 部分越出视口顶边 y=100
        rects.insert(partial_child, Rect::new(40.0, 100.0, 120.0, 40.0));
        // offscreen_child -> (60, 20, 120, 40) 完全滚出视口顶边 y=100
        rects.insert(offscreen_child, Rect::new(40.0, 40.0, 120.0, 40.0));
        // portal_id (world_rect=(500, 40)) 与其子节点 (world_rect=(510, 50)) 不受外层 ScrollView 偏移或裁剪影响
        rects.insert(portal_id, Rect::new(450.0, -60.0, 150.0, 80.0));
        rects.insert(portal_child, Rect::new(10.0, 10.0, 100.0, 30.0));
        world.apply_rects(&rects);

        let mut scroll_offsets = FxHashMap::default();
        scroll_offsets.insert(scroll_id, Vec2::new(30.0, 120.0));
        let geo = NodeScreenGeometry::compute(&world, &scroll_offsets);

        let sv = geo.get(scroll_id).expect("scroll viewport entry");
        assert_eq!(sv.screen_rect, Rect::new(50.0, 100.0, 400.0, 300.0));
        assert_eq!(sv.visible_clip, None);
        assert!(!sv.clipped_out);

        let vis = geo.get(visible_child).expect("visible child");
        assert_eq!(vis.screen_rect, Rect::new(60.0, 140.0, 120.0, 40.0));
        assert_eq!(vis.visible_clip, Some(Rect::new(50.0, 100.0, 400.0, 300.0)));
        assert!(!vis.clipped_out);

        let part = geo.get(partial_child).expect("partial child");
        assert_eq!(part.screen_rect, Rect::new(60.0, 80.0, 120.0, 40.0));
        assert_eq!(
            part.visible_clip,
            Some(Rect::new(50.0, 100.0, 400.0, 300.0))
        );
        assert!(!part.clipped_out);

        let off = geo.get(offscreen_child).expect("offscreen child");
        assert_eq!(off.screen_rect, Rect::new(60.0, 20.0, 120.0, 40.0));
        assert!(off.clipped_out);
        assert_eq!(geo.snapshot_clip_rect(offscreen_child), Some(Rect::ZERO));

        let portal = geo.get(portal_id).expect("portal root");
        assert_eq!(portal.accum_scroll, Vec2::ZERO);
        assert_eq!(portal.screen_rect, Rect::new(500.0, 40.0, 150.0, 80.0));
        assert_eq!(portal.visible_clip, None);
        assert!(portal.is_portal);

        let pchild = geo.get(portal_child).expect("portal child");
        assert_eq!(pchild.accum_scroll, Vec2::ZERO);
        assert_eq!(pchild.screen_rect, Rect::new(510.0, 50.0, 100.0, 30.0));
        assert_eq!(pchild.visible_clip, None);
        assert!(pchild.is_portal);
    }

    #[test]
    fn snapshot_and_box_model_use_scrolled_screen_rect_and_clip_rect() {
        let mut world = UiWorld::new();
        let root = world.root();
        if let Some(d) = world.get_mut(root) {
            d.desc = RawNodeDesc::container().size(800.0, 600.0).key(1);
        }
        let mut scroll_desc = RawNodeDesc::container().size(400.0, 300.0).key(10);
        scroll_desc.flags |= NodeFlags::SCROLL_Y.bits();
        let scroll_id = world.insert(root, scroll_desc, loc());

        let mut card_desc = RawNodeDesc::container().size(200.0, 80.0).key(11);
        card_desc.flags |= NodeFlags::INTERACTIVE.bits();
        let card_id = world.insert(scroll_id, card_desc, loc());

        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(scroll_id, Rect::new(20.0, 80.0, 400.0, 300.0));
        rects.insert(card_id, Rect::new(10.0, 200.0, 200.0, 80.0));
        world.apply_rects(&rects);

        let mut scroll_offsets = FxHashMap::default();
        scroll_offsets.insert(scroll_id, Vec2::new(0.0, 150.0));
        let geo = NodeScreenGeometry::compute(&world, &scroll_offsets);

        let mut collector = SceneCollector::new(1);
        collector.reset(1);
        let theme_set = ThemeSet::default_set();
        let theme_lut = ThemeLut::from_palette(theme_set.palette(ThemeKind::Dark));
        let perf = PerformanceSnapshot::default();
        let layout_stats = LayoutStats::default();
        let i18n = I18nBundle::new("en-US");

        let mut inspector = Inspector::new();
        inspector.set_enabled(true);
        inspector.devtools_mut().selected_key = Some(11);

        let snap = inspector.build_snapshot_with_tree(
            &world,
            &collector.semantics,
            &collector,
            &theme_lut,
            &perf,
            None,
            &layout_stats,
            Vec2::new(800.0, 600.0),
            &i18n,
            &geo,
            true,
        );

        let expected_rect = Rect::new(30.0, 130.0, 200.0, 80.0);
        let expected_clip = Some(Rect::new(20.0, 80.0, 400.0, 300.0));
        let node = snap.nodes.iter().find(|n| n.key == 11).expect("card node");
        assert_eq!(node.world_rect, expected_rect);
        assert_eq!(node.clip_rect, expected_clip);

        let sel = snap.selected.as_ref().expect("selected card detail");
        assert_eq!(sel.box_model.border_rect, expected_rect);
        assert_eq!(sel.clip_rect, expected_clip);

        let a11y_v = snap
            .violations
            .iter()
            .find(|v| v.node_key == 11)
            .expect("missing a11y violation for interactive card");
        assert_eq!(a11y_v.rect, expected_rect);
    }

    #[test]
    fn scrollview_hit_region_penetrates_to_deepest_visible_child_and_skips_clipped_or_hidden() {
        let mut world = UiWorld::new();
        let root = world.root();
        if let Some(d) = world.get_mut(root) {
            d.desc = RawNodeDesc::container().size(800.0, 600.0).key(1);
        }
        let mut scroll_desc = RawNodeDesc::container().size(400.0, 300.0).key(10);
        scroll_desc.flags |= NodeFlags::SCROLL_Y.bits();
        let scroll_id = world.insert(root, scroll_desc, loc());

        // 普通无热区容器卡片（key 11）与内部交互按钮（key 12）
        let card_id = world.insert(
            scroll_id,
            RawNodeDesc::container().size(200.0, 100.0).key(11),
            loc(),
        );
        let mut btn_desc = RawNodeDesc::container().size(80.0, 30.0).key(12);
        btn_desc.flags |= NodeFlags::INTERACTIVE.bits();
        let btn_id = world.insert(card_id, btn_desc, loc());

        // 覆盖在卡片上的隐藏容器（绝不可被拾取）
        let mut hidden_desc = RawNodeDesc::container().size(200.0, 100.0).key(13);
        hidden_desc.flags |= NodeFlags::HIDDEN.bits();
        let hidden_id = world.insert(card_id, hidden_desc, loc());

        // 已完全滚出视口的卡片（未滚动 y=140，滚 100 后 y=40，在视口 y=100 上方）
        let offscreen_id = world.insert(
            scroll_id,
            RawNodeDesc::container().size(200.0, 50.0).key(14),
            loc(),
        );

        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(scroll_id, Rect::new(20.0, 100.0, 400.0, 300.0));
        rects.insert(card_id, Rect::new(20.0, 160.0, 200.0, 100.0));
        rects.insert(btn_id, Rect::new(10.0, 10.0, 80.0, 30.0));
        rects.insert(hidden_id, Rect::new(0.0, 0.0, 200.0, 100.0));
        rects.insert(offscreen_id, Rect::new(20.0, 40.0, 200.0, 50.0));
        world.apply_rects(&rects);

        let mut scroll_offsets = FxHashMap::default();
        scroll_offsets.insert(scroll_id, Vec2::new(0.0, 100.0));
        let geo = NodeScreenGeometry::compute(&world, &scroll_offsets);

        // ScrollView 视口热区 (z=80) + 内部按钮热区（已滚至 y=170，z=700）
        let regions = vec![
            HitRegion::new(
                10,
                unbound_input::HitLayer::Canvas,
                80,
                Rect::new(20.0, 100.0, 400.0, 300.0),
            ),
            HitRegion::new(
                12,
                unbound_input::HitLayer::Canvas,
                700,
                Rect::new(50.0, 170.0, 80.0, 30.0),
            ),
        ];

        let mut inspector = Inspector::new();
        inspector.set_enabled(true);

        // 1. 鼠标落在普通卡片区域（避开按钮）：必须穿透 ScrollView 视口热区命中 card_id (11)，跳过 hidden_id (13)。
        let card_point = Vec2::new(180.0, 220.0);
        assert!(inspector.update_for_page_pick(&world, &regions, card_point, Vec2::ZERO, &geo));
        assert_eq!(inspector.picked().map(|p| p.key), Some(11));
        assert_eq!(
            inspector.pick_page_node_key(&world, &regions, card_point, Vec2::ZERO, &geo),
            Some(11)
        );

        // 2. 鼠标落在内部按钮上：更高 z 的按钮热区直接胜出，命中 btn_id (12)。
        let btn_point = Vec2::new(70.0, 180.0);
        assert_eq!(
            inspector.pick_page_node_key(&world, &regions, btn_point, Vec2::ZERO, &geo),
            Some(12)
        );

        // 3. 鼠标落在已滚出视口的卡片屏幕位置 (100, 60)：不在 ScrollView 视口内，绝不命中 offscreen_id (14)。
        let offscreen_point = Vec2::new(100.0, 60.0);
        assert_eq!(
            inspector.pick_page_node_key(&world, &regions, offscreen_point, Vec2::ZERO, &geo),
            Some(1)
        );
    }

    #[test]
    fn left_dock_host_offset_aligns_window_regions_and_host_world_picking() {
        let mut world = UiWorld::new();
        let root = world.root();
        if let Some(d) = world.get_mut(root) {
            d.desc = RawNodeDesc::container().size(600.0, 600.0).key(1);
        }
        let card = world.insert(
            root,
            RawNodeDesc::container().size(120.0, 60.0).key(50),
            loc(),
        );
        let btn = world.insert(
            root,
            RawNodeDesc::container().size(100.0, 40.0).key(51),
            loc(),
        );
        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 600.0, 600.0));
        // 宿主局部坐标
        rects.insert(card, Rect::new(40.0, 100.0, 120.0, 60.0));
        rects.insert(btn, Rect::new(220.0, 100.0, 100.0, 40.0));
        world.apply_rects(&rects);

        let host_offset = Vec2::new(360.0, 0.0);
        let geo = NodeScreenGeometry::compute(&world, &FxHashMap::default());
        // regions 处于全窗口坐标系（已加 +host_offset）
        let regions = vec![HitRegion::new(
            51,
            unbound_input::HitLayer::Canvas,
            10,
            Rect::new(220.0 + host_offset.x, 100.0, 100.0, 40.0),
        )];

        let mut inspector = Inspector::new();
        inspector.set_enabled(true);

        // 点击全窗口坐标 (420, 120) -> 对应宿主局部 (60, 120) -> 命中无热区 card (50)
        let card_win_pos = Vec2::new(420.0, 120.0);
        assert!(inspector.update_for_page_pick(&world, &regions, card_win_pos, host_offset, &geo));
        assert_eq!(inspector.picked().map(|p| p.key), Some(50));
        assert_eq!(
            inspector.pick_page_node_key(&world, &regions, card_win_pos, host_offset, &geo),
            Some(50)
        );

        // 点击全窗口坐标 (600, 120) -> 命中全窗口坐标热区 btn (51)
        let btn_win_pos = Vec2::new(600.0, 120.0);
        assert!(inspector.update_for_page_pick(&world, &regions, btn_win_pos, host_offset, &geo));
        assert_eq!(inspector.picked().map(|p| p.key), Some(51));
        assert_eq!(
            inspector.pick_page_node_key(&world, &regions, btn_win_pos, host_offset, &geo),
            Some(51)
        );
    }

    #[test]
    fn pick_page_node_key_honors_layer_and_z_ordering_via_pick_stack() {
        let mut world = UiWorld::new();
        let root = world.root();
        if let Some(d) = world.get_mut(root) {
            d.desc = RawNodeDesc::container().size(800.0, 600.0).key(1);
        }
        let high_z = world.insert(
            root,
            RawNodeDesc::container().size(120.0, 40.0).key(70),
            loc(),
        );
        let low_z = world.insert(
            root,
            RawNodeDesc::container().size(120.0, 40.0).key(71),
            loc(),
        );
        let mut rects = FxHashMap::default();
        rects.insert(root, Rect::new(0.0, 0.0, 800.0, 600.0));
        rects.insert(high_z, Rect::new(100.0, 100.0, 120.0, 40.0));
        rects.insert(low_z, Rect::new(100.0, 100.0, 120.0, 40.0));
        world.apply_rects(&rects);

        // 即使低 z 热区排在数组更后面，pick_stack 仍必须按 (layer, z) 降序让高 z / 高 layer 胜出。
        let regions = vec![
            HitRegion::new(
                70,
                unbound_input::HitLayer::TransientPopup,
                50,
                Rect::new(100.0, 100.0, 120.0, 40.0),
            ),
            HitRegion::new(
                71,
                unbound_input::HitLayer::Canvas,
                10,
                Rect::new(100.0, 100.0, 120.0, 40.0),
            ),
        ];
        let geo = NodeScreenGeometry::compute(&world, &FxHashMap::default());
        let inspector = Inspector::new();
        assert_eq!(
            inspector.pick_page_node_key(
                &world,
                &regions,
                Vec2::new(120.0, 120.0),
                Vec2::ZERO,
                &geo
            ),
            Some(70)
        );
    }

    #[test]
    fn inspector_z_stays_within_top_most_zband_and_uses_surface_chrome_overlay() {
        assert_eq!(INSPECTOR_Z, LayerTier::TOP_MOST_MAX);
        assert_eq!(LayerTier::classify(INSPECTOR_Z), LayerTier::TopMost);
        assert_eq!(
            LayerTier::classify(INSPECTOR_PANEL_Z_BASE),
            LayerTier::TopMost
        );
        const {
            assert!(INSPECTOR_Z < u16::MAX);
        }

        let mut inspector = Inspector::new();
        inspector.set_enabled(true);
        let viewport = Vec2::new(800.0, 600.0);

        let acrylic_scene = inspector.emit_with_surface_context(
            viewport,
            SurfaceContext {
                theme: ThemeKind::Dark,
                style: unbound_theme::SurfaceStyle::Acrylic,
                system_transparency_enabled: true,
                corner: unbound_theme::CornerContext::default(),
                supports_backdrop: true,
            },
        );
        let flat_scene = inspector.emit_with_surface_context(
            viewport,
            SurfaceContext {
                theme: ThemeKind::Dark,
                style: unbound_theme::SurfaceStyle::Flat,
                system_transparency_enabled: true,
                corner: unbound_theme::CornerContext::default(),
                supports_backdrop: true,
            },
        );

        assert!(!acrylic_scene.is_empty());
        assert!(
            acrylic_scene
                .primitives
                .iter()
                .all(|p| (INSPECTOR_PANEL_Z_BASE..=INSPECTOR_Z).contains(&p.depth_u16())),
            "all inspector primitives must remain within LayerTier::TopMost"
        );
        // `SurfaceChrome::overlay` 在 Flat 风格下自动归零阴影，在 Acrylic 无背板通道降级 Solid 后仍保留 Island 海拔阴影与不透明底。
        assert_ne!(acrylic_scene.primitives[0].shadow_blur, 0);
        assert_eq!(acrylic_scene.primitives[0].opacity(), 1.0);
        assert_eq!(flat_scene.primitives[0].shadow_blur, 0);
    }

    #[test]
    fn inspector_floating_chrome_coexists_with_host_tooltips_and_escape_stack() {
        use crate::overlay_manager::{OverlayEscapeResult, OverlayManager};
        use unbound_input::{FocusConfig, FocusManager, FocusTree};
        use unbound_widgets::overlay::OverlayKind;

        let mut inspector = Inspector::new();
        let viewport = Vec2::new(1000.0, 640.0);
        assert!(inspector.overlay_entry(viewport).is_none());
        assert!(inspector.floating_surface_desc(viewport).is_none());

        inspector.set_enabled(true);
        let entry = inspector
            .overlay_entry(viewport)
            .expect("enabled inspector must produce a FloatingChrome entry");
        assert_eq!(entry.node, INSPECTOR_OVERLAY_KEY);
        assert_eq!(entry.kind, OverlayKind::FloatingChrome);

        let desc = inspector
            .floating_surface_desc(viewport)
            .expect("enabled inspector must produce a FloatingSurfaceDesc");
        assert_eq!(desc.z_band, LayerTier::TopMost);
        assert_eq!(desc.effective_z_base(), LayerTier::TOP_MOST_BASE);

        let mut overlays = OverlayManager::new();
        let mut focus = FocusManager::new(FocusConfig::default());
        let tree = FocusTree::new();

        overlays.open_declared_with_escape(entry, false, &mut focus);
        assert!(overlays.has_non_blocking_floating_chrome());
        assert!(overlays.is_non_blocking_overlay(INSPECTOR_OVERLAY_KEY));
        assert!(!overlays.has_blocking_overlay());
        assert!(!overlays.has_tooltip_blocking_overlay(Some(42), |_, _| false));
        assert_eq!(
            overlays.handle_escape_outcome(&mut focus, &tree),
            OverlayEscapeResult::PassThrough
        );
        assert!(overlays.stack().contains(INSPECTOR_OVERLAY_KEY));

        // 在 Inspector 之上打开前景菜单：按 Esc 仅退栈前景菜单，非阻断 Inspector 保持打开。
        const FOREGROUND_MENU_KEY: u64 = 99_001;
        overlays.open(
            OverlayEntry::menu(FOREGROUND_MENU_KEY, 42, Rect::new(40.0, 40.0, 180.0, 120.0)),
            &mut focus,
        );
        assert_eq!(
            overlays.handle_escape(&mut focus, &tree),
            Some(FOREGROUND_MENU_KEY)
        );
        assert!(!overlays.stack().contains(FOREGROUND_MENU_KEY));
        assert!(overlays.stack().contains(INSPECTOR_OVERLAY_KEY));
        assert!(!overlays.has_tooltip_blocking_overlay(Some(42), |_, _| false));
    }

    #[test]
    fn resolve_display_name_probes_missing_i18n_key_without_triggering_strict_guard() {
        let _policy_lock = crate::i18n::test_support::MissingKeyPolicyGuardLock::acquire();
        let _strict = unbound_i18n::StrictMissingKeyGuard::enter();
        let before = unbound_i18n::missing_key_count();

        let i18n = I18nBundle::new("en-US");
        let meta = NodeDebugMeta {
            i18n_key: Some(std::borrow::Cow::Borrowed("inspector.missing.key")),
            display_name: Some(std::borrow::Cow::Borrowed("Fallback Display Name")),
            ..NodeDebugMeta::default()
        };

        let resolved = resolve_display_name(Some(&meta), None, Some("Raw Text"), &i18n);
        assert_eq!(resolved.as_deref(), Some("Fallback Display Name"));
        assert_eq!(unbound_i18n::missing_key_count(), before);

        let mut populated = I18nBundle::new("en-US");
        populated.register_locale("en-US", &[("inspector.known.key", "Resolved Label")]);
        let known_meta = NodeDebugMeta {
            i18n_key: Some(std::borrow::Cow::Borrowed("inspector.known.key")),
            display_name: Some(std::borrow::Cow::Borrowed("Fallback Display Name")),
            ..NodeDebugMeta::default()
        };
        assert_eq!(
            resolve_display_name(Some(&known_meta), None, None, &populated).as_deref(),
            Some("Resolved Label")
        );
        assert_eq!(unbound_i18n::missing_key_count(), before);
    }
}
