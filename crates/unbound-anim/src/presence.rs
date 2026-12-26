use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};

use crate::tokens::{EasingToken, MotionCategory, MotionPolicy, MotionToken};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PresencePhase {
    Entering,
    #[default]
    Settled,
    Exiting,
}

impl PresencePhase {
    #[inline]
    #[must_use]
    pub const fn is_entering(self) -> bool {
        matches!(self, Self::Entering)
    }

    #[inline]
    #[must_use]
    pub const fn is_settled(self) -> bool {
        matches!(self, Self::Settled)
    }

    #[inline]
    #[must_use]
    pub const fn is_exiting(self) -> bool {
        matches!(self, Self::Exiting)
    }

    #[inline]
    #[must_use]
    pub const fn is_transitioning(self) -> bool {
        !self.is_settled()
    }
}

#[inline]
#[must_use]
pub const fn satisfies_no_double_image(live_mounted: bool, ghost_active: bool) -> bool {
    !(live_mounted && ghost_active)
}

#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PresenceSuppressionReason(u16);

impl PresenceSuppressionReason {
    pub const NONE: Self = Self(0);
    pub const COLD_START: Self = Self(1 << 0);
    pub const SCOPED_FREEZE: Self = Self(1 << 1);
    pub const RESIZE: Self = Self(1 << 2);
    pub const VIRTUAL_REUSE: Self = Self(1 << 3);
    pub const DATASET_EPOCH_CHANGE: Self = Self(1 << 4);
    pub const DRAG_PREEMPT: Self = Self(1 << 5);
    pub const POLICY_DISABLED: Self = Self(1 << 6);
    pub const PARENT_TRANSITION_ACTIVE: Self = Self(1 << 7);

    #[inline]
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    #[inline]
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    #[must_use]
    pub const fn any(self) -> bool {
        self.0 != 0
    }

    #[inline]
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    #[inline]
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    #[inline]
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    #[inline]
    #[must_use]
    pub const fn should_clear_ghost(self) -> bool {
        self.any()
    }

    #[inline]
    #[must_use]
    pub const fn suppresses_enter(self) -> bool {
        self.any()
    }

    #[inline]
    #[must_use]
    pub const fn suppresses_exit(self) -> bool {
        (self.0 & !Self::COLD_START.0) != 0
    }

    #[inline]
    #[must_use]
    pub const fn should_snap_for_target(self, target_present: bool) -> bool {
        if target_present {
            self.suppresses_enter()
        } else {
            self.suppresses_exit()
        }
    }
}

impl BitOr for PresenceSuppressionReason {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for PresenceSuppressionReason {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for PresenceSuppressionReason {
    type Output = Self;

    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for PresenceSuppressionReason {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl Not for PresenceSuppressionReason {
    type Output = Self;

    #[inline]
    fn not(self) -> Self::Output {
        Self(!self.0)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum GhostPolicy {
    #[default]
    Snapshot,
    ShellPlaceholder,
    Suppress,
}

impl GhostPolicy {
    #[inline]
    #[must_use]
    pub const fn allows_ghost(self) -> bool {
        !matches!(self, Self::Suppress)
    }

    #[inline]
    #[must_use]
    pub const fn captures_primitives(self) -> bool {
        matches!(self, Self::Snapshot)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PresenceMotionOptions {
    pub enter_token: MotionToken,
    pub exit_token: MotionToken,
    pub movement_category: MotionCategory,
    pub fade_category: MotionCategory,
    pub ghost_policy: GhostPolicy,
}

impl PresenceMotionOptions {
    #[must_use]
    pub const fn popup_slide(ghost_policy: GhostPolicy) -> Self {
        Self {
            enter_token: MotionToken::PopupSlideEnter,
            exit_token: MotionToken::PopupSlideExit,
            movement_category: MotionCategory::Movement,
            fade_category: MotionCategory::SurfaceFade,
            ghost_policy,
        }
    }

    #[must_use]
    pub const fn new(
        enter_token: MotionToken,
        exit_token: MotionToken,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        ghost_policy: GhostPolicy,
    ) -> Self {
        Self {
            enter_token,
            exit_token,
            movement_category,
            fade_category,
            ghost_policy,
        }
    }
}

impl Default for PresenceMotionOptions {
    fn default() -> Self {
        Self::popup_slide(GhostPolicy::Snapshot)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PresenceStepOutcome {
    pub keep_animating: bool,
    pub clear_ghost: bool,
    pub suppression: PresenceSuppressionReason,
    pub phase: PresencePhase,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PresenceSample {
    pub phase: PresencePhase,
    pub progress: f32,
    pub movement_progress: f32,
    pub opacity: f32,
    pub active: bool,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PresenceMotion {
    phase: PresencePhase,
    target_present: bool,
    from_progress: f32,
    elapsed: f32,
    duration: f32,
    easing: EasingToken,
    enter_token: MotionToken,
    exit_token: MotionToken,
    ghost_policy: GhostPolicy,
}

impl PresenceMotion {
    #[must_use]
    pub const fn settled(present: bool, options: PresenceMotionOptions) -> Self {
        let p = if present { 1.0 } else { 0.0 };
        Self {
            phase: PresencePhase::Settled,
            target_present: present,
            from_progress: p,
            elapsed: 0.0,
            duration: 0.0,
            easing: options.enter_token.easing(),
            enter_token: options.enter_token,
            exit_token: options.exit_token,
            ghost_policy: options.ghost_policy,
        }
    }

    pub fn set_present(
        &mut self,
        present: bool,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceStepOutcome {
        if present {
            self.reverse_to_enter(movement_category, fade_category, policy, suppression)
        } else {
            self.reverse_to_exit(movement_category, fade_category, policy, suppression)
        }
    }

    pub fn reverse_to_enter(
        &mut self,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceStepOutcome {
        let mut effective_suppression = suppression;
        if policy.should_snap_for(movement_category, false)
            && policy.should_snap_for(fade_category, false)
        {
            effective_suppression |= PresenceSuppressionReason::POLICY_DISABLED;
        }
        if effective_suppression.suppresses_enter() {
            self.snap_to(true);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: true,
                suppression: effective_suppression,
                phase: PresencePhase::Settled,
            };
        }

        if self.target_present && !self.phase.is_exiting() {
            return PresenceStepOutcome {
                keep_animating: self.phase.is_transitioning(),
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: self.phase,
            };
        }

        let current = self.raw_progress();
        let remaining = (1.0 - current).clamp(0.0, 1.0);
        let base_duration = self.enter_token.duration().secs();
        let scaled_duration = if base_duration.is_finite() && base_duration > 0.0 {
            base_duration * remaining
        } else {
            0.0
        };

        if remaining <= f32::EPSILON || scaled_duration <= 0.0 {
            self.snap_to(true);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: true,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        self.phase = PresencePhase::Entering;
        self.target_present = true;
        self.from_progress = current;
        self.elapsed = 0.0;
        self.duration = scaled_duration;
        self.easing = self.enter_token.easing();
        PresenceStepOutcome {
            keep_animating: true,
            clear_ghost: true,
            suppression: PresenceSuppressionReason::NONE,
            phase: PresencePhase::Entering,
        }
    }

    pub fn reverse_to_exit(
        &mut self,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceStepOutcome {
        let mut effective_suppression = suppression;
        if policy.should_snap_for(movement_category, false)
            && policy.should_snap_for(fade_category, false)
        {
            effective_suppression |= PresenceSuppressionReason::POLICY_DISABLED;
        }
        if effective_suppression.suppresses_exit() || !self.ghost_policy.allows_ghost() {
            self.snap_to(false);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: true,
                suppression: effective_suppression,
                phase: PresencePhase::Settled,
            };
        }

        if !self.target_present && !self.phase.is_entering() {
            return PresenceStepOutcome {
                keep_animating: self.phase.is_transitioning(),
                clear_ghost: self.phase.is_settled(),
                suppression: PresenceSuppressionReason::NONE,
                phase: self.phase,
            };
        }

        let current = self.raw_progress();
        let remaining = current.clamp(0.0, 1.0);
        let base_duration = self.exit_token.duration().secs();
        let scaled_duration = if base_duration.is_finite() && base_duration > 0.0 {
            base_duration * remaining
        } else {
            0.0
        };

        if remaining <= f32::EPSILON || scaled_duration <= 0.0 {
            self.snap_to(false);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: true,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        self.phase = PresencePhase::Exiting;
        self.target_present = false;
        self.from_progress = current;
        self.elapsed = 0.0;
        self.duration = scaled_duration;
        self.easing = self.exit_token.easing();
        PresenceStepOutcome {
            keep_animating: true,
            clear_ghost: false,
            suppression: PresenceSuppressionReason::NONE,
            phase: PresencePhase::Exiting,
        }
    }

    pub fn step(
        &mut self,
        dt: f32,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceStepOutcome {
        let mut effective_suppression = suppression;
        if policy.should_snap_for(movement_category, false)
            && policy.should_snap_for(fade_category, false)
        {
            effective_suppression |= PresenceSuppressionReason::POLICY_DISABLED;
        }

        if effective_suppression.should_snap_for_target(self.target_present) {
            let was_exiting = self.phase.is_exiting();
            self.snap_to(self.target_present);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: effective_suppression.should_clear_ghost() || was_exiting,
                suppression: effective_suppression,
                phase: PresencePhase::Settled,
            };
        }

        if !self.phase.is_transitioning() {
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        if !self.duration.is_finite() || self.duration <= 0.0 {
            let was_exiting = self.phase.is_exiting();
            self.snap_to(self.target_present);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: was_exiting,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        let driver_category = if !policy.should_snap_for(movement_category, false) {
            movement_category
        } else {
            fade_category
        };
        let scaled_dt = policy.effective_dt_for(driver_category, dt);
        if scaled_dt <= 0.0 {
            return PresenceStepOutcome {
                keep_animating: true,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: self.phase,
            };
        }

        self.elapsed = (self.elapsed + scaled_dt).min(self.duration);
        if self.elapsed >= self.duration || (self.duration - self.elapsed) <= self.duration * 1e-5 {
            let was_exiting = self.phase.is_exiting();
            self.snap_to(self.target_present);
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: was_exiting,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        PresenceStepOutcome {
            keep_animating: true,
            clear_ghost: false,
            suppression: PresenceSuppressionReason::NONE,
            phase: self.phase,
        }
    }

    pub fn snap_to(&mut self, present: bool) {
        let p = if present { 1.0 } else { 0.0 };
        self.phase = PresencePhase::Settled;
        self.target_present = present;
        self.from_progress = p;
        self.elapsed = 0.0;
        self.duration = 0.0;
    }

    #[must_use]
    pub fn sample(
        &self,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
    ) -> PresenceSample {
        let target = if self.target_present { 1.0 } else { 0.0 };
        let progress = self.raw_progress();
        let movement_enabled = !policy.should_snap_for(movement_category, false);
        let fade_enabled = !policy.should_snap_for(fade_category, false);
        PresenceSample {
            phase: self.phase,
            progress,
            movement_progress: if movement_enabled { progress } else { target },
            opacity: if fade_enabled { progress } else { target },
            active: self.phase.is_transitioning(),
        }
    }

    #[must_use]
    pub fn raw_progress(&self) -> f32 {
        if !self.phase.is_transitioning() || !self.duration.is_finite() || self.duration <= 0.0 {
            return if self.target_present { 1.0 } else { 0.0 };
        }
        let target = if self.target_present { 1.0 } else { 0.0 };
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        if t <= 0.0 {
            return self.from_progress;
        }
        if t >= 1.0 {
            return target;
        }
        let eased = self.easing.sample(t);
        (self.from_progress + (target - self.from_progress) * eased).clamp(0.0, 1.0)
    }

    #[inline]
    #[must_use]
    pub const fn phase(&self) -> PresencePhase {
        self.phase
    }

    #[inline]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.phase.is_transitioning()
    }

    #[inline]
    #[must_use]
    pub const fn is_settled(&self) -> bool {
        self.phase.is_settled()
    }

    #[inline]
    #[must_use]
    pub const fn target_present(&self) -> bool {
        self.target_present
    }

    #[inline]
    #[must_use]
    pub const fn ghost_policy(&self) -> GhostPolicy {
        self.ghost_policy
    }

    #[inline]
    #[must_use]
    pub const fn duration_secs(&self) -> f32 {
        self.duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::CategoryMotionPolicy;

    #[test]
    fn phase_helpers_and_no_double_image_invariant() {
        assert!(PresencePhase::Entering.is_entering());
        assert!(PresencePhase::Entering.is_transitioning());
        assert!(!PresencePhase::Entering.is_settled());

        assert!(PresencePhase::Settled.is_settled());
        assert!(!PresencePhase::Settled.is_transitioning());

        assert!(PresencePhase::Exiting.is_exiting());
        assert!(PresencePhase::Exiting.is_transitioning());

        assert!(satisfies_no_double_image(false, false));
        assert!(satisfies_no_double_image(true, false));
        assert!(satisfies_no_double_image(false, true));
        assert!(!satisfies_no_double_image(true, true));
    }

    #[test]
    fn suppression_bitmask_covers_all_reasons_and_clears_ghost() {
        let all_reasons = [
            PresenceSuppressionReason::COLD_START,
            PresenceSuppressionReason::SCOPED_FREEZE,
            PresenceSuppressionReason::RESIZE,
            PresenceSuppressionReason::VIRTUAL_REUSE,
            PresenceSuppressionReason::DATASET_EPOCH_CHANGE,
            PresenceSuppressionReason::DRAG_PREEMPT,
            PresenceSuppressionReason::POLICY_DISABLED,
            PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE,
        ];

        assert!(PresenceSuppressionReason::NONE.is_empty());
        assert!(!PresenceSuppressionReason::NONE.should_clear_ghost());
        assert!(!PresenceSuppressionReason::NONE.suppresses_enter());
        assert!(!PresenceSuppressionReason::NONE.suppresses_exit());

        assert!(PresenceSuppressionReason::COLD_START.suppresses_enter());
        assert!(!PresenceSuppressionReason::COLD_START.suppresses_exit());
        assert!(PresenceSuppressionReason::COLD_START.should_clear_ghost());

        let policy = MotionPolicy::normal();
        for reason in all_reasons {
            assert!(reason.any());
            assert!(reason.should_clear_ghost());
            assert!(reason.suppresses_enter());

            let mut motion = PresenceMotion::settled(false, PresenceMotionOptions::default());
            let enter = motion.reverse_to_enter(
                MotionCategory::Movement,
                MotionCategory::SurfaceFade,
                policy,
                reason,
            );
            assert!(!enter.keep_animating);
            assert!(enter.clear_ghost);
            assert_eq!(enter.phase, PresencePhase::Settled);
            assert!(motion.target_present());
            assert_eq!(motion.raw_progress(), 1.0);
        }

        let mut combined = PresenceSuppressionReason::RESIZE;
        combined |= PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE;
        assert!(combined.contains(PresenceSuppressionReason::RESIZE));
        assert!(combined.contains(PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE));
        assert!(!combined.contains(PresenceSuppressionReason::DRAG_PREEMPT));
        assert_eq!(
            (combined & PresenceSuppressionReason::RESIZE),
            PresenceSuppressionReason::RESIZE
        );
        combined.remove(PresenceSuppressionReason::RESIZE);
        assert!(!combined.contains(PresenceSuppressionReason::RESIZE));
    }

    #[test]
    fn ghost_policy_variants_match_contract() {
        assert!(GhostPolicy::Snapshot.allows_ghost());
        assert!(GhostPolicy::Snapshot.captures_primitives());

        assert!(GhostPolicy::ShellPlaceholder.allows_ghost());
        assert!(!GhostPolicy::ShellPlaceholder.captures_primitives());

        assert!(!GhostPolicy::Suppress.allows_ghost());
        assert!(!GhostPolicy::Suppress.captures_primitives());

        let policy = MotionPolicy::normal();
        let mut suppressed = PresenceMotion::settled(
            true,
            PresenceMotionOptions::popup_slide(GhostPolicy::Suppress),
        );
        let outcome = suppressed.reverse_to_exit(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(!outcome.keep_animating);
        assert!(outcome.clear_ghost);
        assert_eq!(outcome.phase, PresencePhase::Settled);
        assert!(!suppressed.target_present());
        assert_eq!(suppressed.raw_progress(), 0.0);
    }

    #[test]
    fn mid_flight_reversal_is_continuous_with_zero_jump() {
        let policy = MotionPolicy::normal();
        let options = PresenceMotionOptions::popup_slide(GhostPolicy::Snapshot);
        let mut motion = PresenceMotion::settled(false, options);

        let enter = motion.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(enter.keep_animating);
        assert!(enter.clear_ghost);
        assert_eq!(enter.phase, PresencePhase::Entering);

        let step_in = motion.step(
            0.04,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(step_in.keep_animating);
        let before_exit = motion.raw_progress();
        assert!(before_exit > 0.2 && before_exit < 0.95);

        let exit = motion.reverse_to_exit(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(exit.keep_animating);
        assert_eq!(exit.phase, PresencePhase::Exiting);
        let after_exit = motion.raw_progress();
        assert!((before_exit - after_exit).abs() < 1e-6);

        let step_out = motion.step(
            0.03,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(step_out.keep_animating);
        let before_reenter = motion.raw_progress();
        assert!(before_reenter > 0.0 && before_reenter < before_exit);

        let reenter = motion.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(reenter.keep_animating);
        assert!(reenter.clear_ghost);
        assert_eq!(reenter.phase, PresencePhase::Entering);
        let after_reenter = motion.raw_progress();
        assert!((before_reenter - after_reenter).abs() < 1e-6);

        let settled = motion.step(
            0.5,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(!settled.keep_animating);
        assert_eq!(settled.phase, PresencePhase::Settled);
        assert_eq!(motion.raw_progress(), 1.0);
    }

    #[test]
    fn orthogonal_movement_and_fade_category_gating() {
        let options = PresenceMotionOptions::popup_slide(GhostPolicy::Snapshot);

        let no_movement = MotionPolicy::normal().with_category(
            MotionCategory::Movement,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut m1 = PresenceMotion::settled(false, options);
        let o1 = m1.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            no_movement,
            PresenceSuppressionReason::NONE,
        );
        assert!(o1.keep_animating);
        let s1 = m1.sample(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            no_movement,
        );
        assert_eq!(s1.movement_progress, 1.0);
        assert_eq!(s1.opacity, 0.0);

        let no_fade = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut m2 = PresenceMotion::settled(false, options);
        let o2 = m2.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            no_fade,
            PresenceSuppressionReason::NONE,
        );
        assert!(o2.keep_animating);
        let s2 = m2.sample(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            no_fade,
        );
        assert_eq!(s2.movement_progress, 0.0);
        assert_eq!(s2.opacity, 1.0);

        let both_off = no_movement.with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut m3 = PresenceMotion::settled(false, options);
        let o3 = m3.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            both_off,
            PresenceSuppressionReason::NONE,
        );
        assert!(!o3.keep_animating);
        assert!(o3.clear_ghost);
        assert_eq!(o3.suppression, PresenceSuppressionReason::POLICY_DISABLED);
        assert_eq!(m3.raw_progress(), 1.0);

        let mut m4 = PresenceMotion::settled(false, options);
        let o4 = m4.reverse_to_enter(
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            MotionPolicy::reduced(),
            PresenceSuppressionReason::NONE,
        );
        assert!(!o4.keep_animating);
        assert!(o4.clear_ghost);
        assert_eq!(o4.suppression, PresenceSuppressionReason::POLICY_DISABLED);
        assert_eq!(m4.raw_progress(), 1.0);
    }
}
