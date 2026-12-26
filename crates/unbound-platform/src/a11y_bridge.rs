use accesskit::{Action, ActionData, ActionRequest, NodeId, TreeUpdate};
use unbound_a11y::{A11yAction, Semantics};

pub trait A11yTransport {
    fn send(&mut self, update: TreeUpdate);

    fn wants_update(&self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct A11yRequest {
    pub node: u64,
    pub action: A11yAction,
    pub value: Option<String>,
}

pub struct A11yBridge<T: A11yTransport> {
    transport: T,
    enabled: bool,
    updates: u64,
    requests: u64,
}

impl<T: A11yTransport> A11yBridge<T> {
    #[must_use]
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            enabled: false,
            updates: 0,
            requests: 0,
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    pub fn publish(&mut self, semantics: &mut Semantics) -> bool {
        if !self.enabled {
            return false;
        }
        if !self.transport.wants_update() {
            return false;
        }
        let Some(update) = semantics.take_update() else {
            return false;
        };
        self.transport.send(update);
        self.updates += 1;
        true
    }

    pub fn translate(&mut self, request: &ActionRequest) -> Option<A11yRequest> {
        if !self.enabled {
            return None;
        }
        let action = engine_action(request.action)?;
        let value = match &request.data {
            Some(ActionData::Value(value)) => Some(value.as_ref().to_owned()),
            Some(ActionData::NumericValue(value)) => Some(value.to_string()),
            _ => None,
        };
        self.requests += 1;
        Some(A11yRequest {
            node: request.target_node.0,
            action,
            value,
        })
    }

    #[must_use]
    pub fn updates(&self) -> u64 {
        self.updates
    }

    #[must_use]
    pub fn requests(&self) -> u64 {
        self.requests
    }
}

#[must_use]
pub fn engine_action(action: Action) -> Option<A11yAction> {
    Some(match action {
        Action::Click => A11yAction::Click,
        Action::Focus => A11yAction::Focus,
        Action::Blur => A11yAction::Blur,
        Action::SetValue => A11yAction::SetValue,
        Action::Increment => A11yAction::Increment,
        Action::Decrement => A11yAction::Decrement,
        Action::Expand => A11yAction::Expand,
        Action::Collapse => A11yAction::Collapse,
        Action::ScrollIntoView => A11yAction::ScrollIntoView,
        Action::ShowContextMenu => A11yAction::ShowContextMenu,
        Action::ReplaceSelectedText => A11yAction::ReplaceSelectedText,
        Action::SetTextSelection => A11yAction::SetTextSelection,
        Action::ScrollUp => A11yAction::ScrollUp,
        Action::ScrollDown => A11yAction::ScrollDown,
        Action::ScrollLeft => A11yAction::ScrollLeft,
        Action::ScrollRight => A11yAction::ScrollRight,
        Action::SetScrollOffset => A11yAction::SetScrollOffset,
        Action::SetSequentialFocusNavigationStartingPoint => {
            A11yAction::SetSequentialFocusNavigationStartingPoint
        }
        _ => return None,
    })
}

#[must_use]
pub fn action_request(action: Action, node: u64, value: Option<&str>) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: accesskit::TreeId::ROOT,
        target_node: NodeId(node),
        data: value.map(|value| ActionData::Value(value.into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_a11y::Semantics;
    use unbound_math::Rect;

    #[derive(Default)]
    struct Recorder {
        updates: Vec<TreeUpdate>,
    }

    impl A11yTransport for Recorder {
        fn send(&mut self, update: TreeUpdate) {
            self.updates.push(update);
        }
    }

    fn tree() -> Semantics {
        let mut semantics = Semantics::new(1);
        semantics.upsert(
            5,
            unbound_a11y::A11yNode::new(
                accesskit::Role::Button,
                "Save",
                Rect::new(0.0, 0.0, 80.0, 30.0),
            )
            .clickable(),
        );
        semantics.set_focus(5);
        semantics
    }

    #[test]
    fn publishing_forwards_one_update_per_dirty_tree() {
        let mut bridge = A11yBridge::new(Recorder::default());
        let mut semantics = tree();

        assert!(
            !bridge.publish(&mut semantics),
            "disabled publishes nothing"
        );

        bridge.set_enabled(true);
        assert!(bridge.publish(&mut semantics));
        assert!(!bridge.publish(&mut semantics), "nothing new to send");
        assert_eq!(bridge.transport_mut().updates.len(), 1);

        let update = &bridge.transport_mut().updates[0];
        assert!(
            update
                .nodes
                .iter()
                .any(|(id, node)| { id.0 == 5 && node.label() == Some("Save") })
        );
    }

    #[test]
    fn a_click_request_round_trips_to_the_engine_action() {
        let mut bridge = A11yBridge::new(Recorder::default());
        bridge.set_enabled(true);
        let request = action_request(Action::Click, 5, None);
        let translated = bridge.translate(&request).expect("click is supported");
        assert_eq!(translated.node, 5);
        assert_eq!(translated.action, A11yAction::Click);
        assert_eq!(translated.value, None);
    }

    #[test]
    fn a_set_value_request_carries_the_new_text() {
        let mut bridge = A11yBridge::new(Recorder::default());
        bridge.set_enabled(true);
        let request = action_request(Action::SetValue, 9, Some("hello"));
        let translated = bridge.translate(&request).expect("set-value is supported");
        assert_eq!(translated.action, A11yAction::SetValue);
        assert_eq!(translated.value.as_deref(), Some("hello"));
    }

    #[test]
    fn unknown_and_disabled_requests_are_dropped() {
        let mut bridge = A11yBridge::new(Recorder::default());
        bridge.set_enabled(false);
        assert!(
            bridge
                .translate(&action_request(Action::Click, 5, None))
                .is_none()
        );
        bridge.set_enabled(true);
        assert_eq!(
            bridge
                .translate(&action_request(Action::ScrollLeft, 5, None))
                .map(|req| req.action),
            Some(A11yAction::ScrollLeft)
        );
        assert!(
            bridge
                .translate(&action_request(Action::ShowTooltip, 5, None))
                .is_none()
        );
    }
}
