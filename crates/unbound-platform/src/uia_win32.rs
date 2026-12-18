//! UI Automation 提供者：把同一棵语义树暴露给系统。
//!
//! 这一层**不是第二套语义**，而是「一棵语义树、两个出口」：
//!
//! * 角色定义、节点数据、动作模型与 Agent 侧**完全共用**
//!   ——同一棵 [`unbound_a11y::Semantics`]、同一套 `accesskit::Role`、
//!   同一套动作语义。
//! * 差别**只在出口通道**：Agent 走框架内部的语义树（更快、更全、
//!   合成输入不抢真实焦点），UIA 走系统的无障碍栈。
//!
//! 有了它，屏幕阅读器、Inspect.exe 与第三方自动化工具就能读懂并操作界面——
//! 这是「Win11 原生感」的无障碍维度，与 Agent 能力互不替代。
//!
//! 本模块属于平台层的**可选适配器**：任何用 unbound-ui 的程序都能一键开启，
//! 业务代码里不需要出现一行 UIA 专用逻辑。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc::Sender};

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, NodeId, TreeId, TreeUpdate};
use accesskit_windows::{HWND, SubclassingAdapter};
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

use crate::a11y_win32::{
    WIN32_INITIAL_ROOT_NODE_ID, ensure_initial_tree_info, initial_placeholder_tree,
};

/// UIA 的激活处理器。
///
/// 对齐 Linux 端（`a11y_linux.rs`）契约：在辅助技术通过 `WM_GETOBJECT` 激活瞬间，
/// 返回与运行时 `ROOT(1)` 对齐的最小占位树 `Some(initial_placeholder_tree())`，
/// 使 `accesskit_windows::Adapter` 立即完成 `accesskit_consumer::Tree` 根初始化，
/// 杜绝后续任何 `tree: None` 增量更新触发 `TreeUpdate::tree must be Some` panic。
///
/// 同时记录辅助技术接入的时刻：接入之前适配器不消费任何更新，避免提前把
/// 首帧完整树从语义树上摘走。
struct UiaActivation {
    /// 辅助技术是否已经接入。
    activated: Arc<AtomicBool>,
    /// 底层 `accesskit_consumer::Tree` 是否已完成根初始化。
    tree_initialized: Arc<AtomicBool>,
}

impl ActivationHandler for UiaActivation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.activated.store(true, Ordering::Release);
        self.tree_initialized.store(true, Ordering::Release);
        Some(initial_placeholder_tree())
    }
}

/// UIA 的动作处理器：把系统发来的动作请求排进通道，交给事件循环排空。
struct UiaActionHandler {
    sender: Sender<ActionRequest>,
}

impl ActionHandler for UiaActionHandler {
    fn do_action(&mut self, request: ActionRequest) {
        // 发送失败只说明接收端已经退场：动作无处可去，但不值得为此崩掉。
        let _ = self.sender.send(request);
    }
}

/// 原生窗口的 UI Automation 提供者。
///
/// 它通过 Windows 的窗口子类化接住 `WM_GETOBJECT`——那是 UIA Provider
/// 的激活入口。类化之后，屏幕阅读器与 Inspect.exe 就能拿到我们的窗口。
pub struct UiaProvider {
    adapter: SubclassingAdapter,
    /// 辅助技术是否已经接入。与 [`UiaActivation`] 共享同一份状态。
    activated: Arc<AtomicBool>,
    /// 底层 `accesskit_consumer::Tree` 是否已完成根初始化。
    tree_initialized: Arc<AtomicBool>,
    /// 最近一次下发给 UIA 的焦点节点 ID（用于在空增量回退时避免焦点漂移）。
    last_focus: NodeId,
}

impl UiaProvider {
    /// 为指定窗口创建提供者。
    ///
    /// 返回 `None` 表示**装不上**：Windows 的窗口子类化必须赶在窗口首次
    /// 显示之前，错过这个时机 `WM_GETOBJECT` 就再也送不到我们手里。
    /// 这时程序照常运行，只是没有 UIA 出口——比崩掉好。
    #[must_use]
    pub fn new(hwnd: HWND, sender: Sender<ActionRequest>) -> Option<Self> {
        // SAFETY: 只读取窗口可见性，不触碰窗口状态。
        if unsafe { IsWindowVisible(hwnd) }.into() {
            tracing::warn!(
                hwnd = ?hwnd.0,
                "UiaProvider::new skipped because target window is already visible; SubclassingAdapter must be attached before ShowWindow"
            );
            return None;
        }
        let activated = Arc::new(AtomicBool::new(false));
        let tree_initialized = Arc::new(AtomicBool::new(false));
        let adapter = SubclassingAdapter::new(
            hwnd,
            UiaActivation {
                activated: Arc::clone(&activated),
                tree_initialized: Arc::clone(&tree_initialized),
            },
            UiaActionHandler { sender },
        );
        Some(Self {
            adapter,
            activated,
            tree_initialized,
            last_focus: NodeId(WIN32_INITIAL_ROOT_NODE_ID),
        })
    }

    /// 辅助技术是否已经接入。
    ///
    /// 接入之前适配器不消费任何更新：那时的发布会被丢弃。更要紧的是，
    /// 那时若把「完整树」从语义树上摘走，等辅助技术真正接入时，
    /// 拿到的就只是一截残缺的增量——屏幕阅读器会看到一个空壳。
    #[must_use]
    pub fn is_activated(&self) -> bool {
        self.activated.load(Ordering::Acquire)
    }

    /// 仅在 UIA 适配器确认处于活跃态时调用闭包生成并应用语义树更新。
    ///
    /// 将闭包惰性传入 `SubclassingAdapter::update_if_active` 内部，确保只有在适配器
    /// 真正消费时才推进上游 `Semantics` 增量游标，并在未初始化态下自动兜底 `TreeInfo`。
    /// 返回 `true` 表示闭包产出了有效更新并已提交给 UIA。
    pub fn update_if_active(&mut self, update: impl FnOnce() -> Option<TreeUpdate>) -> bool {
        if !self.is_activated() {
            return false;
        }
        let mut update = Some(update);
        let mut produced = false;
        let tree_initialized = Arc::clone(&self.tree_initialized);
        let mut next_focus = self.last_focus;
        let events = self.adapter.update_if_active(|| {
            let was_initialized = tree_initialized.load(Ordering::Acquire);
            if let Some(factory) = update.take() {
                if let Some(raw) = factory() {
                    produced = true;
                    next_focus = raw.focus;
                    let normalized = ensure_initial_tree_info(raw, was_initialized);
                    tree_initialized.store(true, Ordering::Release);
                    return normalized;
                }
            }
            // 上游本帧无语义变更：返回保持当前焦点的空增量，避免焦点漂移与多余通知。
            let noop = TreeUpdate {
                nodes: Vec::new(),
                tree: None,
                tree_id: TreeId::ROOT,
                focus: next_focus,
            };
            let normalized = ensure_initial_tree_info(noop, was_initialized);
            tree_initialized.store(true, Ordering::Release);
            normalized
        });
        if produced {
            self.last_focus = next_focus;
            if let Some(events) = events {
                events.raise();
            }
        }
        produced
    }

    /// 发布语义树更新。
    ///
    /// 更新只有在 UIA **真正被激活**时才会被应用：没人在听的时候，
    /// 一棵几百节点的树不值得每帧构造。
    pub fn update(&mut self, update: TreeUpdate) {
        let _ = self.update_if_active(move || Some(update));
    }
}
