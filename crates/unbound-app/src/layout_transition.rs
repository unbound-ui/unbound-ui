//! 运行时声明式 FLIP 集合布局过渡引擎、原生 Overlay-aware FLIP 通道与只读 Ghost 退场快照管理。
//!
//! 与 [`unbound_anim::LayoutTransitionState`] 分层协作：
//! - 声明式边界：[`crate::ViewBuilder::list`] / [`crate::ViewBuilder::list_with_config`]、
//!   [`crate::ViewBuilder::virtual_list`] / [`crate::ViewBuilder::virtual_list_fixed`] /
//!   [`crate::ViewBuilder::virtual_list_fixed_with`]、底层 [`crate::ViewBuilder::layout_transition_scope`] /
//!   [`crate::ViewBuilder::layout_transition_item`] 及 [`LayoutTransitionConfig`]；
//! - 原生 Overlay-aware FLIP 通道：支持多波 `WidgetOutput::overlays` 按 `overlay_key` 与真实 `viewport_rect`
//!   统一归组，在祖先容器存在变换且浮层表面重置 `transform_idx = 0` 时正确合成 `overlay_motion` 与单行 FLIP 变换，
//!   并在 Ghost 捕获与重放时严格保留浮层列表 `clip_rect` 裁切边界；
//! - 内置控件直连：[`unbound_widgets::UiWidget::layout_transition_snapshot`]、`emit_tree_view`、
//!   `emit_command_palette` 与 `emit_column_header_bar` 共用同一运行时实例与抑制门控；
//! - 采样与注入：在 `layout_pending` 完成 Taffy 布局求解之后、图元发射之前，
//!   自动扣除所属 `ScrollScope` / `VirtualViewport` 滚动偏移得到容器局部坐标，
//!   完成 `First / Last / Invert` 采样并在发射期向 `SceneCollector` 注入 `GpuTransform` + `Opacity`
//!   （自动复用 ADR-0057 变换感知裁剪）；
//! - 只读 Ghost 退场：仅在 `enable_exit == true` 且未禁用/未抑制时为条目复用缓冲区记录只读图元快照，
//!   条目消失且非抑制态时在作用域尾以纯视觉图元重放（零 `UiWorld` 节点残留、零命中测试污染、
//!   零 `WidgetStateStore` 滞留），播完即刻按基线在场键精准释放；
//! - 零重排与停表：后续过渡帧严格走 CPU Tier 1 ZeroLayout（仅 `DirtyFlags::PAINT`），
//!   100% 兼容 `ViewBuilder::memo`，收敛后严格停表并交回静止 `DirtyFlags::NONE`（ADR-0107）。

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_abi::{Dim, NodeFlags, RawNodeDesc};
use unbound_anim::{
    LayoutItemSnapshot, LayoutItemTransform, LayoutTransitionAxis, LayoutTransitionKind,
    LayoutTransitionOptions, LayoutTransitionState, LayoutTransitionStepResult, MotionPolicy,
    PopupSlideSample,
};
use unbound_gpu::CLIP_NONE;
use unbound_gpu::GpuTransform;
use unbound_gpu::data::{GpuClipNode, GpuPrimitiveInstance};
use unbound_math::{Affine2, Rect, Vec2};
use unbound_widgets::layout_transition::{
    LayoutTransitionSuppressionGate, ReorderSuppressionSignal, SuppressionEvalInput,
    WidgetLayoutTransitionSnapshot,
};
use unbound_widgets::{SceneCollector, WidgetOutput};

/// 声明式统一列表原语（[`crate::ViewBuilder::list`] / [`crate::ViewBuilder::list_with_config`]）的容器排布模式。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ListLayout {
    /// 纵向堆叠列表（`column`，默认占满父容器宽度）。
    Vertical {
        /// 相邻条目间距（dp）。
        gap: f32,
    },
    /// 横向排布列表（`row`，自动将默认 FLIP 主轴设为 `LayoutTransitionAxis::Horizontal`）。
    Horizontal {
        /// 相邻条目间距（dp）。
        gap: f32,
    },
    /// 自动换行流式列表（`row` + `NodeFlags::WRAP`，默认占满父容器宽度）。
    Flow {
        /// 行间纵向间距（dp）。
        row_gap: f32,
        /// 列间横向间距（dp）。
        column_gap: f32,
    },
}

impl Default for ListLayout {
    fn default() -> Self {
        Self::Vertical { gap: 0.0 }
    }
}

impl ListLayout {
    /// 构造纵向堆叠列表排布。
    #[must_use]
    pub const fn vertical(gap: f32) -> Self {
        Self::Vertical { gap }
    }

    /// 构造横向排布列表。
    #[must_use]
    pub const fn horizontal(gap: f32) -> Self {
        Self::Horizontal { gap }
    }

    /// 构造等间距自动换行流式列表排布。
    #[must_use]
    pub const fn flow(gap: f32) -> Self {
        Self::Flow {
            row_gap: gap,
            column_gap: gap,
        }
    }

    /// 构造独立行列间距的自动换行流式列表排布。
    #[must_use]
    pub const fn flow_xy(row_gap: f32, column_gap: f32) -> Self {
        Self::Flow {
            row_gap,
            column_gap,
        }
    }

    /// 将当前排布模式应用至既有容器描述符。
    #[must_use]
    pub fn apply_to_desc(self, mut desc: RawNodeDesc) -> RawNodeDesc {
        match self {
            Self::Vertical { gap } => {
                desc = desc.column().gap(gap);
            }
            Self::Horizontal { gap } => {
                desc = desc.row().gap(gap);
            }
            Self::Flow {
                row_gap,
                column_gap,
            } => {
                desc = desc.row().flags(NodeFlags::WRAP);
                desc.gap_row = row_gap;
                desc.gap_column = column_gap;
            }
        }
        desc
    }
}

/// 声明式统一列表原语 [`crate::ViewBuilder::list_with_config`] 的布局与容器配置。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListConfig {
    /// 列表排布模式（纵向、横向或自动换行流式）。
    pub layout: ListLayout,
    /// 可选的外层列表容器描述符覆写；为 `None` 时按 `layout` 推导默认容器描述符。
    pub container_desc: Option<RawNodeDesc>,
    /// 可选的单项包裹容器描述符覆写；为 `None` 时按 `layout` 推导默认单项描述符。
    pub item_desc: Option<RawNodeDesc>,
}

impl ListConfig {
    /// 构造默认纵向列表配置（`gap = 0.0`）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 构造纵向堆叠列表配置。
    #[must_use]
    pub fn vertical(gap: f32) -> Self {
        Self {
            layout: ListLayout::vertical(gap),
            container_desc: None,
            item_desc: None,
        }
    }

    /// 构造横向排布列表配置。
    #[must_use]
    pub fn horizontal(gap: f32) -> Self {
        Self {
            layout: ListLayout::horizontal(gap),
            container_desc: None,
            item_desc: None,
        }
    }

    /// 构造等间距自动换行流式列表配置。
    #[must_use]
    pub fn flow(gap: f32) -> Self {
        Self {
            layout: ListLayout::flow(gap),
            container_desc: None,
            item_desc: None,
        }
    }

    /// 构造独立行列间距的自动换行流式列表配置。
    #[must_use]
    pub fn flow_xy(row_gap: f32, column_gap: f32) -> Self {
        Self {
            layout: ListLayout::flow_xy(row_gap, column_gap),
            container_desc: None,
            item_desc: None,
        }
    }

    /// 覆写外层列表容器布局描述符（仍会自动应用 `layout` 方向/换行/间距约束）。
    #[must_use]
    pub fn with_container_desc(mut self, desc: RawNodeDesc) -> Self {
        self.container_desc = Some(desc);
        self
    }

    /// 覆写单项包裹容器布局描述符。
    #[must_use]
    pub fn with_item_desc(mut self, desc: RawNodeDesc) -> Self {
        self.item_desc = Some(desc);
        self
    }

    /// 推导最终生效的外层列表容器描述符。
    #[must_use]
    pub(crate) fn resolve_container_desc(&self) -> RawNodeDesc {
        if let Some(desc) = self.container_desc {
            return self.layout.apply_to_desc(desc);
        }
        let mut base = match self.layout {
            ListLayout::Vertical { .. } | ListLayout::Flow { .. } => {
                RawNodeDesc::container().width(Dim::percent(100.0))
            }
            ListLayout::Horizontal { .. } => RawNodeDesc::container(),
        };
        base.flex_shrink = 0.0;
        self.layout.apply_to_desc(base)
    }

    /// 推导最终生效的单项包裹容器描述符。
    #[must_use]
    pub(crate) fn resolve_item_desc(&self) -> RawNodeDesc {
        if let Some(desc) = self.item_desc {
            return desc;
        }
        let mut base = match self.layout {
            ListLayout::Vertical { .. } => {
                RawNodeDesc::container().column().width(Dim::percent(100.0))
            }
            ListLayout::Horizontal { .. } | ListLayout::Flow { .. } => RawNodeDesc::container(),
        };
        base.flex_shrink = 0.0;
        base
    }
}

/// 声明式布局过渡作用域配置（用于 [`crate::ViewBuilder::layout_transition_scope`] 与 [`crate::ViewBuilder::list`]）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayoutTransitionConfig {
    /// 确定性数据集世代号；变更时（如切换目录、翻页、视图模式整体切换）自动 0ms 瞬切同步基线。
    pub dataset_epoch: u64,
    /// 显式抑制标志；为 `true` 时（如手动拖拽排序、框选冻结、侧栏推挤、异步尺寸回填）0ms 瞬切同步基线并中止活跃过渡。
    pub suppressed: bool,
    /// 底层 FLIP 状态机参数（主轴、96 项预算、`<= 30ms` 错峰、进退场开关等）。
    pub options: LayoutTransitionOptions,
    /// 可选的显式容器局部视口矩形（供虚拟化容器指定可见区）；为 `None` 时自动从外层滚动裁剪区或作用域矩形推导。
    pub viewport_local_rect: Option<Rect>,
    /// 可选的显式逻辑滚动偏移（供未使用 `ScrollScope` 的自管虚拟滚动容器传入，单位 dp）；
    /// 为 `None` 时自动读取外层 `ScrollScope` 偏移。
    pub scroll_offset_override: Option<Vec2>,
}

impl Default for LayoutTransitionConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutTransitionConfig {
    /// 构造默认布局过渡配置（`dataset_epoch = 0`、`suppressed = false`、纵向主轴、96 项上限、零错峰）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            dataset_epoch: 0,
            suppressed: false,
            options: LayoutTransitionOptions {
                axis: LayoutTransitionAxis::Vertical,
                max_animated_items: unbound_anim::MAX_ANIMATED_ITEMS,
                stagger_step_secs: 0.0,
                max_stagger_secs: 0.0,
                offscreen_slide_dp: unbound_anim::OFFSCREEN_SLIDE_DISTANCE_DP,
                enable_enter: true,
                enable_exit: true,
                enable_size_interpolation: false,
            },
            viewport_local_rect: None,
            scroll_offset_override: None,
        }
    }

    /// 设置数据集世代号（变更时自动 0ms 瞬切同步基线）。
    #[must_use]
    pub const fn with_dataset_epoch(mut self, dataset_epoch: u64) -> Self {
        self.dataset_epoch = dataset_epoch;
        self
    }

    /// 设置显式抑制开关（`true` 时 0ms 瞬切同步基线）。
    #[must_use]
    pub const fn with_suppressed(mut self, suppressed: bool) -> Self {
        self.suppressed = suppressed;
        self
    }

    /// 根据祖先过渡作用域（`ParentTransitionActive`）自动并入抑制标志，不影响 `reduced_motion` 或拖拽抢占。
    #[must_use]
    pub const fn with_parent_transition_active(mut self, active: bool) -> Self {
        if active {
            self.suppressed = true;
        }
        self
    }

    /// 设置布局主轴方向（决定视口外滑入 `±28dp` 方向）。
    #[must_use]
    pub const fn with_axis(mut self, axis: LayoutTransitionAxis) -> Self {
        self.options.axis = axis;
        self
    }

    /// 设置单容器最大并发过渡条目数（硬钳制 `<= 96`）。
    #[must_use]
    pub const fn with_max_animated_items(mut self, max_animated_items: usize) -> Self {
        self.options.max_animated_items = max_animated_items;
        self
    }

    /// 配置批量错峰参数（总延迟硬钳制 `<= 30ms`）。
    #[must_use]
    pub const fn with_stagger(mut self, step_secs: f32, max_secs: f32) -> Self {
        self.options.stagger_step_secs = step_secs;
        self.options.max_stagger_secs = max_secs;
        self
    }

    /// 配置是否启用入场与退场 Ghost 过渡。
    #[must_use]
    pub const fn with_enter_exit(mut self, enable_enter: bool, enable_exit: bool) -> Self {
        self.options.enable_enter = enable_enter;
        self.options.enable_exit = enable_exit;
        self
    }

    /// 配置是否启用非等比尺寸插值。
    #[must_use]
    pub const fn with_size_interpolation(mut self, enabled: bool) -> Self {
        self.options.enable_size_interpolation = enabled;
        self
    }

    /// 配置视口外滑入距离（dp，默认 `28.0`）。
    #[must_use]
    pub const fn with_offscreen_slide_dp(mut self, dp: f32) -> Self {
        self.options.offscreen_slide_dp = dp;
        self
    }

    /// 显式指定容器局部视口矩形。
    #[must_use]
    pub const fn with_viewport_local_rect(mut self, rect: Rect) -> Self {
        self.viewport_local_rect = Some(rect);
        self
    }

    /// 显式传入容器滚动偏移（用于自管虚拟滚动容器扣除偏移并在滚动帧自动抑制）。
    #[must_use]
    pub const fn with_scroll_offset(mut self, offset: Vec2) -> Self {
        self.scroll_offset_override = Some(offset);
        self
    }
}

/// 浮层 FLIP 通道单波图元录制元数据（用于按 `overlay_key` 统一归组多波 `WidgetOutput::overlays`）。
#[derive(Copy, Clone, Debug)]
pub struct OverlayFlipWave {
    /// 浮层表面稳定键（与 `OverlaySurface::key` 对齐）。
    pub overlay_key: u64,
    /// 本波浮层图元在 `SceneCollector::primitives` 中的起始下标（含）。
    pub prims_start: usize,
    /// 本波浮层图元在 `SceneCollector::primitives` 中的结束下标（不含）。
    pub prims_end: usize,
    /// 本波浮层在未叠加祖先变换前的表面边界矩形（用于复现 `push_overlay_surface` 锚点投影位移）。
    pub overlay_bounds: Rect,
    /// 本波浮层绑定的 `overlay_motion` 滑出入场采样（若本帧处于入场过渡中）。
    pub slide_sample: Option<PopupSlideSample>,
}

/// 浮层列表 FLIP 通道配置（封装数据集世代号、显式抑制开关与显式裁切边界）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct OverlayFlipOptions {
    /// 确定性数据集世代号（切换面包屑分段或下拉模式时变更以执行 0ms 瞬切）。
    pub dataset_epoch: u64,
    /// 显式抑制开关（为 `true` 时 0ms 瞬切同步基线并清空退场 Ghost）。
    pub suppressed: bool,
    /// 可选的浮层列表内容裁切矩形（未变换坐标）；为 `None` 时默认使用 `snapshot.viewport_rect`。
    pub clip_rect: Option<Rect>,
}

impl OverlayFlipOptions {
    /// 构造默认浮层 FLIP 配置。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            dataset_epoch: 0,
            suppressed: false,
            clip_rect: None,
        }
    }

    /// 设置数据集世代号（变更时 0ms 瞬切同步基线）。
    #[must_use]
    pub const fn with_dataset_epoch(mut self, dataset_epoch: u64) -> Self {
        self.dataset_epoch = dataset_epoch;
        self
    }

    /// 设置显式抑制开关（`true` 时 0ms 瞬切同步基线）。
    #[must_use]
    pub const fn with_suppressed(mut self, suppressed: bool) -> Self {
        self.suppressed = suppressed;
        self
    }

    /// 设置浮层列表内容裁切边界（用于 Ghost 与条目严格不溢出弹窗底板）。
    #[must_use]
    pub const fn with_clip_rect(mut self, clip_rect: Rect) -> Self {
        self.clip_rect = Some(clip_rect);
        self
    }
}

/// 单个条目的只读纯视觉 Ghost 图元快照（零 `UiWorld` 节点、零 `HitRegion`、零 `WidgetStateStore`）。
#[derive(Clone, Debug, Default)]
struct GhostPrimitiveSnapshot {
    primitives: Vec<GpuPrimitiveInstance>,
    canvas_primitives: Vec<GpuPrimitiveInstance>,
    captured_scope_origin: Vec2,
    captured_world_rect: Rect,
}

/// 单个 `scope_key` 的运行时过渡状态与 Ghost 快照缓存。
#[derive(Clone, Debug, Default)]
struct ScopeRuntimeState {
    state: LayoutTransitionState,
    gate: LayoutTransitionSuppressionGate,
    capture_ghosts_this_frame: bool,
    ghosts: FxHashMap<u64, GhostPrimitiveSnapshot>,
}

/// 窗口级 FLIP 布局过渡运行时管理器（挂载于 [`crate::AppRuntime`]）。
#[derive(Clone, Debug, Default)]
pub(crate) struct LayoutTransitionRuntime {
    scopes: FxHashMap<u64, ScopeRuntimeState>,
    seen_scopes_scratch: FxHashSet<u64>,
    widget_capture_scratch: Vec<GpuPrimitiveInstance>,
    overlay_waves: FxHashMap<u64, Vec<OverlayFlipWave>>,
}

/// 在 `SceneCollector::transforms` 中直接分配屏幕空间变换槽位（不叠加祖先变换栈，供浮层图元使用）。
fn alloc_screen_space_transform(transforms: &mut Vec<GpuTransform>, affine: Affine2) -> u32 {
    if transforms.is_empty() {
        transforms.push(GpuTransform::IDENTITY);
    }
    let idx = u32::try_from(transforms.len()).unwrap_or(unbound_gpu::data::TRANSFORM_INDEX_MASK);
    transforms.push(GpuTransform::from_affine(affine));
    idx
}

/// 复现 `SceneCollector::push_overlay_surface` 对祖先变换的屏幕空间锚点平移投影（不含缩放扭曲）。
fn compute_overlay_ancestor_delta(collector: &SceneCollector, overlay_bounds: Rect) -> Vec2 {
    if collector.active_transform_index() != 0 {
        let affine = collector.active_transform();
        let origin_box = Rect::new(overlay_bounds.origin.x, overlay_bounds.origin.y, 0.0, 0.0);
        let projected = affine.transform_rect_bounds(&origin_box).origin;
        Vec2::new(
            projected.x - overlay_bounds.origin.x,
            projected.y - overlay_bounds.origin.y,
        )
    } else {
        Vec2::ZERO
    }
}

/// 判断单个 GPU 图元中心点是否落在目标矩形内（含 0.5dp 容差）。
fn prim_in_rect(p: &GpuPrimitiveInstance, r: Rect) -> bool {
    let cx = (p.chunk_id[0] as f32) * 4096.0 + p.local_pos[0] + p.size[0] * 0.5;
    let cy = (p.chunk_id[1] as f32) * 4096.0 + p.local_pos[1] + p.size[1] * 0.5;
    cx >= r.origin.x - 0.5
        && cx <= r.max().x + 0.5
        && cy >= r.origin.y - 0.5
        && cy <= r.max().y + 0.5
}

impl LayoutTransitionRuntime {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 返回当前任意作用域是否存在活跃过渡或退场 Ghost。
    #[must_use]
    pub(crate) fn has_active_animations(&self) -> bool {
        self.scopes.values().any(|s| s.state.is_animating())
    }

    /// 返回指定作用域当前活跃重排/入场条目数。
    #[must_use]
    pub(crate) fn active_item_count(&self, scope_key: u64) -> usize {
        self.scopes
            .get(&scope_key)
            .map_or(0, |s| s.state.active_item_count())
    }

    /// 返回指定作用域当前活跃退场 Ghost 条目数。
    #[must_use]
    pub(crate) fn active_ghost_count(&self, scope_key: u64) -> usize {
        self.scopes
            .get(&scope_key)
            .map_or(0, |s| s.state.exiting_item_count())
    }

    /// 返回指定作用域本帧是否需要采集只读 Ghost 图元快照（供热路径短路）。
    #[must_use]
    pub(crate) fn should_capture_ghosts(&self, scope_key: u64) -> bool {
        self.scopes
            .get(&scope_key)
            .is_some_and(|s| s.capture_ghosts_this_frame)
    }

    /// 查询指定 `(scope_key, item_key)` 的当前帧 FLIP 视觉变换与不透明度。
    #[must_use]
    pub(crate) fn item_transform(
        &self,
        scope_key: u64,
        item_key: u64,
    ) -> Option<LayoutItemTransform> {
        self.scopes
            .get(&scope_key)
            .and_then(|s| s.state.item_transform(item_key))
    }

    /// 查询指定 `(scope_key, item_key)` 的当前过渡类型。
    #[must_use]
    pub(crate) fn item_transition_kind(
        &self,
        scope_key: u64,
        item_key: u64,
    ) -> Option<LayoutTransitionKind> {
        self.scopes
            .get(&scope_key)
            .and_then(|s| s.state.item_transition_kind(item_key))
    }

    /// 立即清空指定作用域的活跃补间与 Ghost 快照（用于浮层关闭即时清场，杜绝重开残影）。
    pub(crate) fn clear_scope(&mut self, scope_key: u64) {
        self.scopes.remove(&scope_key);
        self.seen_scopes_scratch.remove(&scope_key);
    }

    /// 在每帧 `advance(dt)` 推进全部活跃作用域，并在退场播完时按基线在场键精准裁剪 Ghost 快照。
    pub(crate) fn step(
        &mut self,
        dt_secs: f32,
        policy: MotionPolicy,
    ) -> LayoutTransitionStepResult {
        let mut any_active = false;
        let mut any_converged = false;
        let mut any_changed = false;

        for scope in self.scopes.values_mut() {
            let exiting_before = scope.state.exiting_item_count();
            let res = scope.state.step(dt_secs, policy);
            any_active |= res.active;
            any_converged |= res.converged_this_frame;
            any_changed |= res.any_changed;
            if exiting_before > 0 && scope.state.exiting_item_count() < exiting_before {
                // 退场 Ghost 播完时立即按基线在场键（与仍在退场键）精准释放已播完快照，
                // 既不误清静止在场项快照，也不滞留已完成退场的 Ghost。
                scope.ghosts.retain(|&k, _| {
                    scope.state.contains_baseline_key(k) || scope.state.is_exiting_key(k)
                });
            }
        }

        LayoutTransitionStepResult {
            active: any_active,
            converged_this_frame: !any_active && any_converged,
            any_changed,
        }
    }

    /// 开始本帧作用域对账（清空已见作用域集合与浮层多波录制表）。
    pub(crate) fn begin_reconcile_frame(&mut self) {
        self.seen_scopes_scratch.clear();
        self.overlay_waves.clear();
    }

    /// 从即将推入 `SceneCollector` 的 `WidgetOutput` 中按 `overlay_key` 预提取浮层表面边界与滑出采样。
    #[must_use]
    pub(crate) fn inspect_widget_overlay(
        output: &WidgetOutput,
        overlay_key: u64,
    ) -> Option<(Rect, Option<PopupSlideSample>)> {
        if overlay_key == 0 {
            return None;
        }
        output
            .overlays
            .iter()
            .find(|ov| ov.key == overlay_key)
            .map(|ov| (ov.bounds, ov.slide_sample))
    }

    /// 登记一波属于 `wave.overlay_key` 的浮层图元区间（供多波输出统一归组）。
    pub(crate) fn record_overlay_wave(&mut self, wave: OverlayFlipWave) {
        if wave.overlay_key == 0 || wave.prims_start >= wave.prims_end {
            return;
        }
        self.overlay_waves
            .entry(wave.overlay_key)
            .or_default()
            .push(wave);
    }

    /// 对账单个声明式作用域：复用 [`LayoutTransitionSuppressionGate`] 单一事实源检测抑制条件
    /// （首帧、窗口/视口/交叉轴 Resize、滚动偏移变更、`dataset_epoch`、`suppressed`、
    /// 手动拖拽重排、`reduced_motion` / 分类关闭）并驱动底层 FLIP 状态机。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn reconcile_scope(
        &mut self,
        scope_key: u64,
        config: LayoutTransitionConfig,
        scope_world_rect: Rect,
        window_viewport_size: Vec2,
        outer_viewport_size: Option<Vec2>,
        main_axis_auto: bool,
        scroll_offset: Vec2,
        scroll_ratio: Option<f64>,
        suppression: ReorderSuppressionSignal,
        items: &[LayoutItemSnapshot],
        policy: MotionPolicy,
    ) {
        self.seen_scopes_scratch.insert(scope_key);
        let scope = self.scopes.entry(scope_key).or_default();

        let decision = scope.gate.evaluate(SuppressionEvalInput {
            axis: config.options.axis,
            dataset_epoch: config.dataset_epoch,
            explicit_suppressed: config.suppressed,
            reorder: suppression,
            window_viewport_size: Some(window_viewport_size),
            outer_viewport_size,
            scope_size: scope_world_rect.size,
            main_axis_auto,
            scroll_offset,
            scroll_ratio,
            policy,
        });

        // 当退场关闭、策略禁用（含 reduced_motion）或本帧处于外部抑制态时直接短路 Ghost 采集。
        scope.capture_ghosts_this_frame = config.options.enable_exit
            && !decision.policy_disabled
            && !decision.suppressed_non_mount;

        if decision.should_snap {
            scope.state.snap_baseline(items);
            if !config.options.enable_exit || decision.policy_disabled {
                scope.ghosts.clear();
            } else {
                // 瞬切时清空所有退场 Ghost，防止旧数据/旧尺寸残影闪现。
                let live_keys: FxHashSet<u64> = items.iter().map(|i| i.key).collect();
                scope.ghosts.retain(|k, _| live_keys.contains(k));
            }
        } else {
            scope.state.reconcile(items, config.options, policy);
            if !config.options.enable_exit {
                scope.ghosts.clear();
            } else {
                // 保留在场条目与当前仍在退场的 Ghost 快照，彻底释放已收敛退场项。
                let mut keep_keys: FxHashSet<u64> = items.iter().map(|i| i.key).collect();
                for exiting in scope.state.exiting_items() {
                    keep_keys.insert(exiting.key);
                }
                scope.ghosts.retain(|k, _| keep_keys.contains(k));
            }
        }
    }

    /// 对账内置控件（`UiWidget` / `TreeView` / `CommandPalette` / `ColumnHeaderBar`）产出的 FLIP 快照。
    pub(crate) fn reconcile_widget_snapshot(
        &mut self,
        scope_key: u64,
        snapshot: &WidgetLayoutTransitionSnapshot,
        window_viewport_size: Vec2,
        policy: MotionPolicy,
    ) {
        let config = LayoutTransitionConfig::new()
            .with_axis(snapshot.axis)
            .with_scroll_offset(snapshot.scroll_offset);
        self.reconcile_scope(
            scope_key,
            config,
            snapshot.viewport_rect,
            window_viewport_size,
            None,
            true,
            snapshot.scroll_offset,
            None,
            snapshot.suppression,
            &snapshot.items,
            policy,
        );
    }

    /// 对账浮层下拉列表产出的 FLIP 快照（原生支持 `dataset_epoch` 瞬切、`suppressed` 与浮层高度自撑开）。
    pub(crate) fn reconcile_overlay_widget_snapshot(
        &mut self,
        scope_key: u64,
        snapshot: &WidgetLayoutTransitionSnapshot,
        options: OverlayFlipOptions,
        window_viewport_size: Vec2,
        policy: MotionPolicy,
    ) {
        let config = LayoutTransitionConfig::new()
            .with_axis(snapshot.axis)
            .with_dataset_epoch(options.dataset_epoch)
            .with_suppressed(options.suppressed)
            .with_scroll_offset(snapshot.scroll_offset);
        self.reconcile_scope(
            scope_key,
            config,
            snapshot.viewport_rect,
            window_viewport_size,
            None,
            true,
            snapshot.scroll_offset,
            None,
            snapshot.suppression,
            &snapshot.items,
            policy,
        );
    }

    /// 帧末回收本帧未再挂载的作用域及其 Ghost 快照，确保零内存滞留。
    pub(crate) fn end_reconcile_frame(&mut self) {
        let seen = &self.seen_scopes_scratch;
        self.scopes.retain(|k, _| seen.contains(k));
    }

    /// 发射期为作用域内单个条目记录只读纯视觉图元快照（自动剥离瞬态变换索引与裁剪索引，并还原基础不透明度）。
    ///
    /// 当作用域禁用退场、策略关闭或处于抑制态时直接短路零分配；正常采集中复用既有 `Vec` 容量。
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn capture_item_snapshot(
        &mut self,
        scope_key: u64,
        item_key: u64,
        scope_origin: Vec2,
        item_world_rect: Rect,
        primitives: &[GpuPrimitiveInstance],
        canvas_primitives: &[GpuPrimitiveInstance],
        pushed_opacity: f32,
    ) {
        let Some(scope) = self.scopes.get_mut(&scope_key) else {
            return;
        };
        if !scope.capture_ghosts_this_frame {
            return;
        }
        let restore_opacity = pushed_opacity.is_finite()
            && pushed_opacity > 0.01
            && (pushed_opacity - 1.0).abs() > 1e-4;
        let normalize_into = |slice: &[GpuPrimitiveInstance],
                              out: &mut Vec<GpuPrimitiveInstance>| {
            out.clear();
            out.reserve(slice.len());
            for &raw in slice {
                let mut p = raw;
                p.transform_idx = 0;
                p.clip_idx = CLIP_NONE;
                if restore_opacity {
                    let base_op = (p.opacity() / pushed_opacity).clamp(0.0, 1.0);
                    p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), base_op);
                }
                out.push(p);
            }
        };

        let entry = scope.ghosts.entry(item_key).or_default();
        normalize_into(primitives, &mut entry.primitives);
        normalize_into(canvas_primitives, &mut entry.canvas_primitives);
        entry.captured_scope_origin = scope_origin;
        entry.captured_world_rect = item_world_rect;
    }

    /// 取出本帧按 `overlay_key` 录制的多波浮层输出并执行原生 Overlay-aware FLIP 变换注入与裁切安全 Ghost 重放。
    pub(crate) fn apply_recorded_overlay_flip(
        &mut self,
        scope_key: u64,
        overlay_key: u64,
        snapshot: &WidgetLayoutTransitionSnapshot,
        options: OverlayFlipOptions,
        collector: &mut SceneCollector,
    ) {
        let Some(waves) = self.overlay_waves.remove(&overlay_key) else {
            return;
        };
        self.apply_overlay_snapshot_transforms_and_ghosts(
            scope_key,
            overlay_key,
            snapshot,
            options,
            &waves,
            collector,
        );
    }

    /// 原生 Overlay-aware FLIP 通道：
    /// 1. 按 `overlay_key` 与真实 `viewport_rect` 归组多波 `WidgetOutput::overlays`（例如底板行高亮与覆盖文本）；
    /// 2. 兼容祖先容器变换下 `push_overlay_surface` 强置 `transform_idx = 0` 的场景，
    ///    在屏幕空间正确叠加 `overlay_motion` 滑出位移与单行 FLIP 变换且不重复叠加祖先缩放；
    /// 3. Ghost 捕获时还原至未变换基础坐标与基础不透明度，重放时严格绑定浮层列表 `clip_rect`（并与 `slide_clip_rect` 求交），
    ///    杜绝退场项溢出弹窗底板。
    pub(crate) fn apply_overlay_snapshot_transforms_and_ghosts(
        &mut self,
        scope_key: u64,
        overlay_key: u64,
        snapshot: &WidgetLayoutTransitionSnapshot,
        options: OverlayFlipOptions,
        waves: &[OverlayFlipWave],
        collector: &mut SceneCollector,
    ) {
        if waves.is_empty() || overlay_key == 0 {
            return;
        }
        let capture_ghosts = self.should_capture_ghosts(scope_key);
        let has_active = self.active_item_count(scope_key) > 0;
        let has_ghosts = self.active_ghost_count(scope_key) > 0;
        if !capture_ghosts && !has_active && !has_ghosts {
            return;
        }
        let Some(overlay_z) = collector.allocated_overlay_z(overlay_key) else {
            return;
        };
        let z_band = unbound_abi::LayerTier::classify(overlay_z);
        let slice_max = overlay_z
            .saturating_add(z_band.stride().saturating_sub(1))
            .min(z_band.max());

        let scope_origin = snapshot.viewport_rect.origin - snapshot.scroll_offset;
        let item_base_rect = |local: Rect| {
            Rect::new(
                scope_origin.x + local.origin.x,
                scope_origin.y + local.origin.y,
                local.size.x,
                local.size.y,
            )
        };

        let active_opacity = collector.active_opacity();
        let primary_ancestor_delta =
            compute_overlay_ancestor_delta(collector, waves[0].overlay_bounds);
        let primary_slide_sample = waves.iter().find_map(|w| w.slide_sample);
        let primary_slide_offset = primary_slide_sample.map_or(Vec2::ZERO, |s| s.offset);
        let primary_visual_delta = primary_ancestor_delta + primary_slide_offset;
        let primary_visual_opacity = primary_slide_sample.map_or(active_opacity, |s| {
            (active_opacity * s.opacity).clamp(0.0, 1.0)
        });

        let base_clip_rect = options.clip_rect.unwrap_or(snapshot.viewport_rect);
        let moving_clip_rect = base_clip_rect.translate(primary_visual_delta);
        let effective_clip_rect = match primary_slide_sample.and_then(|s| s.clip_rect) {
            Some(slide_clip) => {
                moving_clip_rect.intersect(&slide_clip.translate(primary_ancestor_delta))
            }
            None => moving_clip_rect,
        };
        let overlay_clip_idx = (!effective_clip_rect.is_empty()).then(|| {
            let idx = u32::try_from(collector.clips.len()).unwrap_or(CLIP_NONE - 1);
            collector.clips.push(GpuClipNode::from_aabb(
                effective_clip_rect.to_min_max_array(),
            ));
            idx
        });

        if capture_ghosts {
            for item in &snapshot.items {
                if !item.visible {
                    continue;
                }
                let base_r = item_base_rect(item.rect);
                if base_r.is_empty() {
                    continue;
                }
                self.widget_capture_scratch.clear();
                for wave in waves {
                    let w_start = wave.prims_start.min(collector.primitives.len());
                    let w_end = wave.prims_end.min(collector.primitives.len());
                    if w_start >= w_end {
                        continue;
                    }
                    let w_ancestor_delta =
                        compute_overlay_ancestor_delta(collector, wave.overlay_bounds);
                    let w_slide_offset = wave.slide_sample.map_or(Vec2::ZERO, |s| s.offset);
                    let w_visual_delta = w_ancestor_delta + w_slide_offset;
                    let w_visual_opacity = wave.slide_sample.map_or(active_opacity, |s| {
                        (active_opacity * s.opacity).clamp(0.0, 1.0)
                    });
                    let visual_r = base_r.translate(w_visual_delta);

                    for &raw in &collector.primitives[w_start..w_end] {
                        let z = raw.depth_u16();
                        if raw.transform_idx == 0
                            && z >= overlay_z
                            && z <= slice_max
                            && prim_in_rect(&raw, visual_r)
                        {
                            let mut p = raw;
                            p.local_pos[0] -= w_visual_delta.x;
                            p.local_pos[1] -= w_visual_delta.y;
                            p.transform_idx = 0;
                            p.clip_idx = CLIP_NONE;
                            if w_visual_opacity <= 0.01 {
                                p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, 1.0);
                            } else if (w_visual_opacity - 1.0).abs() > 1e-4 {
                                let base_op = (p.opacity() / w_visual_opacity).clamp(0.0, 1.0);
                                p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, base_op);
                            }
                            self.widget_capture_scratch.push(p);
                        }
                    }
                }
                if !self.widget_capture_scratch.is_empty() {
                    let captured = core::mem::take(&mut self.widget_capture_scratch);
                    self.capture_item_snapshot(
                        scope_key,
                        item.key,
                        scope_origin,
                        base_r,
                        &captured,
                        &[],
                        1.0,
                    );
                    self.widget_capture_scratch = captured;
                }
            }
        }

        if has_active {
            for item in &snapshot.items {
                let Some(tr) = self.item_transform(scope_key, item.key) else {
                    continue;
                };
                if tr.is_identity() {
                    continue;
                }
                let base_r = item_base_rect(item.rect);
                if base_r.is_empty() {
                    continue;
                }
                let apply_opacity = (tr.opacity - 1.0).abs() > 1e-4;
                let mut shared_primary_tx_idx: Option<u32> = None;

                for wave in waves {
                    let w_start = wave.prims_start.min(collector.primitives.len());
                    let w_end = wave.prims_end.min(collector.primitives.len());
                    if w_start >= w_end {
                        continue;
                    }
                    let w_ancestor_delta =
                        compute_overlay_ancestor_delta(collector, wave.overlay_bounds);
                    let w_slide_offset = wave.slide_sample.map_or(Vec2::ZERO, |s| s.offset);
                    let w_visual_delta = w_ancestor_delta + w_slide_offset;
                    let visual_r = base_r.translate(w_visual_delta);

                    let mut wave_tx_idx: Option<u32> = None;
                    for p in &mut collector.primitives[w_start..w_end] {
                        let z = p.depth_u16();
                        if p.transform_idx == 0
                            && z >= overlay_z
                            && z <= slice_max
                            && prim_in_rect(p, visual_r)
                        {
                            if !tr.is_spatial_identity() {
                                let tx_idx = if let Some(idx) = wave_tx_idx {
                                    idx
                                } else if (w_visual_delta - primary_visual_delta).length_squared()
                                    <= 1e-6
                                {
                                    let idx = *shared_primary_tx_idx.get_or_insert_with(|| {
                                        let affine = tr.to_affine_around_rect(visual_r);
                                        alloc_screen_space_transform(
                                            &mut collector.transforms,
                                            affine,
                                        )
                                    });
                                    wave_tx_idx = Some(idx);
                                    idx
                                } else {
                                    let affine = tr.to_affine_around_rect(visual_r);
                                    let idx = alloc_screen_space_transform(
                                        &mut collector.transforms,
                                        affine,
                                    );
                                    wave_tx_idx = Some(idx);
                                    idx
                                };
                                p.transform_idx = tx_idx;
                            }
                            if p.clip_idx == CLIP_NONE {
                                if let Some(cidx) = overlay_clip_idx {
                                    p.clip_idx = cidx;
                                }
                            }
                            if apply_opacity {
                                let new_op = (p.opacity() * tr.opacity).clamp(0.0, 1.0);
                                p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, new_op);
                            }
                        }
                    }
                }
            }
        }

        if has_ghosts {
            if let Some(ghost_clip_idx) = overlay_clip_idx {
                self.emit_overlay_exiting_ghosts(
                    scope_key,
                    scope_origin,
                    primary_visual_delta,
                    primary_visual_opacity,
                    ghost_clip_idx,
                    collector,
                );
            }
        }
    }

    /// 在浮层作用域尾将活跃退场 Ghost 以纯视觉只读图元重放至 `SceneCollector`，
    /// 严格绑定浮层列表 `clip_idx` 并在屏幕空间叠加 `overlay_motion` 与退场 FLIP 变换。
    fn emit_overlay_exiting_ghosts(
        &self,
        scope_key: u64,
        current_scope_origin: Vec2,
        visual_delta: Vec2,
        visual_opacity: f32,
        ghost_clip_idx: u32,
        collector: &mut SceneCollector,
    ) {
        let Some(scope) = self.scopes.get(&scope_key) else {
            return;
        };
        if scope.state.exiting_item_count() == 0 {
            return;
        }
        for exiting in scope.state.exiting_items() {
            let Some(ghost) = scope.ghosts.get(&exiting.key) else {
                continue;
            };
            if ghost.primitives.is_empty() {
                continue;
            }
            let delta_scope = current_scope_origin - ghost.captured_scope_origin;
            let local_affine = exiting
                .transform
                .to_affine_around_rect(ghost.captured_world_rect);
            let base_composed = if delta_scope.length_squared() > 1e-6 {
                Affine2::translation(delta_scope).then(&local_affine)
            } else {
                local_affine
            };
            let screen_affine = if visual_delta.length_squared() > 1e-6 {
                Affine2::translation(visual_delta).then(&base_composed)
            } else {
                base_composed
            };
            let ghost_tx_idx =
                alloc_screen_space_transform(&mut collector.transforms, screen_affine);
            let ghost_opacity = (exiting.transform.opacity * visual_opacity).clamp(0.0, 1.0);

            for &raw in &ghost.primitives {
                let mut p = raw;
                p.transform_idx = ghost_tx_idx;
                p.clip_idx = ghost_clip_idx;
                let op = (p.opacity() * ghost_opacity).clamp(0.0, 1.0);
                p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), op);
                collector.primitives.push(p);
            }
        }
    }

    /// 为整体发射 `WidgetOutput` 的内置控件按快照条目矩形注入 FLIP `GpuTransform` / `Opacity`、
    /// 按需采集 Ghost 快照，并在作用域尾重放退场 Ghost。
    pub(crate) fn apply_widget_snapshot_transforms_and_ghosts(
        &mut self,
        scope_key: u64,
        snapshot: &WidgetLayoutTransitionSnapshot,
        prims_start: usize,
        base_tx_idx: u32,
        collector: &mut SceneCollector,
    ) {
        let capture_ghosts = self.should_capture_ghosts(scope_key);
        let has_active = self.active_item_count(scope_key) > 0;
        let has_ghosts = self.active_ghost_count(scope_key) > 0;
        if !capture_ghosts && !has_active && !has_ghosts {
            return;
        }

        let scope_origin = snapshot.viewport_rect.origin - snapshot.scroll_offset;
        let item_screen_rect = |local: Rect| {
            Rect::new(
                scope_origin.x + local.origin.x,
                scope_origin.y + local.origin.y,
                local.size.x,
                local.size.y,
            )
        };

        if capture_ghosts && prims_start < collector.primitives.len() {
            for item in &snapshot.items {
                if !item.visible {
                    continue;
                }
                let screen_r = item_screen_rect(item.rect);
                if screen_r.is_empty() {
                    continue;
                }
                self.widget_capture_scratch.clear();
                for &p in &collector.primitives[prims_start..] {
                    if p.transform_idx == base_tx_idx && prim_in_rect(&p, screen_r) {
                        self.widget_capture_scratch.push(p);
                    }
                }
                if !self.widget_capture_scratch.is_empty() {
                    let captured = core::mem::take(&mut self.widget_capture_scratch);
                    self.capture_item_snapshot(
                        scope_key,
                        item.key,
                        scope_origin,
                        screen_r,
                        &captured,
                        &[],
                        1.0,
                    );
                    self.widget_capture_scratch = captured;
                }
            }
        }

        if has_active && prims_start < collector.primitives.len() {
            for item in &snapshot.items {
                let Some(tr) = self.item_transform(scope_key, item.key) else {
                    continue;
                };
                if tr.is_identity() {
                    continue;
                }
                let screen_r = item_screen_rect(item.rect);
                if screen_r.is_empty() {
                    continue;
                }
                let tx_idx = if !tr.is_spatial_identity() {
                    let affine = tr.to_affine_around_rect(screen_r);
                    let idx = collector.push_transform(GpuTransform::from_affine(affine));
                    collector.pop_transform();
                    Some(idx)
                } else {
                    None
                };
                let apply_opacity = (tr.opacity - 1.0).abs() > 1e-4;
                for p in &mut collector.primitives[prims_start..] {
                    if p.transform_idx == base_tx_idx && prim_in_rect(p, screen_r) {
                        if let Some(idx) = tx_idx {
                            p.transform_idx = idx;
                        }
                        if apply_opacity {
                            let new_op = (p.opacity() * tr.opacity).clamp(0.0, 1.0);
                            p.z_and_opacity =
                                GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), new_op);
                        }
                    }
                }
            }
        }

        if has_ghosts {
            self.emit_exiting_ghosts(scope_key, scope_origin, collector);
        }
    }

    /// 在作用域结束时将全部活跃退场 Ghost 以纯视觉只读图元重放至 `SceneCollector`。
    ///
    /// 严禁注册任何 `HitRegion`、`FocusNode` 或 `UiWorld` 节点，确保零命中测试污染。
    pub(crate) fn emit_exiting_ghosts(
        &self,
        scope_key: u64,
        current_scope_origin: Vec2,
        collector: &mut SceneCollector,
    ) {
        let Some(scope) = self.scopes.get(&scope_key) else {
            return;
        };
        if scope.state.exiting_item_count() == 0 {
            return;
        }
        for exiting in scope.state.exiting_items() {
            let Some(ghost) = scope.ghosts.get(&exiting.key) else {
                continue;
            };
            if ghost.primitives.is_empty() && ghost.canvas_primitives.is_empty() {
                continue;
            }
            let delta_scope = current_scope_origin - ghost.captured_scope_origin;
            let local_affine = exiting
                .transform
                .to_affine_around_rect(ghost.captured_world_rect);
            let composed = if delta_scope.length_squared() > 1e-6 {
                Affine2::translation(delta_scope).then(&local_affine)
            } else {
                local_affine
            };
            collector.push_transform(GpuTransform::from_affine(composed));
            collector.push_opacity(exiting.transform.opacity);
            if !ghost.primitives.is_empty() {
                let out = WidgetOutput {
                    primitives: ghost.primitives.clone(),
                    ..Default::default()
                };
                collector.push(0, out);
            }
            if !ghost.canvas_primitives.is_empty() {
                let out = WidgetOutput {
                    primitives: ghost.canvas_primitives.clone(),
                    pass_layer: unbound_gpu::data::PassLayer::Canvas,
                    ..Default::default()
                };
                collector.push(0, out);
            }
            collector.pop_opacity();
            collector.pop_transform();
        }
    }
}
