//! 爆炸视图（Exploded View）在 `AppRuntime` 侧的宿主接线与输入仲裁实现。
//!
//! 负责串联：
//! - 独立于 `if docked` 门控的 2D 悬浮 HUD 预拦截（`Undocked` 模式 100% 可用且零穿透）；
//! - 默认无锁三轨并行交互仲裁（`Lock Camera` 与 `Pick Mode` 解耦）；
//! - 集中式 `captured_exploded_layer` 跨帧锁面（覆盖 `Router` 捕获、`reduce_pointer` 托管拖拽与
//!   `DragSessionArbitrator`）与掠射角奇异防护；
//! - 检查器逐层双通道拾取（含可见图元与 `clip` 校验）与 Elements 树双向联动；
//! - 非侵入键盘仲裁（全局 `Ctrl/Cmd+Shift+E` / `Alt+R`、3D 视口/HUD 作用域单键 `R`、`Esc` 礼让宿主浮层）。

use unbound_devtools::{
    EXPLODED_VIEWPORT_FOCUS_ID, ExplodedHudControl, ExplodedZBand, decode_exploded_hud_key,
    emit_exploded_hud_with_text_ctx, is_exploded_hud_focus_id, is_exploded_hud_key,
    z_spacing_from_slider_x,
};
use unbound_gpu::Renderer;
use unbound_input::{DEBUG_LAYER, ExplodedPlaneHit, FocusCause, FocusId, HitRegion, PointerButton};
use unbound_math::{Rect, Vec2};
use unbound_widgets::TextCtx;
use unbound_world::NodeId;

use crate::exploded_view::{
    EXPLODED_DRAG_SLOP_PX, EXPLODED_ORBIT_DEG_PER_PX, ExplodedCameraGesture, ExplodedViewState,
};
use crate::{AppKey, AppRuntime, Application, DirtyFlags, Modifiers};
use unbound_theme::ThemeKind;

/// 爆炸视图下宿主指针坐标的 3D 射线解析结果。
#[derive(Copy, Clone, Debug)]
pub(crate) enum ExplodedHostPointer {
    /// 爆炸视图未激活，直接按原 2D 坐标透传。
    PassThrough2D,
    /// 处于冻结态或近侧面掠射死区，阻断本次向宿主派发。
    Blocked,
    /// 经 3D 射线或跨帧锁定平面解析出的 `(window_pos, host_pos, plane)`。
    Mapped {
        window_pos: Vec2,
        host_pos: Vec2,
        plane: Option<ExplodedPlaneHit>,
    },
}

impl<A: Application> AppRuntime<A> {
    /// 只读访问爆炸视图状态。
    #[must_use]
    pub const fn exploded_view(&self) -> &ExplodedViewState {
        &self.exploded_view
    }

    /// 可变访问爆炸视图状态。
    pub fn exploded_view_mut(&mut self) -> &mut ExplodedViewState {
        &mut self.exploded_view
    }

    /// 当前是否处于爆炸视图激活态（含进入/退出过渡期间）。
    #[inline]
    #[must_use]
    pub const fn is_exploded_view_active(&self) -> bool {
        self.exploded_view.is_active()
    }

    /// 返回当前帧已生成的 GPU 爆炸视图配置（未激活时返回 `None`，保持零开销 2D 路径）。
    #[must_use]
    pub fn exploded_view_gpu_config(&self) -> Option<&unbound_gpu::ExplodedViewConfig> {
        self.exploded_view.last_gpu_config.as_ref()
    }

    /// 将当前帧爆炸视图渲染配置同步到 `unbound-gpu::Renderer`。
    pub fn sync_renderer_exploded_view(&self, renderer: &mut Renderer) {
        renderer.set_exploded_view(self.exploded_view.last_gpu_config.clone());
    }

    /// 返回当前是否启用减弱动态效果（平台系统设置或运行时 `MotionPolicy` 覆写）。
    #[inline]
    pub(crate) fn exploded_reduced_motion(&self) -> bool {
        self.ctx
            .motion_policy
            .should_snap_for(unbound_anim::MotionCategory::Movement, false)
    }

    /// 构造当前爆炸视图的只读图层清单（未激活时返回 `None`）。
    ///
    /// 清单按层号升序给出每层的 ZBand、树深、图元/节点计数、背景判定、主色与展示名，
    /// 供 Agent 读取与开发者导出 `layers.json`（零额外编译、零磁盘 I/O）。
    #[must_use]
    pub fn exploded_layer_manifest(&self) -> Option<crate::exploded_layers::ExplodedLayerManifest> {
        if !self.exploded_view.is_active() {
            return None;
        }
        let viewport = self.exploded_view.last_host_content_vp;
        Some(crate::exploded_layers::build_layer_manifest(
            &self.exploded_view.layer_infos,
            &self.exploded_view.hidden_layers,
            self.exploded_view.merge_backgrounds,
            self.exploded_view.camera.z_spacing,
            [
                viewport.origin.x,
                viewport.origin.y,
                viewport.size.x,
                viewport.size.y,
            ],
        ))
    }

    /// 序列化当前爆炸视图图层清单为 JSON（未激活时返回 `None`）。
    #[must_use]
    pub fn exploded_layer_manifest_json(&self) -> Option<String> {
        self.exploded_layer_manifest()
            .map(|manifest| crate::exploded_layers::layer_manifest_json(&manifest))
    }

    /// 切换爆炸视图开关，返回切换后是否处于激活态。
    pub fn toggle_exploded_view(&mut self) -> bool {
        let next = !self.exploded_view.is_active();
        self.set_exploded_view_enabled(next);
        self.exploded_view.is_active()
    }

    /// 显式开启或关闭爆炸视图（受 `host_capabilities.devtools` 与 `devtools_policy` 总开关门控）。
    pub fn set_exploded_view_enabled(&mut self, enabled: bool) {
        let reduced = self.exploded_reduced_motion();
        if enabled {
            if !self.host_capabilities.devtools || self.devtools_policy.is_disabled() {
                return;
            }
            if !self.exploded_view.is_active() {
                if !self.inspector.enabled() && !self.devtools_policy.is_disabled() {
                    self.inspector.set_enabled(true);
                    self.ctx.devtools_open = true;
                    self.sync_devtools_perf_consumer();
                    self.sync_devtools_content_viewport();
                }
                let hint = usize::from(self.exploded_view.active_layer_count());
                self.exploded_view.last_host_content_vp = self.devtools_content_viewport();
                self.exploded_view.enter(hint, reduced);
                self.inspector.devtools_mut().exploded_view_active = self.exploded_view.is_active();
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            }
        } else if self.exploded_view.is_active() {
            self.exploded_view.hud.filter_menu_open = false;
            self.exploded_view.hud.overflow_menu_open = false;
            self.exploded_view.hud.hovered_key = None;
            self.exploded_view.hud.pressed_key = None;
            self.exploded_view.hud.focused_key = None;
            self.exploded_view.hud.focus_visible = false;
            if self
                .devtools_overlay_session
                .as_ref()
                .is_some_and(|s| s.menu_kind.is_exploded_hud_menu())
            {
                self.devtools_overlay_session = None;
            }
            if self.focus.focused().is_some_and(is_exploded_hud_focus_id) {
                let _ = self.focus.blur();
                self.sync_focus_context();
            }
            self.exploded_view.exit(reduced);
            self.inspector.devtools_mut().exploded_view_active = self.exploded_view.is_active();
            if !self.exploded_view.is_active() {
                self.router.set_exploded_resolver(None);
            } else {
                self.sync_exploded_router_resolver();
            }
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
    }

    /// 平滑飞镜聚焦至指定 Elements 节点（用于树行双击或聚焦按钮；单击树行不调用本函数以保持视角稳定）。
    pub fn focus_exploded_node(&mut self, node_key: u64) -> bool {
        if !self.exploded_view.is_active() {
            return false;
        }
        let host_vp = self.devtools_content_viewport();
        let target_info = self
            .inspector
            .last_snapshot()
            .and_then(|snap| snap.nodes.iter().find(|n| n.key == node_key))
            .map(|n| {
                // `snapshot.nodes` 在 Left 停靠下可能已平移 `+host_offset`，先还原回宿主内容本地坐标。
                let host_rect = n.world_rect.translate(-host_vp.origin);
                (host_rect, n.exploded_layer)
            })
            .or_else(|| {
                let id = self.find_world_node_by_key(node_key)?;
                let rect = self.world.get(id)?.world_rect;
                let layer = self
                    .exploded_view
                    .active_node_layers()
                    .get(&id)
                    .map(|&(l, _)| l)
                    .unwrap_or(0);
                Some((rect, layer))
            });
        let Some((rect, layer)) = target_info else {
            return false;
        };
        let reduced = self.exploded_reduced_motion();
        self.exploded_view
            .focus_node_rect(rect, layer, host_vp.size, reduced);
        self.sync_exploded_router_resolver();
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        true
    }

    /// 将当前爆炸视图的 `ExplodedRaycastResolver` 同步到宿主 `Router`（关闭时置 `None` 恢复 2D 零开销路径）。
    pub(crate) fn sync_exploded_router_resolver(&mut self) {
        if !self.exploded_view.is_active() {
            if self.router.exploded_resolver().is_some() {
                self.router.set_exploded_resolver(None);
            }
            return;
        }
        let host_vp = self.devtools_content_viewport();
        self.exploded_view.last_host_content_vp = host_vp;
        let resolver = self.exploded_view.build_raycast_resolver(host_vp);
        self.router.set_exploded_resolver(Some(resolver));
    }

    /// 检查器 3D 逐层双通道拾取：
    /// 自近向远在可见层 `L` 优先命中该层 `HitRegion`，否则检测 `node.exploded_layer == L`、
    /// `node.world_rect.contains_point(host_p_2d)`、实际发射了可见图元且通过 `node.clip` 裁剪校验的最深节点；
    /// 仅在 `Pick Mode` 且全无可见命中时回退最近容器。
    #[must_use]
    pub(crate) fn pick_exploded_inspector_node(
        &self,
        screen_pos: Vec2,
        allow_transparent_fallback: bool,
    ) -> Option<(u64, u16)> {
        if !self.exploded_view.is_active() {
            return None;
        }
        let host_vp = self.devtools_content_viewport();
        let resolver = self.exploded_view.build_raycast_resolver(host_vp);
        let regions = self.router.regions();
        let index = self.router.exploded_layer_index();
        let node_layers = self.exploded_view.active_node_layers();
        let visible_nodes = self.exploded_view.active_visible_prim_nodes();

        let hit = resolver.pick_inspector_channel(regions, index, screen_pos, |plane| {
            self.pick_visible_world_node_on_layer(
                plane.layer,
                plane.host_pos,
                node_layers,
                visible_nodes,
                false,
            )
        });
        if let Some(hit) = hit {
            return match hit {
                unbound_input::ExplodedInspectorHit::HitRegion { node, plane, .. } => {
                    Some((node, plane.layer))
                }
                unbound_input::ExplodedInspectorHit::VisibleNode { node, plane } => {
                    Some((node, plane.layer))
                }
            };
        }
        if node_layers.is_empty() {
            if let Some(hit) = self.router.pick_by_layer_ray(&resolver, screen_pos) {
                return Some((hit.region.node, hit.plane.layer));
            }
        }
        if allow_transparent_fallback {
            return resolver.for_each_visible_layer_hit(screen_pos, |plane| {
                self.pick_visible_world_node_on_layer(
                    plane.layer,
                    plane.host_pos,
                    node_layers,
                    visible_nodes,
                    true,
                )
                .map(|key| (key, plane.layer))
            });
        }
        None
    }

    fn pick_visible_world_node_on_layer(
        &self,
        target_layer: u16,
        host_pos: Vec2,
        node_layers: &rustc_hash::FxHashMap<NodeId, (u16, ExplodedZBand)>,
        visible_nodes: &rustc_hash::FxHashSet<NodeId>,
        allow_transparent: bool,
    ) -> Option<u64> {
        let mut best: Option<(u16, u64)> = None;
        for (&id, &(layer, _)) in node_layers {
            if layer != target_layer {
                continue;
            }
            if !allow_transparent && !visible_nodes.contains(&id) {
                continue;
            }
            let Some(node) = self.world.get(id) else {
                continue;
            };
            if !node.world_rect.contains_point(host_pos) {
                continue;
            }
            // 强制校验交点位于该节点有效 `clip` 裁剪区内，杜绝滚动溢出不可见区域被误命中。
            if let Some(clip) = node.clip {
                if !clip.contains_point(host_pos) {
                    continue;
                }
            }
            let key = if node.desc.key != 0 {
                node.desc.key
            } else {
                self.synthetic_key_for_world_node(id)
            };
            if best.is_none_or(|(best_depth, _)| node.depth >= best_depth) {
                best = Some((node.depth, key));
            }
        }
        best.map(|(_, k)| k)
    }

    /// 与 `inspector.rs` 前序遍历规则一致，为无显式键的 `NodeId` 计算确定性高位合成键。
    pub(crate) fn synthetic_key_for_world_node(&self, target: NodeId) -> u64 {
        let root = self.world.root();
        if root.is_none() {
            return 0;
        }
        let mut synthetic = 1u64 << 63;
        for id in self.world.walk(root) {
            if self.world.node(id).desc.key == 0 {
                synthetic += 1;
                if id == target {
                    return synthetic;
                }
            }
        }
        0
    }

    pub(crate) fn find_world_node_by_key(&self, key: u64) -> Option<NodeId> {
        find_world_node_by_key_in_world(&self.world, key)
    }

    /// 独立于 `if docked` 门控的 2D HUD 指针移动预拦截（确保 `Undocked` 模式下 100% 可用且零穿透）。
    pub(crate) fn handle_exploded_hud_pointer_move(&mut self, pos: Vec2) -> Option<DirtyFlags> {
        if !self.exploded_view.is_active() {
            return None;
        }
        if self.exploded_view.hud_dragging_z_slider {
            let track = self.exploded_view.last_hud_layout.z_slider_track_rect;
            let fine = self.current_modifiers.shift;
            let next = z_spacing_from_slider_x(track, pos.x, fine);
            self.exploded_view.camera.set_z_spacing(next);
            self.exploded_view.user_custom_z_spacing = true;
            self.exploded_view.needs_initial_adaptive_spacing = false;
            self.exploded_view.transition = None;
            self.sync_exploded_router_resolver();
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
            return Some(DirtyFlags::PAINT);
        }

        let hit_key = self.pick_exploded_hud_key(pos);
        if hit_key.is_some() {
            if self.exploded_view.hud.hovered_key != hit_key {
                self.exploded_view.hud.hovered_key = hit_key;
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
            return Some(DirtyFlags::PAINT);
        }
        if self.exploded_view.hud.hovered_key.take().is_some() {
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
        }
        None
    }

    /// 统一执行单个 3D 爆炸视图 HUD 控件语义动作（指针点击、键盘 `Space`/`Enter` 与弹出菜单确认共享）。
    pub(crate) fn apply_exploded_hud_control_action(
        &mut self,
        control: ExplodedHudControl,
    ) -> DirtyFlags {
        let selected_layer = self.selected_node_exploded_layer();
        let reduced = self.exploded_reduced_motion();
        self.exploded_view.last_host_content_vp = self.devtools_content_viewport();
        let mut outcome = self
            .exploded_view
            .apply_hud_control(control, selected_layer, reduced);
        if outcome.toggle_pick_mode && !self.devtools_policy.is_disabled() {
            let next_pick = !self.inspector.devtools().pick_mode.is_element();
            self.inspector.devtools_mut().pick_mode = if next_pick {
                unbound_devtools::DevToolsPickMode::Element
            } else {
                unbound_devtools::DevToolsPickMode::Off
            };
            if next_pick {
                if !self.inspector.enabled() {
                    self.inspector.set_enabled(true);
                    self.ctx.devtools_open = true;
                    self.sync_devtools_perf_consumer();
                    self.sync_devtools_content_viewport();
                    outcome.needs_layout = true;
                }
                let dt = self.inspector.devtools_mut();
                dt.show_box_model = true;
                dt.active_panel = unbound_devtools::DevToolsPanel::Elements;
            }
        }
        self.inspector.devtools_mut().exploded_view_active = self.exploded_view.is_active();
        if !self.exploded_view.is_active() {
            self.exploded_view.hud.filter_menu_open = false;
            self.exploded_view.hud.overflow_menu_open = false;
            self.exploded_view.hud.focused_key = None;
            self.exploded_view.hud.focus_visible = false;
            if self
                .devtools_overlay_session
                .as_ref()
                .is_some_and(|s| s.menu_kind.is_exploded_hud_menu())
            {
                self.devtools_overlay_session = None;
            }
            if self.focus.focused().is_some_and(is_exploded_hud_focus_id) {
                let _ = self.focus.blur();
                self.sync_focus_context();
            }
            self.router.set_exploded_resolver(None);
        } else {
            self.sync_exploded_router_resolver();
            self.sync_devtools_overlay_session();
        }
        let mut flags = DirtyFlags::PAINT;
        if outcome.needs_layout {
            flags = flags.merge(DirtyFlags::LAYOUT);
            self.dirty |= DirtyFlags::LAYOUT;
        }
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        flags
    }

    /// Step 4f 键盘 `Space`/`Enter` 激活当前聚焦的 3D 爆炸视图 HUD 控件。
    pub(crate) fn handle_exploded_hud_control_key_action(
        &mut self,
        target_key: u64,
    ) -> Option<DirtyFlags> {
        if !self.exploded_view.is_active() || !is_exploded_hud_key(target_key) {
            return None;
        }
        let control = decode_exploded_hud_key(target_key)?;
        if !control.is_interactive() || control == ExplodedHudControl::ZSpacingSlider {
            return None;
        }
        Some(self.apply_exploded_hud_control_action(control))
    }

    /// 独立于 `if docked` 门控的 2D HUD 指针按下预拦截。
    pub(crate) fn handle_exploded_hud_pointer_down(
        &mut self,
        pos: Vec2,
        button: PointerButton,
    ) -> Option<DirtyFlags> {
        if !self.exploded_view.is_active() {
            return None;
        }
        let hit_key = self.pick_exploded_hud_key(pos)?;
        let control = decode_exploded_hud_key(hit_key)?;
        self.exploded_view.hud.pressed_key = Some(hit_key);
        self.exploded_view.hud_swallow_next_up = Some(button);

        if button == PointerButton::Left && control.is_interactive() {
            let fid = FocusId::new(hit_key);
            if self
                .focus
                .request_focus_in_tree(self.collector.focus_tree(), fid, FocusCause::Pointer)
                .is_none()
            {
                self.focus.request_focus(fid, FocusCause::Pointer);
            }
            self.sync_focus_context();
        }

        if button == PointerButton::Left {
            if control == ExplodedHudControl::ZSpacingSlider {
                self.exploded_view.hud_dragging_z_slider = true;
                let track = self.exploded_view.last_hud_layout.z_slider_track_rect;
                let next = z_spacing_from_slider_x(track, pos.x, self.current_modifiers.shift);
                self.exploded_view.camera.set_z_spacing(next);
                self.exploded_view.user_custom_z_spacing = true;
                self.exploded_view.needs_initial_adaptive_spacing = false;
                self.exploded_view.transition = None;
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                return Some(DirtyFlags::PAINT);
            }
            return Some(self.apply_exploded_hud_control_action(control));
        }
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        Some(DirtyFlags::PAINT)
    }

    /// 独立于 `if docked` 门控的 2D HUD 指针抬起预拦截（吞噬配对 `pointer_up` 与滑块拖拽结束）。
    pub(crate) fn handle_exploded_hud_pointer_up(
        &mut self,
        _pos: Vec2,
        button: PointerButton,
    ) -> Option<DirtyFlags> {
        let mut consumed = false;
        if self.exploded_view.hud_dragging_z_slider && button == PointerButton::Left {
            self.exploded_view.hud_dragging_z_slider = false;
            consumed = true;
        }
        if self.exploded_view.hud_swallow_next_up == Some(button) {
            self.exploded_view.hud_swallow_next_up = None;
            self.exploded_view.hud.pressed_key = None;
            consumed = true;
        }
        if consumed {
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
            return Some(DirtyFlags::PAINT);
        }
        None
    }

    /// 独立于 `if docked` 门控的 2D HUD 滚轮预拦截（防止在 HUD 胶囊或弹出菜单上滚动穿透至 3D 相机/宿主）。
    pub(crate) fn handle_exploded_hud_wheel(
        &mut self,
        pos: Vec2,
        delta: Vec2,
    ) -> Option<DirtyFlags> {
        if !self.exploded_view.is_active() {
            return None;
        }
        let hit_key = self.pick_exploded_hud_key(pos)?;
        let control = decode_exploded_hud_key(hit_key);
        if matches!(
            control,
            Some(ExplodedHudControl::FilterMenuBg | ExplodedHudControl::FilterMenuScroll)
        ) || self
            .exploded_view
            .last_hud_layout
            .filter_menu_rect
            .is_some_and(|r| r.contains_point(pos))
        {
            let next_y =
                (self.exploded_view.hud.filter_menu_scroll.offset().y - delta.y * 28.0).max(0.0);
            self.exploded_view
                .hud
                .filter_menu_scroll
                .set_offset_unclamped(Vec2::new(0.0, next_y));
        } else if matches!(
            control,
            Some(ExplodedHudControl::OverflowMenuBg | ExplodedHudControl::OverflowMenuScroll)
        ) || self
            .exploded_view
            .last_hud_layout
            .overflow_menu_rect
            .is_some_and(|r| r.contains_point(pos))
        {
            let next_y =
                (self.exploded_view.hud.overflow_menu_scroll.offset().y - delta.y * 28.0).max(0.0);
            self.exploded_view
                .hud
                .overflow_menu_scroll
                .set_offset_unclamped(Vec2::new(0.0, next_y));
        }
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        Some(DirtyFlags::PAINT)
    }

    /// 在 `Router::regions` 中按 2D 屏幕坐标拾取位于 `DEBUG_LAYER` 的爆炸视图 HUD 控件键。
    fn pick_exploded_hud_key(&self, pos: Vec2) -> Option<u64> {
        let mut best: Option<((u32, u32, usize), u64)> = None;
        for (idx, region) in self.router.regions().iter().enumerate() {
            if region.layer != DEBUG_LAYER || !is_exploded_hud_key(region.node) {
                continue;
            }
            if !region.hit(pos) {
                continue;
            }
            let rank = (region.z, region.order, idx);
            if best.is_none_or(|(cur, _)| rank > cur) {
                best = Some((rank, region.node));
            }
        }
        if let Some((_, key)) = best {
            return Some(key);
        }
        // 保底命中几何检查（防止尚未刷新 regions 的首帧穿透）。
        let layout = &self.exploded_view.last_hud_layout;
        if layout
            .filter_menu_rect
            .is_some_and(|r| r.contains_point(pos))
        {
            return Some(ExplodedHudControl::FilterMenuBg.key());
        }
        if layout
            .overflow_menu_rect
            .is_some_and(|r| r.contains_point(pos))
        {
            return Some(ExplodedHudControl::OverflowMenuBg.key());
        }
        if layout.top_capsule_rect.contains_point(pos) {
            return Some(ExplodedHudControl::TopCapsuleBg.key());
        }
        if layout.bottom_capsule_rect.contains_point(pos) {
            return Some(ExplodedHudControl::BottomCapsuleBg.key());
        }
        None
    }

    fn selected_node_exploded_layer(&self) -> Option<u16> {
        let selected_key = self.inspector.devtools().selected_key?;
        self.inspector
            .last_snapshot()
            .and_then(|snap| snap.nodes.iter().find(|n| n.key == selected_key))
            .map(|n| n.exploded_layer)
            .or_else(|| {
                let id = self.find_world_node_by_key(selected_key)?;
                self.exploded_view
                    .active_node_layers()
                    .get(&id)
                    .map(|&(l, _)| l)
            })
            .or_else(|| {
                self.router
                    .regions()
                    .iter()
                    .find(|r| r.layer != DEBUG_LAYER && r.node == selected_key)
                    .map(|r| r.exploded_layer)
            })
    }

    /// 默认无锁三轨交互：在 2D HUD 之后、宿主 `Router` 之前处理相机手势按下。
    pub(crate) fn handle_exploded_camera_pointer_down(
        &mut self,
        pos: Vec2,
        button: PointerButton,
    ) -> Option<DirtyFlags> {
        if !self.exploded_view.is_active() || self.exploded_view.lock_camera {
            return None;
        }
        let host_vp = self.devtools_content_viewport();
        if !host_vp.contains_point(pos) {
            return None;
        }
        match button {
            PointerButton::Right => {
                // 右键按下先进入 Pending：位移 >= 4px 转 Orbit/Pan 并吞噬 up；< 4px 放行右键上下文菜单或 Shift+右键 inspect_at。
                self.exploded_view.gesture = ExplodedCameraGesture::PendingRight {
                    start: pos,
                    shift: self.current_modifiers.shift,
                };
                self.exploded_view.transition = None;
                Some(DirtyFlags::PAINT)
            }
            PointerButton::Middle => {
                // 中键直接进入相机平移，爆炸视图内优先于 auto_scroll。
                self.exploded_view.gesture = ExplodedCameraGesture::Pan {
                    last: pos,
                    button: PointerButton::Middle,
                };
                self.exploded_view.transition = None;
                Some(DirtyFlags::PAINT)
            }
            PointerButton::Left
                if self.current_modifiers.alt
                    && !self.inspector.devtools().pick_mode.is_active() =>
            {
                // Alt+左键：>= 4px 轨道旋转，< 4px 快捷拾取并展开 Elements 树而不点击宿主。
                self.exploded_view.gesture = ExplodedCameraGesture::PendingAltLeft { start: pos };
                self.exploded_view.transition = None;
                Some(DirtyFlags::PAINT)
            }
            _ => None,
        }
    }

    /// 处理爆炸视图相机手势拖拽移动（Orbit / Pan）与 `>= 4px` slop 阈值升级。
    pub(crate) fn handle_exploded_camera_pointer_move(&mut self, pos: Vec2) -> Option<DirtyFlags> {
        if !self.exploded_view.is_active() {
            return None;
        }
        let host_vp = self.devtools_content_viewport();
        match self.exploded_view.gesture {
            ExplodedCameraGesture::None => None,
            ExplodedCameraGesture::PendingRight { start, shift } => {
                let delta = pos - start;
                if delta.length() >= EXPLODED_DRAG_SLOP_PX {
                    if shift {
                        self.exploded_view.gesture = ExplodedCameraGesture::Pan {
                            last: pos,
                            button: PointerButton::Right,
                        };
                        let pan_delta = Vec2::new(
                            -delta.x / self.exploded_view.camera.zoom.max(0.25),
                            -delta.y / self.exploded_view.camera.zoom.max(0.25),
                        );
                        self.exploded_view.camera.pan_by(pan_delta, host_vp.size);
                    } else {
                        self.exploded_view.gesture = ExplodedCameraGesture::Orbit {
                            last: pos,
                            button: PointerButton::Right,
                        };
                        self.exploded_view.camera.orbit_by(
                            delta.x * EXPLODED_ORBIT_DEG_PER_PX,
                            delta.y * EXPLODED_ORBIT_DEG_PER_PX,
                        );
                    }
                    self.exploded_view.user_adjusted_camera = true;
                    self.exploded_view.needs_initial_fit = false;
                    self.sync_exploded_router_resolver();
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                }
                Some(DirtyFlags::PAINT)
            }
            ExplodedCameraGesture::PendingAltLeft { start } => {
                let delta = pos - start;
                if delta.length() >= EXPLODED_DRAG_SLOP_PX {
                    self.exploded_view.gesture = ExplodedCameraGesture::Orbit {
                        last: pos,
                        button: PointerButton::Left,
                    };
                    self.exploded_view.camera.orbit_by(
                        delta.x * EXPLODED_ORBIT_DEG_PER_PX,
                        delta.y * EXPLODED_ORBIT_DEG_PER_PX,
                    );
                    self.exploded_view.user_adjusted_camera = true;
                    self.exploded_view.needs_initial_fit = false;
                    self.sync_exploded_router_resolver();
                    self.force_rebuild = true;
                    self.dirty |= DirtyFlags::PAINT;
                }
                Some(DirtyFlags::PAINT)
            }
            ExplodedCameraGesture::Orbit { last, button } => {
                let delta = pos - last;
                self.exploded_view.gesture = ExplodedCameraGesture::Orbit { last: pos, button };
                self.exploded_view.camera.orbit_by(
                    delta.x * EXPLODED_ORBIT_DEG_PER_PX,
                    delta.y * EXPLODED_ORBIT_DEG_PER_PX,
                );
                self.exploded_view.user_adjusted_camera = true;
                self.exploded_view.needs_initial_fit = false;
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                Some(DirtyFlags::PAINT)
            }
            ExplodedCameraGesture::Pan { last, button } => {
                let delta = pos - last;
                self.exploded_view.gesture = ExplodedCameraGesture::Pan { last: pos, button };
                let inv_zoom = 1.0 / self.exploded_view.camera.zoom.max(0.25);
                self.exploded_view.camera.pan_by(
                    Vec2::new(-delta.x * inv_zoom, -delta.y * inv_zoom),
                    host_vp.size,
                );
                self.exploded_view.user_adjusted_camera = true;
                self.exploded_view.needs_initial_fit = false;
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                Some(DirtyFlags::PAINT)
            }
        }
    }

    /// 处理爆炸视图相机手势抬起：
    /// - 已触发 Orbit/Pan 时严格吞噬配对 `pointer_up`（杜绝宿主弹出上下文菜单）；
    /// - 右键位移 `< 4px` 时：含 Shift 执行 3D `inspect_at`，不含 Shift 按常规右键点击放行宿主；
    /// - `Alt + 左键` 位移 `< 4px` 时：直接选中并展开 Elements 树而不触发宿主点击。
    pub(crate) fn handle_exploded_camera_pointer_up(
        &mut self,
        pos: Vec2,
        button: PointerButton,
    ) -> Option<DirtyFlags> {
        if !self.exploded_view.is_active() {
            return None;
        }
        match self.exploded_view.gesture {
            ExplodedCameraGesture::None => None,
            ExplodedCameraGesture::Orbit { button: b, .. }
            | ExplodedCameraGesture::Pan { button: b, .. }
                if b == button =>
            {
                self.exploded_view.gesture = ExplodedCameraGesture::None;
                // 严格吞噬配对 pointer_up，禁止泄露给宿主右键菜单。
                Some(DirtyFlags::PAINT)
            }
            ExplodedCameraGesture::PendingRight { shift, .. } if button == PointerButton::Right => {
                self.exploded_view.gesture = ExplodedCameraGesture::None;
                if shift && self.devtools_policy.allows_shift_right_click() {
                    let _ = self.inspect_at(pos);
                    return Some(DirtyFlags::PAINT);
                }
                if self.exploded_view.is_frozen() || self.inspector.devtools().pick_mode.is_active()
                {
                    return Some(DirtyFlags::PAINT);
                }
                // 位移 < 4px 的常规右键点击：以 3D 射线重放给宿主。
                let mut flags = self.dispatch_host_right_click_through_exploded(pos);
                flags = flags.merge(DirtyFlags::PAINT);
                Some(flags)
            }
            ExplodedCameraGesture::PendingAltLeft { .. } if button == PointerButton::Left => {
                self.exploded_view.gesture = ExplodedCameraGesture::None;
                let _ = self.inspect_at(pos);
                Some(DirtyFlags::PAINT)
            }
            _ => None,
        }
    }

    fn dispatch_host_right_click_through_exploded(&mut self, pos: Vec2) -> DirtyFlags {
        let resolved = self.resolve_exploded_host_pointer(pos, true);
        let (mapped_window_pos, mapped_host_pos, locked_layer) = match resolved {
            ExplodedHostPointer::Mapped {
                window_pos,
                host_pos,
                plane,
            } => (window_pos, host_pos, plane.map(|p| p.layer)),
            ExplodedHostPointer::PassThrough2D => (pos, self.to_host_pointer(pos), None),
            ExplodedHostPointer::Blocked => return DirtyFlags::NONE,
        };
        self.last_right_click_pos = Some(mapped_window_pos);
        self.ctx.pointer = mapped_host_pos;
        let mut flags = DirtyFlags::NONE;
        if let Some(down_ev) = self.router.pointer_down_button_resolved(
            pos,
            mapped_window_pos,
            locked_layer,
            PointerButton::Right,
            self.time,
        ) {
            flags = flags.merge(self.reduce_pointer(down_ev));
        }
        let up_evs = self.router.pointer_up_button_resolved(
            pos,
            mapped_window_pos,
            PointerButton::Right,
            self.time,
        );
        for ev in up_evs {
            flags = flags.merge(self.reduce_pointer(ev));
        }
        self.exploded_view.clear_capture();
        self.sync_router_context();
        self.mark(flags);
        flags
    }

    /// 处理爆炸视图滚轮仲裁：
    /// - `Ctrl/Cmd + 滚轮`（未锁相机）：缩放 3D 相机；
    /// - 冻结态下普通滚轮：若未锁相机则缩放相机，绝不转发给宿主；
    /// - 普通滚轮指向 3D 空白背景（未命中任何宿主可滚动区且未锁相机）：回退缩放 3D 相机；
    /// - 普通滚轮命中宿主可滚动区：返回 `None` 交由宿主滚动区正常滚动。
    pub(crate) fn handle_exploded_camera_wheel(
        &mut self,
        pos: Vec2,
        delta: Vec2,
    ) -> Option<(DirtyFlags, bool)> {
        if !self.exploded_view.is_active() {
            return None;
        }
        let host_vp = self.devtools_content_viewport();
        if !host_vp.contains_point(pos) {
            return None;
        }
        let zoom_modifier = self.current_modifiers.ctrl || self.current_modifiers.meta;
        if zoom_modifier && !self.exploded_view.lock_camera {
            self.exploded_view.transition = None;
            self.exploded_view.camera.zoom_by_steps(delta.y);
            self.exploded_view.user_adjusted_camera = true;
            self.exploded_view.needs_initial_fit = false;
            self.sync_exploded_router_resolver();
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
            return Some((DirtyFlags::PAINT, true));
        }
        if self.exploded_view.is_frozen() || self.host_capabilities.is_bare_surface() {
            if !self.exploded_view.lock_camera {
                self.exploded_view.transition = None;
                self.exploded_view.camera.zoom_by_steps(delta.y);
                self.exploded_view.user_adjusted_camera = true;
                self.exploded_view.needs_initial_fit = false;
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
            return Some((DirtyFlags::PAINT, true));
        }
        if !self.exploded_view.lock_camera {
            let resolver = self.exploded_view.build_raycast_resolver(host_vp);
            let hits_scrollable = resolver
                .for_each_visible_layer_hit(pos, |plane| {
                    let hit_scroll = self.scroll_targets_top_to_bottom().iter().any(|t| {
                        t.layer() != DEBUG_LAYER && t.viewport().contains_point(plane.window_pos)
                    });
                    hit_scroll.then_some(())
                })
                .is_some();
            if !hits_scrollable {
                self.exploded_view.transition = None;
                self.exploded_view.camera.zoom_by_steps(delta.y);
                self.exploded_view.user_adjusted_camera = true;
                self.exploded_view.needs_initial_fit = false;
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                return Some((DirtyFlags::PAINT, true));
            }
        }
        None
    }

    /// 爆炸视图非阻断 3D 悬停高亮刷新（仅爆炸视图激活时更新 `hovered_3d_node_key`，零污染 2D 非 Pick）。
    pub(crate) fn update_exploded_3d_hover(&mut self, pos: Vec2) -> bool {
        if !self.exploded_view.is_active() {
            return false;
        }
        let picked = self
            .pick_exploded_inspector_node(pos, self.inspector.devtools().pick_mode.is_element());
        let next_key = picked.map(|(k, _)| k);
        let next_layer = picked.map(|(_, l)| l);
        if self.exploded_view.hovered_3d_node_key != next_key
            || self.exploded_view.hovered_3d_layer != next_layer
        {
            self.exploded_view.hovered_3d_node_key = next_key;
            self.exploded_view.hovered_3d_layer = next_layer;
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
            return true;
        }
        false
    }

    /// 统一解析爆炸视图下的宿主指针坐标（含跨帧锁面与掠射角奇异防护）。
    pub(crate) fn resolve_exploded_host_pointer(
        &mut self,
        screen_pos: Vec2,
        is_down: bool,
    ) -> ExplodedHostPointer {
        if !self.exploded_view.is_active() {
            return ExplodedHostPointer::PassThrough2D;
        }
        if self.exploded_view.is_frozen() || self.host_capabilities.is_bare_surface() {
            return ExplodedHostPointer::Blocked;
        }
        let host_vp = self.devtools_content_viewport();
        let resolver = self.exploded_view.build_raycast_resolver(host_vp);

        // 1. 若当前存在已锁定的跨帧拖拽平面，跳过多平面遍历、仅与起始平面求交（含掠射角与 ±2x 保护）。
        if let Some(locked_layer) = self.exploded_view.captured_exploded_layer {
            let fallback = self.exploded_view.last_valid_locked_host_pos;
            if let Some(hit) = resolver.intersect_locked_plane(screen_pos, locked_layer, fallback) {
                self.exploded_view.last_valid_locked_host_pos = Some(hit.host_pos);
                return ExplodedHostPointer::Mapped {
                    window_pos: hit.window_pos,
                    host_pos: hit.host_pos,
                    plane: Some(hit),
                };
            }
            return ExplodedHostPointer::Blocked;
        }

        // 2. 新发起点击处于近侧面掠射死区时抑制宿主点击，仅放行相机手势转出。
        if is_down && self.exploded_view.camera.is_grazing_view() {
            return ExplodedHostPointer::Blocked;
        }

        // 3. 常规按层射线求交。
        if let Some(hit) = resolver.pick_host_region(
            self.router.regions(),
            self.router.exploded_layer_index(),
            screen_pos,
        ) {
            return ExplodedHostPointer::Mapped {
                window_pos: hit.plane.window_pos,
                host_pos: hit.plane.host_pos,
                plane: Some(hit.plane),
            };
        }

        // 未命中任何宿主热区：若为非点击移动，回落至 layer 0 平面（或在掠射时保持安全坐标）。
        if let Some(hit) = resolver.intersect_locked_plane(
            screen_pos,
            0,
            self.exploded_view.last_valid_locked_host_pos,
        ) {
            ExplodedHostPointer::Mapped {
                window_pos: hit.window_pos,
                host_pos: hit.host_pos,
                plane: None,
            }
        } else {
            ExplodedHostPointer::Blocked
        }
    }

    /// 检查 `pointer_down` 之后宿主是否进入了任一捕获/托管拖拽源；若是，立即锁定 `captured_exploded_layer`。
    pub(crate) fn sync_exploded_capture_after_host_down(
        &mut self,
        plane: Option<ExplodedPlaneHit>,
    ) {
        if !self.exploded_view.is_active() {
            return;
        }
        let has_capture = self.router.pointer().capture().is_some()
            || self.has_active_exploded_managed_drag()
            || self.drag_arbitrator.active() != unbound_workspace::ActiveDragKind::None;
        if has_capture {
            if let Some(plane) = plane {
                self.exploded_view.lock_capture_plane(plane);
            }
        }
    }

    /// 检测 `reduce_pointer` 托管拖拽（`LogicalScrollbar` / `active_context_menu_slider_drag` / `active_split_drag`）。
    #[must_use]
    pub(crate) fn has_active_exploded_managed_drag(&self) -> bool {
        if self.active_split_drag.is_some() || self.active_context_menu_slider_drag.is_some() {
            return true;
        }
        let store = self.widget_state.borrow();
        self.scroll_areas.iter().any(|area| {
            store
                .get::<unbound_widgets::LogicalScrollbar>(area.id)
                .is_some_and(unbound_widgets::LogicalScrollbar::is_dragging)
        })
    }

    /// 在异常取消、外拖交接或窗口失焦路径上强制清零全部爆炸视图捕获与手势态。
    pub(crate) fn clear_exploded_capture_and_gestures(&mut self) {
        self.exploded_view.clear_capture();
        self.exploded_view.gesture = ExplodedCameraGesture::None;
        self.exploded_view.hud_dragging_z_slider = false;
        self.exploded_view.hud_swallow_next_up = None;
        self.exploded_view.hud.pressed_key = None;
    }

    /// 复位爆炸视图相机与自适应层间距（供 `EXPLODED_VIEW_RESET_CAMERA` 统一命令调用）。
    pub(crate) fn reset_exploded_camera(&mut self) -> DirtyFlags {
        let reduced = self.exploded_reduced_motion();
        self.exploded_view.last_host_content_vp = self.devtools_content_viewport();
        self.exploded_view.reset_camera(reduced);
        self.sync_exploded_router_resolver();
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        DirtyFlags::PAINT
    }

    /// 爆炸视图 `Esc` 安全退出仲裁：严格礼让 IME 预编辑、活跃按压会话、宿主浮层及聚焦态 DevTools 的退栈阶梯，
    /// 仅在无更高优先级消费者时先退 Pick Mode 再兜底退出 3D 爆炸视图。
    pub(crate) fn handle_exploded_escape(
        &mut self,
        key: AppKey,
        pressed: bool,
    ) -> Option<DirtyFlags> {
        if !pressed || !self.exploded_view.is_active() || key != AppKey::Escape {
            return None;
        }
        let host_has_overlay = !self.overlays.stack().is_empty()
            || self.builtin_text_context_menu.is_some()
            || !self.active_context_menus.is_empty()
            || !self.active_native_popups.is_empty();
        let devtools_owns_escape = self.inspector.enabled()
            && self.inspector.devtools().dock.is_docked()
            && self.devtools_panel_has_focus();
        let overflow_visible = self.exploded_view.hud.overflow_menu_open
            && self.devtools_content_viewport().size.x
                < unbound_devtools::EXPLODED_HUD_NARROW_BREAKPOINT;
        if self.exploded_view.hud.overflow_menu_open && !overflow_visible {
            self.exploded_view.hud.overflow_menu_open = false;
            self.sync_devtools_overlay_session();
        }
        let hud_menu_open = self.exploded_view.hud.filter_menu_open
            || overflow_visible
            || self
                .devtools_overlay_session
                .as_ref()
                .is_some_and(|s| s.menu_kind.is_exploded_hud_menu());
        if host_has_overlay
            || hud_menu_open
            || self.ctx.ime_preedit_active
            || self.pressed_key_session.is_some()
            || devtools_owns_escape
        {
            return None;
        }
        if self.inspector.devtools().pick_mode.is_active() {
            self.inspector.devtools_mut().pick_mode = unbound_devtools::DevToolsPickMode::Off;
            let _ = self.inspector.clear_pick();
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
            return Some(DirtyFlags::PAINT);
        }
        self.set_exploded_view_enabled(false);
        Some(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
    }

    /// 判断当前焦点是否位于 3D 爆炸视口或其双胶囊 HUD `FocusScope` 内。
    #[must_use]
    pub fn is_exploded_viewport_or_hud_scope_focused(&self) -> bool {
        self.exploded_view.is_active() && self.focus.focused().is_some_and(is_exploded_hud_focus_id)
    }

    /// 将焦点切入 3D 爆炸视口节点（供测试与键盘入口使用）。
    pub fn focus_exploded_viewport(&mut self, cause: FocusCause) -> bool {
        if !self.exploded_view.is_active() {
            return false;
        }
        if self
            .focus
            .request_focus_in_tree(
                self.collector.focus_tree(),
                EXPLODED_VIEWPORT_FOCUS_ID,
                cause,
            )
            .is_none()
        {
            self.focus.request_focus(EXPLODED_VIEWPORT_FOCUS_ID, cause);
        }
        self.sync_focus_context();
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
        true
    }

    /// 3D 爆炸视口与双胶囊 HUD 作用域专属键盘交互（严格限 3D 视口或 HUD `FocusScope` 聚焦时触发）：
    /// - `[` / `]`：微调层间距（`Shift` 精细步进 `1px`，默认 `4px`）；
    /// - `S`：切换当前选中/悬停层的 `Solo` 隔离态；
    /// - 裸 `R`：复位 3D 相机（严禁在文本输入、宿主未聚焦或其余检查视图作用域抢键；全局保留 `Alt+R`）；
    /// - `1` / `2` / `3`：切换 `Iso` / `Top` / `Side` 视角预设；
    /// - `+` / `=` / `-` / `0`：缩放相机与重置缩放（未锁相机）；
    /// - `Shift + 方向键`：平移相机（未锁相机）；
    /// - 未被 Roving 消费的裸方向键：旋转相机（或焦点在 `ZSpacingSlider` 时 `Up`/`Down` 微调层间距）。
    pub(crate) fn handle_exploded_viewport_key(
        &mut self,
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    ) -> Option<DirtyFlags> {
        if !pressed || !self.is_exploded_viewport_or_hud_scope_focused() {
            return None;
        }
        if modifiers.ctrl || modifiers.alt || modifiers.meta {
            return None;
        }
        if self.ctx.is_text_input_active() || self.ctx.ime_preedit_active {
            return None;
        }

        let focused_is_z_slider =
            self.focus.focused() == Some(FocusId::new(ExplodedHudControl::ZSpacingSlider.key()));

        let mut adjust_z_spacing = |delta: f32| -> DirtyFlags {
            let next = self.exploded_view.camera.z_spacing + delta;
            self.exploded_view.camera.set_z_spacing(next);
            self.exploded_view.user_custom_z_spacing = true;
            self.exploded_view.needs_initial_adaptive_spacing = false;
            self.exploded_view.transition = None;
            self.sync_exploded_router_resolver();
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
            DirtyFlags::PAINT
        };

        match key {
            AppKey::Character('[') | AppKey::Character('{') => {
                let step = if modifiers.shift || key == AppKey::Character('{') {
                    -1.0
                } else {
                    -4.0
                };
                return Some(adjust_z_spacing(step));
            }
            AppKey::Character(']') | AppKey::Character('}') => {
                let step = if modifiers.shift || key == AppKey::Character('}') {
                    1.0
                } else {
                    4.0
                };
                return Some(adjust_z_spacing(step));
            }
            AppKey::Character(c) if !modifiers.shift && c.eq_ignore_ascii_case(&'s') => {
                return Some(
                    self.apply_exploded_hud_control_action(ExplodedHudControl::ToggleSolo),
                );
            }
            AppKey::Character(c) if !modifiers.shift && c.eq_ignore_ascii_case(&'r') => {
                return Some(self.reset_exploded_camera());
            }
            AppKey::Character('1') if !modifiers.shift => {
                return Some(self.apply_exploded_hud_control_action(ExplodedHudControl::PresetIso));
            }
            AppKey::Character('2') if !modifiers.shift => {
                return Some(self.apply_exploded_hud_control_action(ExplodedHudControl::PresetTop));
            }
            AppKey::Character('3') if !modifiers.shift => {
                return Some(
                    self.apply_exploded_hud_control_action(ExplodedHudControl::PresetSide),
                );
            }
            AppKey::Up if focused_is_z_slider && !modifiers.shift => {
                return Some(adjust_z_spacing(4.0));
            }
            AppKey::Down if focused_is_z_slider && !modifiers.shift => {
                return Some(adjust_z_spacing(-4.0));
            }
            _ => {}
        }

        if self.exploded_view.lock_camera {
            return None;
        }

        match key {
            AppKey::Character('+') | AppKey::Character('=') => {
                self.exploded_view.transition = None;
                self.exploded_view.camera.zoom_by_steps(1.0);
                self.exploded_view.user_adjusted_camera = true;
                self.exploded_view.needs_initial_fit = false;
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                Some(DirtyFlags::PAINT)
            }
            AppKey::Character('-') | AppKey::Character('_') => {
                self.exploded_view.transition = None;
                self.exploded_view.camera.zoom_by_steps(-1.0);
                self.exploded_view.user_adjusted_camera = true;
                self.exploded_view.needs_initial_fit = false;
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                Some(DirtyFlags::PAINT)
            }
            AppKey::Character('0') if !modifiers.shift => {
                self.exploded_view.transition = None;
                self.exploded_view.camera.zoom = 1.0;
                self.exploded_view.user_adjusted_camera = true;
                self.exploded_view.needs_initial_fit = false;
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                Some(DirtyFlags::PAINT)
            }
            AppKey::Left | AppKey::Right | AppKey::Up | AppKey::Down if modifiers.shift => {
                let host_vp = self.devtools_content_viewport();
                let step = 24.0 / self.exploded_view.camera.zoom.max(0.25);
                let delta = match key {
                    AppKey::Left => Vec2::new(-step, 0.0),
                    AppKey::Right => Vec2::new(step, 0.0),
                    AppKey::Up => Vec2::new(0.0, -step),
                    AppKey::Down => Vec2::new(0.0, step),
                    _ => Vec2::ZERO,
                };
                self.exploded_view.transition = None;
                self.exploded_view.camera.pan_by(delta, host_vp.size);
                self.exploded_view.user_adjusted_camera = true;
                self.exploded_view.needs_initial_fit = false;
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                Some(DirtyFlags::PAINT)
            }
            AppKey::Left | AppKey::Right | AppKey::Up | AppKey::Down => {
                const ORBIT_STEP_DEG: f32 = 6.0;
                let (d_yaw, d_pitch) = match key {
                    AppKey::Left => (-ORBIT_STEP_DEG, 0.0),
                    AppKey::Right => (ORBIT_STEP_DEG, 0.0),
                    AppKey::Up => (0.0, ORBIT_STEP_DEG),
                    AppKey::Down => (0.0, -ORBIT_STEP_DEG),
                    _ => (0.0, 0.0),
                };
                self.exploded_view.transition = None;
                self.exploded_view.camera.orbit_by(d_yaw, d_pitch);
                self.exploded_view.user_adjusted_camera = true;
                self.exploded_view.needs_initial_fit = false;
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
                Some(DirtyFlags::PAINT)
            }
            _ => None,
        }
    }

    /// 发射独立于 `if docked` 门控的双胶囊 2D 悬浮 HUD 到 2D 叠加段（`DEBUG_LAYER = 255`），
    /// 并同步回放无头 `FocusPayload` 接入宿主 `FocusTree`/`FocusManager` 与 `SubElement::FocusRing`。
    pub(crate) fn emit_exploded_hud_overlay(
        &mut self,
        host_content_vp: Rect,
        regions: &mut Vec<HitRegion>,
        scale: f32,
    ) {
        if !self.exploded_view.is_active() {
            return;
        }
        if host_content_vp.size.x >= unbound_devtools::EXPLODED_HUD_NARROW_BREAKPOINT
            && self.exploded_view.hud.overflow_menu_open
        {
            self.exploded_view.hud.overflow_menu_open = false;
            self.sync_devtools_overlay_session();
        }
        let pick_mode = self.inspector.devtools().pick_mode.is_element();
        self.exploded_view.sync_hud_state(pick_mode);
        let focused_hud = self
            .focus
            .focused()
            .filter(|&id| is_exploded_hud_focus_id(id));
        self.exploded_view.hud.focused_key = focused_hud.map(FocusId::raw);
        self.exploded_view.hud.focus_visible = focused_hud.is_some() && self.focus.visual_active();

        let mut text_ctx = TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale: scale,
            caret_blink_visible: true,
        };
        let mut hud_out = emit_exploded_hud_with_text_ctx(
            host_content_vp,
            &self.exploded_view.hud,
            &mut text_ctx,
            self.ctx.surface_context().with_supports_backdrop(false),
        );
        crate::resolve_widget_output_icons(
            &mut hud_out.output,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.collector.transforms,
            None,
            scale,
            self.ctx.theme == ThemeKind::HighContrast,
        );
        self.exploded_view.last_hud_layout = hud_out.layout;

        let payload_base = self.collector.payloads.len() as u32;
        self.collector.payloads.extend(hud_out.output.payloads);
        for mut prim in hud_out.output.primitives {
            if payload_base != 0 && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim) {
                prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
            }
            self.collector.primitives.push(prim);
        }
        if let Some(mut hit) = hud_out.output.hit {
            hit.layer = DEBUG_LAYER;
            regions.push(hit);
        }
        for mut hit in hud_out.output.sub_hits {
            hit.layer = DEBUG_LAYER;
            regions.push(hit);
        }

        let _ = crate::devtools_input_host::replay_exploded_hud_focus_and_emit_adorner(
            hud_out.focus_payload,
            &mut self.collector.focus_tree,
            &mut self.focus,
            &mut self.collector.primitives,
            &mut self.collector.clips,
        );
        self.sync_focus_context();
    }
}

/// 在 `UiWorld` 中按显式键或 `inspector.rs` 前序高位合成键查找 `NodeId`（不借用整棵 `AppRuntime`）。
pub(crate) fn find_world_node_by_key_in_world(
    world: &unbound_world::UiWorld,
    key: u64,
) -> Option<NodeId> {
    if (key & (1u64 << 63)) != 0 {
        let root = world.root();
        if !root.is_none() {
            let mut synthetic = 1u64 << 63;
            for id in world.walk(root) {
                if world.node(id).desc.key == 0 {
                    synthetic += 1;
                    if synthetic == key {
                        return Some(id);
                    }
                }
            }
        }
        return None;
    }
    world.find_key(key)
}
