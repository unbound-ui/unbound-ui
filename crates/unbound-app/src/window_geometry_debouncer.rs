use unbound_workspace::WindowGeometrySnapshot;

pub const DEFAULT_GEOMETRY_DEBOUNCE_MS: u64 = 300;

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
    #[must_use]
    pub const fn new(debounce_ms: u64) -> Self {
        Self {
            debounce_ms,
            pending: None,
            last_change_ms: None,
            last_committed: None,
        }
    }

    #[must_use]
    pub const fn with_initial_committed(debounce_ms: u64, initial: WindowGeometrySnapshot) -> Self {
        Self {
            debounce_ms,
            pending: None,
            last_change_ms: None,
            last_committed: Some(initial),
        }
    }

    #[must_use]
    pub const fn debounce_ms(&self) -> u64 {
        self.debounce_ms
    }

    #[must_use]
    pub const fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    #[must_use]
    pub const fn pending(&self) -> Option<&WindowGeometrySnapshot> {
        self.pending.as_ref()
    }

    #[must_use]
    pub const fn last_committed(&self) -> Option<&WindowGeometrySnapshot> {
        self.last_committed.as_ref()
    }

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

    pub fn poll_ready(&mut self, now_ms: u64) -> Option<WindowGeometrySnapshot> {
        let last_change_ms = self.last_change_ms?;
        if now_ms.saturating_sub(last_change_ms) < self.debounce_ms {
            return None;
        }
        self.flush()
    }

    pub fn flush(&mut self) -> Option<WindowGeometrySnapshot> {
        let ready = self.pending.take()?;
        self.last_change_ms = None;
        self.last_committed = Some(ready.clone());
        Some(ready)
    }

    pub fn reset(&mut self) {
        self.pending = None;
        self.last_change_ms = None;
        self.last_committed = None;
    }
}

#[cfg(test)]
mod tests {
    use unbound_workspace::{WindowGeometrySnapshot, WorkAreaRect};

    use crate::window_geometry_debouncer::{DEFAULT_GEOMETRY_DEBOUNCE_MS, WindowGeometryDebouncer};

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
        assert!(!debouncer.record_change(g1.clone(), 100));
        assert!(!debouncer.has_pending());

        assert!(debouncer.record_change(g2.clone(), 200));
        assert!(!debouncer.record_change(g2.clone(), 450));
        assert_eq!(debouncer.poll_ready(500), Some(g2.clone()));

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

        assert!(!debouncer.record_change(g1, 1100));
        assert!(!debouncer.has_pending());
        assert!(debouncer.poll_ready(2000).is_none());
    }

    #[test]
    fn flush_emits_immediately_and_handles_clock_rewind_safely() {
        let mut debouncer = WindowGeometryDebouncer::new(300);
        let g1 = make_geometry(20, 30, 1024, 768);
        assert!(debouncer.record_change(g1.clone(), 500));

        assert!(debouncer.poll_ready(100).is_none());
        assert!(debouncer.has_pending());

        assert_eq!(debouncer.flush(), Some(g1));
        assert!(!debouncer.has_pending());
        assert!(debouncer.flush().is_none());
    }
}
