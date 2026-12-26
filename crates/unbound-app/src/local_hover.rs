use unbound_math::{Rect, Vec2};

use crate::AppEvent;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalHoverState {
    hovered_node: Option<u64>,
    local_pos: Option<Vec2>,
}

impl LocalHoverState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            hovered_node: None,
            local_pos: None,
        }
    }

    #[must_use]
    pub const fn hovered_node(&self) -> Option<u64> {
        self.hovered_node
    }

    #[must_use]
    pub const fn local_pos(&self) -> Option<Vec2> {
        self.local_pos
    }

    #[must_use]
    pub fn is_node_hovered(&self, node: u64) -> bool {
        self.hovered_node == Some(node)
    }

    pub fn update(&mut self, world_pos: Vec2, hovered: Option<(u64, Rect)>) -> Vec<AppEvent> {
        let mut events = Vec::with_capacity(2);
        match hovered {
            Some((node, rect)) => {
                let local_pos = Vec2::new(world_pos.x - rect.origin.x, world_pos.y - rect.origin.y);
                match self.hovered_node {
                    Some(prev) if prev == node => {
                        if self.local_pos != Some(local_pos) {
                            self.local_pos = Some(local_pos);
                            events.push(AppEvent::NodePointerMove { node, local_pos });
                        }
                    }
                    Some(prev) => {
                        events.push(AppEvent::NodePointerLeave { node: prev });
                        self.hovered_node = Some(node);
                        self.local_pos = Some(local_pos);
                        events.push(AppEvent::NodePointerEnter { node, local_pos });
                    }
                    None => {
                        self.hovered_node = Some(node);
                        self.local_pos = Some(local_pos);
                        events.push(AppEvent::NodePointerEnter { node, local_pos });
                    }
                }
            }
            None => {
                if let Some(prev) = self.hovered_node.take() {
                    self.local_pos = None;
                    events.push(AppEvent::NodePointerLeave { node: prev });
                } else {
                    self.local_pos = None;
                }
            }
        }
        events
    }

    pub fn clear(&mut self) -> Option<AppEvent> {
        self.local_pos = None;
        self.hovered_node
            .take()
            .map(|node| AppEvent::NodePointerLeave { node })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_hover_emits_enter_move_switch_and_leave_with_local_coordinates() {
        let mut state = LocalHoverState::new();
        let rect_a = Rect::new(100.0, 50.0, 200.0, 80.0);
        let rect_b = Rect::new(320.0, 50.0, 120.0, 80.0);

        let enter_a = state.update(Vec2::new(125.0, 70.0), Some((1, rect_a)));
        assert_eq!(
            enter_a,
            vec![AppEvent::NodePointerEnter {
                node: 1,
                local_pos: Vec2::new(25.0, 20.0),
            }]
        );
        assert!(state.is_node_hovered(1));
        assert_eq!(state.local_pos(), Some(Vec2::new(25.0, 20.0)));

        assert!(
            state
                .update(Vec2::new(125.0, 70.0), Some((1, rect_a)))
                .is_empty()
        );

        let move_a = state.update(Vec2::new(140.0, 90.0), Some((1, rect_a)));
        assert_eq!(
            move_a,
            vec![AppEvent::NodePointerMove {
                node: 1,
                local_pos: Vec2::new(40.0, 40.0),
            }]
        );

        let switch = state.update(Vec2::new(330.0, 65.0), Some((2, rect_b)));
        assert_eq!(
            switch,
            vec![
                AppEvent::NodePointerLeave { node: 1 },
                AppEvent::NodePointerEnter {
                    node: 2,
                    local_pos: Vec2::new(10.0, 15.0),
                },
            ]
        );
        assert_eq!(state.hovered_node(), Some(2));

        let leave_b = state.update(Vec2::new(10.0, 10.0), None);
        assert_eq!(leave_b, vec![AppEvent::NodePointerLeave { node: 2 }]);
        assert_eq!(state.hovered_node(), None);
        assert_eq!(state.local_pos(), None);
    }

    #[test]
    fn local_hover_clear_emits_leave_once() {
        let mut state = LocalHoverState::new();
        let rect = Rect::new(10.0, 20.0, 50.0, 50.0);
        let _ = state.update(Vec2::new(20.0, 30.0), Some((9, rect)));
        assert_eq!(state.clear(), Some(AppEvent::NodePointerLeave { node: 9 }));
        assert_eq!(state.clear(), None);
    }
}
