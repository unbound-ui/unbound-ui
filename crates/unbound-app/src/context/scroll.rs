use crate::AppContext;
use crate::EdgeAutoScrollLease;
use crate::ScrollCommand;
use crate::scrollbar_is_hovered;
use crate::scrollbar_thumb_rect_for;
use crate::scrollbar_track_rect_for;
use unbound_math::Rect;
use unbound_math::Vec2;

impl AppContext {
    #[must_use]
    pub fn scroll_offset(&self, area_id: u64) -> Vec2 {
        for cmd in self.scroll_commands.iter().rev() {
            match cmd {
                ScrollCommand::Reset { id } if *id == area_id => {
                    return Vec2::ZERO;
                }
                ScrollCommand::ScrollTo {
                    id,
                    offset,
                    immediate: true,
                } if *id == area_id => {
                    let areas = self.scroll_areas.borrow();
                    if let Some(area) = areas.iter().rev().find(|a| a.id == area_id) {
                        return area.to_scroll_view_desc().clamp_offset(*offset);
                    }
                    let mut fallback = unbound_widgets::ScrollViewDesc::new(
                        Rect::new(0.0, 0.0, 1.0, 1.0),
                        Vec2::new(offset.x.max(0.0) + 1.0, offset.y.max(0.0) + 1.0),
                    );
                    fallback.axis = unbound_widgets::ScrollAxis::Both;
                    return fallback.clamp_offset(*offset);
                }
                _ => {}
            }
        }
        self.widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(area_id)
            .map_or(Vec2::ZERO, unbound_widgets::ScrollState::offset)
    }

    #[must_use]
    pub fn scroll_max_offset(&self, area_id: u64) -> Vec2 {
        self.scroll_areas
            .borrow()
            .iter()
            .rev()
            .find(|area| area.id == area_id)
            .map_or(Vec2::ZERO, |area| area.to_scroll_view_desc().max_offset())
    }

    #[must_use]
    pub fn is_scrollbar_hovered(&self, key: u64) -> bool {
        let areas = self.scroll_areas.borrow();
        let store = self.widget_state.borrow();
        scrollbar_is_hovered(&areas, &store, self.hovered, self.pointer, key)
    }

    #[must_use]
    pub fn scrollbar_track_rect(
        &self,
        key: u64,
        axis: unbound_widgets::ScrollbarAxis,
    ) -> Option<Rect> {
        let areas = self.scroll_areas.borrow();
        let store = self.widget_state.borrow();
        scrollbar_track_rect_for(&areas, &store, key, axis)
    }

    #[must_use]
    pub fn scrollbar_thumb_rect(
        &self,
        key: u64,
        axis: unbound_widgets::ScrollbarAxis,
    ) -> Option<Rect> {
        let areas = self.scroll_areas.borrow();
        let store = self.widget_state.borrow();
        scrollbar_thumb_rect_for(&areas, &store, key, axis)
    }

    pub fn scroll_to(&mut self, area_id: u64, offset: Vec2) {
        self.scroll_commands.push(ScrollCommand::ScrollTo {
            id: area_id,
            offset,
            immediate: true,
        });
    }

    pub fn scroll_to_smooth(&mut self, area_id: u64, offset: Vec2) {
        self.scroll_commands.push(ScrollCommand::ScrollTo {
            id: area_id,
            offset,
            immediate: false,
        });
    }

    pub fn scroll_by(&mut self, area_id: u64, delta: Vec2) {
        self.scroll_commands.push(ScrollCommand::ScrollBy {
            id: area_id,
            delta,
            immediate: true,
        });
    }

    pub fn scroll_into_view(&mut self, area_id: u64, target: Rect) {
        self.scroll_commands.push(ScrollCommand::ScrollIntoView {
            id: area_id,
            target,
            immediate: true,
        });
    }

    pub fn reset_scroll(&mut self, area_id: u64) {
        self.scroll_commands
            .push(ScrollCommand::Reset { id: area_id });
    }

    pub fn mark_scroll_content_ready(&mut self, key: impl Into<unbound_widgets::PersistKey>) {
        self.scroll_commands
            .push(ScrollCommand::MarkContentReady { key: key.into() });
    }

    pub fn override_pending_scroll_target(
        &mut self,
        key: impl Into<unbound_widgets::PersistKey>,
        offset: Vec2,
    ) {
        self.scroll_commands
            .push(ScrollCommand::OverridePendingTarget {
                key: key.into(),
                offset,
            });
    }

    pub fn set_scroll_offset(&self, key: u64, offset: Vec2) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::ScrollState>(key);
        st.set_offset_unclamped(offset);
    }

    #[must_use]
    pub fn is_scrollbar_dragging(&self, key: u64) -> bool {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(key)
            .is_some_and(|st| st.dragging().is_some())
    }

    #[must_use]
    pub fn is_any_scrollbar_dragging(&self) -> bool {
        let areas = self.scroll_areas.borrow();
        let logical = self.logical_viewports.borrow();
        let store = self.widget_state.borrow();
        areas.iter().any(|area| {
            store
                .get::<unbound_widgets::ScrollState>(area.id)
                .is_some_and(|st| st.dragging().is_some())
        }) || logical.iter().any(|area| {
            store
                .get::<unbound_widgets::LogicalScrollbar>(area.id)
                .is_some_and(unbound_widgets::LogicalScrollbar::is_dragging)
        })
    }

    pub fn consume_scroll(&mut self, delta: Vec2) {
        self.scroll_consumed += delta;
    }

    pub fn set_edge_autoscroll(&mut self, lease: Option<EdgeAutoScrollLease>) {
        self.edge_autoscroll = lease;
        self.edge_autoscroll_request = Some(lease);
    }

    pub fn clear_edge_autoscroll(&mut self) {
        self.set_edge_autoscroll(None);
    }

    #[must_use]
    pub const fn edge_autoscroll(&self) -> Option<EdgeAutoScrollLease> {
        self.edge_autoscroll
    }
}
