//! 确定性窗口几何变更防抖持久化协调器。
//!
//! 在用户连续拖拽窗口边框、移动窗口或切换显示器期间，操作系统会高频派发几何变更事件。
//! [`WindowGeometryDebouncer`] 通过显式逻辑时间戳 `now_ms: u64`（零 `std::time::Instant` 依赖）
//! 合并高频变更并在静止满防抖窗口（默认 `300ms`）后产出一次持久化快照，同时支持去重与关闭前强制刷出。

use unbound_workspace::WindowGeometrySnapshot;

/// 窗口几何变更防抖默认时间窗口（单位：毫秒）。
pub const DEFAULT_GEOMETRY_DEBOUNCE_MS: u64 = 300;

/// 确定性窗口几何变更防抖持久化协调器。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowGeometryDebouncer {
    debounce_ms: u64,
    pending: Option<WindowGeometrySnapshot>,
    last_change_ms: Option<u64>,
    last_committed: Option<WindowGeometrySnapshot>,
}

impl Default for WindowGeometryDebouncer {
    fn default() -> Self {
        Self::new(DEFAULT_GEOMETRY_DEBOUNCE_MS)
    }
}

impl WindowGeometryDebouncer {
    /// 使用指定的防抖窗口时长（毫秒）创建协调器。
    #[must_use]
    pub const fn new(debounce_ms: u64) -> Self {
        Self {
            debounce_ms,
            pending: None,
            last_change_ms: None,
            last_committed: None,
        }
    }

    /// 使用已知的已持久化基线快照创建协调器（后续收到相同几何时自动去重）。
    #[must_use]
    pub const fn with_initial_committed(
        debounce_ms: u64,
        initial: WindowGeometrySnapshot,
    ) -> Self {
        Self {
            debounce_ms,
            pending: None,
            last_change_ms: None,
            last_committed: Some(initial),
        }
    }

    /// 返回当前配置的防抖时间窗口（毫秒）。
    #[must_use]
    pub const fn debounce_ms(&self) -> u64 {
        self.debounce_ms
    }

    /// 判断当前是否存在尚未落盘的待持久化几何快照。
    #[must_use]
    pub const fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// 查看当前待持久化的几何快照引用。
    #[must_use]
    pub const fn pending(&self) -> Option<&WindowGeometrySnapshot> {
        self.pending.as_ref()
    }

    /// 查看最近一次已提交持久化的几何快照引用。
    #[must_use]
    pub const fn last_committed(&self) -> Option<&WindowGeometrySnapshot> {
        self.last_committed.as_ref()
    }

    /// 记录一次窗口几何变更，返回是否产生了新的待落盘变更。
    ///
    /// 去重规则：
    /// - 若与当前 `pending` 快照完全一致，直接忽略且不顺延防抖计时，返回 `false`；
    /// - 若与最近已提交的 `last_committed` 快照完全一致，则清空冗余 `pending`（若窗口抖动回原位）并返回 `false`；
    /// - 否则更新 `pending` 与最后变更时间 `now_ms`，返回 `true`。
    pub fn record_change(&mut self, geometry: WindowGeometrySnapshot, now_ms: u64) -> bool {
        if self.pending.as_ref() == Some(&geometry) {
            return false;
        }
        if self.last_committed.as_ref() == Some(&geometry) {
            self.pending = None;
            self.last_change_ms = None;
            return false;
        }
        self.pending = Some(geometry);
        self.last_change_ms = Some(now_ms);
        true
    }

    /// 轮询防抖状态：当存在待落盘快照且距最后一次变更已满 `debounce_ms` 时取出并标记为已提交。
    pub fn poll_ready(&mut self, now_ms: u64) -> Option<WindowGeometrySnapshot> {
        let last_change_ms = self.last_change_ms?;
        if now_ms.saturating_sub(last_change_ms) < self.debounce_ms {
            return None;
        }
        self.flush()
    }

    /// 立即强制取出当前待落盘快照并标记为已提交（常用于窗口关闭或应用退出前的兜底落盘）。
    pub fn flush(&mut self) -> Option<WindowGeometrySnapshot> {
        let ready = self.pending.take()?;
        self.last_change_ms = None;
        self.last_committed = Some(ready.clone());
        Some(ready)
    }

    /// 清空全部待落盘与已提交状态。
    pub fn reset(&mut self) {
        self.pending = None;
        self.last_change_ms = None;
        self.last_committed = None;
    }
}

#[cfg(test)]
mod tests {
    use unbound_workspace::{WindowGeometrySnapshot, WorkAreaRect};

    use crate::window_geometry_debouncer::{
        DEFAULT_GEOMETRY_DEBOUNCE_MS, WindowGeometryDebouncer,
    };

    fn make_geometry(x: i32, y: i32, w: i32, h: i32) -> WindowGeometrySnapshot {
        WindowGeometrySnapshot {
            normal_bounds: WorkAreaRect::new(x, y, w, h),
            is_maximized: false,
            is_pinned: false,
            monitor_id: Some("display-1".to_string()),
        }
    }

    #[test]
    fn coalesces_rapid_changes_and_emits_after_default_window() {
        let mut debouncer = WindowGeometryDebouncer::default();
        assert_eq!(debouncer.debounce_ms(), DEFAULT_GEOMETRY_DEBOUNCE_MS);
        assert!(!debouncer.has_pending());

        let g1 = make_geometry(100, 100, 1200, 800);
        let g2 = make_geometry(140, 120, 1280, 820);

        assert!(debouncer.record_change(g1, 1000));
        assert!(debouncer.poll_ready(1200).is_none());

        // 防抖期内收到新变更，顺延计时。
        assert!(debouncer.record_change(g2.clone(), 1200));
        assert!(debouncer.poll_ready(1499).is_none());

        let emitted = debouncer.poll_ready(1500);
        assert_eq!(emitted, Some(g2.clone()));
        assert!(!debouncer.has_pending());
        assert_eq!(debouncer.last_committed(), Some(&g2));
        assert!(debouncer.poll_ready(2000).is_none());
    }

    #[test]
    fn deduplicates_identical_pending_and_committed_geometries() {
        let g1 = make_geometry(10, 20, 1000, 700);
        let g2 = make_geometry(50, 60, 1000, 700);

        let mut debouncer = WindowGeometryDebouncer::with_initial_committed(300, g1.clone());
        // 与初始已提交基线相同：直接去重忽略。
        assert!(!debouncer.record_change(g1.clone(), 100));
        assert!(!debouncer.has_pending());

        // 变更为 g2 后，重复上报 g2 不顺延计时器。
        assert!(debouncer.record_change(g2.clone(), 200));
        assert!(!debouncer.record_change(g2.clone(), 450));
        assert_eq!(debouncer.poll_ready(500), Some(g2.clone()));

        // 已提交后再次上报相同 g2 被去重。
        assert!(!debouncer.record_change(g2, 600));
        assert!(!debouncer.has_pending());
    }

    #[test]
    fn cancels_pending_when_reverted_back_to_last_committed() {
        let g1 = make_geometry(0, 0, 800, 600);
        let g2 = make_geometry(100, 100, 900, 700);

        let mut debouncer = WindowGeometryDebouncer::with_initial_committed(300, g1.clone());
        assert!(debouncer.record_change(g2, 1000));
        assert!(debouncer.has_pending());

        // 在落盘前又回到已提交状态 g1，应撤销冗余 pending。
        assert!(!debouncer.record_change(g1, 1100));
        assert!(!debouncer.has_pending());
        assert!(debouncer.poll_ready(2000).is_none());
    }

    #[test]
    fn flush_emits_immediately_and_handles_clock_rewind_safely() {
        let mut debouncer = WindowGeometryDebouncer::new(300);
        let g1 = make_geometry(20, 30, 1024, 768);
        assert!(debouncer.record_change(g1.clone(), 500));

        // 时钟回拨不应提前触发。
        assert!(debouncer.poll_ready(100).is_none());
        assert!(debouncer.has_pending());

        // flush 立即取出并清空 pending。
        assert_eq!(debouncer.flush(), Some(g1));
        assert!(!debouncer.has_pending());
        assert!(debouncer.flush().is_none());
    }
}
