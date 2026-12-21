//! lang-allow: 中文注释与文档
//! `AppRuntime` 的 `scroll` 域实现。

use crate::AppEvent;
use crate::AppRuntime;
use crate::Application;
use crate::DirtyFlags;
use crate::EdgeAutoScrollLease;
use crate::LogicalScrollSource;
use crate::LogicalViewportArea;
use crate::MAX_BUBBLE_DEPTH;
use crate::ScrollCommand;
use crate::WidgetSpec;
use crate::keyboard_dispatch;
use crate::scrollbar_is_hovered;
use crate::scrollbar_thumb_rect_for;
use crate::scrollbar_track_rect_for;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use unbound_abi::NodeFlags;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_world::NodeId;

/// 滚轮与中键自动滚动共用的遮挡判定结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct WheelOcclusion {
    /// 是否被顶层边界、不透明覆盖层或 `PORTAL_LAYER` 遮挡。
    pub(crate) blocked: bool,
    /// 目标滚动区是否位于 Portal / 活跃浮层子树内。
    pub(crate) in_portal: bool,
}

/// 物理滚动区（[`unbound_widgets::ScrollableArea`]）与虚拟逻辑视口（[`LogicalViewportArea`]）
/// 统一适配接缝（ADR-0166）。
///
/// 两者共享稳定的 `area.id` 状态键，并在滚轮分发、拖拽查询、键盘翻页与自动 `BringIntoView`
/// 中通过单一 `ScrollTarget` 列表按 `(layer, z)` 顺序统一派发。
#[derive(Clone, Debug)]
pub(crate) enum ScrollTarget {
    Physical(unbound_widgets::ScrollableArea),
    Logical(LogicalViewportArea),
}

impl ScrollTarget {
    /// 稳定滚动状态键（物理与逻辑均保留各自 `area.id` 不变）。
    #[inline]
    pub(crate) fn id(&self) -> u64 {
        match self {
            Self::Physical(area) => area.id,
            Self::Logical(area) => area.id,
        }
    }

    /// 视口屏幕裁剪矩形（逻辑像素）。
    #[inline]
    pub(crate) fn viewport(&self) -> Rect {
        match self {
            Self::Physical(area) => area.viewport,
            Self::Logical(area) => area.viewport,
        }
    }

    /// 统一滚动轴向视图。
    #[inline]
    pub(crate) fn axis(&self) -> unbound_widgets::ScrollAxis {
        match self {
            Self::Physical(area) => area.axis,
            Self::Logical(area) => match area.axis {
                unbound_widgets::ScrollbarAxis::Vertical => unbound_widgets::ScrollAxis::Vertical,
                unbound_widgets::ScrollbarAxis::Horizontal => {
                    unbound_widgets::ScrollAxis::Horizontal
                }
            },
        }
    }

    /// 命中层编码。
    #[inline]
    pub(crate) fn layer(&self) -> unbound_input::HitLayer {
        match self {
            Self::Physical(area) => area.layer,
            Self::Logical(area) => area.layer,
        }
    }

    /// 可选宿主世界树节点（供合成 `area.id` 沿父链反向查找）。
    #[inline]
    pub(crate) fn host_node(&self) -> Option<NodeId> {
        match self {
            Self::Physical(area) => area.host_node,
            Self::Logical(_) => None,
        }
    }

    /// 滚轮越界冒泡策略（`Auto` 继续冒泡，`Contain` 在边界硬停）。
    #[inline]
    pub(crate) fn overscroll_behavior(&self) -> unbound_widgets::OverscrollBehavior {
        match self {
            Self::Physical(area) => area.overscroll_behavior,
            Self::Logical(area) => area.overscroll_behavior,
        }
    }

    /// 滚动条可见性策略。
    #[inline]
    pub(crate) fn scrollbar_visibility(&self) -> unbound_widgets::ScrollBarVisibility {
        match self {
            Self::Physical(area) => area.scrollbar_visibility,
            Self::Logical(area) => area.scrollbar_visibility,
        }
    }

    /// 判断 `target` 是否为当前滚动目标任意启用轴的滑块或轨道命中热区。
    #[inline]
    pub(crate) fn matches_scrollbar_node(&self, target: u64) -> bool {
        let axis = self.axis();
        let id = self.id();
        (axis.vertical()
            && (target
                == unbound_widgets::scrollbar_thumb_node(
                    id,
                    unbound_widgets::ScrollbarAxis::Vertical,
                )
                || target
                    == unbound_widgets::scrollbar_track_node(
                        id,
                        unbound_widgets::ScrollbarAxis::Vertical,
                    )))
            || (axis.horizontal()
                && (target
                    == unbound_widgets::scrollbar_thumb_node(
                        id,
                        unbound_widgets::ScrollbarAxis::Horizontal,
                    )
                    || target
                        == unbound_widgets::scrollbar_track_node(
                            id,
                            unbound_widgets::ScrollbarAxis::Horizontal,
                        )))
    }

    /// 查询该滚动目标当前是否处于滑块拖拽态。
    #[inline]
    pub(crate) fn is_scrollbar_dragging(&self, store: &crate::WidgetStateStore) -> bool {
        match self {
            Self::Physical(area) => store
                .get::<unbound_widgets::ScrollState>(area.id)
                .is_some_and(|st| st.dragging().is_some()),
            Self::Logical(area) => store
                .get::<unbound_widgets::LogicalScrollbar>(area.id)
                .is_some_and(unbound_widgets::LogicalScrollbar::is_dragging),
        }
    }

    /// 计算逻辑视口沿活动轴的最大可滚动像素距离（`f64` 精度；不可滚动或物理目标返回 `None`）。
    #[inline]
    pub(crate) fn logical_max_scroll_px(&self) -> Option<f64> {
        let Self::Logical(area) = self else {
            return None;
        };
        if area.viewport.is_empty()
            || !area.viewport_fraction.is_finite()
            || area.viewport_fraction <= 0.0
            || area.viewport_fraction >= 1.0
        {
            return None;
        }
        let vp_len = match area.axis {
            unbound_widgets::ScrollbarAxis::Vertical => f64::from(area.viewport.size.y),
            unbound_widgets::ScrollbarAxis::Horizontal => f64::from(area.viewport.size.x),
        };
        if vp_len <= 0.0 {
            return None;
        }
        let max_px = vp_len * (1.0 - area.viewport_fraction) / area.viewport_fraction;
        (max_px.is_finite() && max_px > 0.0).then_some(max_px)
    }

    /// 判断逻辑视口沿 `delta_px` 是否尚有可消费的滚动余量（用于 `overscroll_behavior` 链式冒泡）。
    #[inline]
    pub(crate) fn logical_can_scroll_delta(&self, delta_px: Vec2) -> bool {
        let Self::Logical(area) = self else {
            return false;
        };
        if self.logical_max_scroll_px().is_none() {
            return false;
        }
        let axis_delta = match area.axis {
            unbound_widgets::ScrollbarAxis::Vertical => delta_px.y,
            unbound_widgets::ScrollbarAxis::Horizontal => delta_px.x,
        };
        const RATIO_EPS: f64 = 1e-9;
        if axis_delta > 0.01 {
            area.scroll_ratio < 1.0 - RATIO_EPS
        } else if axis_delta < -0.01 {
            area.scroll_ratio > RATIO_EPS
        } else {
            false
        }
    }
}

impl<A: Application> AppRuntime<A> {
    /// 计算滚动目标节点在世界树中的祖先深度（根为 `0`，未挂载返回 `0`）。
    fn scroll_target_tree_depth(&self, area_id: u64, host_node: Option<NodeId>) -> u16 {
        let start = host_node
            .filter(|id| self.world.get(*id).is_some())
            .or_else(|| self.node_keys.get(&area_id).copied())
            .or_else(|| self.world.find_key(area_id));
        let Some(mut cur) = start else {
            return 0;
        };
        let mut depth: u16 = 0;
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(data) = self.world.get(cur) else {
                break;
            };
            if data.parent == cur {
                break;
            }
            cur = data.parent;
            depth = depth.saturating_add(1);
        }
        depth
    }

    /// 将活跃的物理滚动区与虚拟逻辑视口合并为单一 `ScrollTarget` 列表，
    /// 按 `(layer, tree_depth, z)` 自顶向下（先浮层/内层后代、后背景/外层祖先）排序。
    pub(crate) fn scroll_targets_top_to_bottom(&self) -> Vec<ScrollTarget> {
        let mut targets =
            Vec::with_capacity(self.scroll_areas.len() + self.logical_viewports.len());
        for (idx, area) in self.logical_viewports.iter().enumerate() {
            let depth = self.scroll_target_tree_depth(area.id, None);
            targets.push((
                area.layer,
                depth,
                area.z,
                true,
                idx,
                ScrollTarget::Logical(area.clone()),
            ));
        }
        for (idx, area) in self.scroll_areas.iter().enumerate() {
            let depth = self.scroll_target_tree_depth(area.id, area.host_node);
            targets.push((
                area.layer,
                depth,
                area.z,
                false,
                idx,
                ScrollTarget::Physical(area.clone()),
            ));
        }
        targets.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| b.3.cmp(&a.3))
                .then_with(|| b.4.cmp(&a.4))
        });
        targets.into_iter().map(|t| t.5).collect()
    }
    /// 依据当前帧 `pending` 中的 `ScrollScopeBegin` 实时读取 `ScrollState::offset()`（ADR-0057），
    /// 供 DevTools 单一屏幕几何投影 [`inspector::NodeScreenGeometry`] 复用。
    pub(crate) fn collect_scroll_offsets(&self) -> FxHashMap<NodeId, Vec2> {
        let mut offsets: FxHashMap<NodeId, Vec2> = FxHashMap::default();
        let store = self.widget_state.borrow();
        for entry in &self.pending {
            if let WidgetSpec::ScrollScopeBegin(spec) = &entry.spec
                && let Some(st) = store.get::<unbound_widgets::ScrollState>(spec.scroll_key)
            {
                let offset = st.offset();
                if offset.x.abs() > 1e-4 || offset.y.abs() > 1e-4 {
                    offsets.insert(entry.node, offset);
                }
            }
        }
        offsets
    }

    /// 判断指定滚动区域的垂直或水平滚动条轨道/滑块当前是否被指针悬停。
    #[must_use]
    pub fn is_scrollbar_hovered(&self, key: u64) -> bool {
        let store = self.widget_state.borrow();
        scrollbar_is_hovered(
            &self.scroll_areas,
            &store,
            self.ctx.hovered,
            self.ctx.pointer,
            key,
        )
    }

    /// 查询指定滚动区域在给定坐标轴上的可见滚动条轨道矩形（隐藏或未溢出时返回 `None`）。
    #[must_use]
    pub fn scrollbar_track_rect(
        &self,
        key: u64,
        axis: unbound_widgets::ScrollbarAxis,
    ) -> Option<Rect> {
        let store = self.widget_state.borrow();
        scrollbar_track_rect_for(&self.scroll_areas, &store, key, axis)
    }

    /// 查询指定滚动区域在给定坐标轴上的可见滚动条滑块命中矩形（隐藏或未溢出时返回 `None`）。
    #[must_use]
    pub fn scrollbar_thumb_rect(
        &self,
        key: u64,
        axis: unbound_widgets::ScrollbarAxis,
    ) -> Option<Rect> {
        let store = self.widget_state.borrow();
        scrollbar_thumb_rect_for(&self.scroll_areas, &store, key, axis)
    }

    /// 查询当前是否任意运行时托管的物理滚动区或虚拟视口正处于滚动条滑块拖拽态。
    #[must_use]
    pub fn is_any_scrollbar_dragging(&self) -> bool {
        let store = self.widget_state.borrow();
        self.scroll_targets_top_to_bottom()
            .iter()
            .any(|target| target.is_scrollbar_dragging(&store))
    }

    /// 判断节点 `key`（或其祖先）是否显式声明 `NodeFlags::PORTAL_ROOT` 或归属活跃 `OverlayStack`。
    pub(crate) fn is_node_explicit_portal_or_overlay(&self, key: u64) -> bool {
        if key == 0 {
            return false;
        }
        if self.overlays.stack().contains(key) {
            return true;
        }
        let Some(mut cur) = self
            .node_keys
            .get(&key)
            .copied()
            .or_else(|| self.world.find_key(key))
        else {
            return false;
        };
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(d) = self.world.get(cur) else {
                break;
            };
            if d.desc.has(NodeFlags::PORTAL_ROOT) || self.overlays.stack().contains(d.desc.key) {
                return true;
            }
            if d.parent == cur {
                break;
            }
            cur = d.parent;
        }
        false
    }

    /// 判断节点 `area_id`（或其 `host_node`）是否位于 Portal / 活跃浮层子树内。
    pub(crate) fn is_scroll_area_in_portal(
        &self,
        area_id: u64,
        host_node: Option<NodeId>,
        area_layer: unbound_input::HitLayer,
    ) -> bool {
        if area_layer.is_portal_blocking() {
            return true;
        }
        let start_node = host_node
            .filter(|id| self.world.get(*id).is_some())
            .or_else(|| self.node_keys.get(&area_id).copied())
            .or_else(|| self.world.find_key(area_id));
        let Some(mut cur) = start_node else {
            return false;
        };
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(d) = self.world.get(cur) else {
                break;
            };
            if d.desc.has(NodeFlags::PORTAL_ROOT) || self.overlays.stack().contains(d.desc.key) {
                return true;
            }
            if d.parent == cur {
                break;
            }
            cur = d.parent;
        }
        false
    }

    /// 唯一滚轮与中键自动滚动遮挡判定入口（同时支持 `area_id` 与 `host_node` 双键匹配）。
    ///
    /// 返回 `(blocked, in_portal)`：
    /// - `blocked`: 是否被顶层 `STOP_WHEEL_BUBBLE` / 浮层边界、不透明窗口内容覆盖层或阻塞型浮层遮挡；
    /// - `in_portal`: 目标滚动区是否位于 Portal / 活跃浮层子树内（用于边界处的模态滚轮隔离）。
    pub(crate) fn resolve_wheel_occlusion(
        &self,
        area_id: u64,
        host_node: Option<NodeId>,
        area_layer: unbound_input::HitLayer,
        pos: Vec2,
        exploded_wheel_resolved: bool,
    ) -> WheelOcclusion {
        let top_hit_wheel_path = if exploded_wheel_resolved {
            self.router.pick_resolved(pos)
        } else {
            self.router.pick(pos)
        }
        .map(|hit| hit.node)
        .filter(|top| self.resolves_to_world_node(*top))
        .map(|top| self.ancestors_for_wheel(top));
        let host_key = host_node
            .and_then(|nid| self.world.get(nid))
            .map(|d| d.desc.key)
            .filter(|&k| k != 0);
        let in_portal = self.is_scroll_area_in_portal(area_id, host_node, area_layer);
        if top_hit_wheel_path
            .as_ref()
            .and_then(|path| path.last())
            .is_some_and(|boundary| self.is_key_wheel_bubble_boundary(*boundary))
            && top_hit_wheel_path.as_ref().is_some_and(|path| {
                !path.contains(&area_id) && host_key.is_none_or(|hk| !path.contains(&hk))
            })
        {
            return WheelOcclusion {
                blocked: true,
                in_portal,
            };
        }
        let overlay_blocks = self.window_content_overlay.blocks_workspace_wheel(pos);
        // `PageChrome` 默认非阻塞，仅当节点显式带 `PORTAL_ROOT` 或归属 `OverlayStack` 时升级为阻塞。
        let has_portal_layer = overlay_blocks
            || self.router.regions().iter().any(|r| {
                (r.layer.is_portal_blocking()
                    || (r.layer == unbound_input::HitLayer::PageChrome
                        && self.is_node_explicit_portal_or_overlay(r.node)))
                    && r.bounds.contains_point(pos)
                    && !self.is_node_in_non_blocking_overlay(r.node)
            });
        WheelOcclusion {
            blocked: has_portal_layer && !in_portal,
            in_portal,
        }
    }

    /// 判断目标滚动区域（或其 `host_node`）是否位于模态 Portal 边界内。
    ///
    /// 严格对齐 Q3=A：非模态浮层（Popover/Menu/Flyout）不因 `in_portal` 强制硬停，
    /// 仅在 `ModalStack`、显式 `OverlayKind::Modal` 或 `NodeFlags::MODAL` 边界内硬停。
    pub(crate) fn is_scroll_target_modal_portal_boundary(
        &self,
        area_id: u64,
        host_node: Option<NodeId>,
        area_layer: unbound_input::HitLayer,
    ) -> bool {
        if area_layer == unbound_input::HitLayer::ModalStack {
            return true;
        }
        let is_modal_overlay_key =
            |key: u64| {
                self.overlays.stack().entries().iter().any(|entry| {
                    entry.node == key && entry.kind == unbound_widgets::OverlayKind::Modal
                })
            };
        if area_id != 0 && is_modal_overlay_key(area_id) {
            return true;
        }
        let start_node = host_node
            .filter(|id| self.world.get(*id).is_some())
            .or_else(|| self.node_keys.get(&area_id).copied())
            .or_else(|| self.world.find_key(area_id));
        let Some(mut cur) = start_node else {
            return false;
        };
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(d) = self.world.get(cur) else {
                break;
            };
            if is_modal_overlay_key(d.desc.key) {
                return true;
            }
            if d.parent == cur {
                break;
            }
            cur = d.parent;
        }
        false
    }

    /// 判断目标 `ScrollableArea` 在 `pos` 处是否被覆盖层或阻塞型浮层遮挡。
    pub(crate) fn is_scroll_area_blocked_by_overlay(
        &self,
        area: &unbound_widgets::ScrollableArea,
        pos: Vec2,
    ) -> bool {
        self.resolve_wheel_occlusion(area.id, area.host_node, area.layer, pos, false)
            .blocked
    }

    /// 获取当前帧所有活跃滚动区域的 `(scroll_key, viewport_rect, content_size, vertical)` 清单。
    /// 返回本帧注册的全部可滚动区域（按绘制顺序排列）。
    #[must_use]
    pub fn scroll_areas(&self) -> &[unbound_widgets::ScrollableArea] {
        &self.scroll_areas
    }

    /// 显式标记指定持久化滚动区异步内容已就绪，允许票据在下一帧立即落位。
    pub fn mark_scroll_content_ready(&mut self, key: &unbound_widgets::PersistKey) {
        self.scroll_persistence.mark_content_ready(key);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// 按业务锚点覆写待恢复票据的目标偏移。
    pub fn override_pending_scroll_target(
        &mut self,
        key: &unbound_widgets::PersistKey,
        offset: Vec2,
    ) {
        self.scroll_persistence.override_target(key, offset);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// 按逻辑锚点覆写虚拟视口待恢复票据的目标 `f64` 滚动比例。
    pub fn override_pending_logical_scroll_ratio(
        &mut self,
        key: &unbound_widgets::PersistKey,
        ratio: f64,
    ) {
        self.scroll_persistence.override_logical_ratio(key, ratio);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// 查询指定持久化键是否仍有尚未落位的延迟恢复票据。
    #[must_use]
    pub fn has_pending_scroll_restore(&self, key: &unbound_widgets::PersistKey) -> bool {
        self.scroll_persistence.has_pending_ticket(key)
    }

    /// 兼容视图：以旧版四元组形式返回当前可滚动区域列表。
    #[must_use]
    pub fn scroll_regions(&self) -> Vec<(u64, Rect, Vec2, bool)> {
        self.scroll_areas
            .iter()
            .map(|a| (a.id, a.viewport, a.content_size, a.axis.vertical()))
            .collect()
    }

    /// 查询当前是否处于浏览器风格鼠标中键自动滚动会话中。
    #[must_use]
    pub const fn is_auto_scrolling(&self) -> bool {
        self.auto_scroll.is_some()
    }

    /// 查询当前自动滚动锚点坐标（未激活时返回 `None`）。
    #[must_use]
    pub fn auto_scroll_anchor(&self) -> Option<Vec2> {
        self.auto_scroll.map(|s| s.anchor)
    }

    /// 配置指定滚动容器是否允许鼠标中键自动滚动（默认允许）。
    pub fn set_scroll_view_auto_scroll(&mut self, scroll_key: u64, enabled: bool) {
        if enabled {
            self.auto_scroll_disabled.remove(&scroll_key);
        } else {
            self.auto_scroll_disabled.insert(scroll_key);
            if self
                .auto_scroll
                .is_some_and(|session| session.scroll_key == scroll_key)
            {
                self.exit_auto_scroll();
            }
        }
    }

    pub(crate) fn is_auto_scrolling_moving(&self) -> bool {
        let Some(session) = self.auto_scroll else {
            return false;
        };
        let (vel, _) = unbound_widgets::compute_auto_scroll_velocity(
            session.pointer - session.anchor,
            session.axes,
        );
        vel.length_squared() > 0.0
    }

    /// 直接设置或更新运行时边缘自动滚动租约。
    pub fn set_edge_autoscroll(&mut self, lease: Option<EdgeAutoScrollLease>) {
        self.edge_autoscroll = lease;
        self.ctx.edge_autoscroll = lease;
        self.ctx.edge_autoscroll_request = None;
    }

    /// 清除当前活跃的边缘自动滚动租约。
    pub fn clear_edge_autoscroll(&mut self) {
        self.set_edge_autoscroll(None);
    }

    /// 查询当前活跃的边缘自动滚动租约。
    #[must_use]
    pub const fn edge_autoscroll(&self) -> Option<EdgeAutoScrollLease> {
        self.edge_autoscroll
    }

    pub(crate) fn sync_edge_autoscroll_request(&mut self) {
        if let Some(req) = self.ctx.edge_autoscroll_request.take() {
            self.edge_autoscroll = req;
            self.ctx.edge_autoscroll = req;
        }
    }

    pub(crate) fn is_edge_autoscroll_moving(&self) -> bool {
        let Some(lease) = self.edge_autoscroll else {
            return false;
        };
        if !lease.axes.any() {
            return false;
        }
        let Some(area) = self
            .scroll_areas
            .iter()
            .rev()
            .find(|a| a.id == lease.scroll_area_id)
            .cloned()
        else {
            return false;
        };
        let desc = area.to_scroll_view_desc();
        let area_axes = unbound_widgets::EdgeScrollAxes::from_desc(&desc);
        let effective_axes = unbound_widgets::EdgeScrollAxes {
            horizontal: lease.axes.horizontal && area_axes.horizontal,
            vertical: lease.axes.vertical && area_axes.vertical,
        };
        if !effective_axes.any() {
            return false;
        }
        let vel = unbound_widgets::compute_edge_autoscroll_velocity_2d(
            lease.viewport,
            lease.pointer_viewport,
            effective_axes,
            &lease.config,
        );
        if vel.length_squared() <= 0.0 {
            return false;
        }
        let max_offset = desc.max_offset();
        let offset = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(area.id)
            .map_or(Vec2::ZERO, unbound_widgets::ScrollState::offset);
        let can_move_x =
            (vel.x < 0.0 && offset.x > 0.0) || (vel.x > 0.0 && offset.x < max_offset.x);
        let can_move_y =
            (vel.y < 0.0 && offset.y > 0.0) || (vel.y > 0.0 && offset.y < max_offset.y);
        can_move_x || can_move_y
    }

    pub(crate) fn try_jump_scrollbar_track(&mut self, pos: Vec2) -> bool {
        for area in self.scroll_areas.iter().rev().cloned() {
            if area.scrollbar_visibility == unbound_widgets::ScrollBarVisibility::Hidden
                || area.scrollbar_style.intercept_track_click
                || self.is_scroll_area_blocked_by_overlay(&area, pos)
            {
                continue;
            }
            let desc = area.to_scroll_view_desc();
            let jumped = {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                    area.id,
                    unbound_widgets::ScrollState::new,
                );
                st.jump_to_track_position(&desc, pos)
            };
            if jumped {
                self.scroll_persistence.cancel_on_user_interrupt(area.id);
                return true;
            }
        }
        false
    }

    pub(crate) fn flush_scroll_commands(&mut self) -> bool {
        if self.ctx.scroll_commands.is_empty() {
            return false;
        }
        let commands = core::mem::take(&mut self.ctx.scroll_commands);
        let mut changed = false;
        let mut store = self.widget_state.borrow_mut();
        for cmd in commands {
            match cmd {
                ScrollCommand::MarkContentReady { key } => {
                    self.scroll_persistence.mark_content_ready(&key);
                    changed = true;
                }
                ScrollCommand::OverridePendingTarget { key, offset } => {
                    self.scroll_persistence.override_target(&key, offset);
                    changed = true;
                }
                ScrollCommand::Reset { id } => {
                    self.scroll_persistence.cancel_on_user_interrupt(id);
                    if let Some(st) = store.get_mut::<unbound_widgets::ScrollState>(id) {
                        if st.offset().length_squared() > 1e-6 || st.is_animating() {
                            let desc = self
                                .scroll_areas
                                .iter()
                                .rev()
                                .find(|a| a.id == id)
                                .map(unbound_widgets::ScrollableArea::to_scroll_view_desc)
                                .unwrap_or_else(|| {
                                    unbound_widgets::ScrollViewDesc::new(Rect::ZERO, Vec2::ZERO)
                                });
                            st.jump_to(&desc, Vec2::ZERO);
                            changed = true;
                        }
                    }
                }
                ScrollCommand::ScrollTo {
                    id,
                    offset,
                    immediate,
                } => {
                    self.scroll_persistence.cancel_on_user_interrupt(id);
                    let desc = self
                        .scroll_areas
                        .iter()
                        .rev()
                        .find(|a| a.id == id)
                        .map(unbound_widgets::ScrollableArea::to_scroll_view_desc)
                        .unwrap_or_else(|| {
                            let mut d = unbound_widgets::ScrollViewDesc::new(
                                Rect::new(0.0, 0.0, 1.0, 1.0),
                                Vec2::new(offset.x.max(0.0) + 1.0, offset.y.max(0.0) + 1.0),
                            );
                            d.axis = unbound_widgets::ScrollAxis::Both;
                            d
                        });
                    let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                        id,
                        unbound_widgets::ScrollState::new,
                    );
                    let before = st.offset();
                    let effective_immediate = immediate
                        || self
                            .ctx
                            .motion_policy
                            .should_snap_for(unbound_anim::MotionCategory::Scrolling, false);
                    if effective_immediate {
                        st.jump_to(&desc, offset);
                    } else {
                        st.scroll_to(&desc, offset);
                    }
                    if (st.offset() - before).length_squared() > 1e-6 || st.is_animating() {
                        changed = true;
                    }
                }
                ScrollCommand::ScrollBy {
                    id,
                    delta,
                    immediate,
                } => {
                    self.scroll_persistence.cancel_on_user_interrupt(id);
                    if let Some(area) = self.scroll_areas.iter().rev().find(|a| a.id == id) {
                        let desc = area.to_scroll_view_desc();
                        let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                            id,
                            unbound_widgets::ScrollState::new,
                        );
                        let before = st.offset();
                        let effective_immediate = immediate
                            || self
                                .ctx
                                .motion_policy
                                .should_snap_for(unbound_anim::MotionCategory::Scrolling, false);
                        if effective_immediate {
                            st.scroll_by_immediate(&desc, delta);
                        } else {
                            st.scroll_by(&desc, delta);
                        }
                        if (st.offset() - before).length_squared() > 1e-6 || st.is_animating() {
                            changed = true;
                        }
                    }
                }
                ScrollCommand::ScrollIntoView {
                    id,
                    target,
                    immediate,
                } => {
                    self.scroll_persistence.cancel_on_user_interrupt(id);
                    if let Some(area) = self.scroll_areas.iter().rev().find(|a| a.id == id) {
                        let desc = area.to_scroll_view_desc();
                        let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                            id,
                            unbound_widgets::ScrollState::new,
                        );
                        if st.scroll_into_view(&desc, target) {
                            if immediate
                                || self
                                    .ctx
                                    .motion_policy
                                    .should_snap_for(unbound_anim::MotionCategory::Scrolling, false)
                            {
                                let t = st.target();
                                st.jump_to(&desc, t);
                            }
                            changed = true;
                        }
                    }
                }
            }
        }
        changed
    }

    pub(crate) fn find_auto_scroll_target(
        &self,
        pos: Vec2,
    ) -> Option<(
        unbound_widgets::ScrollableArea,
        unbound_widgets::AutoScrollAxes,
    )> {
        for area in self.scroll_areas.iter().rev().cloned() {
            if !area.auto_scroll || self.auto_scroll_disabled.contains(&area.id) {
                continue;
            }
            if !area.viewport.contains_point(pos) {
                continue;
            }
            if self
                .resolve_wheel_occlusion(area.id, area.host_node, area.layer, pos, false)
                .blocked
            {
                continue;
            }
            let desc = area.to_scroll_view_desc();
            let axes = unbound_widgets::AutoScrollAxes::from_desc(&desc);
            if axes.any() {
                return Some((area, axes));
            }
        }
        None
    }

    pub(crate) fn exit_auto_scroll(&mut self) {
        if self.auto_scroll.take().is_some() {
            let _ = self.router.pointer_move(self.ctx.pointer);
            self.sync_router_context();
            self.mark(DirtyFlags::PAINT);
        }
    }

    /// 若任意物理滚动容器或虚拟视口正处于滑块拖拽态，立即推进拖拽并派发对应变更事件。
    pub(crate) fn try_drag_active_scrollbar(&mut self, position: Vec2) -> Option<DirtyFlags> {
        for target in self.scroll_targets_top_to_bottom() {
            match target {
                ScrollTarget::Logical(area) => {
                    let desc = area.scrollbar_desc();
                    let dragged_ratio = {
                        let mut store = self.widget_state.borrow_mut();
                        store
                            .get_mut::<unbound_widgets::LogicalScrollbar>(area.id)
                            .and_then(|st| st.drag_to_point(&desc, position))
                    };
                    if let Some(ratio) = dragged_ratio {
                        self.scroll_persistence.cancel_on_user_interrupt(area.id);
                        self.scroll_persistence
                            .record_live_logical_ratio(area.id, ratio);
                        self.force_rebuild = true;
                        let dirty = self
                            .dispatch(AppEvent::LogicalScrollRatioChanged {
                                target: area.id,
                                axis: area.axis,
                                ratio,
                                source: LogicalScrollSource::ThumbDrag,
                            })
                            .merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
                        self.mark(dirty);
                        return Some(dirty);
                    }
                }
                ScrollTarget::Physical(area) => {
                    let desc = area.to_scroll_view_desc();
                    let (dragged, changed_offset) = {
                        let mut store = self.widget_state.borrow_mut();
                        if let Some(st) = store.get_mut::<unbound_widgets::ScrollState>(area.id) {
                            if st.dragging().is_none() {
                                (false, None)
                            } else {
                                let before = st.offset();
                                let ok = st.reduce_pointer(
                                    &desc,
                                    unbound_widgets::ScrollPointerEvent::Drag(position),
                                );
                                let after = st.offset();
                                (ok, ((after - before).length() > 0.01).then_some(after))
                            }
                        } else {
                            (false, None)
                        }
                    };
                    if dragged {
                        self.scroll_persistence.cancel_on_user_interrupt(area.id);
                        self.force_rebuild = true;
                        let mut dirty = DirtyFlags::PAINT | DirtyFlags::LAYOUT;
                        if let Some(after) = changed_offset {
                            dirty = dirty.merge(self.dispatch(AppEvent::ScrollChanged {
                                target: area.id,
                                offset: after,
                            }));
                        }
                        self.mark(dirty);
                        return Some(dirty);
                    }
                }
            }
        }
        None
    }

    /// 判断目标节点键是否为活跃滚动条的滑块或轨道热区。
    pub(crate) fn is_scrollbar_target(&self, target: u64) -> bool {
        self.scroll_targets_top_to_bottom()
            .iter()
            .any(|scroll_target| scroll_target.matches_scrollbar_node(target))
    }

    /// 收集节点 `target` 沿世界树祖先链自内向外经过的所有活跃 [`ScrollTarget`]（物理与逻辑统一）。
    pub(crate) fn ancestor_scroll_targets_inner_to_outer(&self, target: u64) -> Vec<ScrollTarget> {
        if self.scroll_areas.is_empty() && self.logical_viewports.is_empty() {
            return Vec::new();
        }
        let all_targets = self.scroll_targets_top_to_bottom();
        let mut result = Vec::new();
        let mut seen = FxHashSet::default();
        let mut push_if_scroll = |id: NodeId, key: u64| {
            for scroll_target in &all_targets {
                let tid = scroll_target.id();
                let matched = (key != 0 && tid == key) || scroll_target.host_node() == Some(id);
                if matched && seen.insert(tid) {
                    result.push(scroll_target.clone());
                }
            }
        };
        let owner_key = self.hit_owners.get(&target).copied();
        let mut curr_id = self
            .node_keys
            .get(&target)
            .copied()
            .or_else(|| owner_key.and_then(|k| self.node_keys.get(&k).copied()))
            .or_else(|| self.world.find_key(target))
            .or_else(|| owner_key.and_then(|k| self.world.find_key(k)));
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(id) = curr_id else {
                break;
            };
            let Some(data) = self.world.get(id) else {
                break;
            };
            let key = data.desc.key;
            push_if_scroll(id, key);
            if key != 0
                && let Some(hit_owner) = self.hit_owners.get(&key).copied()
            {
                push_if_scroll(id, hit_owner);
            }
            if data.parent == id {
                break;
            }
            curr_id = Some(data.parent);
        }
        result
    }

    /// 收集节点 `target` 沿世界树祖先链自内向外经过的所有活跃 [`unbound_widgets::ScrollableArea`]。
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn ancestor_scroll_areas_inner_to_outer(
        &self,
        target: u64,
    ) -> Vec<unbound_widgets::ScrollableArea> {
        self.ancestor_scroll_targets_inner_to_outer(target)
            .into_iter()
            .filter_map(|t| match t {
                ScrollTarget::Physical(area) => Some(area),
                ScrollTarget::Logical(_) => None,
            })
            .collect()
    }

    /// Step 4 滚区键盘翻页：沿聚焦节点祖先链找到最近的可滚 [`ScrollTarget`]（物理或逻辑），
    /// 执行 `PageUp`/`PageDown`/`Home`/`End`。
    pub(crate) fn try_scroll_nearest_ancestor(
        &mut self,
        action: keyboard_dispatch::ScrollPageAction,
    ) -> Option<DirtyFlags> {
        let targets: Vec<ScrollTarget> = if let Some(focused_key) = self.ctx.focused_raw() {
            let ancestors = self.ancestor_scroll_targets_inner_to_outer(focused_key);
            if ancestors.is_empty() {
                let all = self.scroll_targets_top_to_bottom();
                // 若聚焦节点不在特定滚区子树内，当仅存在单个可滚目标时保守回退；否则不误滚。
                if all.len() == 1 { all } else { Vec::new() }
            } else {
                ancestors
            }
        } else {
            let all = self.scroll_targets_top_to_bottom();
            if all.len() == 1 { all } else { Vec::new() }
        };
        for target in targets {
            if !target.axis().vertical() {
                continue;
            }
            match &target {
                ScrollTarget::Physical(area) => {
                    let max_y = (area.content_size.y - area.viewport.size.y).max(0.0);
                    if max_y <= 0.5 {
                        continue;
                    }
                    let page_step =
                        area.viewport.size.y * keyboard_dispatch::SCROLL_PAGE_VIEWPORT_RATIO;
                    let desc = area.to_scroll_view_desc();
                    let moved = {
                        let mut store = self.widget_state.borrow_mut();
                        let state = store.use_state_or_init::<unbound_widgets::ScrollState>(
                            area.id,
                            unbound_widgets::ScrollState::new,
                        );
                        let before = state.offset();
                        let target_y = match action {
                            keyboard_dispatch::ScrollPageAction::PageUp => {
                                (before.y - page_step).max(0.0)
                            }
                            keyboard_dispatch::ScrollPageAction::PageDown => {
                                (before.y + page_step).min(max_y)
                            }
                            keyboard_dispatch::ScrollPageAction::Home => 0.0,
                            keyboard_dispatch::ScrollPageAction::End => max_y,
                        };
                        state.jump_to(&desc, Vec2::new(before.x, target_y));
                        let after = state.offset();
                        ((after - before).length() > 0.01).then_some(after)
                    };
                    if let Some(after) = moved {
                        self.scroll_persistence.cancel_on_user_interrupt(area.id);
                        self.force_rebuild = true;
                        let mut dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        dirty = dirty.merge(self.dispatch(AppEvent::ScrollChanged {
                            target: area.id,
                            offset: after,
                        }));
                        return Some(dirty);
                    }
                    return Some(DirtyFlags::NONE);
                }
                ScrollTarget::Logical(area) => {
                    let Some(max_px) = target.logical_max_scroll_px() else {
                        continue;
                    };
                    if max_px <= 0.5 {
                        continue;
                    }
                    let page_step = f64::from(area.viewport.size.y)
                        * f64::from(keyboard_dispatch::SCROLL_PAGE_VIEWPORT_RATIO);
                    let next_ratio = match action {
                        keyboard_dispatch::ScrollPageAction::PageUp => {
                            (area.scroll_ratio - page_step / max_px).max(0.0)
                        }
                        keyboard_dispatch::ScrollPageAction::PageDown => {
                            (area.scroll_ratio + page_step / max_px).min(1.0)
                        }
                        keyboard_dispatch::ScrollPageAction::Home => 0.0,
                        keyboard_dispatch::ScrollPageAction::End => 1.0,
                    };
                    if (next_ratio - area.scroll_ratio).abs() > 1e-12 {
                        self.scroll_persistence.cancel_on_user_interrupt(area.id);
                        self.scroll_persistence
                            .record_live_logical_ratio(area.id, next_ratio);
                        if let Some(st) = self
                            .widget_state
                            .borrow_mut()
                            .get_mut::<unbound_widgets::LogicalScrollbar>(area.id)
                        {
                            st.set_scroll_ratio(next_ratio);
                        }
                        self.force_rebuild = true;
                        let mut dirty = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                        dirty = dirty.merge(self.dispatch(AppEvent::LogicalScrollRatioChanged {
                            target: area.id,
                            axis: area.axis,
                            ratio: next_ratio,
                            source: LogicalScrollSource::KeyboardPage,
                        }));
                        return Some(dirty);
                    }
                    return Some(DirtyFlags::NONE);
                }
            }
        }
        None
    }
}
