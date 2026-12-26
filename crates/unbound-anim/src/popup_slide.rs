use unbound_math::{Rect, Vec2};

use crate::presence::{PresencePhase, PresenceStepOutcome, PresenceSuppressionReason};
use crate::tokens::{EasingToken, MotionCategory, MotionPolicy, MotionToken};

pub const POPUP_SLIDE_BASE_OFFSET_DP: f32 = 12.0;

pub const POPUP_SLIDE_MAX_HEIGHT_RATIO: f32 = 0.25;

pub const POPUP_SLIDE_SHADOW_BLEED_DP: f32 = 32.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SlideEdge {
    #[default]
    FromTop,
    FromBottom,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PopupSlideSample {
    pub progress: f32,
    pub offset: Vec2,
    pub opacity: f32,
    pub clip_rect: Option<Rect>,
}

#[inline]
#[must_use]
pub fn clamped_slide_distance(panel_height: f32) -> f32 {
    if !panel_height.is_finite() || panel_height <= 0.0 {
        return 0.0;
    }
    POPUP_SLIDE_BASE_OFFSET_DP.min(panel_height * POPUP_SLIDE_MAX_HEIGHT_RATIO)
}

#[inline]
#[must_use]
pub fn shadow_safe_clip_rect(panel_rect: Rect, edge: SlideEdge) -> Rect {
    let bleed = POPUP_SLIDE_SHADOW_BLEED_DP;
    let ox = if panel_rect.origin.x.is_finite() {
        panel_rect.origin.x
    } else {
        0.0
    };
    let oy = if panel_rect.origin.y.is_finite() {
        panel_rect.origin.y
    } else {
        0.0
    };
    let width = if panel_rect.size.x.is_finite() {
        panel_rect.size.x.max(0.0)
    } else {
        0.0
    };
    let height = if panel_rect.size.y.is_finite() {
        panel_rect.size.y.max(0.0)
    } else {
        0.0
    };
    match edge {
        SlideEdge::FromTop => Rect::new(ox - bleed, oy, width + bleed * 2.0, height + bleed),
        SlideEdge::FromBottom => {
            Rect::new(ox - bleed, oy - bleed, width + bleed * 2.0, height + bleed)
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PopupSlideMotion {
    edge: SlideEdge,
    category: MotionCategory,
    phase: PresencePhase,
    target_present: bool,
    from_progress: f32,
    elapsed: f32,
    duration: f32,
    easing: EasingToken,
    enter_token: MotionToken,
    exit_token: MotionToken,
    active: bool,
}

impl PopupSlideMotion {
    #[must_use]
    pub fn start(edge: SlideEdge, category: MotionCategory, policy: MotionPolicy) -> Self {
        Self::with_token(edge, MotionToken::PopupSlideEnter, category, policy)
    }

    #[must_use]
    pub fn start_exit(edge: SlideEdge, category: MotionCategory, policy: MotionPolicy) -> Self {
        let mut motion = Self::settled(edge, true, category);
        let _ = motion.reverse_to_exit(category, policy);
        motion
    }

    #[must_use]
    pub fn settled(edge: SlideEdge, present: bool, category: MotionCategory) -> Self {
        let p = if present { 1.0 } else { 0.0 };
        Self {
            edge,
            category,
            phase: PresencePhase::Settled,
            target_present: present,
            from_progress: p,
            elapsed: 0.0,
            duration: 0.0,
            easing: if present {
                MotionToken::PopupSlideEnter.easing()
            } else {
                MotionToken::PopupSlideExit.easing()
            },
            enter_token: MotionToken::PopupSlideEnter,
            exit_token: MotionToken::PopupSlideExit,
            active: false,
        }
    }

    #[must_use]
    pub fn with_token(
        edge: SlideEdge,
        token: MotionToken,
        category: MotionCategory,
        policy: MotionPolicy,
    ) -> Self {
        let duration = token.duration().secs();
        let snap =
            policy.should_snap_for(category, false) || !duration.is_finite() || duration <= 0.0;
        let clean_duration = if duration.is_finite() && duration > 0.0 {
            duration
        } else {
            0.0
        };
        Self {
            edge,
            category,
            phase: if snap {
                PresencePhase::Settled
            } else {
                PresencePhase::Entering
            },
            target_present: true,
            from_progress: if snap { 1.0 } else { 0.0 },
            elapsed: if snap { clean_duration } else { 0.0 },
            duration: clean_duration,
            easing: token.easing(),
            enter_token: token,
            exit_token: MotionToken::PopupSlideExit,
            active: !snap,
        }
    }

    pub fn reverse_to_exit(&mut self, category: MotionCategory, policy: MotionPolicy) -> bool {
        self.category = category;
        if policy.should_snap_for(category, false) {
            self.snap_to_hidden();
            return false;
        }
        if !self.target_present && !self.phase.is_entering() {
            return self.active;
        }

        let current = self.eased_progress();
        let base_duration = self.exit_token.duration().secs();
        let scaled_duration = if base_duration.is_finite() && base_duration > 0.0 {
            base_duration * current.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if current <= f32::EPSILON || scaled_duration <= 0.0 {
            self.snap_to_hidden();
            return false;
        }

        self.phase = PresencePhase::Exiting;
        self.target_present = false;
        self.from_progress = current.clamp(0.0, 1.0);
        self.elapsed = 0.0;
        self.duration = scaled_duration;
        self.easing = self.exit_token.easing();
        self.active = true;
        true
    }

    pub fn reverse_to_enter(&mut self, category: MotionCategory, policy: MotionPolicy) -> bool {
        self.category = category;
        if policy.should_snap_for(category, false) {
            self.snap_to_end();
            return false;
        }
        if self.target_present && !self.phase.is_exiting() {
            return self.active;
        }

        let current = self.eased_progress();
        let remaining = (1.0 - current).clamp(0.0, 1.0);
        let base_duration = self.enter_token.duration().secs();
        let scaled_duration = if base_duration.is_finite() && base_duration > 0.0 {
            base_duration * remaining
        } else {
            0.0
        };
        if remaining <= f32::EPSILON || scaled_duration <= 0.0 {
            self.snap_to_end();
            return false;
        }

        self.phase = PresencePhase::Entering;
        self.target_present = true;
        self.from_progress = current.clamp(0.0, 1.0);
        self.elapsed = 0.0;
        self.duration = scaled_duration;
        self.easing = self.enter_token.easing();
        self.active = true;
        true
    }

    pub fn step(&mut self, dt: f32, category: MotionCategory, policy: MotionPolicy) -> bool {
        self.step_with_suppression(dt, category, policy, PresenceSuppressionReason::NONE)
            .keep_animating
    }

    pub fn step_with_suppression(
        &mut self,
        dt: f32,
        category: MotionCategory,
        policy: MotionPolicy,
        suppression: PresenceSuppressionReason,
    ) -> PresenceStepOutcome {
        self.category = category;
        let mut effective_suppression = suppression;
        if policy.should_snap_for(category, false) {
            effective_suppression |= PresenceSuppressionReason::POLICY_DISABLED;
        }
        if effective_suppression.should_snap_for_target(self.target_present) {
            let was_exiting = self.phase.is_exiting();
            self.snap_to_target();
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: effective_suppression.should_clear_ghost() || was_exiting,
                suppression: effective_suppression,
                phase: PresencePhase::Settled,
            };
        }

        if !self.active {
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }
        if !self.duration.is_finite() || self.duration <= 0.0 {
            let was_exiting = self.phase.is_exiting();
            self.snap_to_target();
            return PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: was_exiting,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            };
        }

        let scaled_dt = policy.effective_dt_for(category, dt);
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
            self.snap_to_target();
            PresenceStepOutcome {
                keep_animating: false,
                clear_ghost: was_exiting,
                suppression: PresenceSuppressionReason::NONE,
                phase: PresencePhase::Settled,
            }
        } else {
            PresenceStepOutcome {
                keep_animating: true,
                clear_ghost: false,
                suppression: PresenceSuppressionReason::NONE,
                phase: self.phase,
            }
        }
    }

    pub fn snap_to_end(&mut self) {
        self.target_present = true;
        self.from_progress = 1.0;
        self.elapsed = self.duration.max(0.0);
        self.phase = PresencePhase::Settled;
        self.active = false;
    }

    pub fn snap_to_hidden(&mut self) {
        self.target_present = false;
        self.from_progress = 0.0;
        self.elapsed = self.duration.max(0.0);
        self.phase = PresencePhase::Settled;
        self.active = false;
    }

    fn snap_to_target(&mut self) {
        if self.target_present {
            self.snap_to_end();
        } else {
            self.snap_to_hidden();
        }
    }

    pub fn set_edge(&mut self, edge: SlideEdge) {
        self.edge = edge;
    }

    #[must_use]
    pub fn linear_progress(&self) -> f32 {
        if !self.active || !self.duration.is_finite() || self.duration <= 0.0 {
            return 1.0;
        }
        (self.elapsed / self.duration).clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn eased_progress(&self) -> f32 {
        if !self.active {
            return if self.target_present { 1.0 } else { 0.0 };
        }
        let target = if self.target_present { 1.0 } else { 0.0 };
        let t = self.linear_progress();
        if t <= 0.0 {
            return self.from_progress;
        }
        if t >= 1.0 {
            return target;
        }
        let eased = self.easing.sample(t);
        (self.from_progress + (target - self.from_progress) * eased).clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn opacity(&self) -> f32 {
        self.eased_progress()
    }

    #[must_use]
    pub fn offset(&self, panel_height: f32) -> Vec2 {
        if !self.active && self.target_present {
            return Vec2::ZERO;
        }
        let distance = clamped_slide_distance(panel_height);
        let remaining = 1.0 - self.eased_progress();
        let dy = match self.edge {
            SlideEdge::FromTop => -distance * remaining,
            SlideEdge::FromBottom => distance * remaining,
        };
        let clean_dy = if dy == 0.0 { 0.0 } else { dy };
        Vec2::new(0.0, clean_dy)
    }

    #[must_use]
    pub fn clip_rect(&self, panel_rect: Rect) -> Option<Rect> {
        if !self.active {
            return None;
        }
        Some(shadow_safe_clip_rect(panel_rect, self.edge))
    }

    #[must_use]
    pub fn sample(&self, panel_rect: Rect) -> PopupSlideSample {
        if !self.active {
            let target = if self.target_present { 1.0 } else { 0.0 };
            let distance = clamped_slide_distance(panel_rect.height());
            let dy = if self.target_present {
                0.0
            } else {
                match self.edge {
                    SlideEdge::FromTop => -distance,
                    SlideEdge::FromBottom => distance,
                }
            };
            return PopupSlideSample {
                progress: target,
                offset: Vec2::new(0.0, if dy == 0.0 { 0.0 } else { dy }),
                opacity: target,
                clip_rect: None,
            };
        }
        let progress = self.eased_progress();
        let distance = clamped_slide_distance(panel_rect.height());
        let remaining = 1.0 - progress;
        let dy = match self.edge {
            SlideEdge::FromTop => -distance * remaining,
            SlideEdge::FromBottom => distance * remaining,
        };
        let clean_dy = if dy == 0.0 { 0.0 } else { dy };
        PopupSlideSample {
            progress,
            offset: Vec2::new(0.0, clean_dy),
            opacity: progress,
            clip_rect: Some(shadow_safe_clip_rect(panel_rect, self.edge)),
        }
    }

    #[must_use]
    pub fn sample_with_categories(
        &self,
        panel_rect: Rect,
        movement_category: MotionCategory,
        fade_category: MotionCategory,
        policy: MotionPolicy,
    ) -> PopupSlideSample {
        let base = self.sample(panel_rect);
        let target = if self.target_present { 1.0 } else { 0.0 };
        let movement_enabled = !policy.should_snap_for(movement_category, false);
        let fade_enabled = !policy.should_snap_for(fade_category, false);
        let distance = clamped_slide_distance(panel_rect.height());
        let target_offset_y = if self.target_present {
            0.0
        } else {
            match self.edge {
                SlideEdge::FromTop => -distance,
                SlideEdge::FromBottom => distance,
            }
        };
        PopupSlideSample {
            progress: base.progress,
            offset: if movement_enabled {
                base.offset
            } else {
                Vec2::new(
                    0.0,
                    if target_offset_y == 0.0 {
                        0.0
                    } else {
                        target_offset_y
                    },
                )
            },
            opacity: if fade_enabled { base.opacity } else { target },
            clip_rect: if movement_enabled {
                base.clip_rect
            } else {
                None
            },
        }
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    #[must_use]
    pub const fn is_settled(&self) -> bool {
        !self.active
    }

    #[must_use]
    pub const fn phase(&self) -> PresencePhase {
        self.phase
    }

    #[must_use]
    pub const fn target_present(&self) -> bool {
        self.target_present
    }

    #[must_use]
    pub const fn edge(&self) -> SlideEdge {
        self.edge
    }

    #[must_use]
    pub const fn category(&self) -> MotionCategory {
        self.category
    }

    #[must_use]
    pub const fn duration_secs(&self) -> f32 {
        self.duration
    }

    #[must_use]
    pub const fn easing(&self) -> EasingToken {
        self.easing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{CategoryMotionPolicy, DurationToken};

    #[test]
    fn from_top_samples_t0_mid_and_settled_correctly() {
        let policy = MotionPolicy::normal();
        let panel_rect = Rect::new(100.0, 200.0, 240.0, 180.0);
        let mut motion =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, policy);

        assert!(motion.is_active());
        assert!(!motion.is_settled());
        assert_eq!(motion.duration_secs(), DurationToken::PopupSlide.secs());
        assert_eq!(motion.easing(), EasingToken::Decelerate);

        let s0 = motion.sample(panel_rect);
        assert_eq!(s0.progress, 0.0);
        assert_eq!(s0.opacity, 0.0);
        assert_eq!(s0.offset, Vec2::new(0.0, -12.0));
        assert_eq!(s0.clip_rect, Some(Rect::new(68.0, 200.0, 304.0, 212.0)));

        assert!(motion.step(0.075, MotionCategory::Movement, policy));
        assert!(motion.is_active());
        let s_mid = motion.sample(panel_rect);
        let expected_eased = EasingToken::Decelerate.sample(0.5);
        assert!((motion.linear_progress() - 0.5).abs() < 1e-5);
        assert!((s_mid.progress - expected_eased).abs() < 1e-5);
        assert!(s_mid.progress > 0.5 && s_mid.progress < 1.0);
        assert!((s_mid.opacity - expected_eased).abs() < 1e-5);
        assert!(s_mid.offset.y > -12.0 && s_mid.offset.y < 0.0);
        assert!((s_mid.offset.y - (-12.0 * (1.0 - expected_eased))).abs() < 1e-4);
        assert_eq!(s_mid.clip_rect, Some(Rect::new(68.0, 200.0, 304.0, 212.0)));

        assert!(!motion.step(0.075, MotionCategory::Movement, policy));
        assert!(!motion.is_active());
        assert!(motion.is_settled());
        let s1 = motion.sample(panel_rect);
        assert_eq!(s1.progress, 1.0);
        assert_eq!(s1.opacity, 1.0);
        assert_eq!(s1.offset, Vec2::ZERO);
        assert_eq!(s1.clip_rect, None);

        assert!(!motion.step(0.016, MotionCategory::Movement, policy));
    }

    #[test]
    fn from_bottom_mirrors_offset_and_anchors_bottom_clip_edge() {
        let policy = MotionPolicy::normal();
        let panel_rect = Rect::new(50.0, 120.0, 200.0, 100.0);
        let mut motion =
            PopupSlideMotion::start(SlideEdge::FromBottom, MotionCategory::Movement, policy);

        let s0 = motion.sample(panel_rect);
        assert_eq!(s0.offset, Vec2::new(0.0, 12.0));
        assert_eq!(s0.opacity, 0.0);
        let clip = s0.clip_rect.expect("active motion must produce clip rect");
        assert_eq!(clip, Rect::new(18.0, 88.0, 264.0, 132.0));
        assert_eq!(clip.max().y, panel_rect.max().y);
        assert_eq!(clip.origin.y, panel_rect.origin.y - 32.0);
        assert_eq!(clip.origin.x, panel_rect.origin.x - 32.0);
        assert_eq!(clip.max().x, panel_rect.max().x + 32.0);

        assert!(motion.step(0.075, MotionCategory::Movement, policy));
        let s_mid = motion.sample(panel_rect);
        assert!(s_mid.offset.y > 0.0 && s_mid.offset.y < 12.0);
        assert_eq!(s_mid.clip_rect, Some(clip));

        assert!(!motion.step(0.075, MotionCategory::Movement, policy));
        let s1 = motion.sample(panel_rect);
        assert_eq!(s1.offset, Vec2::ZERO);
        assert_eq!(s1.opacity, 1.0);
        assert_eq!(s1.clip_rect, None);
    }

    #[test]
    fn small_panel_height_clamps_slide_distance_to_quarter_height() {
        assert_eq!(clamped_slide_distance(200.0), 12.0);
        assert_eq!(clamped_slide_distance(48.0), 12.0);
        assert_eq!(clamped_slide_distance(32.0), 8.0);
        assert_eq!(clamped_slide_distance(20.0), 5.0);
        assert_eq!(clamped_slide_distance(0.0), 0.0);
        assert_eq!(clamped_slide_distance(-16.0), 0.0);
        assert_eq!(clamped_slide_distance(f32::NAN), 0.0);
        assert_eq!(clamped_slide_distance(f32::INFINITY), 0.0);

        let policy = MotionPolicy::normal();
        let small_rect = Rect::new(10.0, 20.0, 120.0, 24.0);

        let top = PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, policy);
        assert_eq!(top.sample(small_rect).offset, Vec2::new(0.0, -6.0));

        let bottom =
            PopupSlideMotion::start(SlideEdge::FromBottom, MotionCategory::Movement, policy);
        assert_eq!(bottom.sample(small_rect).offset, Vec2::new(0.0, 6.0));
    }

    #[test]
    fn motion_policy_snap_rules_collapse_to_settled_on_first_frame() {
        let panel_rect = Rect::new(40.0, 60.0, 180.0, 140.0);

        let disabled = MotionPolicy::disabled();
        let m_disabled =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, disabled);
        assert!(!m_disabled.is_active());
        assert!(m_disabled.is_settled());
        let s_disabled = m_disabled.sample(panel_rect);
        assert_eq!(s_disabled.progress, 1.0);
        assert_eq!(s_disabled.offset, Vec2::ZERO);
        assert_eq!(s_disabled.opacity, 1.0);
        assert_eq!(s_disabled.clip_rect, None);

        let reduced = MotionPolicy::reduced();
        let m_reduced =
            PopupSlideMotion::start(SlideEdge::FromBottom, MotionCategory::Movement, reduced);
        assert!(!m_reduced.is_active());
        assert_eq!(m_reduced.sample(panel_rect), s_disabled);

        let no_movement = MotionPolicy::normal().with_category(
            MotionCategory::Movement,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let m_no_move =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, no_movement);
        assert!(!m_no_move.is_active());
        assert_eq!(m_no_move.sample(panel_rect), s_disabled);

        let no_fade = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut m_move =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, no_fade);
        assert!(m_move.is_active());
        assert_eq!(m_move.sample(panel_rect).offset, Vec2::new(0.0, -12.0));
        assert!(m_move.step(0.075, MotionCategory::Movement, no_fade));
        assert!(!m_move.step(0.075, MotionCategory::Movement, no_fade));
        assert!(m_move.is_settled());

        let mut mid_snap = PopupSlideMotion::start(
            SlideEdge::FromTop,
            MotionCategory::Movement,
            MotionPolicy::normal(),
        );
        assert!(mid_snap.step(0.05, MotionCategory::Movement, MotionPolicy::normal()));
        assert!(!mid_snap.step(0.016, MotionCategory::Movement, MotionPolicy::reduced()));
        assert!(mid_snap.is_settled());
        assert_eq!(mid_snap.sample(panel_rect), s_disabled);
    }

    #[test]
    fn speed_scale_half_and_double_adjust_convergence_duration() {
        let half_speed = MotionPolicy::new(false, 0.5);
        let mut slow =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, half_speed);
        assert!(slow.step(0.15, MotionCategory::Movement, half_speed));
        assert!((slow.linear_progress() - 0.5).abs() < 1e-5);
        assert!(slow.is_active());
        assert!(!slow.step(0.15, MotionCategory::Movement, half_speed));
        assert!(slow.is_settled());
        assert_eq!(slow.linear_progress(), 1.0);

        let double_speed = MotionPolicy::new(false, 2.0);
        let mut fast = PopupSlideMotion::start(
            SlideEdge::FromBottom,
            MotionCategory::Movement,
            double_speed,
        );
        assert!(fast.step(0.0375, MotionCategory::Movement, double_speed));
        assert!((fast.linear_progress() - 0.5).abs() < 1e-5);
        assert!(fast.is_active());
        assert!(!fast.step(0.0375, MotionCategory::Movement, double_speed));
        assert!(fast.is_settled());
        assert_eq!(fast.linear_progress(), 1.0);
    }

    #[test]
    fn non_positive_or_non_finite_dt_does_not_advance_or_corrupt_state() {
        let policy = MotionPolicy::normal();
        let mut motion =
            PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, policy);
        assert!(motion.step(0.0, MotionCategory::Movement, policy));
        assert!(motion.step(-0.05, MotionCategory::Movement, policy));
        assert!(motion.step(f32::NAN, MotionCategory::Movement, policy));
        assert_eq!(motion.linear_progress(), 0.0);
        assert!(motion.is_active());
    }

    #[test]
    fn exit_uses_popup_slide_exit_token_and_reaches_hidden_settled_state() {
        let policy = MotionPolicy::normal();
        let panel_rect = Rect::new(100.0, 200.0, 240.0, 180.0);
        let mut motion =
            PopupSlideMotion::start_exit(SlideEdge::FromTop, MotionCategory::Movement, policy);

        assert!(motion.is_active());
        assert_eq!(motion.phase(), PresencePhase::Exiting);
        assert!(!motion.target_present());
        assert_eq!(
            motion.duration_secs(),
            MotionToken::PopupSlideExit.duration().secs()
        );
        assert_eq!(motion.easing(), EasingToken::Accelerate);

        let s0 = motion.sample(panel_rect);
        assert_eq!(s0.progress, 1.0);
        assert_eq!(s0.opacity, 1.0);
        assert_eq!(s0.offset, Vec2::ZERO);
        assert!(s0.clip_rect.is_some());

        assert!(motion.step(0.06, MotionCategory::Movement, policy));
        let s_mid = motion.sample(panel_rect);
        assert!(s_mid.progress > 0.0 && s_mid.progress < 1.0);
        assert!(s_mid.offset.y < 0.0 && s_mid.offset.y > -12.0);

        let outcome = motion.step_with_suppression(
            0.06,
            MotionCategory::Movement,
            policy,
            PresenceSuppressionReason::NONE,
        );
        assert!(!outcome.keep_animating);
        assert!(outcome.clear_ghost);
        assert_eq!(outcome.phase, PresencePhase::Settled);
        let s1 = motion.sample(panel_rect);
        assert_eq!(s1.progress, 0.0);
        assert_eq!(s1.opacity, 0.0);
        assert_eq!(s1.offset, Vec2::new(0.0, -12.0));
        assert_eq!(s1.clip_rect, None);
    }

    #[test]
    fn mid_flight_reverse_to_exit_and_reenter_has_zero_jump() {
        let policy = MotionPolicy::normal();
        let panel_rect = Rect::new(20.0, 40.0, 160.0, 120.0);
        let mut motion =
            PopupSlideMotion::start(SlideEdge::FromBottom, MotionCategory::Movement, policy);

        assert!(motion.step(0.03, MotionCategory::Movement, policy));
        let before_exit = motion.sample(panel_rect).progress;
        assert!(motion.reverse_to_exit(MotionCategory::Movement, policy));
        assert_eq!(motion.phase(), PresencePhase::Exiting);
        let after_exit = motion.sample(panel_rect).progress;
        assert!((before_exit - after_exit).abs() < 1e-6);

        assert!(motion.step(0.02, MotionCategory::Movement, policy));
        let before_reenter = motion.sample(panel_rect).progress;
        assert!(motion.reverse_to_enter(MotionCategory::Movement, policy));
        assert_eq!(motion.phase(), PresencePhase::Entering);
        let after_reenter = motion.sample(panel_rect).progress;
        assert!((before_reenter - after_reenter).abs() < 1e-6);

        assert!(!motion.step(0.3, MotionCategory::Movement, policy));
        assert_eq!(motion.phase(), PresencePhase::Settled);
        assert!(motion.target_present());
        assert_eq!(motion.sample(panel_rect).progress, 1.0);
    }

    #[test]
    fn suppression_and_orthogonal_category_sampling() {
        let panel_rect = Rect::new(0.0, 0.0, 180.0, 120.0);
        let mut motion = PopupSlideMotion::start(
            SlideEdge::FromTop,
            MotionCategory::Movement,
            MotionPolicy::normal(),
        );
        let outcome = motion.step_with_suppression(
            0.016,
            MotionCategory::Movement,
            MotionPolicy::normal(),
            PresenceSuppressionReason::RESIZE,
        );
        assert!(!outcome.keep_animating);
        assert!(outcome.clear_ghost);
        assert_eq!(outcome.phase, PresencePhase::Settled);
        assert_eq!(outcome.suppression, PresenceSuppressionReason::RESIZE);

        let no_fade = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let active = PopupSlideMotion::start(SlideEdge::FromTop, MotionCategory::Movement, no_fade);
        let sample = active.sample_with_categories(
            panel_rect,
            MotionCategory::Movement,
            MotionCategory::SurfaceFade,
            no_fade,
        );
        assert_eq!(sample.offset, Vec2::new(0.0, -12.0));
        assert!(sample.clip_rect.is_some());
        assert_eq!(sample.opacity, 1.0);
    }

    #[test]
    fn shadow_safe_clip_rect_sanitizes_non_finite_panel_geometry() {
        let bad = Rect::new(f32::NAN, f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        let clip = shadow_safe_clip_rect(bad, SlideEdge::FromTop);
        assert!(clip.origin.x.is_finite());
        assert!(clip.origin.y.is_finite());
        assert!(clip.size.x.is_finite());
        assert!(clip.size.y.is_finite());
        assert_eq!(
            clip,
            Rect::new(
                -POPUP_SLIDE_SHADOW_BLEED_DP,
                0.0,
                POPUP_SLIDE_SHADOW_BLEED_DP * 2.0,
                POPUP_SLIDE_SHADOW_BLEED_DP,
            )
        );
    }
}
