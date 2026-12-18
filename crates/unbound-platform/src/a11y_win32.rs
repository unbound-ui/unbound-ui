//! 原生 Win32 无障碍适配器（AccessKit + UI Automation 桥接）。
//!
//! [`super::a11y_bridge`] 定义引擎侧契约；本模块负责将其与 Win32 窗口生命周期对接。
//! 适配器在窗口显示前创建，每个脏帧发布一条增量 `TreeUpdate`，并将入站
//! `ActionRequest` 排入通道由事件循环排空。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use accesskit::{ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use unbound_a11y::Semantics;

use super::a11y_bridge::{A11yBridge, A11yRequest, A11yTransport, engine_action};

#[cfg(windows)]
use super::uia_win32::UiaProvider;

/// Win32 UIA 初始激活占位根节点 ID，与运行时语义根 `ROOT(1)` 对齐，确保首次真实更新无缝覆写树根。
pub const WIN32_INITIAL_ROOT_NODE_ID: u64 = 1;

/// 构造与运行时语义根 `ROOT(1)` 对齐的 Win32 UIA 初始激活占位树。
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

/// 防回归护栏：若目标 UIA 树尚未完成根初始化但上游发来 `tree: None` 增量更新，
/// 自动补齐与 `ROOT(1)` 对齐的 `TreeInfo`（并确保根节点存在于 `nodes`），
/// 杜绝 `accesskit_consumer::Tree::new` 触发进程级 panic；调用后标记树已完成初始化。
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

/// Win32 侧无障碍更新传输缓冲。
///
/// 传输的终点就是系统的 UI Automation 出口：语义增量在这里跨越边界。
/// 增量只有一条通道——`Semantics::take_update` 每次只产出一份，
/// 两个出口各拿一份的话，先拿的那个会把另一个饿死。
#[derive(Default)]
struct Win32A11yTransport {
    /// 系统的 UI Automation 出口。
    #[cfg(windows)]
    uia: Option<UiaProvider>,
}

impl Win32A11yTransport {
    /// 建立传输缓冲，并把系统动作请求接到同一条通道上。
    fn new(hwnd: isize, sender: &Sender<ActionRequest>) -> Self {
        #[cfg(windows)]
        {
            use std::ffi::c_void;
            // 句柄由调用方（窗口创建处）保证有效；`HWND` 只是它的薄包装。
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

    /// 仅当 Windows UIA 适配器处于活跃态且真正准备消费更新时才求值闭包。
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
            // 辅助技术接入之前不要动语义树：那时的更新会被 Windows 丢弃，
            // 而取走它就再也拿不回来了——等接入时本该给出完整树。
            self.uia.as_ref().is_some_and(UiaProvider::is_activated)
        }
        #[cfg(not(windows))]
        {
            true
        }
    }
}

/// 原生 Win32 窗口的无障碍适配器。
pub struct Win32A11y {
    /// 关联的原生窗口句柄。单独保存一份，使只读查询无需可变借用传输层。
    hwnd: isize,
    bridge: A11yBridge<Win32A11yTransport>,
    sender: Sender<ActionRequest>,
    requests: Receiver<ActionRequest>,
    published: u64,
}

impl Win32A11y {
    /// 为指定 `hwnd` 创建 Win32 无障碍适配器。
    ///
    /// 必须在窗口**显示之前**调用：UIA 出口靠窗口子类化接住 `WM_GETOBJECT`，
    /// 错过这个时机就再也装不上了。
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

    /// 返回关联的原生窗口句柄。
    #[must_use]
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// 获取用于从系统回调注入动作请求的发送端。
    #[must_use]
    pub fn request_sender(&self) -> Sender<ActionRequest> {
        self.sender.clone()
    }

    /// 启用或停用无障碍更新发布。
    pub fn set_active(&mut self, active: bool) {
        self.bridge.set_enabled(active);
    }

    /// 若有辅助技术正在监听，则发布待处理的语义增量。
    pub fn publish(&mut self, semantics: &mut Semantics) -> bool {
        if semantics.pending() == 0 {
            return false;
        }
        self.publish_with(|| semantics.take_update())
    }

    /// 通过闭包惰性构建并发布语义树增量。
    ///
    /// 闭包是**惰性**的：传输层与底层 `SubclassingAdapter::update_if_active`
    /// 真正准备消费时才会调用闭包，避免未消费前提前摘走首次 `tree: Some(...)`。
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

    /// 排空自上一帧以来入队的动作请求。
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

    /// 跨越边界的更新总次数。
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

        // 首次真实语义更新以 ROOT(1) 下发时，根 ID 完全一致，可直接覆写树根且无孤立节点。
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

        // 尚未建树但收到 tree: None 时必须补齐 TreeInfo 与根节点，并将初始化标记置为 true。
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

        // 已经建树后的正常增量更新必须原样保留 tree: None。
        let mut passthrough = incremental;
        ensure_initial_tree_info(&mut passthrough, &initialized);
        assert!(passthrough.tree.is_none());
        assert_eq!(passthrough.nodes.len(), 1);
    }
}
