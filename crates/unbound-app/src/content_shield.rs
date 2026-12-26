use std::time::{Duration, Instant};

pub use unbound_platform::{
    IconicPlaceholderEmblem, IconicPlaceholderSpec, WindowContentShieldPolicy,
};

pub const DEFAULT_SHIELD_REVEAL_TIMEOUT_MS: u64 = 160;

pub const DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS: u64 = 80;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SwapchainFlushMode {
    #[default]
    None,
    SingleCleanPresent,
    RecreateOrFlushAllBuffers {
        required_clean_presents: u32,
        completed_clean_presents: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShieldRevealFallbackOutcome {
    ImmediateReveal,
    WaitForCleanPresent,
    SubmitClearColorThenUncloak,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowContentShieldState {
    policy: WindowContentShieldPolicy,
    active: bool,
    iconic_spec: IconicPlaceholderSpec,
    cloaked: bool,
    needs_clean_present_before_uncloak: bool,
    pending_swapchain_flush: SwapchainFlushMode,
    swapchain_recreated_since_arm: bool,
    reveal_deadline: Option<Instant>,
}

impl Default for WindowContentShieldState {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowContentShieldState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            policy: WindowContentShieldPolicy::disabled(),
            active: false,
            iconic_spec: IconicPlaceholderSpec::new(
                [28, 28, 32, 255],
                [184, 188, 196, 255],
                IconicPlaceholderEmblem::ShieldOutline,
            ),
            cloaked: false,
            needs_clean_present_before_uncloak: false,
            pending_swapchain_flush: SwapchainFlushMode::None,
            swapchain_recreated_since_arm: false,
            reveal_deadline: None,
        }
    }

    #[must_use]
    pub const fn policy(&self) -> WindowContentShieldPolicy {
        self.policy
    }

    pub fn set_policy(&mut self, policy: WindowContentShieldPolicy) {
        self.policy = policy;
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    pub fn set_active(&mut self, active: bool) -> bool {
        let changed = self.active != active;
        self.active = active;
        changed
    }

    #[must_use]
    pub const fn iconic_spec(&self) -> IconicPlaceholderSpec {
        self.iconic_spec
    }

    pub fn set_iconic_spec(&mut self, spec: IconicPlaceholderSpec) {
        self.iconic_spec = spec;
    }

    #[must_use]
    pub const fn is_cloaked(&self) -> bool {
        self.cloaked
    }

    pub fn set_cloaked(&mut self, cloaked: bool) {
        self.cloaked = cloaked;
    }

    #[must_use]
    pub const fn needs_clean_present_before_uncloak(&self) -> bool {
        self.needs_clean_present_before_uncloak
    }

    pub fn set_needs_clean_present_before_uncloak(&mut self, needs: bool) {
        self.needs_clean_present_before_uncloak = needs;
        if needs && self.pending_swapchain_flush == SwapchainFlushMode::None {
            self.pending_swapchain_flush = SwapchainFlushMode::SingleCleanPresent;
        }
    }

    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.active
            || self.policy.is_any_enabled()
            || self.needs_clean_present_before_uncloak
            || self.cloaked
    }

    #[must_use]
    pub const fn requires_cloak_before_reveal(&self) -> bool {
        self.active || self.needs_clean_present_before_uncloak || self.cloaked
    }

    #[must_use]
    pub const fn requires_high_priority_redraw(&self) -> bool {
        self.reveal_deadline.is_some()
    }

    #[must_use]
    pub const fn pending_flush_mode(&self) -> SwapchainFlushMode {
        self.pending_swapchain_flush
    }

    #[must_use]
    pub const fn needs_swapchain_recreate(&self) -> bool {
        matches!(
            self.pending_swapchain_flush,
            SwapchainFlushMode::RecreateOrFlushAllBuffers { .. }
        ) && !self.swapchain_recreated_since_arm
    }

    #[must_use]
    pub const fn reveal_deadline(&self) -> Option<Instant> {
        self.reveal_deadline
    }

    pub fn arm_single_clean_present(&mut self) {
        self.needs_clean_present_before_uncloak = true;
        if self.pending_swapchain_flush == SwapchainFlushMode::None {
            self.pending_swapchain_flush = SwapchainFlushMode::SingleCleanPresent;
        }
    }

    pub fn arm_non_minimized_flush(&mut self, swapchain_image_count: u32) {
        let required = swapchain_image_count.max(2);
        self.needs_clean_present_before_uncloak = true;
        self.swapchain_recreated_since_arm = false;
        self.pending_swapchain_flush = match self.pending_swapchain_flush {
            SwapchainFlushMode::RecreateOrFlushAllBuffers {
                required_clean_presents,
                ..
            } => SwapchainFlushMode::RecreateOrFlushAllBuffers {
                required_clean_presents: required_clean_presents.max(required),
                completed_clean_presents: 0,
            },
            SwapchainFlushMode::None | SwapchainFlushMode::SingleCleanPresent => {
                SwapchainFlushMode::RecreateOrFlushAllBuffers {
                    required_clean_presents: required,
                    completed_clean_presents: 0,
                }
            }
        };
    }

    pub fn on_immediate_cloak_hide(&mut self) {
        self.cloaked = true;
        self.needs_clean_present_before_uncloak = true;
        self.reveal_deadline = None;
        self.arm_single_clean_present();
    }

    pub fn arm_cloak_before_reveal(
        &mut self,
        now: Instant,
        swapchain_image_count: u32,
        non_minimized_recovery: bool,
    ) {
        self.arm_cloak_before_reveal_with_timeout(
            now,
            Duration::from_millis(DEFAULT_SHIELD_REVEAL_TIMEOUT_MS),
            swapchain_image_count,
            non_minimized_recovery,
        );
    }

    pub fn arm_cloak_before_reveal_with_timeout(
        &mut self,
        now: Instant,
        timeout: Duration,
        swapchain_image_count: u32,
        non_minimized_recovery: bool,
    ) {
        self.cloaked = true;
        self.needs_clean_present_before_uncloak = true;
        if non_minimized_recovery {
            self.arm_non_minimized_flush(swapchain_image_count);
        } else {
            self.arm_single_clean_present();
        }
        let next_deadline = now + timeout;
        self.reveal_deadline = Some(match self.reveal_deadline {
            Some(existing) => existing.min(next_deadline),
            None => next_deadline,
        });
    }

    pub fn note_swapchain_recreated(&mut self) {
        self.swapchain_recreated_since_arm = true;
    }

    #[must_use]
    pub fn on_clean_frame_presented(&mut self, swapchain_recreated_this_frame: bool) -> bool {
        if swapchain_recreated_this_frame {
            self.swapchain_recreated_since_arm = true;
        }
        let satisfied = match &mut self.pending_swapchain_flush {
            SwapchainFlushMode::None => true,
            SwapchainFlushMode::SingleCleanPresent => true,
            SwapchainFlushMode::RecreateOrFlushAllBuffers {
                required_clean_presents,
                completed_clean_presents,
            } => {
                *completed_clean_presents = completed_clean_presents.saturating_add(1);
                self.swapchain_recreated_since_arm
                    || *completed_clean_presents >= *required_clean_presents
            }
        };
        if satisfied {
            self.pending_swapchain_flush = SwapchainFlushMode::None;
            self.swapchain_recreated_since_arm = false;
            self.needs_clean_present_before_uncloak = false;
            self.reveal_deadline = None;
            self.cloaked = false;
        }
        satisfied
    }

    #[must_use]
    pub fn evaluate_fallback(
        &self,
        now: Instant,
        unrecoverable_error: bool,
    ) -> ShieldRevealFallbackOutcome {
        if !self.requires_cloak_before_reveal() {
            return ShieldRevealFallbackOutcome::ImmediateReveal;
        }
        if unrecoverable_error || self.reveal_deadline.is_some_and(|deadline| now >= deadline) {
            ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak
        } else {
            ShieldRevealFallbackOutcome::WaitForCleanPresent
        }
    }

    pub fn on_clear_color_fallback_presented(&mut self) {
        self.pending_swapchain_flush = SwapchainFlushMode::None;
        self.swapchain_recreated_since_arm = false;
        self.needs_clean_present_before_uncloak = false;
        self.reveal_deadline = None;
        self.cloaked = false;
    }

    pub fn cancel_pending_reveal(&mut self) {
        self.reveal_deadline = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_window_has_zero_cloak_and_immediate_fallback() {
        let state = WindowContentShieldState::new();
        assert!(!state.is_active());
        assert!(!state.is_enabled());
        assert!(!state.requires_cloak_before_reveal());
        assert!(!state.requires_high_priority_redraw());
        assert!(!state.needs_swapchain_recreate());
        assert_eq!(
            state.evaluate_fallback(Instant::now(), false),
            ShieldRevealFallbackOutcome::ImmediateReveal
        );
    }

    #[test]
    fn shielded_reveal_blocks_dirty_fallback_until_timeout_then_requires_clear_color() {
        let mut state = WindowContentShieldState::new();
        let t0 = Instant::now();
        assert!(state.set_active(true));
        state.arm_cloak_before_reveal_with_timeout(t0, Duration::from_millis(100), 2, false);

        assert!(state.is_cloaked());
        assert!(state.requires_cloak_before_reveal());
        assert!(state.requires_high_priority_redraw());
        assert_eq!(
            state.pending_flush_mode(),
            SwapchainFlushMode::SingleCleanPresent
        );

        assert_eq!(
            state.evaluate_fallback(t0 + Duration::from_millis(50), false),
            ShieldRevealFallbackOutcome::WaitForCleanPresent
        );
        assert_eq!(
            state.evaluate_fallback(t0 + Duration::from_millis(100), false),
            ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak
        );
        assert_eq!(
            state.evaluate_fallback(t0 + Duration::from_millis(10), true),
            ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak
        );

        state.on_clear_color_fallback_presented();
        assert!(!state.is_cloaked());
        assert!(!state.needs_clean_present_before_uncloak());
        assert_eq!(state.pending_flush_mode(), SwapchainFlushMode::None);
        assert!(state.reveal_deadline().is_none());
    }

    #[test]
    fn non_minimized_flush_requires_recreate_or_full_swapchain_image_count_presents() {
        let mut state = WindowContentShieldState::new();
        let t0 = Instant::now();
        state.set_active(true);

        state.arm_cloak_before_reveal(t0, 3, true);
        assert!(state.needs_swapchain_recreate());
        assert!(!state.on_clean_frame_presented(false));
        assert!(state.is_cloaked());
        assert!(!state.on_clean_frame_presented(false));
        assert!(state.is_cloaked());
        assert!(state.on_clean_frame_presented(false));
        assert!(!state.is_cloaked());
        assert!(!state.needs_clean_present_before_uncloak());
        assert_eq!(state.pending_flush_mode(), SwapchainFlushMode::None);

        state.arm_cloak_before_reveal(t0, 3, true);
        assert!(state.needs_swapchain_recreate());
        assert!(state.on_clean_frame_presented(true));
        assert!(!state.is_cloaked());
        assert!(!state.needs_swapchain_recreate());
    }

    #[test]
    fn immediate_cloak_hide_preserves_non_minimized_flush_requirement() {
        let mut state = WindowContentShieldState::new();
        state.arm_non_minimized_flush(3);
        state.on_immediate_cloak_hide();
        assert!(state.is_cloaked());
        assert!(state.needs_clean_present_before_uncloak());
        assert_eq!(
            state.pending_flush_mode(),
            SwapchainFlushMode::RecreateOrFlushAllBuffers {
                required_clean_presents: 3,
                completed_clean_presents: 0,
            }
        );
    }
    #[test]
    fn dormant_cloaked_states_do_not_require_high_priority_redraw() {
        let mut state = WindowContentShieldState::new();
        state.set_active(true);

        state.on_immediate_cloak_hide();
        assert!(state.is_cloaked());
        assert!(state.needs_clean_present_before_uncloak());
        assert!(
            !state.requires_high_priority_redraw(),
            "hidden cloaked window must remain 0-FPS idle until reveal is armed"
        );

        state.set_cloaked(true);
        state.arm_non_minimized_flush(3);
        assert!(
            !state.requires_high_priority_redraw(),
            "locked/minimized cloaked window must remain 0-FPS idle until reveal is armed"
        );

        state.set_cloaked(true);
        state.arm_single_clean_present();
        assert!(
            !state.requires_high_priority_redraw(),
            "obscured shielded window must remain 0-FPS idle until unoccluded/revealed"
        );

        state.arm_cloak_before_reveal(Instant::now(), 3, true);
        assert!(state.requires_high_priority_redraw());
    }
}
