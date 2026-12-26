use crate::CubicBezier;

pub const MIN_SPEED_SCALE: f32 = 0.05;

pub const MAX_SPEED_SCALE: f32 = 2.0;

#[inline]
fn clamp_speed_scale(speed_scale: f32) -> f32 {
    if speed_scale.is_finite() {
        speed_scale.clamp(MIN_SPEED_SCALE, MAX_SPEED_SCALE)
    } else {
        1.0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MotionCategory {
    Movement,
    SurfaceFade,
    Scrolling,
    Decorative,
    LayoutTransition,
}

impl MotionCategory {
    pub const ALL: [Self; 5] = [
        Self::Movement,
        Self::SurfaceFade,
        Self::Scrolling,
        Self::Decorative,
        Self::LayoutTransition,
    ];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Movement => 0,
            Self::SurfaceFade => 1,
            Self::Scrolling => 2,
            Self::Decorative => 3,
            Self::LayoutTransition => 4,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CategoryMotionPolicy {
    pub enabled: bool,
    pub speed_scale: f32,
}

impl Default for CategoryMotionPolicy {
    fn default() -> Self {
        Self::normal()
    }
}

impl CategoryMotionPolicy {
    #[must_use]
    pub const fn normal() -> Self {
        Self {
            enabled: true,
            speed_scale: 1.0,
        }
    }

    #[must_use]
    pub fn new(enabled: bool, speed_scale: f32) -> Self {
        Self {
            enabled,
            speed_scale: clamp_speed_scale(speed_scale),
        }
    }

    #[must_use]
    pub fn clamped_speed_scale(self) -> f32 {
        clamp_speed_scale(self.speed_scale)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DurationToken {
    Instant,
    Quick,
    Short,
    PopupSlide,
    PanelCollapse,
    Medium,
    PageSlide,
    PageEntrance,
    PageDrillIn,
    Slow,
    Gentle,
    Moderate,
    Expressive,
    Long,
}

impl DurationToken {
    #[must_use]
    pub const fn millis(self) -> u32 {
        match self {
            Self::Instant => 0,
            Self::Quick => 90,
            Self::Short => 120,
            Self::PopupSlide => 150,
            Self::PanelCollapse => 160,
            Self::Medium => 180,
            Self::PageSlide => 200,
            Self::PageEntrance => 220,
            Self::PageDrillIn => 250,
            Self::Slow => 280,
            Self::Gentle => 240,
            Self::Moderate => 320,
            Self::Expressive => 400,
            Self::Long => 480,
        }
    }

    #[must_use]
    pub const fn secs(self) -> f32 {
        match self {
            Self::Instant => 0.0,
            Self::Quick => 0.09,
            Self::Short => 0.12,
            Self::PopupSlide => 0.15,
            Self::PanelCollapse => 0.16,
            Self::Medium => 0.18,
            Self::PageSlide => 0.20,
            Self::PageEntrance => 0.22,
            Self::PageDrillIn => 0.25,
            Self::Slow => 0.28,
            Self::Gentle => 0.24,
            Self::Moderate => 0.32,
            Self::Expressive => 0.40,
            Self::Long => 0.48,
        }
    }

    #[must_use]
    pub fn effective_secs_for(self, policy: MotionPolicy, category: MotionCategory) -> f32 {
        policy.effective_duration_for(category, self)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LoopCycleToken {
    Standard,
    Gentle,
    SlowBreath,
}

impl LoopCycleToken {
    #[must_use]
    pub const fn millis(self) -> u32 {
        match self {
            Self::Standard => 1200,
            Self::Gentle => 1500,
            Self::SlowBreath => 1800,
        }
    }

    #[must_use]
    pub const fn secs(self) -> f32 {
        match self {
            Self::Standard => 1.2,
            Self::Gentle => 1.5,
            Self::SlowBreath => 1.8,
        }
    }

    #[must_use]
    pub fn effective_secs_for(self, policy: MotionPolicy, category: MotionCategory) -> f32 {
        policy.effective_loop_cycle_for(category, self)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EasingToken {
    FastOutSlowIn,
    Accelerate,
    Decelerate,
    Linear,
}

impl EasingToken {
    pub const FAST_OUT_SLOW_IN: CubicBezier = CubicBezier {
        x1: 0.4,
        y1: 0.0,
        x2: 0.2,
        y2: 1.0,
    };

    pub const ACCELERATE: CubicBezier = CubicBezier {
        x1: 0.7,
        y1: 0.0,
        x2: 1.0,
        y2: 0.5,
    };

    pub const DECELERATE: CubicBezier = CubicBezier {
        x1: 0.1,
        y1: 0.9,
        x2: 0.2,
        y2: 1.0,
    };

    #[must_use]
    pub const fn bezier(self) -> CubicBezier {
        match self {
            Self::FastOutSlowIn => Self::FAST_OUT_SLOW_IN,
            Self::Accelerate => Self::ACCELERATE,
            Self::Decelerate => Self::DECELERATE,
            Self::Linear => CubicBezier::LINEAR,
        }
    }

    #[must_use]
    pub fn sample(self, t: f32) -> f32 {
        if !t.is_finite() || t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        if matches!(self, Self::Linear) {
            return t;
        }
        self.bezier().sample(t)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MotionToken {
    MicroInteraction,
    OverlayPreview,
    OverlayEnter,
    OverlayExit,
    PopupSlideEnter,
    PopupSlideExit,
    PanelResize,
    PanelCollapse,
    ThemeTransition,
    PageSlide,
    PageDrillIn,
    PageEntrance,
    ExpanderExpand,
    LayoutReorder,
    LayoutEnter,
    LayoutExit,
}

impl MotionToken {
    #[must_use]
    pub const fn duration(self) -> DurationToken {
        match self {
            Self::MicroInteraction | Self::OverlayExit => DurationToken::Quick,
            Self::OverlayPreview | Self::OverlayEnter | Self::PopupSlideExit | Self::LayoutExit => {
                DurationToken::Short
            }
            Self::PopupSlideEnter => DurationToken::PopupSlide,
            Self::PanelCollapse => DurationToken::PanelCollapse,
            Self::PanelResize | Self::ExpanderExpand | Self::LayoutReorder | Self::LayoutEnter => {
                DurationToken::Medium
            }
            Self::PageSlide => DurationToken::PageSlide,
            Self::PageEntrance => DurationToken::PageEntrance,
            Self::PageDrillIn => DurationToken::PageDrillIn,
            Self::ThemeTransition => DurationToken::Slow,
        }
    }

    #[must_use]
    pub const fn duration_ms(self) -> u32 {
        self.duration().millis()
    }

    #[must_use]
    pub const fn easing(self) -> EasingToken {
        match self {
            Self::MicroInteraction
            | Self::PanelResize
            | Self::PanelCollapse
            | Self::ExpanderExpand
            | Self::LayoutReorder => EasingToken::FastOutSlowIn,
            Self::OverlayPreview
            | Self::OverlayEnter
            | Self::PopupSlideEnter
            | Self::ThemeTransition
            | Self::PageSlide
            | Self::PageDrillIn
            | Self::PageEntrance
            | Self::LayoutEnter => EasingToken::Decelerate,
            Self::OverlayExit | Self::PopupSlideExit | Self::LayoutExit => EasingToken::Accelerate,
        }
    }

    #[must_use]
    pub const fn category(self) -> MotionCategory {
        match self {
            Self::OverlayPreview
            | Self::PopupSlideEnter
            | Self::PopupSlideExit
            | Self::PanelResize
            | Self::PanelCollapse
            | Self::PageSlide
            | Self::PageDrillIn
            | Self::PageEntrance
            | Self::ExpanderExpand => MotionCategory::Movement,
            Self::MicroInteraction
            | Self::OverlayEnter
            | Self::OverlayExit
            | Self::ThemeTransition => MotionCategory::SurfaceFade,
            Self::LayoutReorder | Self::LayoutEnter | Self::LayoutExit => {
                MotionCategory::LayoutTransition
            }
        }
    }

    #[must_use]
    pub fn effective_secs(self, policy: MotionPolicy) -> f32 {
        policy.effective_duration_for(self.category(), self.duration())
    }

    #[must_use]
    pub fn tween(self, from: f32, to: f32) -> Tween {
        Tween::new(from, to, self)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MotionPolicy {
    pub enabled: bool,
    pub reduced_motion: bool,
    pub speed_scale: f32,
    pub categories: [CategoryMotionPolicy; 5],
}

impl MotionPolicy {
    #[must_use]
    pub const fn normal() -> Self {
        Self {
            enabled: true,
            reduced_motion: false,
            speed_scale: 1.0,
            categories: [CategoryMotionPolicy::normal(); 5],
        }
    }

    #[must_use]
    pub const fn reduced() -> Self {
        Self {
            enabled: true,
            reduced_motion: true,
            speed_scale: 1.0,
            categories: [CategoryMotionPolicy::normal(); 5],
        }
    }

    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            enabled: false,
            reduced_motion: false,
            speed_scale: 1.0,
            categories: [CategoryMotionPolicy::normal(); 5],
        }
    }

    #[must_use]
    pub fn new(reduced_motion: bool, speed_scale: f32) -> Self {
        let clamped = clamp_speed_scale(speed_scale);
        let cat = CategoryMotionPolicy {
            enabled: true,
            speed_scale: clamped,
        };
        Self {
            enabled: true,
            reduced_motion,
            speed_scale: clamped,
            categories: [cat; 5],
        }
    }

    #[must_use]
    pub fn with_categories(
        enabled: bool,
        reduced_motion: bool,
        speed_scale: f32,
        mut categories: [CategoryMotionPolicy; 5],
    ) -> Self {
        for cat in &mut categories {
            cat.speed_scale = clamp_speed_scale(cat.speed_scale);
        }
        Self {
            enabled,
            reduced_motion,
            speed_scale: clamp_speed_scale(speed_scale),
            categories,
        }
    }

    #[must_use]
    pub const fn category(self, category: MotionCategory) -> CategoryMotionPolicy {
        self.categories[category.index()]
    }

    #[must_use]
    pub fn with_category(mut self, category: MotionCategory, policy: CategoryMotionPolicy) -> Self {
        self.categories[category.index()] =
            CategoryMotionPolicy::new(policy.enabled, policy.speed_scale);
        self
    }

    #[must_use]
    pub fn clamped_speed_scale(self) -> f32 {
        clamp_speed_scale(self.speed_scale)
    }

    #[must_use]
    pub const fn effective_enabled(self, category: MotionCategory) -> bool {
        !self.reduced_motion && self.enabled && self.category(category).enabled
    }

    #[must_use]
    pub const fn should_snap_for(self, category: MotionCategory, essential: bool) -> bool {
        if !self.enabled || !self.category(category).enabled {
            return true;
        }
        self.reduced_motion && !essential
    }

    #[must_use]
    pub fn effective_speed_for(self, category: MotionCategory) -> f32 {
        if self.should_snap_for(category, false) {
            return 0.0;
        }
        self.category(category).clamped_speed_scale()
    }

    #[must_use]
    pub fn effective_dt_for(self, category: MotionCategory, dt: f32) -> f32 {
        self.effective_dt_for_with_essential(category, dt, false)
    }

    #[must_use]
    pub fn effective_dt_for_with_essential(
        self,
        category: MotionCategory,
        dt: f32,
        essential: bool,
    ) -> f32 {
        if !dt.is_finite() || dt <= 0.0 || self.should_snap_for(category, essential) {
            return 0.0;
        }
        let scaled = dt * self.category(category).clamped_speed_scale();
        if scaled.is_finite() { scaled } else { f32::MAX }
    }

    #[must_use]
    pub fn effective_duration_for(self, category: MotionCategory, duration: DurationToken) -> f32 {
        self.effective_duration_for_with_essential(category, duration, false)
    }

    #[must_use]
    pub fn effective_duration_for_with_essential(
        self,
        category: MotionCategory,
        duration: DurationToken,
        essential: bool,
    ) -> f32 {
        if self.should_snap_for(category, essential) {
            return 0.0;
        }
        duration.secs() / self.category(category).clamped_speed_scale()
    }

    #[must_use]
    pub fn effective_loop_cycle_for(self, category: MotionCategory, cycle: LoopCycleToken) -> f32 {
        self.effective_loop_cycle_for_with_essential(category, cycle, false)
    }

    #[must_use]
    pub fn effective_loop_cycle_for_with_essential(
        self,
        category: MotionCategory,
        cycle: LoopCycleToken,
        essential: bool,
    ) -> f32 {
        if self.should_snap_for(category, essential) {
            return 0.0;
        }
        cycle.secs() / self.category(category).clamped_speed_scale()
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub elapsed: f32,
    pub duration: f32,
    pub easing: EasingToken,
    pub category: MotionCategory,
    pub essential: bool,
}

impl Tween {
    #[must_use]
    pub fn new(from: f32, to: f32, token: MotionToken) -> Self {
        Self::with_duration(from, to, token.duration(), token.easing(), token.category())
    }

    #[must_use]
    pub fn with_duration(
        from: f32,
        to: f32,
        duration: DurationToken,
        easing: EasingToken,
        category: MotionCategory,
    ) -> Self {
        let secs = duration.secs();
        let settled = !from.is_finite() || !to.is_finite() || secs <= 0.0 || from == to;
        let clean_to = if to.is_finite() { to } else { 0.0 };
        let clean_from = if from.is_finite() { from } else { clean_to };
        Self {
            from: if settled { clean_to } else { clean_from },
            to: clean_to,
            elapsed: if settled { secs } else { 0.0 },
            duration: secs,
            easing,
            category,
            essential: false,
        }
    }

    #[must_use]
    pub fn settled(value: f32, token: MotionToken) -> Self {
        let secs = token.duration().secs();
        let clean = if value.is_finite() { value } else { 0.0 };
        Self {
            from: clean,
            to: clean,
            elapsed: secs,
            duration: secs,
            easing: token.easing(),
            category: token.category(),
            essential: false,
        }
    }

    #[must_use]
    pub const fn with_category(mut self, category: MotionCategory) -> Self {
        self.category = category;
        self
    }

    #[must_use]
    pub const fn with_essential(mut self, essential: bool) -> Self {
        self.essential = essential;
        self
    }

    #[must_use]
    pub fn progress(&self) -> f32 {
        if !self.duration.is_finite() || self.duration <= 0.0 || !self.elapsed.is_finite() {
            return 1.0;
        }
        (self.elapsed / self.duration).clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn eased_progress(&self) -> f32 {
        let p = self.progress();
        if p <= 0.0 {
            0.0
        } else if p >= 1.0 {
            1.0
        } else {
            self.easing.sample(p)
        }
    }

    #[must_use]
    pub fn value(&self) -> f32 {
        if self.is_settled() {
            return if self.to.is_finite() { self.to } else { 0.0 };
        }
        let p = self.eased_progress();
        self.from + (self.to - self.from) * p
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        if !self.from.is_finite()
            || !self.to.is_finite()
            || !self.duration.is_finite()
            || !self.elapsed.is_finite()
        {
            return true;
        }
        self.duration <= 0.0 || self.elapsed >= self.duration || self.from == self.to
    }

    pub fn snap_to(&mut self, value: f32) {
        let clean = if value.is_finite() { value } else { 0.0 };
        let clean_dur = if self.duration.is_finite() {
            self.duration.max(0.0)
        } else {
            0.0
        };
        self.from = clean;
        self.to = clean;
        self.duration = clean_dur;
        self.elapsed = clean_dur;
    }

    pub fn set_target(&mut self, target: f32) {
        if !target.is_finite() {
            self.snap_to(0.0);
            return;
        }
        if self.to.is_finite() && (self.to - target).abs() <= f32::EPSILON {
            return;
        }
        let current = self.value();
        self.from = current;
        self.to = target;
        if !self.duration.is_finite()
            || self.duration <= 0.0
            || (current - target).abs() <= f32::EPSILON
        {
            self.snap_to(target);
        } else {
            self.elapsed = 0.0;
        }
    }

    pub fn step(&mut self, dt: f32, policy: MotionPolicy) -> bool {
        if !self.to.is_finite() || !self.from.is_finite() {
            self.snap_to(0.0);
            return false;
        }
        if !self.duration.is_finite() || !self.elapsed.is_finite() {
            self.snap_to(self.to);
            return false;
        }
        if policy.should_snap_for(self.category, self.essential) || self.duration <= 0.0 {
            self.snap_to(self.to);
            return false;
        }
        if self.is_settled() {
            self.from = self.to;
            self.elapsed = self.duration;
            return false;
        }
        let scaled_dt = policy.effective_dt_for_with_essential(self.category, dt, self.essential);
        if scaled_dt <= 0.0 {
            return true;
        }
        self.elapsed = (self.elapsed + scaled_dt).min(self.duration);
        if self.elapsed >= self.duration {
            self.elapsed = self.duration;
            self.from = self.to;
            false
        } else {
            true
        }
    }

    pub fn step_unscaled(&mut self, unscaled_dt: f32) -> bool {
        self.step(unscaled_dt, MotionPolicy::normal())
    }

    pub fn step_unscaled_with_policy(&mut self, unscaled_dt: f32, policy: MotionPolicy) -> bool {
        self.step(unscaled_dt, policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_tokens_match_spec_baselines() {
        assert_eq!(DurationToken::Instant.millis(), 0);
        assert_eq!(DurationToken::Quick.millis(), 90);
        assert_eq!(DurationToken::Short.millis(), 120);
        assert_eq!(DurationToken::PopupSlide.millis(), 150);
        assert_eq!(DurationToken::PanelCollapse.millis(), 160);
        assert_eq!(DurationToken::Medium.millis(), 180);
        assert_eq!(DurationToken::PageSlide.millis(), 200);
        assert_eq!(DurationToken::PageEntrance.millis(), 220);
        assert_eq!(DurationToken::PageDrillIn.millis(), 250);
        assert_eq!(DurationToken::Slow.millis(), 280);

        assert!((DurationToken::Instant.secs() - 0.0).abs() < 1e-6);
        assert!((DurationToken::Quick.secs() - 0.09).abs() < 1e-6);
        assert!((DurationToken::Short.secs() - 0.12).abs() < 1e-6);
        assert!((DurationToken::PopupSlide.secs() - 0.15).abs() < 1e-6);
        assert!((DurationToken::PanelCollapse.secs() - 0.16).abs() < 1e-6);
        assert!((DurationToken::Medium.secs() - 0.18).abs() < 1e-6);
        assert!((DurationToken::PageSlide.secs() - 0.20).abs() < 1e-6);
        assert!((DurationToken::PageEntrance.secs() - 0.22).abs() < 1e-6);
        assert!((DurationToken::PageDrillIn.secs() - 0.25).abs() < 1e-6);
        assert!((DurationToken::Slow.secs() - 0.28).abs() < 1e-6);

        assert_eq!(MotionToken::PageSlide.duration_ms(), 200);
        assert_eq!(MotionToken::PageSlide.easing(), EasingToken::Decelerate);
        assert_eq!(MotionToken::PageDrillIn.duration_ms(), 250);
        assert_eq!(MotionToken::PageDrillIn.easing(), EasingToken::Decelerate);
        assert_eq!(MotionToken::PageEntrance.duration_ms(), 220);
        assert_eq!(MotionToken::PageEntrance.easing(), EasingToken::Decelerate);
        assert_eq!(MotionToken::PanelCollapse.duration_ms(), 160);
        assert_eq!(
            MotionToken::PanelCollapse.easing(),
            EasingToken::FastOutSlowIn
        );
        assert_eq!(MotionToken::PopupSlideEnter.duration_ms(), 150);
        assert_eq!(
            MotionToken::PopupSlideEnter.easing(),
            EasingToken::Decelerate
        );
        assert_eq!(
            MotionToken::PopupSlideEnter.category(),
            MotionCategory::Movement
        );
        assert_eq!(MotionToken::PopupSlideExit.duration_ms(), 120);
        assert_eq!(
            MotionToken::PopupSlideExit.easing(),
            EasingToken::Accelerate
        );
        assert_eq!(
            MotionToken::PopupSlideExit.category(),
            MotionCategory::Movement
        );
        assert_eq!(MotionToken::ExpanderExpand.duration_ms(), 180);
        assert_eq!(
            MotionToken::ExpanderExpand.easing(),
            EasingToken::FastOutSlowIn
        );
    }

    #[test]
    fn motion_category_all_and_index_are_bijective_and_policy_is_compact_copy() {
        assert_eq!(MotionCategory::ALL.len(), 5);
        assert_eq!(MotionCategory::LayoutTransition.index(), 4);
        for (i, cat) in MotionCategory::ALL.iter().enumerate() {
            assert_eq!(cat.index(), i);
        }
        assert!(
            std::mem::size_of::<MotionPolicy>() <= 48,
            "MotionPolicy must remain compact Copy without heap allocation, got {} bytes",
            std::mem::size_of::<MotionPolicy>()
        );
    }

    #[test]
    fn layout_transition_category_defaults_enabled_and_snaps_on_disable_or_reduced_motion() {
        let normal = MotionPolicy::normal();
        assert!(normal.category(MotionCategory::LayoutTransition).enabled);
        assert!(normal.effective_enabled(MotionCategory::LayoutTransition));
        assert!(!normal.should_snap_for(MotionCategory::LayoutTransition, false));
        assert!((normal.effective_speed_for(MotionCategory::LayoutTransition) - 1.0).abs() < 1e-6);

        let cat_off = normal.with_category(
            MotionCategory::LayoutTransition,
            CategoryMotionPolicy::new(false, 1.5),
        );
        assert!(!cat_off.effective_enabled(MotionCategory::LayoutTransition));
        assert!(cat_off.should_snap_for(MotionCategory::LayoutTransition, false));
        assert!(cat_off.should_snap_for(MotionCategory::LayoutTransition, true));
        assert_eq!(
            cat_off.effective_duration_for(MotionCategory::LayoutTransition, DurationToken::Medium),
            0.0
        );
        assert!(cat_off.effective_enabled(MotionCategory::Movement));
        assert!(cat_off.effective_enabled(MotionCategory::SurfaceFade));

        let master_off = MotionPolicy::disabled();
        assert!(!master_off.effective_enabled(MotionCategory::LayoutTransition));
        assert!(master_off.should_snap_for(MotionCategory::LayoutTransition, false));
        assert_eq!(
            master_off
                .effective_duration_for(MotionCategory::LayoutTransition, DurationToken::Medium),
            0.0
        );

        let reduced = MotionPolicy::reduced();
        assert!(!reduced.effective_enabled(MotionCategory::LayoutTransition));
        assert!(reduced.should_snap_for(MotionCategory::LayoutTransition, false));
        assert_eq!(
            reduced.effective_duration_for(MotionCategory::LayoutTransition, DurationToken::Medium),
            0.0
        );

        let fast = normal.with_category(
            MotionCategory::LayoutTransition,
            CategoryMotionPolicy::new(true, 2.0),
        );
        let mut tween = Tween::with_duration(
            0.0,
            100.0,
            DurationToken::Short,
            EasingToken::FastOutSlowIn,
            MotionCategory::LayoutTransition,
        );
        assert!(tween.step(0.03, fast));
        assert!(tween.value() > 0.0 && tween.value() < 100.0);
        assert!(!tween.step(0.03, fast));
        assert_eq!(tween.value(), 100.0);
    }

    #[test]
    fn all_eleven_motion_tokens_map_to_expected_categories() {
        let movement_tokens = [
            MotionToken::OverlayPreview,
            MotionToken::PopupSlideEnter,
            MotionToken::PopupSlideExit,
            MotionToken::PanelResize,
            MotionToken::PanelCollapse,
            MotionToken::PageSlide,
            MotionToken::PageDrillIn,
            MotionToken::PageEntrance,
            MotionToken::ExpanderExpand,
        ];
        for token in movement_tokens {
            assert_eq!(token.category(), MotionCategory::Movement, "{token:?}");
        }

        let fade_tokens = [
            MotionToken::MicroInteraction,
            MotionToken::OverlayEnter,
            MotionToken::OverlayExit,
            MotionToken::ThemeTransition,
        ];
        for token in fade_tokens {
            assert_eq!(token.category(), MotionCategory::SurfaceFade, "{token:?}");
        }

        let layout_tokens = [
            MotionToken::LayoutReorder,
            MotionToken::LayoutEnter,
            MotionToken::LayoutExit,
        ];
        for token in layout_tokens {
            assert_eq!(
                token.category(),
                MotionCategory::LayoutTransition,
                "{token:?}"
            );
        }
        assert_eq!(MotionToken::LayoutReorder.duration_ms(), 180);
        assert_eq!(
            MotionToken::LayoutReorder.easing(),
            EasingToken::FastOutSlowIn
        );
        assert_eq!(MotionToken::LayoutEnter.duration_ms(), 180);
        assert_eq!(MotionToken::LayoutEnter.easing(), EasingToken::Decelerate);
        assert_eq!(MotionToken::LayoutExit.duration_ms(), 120);
        assert_eq!(MotionToken::LayoutExit.easing(), EasingToken::Accelerate);
    }

    #[test]
    fn motion_policy_synthesis_enforces_master_and_category_priority_and_essential_exemption() {
        let disabled = MotionPolicy::disabled();
        for cat in MotionCategory::ALL {
            assert!(!disabled.effective_enabled(cat));
            assert!(disabled.should_snap_for(cat, false));
            assert!(disabled.should_snap_for(cat, true));
            assert_eq!(disabled.effective_speed_for(cat), 0.0);
            assert_eq!(disabled.effective_dt_for(cat, 0.016), 0.0);
        }

        let no_movement = MotionPolicy::normal()
            .with_category(
                MotionCategory::Movement,
                CategoryMotionPolicy::new(false, 1.5),
            )
            .with_category(
                MotionCategory::SurfaceFade,
                CategoryMotionPolicy::new(true, 1.5),
            );
        assert!(!no_movement.effective_enabled(MotionCategory::Movement));
        assert!(no_movement.should_snap_for(MotionCategory::Movement, false));
        assert!(no_movement.should_snap_for(MotionCategory::Movement, true));
        assert_eq!(
            no_movement.effective_speed_for(MotionCategory::Movement),
            0.0
        );
        assert!(no_movement.effective_enabled(MotionCategory::SurfaceFade));
        assert!(!no_movement.should_snap_for(MotionCategory::SurfaceFade, false));
        assert!((no_movement.effective_speed_for(MotionCategory::SurfaceFade) - 1.5).abs() < 1e-6);

        let reduced = MotionPolicy::reduced();
        for cat in MotionCategory::ALL {
            assert!(!reduced.effective_enabled(cat));
            assert!(reduced.should_snap_for(cat, false));
            assert!(!reduced.should_snap_for(cat, true));
            assert_eq!(reduced.effective_speed_for(cat), 0.0);
        }

        let reduced_and_cat_off = MotionPolicy::reduced().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        assert!(reduced_and_cat_off.should_snap_for(MotionCategory::SurfaceFade, true));
        assert!(!reduced_and_cat_off.should_snap_for(MotionCategory::Movement, true));
    }

    #[test]
    fn tween_respects_category_isolation_and_master_disable() {
        let policy = MotionPolicy::normal()
            .with_category(
                MotionCategory::Movement,
                CategoryMotionPolicy::new(false, 1.0),
            )
            .with_category(
                MotionCategory::SurfaceFade,
                CategoryMotionPolicy::new(true, 2.0),
            );

        let mut move_tween = Tween::new(0.0, 100.0, MotionToken::PageSlide).with_essential(true);
        assert!(!move_tween.step(0.016, policy));
        assert_eq!(move_tween.value(), 100.0);

        let mut fade_tween = Tween::new(0.0, 1.0, MotionToken::OverlayEnter);
        assert!(fade_tween.step(0.03, policy));
        assert!(fade_tween.value() > 0.0 && fade_tween.value() < 1.0);
        assert!(!fade_tween.step(0.03, policy));
        assert_eq!(fade_tween.value(), 1.0);
    }

    #[test]
    fn tween_with_duration_uses_explicit_category() {
        let no_decorative = MotionPolicy::normal().with_category(
            MotionCategory::Decorative,
            CategoryMotionPolicy::new(false, 1.0),
        );
        let mut dec_tween = Tween::with_duration(
            0.0,
            1.0,
            DurationToken::Short,
            EasingToken::Linear,
            MotionCategory::Decorative,
        );
        assert_eq!(dec_tween.category, MotionCategory::Decorative);
        assert!(!dec_tween.step(0.016, no_decorative));
        assert_eq!(dec_tween.value(), 1.0);

        let mut move_tween = Tween::with_duration(
            0.0,
            1.0,
            DurationToken::Short,
            EasingToken::Linear,
            MotionCategory::Movement,
        );
        assert_eq!(move_tween.category, MotionCategory::Movement);
        assert!(move_tween.step(0.016, no_decorative));
        assert!(move_tween.value() > 0.0 && move_tween.value() < 1.0);
    }

    #[test]
    fn motion_policy_clamps_speed_scale_and_scales_durations() {
        let too_slow = MotionPolicy::new(false, 0.001);
        assert!((too_slow.clamped_speed_scale() - MIN_SPEED_SCALE).abs() < 1e-6);
        assert!(
            (DurationToken::Short.effective_secs_for(too_slow, MotionCategory::Movement)
                - 0.12 / 0.05)
                .abs()
                < 1e-4
        );

        let too_fast = MotionPolicy::new(false, 9.0);
        assert!((too_fast.clamped_speed_scale() - MAX_SPEED_SCALE).abs() < 1e-6);
        assert!(
            (DurationToken::Short.effective_secs_for(too_fast, MotionCategory::Movement) - 0.06)
                .abs()
                < 1e-6
        );

        let nan_policy = MotionPolicy::new(false, f32::NAN);
        assert!((nan_policy.clamped_speed_scale() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn reduced_motion_collapses_duration_and_snaps_tween_immediately() {
        let reduced = MotionPolicy::reduced();
        for token in [
            DurationToken::Instant,
            DurationToken::Quick,
            DurationToken::Short,
            DurationToken::PopupSlide,
            DurationToken::PanelCollapse,
            DurationToken::Medium,
            DurationToken::Slow,
        ] {
            for category in MotionCategory::ALL {
                assert_eq!(token.effective_secs_for(reduced, category), 0.0);
            }
        }

        let mut tween = Tween::new(0.0, 1.0, MotionToken::OverlayPreview);
        assert!(!tween.is_settled());
        let moving = tween.step(1.0 / 240.0, reduced);
        assert!(!moving, "reduced motion must settle in one step");
        assert!(tween.is_settled());
        assert_eq!(tween.value(), 1.0);
    }

    #[test]
    fn essential_tween_still_animates_under_reduced_motion() {
        let reduced = MotionPolicy::reduced();
        let mut tween = Tween::new(0.0, 1.0, MotionToken::OverlayPreview).with_essential(true);
        assert!(tween.step(0.06, reduced));
        assert!(tween.value() > 0.0 && tween.value() < 1.0);
        assert!(!tween.step(0.06, reduced));
        assert_eq!(tween.value(), 1.0);
    }

    #[test]
    fn tween_converges_consistently_across_60_120_240_hz() {
        let policy = MotionPolicy::normal();
        let sample_at_half = |hz: usize| -> (f32, f32) {
            let dt = 1.0 / hz as f32;
            let mut tween = Tween::new(10.0, 110.0, MotionToken::OverlayPreview);
            let half_steps = (0.06 * hz as f32).round() as usize;
            for _ in 0..half_steps {
                tween.step(dt, policy);
            }
            let mid = tween.value();
            let mut steps = 0;
            while tween.step(dt, policy) {
                steps += 1;
                assert!(steps < hz * 2, "tween failed to settle at {hz}Hz");
            }
            (mid, tween.value())
        };

        let (mid_60, end_60) = sample_at_half(60);
        let (mid_120, end_120) = sample_at_half(120);
        let (mid_240, end_240) = sample_at_half(240);

        assert!(
            (mid_120 - mid_240).abs() < 1e-3,
            "120Hz={mid_120} vs 240Hz={mid_240}"
        );
        assert!(
            (mid_60 - mid_120).abs() < 12.0,
            "60Hz={mid_60} vs 120Hz={mid_120}"
        );
        assert_eq!(end_60, 110.0);
        assert_eq!(end_120, 110.0);
        assert_eq!(end_240, 110.0);
    }

    #[test]
    fn tween_retargets_smoothly_mid_flight() {
        let policy = MotionPolicy::normal();
        let mut tween = Tween::new(0.0, 100.0, MotionToken::PanelResize);
        assert!(tween.step(0.09, policy));
        let mid = tween.value();
        assert!(mid > 10.0 && mid < 95.0);

        tween.set_target(20.0);
        assert!(
            (tween.value() - mid).abs() < 1e-4,
            "retarget must start from current value"
        );
        assert!(!tween.is_settled());

        assert!(!tween.step(0.20, policy));
        assert_eq!(tween.value(), 20.0);
        assert!(tween.is_settled());
    }

    #[test]
    fn easing_tokens_have_exact_endpoints_and_monotonic_progression() {
        for easing in [
            EasingToken::FastOutSlowIn,
            EasingToken::Accelerate,
            EasingToken::Decelerate,
            EasingToken::Linear,
        ] {
            assert_eq!(easing.sample(0.0), 0.0);
            assert_eq!(easing.sample(1.0), 1.0);
            let mut prev = 0.0;
            for i in 1..=100 {
                let v = easing.sample(i as f32 / 100.0);
                assert!(
                    v >= prev - 1e-4,
                    "{easing:?} not monotonic at {i}: {v} < {prev}"
                );
                prev = v;
            }
        }
    }

    #[test]
    fn duration_token_preserves_existing_values_and_adds_icon_long_tiers() {
        assert_eq!(DurationToken::Instant.millis(), 0);
        assert_eq!(DurationToken::Quick.millis(), 90);
        assert_eq!(DurationToken::Short.millis(), 120);
        assert_eq!(DurationToken::PopupSlide.millis(), 150);
        assert_eq!(DurationToken::PanelCollapse.millis(), 160);
        assert_eq!(DurationToken::Medium.millis(), 180);
        assert_eq!(DurationToken::PageSlide.millis(), 200);
        assert_eq!(DurationToken::PageEntrance.millis(), 220);
        assert_eq!(DurationToken::PageDrillIn.millis(), 250);
        assert_eq!(DurationToken::Slow.millis(), 280);

        assert_eq!(DurationToken::Gentle.millis(), 240);
        assert_eq!(DurationToken::Moderate.millis(), 320);
        assert_eq!(DurationToken::Expressive.millis(), 400);
        assert_eq!(DurationToken::Long.millis(), 480);
        assert!((DurationToken::Gentle.secs() - 0.24).abs() < 1e-6);
        assert!((DurationToken::Moderate.secs() - 0.32).abs() < 1e-6);
        assert!((DurationToken::Expressive.secs() - 0.40).abs() < 1e-6);
        assert!((DurationToken::Long.secs() - 0.48).abs() < 1e-6);
    }

    #[test]
    fn loop_cycle_token_scales_with_motion_policy_speed_scale() {
        assert_eq!(LoopCycleToken::Standard.millis(), 1200);
        assert_eq!(LoopCycleToken::Gentle.millis(), 1500);
        assert_eq!(LoopCycleToken::SlowBreath.millis(), 1800);

        let normal = MotionPolicy::normal();
        assert!(
            (LoopCycleToken::Standard.effective_secs_for(normal, MotionCategory::Decorative) - 1.2)
                .abs()
                < 1e-6
        );
        assert!(
            (LoopCycleToken::Gentle.effective_secs_for(normal, MotionCategory::Decorative) - 1.5)
                .abs()
                < 1e-6
        );
        assert!(
            (LoopCycleToken::SlowBreath.effective_secs_for(normal, MotionCategory::Decorative)
                - 1.8)
                .abs()
                < 1e-6
        );

        let slow = MotionPolicy::new(false, 0.05);
        assert!(
            (LoopCycleToken::Standard.effective_secs_for(slow, MotionCategory::Decorative) - 24.0)
                .abs()
                < 1e-4
        );
        let fast = MotionPolicy::new(false, 2.0);
        assert!(
            (LoopCycleToken::Standard.effective_secs_for(fast, MotionCategory::Decorative) - 0.6)
                .abs()
                < 1e-5
        );

        assert_eq!(
            LoopCycleToken::Standard
                .effective_secs_for(MotionPolicy::disabled(), MotionCategory::Decorative),
            0.0
        );
        assert_eq!(
            LoopCycleToken::Standard
                .effective_secs_for(MotionPolicy::reduced(), MotionCategory::Decorative),
            0.0
        );
    }

    #[test]
    fn tween_guards_corrupted_elapsed_duration_and_invalid_dt() {
        let mut tween = MotionToken::PanelResize.tween(0.0, 100.0);
        tween.elapsed = f32::NAN;
        assert!(tween.is_settled());
        assert_eq!(tween.progress(), 1.0);
        assert_eq!(tween.value(), 100.0);
        assert!(!tween.step(0.016, MotionPolicy::normal()));
        assert_eq!(tween.value(), 100.0);
        assert!(tween.elapsed.is_finite());

        let mut bad_dur = MotionToken::PanelResize.tween(0.0, 50.0);
        bad_dur.duration = f32::NAN;
        assert!(bad_dur.is_settled());
        assert!(!bad_dur.step(0.016, MotionPolicy::normal()));
        assert_eq!(bad_dur.value(), 50.0);
        assert_eq!(bad_dur.duration, 0.0);

        let mut normal = MotionToken::PanelResize.tween(0.0, 100.0);
        assert!(normal.step(-0.05, MotionPolicy::normal()));
        assert!(normal.step(f32::NAN, MotionPolicy::normal()));
        assert!(normal.step(f32::INFINITY, MotionPolicy::normal()));
        assert_eq!(normal.elapsed, 0.0);
    }

    #[test]
    fn effective_dt_clamps_finite_overflow_when_speed_scale_gt_one() {
        let fast = MotionPolicy::new(false, 2.0);
        let dt = fast.effective_dt_for(MotionCategory::Movement, f32::MAX);
        assert!(dt.is_finite());
        assert_eq!(dt, f32::MAX);
    }

    #[test]
    fn tween_step_unscaled_converges_independently_of_gameplay_pause() {
        let mut tween = MotionToken::PanelResize.tween(0.0, 1.0);
        let mut frames = 0u32;
        while tween.step_unscaled(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 120, "unscaled tween must converge within 2s");
        }
        assert!(tween.is_settled());
        assert_eq!(tween.value(), 1.0);

        let mut reduced = MotionToken::PanelResize.tween(0.0, 1.0);
        assert!(!reduced.step_unscaled_with_policy(1.0 / 60.0, MotionPolicy::reduced()));
        assert_eq!(reduced.value(), 1.0);
    }
}
