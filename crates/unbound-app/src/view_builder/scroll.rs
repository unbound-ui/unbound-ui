use crate::PendingWidget;
use crate::ScrollScopeBeginSpec;
use crate::ScrollViewConfig;
use crate::ViewBuilder;
use crate::WidgetSpec;
use crate::container_depth_z_offset;
use crate::scrollbar_is_hovered;
use crate::scrollbar_thumb_rect_for;
use crate::scrollbar_track_rect_for;
use unbound_abi::Dim;
use unbound_abi::NodeFlags;
use unbound_abi::RawNodeDesc;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_world::NodeDebugMeta;
use unbound_world::NodeId;

impl<'a> ViewBuilder<'a> {
    #[must_use]
    pub fn scroll_offset(&self, area_id: u64) -> Vec2 {
        let effective_key = if !self.key_scope.is_root() && area_id != 0 {
            self.key_scope.key(area_id)
        } else {
            area_id
        };
        self.widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(effective_key)
            .map_or(Vec2::ZERO, unbound_widgets::ScrollState::offset)
    }

    pub fn sync_ephemeral_route_scroll(
        &self,
        host_key: u64,
        route_id: u64,
        scroll_area_id: u64,
        suppress_restore: bool,
    ) {
        #[derive(Default)]
        struct EphemeralRouteScrollMemory {
            last_route: Option<(u64, u64)>,
            offsets: std::collections::BTreeMap<u64, f32>,
        }

        let scope_key = |id: u64| {
            if !self.key_scope.is_root() && id != 0 {
                self.key_scope.key(id)
            } else {
                id
            }
        };
        let effective_host = scope_key(host_key);
        let effective_scroll = scope_key(scroll_area_id);
        let mut store = self.widget_state.borrow_mut();
        let prev = store
            .get::<EphemeralRouteScrollMemory>(effective_host)
            .and_then(|mem| mem.last_route);
        if let Some((prev_route_id, prev_scroll_id)) = prev
            && prev_route_id != route_id
        {
            let prev_y = store
                .get::<unbound_widgets::ScrollState>(prev_scroll_id)
                .map_or(0.0, |st| st.offset().y);
            let saved_target_y = {
                let mem = store.entry::<EphemeralRouteScrollMemory>(effective_host);
                if prev_y > 0.0 {
                    mem.offsets.insert(prev_route_id, prev_y);
                } else {
                    mem.offsets.remove(&prev_route_id);
                }
                mem.last_route = Some((route_id, effective_scroll));
                mem.offsets.get(&route_id).copied()
            };
            if !suppress_restore
                && let Some(saved_y) = saved_target_y
                && saved_y > 0.0
                && store
                    .get::<unbound_widgets::ScrollState>(effective_scroll)
                    .is_none()
            {
                let st = store.entry::<unbound_widgets::ScrollState>(effective_scroll);
                st.set_offset_unclamped(Vec2::new(0.0, saved_y));
            }
        } else if prev.is_none() {
            let mem = store.entry::<EphemeralRouteScrollMemory>(effective_host);
            mem.last_route = Some((route_id, effective_scroll));
        }
    }

    #[must_use]
    pub fn scroll_max_offset(&self, area_id: u64) -> Vec2 {
        let effective_key = if !self.key_scope.is_root() && area_id != 0 {
            self.key_scope.key(area_id)
        } else {
            area_id
        };
        self.scroll_areas
            .borrow()
            .iter()
            .rev()
            .find(|area| area.id == effective_key)
            .map_or(Vec2::ZERO, |area| area.to_scroll_view_desc().max_offset())
    }

    #[must_use]
    pub fn is_scrollbar_dragging(&self, key: u64) -> bool {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        self.widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(effective_key)
            .is_some_and(|st| st.dragging().is_some())
    }

    #[must_use]
    pub fn is_scrollbar_hovered(&self, key: u64) -> bool {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let areas = self.scroll_areas.borrow();
        let store = self.widget_state.borrow();
        scrollbar_is_hovered(
            &areas,
            &store,
            self.ctx.hovered,
            self.pointer,
            effective_key,
        )
    }

    #[must_use]
    pub fn scrollbar_track_rect(
        &self,
        key: u64,
        axis: unbound_widgets::ScrollbarAxis,
    ) -> Option<Rect> {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let areas = self.scroll_areas.borrow();
        let store = self.widget_state.borrow();
        scrollbar_track_rect_for(&areas, &store, effective_key, axis)
    }

    #[must_use]
    pub fn scrollbar_thumb_rect(
        &self,
        key: u64,
        axis: unbound_widgets::ScrollbarAxis,
    ) -> Option<Rect> {
        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let areas = self.scroll_areas.borrow();
        let store = self.widget_state.borrow();
        scrollbar_thumb_rect_for(&areas, &store, effective_key, axis)
    }

    pub fn register_scroll_area(&mut self, mut area: unbound_widgets::ScrollableArea) {
        if !self.key_scope.is_root() && area.id != 0 {
            area.id = self.key_scope.key(area.id);
        }
        if area.host_node.is_none() {
            area.host_node = Some(self.parent);
        }
        if area.layer == unbound_widgets::scroll::SCROLL_LAYER
            && crate::layout_pending::ZResolver::is_portal(self.z_base)
        {
            area.layer = unbound_input::HitLayer::from_z(self.z_base);
        }
        if area.z == 0 {
            area.z = crate::layout_pending::ZResolver::resolve_scrollbar(self.z_base);
        }
        self.collector.register_scroll_area(area);
    }

    #[track_caller]
    pub fn scroll_view(
        &mut self,
        key: u64,
        config: ScrollViewConfig,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let ScrollViewConfig {
            desc,
            axes,
            visibility,
            style,
            persistence,
            adaptive,
            overscroll_behavior,
        } = config;
        let default_full_size = || {
            let mut d = RawNodeDesc::container()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0));
            d.flex_shrink = 0.0;
            d
        };
        let (outer_desc, inner_desc, debug_name) = if adaptive {
            let mut desc = desc.unwrap_or_else(RawNodeDesc::container);
            let content_padding = core::mem::replace(&mut desc.padding, unbound_abi::Edges::ZERO);
            let content_gap_row = core::mem::replace(&mut desc.gap_row, 0.0);
            let content_gap_column = core::mem::replace(&mut desc.gap_column, 0.0);
            desc = match axes {
                unbound_widgets::ScrollAxis::Horizontal => desc
                    .row()
                    .width(Dim::AUTO)
                    .flags(NodeFlags::CLIP | NodeFlags::SCROLL_X),
                unbound_widgets::ScrollAxis::Both => desc
                    .column()
                    .height(Dim::AUTO)
                    .flags(NodeFlags::CLIP | NodeFlags::SCROLL_X | NodeFlags::SCROLL_Y),
                unbound_widgets::ScrollAxis::Vertical => desc
                    .column()
                    .height(Dim::AUTO)
                    .flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y),
            };
            desc.flex_basis = Dim::AUTO;
            desc.flex_grow = 1.0;
            desc.flex_shrink = 1.0;
            if desc.min_width == Dim::AUTO {
                desc.min_width = Dim::px(0.0);
            }
            if desc.min_height == Dim::AUTO {
                desc.min_height = Dim::px(0.0);
            }
            let mut inner = match axes {
                unbound_widgets::ScrollAxis::Horizontal => RawNodeDesc::container()
                    .row()
                    .height(Dim::percent(100.0))
                    .width(Dim::AUTO)
                    .padding(content_padding),
                unbound_widgets::ScrollAxis::Both => {
                    RawNodeDesc::container().column().padding(content_padding)
                }
                unbound_widgets::ScrollAxis::Vertical => RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .height(Dim::AUTO)
                    .padding(content_padding),
            };
            inner.gap_row = content_gap_row;
            inner.gap_column = content_gap_column;
            inner.flex_shrink = 0.0;
            (desc, inner, "AdaptiveScrollView")
        } else if matches!(axes, unbound_widgets::ScrollAxis::Both) {
            let desc = desc
                .unwrap_or_else(default_full_size)
                .column()
                .flags(NodeFlags::CLIP | NodeFlags::SCROLL_X | NodeFlags::SCROLL_Y);
            let mut inner = RawNodeDesc::container().column();
            inner.flex_shrink = 0.0;
            (desc, inner, "ScrollView")
        } else {
            let vertical = matches!(axes, unbound_widgets::ScrollAxis::Vertical);
            let mut desc = desc.unwrap_or_else(default_full_size);
            let content_padding = core::mem::replace(&mut desc.padding, unbound_abi::Edges::ZERO);
            if vertical {
                desc = desc.column().flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y);
            } else {
                desc = desc.row().flags(NodeFlags::CLIP | NodeFlags::SCROLL_X);
            }
            let mut inner = if vertical {
                RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .gap(12.0)
                    .padding(content_padding)
            } else {
                RawNodeDesc::container()
                    .row()
                    .height(Dim::percent(100.0))
                    .gap(12.0)
                    .padding(content_padding)
            };
            inner.flex_shrink = 0.0;
            (desc, inner, "ScrollView")
        };

        let (effective_key, scroll_node) =
            self.reconcile_node(key, outer_desc, core::panic::Location::caller());
        self.world.set_debug_meta_if_absent(
            scroll_node,
            NodeDebugMeta::new(debug_name).with_role_name("ScrollView"),
        );
        let parent_saved = core::mem::replace(&mut self.parent, scroll_node);
        let content_key = effective_key
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(17);
        let (_, content_node) =
            self.reconcile_node(content_key, inner_desc, core::panic::Location::caller());
        self.pending.push(PendingWidget {
            key: effective_key,
            node: scroll_node,
            spec: WidgetSpec::ScrollScopeBegin(Box::new(ScrollScopeBeginSpec {
                scroll_key: effective_key,
                content_node,
                axis: axes,
                scrollbar_visibility: visibility,
                scrollbar_style: style,
                persistence,
                viewport_depth_z: container_depth_z_offset(self.z_base, self.depth),
                scrollbar_host_rect: None,
                scrollbar_host_node: None,
                overscroll_behavior,
            })),
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        self.parent = content_node;
        let prev_depth = self.depth;
        self.depth = self.depth.saturating_add(1);
        build(self);
        self.depth = prev_depth;
        self.pending.push(PendingWidget {
            key: effective_key
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(18),
            node: scroll_node,
            spec: WidgetSpec::ScrollScopeEnd,
            z_base: self.z_base,
            depth_z: container_depth_z_offset(self.z_base, self.depth.saturating_sub(1)),
        });
        self.parent = parent_saved;
        scroll_node
    }
}
