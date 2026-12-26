use std::time::Duration;

use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_math::Vec2;

pub const DEFAULT_IDLE_AUTO_HIDE_DELAY_MS: u32 = 2500;

pub const DEFAULT_IDLE_FADE_OUT_MS: u32 = 250;

pub const DEFAULT_IDLE_FADE_IN_MS: u32 = 120;

pub const DEFAULT_IDLE_MOVE_DEADZONE_DP: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IdleAutoHideConfig {
    pub enabled: bool,
    pub idle_delay_ms: u32,
    pub fade_out_ms: u32,
    pub fade_in_ms: u32,
    pub move_deadzone_dp: f32,
    pub hide_cursor: bool,
}

impl Default for IdleAutoHideConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_delay_ms: DEFAULT_IDLE_AUTO_HIDE_DELAY_MS,
            fade_out_ms: DEFAULT_IDLE_FADE_OUT_MS,
            fade_in_ms: DEFAULT_IDLE_FADE_IN_MS,
            move_deadzone_dp: DEFAULT_IDLE_MOVE_DEADZONE_DP,
            hide_cursor: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum IdleAutoHidePhase {
    #[default]
    Visible,
    FadingOut,
    Hidden,
    FadingIn,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdleAutoHideSuppressors {
    pub hovering_chrome: bool,
    pub popup_open: bool,
    pub dragging: bool,
    pub text_focused: bool,
    pub custom_suppressed: bool,
}

impl IdleAutoHideSuppressors {
    #[must_use]
    pub const fn any(self) -> bool {
        self.hovering_chrome
            || self.popup_open
            || self.dragging
            || self.text_focused
            || self.custom_suppressed
    }

    #[must_use]
    pub const fn is_blocking(self) -> bool {
        self.popup_open || self.text_focused
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct IdleAutoHideController {
    config: IdleAutoHideConfig,
    phase: IdleAutoHidePhase,
    opacity: f32,
    idle_elapsed_sec: f32,
    last_wake_pos: Option<Vec2>,
    suppressors: IdleAutoHideSuppressors,
    force_hidden: bool,
}

impl Default for IdleAutoHideController {
    fn default() -> Self {
        Self::new(IdleAutoHideConfig::default())
    }
}

impl IdleAutoHideController {
    #[must_use]
    pub fn new(config: IdleAutoHideConfig) -> Self {
        Self {
            config: sanitize_config(config),
            phase: IdleAutoHidePhase::Visible,
            opacity: 1.0,
            idle_elapsed_sec: 0.0,
            last_wake_pos: None,
            suppressors: IdleAutoHideSuppressors::default(),
            force_hidden: false,
        }
    }

    #[must_use]
    pub const fn config(&self) -> IdleAutoHideConfig {
        self.config
    }

    pub fn set_config(&mut self, config: IdleAutoHideConfig, policy: MotionPolicy) {
        self.config = sanitize_config(config);
        if self.effective_force_hidden() {
            self.enter_force_hidden(policy);
            return;
        }
        if !self.config.enabled {
            self.force_visible();
        } else if policy.should_snap_for(MotionCategory::SurfaceFade, false) {
            match self.phase {
                IdleAutoHidePhase::FadingOut => {
                    self.phase = IdleAutoHidePhase::Hidden;
                    self.opacity = 0.0;
                }
                IdleAutoHidePhase::FadingIn => {
                    self.force_visible();
                }
                IdleAutoHidePhase::Visible | IdleAutoHidePhase::Hidden => {}
            }
        }
    }

    pub fn set_suppressors(&mut self, suppressors: IdleAutoHideSuppressors, policy: MotionPolicy) {
        self.suppressors = suppressors;
        if self.suppressors.is_blocking() {
            self.idle_elapsed_sec = 0.0;
            self.wake(policy);
        } else if self.force_hidden {
            self.enter_force_hidden(policy);
        } else if self.suppressors.any() {
            self.idle_elapsed_sec = 0.0;
            self.wake(policy);
        }
    }

    #[must_use]
    pub const fn suppressors(&self) -> IdleAutoHideSuppressors {
        self.suppressors
    }

    pub fn set_force_hidden(&mut self, force_hidden: bool, policy: MotionPolicy) {
        self.force_hidden = force_hidden;
        if self.force_hidden {
            if self.suppressors.is_blocking() {
                self.idle_elapsed_sec = 0.0;
                self.wake(policy);
            } else {
                self.enter_force_hidden(policy);
            }
            return;
        }

        if !self.config.enabled {
            self.force_visible();
        } else if self.suppressors.any() {
            self.idle_elapsed_sec = 0.0;
            self.wake(policy);
        }
    }

    #[must_use]
    pub const fn is_force_hidden(&self) -> bool {
        self.force_hidden
    }

    pub fn on_pointer_move(&mut self, pos: Vec2, policy: MotionPolicy) -> bool {
        if !pos.x.is_finite() || !pos.y.is_finite() {
            return false;
        }
        if self.effective_force_hidden() {
            self.last_wake_pos = Some(pos);
            return false;
        }
        let deadzone = self.config.move_deadzone_dp;
        if let Some(anchor) = self.last_wake_pos {
            let delta = pos - anchor;
            if delta.x * delta.x + delta.y * delta.y < deadzone * deadzone {
                return false;
            }
        }
        self.last_wake_pos = Some(pos);
        self.idle_elapsed_sec = 0.0;
        self.wake(policy);
        true
    }

    pub fn on_pointer_click(&mut self, pos: Vec2, policy: MotionPolicy) {
        if pos.x.is_finite() && pos.y.is_finite() {
            self.last_wake_pos = Some(pos);
        }
        if self.effective_force_hidden() {
            return;
        }
        self.idle_elapsed_sec = 0.0;
        self.wake(policy);
    }

    pub fn reset_idle_timer(&mut self, policy: MotionPolicy) {
        if self.effective_force_hidden() {
            return;
        }
        self.idle_elapsed_sec = 0.0;
        self.wake(policy);
    }

    pub fn tick(&mut self, dt_sec: f32, policy: MotionPolicy) -> bool {
        let dt = if dt_sec.is_finite() && dt_sec > 0.0 {
            dt_sec
        } else {
            0.0
        };
        let snap_fade = policy.should_snap_for(MotionCategory::SurfaceFade, false);
        let fade_dt = policy.effective_dt_for(MotionCategory::SurfaceFade, dt);

        if self.effective_force_hidden() {
            let prev_phase = self.phase;
            let prev_opacity = self.opacity;
            self.idle_elapsed_sec = 0.0;
            match self.phase {
                IdleAutoHidePhase::Hidden => {
                    self.opacity = 0.0;
                }
                IdleAutoHidePhase::Visible
                | IdleAutoHidePhase::FadingIn
                | IdleAutoHidePhase::FadingOut => {
                    if snap_fade || self.config.fade_out_ms == 0 {
                        self.phase = IdleAutoHidePhase::Hidden;
                        self.opacity = 0.0;
                    } else {
                        self.phase = IdleAutoHidePhase::FadingOut;
                        self.advance_fade_out(fade_dt);
                    }
                }
            }
            return self.phase != prev_phase || (self.opacity - prev_opacity).abs() > 1e-4;
        }

        if !self.config.enabled {
            let changed = self.phase != IdleAutoHidePhase::Visible || self.opacity < 1.0;
            self.force_visible();
            return changed;
        }

        if self.suppressors.any() {
            self.idle_elapsed_sec = 0.0;
            if self.phase == IdleAutoHidePhase::Hidden || self.phase == IdleAutoHidePhase::FadingOut
            {
                self.wake(policy);
                return true;
            }
        }

        let prev_phase = self.phase;
        let prev_opacity = self.opacity;

        match self.phase {
            IdleAutoHidePhase::Visible => {
                if !self.suppressors.any() {
                    self.idle_elapsed_sec += dt;
                    let delay_sec = (self.config.idle_delay_ms as f32) * 0.001;
                    if self.idle_elapsed_sec >= delay_sec {
                        if snap_fade || self.config.fade_out_ms == 0 {
                            self.phase = IdleAutoHidePhase::Hidden;
                            self.opacity = 0.0;
                        } else {
                            let overflow = policy.effective_dt_for(
                                MotionCategory::SurfaceFade,
                                self.idle_elapsed_sec - delay_sec,
                            );
                            self.phase = IdleAutoHidePhase::FadingOut;
                            self.advance_fade_out(overflow);
                        }
                    }
                }
            }
            IdleAutoHidePhase::FadingOut => {
                if snap_fade || self.config.fade_out_ms == 0 {
                    self.phase = IdleAutoHidePhase::Hidden;
                    self.opacity = 0.0;
                } else {
                    self.advance_fade_out(fade_dt);
                }
            }
            IdleAutoHidePhase::Hidden => {
                self.opacity = 0.0;
            }
            IdleAutoHidePhase::FadingIn => {
                if snap_fade || self.config.fade_in_ms == 0 {
                    self.phase = IdleAutoHidePhase::Visible;
                    self.opacity = 1.0;
                    self.idle_elapsed_sec = 0.0;
                } else {
                    let dur_sec = (self.config.fade_in_ms as f32) * 0.001;
                    self.opacity = (self.opacity + fade_dt / dur_sec).min(1.0);
                    if self.opacity >= 0.999 {
                        self.opacity = 1.0;
                        self.phase = IdleAutoHidePhase::Visible;
                        self.idle_elapsed_sec = 0.0;
                    }
                }
            }
        }

        self.phase != prev_phase || (self.opacity - prev_opacity).abs() > 1e-4
    }

    #[must_use]
    pub const fn opacity(&self) -> f32 {
        self.opacity
    }

    #[must_use]
    pub const fn phase(&self) -> IdleAutoHidePhase {
        self.phase
    }

    #[must_use]
    pub fn is_hit_testable(&self) -> bool {
        self.phase != IdleAutoHidePhase::Hidden && self.opacity > 0.05
    }

    #[must_use]
    pub const fn is_animating(&self) -> bool {
        matches!(
            self.phase,
            IdleAutoHidePhase::FadingOut | IdleAutoHidePhase::FadingIn
        )
    }

    #[must_use]
    pub const fn should_hide_cursor(&self) -> bool {
        self.config.enabled
            && self.config.hide_cursor
            && matches!(self.phase, IdleAutoHidePhase::Hidden)
    }

    #[must_use]
    pub fn next_wake_in(&self) -> Option<Duration> {
        if self.effective_force_hidden() {
            return match self.phase {
                IdleAutoHidePhase::Hidden => None,
                IdleAutoHidePhase::Visible
                | IdleAutoHidePhase::FadingIn
                | IdleAutoHidePhase::FadingOut => Some(Duration::ZERO),
            };
        }
        if !self.config.enabled {
            return None;
        }
        match self.phase {
            IdleAutoHidePhase::FadingOut | IdleAutoHidePhase::FadingIn => Some(Duration::ZERO),
            IdleAutoHidePhase::Hidden => None,
            IdleAutoHidePhase::Visible => {
                if self.suppressors.any() {
                    None
                } else {
                    let delay_sec = (self.config.idle_delay_ms as f32) * 0.001;
                    let remaining = (delay_sec - self.idle_elapsed_sec).max(0.0);
                    Some(Duration::from_secs_f32(remaining))
                }
            }
        }
    }

    const fn effective_force_hidden(&self) -> bool {
        self.force_hidden && !self.suppressors.is_blocking()
    }

    fn enter_force_hidden(&mut self, policy: MotionPolicy) {
        self.idle_elapsed_sec = 0.0;
        if self.phase == IdleAutoHidePhase::Hidden {
            self.opacity = 0.0;
            return;
        }
        if policy.should_snap_for(MotionCategory::SurfaceFade, false)
            || self.config.fade_out_ms == 0
        {
            self.phase = IdleAutoHidePhase::Hidden;
            self.opacity = 0.0;
        } else {
            self.phase = IdleAutoHidePhase::FadingOut;
        }
    }

    fn force_visible(&mut self) {
        self.phase = IdleAutoHidePhase::Visible;
        self.opacity = 1.0;
        self.idle_elapsed_sec = 0.0;
    }

    fn wake(&mut self, policy: MotionPolicy) {
        match self.phase {
            IdleAutoHidePhase::Visible => {
                self.opacity = 1.0;
            }
            IdleAutoHidePhase::FadingOut | IdleAutoHidePhase::Hidden => {
                if policy.should_snap_for(MotionCategory::SurfaceFade, false)
                    || self.config.fade_in_ms == 0
                {
                    self.phase = IdleAutoHidePhase::Visible;
                    self.opacity = 1.0;
                } else {
                    self.phase = IdleAutoHidePhase::FadingIn;
                }
            }
            IdleAutoHidePhase::FadingIn => {}
        }
    }

    fn advance_fade_out(&mut self, dt_sec: f32) {
        let dur_sec = (self.config.fade_out_ms as f32) * 0.001;
        self.opacity = (self.opacity - dt_sec / dur_sec).max(0.0);
        if self.opacity <= 0.001 {
            self.opacity = 0.0;
            self.phase = IdleAutoHidePhase::Hidden;
        }
    }
}

fn sanitize_config(mut config: IdleAutoHideConfig) -> IdleAutoHideConfig {
    if !config.move_deadzone_dp.is_finite() || config.move_deadzone_dp < 0.0 {
        config.move_deadzone_dp = DEFAULT_IDLE_MOVE_DEADZONE_DP;
    }
    config
}

#[cfg(test)]
mod tests {
    use super::{
        IdleAutoHideConfig, IdleAutoHideController, IdleAutoHidePhase, IdleAutoHideSuppressors,
    };
    use std::time::Duration;
    use unbound_anim::MotionPolicy;
    use unbound_math::Vec2;

    #[test]
    fn transitions_visible_to_fading_out_to_hidden_and_wakes_on_move() {
        let mut ctrl = IdleAutoHideController::default();
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert!((ctrl.opacity() - 1.0).abs() < 1e-4);
        assert!(ctrl.is_hit_testable());
        assert!(!ctrl.should_hide_cursor());

        assert!(!ctrl.tick(2.0, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        let wake = ctrl.next_wake_in().expect("scheduled wake");
        assert!(wake >= Duration::from_millis(450) && wake <= Duration::from_millis(550));

        assert!(ctrl.tick(0.6, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingOut);
        assert!(ctrl.opacity() > 0.4 && ctrl.opacity() < 0.8);
        assert_eq!(ctrl.next_wake_in(), Some(Duration::ZERO));

        assert!(ctrl.tick(0.3, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);
        assert!(!ctrl.is_hit_testable());
        assert!(ctrl.should_hide_cursor());
        assert_eq!(ctrl.next_wake_in(), None);

        assert!(ctrl.on_pointer_move(Vec2::new(100.0, 100.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingIn);
        assert!(!ctrl.should_hide_cursor());

        assert!(ctrl.tick(0.15, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.opacity(), 1.0);
    }

    #[test]
    fn move_deadzone_filters_micro_jitter_while_hidden() {
        let mut ctrl = IdleAutoHideController::default();
        ctrl.on_pointer_move(Vec2::new(200.0, 200.0), MotionPolicy::normal());
        ctrl.tick(3.0, MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        assert!(!ctrl.on_pointer_move(Vec2::new(202.0, 201.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        assert!(ctrl.on_pointer_move(Vec2::new(205.0, 200.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingIn);
    }

    #[test]
    fn suppressors_pause_countdown_and_wake_hidden_chrome() {
        let mut ctrl = IdleAutoHideController::default();
        ctrl.tick(3.0, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        ctrl.set_suppressors(
            IdleAutoHideSuppressors {
                popup_open: true,
                ..IdleAutoHideSuppressors::default()
            },
            MotionPolicy::reduced(),
        );
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.next_wake_in(), None);

        ctrl.tick(10.0, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);

        ctrl.set_suppressors(IdleAutoHideSuppressors::default(), MotionPolicy::reduced());
        assert!(ctrl.next_wake_in().is_some());
        ctrl.tick(2.6, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
    }

    #[test]
    fn reduced_motion_snaps_instantly_without_intermediate_fade() {
        let mut ctrl = IdleAutoHideController::default();
        assert!(ctrl.tick(2.5, MotionPolicy::reduced()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);

        ctrl.on_pointer_click(Vec2::new(50.0, 50.0), MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.opacity(), 1.0);
    }

    #[test]
    fn disabled_config_keeps_chrome_permanently_visible() {
        let mut ctrl = IdleAutoHideController::new(IdleAutoHideConfig {
            enabled: false,
            ..IdleAutoHideConfig::default()
        });
        assert!(!ctrl.tick(10.0, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.opacity(), 1.0);
        assert_eq!(ctrl.next_wake_in(), None);
        assert!(!ctrl.should_hide_cursor());
    }

    #[test]
    fn force_hidden_fades_out_and_reduced_motion_snaps_instantly() {
        let mut ctrl = IdleAutoHideController::default();
        assert!(!ctrl.is_force_hidden());

        ctrl.set_force_hidden(true, MotionPolicy::normal());
        assert!(ctrl.is_force_hidden());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingOut);
        assert_eq!(ctrl.next_wake_in(), Some(Duration::ZERO));

        assert!(ctrl.tick(0.1, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingOut);
        assert!(ctrl.opacity() > 0.4 && ctrl.opacity() < 0.8);
        assert_eq!(ctrl.next_wake_in(), Some(Duration::ZERO));

        assert!(ctrl.tick(0.2, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);
        assert!(!ctrl.is_hit_testable());
        assert_eq!(ctrl.next_wake_in(), None);
        assert!(!ctrl.tick(1.0, MotionPolicy::normal()));

        let mut reduced = IdleAutoHideController::default();
        reduced.set_force_hidden(true, MotionPolicy::reduced());
        assert_eq!(reduced.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(reduced.opacity(), 0.0);
        assert!(!reduced.is_hit_testable());
        assert_eq!(reduced.next_wake_in(), None);
    }

    #[test]
    fn force_hidden_blocks_wake_inputs_and_refreshes_move_anchor() {
        let mut ctrl = IdleAutoHideController::default();
        assert!(ctrl.on_pointer_move(Vec2::new(100.0, 100.0), MotionPolicy::normal()));
        ctrl.set_force_hidden(true, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        assert!(!ctrl.on_pointer_move(Vec2::new(500.0, 500.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);

        ctrl.on_pointer_click(Vec2::new(600.0, 600.0), MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        ctrl.reset_idle_timer(MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        ctrl.set_force_hidden(false, MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.next_wake_in(), None);

        assert!(!ctrl.on_pointer_move(Vec2::new(602.0, 601.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

        assert!(ctrl.on_pointer_move(Vec2::new(605.0, 600.0), MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingIn);
    }

    #[test]
    fn blocking_suppressors_override_force_hidden_and_resume_on_clear() {
        for blocking in [
            IdleAutoHideSuppressors {
                popup_open: true,
                ..IdleAutoHideSuppressors::default()
            },
            IdleAutoHideSuppressors {
                text_focused: true,
                ..IdleAutoHideSuppressors::default()
            },
        ] {
            let mut ctrl = IdleAutoHideController::default();
            ctrl.set_force_hidden(true, MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

            ctrl.set_suppressors(blocking, MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
            assert_eq!(ctrl.opacity(), 1.0);
            assert!(ctrl.is_hit_testable());

            assert!(!ctrl.tick(5.0, MotionPolicy::reduced()));
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);

            ctrl.set_suppressors(IdleAutoHideSuppressors::default(), MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
            assert_eq!(ctrl.opacity(), 0.0);
            assert_eq!(ctrl.next_wake_in(), None);
        }
    }

    #[test]
    fn general_suppressors_yield_to_force_hidden() {
        for general in [
            IdleAutoHideSuppressors {
                hovering_chrome: true,
                ..IdleAutoHideSuppressors::default()
            },
            IdleAutoHideSuppressors {
                dragging: true,
                ..IdleAutoHideSuppressors::default()
            },
            IdleAutoHideSuppressors {
                custom_suppressed: true,
                ..IdleAutoHideSuppressors::default()
            },
        ] {
            let mut ctrl = IdleAutoHideController::default();
            ctrl.set_suppressors(general, MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);

            ctrl.set_force_hidden(true, MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
            assert_eq!(ctrl.opacity(), 0.0);
            assert_eq!(ctrl.next_wake_in(), None);

            assert!(!ctrl.tick(5.0, MotionPolicy::reduced()));
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);

            ctrl.set_force_hidden(false, MotionPolicy::reduced());
            assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
            assert_eq!(ctrl.opacity(), 1.0);
        }
    }

    #[test]
    fn disabled_config_still_hides_under_force_hidden_and_restores_on_exit() {
        let disabled = IdleAutoHideConfig {
            enabled: false,
            hide_cursor: true,
            ..IdleAutoHideConfig::default()
        };
        let mut ctrl = IdleAutoHideController::new(disabled);

        ctrl.set_force_hidden(true, MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::FadingOut);
        assert_eq!(ctrl.next_wake_in(), Some(Duration::ZERO));
        assert!(ctrl.tick(0.3, MotionPolicy::normal()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);
        assert!(!ctrl.is_hit_testable());
        assert_eq!(ctrl.next_wake_in(), None);
        assert!(!ctrl.should_hide_cursor());

        ctrl.set_force_hidden(false, MotionPolicy::normal());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.opacity(), 1.0);
        assert_eq!(ctrl.next_wake_in(), None);

        let mut dynamic = IdleAutoHideController::default();
        dynamic.set_force_hidden(true, MotionPolicy::reduced());
        assert_eq!(dynamic.phase(), IdleAutoHidePhase::Hidden);
        dynamic.set_config(disabled, MotionPolicy::normal());
        assert_eq!(dynamic.phase(), IdleAutoHidePhase::Hidden);
        assert!(!dynamic.should_hide_cursor());
        dynamic.set_force_hidden(false, MotionPolicy::normal());
        assert_eq!(dynamic.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(dynamic.opacity(), 1.0);
    }

    #[test]
    fn enabled_config_stays_hidden_after_exiting_force_hidden_without_suppressors() {
        let mut ctrl = IdleAutoHideController::default();
        ctrl.on_pointer_move(Vec2::new(10.0, 10.0), MotionPolicy::reduced());
        ctrl.set_force_hidden(true, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert!(ctrl.should_hide_cursor());

        ctrl.set_force_hidden(false, MotionPolicy::reduced());
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Hidden);
        assert_eq!(ctrl.opacity(), 0.0);
        assert!(!ctrl.is_hit_testable());
        assert_eq!(ctrl.next_wake_in(), None);

        assert!(ctrl.on_pointer_move(Vec2::new(40.0, 40.0), MotionPolicy::reduced()));
        assert_eq!(ctrl.phase(), IdleAutoHidePhase::Visible);
        assert_eq!(ctrl.opacity(), 1.0);
    }
}
