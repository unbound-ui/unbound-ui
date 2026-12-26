#![cfg_attr(not(target_os = "linux"), allow(unused_imports, dead_code))]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Once};

use accesskit::{ActionRequest, Node, NodeId, Rect, Role, TreeId, TreeInfo, TreeUpdate};
use unbound_a11y::Semantics;

use crate::a11y_bridge::{A11yBridge, A11yRequest, A11yTransport, engine_action};

pub const LINUX_INITIAL_ROOT_NODE_ID: u64 = 1;

#[must_use]
pub(crate) fn initial_placeholder_tree() -> TreeUpdate {
    let root_id = NodeId(LINUX_INITIAL_ROOT_NODE_ID);
    let root = Node::new(Role::Window);
    TreeUpdate {
        nodes: vec![(root_id, root)],
        tree: Some(TreeInfo::new(root_id)),
        tree_id: TreeId::ROOT,
        focus: root_id,
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct A11yWindowBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl A11yWindowBounds {
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
mod unix_impl {
    use super::*;
    use accesskit::{ActionHandler, ActivationHandler, DeactivationHandler};

    static LOG_NO_BUS_ONCE: Once = Once::new();

    fn has_atspi_or_session_bus() -> bool {
        std::env::var_os("AT_SPI_BUS_ADDRESS").is_some_and(|v| !v.is_empty())
            || std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty())
            || std::env::var_os("XDG_RUNTIME_DIR")
                .map(|dir| std::path::PathBuf::from(dir).join("bus").exists())
                .unwrap_or(false)
    }

    struct UnixActivationHandler {
        activated: Arc<AtomicBool>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    }

    impl ActivationHandler for UnixActivationHandler {
        fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
            self.activated.store(true, Ordering::Release);
            if let Some(wake) = &self.wake {
                wake();
            }
            Some(initial_placeholder_tree())
        }
    }

    struct UnixActionHandler {
        sender: Sender<ActionRequest>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    }

    impl ActionHandler for UnixActionHandler {
        fn do_action(&mut self, request: ActionRequest) {
            let _ = self.sender.send(request);
            if let Some(wake) = &self.wake {
                wake();
            }
        }
    }

    struct UnixDeactivationHandler {
        activated: Arc<AtomicBool>,
    }

    impl DeactivationHandler for UnixDeactivationHandler {
        fn deactivate_accessibility(&mut self) {
            self.activated.store(false, Ordering::Release);
        }
    }

    pub(super) struct InnerAdapter {
        adapter: Option<accesskit_unix::Adapter>,
        activated: Arc<AtomicBool>,
    }

    impl InnerAdapter {
        pub(super) fn new(
            sender: Sender<ActionRequest>,
            wake: Option<Arc<dyn Fn() + Send + Sync>>,
            activated: Arc<AtomicBool>,
        ) -> Self {
            if !has_atspi_or_session_bus() {
                LOG_NO_BUS_ONCE.call_once(|| {
                    log::debug!(
                        "AT-SPI / D-Bus session bus unavailable; Linux accessibility degraded to no-op"
                    );
                });
                return Self {
                    adapter: None,
                    activated,
                };
            }
            let adapter = accesskit_unix::Adapter::new(
                UnixActivationHandler {
                    activated: Arc::clone(&activated),
                    wake: wake.clone(),
                },
                UnixActionHandler { sender, wake },
                UnixDeactivationHandler {
                    activated: Arc::clone(&activated),
                },
            );
            Self {
                adapter: Some(adapter),
                activated,
            }
        }

        pub(super) fn send(&mut self, update: TreeUpdate) {
            if let Some(adapter) = &mut self.adapter {
                adapter.update_if_active(|| update);
            }
        }

        pub(super) fn wants_update(&self) -> bool {
            self.adapter.is_some() && self.activated.load(Ordering::Acquire)
        }

        pub(super) fn update_focus(&mut self, focused: bool) {
            if let Some(adapter) = &mut self.adapter {
                adapter.update_window_focus_state(focused);
            }
        }

        pub(super) fn update_bounds(&mut self, bounds: A11yWindowBounds) {
            if let Some(adapter) = &mut self.adapter {
                let rect = Rect {
                    x0: bounds.x,
                    y0: bounds.y,
                    x1: bounds.x + bounds.width.max(0.0),
                    y1: bounds.y + bounds.height.max(0.0),
                };
                adapter.set_root_window_bounds(rect, rect);
            }
        }
    }
}

#[cfg(not(all(unix, not(target_os = "macos"), not(target_os = "android"))))]
mod unix_impl {
    use super::*;

    pub(super) struct InnerAdapter {
        activated: Arc<AtomicBool>,
    }

    impl InnerAdapter {
        pub(super) fn new(
            _sender: Sender<ActionRequest>,
            _wake: Option<Arc<dyn Fn() + Send + Sync>>,
            activated: Arc<AtomicBool>,
        ) -> Self {
            Self { activated }
        }

        pub(super) fn send(&mut self, _update: TreeUpdate) {}

        pub(super) fn wants_update(&self) -> bool {
            self.activated.load(Ordering::Acquire)
        }

        pub(super) fn update_focus(&mut self, _focused: bool) {}

        pub(super) fn update_bounds(&mut self, _bounds: A11yWindowBounds) {}
    }
}

struct LinuxA11yTransport {
    inner: unix_impl::InnerAdapter,
}

impl A11yTransport for LinuxA11yTransport {
    fn send(&mut self, update: TreeUpdate) {
        self.inner.send(update);
    }

    fn wants_update(&self) -> bool {
        self.inner.wants_update()
    }
}

pub struct LinuxA11y {
    window_id: u64,
    bridge: A11yBridge<LinuxA11yTransport>,
    activated: Arc<AtomicBool>,
    sender: Sender<ActionRequest>,
    requests: Receiver<ActionRequest>,
    published: u64,
}

impl LinuxA11y {
    #[must_use]
    pub fn new(window_id: u64, wake: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        let (sender, requests) = channel();
        let activated = Arc::new(AtomicBool::new(false));
        let transport = LinuxA11yTransport {
            inner: unix_impl::InnerAdapter::new(sender.clone(), wake, Arc::clone(&activated)),
        };
        let mut bridge = A11yBridge::new(transport);
        bridge.set_enabled(true);
        Self {
            window_id,
            bridge,
            activated,
            sender,
            requests,
            published: 0,
        }
    }

    #[must_use]
    pub const fn window_id(&self) -> u64 {
        self.window_id
    }

    #[must_use]
    pub fn request_sender(&self) -> Sender<ActionRequest> {
        self.sender.clone()
    }

    #[must_use]
    pub fn is_activated(&self) -> bool {
        self.activated.load(Ordering::Acquire)
    }

    pub fn set_active(&mut self, active: bool) {
        self.bridge.set_enabled(active);
    }

    pub fn set_focus(&mut self, focused: bool) {
        self.bridge.transport_mut().inner.update_focus(focused);
    }

    pub fn set_window_bounds(&mut self, bounds: A11yWindowBounds) {
        self.bridge.transport_mut().inner.update_bounds(bounds);
    }

    pub fn publish(&mut self, semantics: &mut Semantics) -> bool {
        if semantics.pending() == 0 {
            return false;
        }
        if self.bridge.publish(semantics) {
            self.published += 1;
            true
        } else {
            false
        }
    }

    pub fn publish_with(&mut self, update: impl FnOnce() -> Option<TreeUpdate>) -> bool {
        if !self.bridge.enabled() {
            return false;
        }
        if !self.bridge.transport_mut().wants_update() {
            return false;
        }
        let Some(update) = update() else {
            return false;
        };
        self.bridge.transport_mut().send(update);
        self.published += 1;
        true
    }

    #[must_use]
    pub fn drain_requests(&mut self) -> Vec<A11yRequest> {
        let mut out = Vec::new();
        while let Ok(request) = self.requests.try_recv() {
            if let Some(action) = engine_action(request.action) {
                let value = match &request.data {
                    Some(accesskit::ActionData::Value(value)) => Some(value.as_ref().to_owned()),
                    Some(accesskit::ActionData::NumericValue(value)) => Some(value.to_string()),
                    _ => None,
                };
                out.push(A11yRequest {
                    node: request.target_node.0,
                    action,
                    value,
                });
            }
        }
        out
    }

    #[must_use]
    pub const fn published(&self) -> u64 {
        self.published
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_a11y::A11yNode;
    use unbound_math::Rect as MathRect;

    #[test]
    fn linux_initial_placeholder_tree_aligns_with_runtime_root_id_1() {
        let placeholder = initial_placeholder_tree();
        assert_eq!(placeholder.focus, NodeId(LINUX_INITIAL_ROOT_NODE_ID));
        assert_eq!(
            placeholder.tree.as_ref().map(|t| t.root),
            Some(NodeId(LINUX_INITIAL_ROOT_NODE_ID))
        );
        assert_eq!(placeholder.nodes.len(), 1);
        assert_eq!(placeholder.nodes[0].0, NodeId(LINUX_INITIAL_ROOT_NODE_ID));
        assert_eq!(placeholder.nodes[0].1.role(), Role::Window);

        let mut semantics = Semantics::new(LINUX_INITIAL_ROOT_NODE_ID);
        semantics.begin_frame(LINUX_INITIAL_ROOT_NODE_ID);
        semantics.upsert(
            10,
            A11yNode::new(Role::Button, "Open", MathRect::new(4.0, 8.0, 64.0, 24.0)).clickable(),
        );
        semantics.set_children(LINUX_INITIAL_ROOT_NODE_ID, &[10]);
        semantics.end_frame();

        let real = semantics
            .take_accessibility_update(1.0, "Main Window", (800.0, 600.0))
            .expect("initial real update");
        assert_eq!(
            real.tree.as_ref().map(|t| t.root),
            Some(NodeId(LINUX_INITIAL_ROOT_NODE_ID))
        );
        assert_eq!(real.nodes.len(), 2);
        assert!(real.nodes.iter().any(|(id, node)| {
            *id == NodeId(LINUX_INITIAL_ROOT_NODE_ID) && node.label() == Some("Main Window")
        }));
    }
}
