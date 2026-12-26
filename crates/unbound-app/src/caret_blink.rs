use std::time::Duration;
use unbound_widgets::{DEFAULT_CARET_BLINK_MS, caret_blink_visible};

#[derive(Clone, Copy, Debug)]
pub(crate) struct CaretBlinkSnapshot {
    pub(crate) target: u64,
    pub(crate) cursor: usize,
    pub(crate) selection_is_some: bool,
    pub(crate) text_len: usize,
    pub(crate) preedit_is_some: bool,
    pub(crate) editable: bool,
}

#[must_use]
const fn compute_signature(snapshot: CaretBlinkSnapshot) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let prime = 0x0000_0100_0000_01b3_u64;

    hash ^= snapshot.cursor as u64;
    hash = hash.wrapping_mul(prime);
    hash ^= snapshot.text_len as u64;
    hash = hash.wrapping_mul(prime);
    let flags = (snapshot.selection_is_some as u64)
        | ((snapshot.preedit_is_some as u64) << 1)
        | ((snapshot.editable as u64) << 2);
    hash ^= flags;
    hash.wrapping_mul(prime)
}

#[derive(Clone, Debug)]
pub(crate) struct CaretBlinkController {
    active_target: Option<u64>,
    last_signature: u64,
    epoch_ms: u64,
    last_visible: bool,
    period_ms: u64,
    should_blink: bool,
    frame_reported: bool,
}

impl Default for CaretBlinkController {
    fn default() -> Self {
        Self::new()
    }
}

impl CaretBlinkController {
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            active_target: None,
            last_signature: 0,
            epoch_ms: 0,
            last_visible: true,
            period_ms: DEFAULT_CARET_BLINK_MS,
            should_blink: false,
            frame_reported: false,
        }
    }

    pub(crate) fn begin_frame(&mut self) {
        self.frame_reported = false;
    }

    pub(crate) fn report_active(
        &mut self,
        snapshot: CaretBlinkSnapshot,
        window_focused: bool,
        now_ms: u64,
    ) -> bool {
        let signature = compute_signature(snapshot);
        self.frame_reported = true;
        if self.active_target != Some(snapshot.target) || self.last_signature != signature {
            self.active_target = Some(snapshot.target);
            self.last_signature = signature;
            self.epoch_ms = now_ms;
            self.last_visible = true;
        }
        self.should_blink = snapshot.editable
            && !snapshot.selection_is_some
            && !snapshot.preedit_is_some
            && window_focused;
        if !window_focused {
            self.last_visible = false;
            return false;
        }
        let visible = self.is_visible(now_ms);
        self.last_visible = visible;
        visible
    }

    pub(crate) fn end_frame(&mut self, window_focused: bool) {
        if !self.frame_reported || !window_focused {
            self.should_blink = false;
            if !self.frame_reported {
                self.active_target = None;
                self.last_signature = 0;
                self.last_visible = true;
            }
        }
    }

    pub(crate) fn reset(&mut self, now_ms: u64) -> bool {
        if !self.should_blink {
            return false;
        }
        self.epoch_ms = now_ms;
        let was_hidden = !self.last_visible;
        self.last_visible = true;
        was_hidden
    }

    pub(crate) fn on_window_focus_changed(&mut self, focused: bool, now_ms: u64) {
        if !focused {
            self.should_blink = false;
            self.last_visible = false;
        } else {
            self.epoch_ms = now_ms;
            self.last_visible = true;
        }
    }

    pub(crate) fn set_period_ms(&mut self, period_ms: u64, now_ms: u64) -> bool {
        if self.period_ms == period_ms {
            return false;
        }
        self.period_ms = period_ms;
        self.epoch_ms = now_ms;
        let was_hidden = !self.last_visible;
        self.last_visible = true;
        was_hidden || self.should_blink
    }

    #[must_use]
    pub(crate) const fn period_ms(&self) -> u64 {
        self.period_ms
    }

    #[must_use]
    pub(crate) const fn is_visible(&self, now_ms: u64) -> bool {
        if !self.should_blink {
            return true;
        }
        caret_blink_visible(now_ms, self.epoch_ms, self.period_ms)
    }

    pub(crate) fn poll(&mut self, now_ms: u64) -> bool {
        if !self.should_blink || self.period_ms == 0 {
            return false;
        }
        let visible = self.is_visible(now_ms);
        if visible != self.last_visible {
            self.last_visible = visible;
            true
        } else {
            false
        }
    }

    #[must_use]
    pub(crate) fn next_wake_in(&self, now_ms: u64) -> Option<Duration> {
        if !self.should_blink || self.period_ms == 0 {
            return None;
        }
        let elapsed = now_ms.saturating_sub(self.epoch_ms);
        let remaining = self.period_ms - (elapsed % self.period_ms);
        Some(Duration::from_millis(remaining))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(target: u64, cursor: usize, selection: bool, editable: bool) -> CaretBlinkSnapshot {
        CaretBlinkSnapshot {
            target,
            cursor,
            selection_is_some: selection,
            text_len: cursor,
            preedit_is_some: false,
            editable,
        }
    }

    #[test]
    fn blink_phase_toggles_and_schedules_exact_half_period() {
        let mut ctrl = CaretBlinkController::new();
        assert_eq!(ctrl.period_ms(), DEFAULT_CARET_BLINK_MS);
        assert_eq!(ctrl.next_wake_in(0), None);

        ctrl.begin_frame();
        assert!(ctrl.report_active(snap(42, 0, false, true), true, 0));
        ctrl.end_frame(true);
        assert_eq!(
            ctrl.next_wake_in(0),
            Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
        );
        assert!(!ctrl.poll(529));
        assert_eq!(ctrl.next_wake_in(529), Some(Duration::from_millis(1)));

        assert!(ctrl.poll(530));
        assert!(!ctrl.is_visible(530));
        assert_eq!(
            ctrl.next_wake_in(530),
            Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
        );

        assert!(ctrl.poll(1060));
        assert!(ctrl.is_visible(1060));
    }

    #[test]
    fn interaction_reset_restores_solid_phase_and_reschedules() {
        let mut ctrl = CaretBlinkController::new();
        ctrl.begin_frame();
        assert!(ctrl.report_active(snap(1, 3, false, true), true, 0));
        ctrl.end_frame(true);

        assert!(ctrl.poll(530));
        assert!(!ctrl.is_visible(530));

        assert!(ctrl.reset(600));
        assert!(ctrl.is_visible(600));
        assert_eq!(
            ctrl.next_wake_in(600),
            Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
        );
    }

    #[test]
    fn selection_unfocused_and_zero_period_disable_wakeups() {
        let mut ctrl = CaretBlinkController::new();
        ctrl.begin_frame();
        assert!(ctrl.report_active(snap(1, 3, true, true), true, 0));
        ctrl.end_frame(true);
        assert_eq!(ctrl.next_wake_in(0), None);

        ctrl.begin_frame();
        assert!(!ctrl.report_active(snap(1, 3, false, true), false, 0));
        ctrl.end_frame(false);
        assert_eq!(ctrl.next_wake_in(0), None);

        ctrl.begin_frame();
        assert!(ctrl.report_active(snap(1, 3, false, true), true, 0));
        ctrl.end_frame(true);
        assert!(ctrl.set_period_ms(0, 100));
        assert!(ctrl.is_visible(10_000));
        assert_eq!(ctrl.next_wake_in(10_000), None);
    }
}
