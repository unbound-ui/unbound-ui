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
use unbound_abi::NodeFlags;
use unbound_abi::RawNodeDesc;
use unbound_math::Rect;
use unbound_widgets::PageTransitionTransform;
use unbound_world::NodeId;

impl<'a> ViewBuilder<'a> {
    #[track_caller]
    pub fn layout_transition_scope(
        &mut self,
        scope_key: u64,
        config: LayoutTransitionConfig,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.layout_transition_scope_with_desc(scope_key, RawNodeDesc::container(), config, build)
    }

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

    #[track_caller]
    pub(crate) fn layout_transition_item_with_node_key(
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

    pub fn request_animation_demand(&mut self, demand: AnimationDemand) {
        self.animation_demand.borrow_mut().request(demand);
    }

    #[track_caller]
    pub fn animated_icon(&mut self, key: u64, desc: unbound_widgets::AnimatedIconDesc) -> NodeId {
        self.add(key, desc)
    }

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

    #[inline]
    #[must_use]
    pub fn is_in_layout_transition(&self) -> bool {
        self.transition_scope.is_in_layout_transition()
    }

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
