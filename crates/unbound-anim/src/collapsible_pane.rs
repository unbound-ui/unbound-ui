use crate::tokens::{EasingToken, MotionCategory, MotionPolicy, MotionToken};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CollapsiblePaneTransition {
    Appear,
    Expand,
    Collapse,
}

impl CollapsiblePaneTransition {
    #[must_use]
    pub const fn motion_token(self) -> MotionToken {
        match self {
            Self::Appear => MotionToken::PageEntrance,
            Self::Expand => MotionToken::PanelResize,
            Self::Collapse => MotionToken::PanelCollapse,
        }
    }

    #[must_use]
    pub const fn category(self) -> MotionCategory {
        self.motion_token().category()
    }

    #[must_use]
    pub const fn target_progress(self) -> f32 {
        match self {
            Self::Appear | Self::Expand => 1.0,
            Self::Collapse => 0.0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CollapsiblePaneAnimator {
    from: f32,
    to: f32,
    elapsed: f32,
    duration: f32,
    easing: EasingToken,
    animating: bool,
    active_transition: Option<CollapsiblePaneTransition>,
}

impl Default for CollapsiblePaneAnimator {
    fn default() -> Self {
        Self::settled(0.0)
    }
}

impl CollapsiblePaneAnimator {
    #[must_use]
    pub fn settled(progress: f32) -> Self {
        let clean = sanitize_unit(progress);
        Self {
            from: clean,
            to: clean,
            elapsed: 0.0,
            duration: 0.0,
            easing: EasingToken::FastOutSlowIn,
            animating: false,
            active_transition: None,
        }
    }

    pub fn appear(&mut self) {
        self.trigger(CollapsiblePaneTransition::Appear);
    }

    pub fn expand(&mut self) {
        self.trigger(CollapsiblePaneTransition::Expand);
    }

    pub fn collapse(&mut self) {
        self.trigger(CollapsiblePaneTransition::Collapse);
    }

    pub fn set_expanded(&mut self, expanded: bool) {
        if expanded {
            self.expand();
        } else {
            self.collapse();
        }
    }

    pub fn trigger(&mut self, transition: CollapsiblePaneTransition) {
        let target = transition.target_progress();
        if self.animating
            && self.active_transition == Some(transition)
            && (self.to - target).abs() <= f32::EPSILON
        {
            return;
        }

        let current = self.progress();
        let distance = (target - current).abs();
        let token = transition.motion_token();
        let scaled_duration = token.duration().secs() * distance;

        if distance <= f32::EPSILON || scaled_duration <= 0.0 {
            self.from = target;
            self.to = target;
            self.elapsed = 0.0;
            self.duration = 0.0;
            self.easing = token.easing();
            self.animating = false;
            self.active_transition = None;
            return;
        }

        self.from = current;
        self.to = target;
        self.elapsed = 0.0;
        self.duration = scaled_duration;
        self.easing = token.easing();
        self.animating = true;
        self.active_transition = Some(transition);
    }

    pub fn snap_to(&mut self, value: f32) {
        let clean = sanitize_unit(value);
        self.from = clean;
        self.to = clean;
        self.elapsed = 0.0;
        self.duration = 0.0;
        self.animating = false;
        self.active_transition = None;
    }

    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        if !self.animating {
            return false;
        }

        let Some(transition) = self.active_transition else {
            self.animating = false;
            return false;
        };
        let category = transition.category();

        if policy.should_snap_for(category, false)
            || !self.duration.is_finite()
            || self.duration <= 0.0
        {
            self.settle_at_target();
            return true;
        }

        let scaled_dt = policy.effective_dt_for(category, dt);
        if scaled_dt <= 0.0 {
            return true;
        }

        self.elapsed = (self.elapsed + scaled_dt).min(self.duration);
        if self.elapsed >= self.duration || (self.duration - self.elapsed) <= self.duration * 1e-5 {
            self.settle_at_target();
        }
        true
    }

    #[must_use]
    pub fn progress(&self) -> f32 {
        if !self.animating || !self.duration.is_finite() || self.duration <= 0.0 {
            return self.to;
        }
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        if t <= 0.0 {
            return self.from;
        }
        if t >= 1.0 {
            return self.to;
        }
        let eased = self.easing.sample(t);
        (self.from + (self.to - self.from) * eased).clamp(0.0, 1.0)
    }

    #[must_use]
    pub const fn is_animating(&self) -> bool {
        self.animating
    }

    #[must_use]
    pub fn is_expanded_target(&self) -> bool {
        self.to >= 0.5
    }

    #[must_use]
    pub fn should_mount_content(&self) -> bool {
        self.animating || self.progress() > 0.0
    }

    #[must_use]
    pub const fn target(&self) -> f32 {
        self.to
    }

    #[must_use]
    pub const fn active_transition(&self) -> Option<CollapsiblePaneTransition> {
        self.active_transition
    }

    #[must_use]
    pub const fn duration_secs(&self) -> f32 {
        self.duration
    }

    #[must_use]
    pub const fn easing(&self) -> EasingToken {
        self.easing
    }

    fn settle_at_target(&mut self) {
        let clean_target = sanitize_unit(self.to);
        self.from = clean_target;
        self.to = clean_target;
        self.elapsed = 0.0;
        self.duration = 0.0;
        self.animating = false;
        self.active_transition = None;
    }
}

#[inline]
fn sanitize_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}
