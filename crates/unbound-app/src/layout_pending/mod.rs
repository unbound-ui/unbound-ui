//! 延迟控件布局求解与按控件族拆分的图元发射子模块。
//!
//! 将原 `AppRuntime::layout_pending` 中各控件族的发射逻辑拆分到独立 `#[inline(never)]`
//! 辅助方法中，使顶层分发函数的栈帧保持紧凑，避免触发 `clippy::large_stack_frames`。

mod address_bar;
mod canvas;
mod controls;
mod flyouts;
mod media;
mod modals;
mod navigation;
mod overlays;
mod popup_fit;
mod scopes;
mod surfaces;
mod text;
mod z_resolver;

pub(crate) use z_resolver::ZResolver;

use crate::AppRuntime;
use crate::Application;
use crate::WidgetSpec;
use crate::raw_transform_to_affine;
use crate::scale_text_style;
use rustc_hash::FxHashMap;
use unbound_abi::LayerTier;
use unbound_gpu::data::GpuClipNode;
use unbound_layout::LayoutEngine;
use unbound_layout::LayoutStats;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_text::TextStyle;
use unbound_widgets::ControlState;
use unbound_widgets::WidgetOutput;
use unbound_world::NodeId;
use unbound_world::UiWorld;

/// 单条延迟控件发射上下文（小型只读值传递参数包，避免顶层栈帧膨胀与参数超限）。
#[derive(Clone, Copy)]
pub(super) struct EmitCtx {
    pub(super) rect: Rect,
    pub(super) state: ControlState,
    pub(super) raster_scale: f32,
}

/// 将浮层/模态框的基准深度偏移叠加至图元、图标与命中区域。
pub(crate) fn apply_z_base(out: WidgetOutput, z_base: u16) -> WidgetOutput {
    apply_z_base_with_depth(out, z_base, 4)
}

/// 将浮层/模态框的基准深度偏移叠加至图元、图标与命中区域：
/// - 浮层域（`z_base > LayerTier::FLOW_MAX`）：将组件内部局部深度重基准至紧致原子包络
///   `[z_base + depth_z + 1, z_base + 55]`（严守滚动条 `+56` / 框选 `+58` / 手柄 `+60..62` 之下，
///   同时保持组件内图元/图标/命中区相对先后关系）；
/// - 常规 sub-portal（`0 < z_base <= LayerTier::FLOW_MAX`）：维持原有线性叠加；
/// - 主内容树（`z_base == 0`）：零改动直通。
pub(crate) fn apply_z_base_with_depth(
    out: WidgetOutput,
    z_base: u16,
    depth_z: u16,
) -> WidgetOutput {
    ZResolver::apply_widget_output(out, z_base, depth_z)
}

/// 布局求解期按父容器可用宽度动态测量的文本节点类型（普通换行段落或自动换行富文本）。
#[derive(Clone, Copy)]
pub(super) enum MeasurableText<'a> {
    Plain(&'a str, &'a TextStyle),
    Rich(&'a unbound_widgets::RichTextLineDesc),
    Alert(&'a unbound_widgets::AlertDesc),
}

pub(super) fn build_measurable_text_map<'a>(
    pending: &'a [crate::PendingWidget],
    world: &UiWorld,
) -> FxHashMap<NodeId, MeasurableText<'a>> {
    pending
        .iter()
        .filter_map(|entry| match &entry.spec {
            WidgetSpec::Text { text, style, .. } => {
                Some((entry.node, MeasurableText::Plain(text.as_str(), style)))
            }
            WidgetSpec::RichTextLine(desc) if desc.word_wrap => {
                Some((entry.node, MeasurableText::Rich(desc)))
            }
            WidgetSpec::UiWidget(w) => {
                if let Some(desc) = w.as_any().downcast_ref::<crate::dialogs::WrappedTextDesc>()
                    && world
                        .get(entry.node)
                        .is_some_and(|n| n.desc.has(unbound_abi::NodeFlags::WRAP))
                    && world.text(entry.node).is_some()
                {
                    Some((
                        entry.node,
                        MeasurableText::Plain(desc.text.as_str(), &desc.style),
                    ))
                } else {
                    w.as_any()
                        .downcast_ref::<unbound_widgets::AlertDesc>()
                        .filter(|desc| {
                            desc.rect.height() <= 0.0
                                && world
                                    .get(entry.node)
                                    .is_some_and(|n| n.desc.has(unbound_abi::NodeFlags::WRAP))
                                && world.text(entry.node).is_some()
                        })
                        .map(|desc| (entry.node, MeasurableText::Alert(desc)))
                }
            }
            _ => None,
        })
        .collect()
}

pub(super) fn measure_text_node(
    text_engine: &mut unbound_text::TextEngine,
    item: MeasurableText<'_>,
    known_width: Option<f32>,
    available_width: unbound_layout::AvailableSpace,
    viewport_width: f32,
    font_scale: f32,
) -> Vec2 {
    let space = match available_width {
        unbound_layout::AvailableSpace::Definite(width) => Some(width),
        _ => None,
    };
    let width = known_width.or(space).unwrap_or(viewport_width).max(1.0);
    match item {
        MeasurableText::Plain(text, style) => {
            let scaled = scale_text_style(style, font_scale);
            let (_, measured_w, _, measured_h) =
                text::wrap_plain_text_with_hard_break(text_engine, text, &scaled, width);
            Vec2::new(measured_w, measured_h)
        }
        MeasurableText::Rich(desc) => {
            let scaled_base = scale_text_style(&desc.effective_base_style(), font_scale);
            let min_h = (scaled_base.font_size * 1.35).ceil();
            if desc.text.is_empty() {
                return Vec2::new(0.0, min_h);
            }
            let effective_w = desc
                .max_width
                .filter(|w| w.is_finite() && *w > 0.0)
                .unwrap_or(width)
                .max(1.0);
            let mut scaled_spans = desc.effective_spans();
            if (font_scale - 1.0).abs() > 1e-4 {
                for span in &mut scaled_spans {
                    span.style = scale_text_style(&span.style, font_scale);
                }
            }
            let shaped =
                text_engine.shape_rich(&desc.text, &scaled_base, &scaled_spans, Some(effective_w));
            Vec2::new(
                shaped.width.min(effective_w),
                shaped.height.max(min_h).ceil(),
            )
        }
        MeasurableText::Alert(desc) => desc.measure_for_width(width, text_engine),
    }
}

/// 非泛型布局求解入口：隔离 `taffy` 测量闭包，避免对每个 `Application` 泛型重复单态化布局求解器。
#[inline(never)]
fn solve_pending_layout(
    layout: &mut LayoutEngine,
    world: &mut UiWorld,
    text_engine: &mut unbound_text::TextEngine,
    pending: &[crate::PendingWidget],
    viewport: Vec2,
    font_scale: f32,
    dirty_boundaries: Option<&[NodeId]>,
) -> LayoutStats {
    let text_map = build_measurable_text_map(pending, world);
    let viewport_width = viewport.x;
    let stats = match dirty_boundaries {
        None => {
            let root = world.root();
            layout.solve_with_measurer(world, root, viewport, |id, known_width, available| {
                let Some(item) = text_map.get(&id).copied() else {
                    return Vec2::ZERO;
                };
                measure_text_node(
                    text_engine,
                    item,
                    known_width,
                    available.width,
                    viewport_width,
                    font_scale,
                )
            })
        }
        Some(boundaries) => layout.solve_boundaries_with_measurer(
            world,
            boundaries,
            viewport,
            |id, known_width, available| {
                let Some(item) = text_map.get(&id).copied() else {
                    return Vec2::ZERO;
                };
                measure_text_node(
                    text_engine,
                    item,
                    known_width,
                    available.width,
                    viewport_width,
                    font_scale,
                )
            },
        ),
    };
    world.clear_dirty();
    stats
}

/// 发射期正在进行的单个 FLIP 布局过渡条目栈帧。
struct ActiveLayoutTransitionItemEmit {
    scope_key: u64,
    scope_origin: Vec2,
    item_key: u64,
    item_world_rect: Rect,
    pushed_transform: bool,
    pushed_opacity: bool,
    opacity_value: f32,
    prims_start: usize,
    canvas_start: usize,
}

/// 布局后采样阶段用于追踪嵌套 `LayoutTransitionScope` 的栈帧。
struct PendingLayoutTransitionScopeSample {
    scope_key: u64,
    config: crate::LayoutTransitionConfig,
    scope_world_rect: Rect,
    outer_viewport_size: Option<Vec2>,
    main_axis_auto: bool,
    scroll_offset: Vec2,
    scroll_ratio: Option<f64>,
    viewport_local_rect: Rect,
    items: Vec<unbound_anim::LayoutItemSnapshot>,
    internal_suppression: unbound_widgets::layout_transition::ReorderSuppressionSignal,
}

impl<A: Application> AppRuntime<A> {
    /// 在 Taffy 布局求解完成后、图元发射前，按扣除滚动偏移后的容器局部坐标对账全部 FLIP 作用域。
    #[inline(never)]
    fn reconcile_layout_transitions_after_layout(&mut self) {
        let mut has_any_scope = false;
        for entry in &self.pending {
            if matches!(entry.spec, WidgetSpec::LayoutTransitionScopeBegin { .. }) {
                has_any_scope = true;
                break;
            }
        }
        self.layout_transitions.begin_reconcile_frame();
        if !has_any_scope {
            return;
        }

        let policy = self.ctx.motion_policy;
        let window_viewport_size = self.ctx.viewport;
        let mut scroll_offset_stack: Vec<(Vec2, Rect)> = Vec::new();
        let mut scroll_ratio_stack: Vec<(f64, Rect)> = Vec::new();
        let mut scope_stack: Vec<PendingLayoutTransitionScopeSample> = Vec::new();

        for entry in &self.pending {
            match &entry.spec {
                WidgetSpec::ScrollScopeBegin(spec) => {
                    let vp_rect = self
                        .world
                        .get(entry.node)
                        .map(|n| n.world_rect)
                        .unwrap_or(Rect::ZERO);
                    let offset = {
                        let store = self.widget_state.borrow();
                        store
                            .get::<unbound_widgets::ScrollState>(spec.scroll_key)
                            .map_or(Vec2::ZERO, |st| st.offset())
                    };
                    scroll_offset_stack.push((offset, vp_rect));
                }
                WidgetSpec::ScrollScopeEnd => {
                    scroll_offset_stack.pop();
                }
                WidgetSpec::VirtualViewportScopeBegin { config, .. } => {
                    let vp_rect = self
                        .world
                        .get(entry.node)
                        .map(|n| n.world_rect)
                        .unwrap_or(Rect::ZERO);
                    scroll_ratio_stack.push((config.scroll_ratio, vp_rect));
                }
                WidgetSpec::VirtualViewportScopeEnd => {
                    scroll_ratio_stack.pop();
                }
                WidgetSpec::LayoutTransitionScopeBegin { scope_key, config } => {
                    let scope_world_rect = self
                        .world
                        .get(entry.node)
                        .map(|n| n.world_rect)
                        .unwrap_or(Rect::ZERO);
                    let inherited_scroll = scroll_offset_stack
                        .last()
                        .map_or(Vec2::ZERO, |&(off, _)| off);
                    let effective_scroll =
                        config.scroll_offset_override.unwrap_or(inherited_scroll);
                    let scroll_ratio = scroll_ratio_stack.last().map(|&(r, _)| r);

                    // 计算容器局部可视视口矩形与外层视口尺寸（用于超 96 项可见优先截断、
                    // 视口外滑入判定以及区分外部视口 Resize 与 `height: auto` 内容区自撑开）。
                    let (viewport_local_rect, outer_viewport_size) =
                        if let Some(explicit) = config.viewport_local_rect {
                            (explicit, Some(explicit.size))
                        } else if let Some(&(off, vp_rect)) = scroll_offset_stack.last() {
                            (
                                Rect {
                                    origin: (vp_rect.origin - scope_world_rect.origin) + off,
                                    size: vp_rect.size,
                                },
                                Some(vp_rect.size),
                            )
                        } else if let Some(&(_, vp_rect)) = scroll_ratio_stack.last() {
                            (
                                Rect {
                                    origin: (vp_rect.origin - scope_world_rect.origin)
                                        + effective_scroll,
                                    size: vp_rect.size,
                                },
                                Some(vp_rect.size),
                            )
                        } else {
                            (
                                Rect {
                                    origin: effective_scroll,
                                    size: scope_world_rect.size,
                                },
                                None,
                            )
                        };
                    let main_axis_auto = self.world.get(entry.node).is_some_and(|n| {
                        let auto_u8 = unbound_abi::DimUnit::Auto as u8;
                        match config.options.axis {
                            unbound_anim::LayoutTransitionAxis::Horizontal => {
                                n.desc.width.unit == auto_u8
                            }
                            unbound_anim::LayoutTransitionAxis::Vertical => {
                                n.desc.height.unit == auto_u8
                            }
                        }
                    });

                    scope_stack.push(PendingLayoutTransitionScopeSample {
                        scope_key: *scope_key,
                        config: *config,
                        scope_world_rect,
                        outer_viewport_size,
                        main_axis_auto,
                        scroll_offset: effective_scroll,
                        scroll_ratio,
                        viewport_local_rect,
                        items: Vec::new(),
                        internal_suppression:
                            unbound_widgets::layout_transition::ReorderSuppressionSignal::none(),
                    });
                }
                WidgetSpec::LayoutTransitionItemBegin {
                    item_key,
                    enter_hint,
                } => {
                    if let Some(active_scope) = scope_stack.last_mut() {
                        let item_world_rect = self
                            .world
                            .get(entry.node)
                            .map(|n| n.world_rect)
                            .unwrap_or(Rect::ZERO);
                        // `ScrollScopeBegin` 下 Taffy 布局坐标本身已处于未滚动内容坐标系，
                        // 仅当调用方通过 `scroll_offset_override` 传入自管虚拟滚动偏移时才需加回偏移。
                        let local_origin = if active_scope.config.scroll_offset_override.is_some() {
                            (item_world_rect.origin - active_scope.scope_world_rect.origin)
                                + active_scope.scroll_offset
                        } else {
                            item_world_rect.origin - active_scope.scope_world_rect.origin
                        };
                        let local_rect = Rect {
                            origin: local_origin,
                            size: item_world_rect.size,
                        };
                        let visible = if active_scope.viewport_local_rect.is_empty() {
                            true
                        } else {
                            local_rect.intersects(&active_scope.viewport_local_rect)
                        };
                        active_scope.items.push(
                            unbound_anim::LayoutItemSnapshot::new(*item_key, local_rect, visible)
                                .with_enter_hint(*enter_hint),
                        );
                    }
                }
                WidgetSpec::LayoutTransitionSuppress(signal) => {
                    for active_scope in &mut scope_stack {
                        active_scope.internal_suppression =
                            active_scope.internal_suppression.combine(*signal);
                    }
                }
                WidgetSpec::LayoutTransitionScopeEnd { scope_key } => {
                    if let Some(pos) = scope_stack.iter().rposition(|s| s.scope_key == *scope_key) {
                        let sample = scope_stack.remove(pos);
                        self.layout_transitions.reconcile_scope(
                            sample.scope_key,
                            sample.config,
                            sample.scope_world_rect,
                            window_viewport_size,
                            sample.outer_viewport_size,
                            sample.main_axis_auto,
                            sample.scroll_offset,
                            sample.scroll_ratio,
                            sample.internal_suppression,
                            &sample.items,
                            policy,
                        );
                    }
                }
                _ => {}
            }
        }

        // 兜底收口异常未闭合的作用域栈（`end_reconcile_frame` 延后至发射循环尾部统一回收，
        // 以涵盖发射期对账的内置控件 FLIP 作用域）。
        while let Some(sample) = scope_stack.pop() {
            self.layout_transitions.reconcile_scope(
                sample.scope_key,
                sample.config,
                sample.scope_world_rect,
                window_viewport_size,
                sample.outer_viewport_size,
                sample.main_axis_auto,
                sample.scroll_offset,
                sample.scroll_ratio,
                sample.internal_suppression,
                &sample.items,
                policy,
            );
        }
    }

    /// 求解延迟控件布局并按控件族分派图元发射。
    pub(crate) fn layout_pending(&mut self, layout_dirty: bool) {
        self.last_frame_ran_layout = false;
        self.caret_blink.begin_frame();
        if self.pending.is_empty()
            && !self.world.topology_dirty()
            && self.collector.scroll_areas.is_empty()
            && self.scroll_areas.is_empty()
            && self.logical_viewports.is_empty()
            && self.builtin_text_context_menu.is_none()
            && self.active_context_menus.is_empty()
        {
            self.custom_viewport_last_entries.clear();
            self.last_texture_blurs.clear();
            self.last_blur_primitive_targets.clear();
            self.custom_viewport_frame_resize_count = 0;
            self.custom_viewport_scale_dirty = false;
            let boundaries = self.world.dirty_boundaries();
            if boundaries.is_empty() {
                self.last_layout_stats = LayoutStats::default();
                self.resolve_frame_avoidance_exclusion_zones();
                self.has_active_avoidance_animations = false;
                self.caret_blink.end_frame(self.ctx.window_focused);
                return;
            }
            self.last_layout_stats =
                self.layout
                    .solve_boundaries(&mut self.world, &boundaries, self.ctx.viewport);
            self.last_frame_ran_layout = true;
            self.world.clear_dirty();
            self.resolve_frame_avoidance_exclusion_zones();
            self.has_active_avoidance_animations = false;
            self.caret_blink.end_frame(self.ctx.window_focused);
            return;
        }

        let raster_scale = self.ctx.effective_scale();
        self.glyph_cache.begin_frame(self.frame_count);

        let mut dirty_boundaries = self.world.dirty_boundaries();
        // 第 1 遍：始终先用 TextCtx 预测量声明式待布局控件，再判定是否需要重布局。
        // 即使本帧 `view()` 仅由 `DirtyFlags::PAINT` 触发（未显式携带 `DirtyFlags::LAYOUT`
        // 且节点拓扑与样式未变），只要按钮文案、徽章、复选框或行内文本等固有尺寸发生变化，
        // 也能立即将受影响的重布局边界标脏并触发增量重排；若所有控件固有尺寸均未变化，
        // `dirty_boundaries` 保持为空，继续走零排版开销的纯重绘快路径。
        self.measure_pending_widgets(raster_scale, &mut dirty_boundaries);

        let needs_layout = layout_dirty
            || !self.layout_initialized
            || self.world.topology_dirty()
            || self.force_rebuild
            || !dirty_boundaries.is_empty();

        if needs_layout {
            let viewport = self.ctx.viewport;
            let font_scale = self.ctx.font_scale();
            if !self.layout_initialized || self.world.topology_dirty() || self.force_rebuild {
                self.last_layout_stats = solve_pending_layout(
                    &mut self.layout,
                    &mut self.world,
                    &mut self.text_engine,
                    &self.pending,
                    viewport,
                    font_scale,
                    None,
                );
                self.layout_initialized = true;
                self.last_frame_ran_layout = true;
            } else if !dirty_boundaries.is_empty() {
                self.last_layout_stats = solve_pending_layout(
                    &mut self.layout,
                    &mut self.world,
                    &mut self.text_engine,
                    &self.pending,
                    viewport,
                    font_scale,
                    Some(&dirty_boundaries),
                );
                self.last_frame_ran_layout = true;
            } else {
                self.last_layout_stats = LayoutStats::default();
            }
        } else {
            self.last_layout_stats = LayoutStats::default();
        }

        // 实时解析本帧声明式排除区（含 NodeKey 实时 world_rect），无条件刷新帧级存储。
        self.resolve_frame_avoidance_exclusion_zones();

        // 锚定浮层单帧自适应落位与非重叠同级 Flyout split_z 合批（位于 Taffy 求解后、图元发射前）。
        let suspended_flyout_nodes =
            self.resolve_adaptive_flyouts_and_batch_split_z(self.ctx.font_scale());
        self.resolve_resizable_modals(self.ctx.font_scale());
        self.reconcile_active_popup_resize_after_layout();
        // FLIP 集合布局过渡后布局采样（位于 Taffy 求解后、图元发射前，扣除滚动偏移）。
        self.reconcile_layout_transitions_after_layout();

        self.mounted_widgets.clear();
        self.active_tick_widgets.clear();
        self.retained_anim_slots.clear();
        self.focusable_containers.clear();
        self.layout_revision = self.layout_revision.wrapping_add(1);
        self.sub_widget_rects.clear();
        self.scroll_areas.clear();
        self.logical_viewports.clear();
        self.active_context_menus.clear();
        self.custom_viewport_last_entries.clear();
        self.last_texture_blurs.clear();
        self.last_blur_primitive_targets.clear();
        self.custom_viewport_frame_resize_count = 0;
        self.custom_viewport_scale_dirty = false;
        let (hidden_node_ids, hidden_node_keys) =
            self.inspector.collect_hidden_subtree(&self.world);
        self.active_address_bars.clear();
        self.frame_address_bar_overlays.clear();
        self.active_search_boxes.clear();
        self.input_passthrough_nodes.clear();
        self.input_passthrough_rects.clear();
        let capture_exploded_layers =
            self.exploded_view.is_active() && !self.exploded_view.is_frozen();
        if capture_exploded_layers {
            self.exploded_raw_prim_tags.clear();
            self.exploded_raw_canvas_tags.clear();
            self.exploded_raw_region_tags.clear();
        }
        self.overlay_motion.begin_frame_with_context(
            Some(self.ctx.viewport),
            unbound_anim::PresenceSuppressionReason::NONE,
        );
        let pending = core::mem::take(&mut self.pending);
        let mut active_transform_nodes: Vec<NodeId> = Vec::new();
        let mut active_lt_scopes: Vec<(u64, Vec2)> = Vec::new();
        let mut active_lt_items: Vec<ActiveLayoutTransitionItemEmit> = Vec::new();
        let mut active_overlay_lt_groups: Vec<(
            u64,
            u64,
            unbound_widgets::layout_transition::WidgetLayoutTransitionSnapshot,
            crate::OverlayFlipOptions,
        )> = Vec::new();
        struct ActivePopupSlideScope {
            panel_key: u64,
            panel_rect: Rect,
            edge: unbound_anim::SlideEdge,
            z_base: u16,
            parent_clip_rect: Option<Rect>,
            prims_start: usize,
            canvas_start: usize,
            guard: Option<crate::overlay_motion::PopupSlideScopeGuard>,
        }
        let mut active_popup_slide_scopes: Vec<ActivePopupSlideScope> = Vec::new();
        let mut pending_slot_shields: Vec<(u64, Rect)> = Vec::new();
        let mut focus_scope_passthrough_stack: Vec<bool> = Vec::new();
        let mut passthrough_scope_depth: u32 = 0;
        for (entry_idx, entry) in pending.iter().enumerate() {
            // `AutoSuspended` 挂起浮层整棵子树（含作用域、滚动区、底板与子控件）彻底跳过发射与命中注册。
            if suspended_flyout_nodes.contains(&entry.node) {
                continue;
            }
            let is_scope_entry = matches!(
                entry.spec,
                WidgetSpec::TransformScopeBegin { .. }
                    | WidgetSpec::TransformScopeEnd
                    | WidgetSpec::OpacityScopeBegin { .. }
                    | WidgetSpec::OpacityScopeEnd
                    | WidgetSpec::OpaqueSurfaceScopeBegin
                    | WidgetSpec::OpaqueSurfaceScopeEnd
                    | WidgetSpec::RedactionScopeBegin { .. }
                    | WidgetSpec::RedactionScopeEnd
                    | WidgetSpec::PopupSlideScopeBegin { .. }
                    | WidgetSpec::PopupSlideScopeEnd
                    | WidgetSpec::ClipScopeBegin { .. }
                    | WidgetSpec::ClipScopeEnd
                    | WidgetSpec::ScrollScopeBegin(_)
                    | WidgetSpec::ScrollScopeEnd
                    | WidgetSpec::VirtualViewportScopeBegin { .. }
                    | WidgetSpec::VirtualViewportScopeEnd
                    | WidgetSpec::FocusScopeBegin(_)
                    | WidgetSpec::FocusScopeEnd
                    | WidgetSpec::LayoutTransitionScopeBegin { .. }
                    | WidgetSpec::LayoutTransitionScopeEnd { .. }
                    | WidgetSpec::LayoutTransitionItemBegin { .. }
                    | WidgetSpec::LayoutTransitionItemEnd { .. }
                    | WidgetSpec::LayoutTransitionSuppress(_)
                    | WidgetSpec::OverlayLayoutTransitionBegin { .. }
                    | WidgetSpec::OverlayLayoutTransitionEnd { .. }
            );
            if !is_scope_entry
                && (hidden_node_ids.contains(&entry.node) || hidden_node_keys.contains(&entry.key))
            {
                continue;
            }
            let is_tooltip_entry = self.tooltip_pending_indices.contains(&entry_idx);
            let prims_before = self.collector.primitives.len();
            let canvas_before = self.collector.canvas_primitives.len();
            let regions_before = self.collector.regions.len();
            let hit_owners_before = self.collector.hit_owners.len();
            if is_tooltip_entry {
                // 强制守住 ADR-0030 纯展示契约：Tooltip 浮层禁用焦点作用域，绝不进入焦点树导航。
                let disabled_scope =
                    unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(
                        entry.key.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x544F_4F4C_5449_5001,
                    ))
                    .with_enabled(false);
                self.collector.begin_focus_scope(disabled_scope);
            }
            let rect = self
                .world
                .get(entry.node)
                .map(|node| node.world_rect)
                .unwrap_or(Rect::ZERO);
            let state = self.effective_control_state(entry.key, false, false);
            let is_scope_spec = matches!(
                entry.spec,
                WidgetSpec::TransformScopeBegin { .. }
                    | WidgetSpec::TransformScopeEnd
                    | WidgetSpec::OpacityScopeBegin { .. }
                    | WidgetSpec::OpacityScopeEnd
                    | WidgetSpec::OpaqueSurfaceScopeBegin
                    | WidgetSpec::OpaqueSurfaceScopeEnd
                    | WidgetSpec::RedactionScopeBegin { .. }
                    | WidgetSpec::RedactionScopeEnd
                    | WidgetSpec::PopupSlideScopeBegin { .. }
                    | WidgetSpec::PopupSlideScopeEnd
                    | WidgetSpec::ClipScopeBegin { .. }
                    | WidgetSpec::ClipScopeEnd
                    | WidgetSpec::ScrollScopeBegin(_)
                    | WidgetSpec::ScrollScopeEnd
                    | WidgetSpec::VirtualViewportScopeBegin { .. }
                    | WidgetSpec::VirtualViewportScopeEnd
                    | WidgetSpec::FocusScopeBegin(_)
                    | WidgetSpec::FocusScopeEnd
                    | WidgetSpec::LayoutTransitionScopeBegin { .. }
                    | WidgetSpec::LayoutTransitionScopeEnd { .. }
                    | WidgetSpec::LayoutTransitionItemBegin { .. }
                    | WidgetSpec::LayoutTransitionItemEnd { .. }
                    | WidgetSpec::LayoutTransitionSuppress(_)
                    | WidgetSpec::OverlayLayoutTransitionBegin { .. }
                    | WidgetSpec::OverlayLayoutTransitionEnd { .. }
            );
            let node_transform_pushed =
                if !is_scope_spec && !active_transform_nodes.contains(&entry.node) {
                    if let Some(affine) = self
                        .world
                        .get(entry.node)
                        .and_then(|node| raw_transform_to_affine(node.desc.transform))
                    {
                        self.collector
                            .push_transform(unbound_gpu::GpuTransform::from_affine(affine));
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
            let ctx = EmitCtx {
                rect,
                state,
                raster_scale,
            };
            self.collector
                .set_active_z_guard(Some((entry.z_base, crate::z_band_for_base(entry.z_base))));
            if passthrough_scope_depth > 0 && !is_scope_spec {
                if entry.key != 0 {
                    self.input_passthrough_nodes.insert(entry.key);
                }
                if let Some(wn) = self.world.get(entry.node)
                    && wn.desc.key != 0
                {
                    self.input_passthrough_nodes.insert(wn.desc.key);
                }
                if rect.width() > 0.0 && rect.height() > 0.0 {
                    self.input_passthrough_rects.push(rect);
                }
            }
            match &entry.spec {
                WidgetSpec::UiWidget(..) => self.emit_ui_widget(entry, ctx),
                WidgetSpec::Progress { .. } => self.emit_progress(entry, ctx),
                WidgetSpec::Badge(..) => self.emit_badge(entry, ctx),
                WidgetSpec::Divider(..) => self.emit_divider(entry, ctx),
                WidgetSpec::Image(..) => self.emit_image(entry, ctx),
                WidgetSpec::ProceduralGrid(..) => self.emit_procedural_grid(entry, ctx),
                WidgetSpec::GradientSurface(..) => self.emit_gradient_surface(entry, ctx),
                WidgetSpec::Checkerboard(..) => self.emit_checkerboard(entry, ctx),
                WidgetSpec::ExternalImage(..) => self.emit_external_image(entry, ctx),
                WidgetSpec::Gizmo { .. } => self.emit_gizmo(entry, ctx),
                WidgetSpec::TransformScopeBegin { transform } => {
                    let raw = self
                        .world
                        .get(entry.node)
                        .map(|node| node.desc.transform)
                        .unwrap_or(*transform);
                    let affine =
                        raw_transform_to_affine(raw).unwrap_or(unbound_math::Affine2::IDENTITY);
                    self.collector
                        .push_transform(unbound_gpu::GpuTransform::from_affine(affine));
                    active_transform_nodes.push(entry.node);
                }
                WidgetSpec::TransformScopeEnd => {
                    self.collector.pop_transform();
                    active_transform_nodes.pop();
                }
                WidgetSpec::OpacityScopeBegin { opacity } => {
                    self.collector.push_opacity(*opacity);
                }
                WidgetSpec::OpacityScopeEnd => {
                    self.collector.pop_opacity();
                }
                WidgetSpec::OpaqueSurfaceScopeBegin => {
                    self.collector.push_opaque_surface();
                }
                WidgetSpec::OpaqueSurfaceScopeEnd => {
                    self.collector.pop_opaque_surface();
                }
                WidgetSpec::RedactionScopeBegin { mode } => {
                    self.collector.push_redaction(*mode);
                }
                WidgetSpec::RedactionScopeEnd => {
                    self.collector.pop_redaction();
                }
                WidgetSpec::PopupSlideScopeBegin {
                    panel_key,
                    panel_rect,
                    edge,
                } => {
                    let effective_rect = if panel_rect.width() > 0.0 && panel_rect.height() > 0.0 {
                        *panel_rect
                    } else {
                        rect
                    };
                    let parent_clip_rect =
                        crate::overlay_motion::current_parent_clip_rect(&self.collector);
                    let guard = self
                        .overlay_motion
                        .sample_or_start_with_meta(
                            *panel_key,
                            effective_rect,
                            *edge,
                            entry.z_base,
                            parent_clip_rect,
                            unbound_anim::GhostPolicy::Snapshot,
                            self.ctx.motion_policy,
                        )
                        .map(|sample| {
                            crate::overlay_motion::push_popup_slide_scope(
                                &mut self.collector,
                                sample,
                            )
                        });
                    let prims_start = self.collector.primitives.len();
                    let canvas_start = self.collector.canvas_primitives.len();
                    active_popup_slide_scopes.push(ActivePopupSlideScope {
                        panel_key: *panel_key,
                        panel_rect: effective_rect,
                        edge: *edge,
                        z_base: entry.z_base,
                        parent_clip_rect,
                        prims_start,
                        canvas_start,
                        guard,
                    });
                }
                WidgetSpec::PopupSlideScopeEnd => {
                    if let Some(ActivePopupSlideScope {
                        panel_key,
                        panel_rect,
                        edge,
                        z_base,
                        parent_clip_rect,
                        prims_start,
                        canvas_start,
                        guard: guard_opt,
                    }) = active_popup_slide_scopes.pop()
                    {
                        let pushed_opacity = if let Some(guard) = guard_opt {
                            let op = guard.pushed_opacity();
                            guard.pop(&mut self.collector);
                            op
                        } else {
                            1.0
                        };
                        self.overlay_motion.capture_ghost_snapshot(
                            panel_key,
                            panel_rect,
                            edge,
                            z_base,
                            parent_clip_rect,
                            unbound_anim::GhostPolicy::Snapshot,
                            &self.collector.primitives[prims_start..],
                            &self.collector.canvas_primitives[canvas_start..],
                            &self.collector.payloads,
                            pushed_opacity,
                            self.ctx.motion_policy,
                        );
                    }
                }
                WidgetSpec::LayoutTransitionSuppress(_) => {}
                WidgetSpec::OverlayLayoutTransitionBegin {
                    scope_key,
                    overlay_key,
                    snapshot,
                    options,
                } => {
                    self.layout_transitions.reconcile_overlay_widget_snapshot(
                        *scope_key,
                        snapshot,
                        *options,
                        self.ctx.viewport,
                        self.ctx.motion_policy,
                    );
                    active_overlay_lt_groups.push((
                        *scope_key,
                        *overlay_key,
                        (**snapshot).clone(),
                        *options,
                    ));
                }
                WidgetSpec::OverlayLayoutTransitionEnd {
                    scope_key,
                    overlay_key,
                } => {
                    if let Some(pos) = active_overlay_lt_groups
                        .iter()
                        .rposition(|(sk, ok, _, _)| *sk == *scope_key && *ok == *overlay_key)
                    {
                        let (sk, ok, snap, opts) = active_overlay_lt_groups.remove(pos);
                        self.layout_transitions.apply_recorded_overlay_flip(
                            sk,
                            ok,
                            &snap,
                            opts,
                            &mut self.collector,
                        );
                    }
                }
                WidgetSpec::LayoutTransitionScopeBegin { scope_key, .. } => {
                    active_lt_scopes.push((*scope_key, rect.origin));
                }
                WidgetSpec::LayoutTransitionScopeEnd { scope_key } => {
                    let scope_origin = active_lt_scopes
                        .iter()
                        .rposition(|&(k, _)| k == *scope_key)
                        .map(|idx| active_lt_scopes.remove(idx).1)
                        .unwrap_or(rect.origin);
                    // 在作用域尾重放退场只读 Ghost 图元快照（纯视觉、零命中区域、零 UiWorld 节点）。
                    self.layout_transitions.emit_exiting_ghosts(
                        *scope_key,
                        scope_origin,
                        &mut self.collector,
                    );
                }
                WidgetSpec::LayoutTransitionItemBegin { item_key, .. } => {
                    if let Some(&(scope_key, scope_origin)) = active_lt_scopes.last() {
                        let prims_start = self.collector.primitives.len();
                        let canvas_start = self.collector.canvas_primitives.len();
                        let mut pushed_transform = false;
                        let mut pushed_opacity = false;
                        let mut opacity_value = 1.0_f32;
                        if let Some(tr) =
                            self.layout_transitions.item_transform(scope_key, *item_key)
                        {
                            if !tr.is_spatial_identity() {
                                let affine = tr.to_affine_around_rect(rect);
                                self.collector
                                    .push_transform(unbound_gpu::GpuTransform::from_affine(affine));
                                pushed_transform = true;
                            }
                            if (tr.opacity - 1.0).abs() > 1e-4 {
                                self.collector.push_opacity(tr.opacity);
                                pushed_opacity = true;
                                opacity_value = tr.opacity;
                            }
                        }
                        active_lt_items.push(ActiveLayoutTransitionItemEmit {
                            scope_key,
                            scope_origin,
                            item_key: *item_key,
                            item_world_rect: rect,
                            pushed_transform,
                            pushed_opacity,
                            opacity_value,
                            prims_start,
                            canvas_start,
                        });
                    }
                }
                WidgetSpec::LayoutTransitionItemEnd { item_key } => {
                    if let Some(pos) = active_lt_items
                        .iter()
                        .rposition(|it| it.item_key == *item_key)
                    {
                        let item = active_lt_items.remove(pos);
                        if item.pushed_opacity {
                            self.collector.pop_opacity();
                        }
                        if item.pushed_transform {
                            self.collector.pop_transform();
                        }
                        // 仅在启用退场、策略开启且非抑制态时采集只读 Ghost 图元快照，热路径直接短路零冗余克隆。
                        if self
                            .layout_transitions
                            .should_capture_ghosts(item.scope_key)
                        {
                            let prim_slice = &self.collector.primitives[item.prims_start..];
                            let canvas_slice =
                                &self.collector.canvas_primitives[item.canvas_start..];
                            self.layout_transitions.capture_item_snapshot(
                                item.scope_key,
                                item.item_key,
                                item.scope_origin,
                                item.item_world_rect,
                                prim_slice,
                                canvas_slice,
                                item.opacity_value,
                            );
                        }
                    }
                }
                WidgetSpec::VideoSurface(..) => self.emit_video_surface(entry, ctx),
                WidgetSpec::SettingsPreviewCard(..) => self.emit_settings_preview_card(entry, ctx),
                WidgetSpec::CustomViewport(..) => self.emit_custom_viewport(entry, ctx),
                WidgetSpec::CustomLayoutWidget { .. } => self.emit_custom_layout_widget(entry, ctx),
                WidgetSpec::TreeView(..) => self.emit_tree_view(entry, ctx),
                WidgetSpec::DagTable(..) => self.emit_dag_table(entry, ctx),
                WidgetSpec::InlineBadgeStrip(..) => self.emit_inline_badge_strip(entry, ctx),
                WidgetSpec::ColumnHeaderBar(..) => self.emit_column_header_bar(entry, ctx),
                WidgetSpec::Minimap { .. } => self.emit_minimap(entry, ctx),
                WidgetSpec::TooltipShell { .. } => self.emit_tooltip_shell(entry, ctx),
                WidgetSpec::ContextMenu(..) => self.emit_context_menu(entry, ctx),
                WidgetSpec::CommandPalette(..) => self.emit_command_palette(entry, ctx),
                WidgetSpec::BoxSurface { .. } => self.emit_box_surface(entry, ctx),
                WidgetSpec::BoxOutline { .. } => self.emit_box_outline(entry, ctx),
                WidgetSpec::InteractiveHit { .. } => self.emit_interactive_hit(entry, ctx),
                WidgetSpec::CanvasDrawList { .. } => self.emit_canvas_draw_list(entry, ctx),
                WidgetSpec::CanvasTileLayer { .. } => self.emit_canvas_tile_layer(entry, ctx),
                WidgetSpec::ScrollScopeBegin(..) => self.emit_scroll_scope_begin(entry, ctx),
                WidgetSpec::VirtualViewportScopeBegin { .. } => {
                    self.emit_virtual_viewport_scope_begin(entry, ctx)
                }
                WidgetSpec::ClipScopeBegin { radii, kind } => {
                    let mut clip = GpuClipNode::from_aabb(rect.to_min_max_array());
                    let packed = radii.map(|r| unbound_math::f32_to_f16(r.max(0.0)));
                    if packed != [0; 4] {
                        clip.rounded_clip_0 = rect.to_center_half();
                        clip.radii_0 = packed;
                    }
                    self.collector.push_clip_with_kind(clip, rect, *kind);
                }
                WidgetSpec::ClipScopeEnd => {
                    self.collector.pop_clip();
                }
                WidgetSpec::ScrollScopeEnd => {
                    self.collector.pop_transform();
                    self.collector.pop_clip();
                }
                WidgetSpec::VirtualViewportScopeEnd => {
                    self.collector.pop_clip();
                }
                WidgetSpec::FocusScopeBegin(scope) => {
                    self.collector.begin_focus_scope(*scope);
                    self.collector
                        .record_self_focusable_scope_rect(*scope, rect);
                    focus_scope_passthrough_stack.push(scope.input_passthrough);
                    if scope.input_passthrough {
                        passthrough_scope_depth = passthrough_scope_depth.saturating_add(1);
                        if scope.id.raw() != 0 {
                            self.input_passthrough_nodes.insert(scope.id.raw());
                        }
                    }
                }
                WidgetSpec::FocusScopeEnd => {
                    self.collector.end_focus_scope();
                    if focus_scope_passthrough_stack.pop().unwrap_or(false) {
                        passthrough_scope_depth = passthrough_scope_depth.saturating_sub(1);
                    }
                }
                WidgetSpec::RawOutput(out) => {
                    let mut cloned = (**out).clone();
                    if !active_overlay_lt_groups.is_empty() && !cloned.overlays.is_empty() {
                        self.overlay_motion
                            .apply_to_widget_overlays(&mut cloned, self.ctx.motion_policy);
                        let mut matched_waves = Vec::new();
                        for &(_, overlay_key, _, _) in &active_overlay_lt_groups {
                            if let Some((overlay_bounds, slide_sample)) =
                                crate::layout_transition::LayoutTransitionRuntime::inspect_widget_overlay(
                                    &cloned,
                                    overlay_key,
                                )
                            {
                                matched_waves.push((overlay_key, overlay_bounds, slide_sample));
                            }
                        }
                        let prims_start = self.collector.primitives.len();
                        self.collector.push(entry.key, cloned);
                        let prims_end = self.collector.primitives.len();
                        for (overlay_key, overlay_bounds, slide_sample) in matched_waves {
                            self.layout_transitions
                                .record_overlay_wave(crate::OverlayFlipWave {
                                    overlay_key,
                                    prims_start,
                                    prims_end,
                                    overlay_bounds,
                                    slide_sample,
                                });
                        }
                    } else {
                        self.collector.push(entry.key, cloned);
                    }
                }
                WidgetSpec::MarqueeOverlay { .. } => self.emit_marquee_overlay(entry, ctx),
                WidgetSpec::SurfaceChrome(_) => self.emit_surface_chrome(entry, ctx),
                WidgetSpec::TextInline { .. } => self.emit_text_inline(entry, ctx),
                WidgetSpec::TitleBarSlotShield => {
                    pending_slot_shields.push((entry.key, rect));
                }
                WidgetSpec::RichTextLine(..) => self.emit_rich_text_line(entry, ctx),
                WidgetSpec::Text { .. } => self.emit_text(entry, ctx),
            }
            if node_transform_pushed {
                self.collector.pop_transform();
            }
            if is_tooltip_entry {
                // 强制守住 ADR-0030 纯展示契约：Tooltip 浮层及其所有富内容子组件
                // 绝不拦截指针命中、绝不进入键盘焦点顺序。
                self.collector.end_focus_scope();
                self.collector.regions.truncate(regions_before);
                self.collector.hit_owners.truncate(hit_owners_before);
            }
            if capture_exploded_layers {
                let prims_after = self.collector.primitives.len();
                let canvas_after = self.collector.canvas_primitives.len();
                let regions_after = self.collector.regions.len();
                if prims_after > prims_before
                    || canvas_after > canvas_before
                    || regions_after > regions_before
                {
                    let depth = self.world.get(entry.node).map(|n| n.depth).unwrap_or(0);
                    let tag = crate::exploded_view::RawLayerTag {
                        z_band: unbound_devtools::ExplodedZBand::from_z(entry.z_base),
                        z_base: entry.z_base,
                        depth,
                        node: entry.node,
                    };
                    if prims_after > prims_before {
                        self.exploded_raw_prim_tags.resize(prims_after, tag);
                    }
                    if canvas_after > canvas_before {
                        self.exploded_raw_canvas_tags.resize(canvas_after, tag);
                    }
                    if regions_after > regions_before {
                        self.exploded_raw_region_tags.resize(regions_after, tag);
                    }
                }
            }
        }
        self.collector.set_active_z_guard(None);
        self.layout_transitions.end_reconcile_frame();
        let post_menu_prims_before = self.collector.primitives.len();
        let post_menu_regions_before = self.collector.regions.len();
        self.pending_select_commits.clear();
        // 内置文本右键菜单与上下文菜单提示须在 `overlay_motion.end_frame_and_replay` 前完成发射，
        // 确保其 `panel_key` 正确计入 `seen_this_frame`，避免被帧尾误回收或每帧重播。
        self.emit_builtin_text_context_menu(raster_scale);
        self.emit_active_context_menu_tooltip();
        let _replayed_ghosts = self.overlay_motion.end_frame_and_replay(
            &mut self.collector,
            self.ctx.motion_policy,
            unbound_anim::PresenceSuppressionReason::NONE,
        );
        self.replay_and_capture_split_pane_ghosts();
        if self.layout_transitions.has_active_animations()
            || self.overlay_motion.has_active_animations()
        {
            self.animation_demand
                .borrow_mut()
                .request(crate::AnimationDemand::Continuous);
        }
        if capture_exploded_layers {
            let post_prims_after = self.collector.primitives.len();
            let post_regions_after = self.collector.regions.len();
            let popup_tag = crate::exploded_view::RawLayerTag {
                z_band: unbound_devtools::ExplodedZBand::Popup,
                z_base: LayerTier::TRANSIENT_POPUP_BASE,
                depth: 0,
                node: unbound_world::no_node(),
            };
            if post_prims_after > post_menu_prims_before {
                self.exploded_raw_prim_tags
                    .resize(post_prims_after, popup_tag);
            }
            if post_regions_after > post_menu_regions_before {
                self.exploded_raw_region_tags
                    .resize(post_regions_after, popup_tag);
            }
        }
        for stale_key in self.registered_address_bar_overlays.drain() {
            if !self.frame_address_bar_overlays.contains(&stale_key) {
                self.overlays.unregister_layer_overlay(stale_key);
            }
        }
        core::mem::swap(
            &mut self.registered_address_bar_overlays,
            &mut self.frame_address_bar_overlays,
        );
        self.caret_blink.end_frame(self.ctx.window_focused);
        self.finalize_title_bar_slot_shields(&pending_slot_shields);
        self.finalize_scroll_areas_and_overlays();
        // 将 LayerAllocator 裁决出的同级非重叠共享 split_z 应用到 BackdropRequest.z（不篡改图元 packed_z），
        // 并在统计前执行 MAX_BACKDROP_TIERS (4) 预算收口，确保 last_frame_split_z_tiers 与实际提交一致。
        if !self.pending_backdrop_split_z.is_empty() {
            for backdrop in &mut self.collector.backdrops {
                if let Some(&split_z) = self.pending_backdrop_split_z.get(&backdrop.node) {
                    backdrop.z = split_z;
                }
            }
        }
        // 单源预算仲裁（ADR-0147 / #2361）：`MAX_BACKDROP_TIERS = 4` 仅在 `LayerAllocator` 执行降级仲裁；
        // 下游不再静默调用 `enforce_backdrop_tier_budget()` 截断，仅以 `debug_assert!` 暴露上游超限。
        let mut allocator_split_z: Vec<u16> = self
            .pending_backdrop_split_z
            .values()
            .copied()
            .filter(|&z| z > 0)
            .collect();
        allocator_split_z.sort_unstable();
        allocator_split_z.dedup();
        debug_assert!(
            allocator_split_z.len() <= unbound_gpu::MAX_BACKDROP_TIERS,
            "LayerAllocator produced {} distinct split_z tiers (> MAX_BACKDROP_TIERS={}): {allocator_split_z:?}",
            allocator_split_z.len(),
            unbound_gpu::MAX_BACKDROP_TIERS
        );
        // 统计本帧提交至 GPU 的唯一 split_z 层级数，供同级合批确定性门禁断言。
        let mut unique_split_z: Vec<u16> = self
            .collector
            .backdrops
            .iter()
            .filter_map(|b| (b.z > 0).then_some(b.z))
            .collect();
        unique_split_z.sort_unstable();
        unique_split_z.dedup();
        if unique_split_z.len() > unbound_gpu::MAX_BACKDROP_TIERS {
            tracing::warn!(
                tiers = unique_split_z.len(),
                max_tiers = unbound_gpu::MAX_BACKDROP_TIERS,
                ?unique_split_z,
                "Raw backdrop split_z tiers exceeded MAX_BACKDROP_TIERS prior to end-of-frame budget pass"
            );
        }
        self.last_frame_split_z_tiers = unique_split_z.len();
        #[cfg(debug_assertions)]
        for overflow in self.collector.layer_tier_overflows() {
            tracing::warn!(
                key = overflow.key,
                band = ?overflow.band,
                z_base = overflow.z_base,
                attempted_z = overflow.attempted_z,
                clamped_z = overflow.clamped_z,
                "LayerTier upper-bound overflow clamped"
            );
        }
        self.pending = pending;
    }

    /// 帧尾重放活跃的对称可折叠分栏 / 动态多栏只读退场与方向切换 Ghost 快照，
    /// 并采集本帧存活槽位的真实 `(bounds, primitives)` 供下一帧关闭或方向切换复用。
    fn replay_and_capture_split_pane_ghosts(&mut self) {
        let (collapsible_snaps, dynamic_snaps) = {
            let mut anims = self.active_content_animations.borrow_mut();
            (
                core::mem::take(&mut anims.collapsible_split_snapshots),
                core::mem::take(&mut anims.dynamic_split_snapshots),
            )
        };
        if collapsible_snaps.is_empty() && dynamic_snaps.is_empty() {
            return;
        }
        let policy = self.ctx.motion_policy;
        let prim_union_rect = |slice: &[unbound_gpu::data::GpuPrimitiveInstance],
                               fallback: Rect| {
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for p in slice {
                if p.size[0] <= 0.0 || p.size[1] <= 0.0 {
                    continue;
                }
                min_x = min_x.min(p.local_pos[0]);
                min_y = min_y.min(p.local_pos[1]);
                max_x = max_x.max(p.local_pos[0] + p.size[0]);
                max_y = max_y.max(p.local_pos[1] + p.size[1]);
            }
            if min_x.is_finite() && min_y.is_finite() && max_x > min_x && max_y > min_y {
                Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
            } else {
                fallback
            }
        };

        let mut store = self.widget_state.borrow_mut();
        for (effective_key, slot_key, fallback_bounds, z_base) in collapsible_snaps {
            let Some(st) = store.get_mut::<crate::CollapsiblePaneRuntimeState>(effective_key)
            else {
                continue;
            };
            // 1. 重放关闭退场 Ghost（仅当真实子树已卸载且退场活跃时重放，严防双影）。
            if st.is_ghost_exiting() && st.ghost_payload().is_active() {
                let op = st.ghost_exit_opacity(policy);
                crate::presence::replay_ghost_payload_into_collector(
                    &mut self.collector,
                    st.ghost_payload(),
                    z_base,
                    op,
                );
            }
            // 2. 重放方向切换 CrossFade 退场 Ghost。
            if st.is_orientation_fading() && st.orientation_fade().outgoing_ghost().is_active() {
                let op = st.orientation_fade().outgoing_opacity();
                crate::presence::replay_ghost_payload_into_collector(
                    &mut self.collector,
                    st.orientation_fade().outgoing_ghost(),
                    z_base,
                    op,
                );
            }
            // 3. 采集本帧槽位真实图元切片与边界矩形供下帧关闭/方向切换复用。
            if let Some(&(start, end)) = self.collector.node_spans.get(&slot_key) {
                let s = (start as usize).min(self.collector.primitives.len());
                let e = (end as usize).min(self.collector.primitives.len());
                if e > s {
                    let slice = &self.collector.primitives[s..e];
                    let bounds = prim_union_rect(slice, fallback_bounds);
                    st.record_slot_snapshot_with_payloads(bounds, slice, &self.collector.payloads);
                }
            }
        }

        for snap in dynamic_snaps {
            let crate::DynamicSplitSnapshotEntry {
                effective_key,
                container_key,
                container_policy,
                pane_meta,
                z_base,
            } = snap;
            let Some(st) = store.get_mut::<crate::DynamicSplitPanesRuntimeState>(effective_key)
            else {
                continue;
            };
            // 1. 重放被移除分栏的只读 Ghost 退场载荷。
            for exiting in st.exiting_panes() {
                if !exiting.ghost.is_active() {
                    continue;
                }
                let sample = exiting.motion.sample(
                    unbound_anim::MotionCategory::LayoutTransition,
                    unbound_anim::MotionCategory::SurfaceFade,
                    policy,
                );
                crate::presence::replay_ghost_payload_into_collector(
                    &mut self.collector,
                    &exiting.ghost,
                    z_base,
                    sample.opacity,
                );
            }
            // 2. 重放方向切换 CrossFade 退场 Ghost。
            if st.orientation_fade().is_active()
                && st.orientation_fade().outgoing_ghost().is_active()
            {
                let op = st.orientation_fade().outgoing_opacity();
                crate::presence::replay_ghost_payload_into_collector(
                    &mut self.collector,
                    st.orientation_fade().outgoing_ghost(),
                    z_base,
                    op,
                );
            }
            // 3. 采集容器及每个存活分栏槽位的真实边界矩形与只读图元切片。
            if let Some(&(start, end)) = self.collector.node_spans.get(&container_key) {
                let s = (start as usize).min(self.collector.primitives.len());
                let e = (end as usize).min(self.collector.primitives.len());
                if e > s {
                    let slice = &self.collector.primitives[s..e];
                    let bounds = prim_union_rect(slice, Rect::ZERO);
                    st.record_container_snapshot_with_payloads(
                        bounds,
                        slice,
                        &self.collector.payloads,
                        container_policy,
                    );
                }
            }
            for (pane_key, pane_policy) in pane_meta {
                if let Some(&(start, end)) = self.collector.node_spans.get(&pane_key) {
                    let s = (start as usize).min(self.collector.primitives.len());
                    let e = (end as usize).min(self.collector.primitives.len());
                    if e > s {
                        let slice = &self.collector.primitives[s..e];
                        let bounds = prim_union_rect(slice, Rect::ZERO);
                        st.record_pane_snapshot_with_payloads(
                            pane_key,
                            bounds,
                            slice,
                            &self.collector.payloads,
                            pane_policy,
                        );
                    }
                }
            }
        }
    }
}
