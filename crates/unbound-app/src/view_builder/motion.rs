//! lang-allow: 中文注释与文档
//! `ViewBuilder` 的 `motion` 域方法实现。

use crate::AnimationDemand;
use crate::KeyDiscriminator;
use crate::PendingWidget;
use crate::ViewBuilder;
use crate::WidgetSpec;
use crate::collapsible_split_pane::CollapsiblePaneRuntimeState;
use crate::container_depth_z_offset;
use crate::content_transition::ContentTransitionHostDesc;
use crate::content_transition::ContentTransitionHostState;
use crate::layout_transition::LayoutTransitionConfig;
use crate::mix_key;
use crate::presence::DynamicSplitPanesRuntimeState;
use crate::presence::PresenceMotionOutput;
use crate::presence::PresenceRuntimeState;
use rustc_hash::FxHashMap;
use unbound_abi::Dim;
use unbound_abi::Edges;
use unbound_abi::NodeFlags;
use unbound_abi::RawNodeDesc;
use unbound_anim::LayoutEnterHint;
use unbound_math::Rect;
use unbound_widgets::PageTransitionTransform;
use unbound_world::NodeId;

impl<'a> ViewBuilder<'a> {
    /// 声明式 FLIP 集合布局过渡作用域：对内部经 [`Self::layout_transition_item`] 标记的稳定业务键条目
    /// 自动执行容器局部坐标 `First / Last / Invert` 采样、纯视觉 `GpuTransform` + `Opacity` 注入与
    /// 只读 Ghost 退场动画；后续过渡帧严格走 Tier 1 `DirtyFlags::PAINT`（ZeroLayout），100% 兼容 [`Self::memo`]。
    #[track_caller]
    pub fn layout_transition_scope(
        &mut self,
        scope_key: u64,
        config: LayoutTransitionConfig,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.layout_transition_scope_with_desc(scope_key, RawNodeDesc::container(), config, build)
    }

    /// 带自定义容器布局描述符的声明式 FLIP 集合布局过渡作用域。
    #[track_caller]
    pub fn layout_transition_scope_with_desc(
        &mut self,
        scope_key: u64,
        desc: RawNodeDesc,
        config: LayoutTransitionConfig,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let config = config.with_parent_transition_active(self.is_in_layout_transition());
        let z_base = self.z_base;
        let begin_idx = self.pending.len();
        self.pending.push(PendingWidget {
            key: scope_key,
            node: unbound_world::no_node(),
            spec: WidgetSpec::LayoutTransitionScopeBegin { scope_key, config },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        let node = self.container(scope_key, desc, build);
        self.pending[begin_idx].node = node;
        self.pending.push(PendingWidget {
            key: scope_key,
            node,
            spec: WidgetSpec::LayoutTransitionScopeEnd { scope_key },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        node
    }

    /// 声明式 FLIP 集合布局过渡条目：必须传入跨帧稳定的业务键 `item_key`（严禁使用裸 `NodeId` 或虚拟化槽位下标）。
    #[track_caller]
    pub fn layout_transition_item(
        &mut self,
        item_key: u64,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.layout_transition_item_with_hint(
            item_key,
            RawNodeDesc::container(),
            unbound_anim::LayoutEnterHint::Auto,
            build,
        )
    }

    /// 带自定义容器描述符的声明式 FLIP 集合布局过渡条目。
    #[track_caller]
    pub fn layout_transition_item_with_desc(
        &mut self,
        item_key: u64,
        desc: RawNodeDesc,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.layout_transition_item_with_hint(
            item_key,
            desc,
            unbound_anim::LayoutEnterHint::Auto,
            build,
        )
    }

    /// 带自定义容器描述符与显式入场来源提示（真实新增 / 视口外滑入）的声明式 FLIP 布局过渡条目。
    #[track_caller]
    pub fn layout_transition_item_with_hint(
        &mut self,
        item_key: u64,
        desc: RawNodeDesc,
        enter_hint: unbound_anim::LayoutEnterHint,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.layout_transition_item_with_node_key(item_key, item_key, desc, enter_hint, build)
    }

    /// 内部共享辅助：以独立节点键 `node_key` 与 FLIP 业务键 `item_key` 包裹单个过渡条目。
    #[track_caller]
    fn layout_transition_item_with_node_key(
        &mut self,
        node_key: u64,
        item_key: u64,
        desc: RawNodeDesc,
        enter_hint: unbound_anim::LayoutEnterHint,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let z_base = self.z_base;
        let begin_idx = self.pending.len();
        self.pending.push(PendingWidget {
            key: node_key,
            node: unbound_world::no_node(),
            spec: WidgetSpec::LayoutTransitionItemBegin {
                item_key,
                enter_hint,
            },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        let node = self.container(node_key, desc, build);
        self.pending[begin_idx].node = node;
        self.pending.push(PendingWidget {
            key: node_key,
            node,
            spec: WidgetSpec::LayoutTransitionItemEnd { item_key },
            z_base,
            depth_z: container_depth_z_offset(z_base, self.depth.saturating_sub(1)),
        });
        node
    }

    /// 上报本帧声明式动画驱动需求（如自驱旋转、帧率档位或离散单次唤醒，ADR-0107）。
    pub fn request_animation_demand(&mut self, demand: AnimationDemand) {
        self.animation_demand.borrow_mut().request(demand);
    }

    /// 声明式动态矢量图标快捷方式（持续循环预设自动向框架注册动画保活，ADR-0107）。
    #[track_caller]
    pub fn animated_icon(&mut self, key: u64, desc: unbound_widgets::AnimatedIconDesc) -> NodeId {
        self.add(key, desc)
    }

    /// 声明 Win11 页面转场宿主容器。
    ///
    /// - 外层容器开启 `NodeFlags::CLIP`，防止子页在滑入或缩放阶段越界溢出到侧栏区域；
    /// - 内层列容器通过 GPU 2D 仿射变换应用 `transform.offset_x` / `offset_y` / `scale`
    ///   （不触发布局重排抖动），并在 `transform.opacity < 1.0` 时经不透明度作用域透传给全部子孙图元。
    pub fn page_transition_container(
        &mut self,
        key: impl KeyDiscriminator,
        transform: PageTransitionTransform,
        content: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let inner_key = mix_key(raw_key, 0x72a1_5170_0001);

        let mut outer_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        outer_desc.min_width = Dim::px(0.0);
        outer_desc.min_height = Dim::px(0.0);
        outer_desc.flex_grow = 1.0;
        outer_desc.flex_basis = Dim::px(0.0);

        let outer_rect = self.widget_rect(raw_key);

        let mut inner_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        inner_desc.min_width = Dim::px(0.0);
        inner_desc.min_height = Dim::px(0.0);
        inner_desc.flex_grow = 1.0;
        inner_desc.flex_basis = Dim::px(0.0);

        let scale = if transform.scale.is_finite() && transform.scale > 0.0 {
            transform.scale
        } else {
            1.0
        };
        let ox = if transform.offset_x.is_finite() {
            transform.offset_x
        } else {
            0.0
        };
        let oy = if transform.offset_y.is_finite() {
            transform.offset_y
        } else {
            0.0
        };
        let has_motion =
            transform.active || ox.abs() > 1e-4 || oy.abs() > 1e-4 || (scale - 1.0).abs() > 1e-4;
        if has_motion {
            // 若存在缩放且已有上一帧容器矩形，以容器中心作为缩放枢轴消除原点漂移。
            let (pivot_dx, pivot_dy) = if (scale - 1.0).abs() > 1e-4 {
                if let Some(rect) = outer_rect {
                    let cx = rect.origin.x + rect.width() * 0.5;
                    let cy = rect.origin.y + rect.height() * 0.5;
                    (cx * (1.0 - scale), cy * (1.0 - scale))
                } else {
                    (0.0, 0.0)
                }
            } else {
                (0.0, 0.0)
            };
            inner_desc =
                inner_desc.transform([scale, 0.0, 0.0, scale, ox + pivot_dx, oy + pivot_dy]);
        }

        let opacity = if transform.opacity.is_finite() {
            transform.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let apply_opacity = transform.active && opacity < 1.0;

        self.container(raw_key, outer_desc, |ui| {
            if apply_opacity {
                ui.container_with_opacity(inner_key, inner_desc, opacity, content);
            } else {
                ui.container(inner_key, inner_desc, content);
            }
        })
    }

    /// 在带转场变换与不透明度作用域的图层容器内构建页面子树（`content_transition_host` 内部复用）。
    fn emit_transition_layer(
        &mut self,
        layer_key: u64,
        outer_rect: Option<Rect>,
        transform: PageTransitionTransform,
        absolute: bool,
        content: impl FnOnce(&mut Self),
    ) -> NodeId {
        let mut layer_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0));
        layer_desc.min_width = Dim::px(0.0);
        layer_desc.min_height = Dim::px(0.0);
        if absolute {
            layer_desc = layer_desc.absolute().inset(unbound_abi::Edges::all(0.0));
        } else {
            layer_desc.flex_grow = 1.0;
            layer_desc.flex_basis = Dim::px(0.0);
        }

        let scale = if transform.scale.is_finite() && transform.scale > 0.0 {
            transform.scale
        } else {
            1.0
        };
        let ox = if transform.offset_x.is_finite() {
            transform.offset_x
        } else {
            0.0
        };
        let oy = if transform.offset_y.is_finite() {
            transform.offset_y
        } else {
            0.0
        };
        let has_motion =
            transform.active || ox.abs() > 1e-4 || oy.abs() > 1e-4 || (scale - 1.0).abs() > 1e-4;
        if has_motion {
            let (pivot_dx, pivot_dy) = if (scale - 1.0).abs() > 1e-4 {
                if let Some(rect) = outer_rect {
                    let cx = rect.origin.x + rect.width() * 0.5;
                    let cy = rect.origin.y + rect.height() * 0.5;
                    (cx * (1.0 - scale), cy * (1.0 - scale))
                } else {
                    (0.0, 0.0)
                }
            } else {
                (0.0, 0.0)
            };
            layer_desc =
                layer_desc.transform([scale, 0.0, 0.0, scale, ox + pivot_dx, oy + pivot_dy]);
        }

        let opacity = if transform.opacity.is_finite() {
            transform.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if transform.active && opacity < 1.0 {
            self.container_with_opacity(layer_key, layer_desc, opacity, content)
        } else {
            self.container(layer_key, layer_desc, content)
        }
    }

    /// 声明统一内容切换宿主：集成双轨转场、方向推导、`ScopedFreeze` 作用域保活与防闪烁加载门控。
    ///
    /// - 外层容器强制开启 `NodeFlags::CLIP`，防止双轨滑入/滑出越界溢出；
    /// - `DualSlide` / `CrossFade` 模式下退场页与入场页以绝对定位叠放，退场页在动画结束前
    ///   免于 `WidgetStateStore` 回收，收敛后自动按 `MountPolicy` 冻结或卸载；
    /// - 退场页不可渲染、未水合或显式指定时自动降级为 `SingleEnter` 单页入场；
    /// - 异步加载期严格联动 `LoadingGateState::content_ready()` 与 `ScrollRestoreTicket`。
    #[track_caller]
    pub fn content_transition_host(
        &mut self,
        key: impl KeyDiscriminator,
        desc: ContentTransitionHostDesc,
        mut render_page: impl FnMut(&mut Self, u64),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let host_key = self.scoped_key(raw_key);
        let policy = self.ctx.motion_policy;

        let (sync_result, gate_snapshots) = {
            let mut store = self.widget_state.borrow_mut();
            let mut host_state = store
                .remove_state::<ContentTransitionHostState>(host_key)
                .unwrap_or_else(|| {
                    ContentTransitionHostState::new(desc.active_page_id, desc.default_mount_policy)
                });
            let result = host_state.sync_with_loading_policy(
                &desc,
                policy,
                self.ctx.loading_feedback_policy,
                &mut store,
            );
            let mut gates = FxHashMap::default();
            for &scope_id in &result.mount_outcome.render_scopes {
                if let Some(gate) = host_state.loading_gate(scope_id) {
                    gates.insert(scope_id, *gate);
                }
            }
            store.insert_state(host_key, host_state);
            (result, gates)
        };

        {
            let mut anims = self.active_content_animations.borrow_mut();
            if sync_result.needs_animation || sync_result.next_discrete_wake_ms.is_some() {
                anims.content_hosts.push(host_key);
            }
            if sync_result.needs_animation {
                anims.has_continuous = true;
            }
            if let Some(wake_ms) = sync_result.next_discrete_wake_ms {
                anims.record_discrete_wake_ms(wake_ms);
            }
            if !sync_result.ready_scroll_keys.is_empty() {
                anims
                    .ready_scroll_keys
                    .extend(sync_result.ready_scroll_keys);
            }
        }

        let mut outer_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .flags(NodeFlags::CLIP);
        outer_desc.min_width = Dim::px(0.0);
        outer_desc.min_height = Dim::px(0.0);
        outer_desc.flex_grow = 1.0;
        outer_desc.flex_basis = Dim::px(0.0);

        let outer_rect = self.widget_rect(raw_key);
        let frame = sync_result.frame;
        let has_dual_layer = frame.outgoing_route_id.is_some() && frame.outgoing.is_some();

        self.container(raw_key, outer_desc, |host_ui| {
            // 1. 若存在可渲染退场页（DualSlide / CrossFade），先以绝对定位在底层绘制退场页。
            if let (Some(outgoing_id), Some(outgoing_transform)) =
                (frame.outgoing_route_id, frame.outgoing)
            {
                let out_layer_key = mix_key(raw_key, 0x0007_0001u64 ^ outgoing_id);
                let out_gate = gate_snapshots.get(&outgoing_id).copied();
                host_ui.emit_transition_layer(
                    out_layer_key,
                    outer_rect,
                    outgoing_transform,
                    true,
                    |layer_ui| {
                        layer_ui.with_state_scope(outgoing_id, |scoped_ui| {
                            scoped_ui.emit_content_page_with_loading(
                                outgoing_id,
                                &desc,
                                out_gate,
                                policy,
                                &mut render_page,
                            );
                        });
                    },
                );
            }

            // 2. 绘制当前激活入场页：双轨期绝对定位叠放于顶层，单页/静止期走常规流式布局。
            let incoming_id = frame.incoming_route_id;
            if sync_result
                .mount_outcome
                .render_scopes
                .contains(&incoming_id)
            {
                let in_layer_key = mix_key(raw_key, 0x0007_0002u64 ^ incoming_id);
                let in_gate = gate_snapshots.get(&incoming_id).copied();
                host_ui.emit_transition_layer(
                    in_layer_key,
                    outer_rect,
                    frame.incoming,
                    has_dual_layer,
                    |layer_ui| {
                        layer_ui.with_state_scope(incoming_id, |scoped_ui| {
                            scoped_ui.emit_content_page_with_loading(
                                incoming_id,
                                &desc,
                                in_gate,
                                policy,
                                &mut render_page,
                            );
                        });
                    },
                );
            }

            // 3. 其余 `MountPolicy::Eager` 常驻非激活页保持零尺寸隐藏挂载，避免销毁局部状态。
            for &eager_id in &sync_result.mount_outcome.render_scopes {
                if eager_id == incoming_id || frame.outgoing_route_id == Some(eager_id) {
                    continue;
                }
                let eager_layer_key = mix_key(raw_key, 0x0007_0003u64 ^ eager_id);
                let hidden_desc = RawNodeDesc::container()
                    .column()
                    .absolute()
                    .width(Dim::px(0.0))
                    .height(Dim::px(0.0))
                    .flags(NodeFlags::CLIP);
                let eager_gate = gate_snapshots.get(&eager_id).copied();
                host_ui.container_with_opacity(eager_layer_key, hidden_desc, 0.0, |layer_ui| {
                    layer_ui.with_state_scope(eager_id, |scoped_ui| {
                        scoped_ui.emit_content_page_with_loading(
                            eager_id,
                            &desc,
                            eager_gate,
                            policy,
                            &mut render_page,
                        );
                    });
                });
            }
        })
    }

    /// 返回当前视图构建路径是否处于任意活跃的祖先布局过渡作用域内（`ParentTransitionActive`）。
    ///
    /// 分栏、侧栏与动态多栏在活跃过渡期间会自动压栈广播该信号，
    /// 下游 [`Self::layout_transition_scope_with_desc`] 默认据此抑制次级 FLIP 重排（ADR-0161）。
    #[inline]
    #[must_use]
    pub fn is_in_layout_transition(&self) -> bool {
        self.transition_scope.is_in_layout_transition()
    }

    /// 在作用域闭包内按 `active` 条件压入/弹出 [`TransitionScopeContext`] 广播标志。
    pub fn with_transition_scope<R>(
        &mut self,
        scope_key: u64,
        active: bool,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if active {
            self.transition_scope.push(scope_key);
        }
        let result = f(self);
        if active {
            self.transition_scope.pop();
        }
        result
    }

    /// 无节点纯状态机 Presence 原语（ADR-0161）。
    ///
    /// **严格保证**：零 `UiWorld` 节点、零布局槽位、零空节点描述。
    /// 可驱动自定义浮动面板、自绘覆盖层或条件显隐容器，并在退场帧立即指示
    /// `should_mount_live == false` 以解除活体子树生命周期与交互残留。
    #[track_caller]
    pub fn use_presence_motion(
        &mut self,
        key: u64,
        open: bool,
        options: unbound_anim::PresenceMotionOptions,
    ) -> PresenceMotionOutput {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let policy = self.ctx.motion_policy;
        let suppression = if self.transition_scope.is_in_layout_transition() {
            unbound_anim::PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE
        } else {
            unbound_anim::PresenceSuppressionReason::NONE
        };
        let (sample, is_active, last_suppression, target_present, ghost_policy, immediate_cb) = {
            let mut store = self.widget_state.borrow_mut();
            let st = store.use_state_or_init::<PresenceRuntimeState>(effective_key, || {
                PresenceRuntimeState::new(open, options)
            });
            let cb = st.sync_declarative(open, options, false, policy, suppression, None);
            (
                st.sample(policy),
                st.is_transitioning(),
                st.last_suppression(),
                st.target_present(),
                st.ghost_policy(),
                cb,
            )
        };
        if let Some((settled_open, cb)) = immediate_cb {
            cb(settled_open);
        }
        if is_active {
            let mut anims = self.active_content_animations.borrow_mut();
            if !anims.presence_motions.contains(&effective_key) {
                anims.presence_motions.push(effective_key);
            }
            anims.has_continuous = true;
        }
        let should_mount_live = target_present;
        let should_emit_ghost = !should_mount_live && is_active && ghost_policy.allows_ghost();
        PresenceMotionOutput {
            sample,
            ghost_policy,
            suppression: last_suppression,
            should_mount_live,
            should_emit_ghost,
        }
    }

    /// 查询由运行时自动托管的可折叠分栏、侧栏、Presence 状态机或动态多栏当前是否处于活跃过渡态。
    ///
    /// 供外层列表/网格视图在侧栏推挤过渡期抑制 FLIP 重排或延迟调度缩略图（ADR-0129 / ADR-0161）。
    /// 向后兼容保留；新代码可优先读取 [`Self::is_in_layout_transition`]。
    #[must_use]
    pub fn is_pane_transitioning(&self, key: u64) -> bool {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        if self.transition_scope.contains_key(effective_key) {
            return true;
        }
        let store = self.widget_state.borrow();
        store
            .get::<CollapsiblePaneRuntimeState>(effective_key)
            .is_some_and(CollapsiblePaneRuntimeState::is_transitioning)
            || store
                .get::<PresenceRuntimeState>(effective_key)
                .is_some_and(PresenceRuntimeState::is_transitioning)
            || store
                .get::<DynamicSplitPanesRuntimeState>(effective_key)
                .is_some_and(DynamicSplitPanesRuntimeState::is_transitioning)
    }
}
