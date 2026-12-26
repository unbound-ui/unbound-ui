use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use accesskit::{ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use unbound_a11y::Semantics;

use super::a11y_bridge::{A11yBridge, A11yRequest, A11yTransport, engine_action};

#[cfg(windows)]
use super::uia_win32::UiaProvider;

pub const WIN32_INITIAL_ROOT_NODE_ID: u64 = 1;

#[cfg_attr(not(any(windows, test)), expect(dead_code))]
#[must_use]
pub(crate) fn initial_placeholder_tree() -> TreeUpdate {
    let root_id = NodeId(WIN32_INITIAL_ROOT_NODE_ID);
    let root = Node::new(Role::Window);
    TreeUpdate {
        nodes: vec![(root_id, root)],
        tree: Some(TreeInfo::new(root_id)),
        tree_id: TreeId::ROOT,
        focus: root_id,
    }
}

#[cfg_attr(not(any(windows, test)), expect(dead_code))]
pub(crate) fn ensure_initial_tree_info(update: &mut TreeUpdate, tree_initialized: &AtomicBool) {
    if tree_initialized.load(Ordering::Acquire) {
        return;
    }
    if update.tree.is_none() {
        let root_id = NodeId(WIN32_INITIAL_ROOT_NODE_ID);
        tracing::warn!(
            root_id = WIN32_INITIAL_ROOT_NODE_ID,
            "UiaProvider received TreeUpdate with tree=None before root tree initialization; synthesizing fallback TreeInfo"
        );
        if !update.nodes.iter().any(|(id, _)| *id == root_id) {
            update.nodes.push((root_id, Node::new(Role::Window)));
        }
        update.tree = Some(TreeInfo::new(root_id));
    }
    tree_initialized.store(true, Ordering::Release);
}

#[derive(Default)]
struct Win32A11yTransport {
    #[cfg(windows)]
    uia: Option<UiaProvider>,
}

impl Win32A11yTransport {
    fn new(hwnd: isize, sender: &Sender<ActionRequest>) -> Self {
        #[cfg(windows)]
        {
            use std::ffi::c_void;
            let handle = accesskit_windows::HWND(hwnd as *mut c_void);
            Self {
                uia: UiaProvider::new(handle, sender.clone()),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (hwnd, sender);
            Self {}
        }
    }

    #[cfg(windows)]
    fn send_if_active(&mut self, update: impl FnOnce() -> Option<TreeUpdate>) -> bool {
        self.uia
            .as_mut()
            .is_some_and(|uia| uia.update_if_active(update))
    }
}

impl A11yTransport for Win32A11yTransport {
    fn send(&mut self, update: TreeUpdate) {
        #[cfg(windows)]
        if let Some(uia) = self.uia.as_mut() {
            uia.update(update);
        }
        #[cfg(not(windows))]
        let _ = update;
    }

    fn wants_update(&self) -> bool {
        #[cfg(windows)]
        {
            self.uia.as_ref().is_some_and(UiaProvider::is_activated)
        }
        #[cfg(not(windows))]
        {
            true
        }
    }
}

pub struct Win32A11y {
    hwnd: isize,
    bridge: A11yBridge<Win32A11yTransport>,
    sender: Sender<ActionRequest>,
    requests: Receiver<ActionRequest>,
    published: u64,
}

impl Win32A11y {
    #[must_use]
    pub fn new(hwnd: isize) -> Self {
        let (sender, requests) = channel();
        let mut bridge = A11yBridge::new(Win32A11yTransport::new(hwnd, &sender));
        bridge.set_enabled(true);
        Self {
            hwnd,
            bridge,
            sender,
            requests,
            published: 0,
        }
    }

    #[must_use]
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    #[must_use]
    pub fn request_sender(&self) -> Sender<ActionRequest> {
        self.sender.clone()
    }

    pub fn set_active(&mut self, active: bool) {
        self.bridge.set_enabled(active);
    }

    pub fn publish(&mut self, semantics: &mut Semantics) -> bool {
        if semantics.pending() == 0 {
            return false;
        }
        self.publish_with(|| semantics.take_update())
    }

    pub fn publish_with(&mut self, update: impl FnOnce() -> Option<TreeUpdate>) -> bool {
        if !self.bridge.enabled() {
            return false;
        }
        #[cfg(windows)]
        {
            let published = self.bridge.transport_mut().send_if_active(update);
            if published {
                self.published += 1;
            }
            published
        }
        #[cfg(not(windows))]
        {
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
    pub fn published(&self) -> u64 {
        self.published
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_a11y::A11yNode;
    use unbound_math::Rect as MathRect;

    #[test]
    fn win32_initial_placeholder_tree_aligns_with_runtime_root_id_1() {
        let placeholder = initial_placeholder_tree();
        assert_eq!(placeholder.focus, NodeId(WIN32_INITIAL_ROOT_NODE_ID));
        assert_eq!(
            placeholder.tree.as_ref().map(|t| t.root),
            Some(NodeId(WIN32_INITIAL_ROOT_NODE_ID))
        );
        assert_eq!(placeholder.tree_id, TreeId::ROOT);
        assert_eq!(placeholder.nodes.len(), 1);
        assert_eq!(placeholder.nodes[0].0, NodeId(WIN32_INITIAL_ROOT_NODE_ID));
        assert_eq!(placeholder.nodes[0].1.role(), Role::Window);

        let mut semantics = Semantics::new(WIN32_INITIAL_ROOT_NODE_ID);
        semantics.begin_frame(WIN32_INITIAL_ROOT_NODE_ID);
        semantics.upsert(
            10,
            A11yNode::new(Role::Button, "Dock", MathRect::new(4.0, 8.0, 64.0, 24.0)).clickable(),
        );
        semantics.set_children(WIN32_INITIAL_ROOT_NODE_ID, &[10]);
        semantics.end_frame();

        let real = semantics
            .take_accessibility_update(1.0, "DevTools", (960.0, 640.0))
            .expect("initial real update");
        assert_eq!(
            real.tree.as_ref().map(|t| t.root),
            Some(NodeId(WIN32_INITIAL_ROOT_NODE_ID))
        );
        assert_eq!(real.nodes.len(), 2);
        assert!(real.nodes.iter().any(|(id, node)| {
            *id == NodeId(WIN32_INITIAL_ROOT_NODE_ID) && node.label() == Some("DevTools")
        }));
    }

    #[test]
    fn ensure_initial_tree_info_synthesizes_root_only_when_uninitialized() {
        let incremental = TreeUpdate {
            nodes: vec![(NodeId(42), Node::new(Role::Button))],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: NodeId(42),
        };

        let initialized = AtomicBool::new(false);
        let mut guarded = incremental.clone();
        ensure_initial_tree_info(&mut guarded, &initialized);
        assert!(initialized.load(Ordering::Acquire));
        assert_eq!(
            guarded.tree.as_ref().map(|t| t.root),
            Some(NodeId(WIN32_INITIAL_ROOT_NODE_ID))
        );
        assert!(guarded.nodes.iter().any(|(id, node)| {
            *id == NodeId(WIN32_INITIAL_ROOT_NODE_ID) && node.role() == Role::Window
        }));
        assert!(guarded.nodes.iter().any(|(id, _)| *id == NodeId(42)));

        let mut passthrough = incremental;
        ensure_initial_tree_info(&mut passthrough, &initialized);
        assert!(passthrough.tree.is_none());
        assert_eq!(passthrough.nodes.len(), 1);
    }
}
