use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc::Sender};

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_windows::{HWND, SubclassingAdapter};
use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

use crate::a11y_win32::{ensure_initial_tree_info, initial_placeholder_tree};

struct UiaActivation {
    activated: Arc<AtomicBool>,
    tree_initialized: Arc<AtomicBool>,
}

impl ActivationHandler for UiaActivation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.activated.store(true, Ordering::Release);
        self.tree_initialized.store(true, Ordering::Release);
        Some(initial_placeholder_tree())
    }
}

struct UiaActionHandler {
    sender: Sender<ActionRequest>,
}

impl ActionHandler for UiaActionHandler {
    fn do_action(&mut self, request: ActionRequest) {
        let _ = self.sender.send(request);
    }
}

pub struct UiaProvider {
    adapter: SubclassingAdapter,
    activated: Arc<AtomicBool>,
    tree_initialized: Arc<AtomicBool>,
}

impl UiaProvider {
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
        })
    }

    #[must_use]
    pub fn is_activated(&self) -> bool {
        self.activated.load(Ordering::Acquire)
    }

    pub fn update_if_active(&mut self, update: impl FnOnce() -> Option<TreeUpdate>) -> bool {
        if !self.is_activated() {
            return false;
        }
        let Some(mut sanitized) = update() else {
            return false;
        };
        ensure_initial_tree_info(&mut sanitized, &self.tree_initialized);
        if let Some(events) = self.adapter.update_if_active(move || sanitized) {
            events.raise();
            true
        } else {
            false
        }
    }

    pub fn update(&mut self, update: TreeUpdate) {
        let _ = self.update_if_active(move || Some(update));
    }
}
