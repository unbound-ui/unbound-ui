//! 运行时声明式 FLIP 集合布局过渡引擎与只读 Ghost 退场快照管理。
//!
//! 与 [`unbound_anim::LayoutTransitionState`] 分层协作：
//! - 声明式边界：[`crate::ViewBuilder::layout_transition_scope`] /
//!   [`crate::ViewBuilder::layout_transition_item`] 及 [`LayoutTransitionConfig`]；
//! - 采样与注入：在 `layout_pending` 完成 Taffy 布局求解之后、图元发射之前，
//!   自动扣除所属 `ScrollScope` / `VirtualViewport` 滚动偏移得到容器局部坐标，
//!   完成 `First / Last / Invert` 采样并在发射期向 `SceneCollector` 注入 `GpuTransform` + `Opacity`
//!   （自动复用 ADR-0057 变换感知裁剪）；
//! - 只读 Ghost 退场：发射期为作用域内每个 `item_key` 记录只读图元切片快照，
//!   条目消失且非抑制态时在作用域尾以纯视觉图元重放（零 `UiWorld` 节点残留、零命中测试污染、
//!   零 `WidgetStateStore` 滞留），播完即刻释放；
//! - 零重排与停表：后续过渡帧严格走 CPU Tier 1 ZeroLayout（仅 `DirtyFlags::PAINT`），
//!   100% 兼容 `ViewBuilder::memo`，收敛后严格停表并交回静止 `DirtyFlags::NONE`（ADR-0107）。

use rustc_hash::{FxHashMap, FxHashSet};
use unbound_anim::{
    LayoutItemSnapshot, LayoutItemTransform, LayoutTransitionAxis, LayoutTransitionKind,
    LayoutTransitionOptions, LayoutTransitionState, LayoutTransitionStepResult, MotionCategory,
    MotionPolicy,
};
use unbound_gpu::CLIP_NONE;
use unbound_gpu::GpuTransform;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_math::{Affine2, Rect, Vec2};
use unbound_widgets::{SceneCollector, WidgetOutput};

/// 容器尺寸或滚动偏移变化触发自动抑制的阈值（dp）。
const SUPPRESS_DELTA_EPSILON_DP: f32 = 0.5;

/// 虚拟视口逻辑滚动比例变化触发自动抑制的阈值。
const SUPPRESS_SCROLL_RATIO_EPSILON: f64 = 1e-5;

/// 声明式布局过渡作用域配置（用于 [`crate::ViewBuilder::layout_transition_scope`]）。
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
                enable_size_interpolation: true,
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

/// 单个条目的只读纯视觉 Ghost 图元快照（零 `UiWorld` 节点、零 `HitRegion`、零 `WidgetStateStore`）。
#[derive(Clone, Debug)]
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
    initialized: bool,
    last_dataset_epoch: u64,
    last_scope_size: Vec2,
    last_scroll_offset: Vec2,
    last_scroll_ratio: Option<f64>,
    ghosts: FxHashMap<u64, GhostPrimitiveSnapshot>,
}

/// 窗口级 FLIP 布局过渡运行时管理器（挂载于 [`crate::AppRuntime`]）。
#[derive(Clone, Debug, Default)]
pub(crate) struct LayoutTransitionRuntime {
    scopes: FxHashMap<u64, ScopeRuntimeState>,
    seen_scopes_scratch: FxHashSet<u64>,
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

    /// 在每帧 `advance(dt)` 推进全部活跃作用域，并在退场播完时即时清理 Ghost 快照。
    pub(crate) fn step(
        &mut self,
        dt_secs: f32,
        policy: MotionPolicy,
    ) -> LayoutTransitionStepResult {
        let mut any_active = false;
        let mut any_converged = false;
        let mut any_changed = false;

        for scope in self.scopes.values_mut() {
            let had_exiting = scope.state.exiting_item_count() > 0;
            let res = scope.state.step(dt_secs, policy);
            any_active |= res.active;
            any_converged |= res.converged_this_frame;
            any_changed |= res.any_changed;
            if had_exiting && scope.state.exiting_item_count() == 0 {
                // 所有退场 Ghost 已播完，立即裁剪不再存在的 Ghost 快照（保留当前在场项快照供下次退场使用）。
                scope
                    .ghosts
                    .retain(|&k, _| scope.state.item_transform(k).is_some() || res.active);
            }
        }

        LayoutTransitionStepResult {
            active: any_active,
            converged_this_frame: !any_active && any_converged,
            any_changed,
        }
    }

    /// 开始本帧作用域对账（清空已见作用域集合）。
    pub(crate) fn begin_reconcile_frame(&mut self) {
        self.seen_scopes_scratch.clear();
    }

    /// 对账单个声明式作用域：检测抑制条件（首帧、Resize、滚动偏移变更、`dataset_epoch`、`suppressed`、
    /// `reduced_motion` / 分类关闭）并驱动底层 FLIP 状态机。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reconcile_scope(
        &mut self,
        scope_key: u64,
        config: LayoutTransitionConfig,
        scope_world_rect: Rect,
        scroll_offset: Vec2,
        scroll_ratio: Option<f64>,
        items: &[LayoutItemSnapshot],
        policy: MotionPolicy,
    ) {
        self.seen_scopes_scratch.insert(scope_key);
        let scope = self.scopes.entry(scope_key).or_default();

        let first_mount = !scope.initialized;
        let epoch_changed = scope.initialized && config.dataset_epoch != scope.last_dataset_epoch;
        let resized = scope.initialized
            && ((scope_world_rect.size.x - scope.last_scope_size.x).abs()
                > SUPPRESS_DELTA_EPSILON_DP
                || (scope_world_rect.size.y - scope.last_scope_size.y).abs()
                    > SUPPRESS_DELTA_EPSILON_DP);
        let scroll_offset_changed = scope.initialized
            && ((scroll_offset.x - scope.last_scroll_offset.x).abs() > SUPPRESS_DELTA_EPSILON_DP
                || (scroll_offset.y - scope.last_scroll_offset.y).abs()
                    > SUPPRESS_DELTA_EPSILON_DP);
        let scroll_ratio_changed = scope.initialized
            && match (scope.last_scroll_ratio, scroll_ratio) {
                (Some(prev), Some(curr)) => (curr - prev).abs() > SUPPRESS_SCROLL_RATIO_EPSILON,
                (None, None) => false,
                _ => true,
            };
        let policy_disabled = !policy.effective_enabled(MotionCategory::LayoutTransition);

        let should_snap = first_mount
            || config.suppressed
            || epoch_changed
            || resized
            || scroll_offset_changed
            || scroll_ratio_changed
            || policy_disabled;

        if should_snap {
            scope.state.snap_baseline(items);
            // 瞬切时清空所有退场 Ghost，防止旧数据/旧尺寸残影闪现。
            let live_keys: FxHashSet<u64> = items.iter().map(|i| i.key).collect();
            scope.ghosts.retain(|k, _| live_keys.contains(k));
        } else {
            scope.state.reconcile(items, config.options, policy);
            // 保留在场条目与当前仍在退场的 Ghost 快照，彻底释放已收敛退场项。
            let mut keep_keys: FxHashSet<u64> = items.iter().map(|i| i.key).collect();
            for exiting in scope.state.exiting_items() {
                keep_keys.insert(exiting.key);
            }
            scope.ghosts.retain(|k, _| keep_keys.contains(k));
        }

        scope.initialized = true;
        scope.last_dataset_epoch = config.dataset_epoch;
        scope.last_scope_size = scope_world_rect.size;
        scope.last_scroll_offset = scroll_offset;
        scope.last_scroll_ratio = scroll_ratio;
    }

    /// 帧末回收本帧未再挂载的作用域及其 Ghost 快照，确保零内存滞留。
    pub(crate) fn end_reconcile_frame(&mut self) {
        let seen = &self.seen_scopes_scratch;
        self.scopes.retain(|k, _| seen.contains(k));
    }

    /// 发射期为作用域内单个条目记录只读纯视觉图元快照（自动剥离瞬态变换索引与裁剪索引，并还原基础不透明度）。
    #[allow(clippy::too_many_arguments)]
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
        let restore_opacity = pushed_opacity.is_finite()
            && pushed_opacity > 0.01
            && (pushed_opacity - 1.0).abs() > 1e-4;
        let normalize = |slice: &[GpuPrimitiveInstance]| -> Vec<GpuPrimitiveInstance> {
            let mut out = Vec::with_capacity(slice.len());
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
            out
        };

        scope.ghosts.insert(
            item_key,
            GhostPrimitiveSnapshot {
                primitives: normalize(primitives),
                canvas_primitives: normalize(canvas_primitives),
                captured_scope_origin: scope_origin,
                captured_world_rect: item_world_rect,
            },
        );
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
