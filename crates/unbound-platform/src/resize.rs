use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_SETTLE: Duration = Duration::ZERO;

pub const DEFERRED_SETTLE: Duration = Duration::from_millis(16);

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct Extent {
    pub width: u32,
    pub height: u32,
}

impl Extent {
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    #[must_use]
    pub const fn pixels(self) -> u64 {
        self.width as u64 * self.height as u64
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResizeAction {
    None,
    Recreate(Extent),
}

pub const WIN32_WMSZ_LEFT: usize = 1;
pub const WIN32_WMSZ_RIGHT: usize = 2;
pub const WIN32_WMSZ_TOP: usize = 3;
pub const WIN32_WMSZ_TOPLEFT: usize = 4;
pub const WIN32_WMSZ_TOPRIGHT: usize = 5;
pub const WIN32_WMSZ_BOTTOM: usize = 6;
pub const WIN32_WMSZ_BOTTOMLEFT: usize = 7;
pub const WIN32_WMSZ_BOTTOMRIGHT: usize = 8;

pub const WIN32_WVR_ALIGNTOP: isize = 0x0010;
pub const WIN32_WVR_ALIGNLEFT: isize = 0x0020;
pub const WIN32_WVR_ALIGNBOTTOM: isize = 0x0040;
pub const WIN32_WVR_ALIGNRIGHT: isize = 0x0080;

const ANCHOR_BIT_RIGHT: u8 = 0b01;
const ANCHOR_BIT_BOTTOM: u8 = 0b10;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ResizeAnchor {
    pub align_right: bool,
    pub align_bottom: bool,
}

impl ResizeAnchor {
    pub const NONE: Self = Self {
        align_right: false,
        align_bottom: false,
    };

    #[must_use]
    pub const fn new(align_right: bool, align_bottom: bool) -> Self {
        Self {
            align_right,
            align_bottom,
        }
    }

    #[must_use]
    pub const fn is_active(self) -> bool {
        self.align_right || self.align_bottom
    }

    #[must_use]
    pub const fn from_wmsz(edge: usize) -> Option<Self> {
        match edge {
            WIN32_WMSZ_LEFT => Some(Self::new(true, false)),
            WIN32_WMSZ_TOP => Some(Self::new(false, true)),
            WIN32_WMSZ_TOPLEFT => Some(Self::new(true, true)),
            WIN32_WMSZ_TOPRIGHT => Some(Self::new(false, true)),
            WIN32_WMSZ_BOTTOMLEFT => Some(Self::new(true, false)),
            WIN32_WMSZ_RIGHT | WIN32_WMSZ_BOTTOM | WIN32_WMSZ_BOTTOMRIGHT => Some(Self::NONE),
            _ => None,
        }
    }

    #[must_use]
    pub const fn wvr_align_flags(self) -> isize {
        let mut flags = 0isize;
        if self.align_right {
            flags |= WIN32_WVR_ALIGNRIGHT;
        }
        if self.align_bottom {
            flags |= WIN32_WVR_ALIGNBOTTOM;
        }
        flags
    }

    #[must_use]
    pub const fn to_bits(self) -> u8 {
        let mut bits = 0u8;
        if self.align_right {
            bits |= ANCHOR_BIT_RIGHT;
        }
        if self.align_bottom {
            bits |= ANCHOR_BIT_BOTTOM;
        }
        bits
    }

    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self {
            align_right: (bits & ANCHOR_BIT_RIGHT) != 0,
            align_bottom: (bits & ANCHOR_BIT_BOTTOM) != 0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NcCalcSizeAction {
    PassThrough,
    ReturnZero,
    AdjustAndReturn { wvr_flags: isize },
}

#[must_use]
pub const fn resolve_nccalcsize_action(
    decorations: bool,
    is_iconic: bool,
    is_fullscreen: bool,
    is_zoomed: bool,
    wparam_non_zero: bool,
    anchor: ResizeAnchor,
) -> NcCalcSizeAction {
    if is_iconic {
        return NcCalcSizeAction::PassThrough;
    }
    if is_fullscreen {
        return NcCalcSizeAction::ReturnZero;
    }
    if decorations {
        return NcCalcSizeAction::PassThrough;
    }
    if !wparam_non_zero {
        return NcCalcSizeAction::ReturnZero;
    }
    let wvr_flags = if is_zoomed {
        0
    } else {
        anchor.wvr_align_flags()
    };
    NcCalcSizeAction::AdjustAndReturn { wvr_flags }
}

#[must_use]
pub fn compute_nccalcsize_anchor_offset(
    anchor: ResizeAnchor,
    old_left: i32,
    old_top: i32,
    new_left: i32,
    new_top: i32,
) -> Option<(f32, f32)> {
    if !anchor.is_active() {
        return None;
    }
    let dx = if anchor.align_right {
        old_left.saturating_sub(new_left) as f32
    } else {
        0.0
    };
    let dy = if anchor.align_bottom {
        old_top.saturating_sub(new_top) as f32
    } else {
        0.0
    };
    if dx == 0.0 && dy == 0.0 {
        None
    } else {
        Some((dx, dy))
    }
}

pub trait Win32CompositionHook: Send + Sync {
    fn set_visual_offset(&self, dx: f32, dy: f32);
    fn set_visual_opacity(&self, opacity: f32);
}

pub type SharedWin32CompositionHook = Arc<Mutex<Option<Arc<dyn Win32CompositionHook>>>>;

#[must_use]
pub fn new_shared_composition_hook() -> SharedWin32CompositionHook {
    Arc::new(Mutex::new(None))
}

#[must_use]
pub fn load_composition_hook(
    slot: &SharedWin32CompositionHook,
) -> Option<Arc<dyn Win32CompositionHook>> {
    slot.lock().ok().and_then(|guard| guard.clone())
}

pub fn store_composition_hook(
    slot: &SharedWin32CompositionHook,
    hook: Option<Arc<dyn Win32CompositionHook>>,
) {
    if let Ok(mut guard) = slot.lock() {
        *guard = hook;
    }
}

#[derive(Debug)]
pub struct ResizeTracker {
    committed: Extent,
    pending: Extent,
    pending_since: Option<Instant>,
    settle: Duration,
    dragging: bool,
    forced: bool,
    recreations: u32,
    absorbed: u32,
}

impl ResizeTracker {
    #[must_use]
    pub fn new(initial: Extent, settle: Duration) -> Self {
        Self {
            committed: initial,
            pending: initial,
            pending_since: None,
            settle,
            dragging: false,
            forced: false,
            recreations: 0,
            absorbed: 0,
        }
    }

    #[must_use]
    pub fn with_default_settle(initial: Extent) -> Self {
        Self::new(initial, DEFAULT_SETTLE)
    }

    #[must_use]
    pub const fn committed(&self) -> Extent {
        self.committed
    }

    #[must_use]
    pub const fn pending(&self) -> Extent {
        self.pending
    }

    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.pending != self.committed
    }

    #[must_use]
    pub const fn recreations(&self) -> u32 {
        self.recreations
    }

    #[must_use]
    pub const fn absorbed(&self) -> u32 {
        self.absorbed
    }

    pub fn on_drag_started(&mut self) {
        self.dragging = true;
    }

    pub fn on_drag_ended(&mut self) -> ResizeAction {
        self.dragging = false;
        self.commit()
    }

    pub fn on_resized(&mut self, extent: Extent, now: Instant) -> ResizeAction {
        if extent.is_empty() {
            return ResizeAction::None;
        }
        let fresh = extent != self.pending;
        if fresh {
            self.pending = extent;
            self.pending_since = Some(now);
        }
        if self.settle.is_zero() {
            return self.commit();
        }
        if fresh && extent != self.committed {
            self.absorbed += 1;
        }
        if self.dragging {
            return ResizeAction::None;
        }
        self.poll(now)
    }

    pub fn mark_out_of_date(&mut self, extent: Extent) {
        if extent.is_empty() {
            return;
        }
        if extent != self.pending {
            if extent != self.committed {
                self.absorbed += 1;
            }
            self.pending = extent;
        }
        self.forced = true;
        self.pending_since = Some(Instant::now());
    }

    pub fn poll(&mut self, now: Instant) -> ResizeAction {
        if !self.is_dirty() {
            self.forced = false;
            return ResizeAction::None;
        }
        if self.settle.is_zero() {
            return self.commit();
        }
        if self.dragging {
            return ResizeAction::None;
        }
        if self.forced {
            return self.commit();
        }
        let Some(since) = self.pending_since else {
            return ResizeAction::None;
        };
        if now.duration_since(since) < self.settle {
            return ResizeAction::None;
        }
        self.commit()
    }

    fn commit(&mut self) -> ResizeAction {
        if self.pending == self.committed {
            self.forced = false;
            return ResizeAction::None;
        }
        self.committed = self.pending;
        self.pending_since = None;
        self.forced = false;
        self.recreations += 1;
        ResizeAction::Recreate(self.committed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extent(w: u32, h: u32) -> Extent {
        Extent::new(w, h)
    }

    #[test]
    fn a_quiet_window_never_recreates_the_swapchain() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        assert_eq!(
            tracker.on_resized(extent(800, 600), now),
            ResizeAction::None
        );
        assert_eq!(
            tracker.poll(now + Duration::from_millis(100)),
            ResizeAction::None
        );
        assert_eq!(tracker.recreations(), 0);
    }

    #[test]
    fn a_resize_is_committed_immediately_in_real_time_mode() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        assert_eq!(
            tracker.on_resized(extent(900, 600), now),
            ResizeAction::Recreate(extent(900, 600)),
            "the swapchain must follow the window size right away"
        );
        assert!(!tracker.is_dirty());
        assert_eq!(tracker.recreations(), 1);
        assert_eq!(
            tracker.absorbed(),
            0,
            "the real-time mode never absorbs a resize message"
        );
    }

    #[test]
    fn every_size_of_a_drag_burst_is_committed_in_real_time_mode() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        tracker.on_drag_started();
        for width in 801..=820 {
            assert_eq!(
                tracker.on_resized(extent(width, 600), now),
                ResizeAction::Recreate(extent(width, 600)),
                "the swapchain must not freeze while the edge is dragged"
            );
        }
        assert_eq!(tracker.recreations(), 20);
        assert_eq!(tracker.committed(), extent(820, 600));
    }

    #[test]
    fn a_resize_is_committed_after_the_size_settles() {
        let mut tracker = ResizeTracker::new(extent(800, 600), DEFERRED_SETTLE);
        let now = Instant::now();
        assert_eq!(
            tracker.on_resized(extent(900, 600), now),
            ResizeAction::None,
            "the first message must not trigger a rebuild"
        );
        assert!(tracker.is_dirty());
        assert_eq!(
            tracker.poll(now + Duration::from_millis(5)),
            ResizeAction::None,
            "the size has not settled yet"
        );
        assert_eq!(
            tracker.poll(now + Duration::from_millis(20)),
            ResizeAction::Recreate(extent(900, 600))
        );
        assert!(!tracker.is_dirty());
        assert_eq!(tracker.recreations(), 1);
    }

    #[test]
    fn a_drag_burst_is_absorbed_into_a_single_recreation() {
        let mut tracker = ResizeTracker::new(extent(800, 600), DEFERRED_SETTLE);
        let now = Instant::now();
        tracker.on_drag_started();
        for width in 801..=820 {
            assert_eq!(
                tracker.on_resized(extent(width, 600), now),
                ResizeAction::None,
                "no rebuild may happen while the edge is being dragged"
            );
        }
        assert_eq!(tracker.recreations(), 0);
        assert_eq!(tracker.committed(), extent(800, 600));

        assert_eq!(
            tracker.on_drag_ended(),
            ResizeAction::Recreate(extent(820, 600)),
            "the final size is applied the moment the drag ends"
        );
        assert_eq!(tracker.recreations(), 1);
    }

    #[test]
    fn out_of_date_marks_the_resize_tracker_dirty_immediately() {
        let mut tracker = ResizeTracker::new(extent(800, 600), DEFERRED_SETTLE);
        let now = Instant::now();
        assert_eq!(
            tracker.on_resized(extent(900, 600), now),
            ResizeAction::None,
            "the first message must not trigger a rebuild"
        );
        tracker.mark_out_of_date(extent(900, 600));
        assert_eq!(
            tracker.poll(now + Duration::from_millis(1)),
            ResizeAction::Recreate(extent(900, 600)),
            "an out-of-date swapchain is rebuilt without waiting for the settle window"
        );
        assert!(!tracker.is_dirty());
        assert_eq!(tracker.recreations(), 1);
    }

    #[test]
    fn an_out_of_date_chain_is_rebuilt_even_without_a_resize_message() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        tracker.mark_out_of_date(extent(1024, 768));
        assert_eq!(tracker.poll(now), ResizeAction::Recreate(extent(1024, 768)));
    }

    #[test]
    fn a_minimised_window_never_produces_an_empty_swapchain() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        assert_eq!(tracker.on_resized(extent(0, 0), now), ResizeAction::None);
        assert_eq!(tracker.committed(), extent(800, 600));
        assert_eq!(
            tracker.poll(now + Duration::from_millis(50)),
            ResizeAction::None
        );
    }

    #[test]
    fn the_render_extent_never_changes_before_the_commit() {
        let mut tracker = ResizeTracker::new(extent(800, 600), DEFERRED_SETTLE);
        let now = Instant::now();
        tracker.on_resized(extent(1024, 768), now);
        assert_eq!(tracker.committed(), extent(800, 600));
        assert_eq!(tracker.pending(), extent(1024, 768));
        tracker.poll(now + Duration::from_millis(50));
        assert_eq!(tracker.committed(), extent(1024, 768));
    }

    #[test]
    fn the_render_extent_follows_the_window_in_real_time_mode() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        tracker.on_resized(extent(1024, 768), now);
        assert_eq!(tracker.committed(), extent(1024, 768));
        assert_eq!(tracker.pending(), extent(1024, 768));
    }

    #[test]
    fn repeated_identical_messages_do_not_restart_the_settle_timer() {
        let mut tracker = ResizeTracker::new(extent(800, 600), DEFERRED_SETTLE);
        let now = Instant::now();
        tracker.on_resized(extent(900, 600), now);
        tracker.on_resized(extent(900, 600), now + Duration::from_millis(5));
        assert_eq!(
            tracker.poll(now + Duration::from_millis(20)),
            ResizeAction::Recreate(extent(900, 600))
        );
    }

    #[test]
    fn resize_anchor_maps_all_wmsz_edges_to_expected_wvr_align_flags() {
        let cases = [
            (
                WIN32_WMSZ_LEFT,
                ResizeAnchor::new(true, false),
                WIN32_WVR_ALIGNRIGHT,
                true,
            ),
            (
                WIN32_WMSZ_TOP,
                ResizeAnchor::new(false, true),
                WIN32_WVR_ALIGNBOTTOM,
                true,
            ),
            (
                WIN32_WMSZ_TOPLEFT,
                ResizeAnchor::new(true, true),
                WIN32_WVR_ALIGNRIGHT | WIN32_WVR_ALIGNBOTTOM,
                true,
            ),
            (
                WIN32_WMSZ_TOPRIGHT,
                ResizeAnchor::new(false, true),
                WIN32_WVR_ALIGNBOTTOM,
                true,
            ),
            (
                WIN32_WMSZ_BOTTOMLEFT,
                ResizeAnchor::new(true, false),
                WIN32_WVR_ALIGNRIGHT,
                true,
            ),
            (WIN32_WMSZ_RIGHT, ResizeAnchor::NONE, 0, false),
            (WIN32_WMSZ_BOTTOM, ResizeAnchor::NONE, 0, false),
            (WIN32_WMSZ_BOTTOMRIGHT, ResizeAnchor::NONE, 0, false),
        ];

        for (edge, expected_anchor, expected_flags, expected_active) in cases {
            let anchor = ResizeAnchor::from_wmsz(edge).expect("known WMSZ edge");
            assert_eq!(anchor, expected_anchor, "edge={edge}");
            assert_eq!(anchor.wvr_align_flags(), expected_flags, "edge={edge}");
            assert_eq!(anchor.is_active(), expected_active, "edge={edge}");
            assert_eq!(
                ResizeAnchor::from_bits(anchor.to_bits()),
                anchor,
                "edge={edge} bits round-trip"
            );
        }

        assert_eq!(ResizeAnchor::from_wmsz(0), None);
        assert_eq!(ResizeAnchor::from_wmsz(99), None);
        assert!(!ResizeAnchor::NONE.is_active());
        assert_eq!(ResizeAnchor::NONE.wvr_align_flags(), 0);
    }

    #[test]
    fn resolve_nccalcsize_action_enforces_iconic_fullscreen_zoomed_and_anchor_rules() {
        let top_left = ResizeAnchor::new(true, true);
        let left = ResizeAnchor::new(true, false);
        let top = ResizeAnchor::new(false, true);

        assert_eq!(
            resolve_nccalcsize_action(false, true, false, false, true, top_left),
            NcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_nccalcsize_action(false, true, true, true, true, top_left),
            NcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, true, false, true, top_left),
            NcCalcSizeAction::ReturnZero
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, false, false, top_left),
            NcCalcSizeAction::ReturnZero
        );
        assert_eq!(
            resolve_nccalcsize_action(true, false, false, false, true, top_left),
            NcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, true, true, top_left),
            NcCalcSizeAction::AdjustAndReturn { wvr_flags: 0 }
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, false, true, left),
            NcCalcSizeAction::AdjustAndReturn {
                wvr_flags: WIN32_WVR_ALIGNRIGHT,
            }
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, false, true, top),
            NcCalcSizeAction::AdjustAndReturn {
                wvr_flags: WIN32_WVR_ALIGNBOTTOM,
            }
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, false, true, top_left),
            NcCalcSizeAction::AdjustAndReturn {
                wvr_flags: WIN32_WVR_ALIGNRIGHT | WIN32_WVR_ALIGNBOTTOM,
            }
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, false, true, ResizeAnchor::NONE),
            NcCalcSizeAction::AdjustAndReturn { wvr_flags: 0 }
        );
    }

    #[test]
    fn compute_nccalcsize_anchor_offset_tracks_only_active_fixed_edges() {
        assert_eq!(
            compute_nccalcsize_anchor_offset(ResizeAnchor::NONE, 200, 150, 180, 120),
            None
        );
        let left = ResizeAnchor::new(true, false);
        assert_eq!(
            compute_nccalcsize_anchor_offset(left, 200, 150, 180, 120),
            Some((20.0, 0.0))
        );
        assert_eq!(
            compute_nccalcsize_anchor_offset(left, 200, 150, 200, 120),
            None
        );
        let top = ResizeAnchor::new(false, true);
        assert_eq!(
            compute_nccalcsize_anchor_offset(top, 200, 150, 180, 130),
            Some((0.0, 20.0))
        );
        assert_eq!(
            compute_nccalcsize_anchor_offset(top, 200, 150, 180, 150),
            None
        );
        let top_left = ResizeAnchor::new(true, true);
        assert_eq!(
            compute_nccalcsize_anchor_offset(top_left, 200, 150, 215, 165),
            Some((-15.0, -15.0))
        );
        assert_eq!(
            compute_nccalcsize_anchor_offset(top_left, 200, 150, 200, 150),
            None
        );
    }

    #[test]
    fn shared_composition_hook_store_load_and_clear_work() {
        #[derive(Default)]
        struct RecordingHook {
            offsets: Mutex<Vec<(f32, f32)>>,
            opacities: Mutex<Vec<f32>>,
        }

        impl Win32CompositionHook for RecordingHook {
            fn set_visual_offset(&self, dx: f32, dy: f32) {
                self.offsets.lock().unwrap().push((dx, dy));
            }
            fn set_visual_opacity(&self, opacity: f32) {
                self.opacities.lock().unwrap().push(opacity);
            }
        }

        let slot = new_shared_composition_hook();
        assert!(load_composition_hook(&slot).is_none());

        let hook = Arc::new(RecordingHook::default());
        store_composition_hook(&slot, Some(hook.clone()));

        let loaded = load_composition_hook(&slot).expect("hook should be installed");
        loaded.set_visual_offset(12.0, -4.0);
        loaded.set_visual_opacity(0.0);

        assert_eq!(*hook.offsets.lock().unwrap(), vec![(12.0, -4.0)]);
        assert_eq!(*hook.opacities.lock().unwrap(), vec![0.0]);

        store_composition_hook(&slot, None);
        assert!(load_composition_hook(&slot).is_none());
    }
}
