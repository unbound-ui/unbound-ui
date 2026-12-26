use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use unbound_math::Vec2;

use crate::Spring;
use crate::tokens::{DurationToken, EasingToken, LoopCycleToken, MotionCategory, MotionPolicy};

pub const MAX_CONCURRENT_HOVER_ICONS: usize = 4;

pub const MAX_HOVER_LOOP_CYCLES: u8 = 3;

pub const MAX_HOVER_LOOP_SECS: u8 = 3;

pub const ENTER_DELAY_MICRO_MS: u32 = 24;

pub const ENTER_DELAY_INTENT_MS: u32 = 40;

pub const DWELL_SHORT_MS: u32 = 220;

pub const DWELL_STANDARD_MS: u32 = 300;

pub const COOLDOWN_STANDARD_MS: u32 = 400;

pub const COOLDOWN_LONG_MS: u32 = 700;

pub const ASYMMETRIC_ENVELOPE_PEAK: f32 = 0.35;

#[must_use]
pub fn asymmetric_one_shot_envelope(progress: f32) -> f32 {
    if !progress.is_finite() || progress <= 0.0 || progress >= 1.0 {
        return 0.0;
    }
    if progress <= ASYMMETRIC_ENVELOPE_PEAK {
        let u = progress / ASYMMETRIC_ENVELOPE_PEAK;
        let inv = 1.0 - u;
        1.0 - inv * inv
    } else {
        let u = (progress - ASYMMETRIC_ENVELOPE_PEAK) / (1.0 - ASYMMETRIC_ENVELOPE_PEAK);
        let inv = 1.0 - u;
        inv * inv * (1.0 + 2.0 * u)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconSpringProfile {
    #[default]
    SpatialStandard,
    SpatialExpressive,
    EffectsFast,
}

impl IconSpringProfile {
    #[must_use]
    pub const fn damping_ratio(self) -> f32 {
        match self {
            Self::SpatialStandard => 0.88,
            Self::SpatialExpressive => 0.72,
            Self::EffectsFast => 1.0,
        }
    }

    #[must_use]
    pub const fn natural_omega_factor(self) -> f32 {
        match self {
            Self::SpatialStandard => 5.2,
            Self::SpatialExpressive => 6.0,
            Self::EffectsFast => 6.5,
        }
    }

    #[must_use]
    pub const fn max_overshoot(self) -> f32 {
        match self {
            Self::SpatialStandard | Self::EffectsFast => 0.0,
            Self::SpatialExpressive => 0.08,
        }
    }

    #[must_use]
    pub const fn clamped_for_tier(self, tier: IconMotionTier) -> Self {
        match self {
            Self::EffectsFast => Self::EffectsFast,
            Self::SpatialStandard => Self::SpatialStandard,
            Self::SpatialExpressive => match tier {
                IconMotionTier::M3 | IconMotionTier::M4 => Self::SpatialExpressive,
                IconMotionTier::M0 | IconMotionTier::M1 | IconMotionTier::M2 => {
                    Self::SpatialStandard
                }
            },
        }
    }

    #[must_use]
    pub const fn resolve_for_policy(self, policy: MotionPolicy) -> Self {
        if policy.reduced_motion {
            Self::EffectsFast
        } else {
            self
        }
    }

    #[must_use]
    pub const fn default_for(category: MotionCategory, tier: IconMotionTier) -> Self {
        match category {
            MotionCategory::SurfaceFade => Self::EffectsFast,
            MotionCategory::Movement
            | MotionCategory::Scrolling
            | MotionCategory::Decorative
            | MotionCategory::LayoutTransition => match tier {
                IconMotionTier::M3 | IconMotionTier::M4 => Self::SpatialExpressive,
                IconMotionTier::M0 | IconMotionTier::M1 | IconMotionTier::M2 => {
                    Self::SpatialStandard
                }
            },
        }
    }

    #[must_use]
    pub fn allowed_overshoot_for_tier(self, tier: IconMotionTier) -> f32 {
        self.max_overshoot().min(tier.limits().max_overshoot)
    }

    #[must_use]
    pub fn clamp_progress_for_tier(self, value: f32, tier: IconMotionTier) -> f32 {
        if !value.is_finite() {
            return 0.0;
        }
        let over = self.allowed_overshoot_for_tier(tier);
        value.clamp(-over, 1.0 + over)
    }

    #[must_use]
    pub fn spring_for_duration(self, duration_secs: f32, initial: f32) -> Spring {
        let clean_initial = if initial.is_finite() { initial } else { 0.0 };
        let clean_secs = if duration_secs.is_finite() && duration_secs > 1e-4 {
            duration_secs
        } else {
            0.15
        };
        let omega = self.natural_omega_factor() / clean_secs;
        let stiffness = omega * omega;
        let damping = 2.0 * self.damping_ratio() * omega;
        Spring {
            stiffness,
            damping,
            value: clean_initial,
            target: clean_initial,
            ..Default::default()
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RotationExemption {
    #[default]
    None,
    Quarter90,
    Half180,
    Full360,
}

impl RotationExemption {
    #[must_use]
    pub const fn max_deg(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Quarter90 => 90.0,
            Self::Half180 => 180.0,
            Self::Full360 => 360.0,
        }
    }

    #[must_use]
    pub const fn for_spec_and_profile(
        spec: IconMotionSpec,
        profile: Option<IconMotionProfile>,
    ) -> Self {
        match spec {
            IconMotionSpec::StateMorph { .. } => Self::Half180,
            IconMotionSpec::OneShot { .. } => match profile {
                Some(p) => p.rotation_exemption(),
                None => Self::None,
            },
            IconMotionSpec::AmbientLoop { .. } => Self::None,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RotationDirection {
    #[default]
    Clockwise,
    CounterClockwise,
}

impl RotationDirection {
    #[must_use]
    pub const fn sign(self) -> f32 {
        match self {
            Self::Clockwise => 1.0,
            Self::CounterClockwise => -1.0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NudgeDirection {
    Left,
    Right,
    Up,
    Down,
}

impl NudgeDirection {
    #[must_use]
    pub const fn unit_vec(self) -> Vec2 {
        match self {
            Self::Left => Vec2::new(-1.0, 0.0),
            Self::Right => Vec2::new(1.0, 0.0),
            Self::Up => Vec2::new(0.0, -1.0),
            Self::Down => Vec2::new(0.0, 1.0),
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FlipAxis {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconMotionProfile {
    #[default]
    Lift,
    Bounce,
    Spin {
        direction: RotationDirection,
    },
    HalfTurn {
        direction: RotationDirection,
    },
    QuarterTurn {
        direction: RotationDirection,
    },
    Wiggle,
    Nudge {
        direction: NudgeDirection,
    },
    Flip {
        axis: FlipAxis,
    },
    PulseScale,
}

impl IconMotionProfile {
    #[must_use]
    pub const fn rotation_exemption(self) -> RotationExemption {
        match self {
            Self::Spin { .. } => RotationExemption::Full360,
            Self::HalfTurn { .. } => RotationExemption::Half180,
            Self::QuarterTurn { .. } => RotationExemption::Quarter90,
            Self::Lift
            | Self::Bounce
            | Self::Wiggle
            | Self::Nudge { .. }
            | Self::Flip { .. }
            | Self::PulseScale => RotationExemption::None,
        }
    }

    #[must_use]
    pub const fn recommended_tier(self) -> IconMotionTier {
        match self {
            Self::Lift | Self::Nudge { .. } | Self::PulseScale => IconMotionTier::M2,
            Self::Bounce
            | Self::Spin { .. }
            | Self::HalfTurn { .. }
            | Self::QuarterTurn { .. }
            | Self::Wiggle
            | Self::Flip { .. } => IconMotionTier::M3,
        }
    }

    #[must_use]
    pub const fn default_spec(self) -> IconMotionSpec {
        match self {
            Self::Lift => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                duration: DurationToken::Gentle,
                easing: EasingToken::Linear,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::Bounce | Self::Wiggle => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                duration: DurationToken::Moderate,
                easing: EasingToken::Linear,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::Spin { .. } => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                duration: DurationToken::Expressive,
                easing: EasingToken::FastOutSlowIn,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::HalfTurn { .. } => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                duration: DurationToken::Moderate,
                easing: EasingToken::Linear,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::QuarterTurn { .. } => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                duration: DurationToken::Gentle,
                easing: EasingToken::Linear,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::Nudge { .. } | Self::Flip { .. } | Self::PulseScale => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                duration: DurationToken::Gentle,
                easing: EasingToken::Linear,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
        }
    }

    #[must_use]
    pub fn evaluate(self, progress: f32, tier: IconMotionTier) -> IconMotionSample {
        if matches!(tier, IconMotionTier::M0) || !progress.is_finite() {
            return IconMotionSample::IDENTITY;
        }
        let p = progress.clamp(0.0, 1.0);
        if p <= 1e-4 {
            return IconMotionSample::IDENTITY;
        }
        let is_m1 = matches!(tier, IconMotionTier::M1);
        let raw = match self {
            Self::Lift => {
                let e = asymmetric_one_shot_envelope(p);
                let (dy, ds) = if is_m1 { (-0.75, 0.03) } else { (-1.8, 0.07) };
                IconMotionSample {
                    translate_dp: Vec2::new(0.0, dy * e),
                    scale_xy: Vec2::new(1.0 + ds * e, 1.0 + ds * e),
                    rotation_deg: 0.0,
                    overshoot: 0.0,
                }
            }
            Self::Bounce => {
                if p >= 1.0 {
                    IconMotionSample::IDENTITY
                } else {
                    let (amp_y, amp_s) = if is_m1 { (0.8, 0.03) } else { (2.0, 0.07) };
                    let (dy, sx, sy) = if p < 0.25 {
                        let s = (std::f32::consts::PI * (p / 0.25)).sin();
                        (
                            amp_y * 0.25 * s,
                            1.0 + amp_s * 0.5 * s,
                            1.0 - amp_s * 0.6 * s,
                        )
                    } else {
                        let s = (std::f32::consts::PI * ((p - 0.25) / 0.75)).sin();
                        (-amp_y * s, 1.0 - amp_s * 0.3 * s, 1.0 + amp_s * s)
                    };
                    IconMotionSample {
                        translate_dp: Vec2::new(0.0, dy),
                        scale_xy: Vec2::new(sx, sy),
                        rotation_deg: 0.0,
                        overshoot: if is_m1 { 0.0 } else { 0.06 },
                    }
                }
            }
            Self::Spin { direction } => IconMotionSample {
                translate_dp: Vec2::ZERO,
                scale_xy: Vec2::ONE,
                rotation_deg: direction.sign() * 360.0 * p,
                overshoot: 0.0,
            },
            Self::HalfTurn { direction } => {
                if p >= 1.0 {
                    IconMotionSample::IDENTITY
                } else {
                    let envelope = (std::f32::consts::PI * p).sin();
                    IconMotionSample {
                        translate_dp: Vec2::ZERO,
                        scale_xy: Vec2::ONE,
                        rotation_deg: direction.sign() * 180.0 * envelope,
                        overshoot: 0.0,
                    }
                }
            }
            Self::QuarterTurn { direction } => {
                if p >= 1.0 {
                    IconMotionSample::IDENTITY
                } else {
                    let envelope = (std::f32::consts::PI * p).sin();
                    IconMotionSample {
                        translate_dp: Vec2::ZERO,
                        scale_xy: Vec2::ONE,
                        rotation_deg: direction.sign() * 90.0 * envelope,
                        overshoot: 0.0,
                    }
                }
            }
            Self::Wiggle => {
                if p >= 1.0 {
                    IconMotionSample::IDENTITY
                } else {
                    let peak_deg = match tier {
                        IconMotionTier::M0 | IconMotionTier::M1 => 0.0,
                        IconMotionTier::M2 => 10.0,
                        IconMotionTier::M3 | IconMotionTier::M4 => 16.0,
                    };
                    let wave = (std::f32::consts::TAU * p).sin() * (1.0 - 0.35 * p);
                    IconMotionSample {
                        translate_dp: Vec2::ZERO,
                        scale_xy: Vec2::ONE,
                        rotation_deg: peak_deg * wave,
                        overshoot: 0.0,
                    }
                }
            }
            Self::Nudge { direction } => {
                let e = asymmetric_one_shot_envelope(p);
                let dist = if is_m1 { 0.8 } else { 1.8 };
                let dir = direction.unit_vec();
                IconMotionSample {
                    translate_dp: Vec2::new(dir.x * dist * e, dir.y * dist * e),
                    scale_xy: Vec2::ONE,
                    rotation_deg: 0.0,
                    overshoot: 0.0,
                }
            }
            Self::Flip { axis } => {
                let e = asymmetric_one_shot_envelope(p);
                let shrink = if is_m1 { 0.04 } else { 0.08 };
                let scale_xy = match axis {
                    FlipAxis::Horizontal => Vec2::new(1.0 - shrink * e, 1.0),
                    FlipAxis::Vertical => Vec2::new(1.0, 1.0 - shrink * e),
                };
                IconMotionSample {
                    translate_dp: Vec2::ZERO,
                    scale_xy,
                    rotation_deg: 0.0,
                    overshoot: 0.0,
                }
            }
            Self::PulseScale => {
                let e = asymmetric_one_shot_envelope(p);
                let ds = if is_m1 { 0.035 } else { 0.07 };
                IconMotionSample {
                    translate_dp: Vec2::ZERO,
                    scale_xy: Vec2::new(1.0 + ds * e, 1.0 + ds * e),
                    rotation_deg: 0.0,
                    overshoot: 0.0,
                }
            }
        };
        tier.clamp_sample(raw, self.rotation_exemption())
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IconMotionTier {
    M0,
    M1,
    M2,
    M3,
    M4,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconMotionLimits {
    pub max_translate_dp: f32,
    pub min_scale: f32,
    pub max_scale: f32,
    pub max_rotation_deg: f32,
    pub max_overshoot: f32,
    pub max_duration: DurationToken,
    pub max_state_morph_duration: DurationToken,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconMotionSample {
    pub translate_dp: Vec2,
    pub scale_xy: Vec2,
    pub rotation_deg: f32,
    pub overshoot: f32,
}

impl Default for IconMotionSample {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl IconMotionSample {
    pub const IDENTITY: Self = Self {
        translate_dp: Vec2::ZERO,
        scale_xy: Vec2::ONE,
        rotation_deg: 0.0,
        overshoot: 0.0,
    };
}

impl IconMotionTier {
    #[must_use]
    pub const fn limits(self) -> IconMotionLimits {
        match self {
            Self::M0 => IconMotionLimits {
                max_translate_dp: 0.0,
                min_scale: 1.0,
                max_scale: 1.0,
                max_rotation_deg: 0.0,
                max_overshoot: 0.0,
                max_duration: DurationToken::Instant,
                max_state_morph_duration: DurationToken::Instant,
            },
            Self::M1 => IconMotionLimits {
                max_translate_dp: 1.0,
                min_scale: 0.95,
                max_scale: 1.04,
                max_rotation_deg: 0.0,
                max_overshoot: 0.0,
                max_duration: DurationToken::PopupSlide,
                max_state_morph_duration: DurationToken::PopupSlide,
            },
            Self::M2 => IconMotionLimits {
                max_translate_dp: 2.0,
                min_scale: 0.92,
                max_scale: 1.08,
                max_rotation_deg: 12.0,
                max_overshoot: 0.0,
                max_duration: DurationToken::Gentle,
                max_state_morph_duration: DurationToken::Slow,
            },
            Self::M3 => IconMotionLimits {
                max_translate_dp: 2.5,
                min_scale: 0.90,
                max_scale: 1.12,
                max_rotation_deg: 25.0,
                max_overshoot: 0.08,
                max_duration: DurationToken::Long,
                max_state_morph_duration: DurationToken::Expressive,
            },
            Self::M4 => IconMotionLimits {
                max_translate_dp: 2.5,
                min_scale: 0.90,
                max_scale: 1.12,
                max_rotation_deg: 360.0,
                max_overshoot: 0.08,
                max_duration: DurationToken::Long,
                max_state_morph_duration: DurationToken::Long,
            },
        }
    }

    #[must_use]
    pub const fn min_tier(self, other: Self) -> Self {
        if (self as u8) <= (other as u8) {
            self
        } else {
            other
        }
    }

    #[must_use]
    pub fn clamp_translate_dp(self, delta: Vec2) -> Vec2 {
        let max_dp = self.limits().max_translate_dp;
        if max_dp <= 0.0 || !delta.x.is_finite() || !delta.y.is_finite() {
            return Vec2::ZERO;
        }
        let len_sq = delta.x * delta.x + delta.y * delta.y;
        let max_sq = max_dp * max_dp;
        if len_sq <= max_sq {
            delta
        } else {
            let scale = max_dp / len_sq.sqrt();
            Vec2::new(delta.x * scale, delta.y * scale)
        }
    }

    #[must_use]
    pub fn clamp_scale(self, scale: f32) -> f32 {
        let limits = self.limits();
        if !scale.is_finite() {
            return 1.0;
        }
        scale.clamp(limits.min_scale, limits.max_scale)
    }

    #[must_use]
    pub fn clamp_scale_xy(self, scale: Vec2) -> Vec2 {
        Vec2::new(self.clamp_scale(scale.x), self.clamp_scale(scale.y))
    }

    #[must_use]
    pub fn clamp_rotation_deg(self, deg: f32, exemption: RotationExemption) -> f32 {
        if !deg.is_finite() {
            return 0.0;
        }
        match self {
            Self::M0 | Self::M1 => 0.0,
            Self::M2 | Self::M3 => {
                let max_deg = self.limits().max_rotation_deg.max(exemption.max_deg());
                deg.clamp(-max_deg, max_deg)
            }
            Self::M4 => deg,
        }
    }

    #[must_use]
    pub fn clamp_rotation_rad(self, rad: f32, exemption: RotationExemption) -> f32 {
        if !rad.is_finite() {
            return 0.0;
        }
        self.clamp_rotation_deg(rad.to_degrees(), exemption)
            .to_radians()
    }

    #[must_use]
    pub fn clamp_overshoot(self, overshoot: f32) -> f32 {
        let max_over = self.limits().max_overshoot;
        if max_over <= 0.0 || !overshoot.is_finite() || overshoot <= 0.0 {
            return 0.0;
        }
        overshoot.clamp(0.0, max_over)
    }

    #[must_use]
    pub const fn clamp_duration(
        self,
        duration: DurationToken,
        is_state_morph: bool,
    ) -> DurationToken {
        let limits = self.limits();
        let cap = if is_state_morph {
            limits.max_state_morph_duration
        } else {
            limits.max_duration
        };
        if duration.millis() <= cap.millis() {
            duration
        } else {
            cap
        }
    }

    #[must_use]
    pub fn clamp_sample(
        self,
        sample: IconMotionSample,
        exemption: RotationExemption,
    ) -> IconMotionSample {
        IconMotionSample {
            translate_dp: self.clamp_translate_dp(sample.translate_dp),
            scale_xy: self.clamp_scale_xy(sample.scale_xy),
            rotation_deg: self.clamp_rotation_deg(sample.rotation_deg, exemption),
            overshoot: self.clamp_overshoot(sample.overshoot),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SemanticIconMotion {
    SubtlePress,
    ButtonLift,
    ExpandRotate,
    SemanticRig,
    EyeBlink,
    SortArrows,
    CopyCheck,
    HoverDwellPulse,
    ActiveSpin,
}

impl SemanticIconMotion {
    #[must_use]
    pub const fn tier(self) -> IconMotionTier {
        match self {
            Self::SubtlePress => IconMotionTier::M1,
            Self::ButtonLift | Self::ExpandRotate => IconMotionTier::M2,
            Self::SemanticRig
            | Self::EyeBlink
            | Self::SortArrows
            | Self::CopyCheck
            | Self::HoverDwellPulse => IconMotionTier::M3,
            Self::ActiveSpin => IconMotionTier::M4,
        }
    }

    #[must_use]
    pub const fn spring_profile(self) -> IconSpringProfile {
        match self {
            Self::ExpandRotate => IconSpringProfile::SpatialStandard,
            Self::SortArrows | Self::CopyCheck => IconSpringProfile::SpatialExpressive,
            Self::SubtlePress
            | Self::ButtonLift
            | Self::SemanticRig
            | Self::EyeBlink
            | Self::HoverDwellPulse
            | Self::ActiveSpin => IconSpringProfile::EffectsFast,
        }
    }

    #[must_use]
    pub const fn default_spec(self) -> IconMotionSpec {
        match self {
            Self::SubtlePress => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::Press,
                duration: DurationToken::PopupSlide,
                easing: EasingToken::Linear,
                enter_delay: EnterDelayToken::None,
                cooldown: CooldownToken::None,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::ButtonLift => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                duration: DurationToken::Gentle,
                easing: EasingToken::Linear,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::ExpandRotate => IconMotionSpec::StateMorph {
                category: MotionCategory::Movement,
                trigger: MorphTrigger::StateChange,
                enter_duration: DurationToken::Gentle,
                exit_duration: DurationToken::Medium,
                interrupt: InterruptPolicy::ReverseSmooth,
            },
            Self::SemanticRig => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                duration: DurationToken::Moderate,
                easing: EasingToken::Linear,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::EyeBlink => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                duration: DurationToken::Moderate,
                easing: EasingToken::Linear,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Long,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::SortArrows => IconMotionSpec::StateMorph {
                category: MotionCategory::Movement,
                trigger: MorphTrigger::StateChange,
                enter_duration: DurationToken::Moderate,
                exit_duration: DurationToken::Gentle,
                interrupt: InterruptPolicy::ReverseSmooth,
            },
            Self::CopyCheck => IconMotionSpec::StateMorph {
                category: MotionCategory::Movement,
                trigger: MorphTrigger::StateChange,
                enter_duration: DurationToken::Moderate,
                exit_duration: DurationToken::Medium,
                interrupt: InterruptPolicy::ReverseSmooth,
            },
            Self::HoverDwellPulse => IconMotionSpec::AmbientLoop {
                kind: AmbientLoopKind::HoverDwellLoop {
                    dwell: DwellToken::Standard,
                    cap: LoopCapToken::THREE_CYCLES,
                },
                cycle_duration: LoopCycleToken::Gentle,
            },
            Self::ActiveSpin => IconMotionSpec::AmbientLoop {
                kind: AmbientLoopKind::ActiveStateLoop,
                cycle_duration: LoopCycleToken::Standard,
            },
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconMotionOverride {
    #[default]
    Default,
    Disabled,
    Profile(IconMotionProfile),
    Preset(SemanticIconMotion),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconMotionSlot {
    max_tier: IconMotionTier,
}

impl IconMotionSlot {
    #[must_use]
    pub const fn new(max_tier: IconMotionTier) -> Self {
        Self { max_tier }
    }

    #[must_use]
    pub const fn max_tier(self) -> IconMotionTier {
        self.max_tier
    }

    #[must_use]
    pub const fn is_silent(self) -> bool {
        matches!(self.max_tier, IconMotionTier::M0)
    }

    #[must_use]
    pub const fn effective_tier(self, requested: IconMotionTier) -> IconMotionTier {
        self.max_tier.min_tier(requested)
    }

    #[must_use]
    pub const fn clamp_spec(self, spec: IconMotionSpec) -> Option<IconMotionSpec> {
        if self.is_silent() {
            return None;
        }
        match spec {
            IconMotionSpec::OneShot {
                category,
                trigger,
                duration,
                easing,
                enter_delay,
                cooldown,
                interrupt,
            } => Some(IconMotionSpec::OneShot {
                category,
                trigger,
                duration: self.max_tier.clamp_duration(duration, false),
                easing,
                enter_delay,
                cooldown,
                interrupt,
            }),
            IconMotionSpec::StateMorph {
                category,
                trigger,
                enter_duration,
                exit_duration,
                interrupt,
            } => {
                let clamped_enter = self.max_tier.clamp_duration(enter_duration, true);
                let clamped_exit = effective_exit_duration(
                    clamped_enter,
                    self.max_tier.clamp_duration(exit_duration, true),
                );
                Some(IconMotionSpec::StateMorph {
                    category,
                    trigger,
                    enter_duration: clamped_enter,
                    exit_duration: clamped_exit,
                    interrupt,
                })
            }
            IconMotionSpec::AmbientLoop {
                kind,
                cycle_duration,
            } => {
                let allowed = match kind {
                    AmbientLoopKind::HoverDwellLoop { .. } => {
                        (self.max_tier as u8) >= (IconMotionTier::M3 as u8)
                    }
                    AmbientLoopKind::ActiveStateLoop => {
                        (self.max_tier as u8) >= (IconMotionTier::M4 as u8)
                    }
                };
                if !allowed {
                    return None;
                }
                Some(IconMotionSpec::AmbientLoop {
                    kind,
                    cycle_duration,
                })
            }
        }
    }

    #[must_use]
    pub const fn resolve_override(
        self,
        default_preset: SemanticIconMotion,
        override_mode: IconMotionOverride,
    ) -> Option<IconMotionSpec> {
        if self.is_silent() {
            return None;
        }
        let spec = match override_mode {
            IconMotionOverride::Default => default_preset.default_spec(),
            IconMotionOverride::Disabled => return None,
            IconMotionOverride::Profile(profile) => profile.default_spec(),
            IconMotionOverride::Preset(preset) => preset.default_spec(),
        };
        self.clamp_spec(spec)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EnterDelayToken {
    None,
    Micro,
    Intent,
}

impl EnterDelayToken {
    #[must_use]
    pub const fn millis(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Micro => ENTER_DELAY_MICRO_MS,
            Self::Intent => ENTER_DELAY_INTENT_MS,
        }
    }

    #[must_use]
    pub const fn duration(self) -> Duration {
        Duration::from_millis(self.millis() as u64)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DwellToken {
    Short,
    Standard,
}

impl DwellToken {
    #[must_use]
    pub const fn millis(self) -> u32 {
        match self {
            Self::Short => DWELL_SHORT_MS,
            Self::Standard => DWELL_STANDARD_MS,
        }
    }

    #[must_use]
    pub const fn duration(self) -> Duration {
        Duration::from_millis(self.millis() as u64)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CooldownToken {
    None,
    Standard,
    Long,
}

impl CooldownToken {
    #[must_use]
    pub const fn millis(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Standard => COOLDOWN_STANDARD_MS,
            Self::Long => COOLDOWN_LONG_MS,
        }
    }

    #[must_use]
    pub const fn duration(self) -> Duration {
        Duration::from_millis(self.millis() as u64)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum LoopCapInner {
    MaxCycles(u8),
    MaxDurationSecs(u8),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LoopCapToken {
    inner: LoopCapInner,
}

impl LoopCapToken {
    pub const ONE_CYCLE: Self = Self {
        inner: LoopCapInner::MaxCycles(1),
    };
    pub const TWO_CYCLES: Self = Self {
        inner: LoopCapInner::MaxCycles(2),
    };
    pub const THREE_CYCLES: Self = Self {
        inner: LoopCapInner::MaxCycles(MAX_HOVER_LOOP_CYCLES),
    };
    pub const ONE_SEC: Self = Self {
        inner: LoopCapInner::MaxDurationSecs(1),
    };
    pub const TWO_SECS: Self = Self {
        inner: LoopCapInner::MaxDurationSecs(2),
    };
    pub const THREE_SECS: Self = Self {
        inner: LoopCapInner::MaxDurationSecs(MAX_HOVER_LOOP_SECS),
    };

    #[must_use]
    pub const fn max_cycles(cycles: u8) -> Option<Self> {
        if cycles >= 1 && cycles <= MAX_HOVER_LOOP_CYCLES {
            Some(Self {
                inner: LoopCapInner::MaxCycles(cycles),
            })
        } else {
            None
        }
    }

    #[must_use]
    pub const fn max_cycles_clamped(cycles: u8) -> Self {
        let clamped = if cycles < 1 {
            1
        } else if cycles > MAX_HOVER_LOOP_CYCLES {
            MAX_HOVER_LOOP_CYCLES
        } else {
            cycles
        };
        Self {
            inner: LoopCapInner::MaxCycles(clamped),
        }
    }

    #[must_use]
    pub const fn max_duration_secs(secs: u8) -> Option<Self> {
        if secs >= 1 && secs <= MAX_HOVER_LOOP_SECS {
            Some(Self {
                inner: LoopCapInner::MaxDurationSecs(secs),
            })
        } else {
            None
        }
    }

    #[must_use]
    pub const fn max_duration_secs_clamped(secs: u8) -> Self {
        let clamped = if secs < 1 {
            1
        } else if secs > MAX_HOVER_LOOP_SECS {
            MAX_HOVER_LOOP_SECS
        } else {
            secs
        };
        Self {
            inner: LoopCapInner::MaxDurationSecs(clamped),
        }
    }

    #[must_use]
    pub const fn as_max_cycles(self) -> Option<u8> {
        match self.inner {
            LoopCapInner::MaxCycles(c) => Some(c),
            LoopCapInner::MaxDurationSecs(_) => None,
        }
    }

    #[must_use]
    pub const fn as_max_duration(self) -> Option<Duration> {
        match self.inner {
            LoopCapInner::MaxCycles(_) => None,
            LoopCapInner::MaxDurationSecs(s) => Some(Duration::from_secs(s as u64)),
        }
    }

    #[must_use]
    pub fn is_reached(self, completed_cycles: u8, elapsed: Duration) -> bool {
        match self.inner {
            LoopCapInner::MaxCycles(max_c) => completed_cycles >= max_c,
            LoopCapInner::MaxDurationSecs(max_s) => elapsed >= Duration::from_secs(max_s as u64),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OneShotTrigger {
    HoverEnter,
    HoverDwell(DwellToken),
    Press,
    Release,
    FocusVisible,
}

impl OneShotTrigger {
    #[must_use]
    pub const fn priority(self) -> TriggerPriority {
        match self {
            Self::HoverEnter | Self::HoverDwell(_) | Self::FocusVisible => {
                TriggerPriority::HoverOrFocus
            }
            Self::Press | Self::Release => TriggerPriority::PressOrRelease,
        }
    }

    #[must_use]
    pub const fn uses_cooldown(self) -> bool {
        matches!(self, Self::HoverEnter | Self::HoverDwell(_))
    }

    #[must_use]
    pub const fn counts_toward_hover_budget(self) -> bool {
        matches!(self, Self::HoverEnter | Self::HoverDwell(_))
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MorphTrigger {
    StateChange,
    HoverHold,
    PressHold,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AmbientLoopKind {
    HoverDwellLoop {
        dwell: DwellToken,
        cap: LoopCapToken,
    },
    ActiveStateLoop,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum InterruptPolicy {
    FinishCurrent,
    ReverseSmooth,
    SnapReset,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum TriggerPriority {
    HoverOrFocus = 1,
    PressOrRelease = 2,
    StateChange = 3,
    HardSuppress = 4,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconMotionSpec {
    OneShot {
        category: MotionCategory,
        trigger: OneShotTrigger,
        duration: DurationToken,
        easing: EasingToken,
        enter_delay: EnterDelayToken,
        cooldown: CooldownToken,
        interrupt: InterruptPolicy,
    },
    StateMorph {
        category: MotionCategory,
        trigger: MorphTrigger,
        enter_duration: DurationToken,
        exit_duration: DurationToken,
        interrupt: InterruptPolicy,
    },
    AmbientLoop {
        kind: AmbientLoopKind,
        cycle_duration: LoopCycleToken,
    },
}

#[must_use]
pub const fn effective_exit_duration(
    enter_duration: DurationToken,
    exit_duration: DurationToken,
) -> DurationToken {
    if exit_duration.millis() <= enter_duration.millis() {
        exit_duration
    } else {
        enter_duration
    }
}

impl IconMotionSpec {
    #[must_use]
    pub const fn one_shot(
        category: MotionCategory,
        trigger: OneShotTrigger,
        duration: DurationToken,
        easing: EasingToken,
        enter_delay: EnterDelayToken,
        cooldown: CooldownToken,
    ) -> Self {
        Self::OneShot {
            category,
            trigger,
            duration,
            easing,
            enter_delay,
            cooldown,
            interrupt: InterruptPolicy::FinishCurrent,
        }
    }

    #[must_use]
    pub const fn state_morph(
        category: MotionCategory,
        trigger: MorphTrigger,
        enter_duration: DurationToken,
        exit_duration: DurationToken,
    ) -> Self {
        Self::StateMorph {
            category,
            trigger,
            enter_duration,
            exit_duration: effective_exit_duration(enter_duration, exit_duration),
            interrupt: InterruptPolicy::ReverseSmooth,
        }
    }

    #[must_use]
    pub const fn default_spring_profile(&self, tier: IconMotionTier) -> IconSpringProfile {
        match self {
            Self::StateMorph { category, .. } => IconSpringProfile::default_for(*category, tier),
            Self::OneShot { .. } | Self::AmbientLoop { .. } => IconSpringProfile::EffectsFast,
        }
    }

    #[must_use]
    pub const fn hover_dwell_loop(
        dwell: DwellToken,
        cap: LoopCapToken,
        cycle_duration: LoopCycleToken,
    ) -> Self {
        Self::AmbientLoop {
            kind: AmbientLoopKind::HoverDwellLoop { dwell, cap },
            cycle_duration,
        }
    }

    #[must_use]
    pub const fn active_state_loop(cycle_duration: LoopCycleToken) -> Self {
        Self::AmbientLoop {
            kind: AmbientLoopKind::ActiveStateLoop,
            cycle_duration,
        }
    }

    #[must_use]
    pub const fn category(&self) -> MotionCategory {
        match self {
            Self::OneShot { category, .. } | Self::StateMorph { category, .. } => *category,
            Self::AmbientLoop { .. } => MotionCategory::Decorative,
        }
    }

    #[must_use]
    pub const fn counts_toward_hover_budget(&self) -> bool {
        match self {
            Self::OneShot { trigger, .. } => trigger.counts_toward_hover_budget(),
            Self::StateMorph { .. } | Self::AmbientLoop { .. } => false,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum IconMotionEvent {
    HoverEnter,
    HoverLeave,
    Press,
    Release,
    FocusVisible,
    FocusLeave,
    StateChange { target: f32 },
    ActiveStarted,
    ActiveEnded,
    HardSuppress,
}

impl IconMotionEvent {
    #[must_use]
    pub const fn priority(self) -> TriggerPriority {
        match self {
            Self::HoverEnter | Self::HoverLeave | Self::FocusVisible | Self::FocusLeave => {
                TriggerPriority::HoverOrFocus
            }
            Self::Press | Self::Release => TriggerPriority::PressOrRelease,
            Self::StateChange { .. } | Self::ActiveStarted | Self::ActiveEnded => {
                TriggerPriority::StateChange
            }
            Self::HardSuppress => TriggerPriority::HardSuppress,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum IconMotionPhase {
    Idle,
    PendingDelay {
        fire_at: Instant,
    },
    PendingDwell {
        fire_at: Instant,
    },
    Playing {
        progress: f32,
        priority: TriggerPriority,
    },
    Finishing {
        progress: f32,
    },
    Morphing {
        progress: f32,
        velocity: f32,
        target: f32,
    },
    Looping {
        phase: f32,
        completed_cycles: u8,
        started_at: Instant,
    },
    CappedRest,
}

impl IconMotionPhase {
    #[must_use]
    pub const fn is_continuous(self) -> bool {
        matches!(
            self,
            Self::Playing { .. }
                | Self::Finishing { .. }
                | Self::Morphing { .. }
                | Self::Looping { .. }
        )
    }

    #[must_use]
    pub const fn is_finishing(self) -> bool {
        matches!(self, Self::Finishing { .. })
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconMotionStepOutcome {
    pub progress: f32,
    pub is_animating: bool,
    pub wake_after: Option<Duration>,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconMotionState {
    spec: IconMotionSpec,
    phase: IconMotionPhase,
    stable_progress: f32,
    spring_profile: IconSpringProfile,
    max_overshoot: f32,
    last_finished_at: Option<Instant>,
    hovered: bool,
    pressed: bool,
    focused: bool,
    active: bool,
    disabled: bool,
    suppress_hover_reentry: bool,
}

impl IconMotionState {
    #[must_use]
    pub const fn new(spec: IconMotionSpec) -> Self {
        let (spring_profile, max_overshoot) = match spec {
            IconMotionSpec::StateMorph {
                category: MotionCategory::SurfaceFade,
                ..
            } => (IconSpringProfile::EffectsFast, 0.0),
            IconMotionSpec::StateMorph { enter_duration, .. } => {
                if enter_duration.millis() >= DurationToken::Moderate.millis() {
                    (IconSpringProfile::SpatialExpressive, 0.08)
                } else {
                    (IconSpringProfile::SpatialStandard, 0.0)
                }
            }
            IconMotionSpec::OneShot { .. } | IconMotionSpec::AmbientLoop { .. } => {
                (IconSpringProfile::EffectsFast, 0.0)
            }
        };
        Self {
            spec,
            phase: IconMotionPhase::Idle,
            stable_progress: 0.0,
            spring_profile,
            max_overshoot,
            last_finished_at: None,
            hovered: false,
            pressed: false,
            focused: false,
            active: false,
            disabled: false,
            suppress_hover_reentry: false,
        }
    }

    #[must_use]
    pub fn with_spring_profile(mut self, profile: IconSpringProfile, tier: IconMotionTier) -> Self {
        self.set_spring_profile(profile, tier);
        self
    }

    pub fn set_spring_profile(&mut self, profile: IconSpringProfile, tier: IconMotionTier) {
        let clamped = profile.clamped_for_tier(tier);
        self.spring_profile = clamped;
        self.max_overshoot = clamped.allowed_overshoot_for_tier(tier);
    }

    #[must_use]
    pub const fn spring_profile(&self) -> IconSpringProfile {
        self.spring_profile
    }

    #[must_use]
    pub fn with_initial_progress(spec: IconMotionSpec, initial_progress: f32) -> Self {
        let mut state = Self::new(spec);
        if matches!(spec, IconMotionSpec::StateMorph { .. }) {
            state.stable_progress = sanitize_unit(initial_progress);
        }
        state
    }

    #[must_use]
    pub const fn spec(&self) -> IconMotionSpec {
        self.spec
    }

    #[must_use]
    pub const fn phase(&self) -> IconMotionPhase {
        self.phase
    }

    #[must_use]
    pub const fn last_finished_at(&self) -> Option<Instant> {
        self.last_finished_at
    }

    pub fn set_disabled(
        &mut self,
        disabled: bool,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> IconMotionStepOutcome {
        self.disabled = disabled;
        if disabled {
            self.apply_hard_suppress();
        }
        self.resolve(now, policy, category)
    }

    pub fn set_suppress_hover_reentry(&mut self, suppress: bool) {
        self.suppress_hover_reentry = suppress;
    }

    pub fn snap_reset(&mut self) {
        self.phase = IconMotionPhase::Idle;
        if !matches!(self.spec, IconMotionSpec::StateMorph { .. }) {
            self.stable_progress = 0.0;
        }
    }

    #[must_use]
    pub fn resolve(
        &self,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> IconMotionStepOutcome {
        if self.is_suppressed(policy, category) {
            return IconMotionStepOutcome {
                progress: self.suppressed_progress(),
                is_animating: false,
                wake_after: None,
            };
        }
        self.current_outcome(now)
    }

    pub fn handle_event(
        &mut self,
        event: IconMotionEvent,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> IconMotionStepOutcome {
        match event {
            IconMotionEvent::HoverEnter => self.hovered = true,
            IconMotionEvent::HoverLeave => self.hovered = false,
            IconMotionEvent::Press => self.pressed = true,
            IconMotionEvent::Release => self.pressed = false,
            IconMotionEvent::FocusVisible => self.focused = true,
            IconMotionEvent::FocusLeave => self.focused = false,
            IconMotionEvent::ActiveStarted => self.active = true,
            IconMotionEvent::ActiveEnded => self.active = false,
            IconMotionEvent::StateChange { .. } => {}
            IconMotionEvent::HardSuppress => {
                self.apply_hard_suppress();
                return self.current_outcome(now);
            }
        }

        if self.is_suppressed(policy, category) {
            self.apply_hard_suppress_for_morph_target(event);
            return IconMotionStepOutcome {
                progress: self.suppressed_progress(),
                is_animating: false,
                wake_after: None,
            };
        }

        match self.spec {
            IconMotionSpec::OneShot {
                trigger,
                enter_delay,
                cooldown,
                interrupt,
                ..
            } => self.handle_one_shot_event(event, now, trigger, enter_delay, cooldown, interrupt),
            IconMotionSpec::StateMorph {
                trigger, interrupt, ..
            } => self.handle_state_morph_event(event, trigger, interrupt),
            IconMotionSpec::AmbientLoop { kind, .. } => {
                self.handle_ambient_loop_event(event, now, kind)
            }
        }

        self.current_outcome(now)
    }

    pub fn step(
        &mut self,
        dt: f32,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> IconMotionStepOutcome {
        if self.is_suppressed(policy, category) {
            self.apply_hard_suppress();
            return IconMotionStepOutcome {
                progress: self.suppressed_progress(),
                is_animating: false,
                wake_after: None,
            };
        }

        let clean_dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };

        match self.phase {
            IconMotionPhase::Idle | IconMotionPhase::CappedRest => {}
            IconMotionPhase::PendingDelay { fire_at } => {
                if !self.hovered {
                    self.phase = IconMotionPhase::Idle;
                } else if now >= fire_at {
                    self.phase = IconMotionPhase::Playing {
                        progress: 0.0,
                        priority: TriggerPriority::HoverOrFocus,
                    };
                }
            }
            IconMotionPhase::PendingDwell { fire_at } => {
                if !self.hovered {
                    self.phase = IconMotionPhase::Idle;
                } else if now >= fire_at {
                    match self.spec {
                        IconMotionSpec::OneShot { .. } => {
                            self.phase = IconMotionPhase::Playing {
                                progress: 0.0,
                                priority: TriggerPriority::HoverOrFocus,
                            };
                        }
                        IconMotionSpec::AmbientLoop {
                            kind: AmbientLoopKind::HoverDwellLoop { .. },
                            ..
                        } => {
                            self.phase = IconMotionPhase::Looping {
                                phase: 0.0,
                                completed_cycles: 0,
                                started_at: now,
                            };
                        }
                        _ => {
                            self.phase = IconMotionPhase::Idle;
                        }
                    }
                }
            }
            IconMotionPhase::Playing { progress, priority } => {
                if let IconMotionSpec::OneShot { duration, .. } = self.spec {
                    let eff_secs = policy.effective_duration_for(category, duration);
                    if eff_secs <= 0.0 {
                        self.finish_one_shot(now);
                    } else if clean_dt > 0.0 {
                        let (next_p, done) = advance_one_shot(progress, clean_dt, eff_secs);
                        if done {
                            self.finish_one_shot(now);
                        } else {
                            self.phase = IconMotionPhase::Playing {
                                progress: next_p,
                                priority,
                            };
                        }
                    }
                } else {
                    self.phase = IconMotionPhase::Idle;
                }
            }
            IconMotionPhase::Finishing { progress } => {
                if let IconMotionSpec::OneShot {
                    duration,
                    interrupt,
                    ..
                } = self.spec
                {
                    let eff_secs = policy.effective_duration_for(category, duration);
                    if eff_secs <= 0.0 {
                        self.finish_one_shot(now);
                    } else if clean_dt > 0.0 {
                        let (next_p, done) = match interrupt {
                            InterruptPolicy::ReverseSmooth => {
                                let step_p = clean_dt / eff_secs;
                                let p = (progress - step_p).max(0.0);
                                (p, p <= 0.0)
                            }
                            InterruptPolicy::FinishCurrent => {
                                advance_one_shot(progress, clean_dt, eff_secs)
                            }
                            InterruptPolicy::SnapReset => (0.0, true),
                        };
                        if done {
                            self.finish_one_shot(now);
                        } else {
                            self.phase = IconMotionPhase::Finishing { progress: next_p };
                        }
                    }
                } else {
                    self.phase = IconMotionPhase::Idle;
                }
            }
            IconMotionPhase::Morphing {
                progress,
                velocity,
                target,
            } => {
                if let IconMotionSpec::StateMorph {
                    enter_duration,
                    exit_duration,
                    ..
                } = self.spec
                {
                    let base_token = if target >= progress {
                        enter_duration
                    } else {
                        effective_exit_duration(enter_duration, exit_duration)
                    };
                    let clean_target = sanitize_unit(target);
                    let base_secs = base_token.secs();
                    if !progress.is_finite() || !velocity.is_finite() || base_secs <= 0.0 {
                        self.stable_progress = clean_target;
                        self.phase = IconMotionPhase::Idle;
                    } else if clean_dt > 0.0 {
                        let active_profile = self.spring_profile.resolve_for_policy(policy);
                        let allowed_over = if active_profile == IconSpringProfile::EffectsFast {
                            0.0
                        } else {
                            self.max_overshoot.max(0.0)
                        };
                        let mut spring = active_profile.spring_for_duration(base_secs, progress);
                        spring.velocity = velocity;
                        spring.set_target(clean_target);
                        let moving = spring.step_with_category(clean_dt, policy, category);
                        if moving && spring.value.is_finite() && spring.velocity.is_finite() {
                            self.phase = IconMotionPhase::Morphing {
                                progress: spring.value.clamp(-allowed_over, 1.0 + allowed_over),
                                velocity: spring.velocity,
                                target: clean_target,
                            };
                        } else {
                            self.stable_progress = clean_target;
                            self.phase = IconMotionPhase::Idle;
                        }
                    }
                } else {
                    self.phase = IconMotionPhase::Idle;
                }
            }
            IconMotionPhase::Looping {
                phase,
                completed_cycles,
                started_at,
            } => {
                if let IconMotionSpec::AmbientLoop {
                    kind,
                    cycle_duration,
                } = self.spec
                {
                    let eff_secs = policy.effective_loop_cycle_for(category, cycle_duration);
                    if eff_secs <= 0.0 {
                        self.phase = IconMotionPhase::Idle;
                    } else {
                        let base_phase = if phase.is_finite() && phase >= 0.0 {
                            phase
                        } else {
                            0.0
                        };
                        let raw_next = base_phase + clean_dt / eff_secs;
                        let (next_phase, added_cycles) = if !raw_next.is_finite() {
                            (0.0, u8::MAX)
                        } else if raw_next >= 1.0 {
                            let whole = raw_next.floor();
                            let cycles = if whole >= f32::from(u8::MAX) {
                                u8::MAX
                            } else {
                                whole as u8
                            };
                            ((raw_next - whole).clamp(0.0, 1.0 - f32::EPSILON), cycles)
                        } else {
                            (raw_next, 0)
                        };
                        let next_cycles = completed_cycles.saturating_add(added_cycles);
                        match kind {
                            AmbientLoopKind::HoverDwellLoop { cap, .. } => {
                                let elapsed = now.saturating_duration_since(started_at);
                                if !self.hovered {
                                    self.phase = IconMotionPhase::Idle;
                                } else if cap.is_reached(next_cycles, elapsed) {
                                    self.phase = IconMotionPhase::CappedRest;
                                } else {
                                    self.phase = IconMotionPhase::Looping {
                                        phase: next_phase,
                                        completed_cycles: next_cycles,
                                        started_at,
                                    };
                                }
                            }
                            AmbientLoopKind::ActiveStateLoop => {
                                if !self.active {
                                    self.phase = IconMotionPhase::Idle;
                                } else {
                                    self.phase = IconMotionPhase::Looping {
                                        phase: next_phase,
                                        completed_cycles: next_cycles,
                                        started_at,
                                    };
                                }
                            }
                        }
                    }
                } else {
                    self.phase = IconMotionPhase::Idle;
                }
            }
        }

        self.current_outcome(now)
    }

    fn is_suppressed(&self, policy: MotionPolicy, category: MotionCategory) -> bool {
        self.disabled || policy.should_snap_for(category, false)
    }

    fn suppressed_progress(&self) -> f32 {
        match self.spec {
            IconMotionSpec::StateMorph { .. } => self.stable_progress,
            IconMotionSpec::OneShot { .. } | IconMotionSpec::AmbientLoop { .. } => 0.0,
        }
    }

    fn apply_hard_suppress(&mut self) {
        if let IconMotionPhase::Morphing { target, .. } = self.phase {
            self.stable_progress = target;
        }
        self.phase = IconMotionPhase::Idle;
        if !matches!(self.spec, IconMotionSpec::StateMorph { .. }) {
            self.stable_progress = 0.0;
        }
    }

    fn apply_hard_suppress_for_morph_target(&mut self, event: IconMotionEvent) {
        if let IconMotionSpec::StateMorph { trigger, .. } = self.spec {
            match (trigger, event) {
                (MorphTrigger::StateChange, IconMotionEvent::StateChange { target }) => {
                    self.stable_progress = sanitize_unit(target);
                }
                (MorphTrigger::HoverHold, IconMotionEvent::HoverEnter) => {
                    self.stable_progress = 1.0;
                }
                (MorphTrigger::HoverHold, IconMotionEvent::HoverLeave) => {
                    self.stable_progress = 0.0;
                }
                (MorphTrigger::PressHold, IconMotionEvent::Press) => {
                    self.stable_progress = 1.0;
                }
                (
                    MorphTrigger::PressHold,
                    IconMotionEvent::Release | IconMotionEvent::HoverLeave,
                ) => {
                    self.stable_progress = 0.0;
                }
                _ => {}
            }
        }
        self.apply_hard_suppress();
    }

    fn finish_one_shot(&mut self, now: Instant) {
        self.phase = IconMotionPhase::Idle;
        self.last_finished_at = Some(now);
    }

    fn is_in_cooldown(&self, now: Instant, cooldown: CooldownToken) -> bool {
        if cooldown == CooldownToken::None {
            return false;
        }
        self.last_finished_at
            .is_some_and(|finished| now.saturating_duration_since(finished) < cooldown.duration())
    }

    fn current_active_priority(&self) -> Option<TriggerPriority> {
        match self.phase {
            IconMotionPhase::PendingDelay { .. } | IconMotionPhase::PendingDwell { .. } => {
                Some(TriggerPriority::HoverOrFocus)
            }
            IconMotionPhase::Playing { priority, .. } => Some(priority),
            IconMotionPhase::Finishing { .. } => Some(TriggerPriority::HoverOrFocus),
            IconMotionPhase::Morphing { .. } => Some(TriggerPriority::StateChange),
            IconMotionPhase::Looping { .. } => match self.spec {
                IconMotionSpec::AmbientLoop {
                    kind: AmbientLoopKind::ActiveStateLoop,
                    ..
                } => Some(TriggerPriority::StateChange),
                _ => Some(TriggerPriority::HoverOrFocus),
            },
            IconMotionPhase::Idle | IconMotionPhase::CappedRest => None,
        }
    }

    fn handle_one_shot_event(
        &mut self,
        event: IconMotionEvent,
        now: Instant,
        trigger: OneShotTrigger,
        enter_delay: EnterDelayToken,
        cooldown: CooldownToken,
        interrupt: InterruptPolicy,
    ) {
        if let Some(active_prio) = self.current_active_priority()
            && event.priority() > active_prio
        {
            match event {
                IconMotionEvent::StateChange { .. } => {
                    self.phase = IconMotionPhase::Idle;
                    return;
                }
                IconMotionEvent::Press if trigger != OneShotTrigger::Press => {
                    if interrupt != InterruptPolicy::FinishCurrent
                        || matches!(self.phase, IconMotionPhase::PendingDelay { .. })
                    {
                        self.phase = IconMotionPhase::Idle;
                    }
                    return;
                }
                IconMotionEvent::Release if trigger != OneShotTrigger::Release => {
                    if interrupt != InterruptPolicy::FinishCurrent
                        || matches!(self.phase, IconMotionPhase::PendingDelay { .. })
                    {
                        self.phase = IconMotionPhase::Idle;
                    }
                    return;
                }
                _ => {}
            }
        }

        match event {
            IconMotionEvent::HoverEnter => {
                if self.suppress_hover_reentry {
                    return;
                }
                match trigger {
                    OneShotTrigger::HoverEnter => {
                        if self.phase != IconMotionPhase::Idle || self.is_in_cooldown(now, cooldown)
                        {
                            return;
                        }
                        if enter_delay == EnterDelayToken::None {
                            self.phase = IconMotionPhase::Playing {
                                progress: 0.0,
                                priority: TriggerPriority::HoverOrFocus,
                            };
                        } else {
                            self.phase = IconMotionPhase::PendingDelay {
                                fire_at: now + enter_delay.duration(),
                            };
                        }
                    }
                    OneShotTrigger::HoverDwell(dwell) => {
                        if self.phase != IconMotionPhase::Idle || self.is_in_cooldown(now, cooldown)
                        {
                            return;
                        }
                        self.phase = IconMotionPhase::PendingDwell {
                            fire_at: now + dwell.duration(),
                        };
                    }
                    _ => {}
                }
            }
            IconMotionEvent::HoverLeave => match self.phase {
                IconMotionPhase::PendingDelay { .. } | IconMotionPhase::PendingDwell { .. } => {
                    self.phase = IconMotionPhase::Idle;
                }
                IconMotionPhase::Playing {
                    progress,
                    priority: TriggerPriority::HoverOrFocus,
                } => match interrupt {
                    InterruptPolicy::FinishCurrent | InterruptPolicy::ReverseSmooth => {
                        self.phase = IconMotionPhase::Finishing { progress };
                    }
                    InterruptPolicy::SnapReset => {
                        self.phase = IconMotionPhase::Idle;
                    }
                },
                _ => {}
            },
            IconMotionEvent::Press => {
                if trigger == OneShotTrigger::Press {
                    self.phase = IconMotionPhase::Playing {
                        progress: 0.0,
                        priority: TriggerPriority::PressOrRelease,
                    };
                }
            }
            IconMotionEvent::Release => {
                if trigger == OneShotTrigger::Release {
                    self.phase = IconMotionPhase::Playing {
                        progress: 0.0,
                        priority: TriggerPriority::PressOrRelease,
                    };
                }
            }
            IconMotionEvent::FocusVisible => {
                if trigger == OneShotTrigger::FocusVisible && self.phase == IconMotionPhase::Idle {
                    self.phase = IconMotionPhase::Playing {
                        progress: 0.0,
                        priority: TriggerPriority::HoverOrFocus,
                    };
                }
            }
            IconMotionEvent::FocusLeave
            | IconMotionEvent::StateChange { .. }
            | IconMotionEvent::ActiveStarted
            | IconMotionEvent::ActiveEnded
            | IconMotionEvent::HardSuppress => {}
        }
    }

    fn handle_state_morph_event(
        &mut self,
        event: IconMotionEvent,
        trigger: MorphTrigger,
        interrupt: InterruptPolicy,
    ) {
        let next_target = match (trigger, event) {
            (MorphTrigger::StateChange, IconMotionEvent::StateChange { target }) => {
                Some(sanitize_unit(target))
            }
            (MorphTrigger::HoverHold, IconMotionEvent::HoverEnter) => Some(1.0),
            (MorphTrigger::HoverHold, IconMotionEvent::HoverLeave) => Some(0.0),
            (MorphTrigger::PressHold, IconMotionEvent::Press) => Some(1.0),
            (MorphTrigger::PressHold, IconMotionEvent::Release | IconMotionEvent::HoverLeave) => {
                Some(0.0)
            }
            _ => None,
        };

        let Some(target) = next_target else {
            return;
        };

        let (current_progress, current_velocity) = match self.phase {
            IconMotionPhase::Morphing {
                progress, velocity, ..
            } => (progress, velocity),
            _ => (self.stable_progress, 0.0),
        };

        if (target - current_progress).abs() <= 1e-4 && current_velocity.abs() <= 1e-4 {
            self.stable_progress = target;
            self.phase = IconMotionPhase::Idle;
            return;
        }

        if interrupt == InterruptPolicy::SnapReset {
            self.stable_progress = target;
            self.phase = IconMotionPhase::Idle;
            return;
        }

        self.phase = IconMotionPhase::Morphing {
            progress: current_progress,
            velocity: current_velocity,
            target,
        };
    }

    fn handle_ambient_loop_event(
        &mut self,
        event: IconMotionEvent,
        now: Instant,
        kind: AmbientLoopKind,
    ) {
        match kind {
            AmbientLoopKind::HoverDwellLoop { dwell, .. } => match event {
                IconMotionEvent::HoverEnter => {
                    if self.phase == IconMotionPhase::Idle {
                        self.phase = IconMotionPhase::PendingDwell {
                            fire_at: now + dwell.duration(),
                        };
                    }
                }
                IconMotionEvent::HoverLeave => {
                    self.phase = IconMotionPhase::Idle;
                }
                IconMotionEvent::StateChange { .. } | IconMotionEvent::Press => {
                    self.phase = IconMotionPhase::Idle;
                }
                _ => {}
            },
            AmbientLoopKind::ActiveStateLoop => match event {
                IconMotionEvent::ActiveStarted => {
                    if !matches!(self.phase, IconMotionPhase::Looping { .. }) {
                        self.phase = IconMotionPhase::Looping {
                            phase: 0.0,
                            completed_cycles: 0,
                            started_at: now,
                        };
                    }
                }
                IconMotionEvent::ActiveEnded => {
                    self.phase = IconMotionPhase::Idle;
                }
                IconMotionEvent::HoverEnter | IconMotionEvent::HoverLeave => {}
                _ => {}
            },
        }
    }

    fn current_outcome(&self, now: Instant) -> IconMotionStepOutcome {
        match self.phase {
            IconMotionPhase::Idle => IconMotionStepOutcome {
                progress: match self.spec {
                    IconMotionSpec::StateMorph { .. } => self.stable_progress,
                    IconMotionSpec::OneShot { .. } | IconMotionSpec::AmbientLoop { .. } => 0.0,
                },
                is_animating: false,
                wake_after: None,
            },
            IconMotionPhase::CappedRest => IconMotionStepOutcome {
                progress: 0.0,
                is_animating: false,
                wake_after: None,
            },
            IconMotionPhase::PendingDelay { fire_at }
            | IconMotionPhase::PendingDwell { fire_at } => IconMotionStepOutcome {
                progress: 0.0,
                is_animating: false,
                wake_after: Some(fire_at.saturating_duration_since(now)),
            },
            IconMotionPhase::Playing { progress, .. }
            | IconMotionPhase::Finishing { progress, .. } => {
                let eased = match self.spec {
                    IconMotionSpec::OneShot { easing, .. } => easing.sample(progress),
                    _ => progress,
                };
                IconMotionStepOutcome {
                    progress: eased,
                    is_animating: true,
                    wake_after: None,
                }
            }
            IconMotionPhase::Morphing { progress, .. } => IconMotionStepOutcome {
                progress,
                is_animating: true,
                wake_after: None,
            },
            IconMotionPhase::Looping { phase, .. } => IconMotionStepOutcome {
                progress: phase,
                is_animating: true,
                wake_after: None,
            },
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IconMotionSlotKey {
    pub owner_node_key: u64,
    pub slot_id: u16,
}

impl IconMotionSlotKey {
    #[must_use]
    pub const fn new(owner_node_key: u64, slot_id: u16) -> Self {
        Self {
            owner_node_key,
            slot_id,
        }
    }
}

#[derive(Copy, Clone, Debug)]
struct ManagedSlot {
    state: IconMotionState,
    last_touched_seq: u64,
    seen_frame: u64,
}

#[derive(Clone, Debug, Default)]
pub struct IconHoverBudgetManager {
    slots: BTreeMap<IconMotionSlotKey, ManagedSlot>,
    next_seq: u64,
    eviction_count: u64,
    current_frame: u64,
}

impl IconHoverBudgetManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    #[must_use]
    pub fn active_hover_count(&self) -> usize {
        self.slots
            .values()
            .filter(|entry| is_counted_hover_active(&entry.state))
            .count()
    }

    #[must_use]
    pub const fn eviction_count(&self) -> u64 {
        self.eviction_count
    }

    #[must_use]
    pub fn has_continuous_animations(&self) -> bool {
        self.slots
            .values()
            .any(|entry| entry.state.phase().is_continuous())
    }

    #[must_use]
    pub fn next_discrete_wake_in(&self, now: Instant) -> Option<Duration> {
        self.slots
            .values()
            .filter_map(|entry| match entry.state.phase() {
                IconMotionPhase::PendingDelay { fire_at }
                | IconMotionPhase::PendingDwell { fire_at } => {
                    Some(fire_at.saturating_duration_since(now))
                }
                _ => None,
            })
            .min()
    }

    pub fn begin_frame(&mut self, frame: u64) {
        self.current_frame = frame;
    }

    fn ensure_slot_mut(
        &mut self,
        key: IconMotionSlotKey,
        spec: IconMotionSpec,
    ) -> &mut ManagedSlot {
        let seq = self.bump_seq();
        let frame = self.current_frame;
        self.slots
            .entry(key)
            .and_modify(|entry| {
                if entry.state.spec() != spec {
                    entry.state = IconMotionState::new(spec);
                    entry.last_touched_seq = seq;
                }
                entry.seen_frame = frame;
            })
            .or_insert_with(|| ManagedSlot {
                state: IconMotionState::new(spec),
                last_touched_seq: seq,
                seen_frame: frame,
            })
    }

    pub fn ensure_slot(&mut self, key: IconMotionSlotKey, spec: IconMotionSpec) {
        let _ = self.ensure_slot_mut(key, spec);
    }

    pub fn set_slot_spring_profile(
        &mut self,
        key: IconMotionSlotKey,
        profile: IconSpringProfile,
        tier: IconMotionTier,
    ) {
        if let Some(entry) = self.slots.get_mut(&key) {
            entry.state.set_spring_profile(profile, tier);
        }
    }

    #[must_use]
    pub fn slot_state(&self, key: IconMotionSlotKey) -> Option<&IconMotionState> {
        self.slots.get(&key).map(|entry| &entry.state)
    }

    pub fn handle_event(
        &mut self,
        key: IconMotionSlotKey,
        spec: IconMotionSpec,
        event: IconMotionEvent,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> IconMotionStepOutcome {
        let seq = self.bump_seq();
        let frame = self.current_frame;
        let (outcome, newly_counted) = {
            let entry = self.ensure_slot_mut(key, spec);
            entry.seen_frame = frame;
            let was_counted = is_counted_hover_active(&entry.state);
            let out = entry.state.handle_event(event, now, policy, category);
            let newly = !was_counted && is_counted_hover_active(&entry.state);
            if newly {
                entry.last_touched_seq = seq;
            }
            (out, newly)
        };
        if newly_counted {
            self.enforce_hover_budget(Some(key));
        }
        outcome
    }

    pub fn step_slot(
        &mut self,
        key: IconMotionSlotKey,
        dt: f32,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> Option<IconMotionStepOutcome> {
        let seq = self.bump_seq();
        let (outcome, newly_counted) = {
            let entry = self.slots.get_mut(&key)?;
            let was_counted = is_counted_hover_active(&entry.state);
            let out = entry.state.step(dt, now, policy, category);
            let newly = !was_counted && is_counted_hover_active(&entry.state);
            if newly {
                entry.last_touched_seq = seq;
            }
            (out, newly)
        };
        if newly_counted {
            self.enforce_hover_budget(Some(key));
        }
        Some(outcome)
    }

    pub fn step_all(
        &mut self,
        dt: f32,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) {
        let mut last_newly_counted: Option<IconMotionSlotKey> = None;
        for (&key, entry) in &mut self.slots {
            let was_counted = is_counted_hover_active(&entry.state);
            let _ = entry.state.step(dt, now, policy, category);
            if !was_counted && is_counted_hover_active(&entry.state) {
                self.next_seq = self.next_seq.saturating_add(1);
                entry.last_touched_seq = self.next_seq;
                last_newly_counted = Some(key);
            }
        }
        if let Some(protected) = last_newly_counted {
            self.enforce_hover_budget(Some(protected));
        }
    }

    pub fn broadcast_hard_suppress(
        &mut self,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) {
        for entry in self.slots.values_mut() {
            let _ = entry
                .state
                .handle_event(IconMotionEvent::HardSuppress, now, policy, category);
        }
    }

    pub fn remove_slot(&mut self, key: IconMotionSlotKey) -> bool {
        self.slots.remove(&key).is_some()
    }

    pub fn gc_unseen(&mut self, current_frame: u64) {
        self.slots
            .retain(|_, entry| entry.seen_frame >= current_frame);
    }

    fn bump_seq(&mut self) -> u64 {
        self.next_seq = self.next_seq.saturating_add(1);
        self.next_seq
    }

    fn enforce_hover_budget(&mut self, protected: Option<IconMotionSlotKey>) {
        while self.active_hover_count() > MAX_CONCURRENT_HOVER_ICONS {
            let finishing_victim = self
                .slots
                .iter()
                .filter(|(k, entry)| {
                    Some(**k) != protected
                        && is_counted_hover_active(&entry.state)
                        && entry.state.phase().is_finishing()
                })
                .min_by_key(|(_, entry)| entry.last_touched_seq)
                .map(|(k, _)| *k);

            let victim = finishing_victim.or_else(|| {
                self.slots
                    .iter()
                    .filter(|(k, entry)| {
                        Some(**k) != protected && is_counted_hover_active(&entry.state)
                    })
                    .min_by_key(|(_, entry)| entry.last_touched_seq)
                    .map(|(k, _)| *k)
            });

            let Some(victim_key) = victim else {
                break;
            };
            if let Some(entry) = self.slots.get_mut(&victim_key) {
                entry.state.snap_reset();
                self.eviction_count = self.eviction_count.saturating_add(1);
            }
        }
    }
}

fn is_counted_hover_active(state: &IconMotionState) -> bool {
    if !state.spec().counts_toward_hover_budget() {
        return false;
    }
    matches!(
        state.phase(),
        IconMotionPhase::Playing {
            priority: TriggerPriority::HoverOrFocus,
            ..
        } | IconMotionPhase::Finishing { .. }
    )
}

fn sanitize_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn advance_one_shot(progress: f32, dt: f32, effective_secs: f32) -> (f32, bool) {
    const EPS: f32 = 1e-5;
    if !progress.is_finite()
        || !dt.is_finite()
        || !effective_secs.is_finite()
        || effective_secs <= 0.0
    {
        return (0.0, true);
    }
    let next = progress.max(0.0) + dt / effective_secs;
    if !next.is_finite() || next >= 1.0 - EPS {
        (0.0, true)
    } else {
        (next, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::CategoryMotionPolicy;

    #[test]
    fn loop_cap_token_enforces_construction_bounds() {
        assert_eq!(LoopCapToken::max_cycles(0), None);
        assert_eq!(LoopCapToken::max_cycles(4), None);
        assert_eq!(
            LoopCapToken::max_cycles(1).and_then(LoopCapToken::as_max_cycles),
            Some(1)
        );
        assert_eq!(
            LoopCapToken::max_cycles(3).and_then(LoopCapToken::as_max_cycles),
            Some(3)
        );
        assert_eq!(LoopCapToken::max_cycles_clamped(0).as_max_cycles(), Some(1));
        assert_eq!(
            LoopCapToken::max_cycles_clamped(99).as_max_cycles(),
            Some(3)
        );

        assert_eq!(LoopCapToken::max_duration_secs(0), None);
        assert_eq!(LoopCapToken::max_duration_secs(4), None);
        assert_eq!(
            LoopCapToken::max_duration_secs(3).and_then(LoopCapToken::as_max_duration),
            Some(Duration::from_secs(3))
        );
        assert_eq!(
            LoopCapToken::max_duration_secs_clamped(10).as_max_duration(),
            Some(Duration::from_secs(3))
        );
    }

    #[test]
    fn tier_m0_through_m4_hard_clamping_enforces_all_limits() {
        let extreme = IconMotionSample {
            translate_dp: Vec2::new(6.0, 8.0),
            scale_xy: Vec2::new(0.5, 1.5),
            rotation_deg: 90.0,
            overshoot: 0.35,
        };

        let m0 = IconMotionTier::M0.clamp_sample(extreme, RotationExemption::Full360);
        assert_eq!(m0, IconMotionSample::IDENTITY);
        assert_eq!(
            IconMotionTier::M0.clamp_duration(DurationToken::Slow, true),
            DurationToken::Instant
        );

        let m1 = IconMotionTier::M1.clamp_sample(extreme, RotationExemption::Full360);
        assert!((m1.translate_dp.length() - 1.0).abs() < 1e-5);
        assert_eq!(m1.scale_xy, Vec2::new(0.95, 1.04));
        assert_eq!(m1.rotation_deg, 0.0);
        assert_eq!(m1.overshoot, 0.0);
        assert_eq!(
            IconMotionTier::M1.clamp_duration(DurationToken::Medium, false),
            DurationToken::PopupSlide
        );
        assert_eq!(
            IconMotionTier::M1.clamp_duration(DurationToken::Medium, true),
            DurationToken::PopupSlide
        );

        let m2_normal = IconMotionTier::M2.clamp_sample(extreme, RotationExemption::None);
        assert!((m2_normal.translate_dp.length() - 2.0).abs() < 1e-5);
        assert_eq!(m2_normal.scale_xy, Vec2::new(0.92, 1.08));
        assert_eq!(m2_normal.rotation_deg, 12.0);
        assert_eq!(m2_normal.overshoot, 0.0);
        assert_eq!(
            IconMotionTier::M2.clamp_duration(DurationToken::Slow, false),
            DurationToken::Gentle
        );
        assert_eq!(
            IconMotionTier::M2.clamp_duration(DurationToken::Moderate, true),
            DurationToken::Slow
        );
        let m2_morph = IconMotionTier::M2.clamp_sample(extreme, RotationExemption::Half180);
        assert_eq!(m2_morph.rotation_deg, 90.0);

        let m3 = IconMotionTier::M3.clamp_sample(extreme, RotationExemption::None);
        assert!((m3.translate_dp.length() - 2.5).abs() < 1e-5);
        assert_eq!(m3.rotation_deg, 25.0);
        assert_eq!(m3.overshoot, 0.08);
        assert_eq!(
            IconMotionTier::M3.clamp_duration(DurationToken::Long, false),
            DurationToken::Long
        );
        assert_eq!(
            IconMotionTier::M3.clamp_duration(DurationToken::Long, true),
            DurationToken::Expressive
        );

        assert_eq!(
            IconMotionTier::M4.clamp_duration(DurationToken::Long, false),
            DurationToken::Long
        );

        let nan_sample = IconMotionSample {
            translate_dp: Vec2::new(f32::NAN, f32::INFINITY),
            scale_xy: Vec2::new(f32::NAN, f32::NEG_INFINITY),
            rotation_deg: f32::NAN,
            overshoot: f32::INFINITY,
        };
        assert_eq!(
            IconMotionTier::M3.clamp_sample(nan_sample, RotationExemption::None),
            IconMotionSample::IDENTITY
        );
    }

    #[test]
    fn slot_prevents_escalation_and_respects_override() {
        let m0_slot = IconMotionSlot::new(IconMotionTier::M0);
        assert!(m0_slot.is_silent());
        assert_eq!(
            m0_slot.resolve_override(
                SemanticIconMotion::ButtonLift,
                IconMotionOverride::Preset(SemanticIconMotion::EyeBlink)
            ),
            None
        );

        let m1_slot = IconMotionSlot::new(IconMotionTier::M1);
        assert_eq!(
            m1_slot.resolve_override(
                SemanticIconMotion::SubtlePress,
                IconMotionOverride::Disabled
            ),
            None
        );
        assert_eq!(
            m1_slot.resolve_override(
                SemanticIconMotion::SubtlePress,
                IconMotionOverride::Preset(SemanticIconMotion::HoverDwellPulse)
            ),
            None
        );
        assert_eq!(
            m1_slot.resolve_override(
                SemanticIconMotion::SubtlePress,
                IconMotionOverride::Preset(SemanticIconMotion::ActiveSpin)
            ),
            None
        );
        let clamped = m1_slot
            .resolve_override(
                SemanticIconMotion::SubtlePress,
                IconMotionOverride::Preset(SemanticIconMotion::EyeBlink),
            )
            .expect("OneShot clamped to M1 should remain valid");
        match clamped {
            IconMotionSpec::OneShot { duration, .. } => {
                assert_eq!(duration, DurationToken::PopupSlide);
            }
            other => panic!("expected OneShot, got {other:?}"),
        }
    }

    #[test]
    fn enter_delay_and_dwell_ignore_speed_scale_while_playback_scales() {
        let slow_policy = MotionPolicy::new(false, 0.05);
        let t0 = Instant::now();

        let delay_spec = IconMotionSpec::one_shot(
            MotionCategory::Decorative,
            OneShotTrigger::HoverEnter,
            DurationToken::Quick,
            EasingToken::Linear,
            EnterDelayToken::Intent,
            CooldownToken::None,
        );
        let mut state = IconMotionState::new(delay_spec);
        let out0 = state.handle_event(
            IconMotionEvent::HoverEnter,
            t0,
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(!out0.is_animating);
        assert_eq!(out0.wake_after, Some(Duration::from_millis(40)));

        let out_wait = state.step(
            0.039,
            t0 + Duration::from_millis(39),
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(!out_wait.is_animating);
        assert_eq!(out_wait.wake_after, Some(Duration::from_millis(1)));

        let out_fire = state.step(
            0.001,
            t0 + Duration::from_millis(40),
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(out_fire.is_animating);
        assert_eq!(out_fire.wake_after, None);

        let out_mid = state.step(
            0.9,
            t0 + Duration::from_millis(940),
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(out_mid.is_animating);
        assert!((out_mid.progress - 0.5).abs() < 1e-3);

        let out_done = state.step(
            0.9,
            t0 + Duration::from_millis(1840),
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(!out_done.is_animating);
        assert_eq!(out_done.progress, 0.0);
        assert_eq!(out_done.wake_after, None);

        let dwell_spec = IconMotionSpec::hover_dwell_loop(
            DwellToken::Standard,
            LoopCapToken::TWO_CYCLES,
            LoopCycleToken::Standard,
        );
        let mut dwell_state = IconMotionState::new(dwell_spec);
        let d0 = dwell_state.handle_event(
            IconMotionEvent::HoverEnter,
            t0,
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(!d0.is_animating);
        assert_eq!(d0.wake_after, Some(Duration::from_millis(300)));

        let d_fire = dwell_state.step(
            0.3,
            t0 + Duration::from_millis(300),
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(d_fire.is_animating);
        assert_eq!(d_fire.wake_after, None);
    }

    #[test]
    fn cooldown_uses_lazy_timestamp_and_exempts_press_release_state_and_focus() {
        let policy = MotionPolicy::normal();
        let t0 = Instant::now();

        let hover_spec = IconMotionSpec::one_shot(
            MotionCategory::Decorative,
            OneShotTrigger::HoverEnter,
            DurationToken::Quick,
            EasingToken::Linear,
            EnterDelayToken::None,
            CooldownToken::Standard,
        );
        let mut hover_state = IconMotionState::new(hover_spec);
        let o1 = hover_state.handle_event(
            IconMotionEvent::HoverEnter,
            t0,
            policy,
            MotionCategory::Decorative,
        );
        assert!(o1.is_animating);

        let t_done = t0 + Duration::from_millis(100);
        let o_done = hover_state.step(0.1, t_done, policy, MotionCategory::Decorative);
        assert!(!o_done.is_animating);
        assert_eq!(hover_state.last_finished_at(), Some(t_done));

        let _ = hover_state.handle_event(
            IconMotionEvent::HoverLeave,
            t_done + Duration::from_millis(10),
            policy,
            MotionCategory::Decorative,
        );
        let o_cool = hover_state.handle_event(
            IconMotionEvent::HoverEnter,
            t_done + Duration::from_millis(200),
            policy,
            MotionCategory::Decorative,
        );
        assert!(!o_cool.is_animating);
        assert_eq!(o_cool.wake_after, None);

        let o_after = hover_state.handle_event(
            IconMotionEvent::HoverEnter,
            t_done + Duration::from_millis(400),
            policy,
            MotionCategory::Decorative,
        );
        assert!(o_after.is_animating);

        for (trigger, event) in [
            (OneShotTrigger::Press, IconMotionEvent::Press),
            (OneShotTrigger::Release, IconMotionEvent::Release),
            (OneShotTrigger::FocusVisible, IconMotionEvent::FocusVisible),
        ] {
            let spec = IconMotionSpec::one_shot(
                MotionCategory::Decorative,
                trigger,
                DurationToken::Quick,
                EasingToken::Linear,
                EnterDelayToken::None,
                CooldownToken::Long,
            );
            let mut st = IconMotionState::new(spec);
            assert!(
                st.handle_event(event, t0, policy, MotionCategory::Decorative)
                    .is_animating
            );
            let done = st.step(
                0.1,
                t0 + Duration::from_millis(100),
                policy,
                MotionCategory::Decorative,
            );
            assert!(!done.is_animating);
            let retry = st.handle_event(
                event,
                t0 + Duration::from_millis(101),
                policy,
                MotionCategory::Decorative,
            );
            assert!(
                retry.is_animating,
                "{trigger:?} must be exempt from cooldown"
            );
        }

        let morph_spec = IconMotionSpec::state_morph(
            MotionCategory::Movement,
            MorphTrigger::StateChange,
            DurationToken::Short,
            DurationToken::Quick,
        );
        let mut morph = IconMotionState::new(morph_spec);
        let m1 = morph.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            t0,
            policy,
            MotionCategory::Movement,
        );
        assert!(m1.is_animating);
        let m_mid = morph.step(
            0.03,
            t0 + Duration::from_millis(30),
            policy,
            MotionCategory::Movement,
        );
        assert!(m_mid.is_animating && m_mid.progress > 0.0);
        let m2 = morph.handle_event(
            IconMotionEvent::StateChange { target: 0.0 },
            t0 + Duration::from_millis(31),
            policy,
            MotionCategory::Movement,
        );
        assert!(m2.is_animating);
    }

    #[test]
    fn four_level_preemption_priority_is_deterministic() {
        assert!(TriggerPriority::HardSuppress > TriggerPriority::StateChange);
        assert!(TriggerPriority::StateChange > TriggerPriority::PressOrRelease);
        assert!(TriggerPriority::PressOrRelease > TriggerPriority::HoverOrFocus);

        let policy = MotionPolicy::normal();
        let t0 = Instant::now();
        let spec = IconMotionSpec::one_shot(
            MotionCategory::Decorative,
            OneShotTrigger::HoverEnter,
            DurationToken::Gentle,
            EasingToken::Linear,
            EnterDelayToken::Intent,
            CooldownToken::None,
        );
        let mut state = IconMotionState::new(spec);

        let out_wait = state.handle_event(
            IconMotionEvent::HoverEnter,
            t0,
            policy,
            MotionCategory::Decorative,
        );
        assert!(out_wait.wake_after.is_some());
        let out_press = state.handle_event(
            IconMotionEvent::Press,
            t0 + Duration::from_millis(10),
            policy,
            MotionCategory::Decorative,
        );
        assert!(!out_press.is_animating);
        assert_eq!(out_press.wake_after, None);
        assert_eq!(state.phase(), IconMotionPhase::Idle);

        let _ = state.handle_event(
            IconMotionEvent::HoverEnter,
            t0 + Duration::from_millis(20),
            policy,
            MotionCategory::Decorative,
        );
        let _ = state.step(
            0.04,
            t0 + Duration::from_millis(60),
            policy,
            MotionCategory::Decorative,
        );
        assert!(matches!(state.phase(), IconMotionPhase::Playing { .. }));
        let out_sc = state.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            t0 + Duration::from_millis(70),
            policy,
            MotionCategory::Decorative,
        );
        assert!(!out_sc.is_animating);
        assert_eq!(state.phase(), IconMotionPhase::Idle);

        let active_spec = IconMotionSpec::active_state_loop(LoopCycleToken::Standard);
        let mut active_state = IconMotionState::new(active_spec);
        assert!(
            !active_state
                .handle_event(
                    IconMotionEvent::HoverEnter,
                    t0,
                    policy,
                    MotionCategory::Decorative,
                )
                .is_animating
        );
        assert!(
            active_state
                .handle_event(
                    IconMotionEvent::ActiveStarted,
                    t0,
                    policy,
                    MotionCategory::Decorative,
                )
                .is_animating
        );
        assert!(
            active_state
                .handle_event(
                    IconMotionEvent::HoverLeave,
                    t0 + Duration::from_millis(10),
                    policy,
                    MotionCategory::Decorative,
                )
                .is_animating
        );
        assert!(
            !active_state
                .handle_event(
                    IconMotionEvent::HardSuppress,
                    t0 + Duration::from_millis(20),
                    policy,
                    MotionCategory::Decorative,
                )
                .is_animating
        );
    }

    #[test]
    fn fast_sweep_twelve_slots_caps_concurrency_at_four_and_evicts_finishing_first() {
        let policy = MotionPolicy::normal();
        let spec = IconMotionSpec::one_shot(
            MotionCategory::Decorative,
            OneShotTrigger::HoverEnter,
            DurationToken::Medium,
            EasingToken::Linear,
            EnterDelayToken::None,
            CooldownToken::None,
        );
        let mut mgr = IconHoverBudgetManager::new();
        let t0 = Instant::now();
        let mut max_observed = 0usize;

        for i in 0u64..12 {
            mgr.begin_frame(i);
            let now = t0 + Duration::from_millis(i * 16);
            if i > 0 {
                let prev = IconMotionSlotKey::new(i - 1, 0);
                let _ = mgr.handle_event(
                    prev,
                    spec,
                    IconMotionEvent::HoverLeave,
                    now,
                    policy,
                    MotionCategory::Decorative,
                );
                if mgr.slot_state(prev).is_some() {
                    let phase = mgr.slot_state(prev).unwrap().phase();
                    assert!(
                        matches!(
                            phase,
                            IconMotionPhase::Finishing { .. } | IconMotionPhase::Idle
                        ),
                        "expected Finishing or Idle, got {phase:?}"
                    );
                }
            }
            let curr = IconMotionSlotKey::new(i, 0);
            let _ = mgr.handle_event(
                curr,
                spec,
                IconMotionEvent::HoverEnter,
                now,
                policy,
                MotionCategory::Decorative,
            );
            max_observed = max_observed.max(mgr.active_hover_count());
            assert!(
                mgr.active_hover_count() <= MAX_CONCURRENT_HOVER_ICONS,
                "active hover count exceeded 4 at step {i}"
            );
            mgr.step_all(0.016, now, policy, MotionCategory::Decorative);
        }

        assert_eq!(max_observed, MAX_CONCURRENT_HOVER_ICONS);
        assert_eq!(mgr.eviction_count(), 8);
        for evicted_id in 0u64..8 {
            let st = mgr
                .slot_state(IconMotionSlotKey::new(evicted_id, 0))
                .unwrap();
            assert_eq!(st.phase(), IconMotionPhase::Idle);
        }

        let mut t = t0 + Duration::from_millis(12 * 16);
        mgr.begin_frame(12);
        let _ = mgr.handle_event(
            IconMotionSlotKey::new(11, 0),
            spec,
            IconMotionEvent::HoverLeave,
            t,
            policy,
            MotionCategory::Decorative,
        );
        for _ in 0..20 {
            t += Duration::from_millis(16);
            mgr.step_all(0.016, t, policy, MotionCategory::Decorative);
        }
        assert!(!mgr.has_continuous_animations());
        assert_eq!(mgr.next_discrete_wake_in(t), None);
        assert_eq!(mgr.active_hover_count(), 0);
    }

    #[test]
    fn disabled_policy_off_category_off_and_reduced_motion_force_zero_or_snap_morph() {
        let t0 = Instant::now();
        let one_shot_spec = SemanticIconMotion::ButtonLift.default_spec();
        let morph_spec = SemanticIconMotion::ExpandRotate.default_spec();
        let loop_spec = SemanticIconMotion::HoverDwellPulse.default_spec();

        let cases = [
            ("policy_disabled", MotionPolicy::disabled(), false),
            (
                "category_decorative_off",
                MotionPolicy::normal().with_category(
                    MotionCategory::Decorative,
                    CategoryMotionPolicy::new(false, 1.0),
                ),
                false,
            ),
            ("reduced_motion", MotionPolicy::reduced(), false),
            ("widget_disabled", MotionPolicy::normal(), true),
        ];

        for (label, policy, widget_disabled) in cases {
            let mut os = IconMotionState::new(one_shot_spec);
            if widget_disabled {
                let _ = os.set_disabled(true, t0, policy, MotionCategory::Decorative);
            }
            let out = os.handle_event(
                IconMotionEvent::HoverEnter,
                t0,
                policy,
                MotionCategory::Decorative,
            );
            assert!(!out.is_animating, "{label}: OneShot must not animate");
            assert_eq!(out.progress, 0.0, "{label}: OneShot must stay at 0.0");
            assert_eq!(out.wake_after, None, "{label}: OneShot must not wake");

            let mut lp = IconMotionState::new(loop_spec);
            if widget_disabled {
                let _ = lp.set_disabled(true, t0, policy, MotionCategory::Decorative);
            }
            let out_lp = lp.handle_event(
                IconMotionEvent::HoverEnter,
                t0,
                policy,
                MotionCategory::Decorative,
            );
            assert!(
                !out_lp.is_animating,
                "{label}: HoverDwellLoop must not animate"
            );
            assert_eq!(
                out_lp.progress, 0.0,
                "{label}: HoverDwellLoop must stay at 0.0"
            );
            assert_eq!(
                out_lp.wake_after, None,
                "{label}: HoverDwellLoop must not wake"
            );
        }

        let movement_off = MotionPolicy::normal().with_category(
            MotionCategory::Movement,
            CategoryMotionPolicy::new(false, 1.0),
        );
        for (label, policy) in [
            ("policy_disabled", MotionPolicy::disabled()),
            ("category_movement_off", movement_off),
            ("reduced_motion", MotionPolicy::reduced()),
        ] {
            let mut morph = IconMotionState::new(morph_spec);
            let out = morph.handle_event(
                IconMotionEvent::StateChange { target: 1.0 },
                t0,
                policy,
                MotionCategory::Movement,
            );
            assert!(!out.is_animating, "{label}: StateMorph must snap");
            assert_eq!(
                out.progress, 1.0,
                "{label}: StateMorph must reach target 1.0"
            );
            assert_eq!(out.wake_after, None);
        }
    }

    #[test]
    fn hover_dwell_loop_stops_at_cap_and_resets_on_leave() {
        let policy = MotionPolicy::normal();
        let spec = IconMotionSpec::hover_dwell_loop(
            DwellToken::Short,
            LoopCapToken::TWO_CYCLES,
            LoopCycleToken::Standard,
        );
        let mut state = IconMotionState::new(spec);
        let t0 = Instant::now();

        let o0 = state.handle_event(
            IconMotionEvent::HoverEnter,
            t0,
            policy,
            MotionCategory::Decorative,
        );
        assert!(!o0.is_animating);
        assert_eq!(o0.wake_after, Some(Duration::from_millis(220)));

        let t1 = t0 + Duration::from_millis(220);
        let o1 = state.step(0.22, t1, policy, MotionCategory::Decorative);
        assert!(o1.is_animating);

        let t2 = t1 + Duration::from_millis(2450);
        let o2 = state.step(2.45, t2, policy, MotionCategory::Decorative);
        assert_eq!(state.phase(), IconMotionPhase::CappedRest);
        assert!(!o2.is_animating);
        assert_eq!(o2.progress, 0.0);
        assert_eq!(o2.wake_after, None);

        let o3 = state.handle_event(
            IconMotionEvent::HoverLeave,
            t2 + Duration::from_millis(10),
            policy,
            MotionCategory::Decorative,
        );
        assert_eq!(state.phase(), IconMotionPhase::Idle);
        assert!(!o3.is_animating);
        assert_eq!(o3.wake_after, None);
    }

    #[test]
    fn icon_motion_protocol_types_are_strictly_copy() {
        const fn assert_copy<T: Copy>() {}
        assert_copy::<RotationExemption>();
        assert_copy::<RotationDirection>();
        assert_copy::<NudgeDirection>();
        assert_copy::<FlipAxis>();
        assert_copy::<IconMotionProfile>();
        assert_copy::<IconMotionOverride>();
        assert_copy::<IconMotionSlot>();
        assert_copy::<IconMotionSpec>();
    }

    #[test]
    fn structured_rotation_exemption_enforces_tier_and_spec_boundaries() {
        for tier in [IconMotionTier::M0, IconMotionTier::M1] {
            for exemption in [
                RotationExemption::None,
                RotationExemption::Quarter90,
                RotationExemption::Half180,
                RotationExemption::Full360,
            ] {
                assert_eq!(tier.clamp_rotation_deg(360.0, exemption), 0.0);
                assert_eq!(tier.clamp_rotation_deg(-180.0, exemption), 0.0);
            }
        }

        assert_eq!(
            IconMotionTier::M2.clamp_rotation_deg(45.0, RotationExemption::None),
            12.0
        );
        assert_eq!(
            IconMotionTier::M3.clamp_rotation_deg(-45.0, RotationExemption::None),
            -25.0
        );
        assert_eq!(
            IconMotionTier::M2.clamp_rotation_deg(120.0, RotationExemption::Quarter90),
            90.0
        );
        assert_eq!(
            IconMotionTier::M3.clamp_rotation_deg(-270.0, RotationExemption::Half180),
            -180.0
        );
        assert_eq!(
            IconMotionTier::M3.clamp_rotation_deg(400.0, RotationExemption::Full360),
            360.0
        );
        assert_eq!(
            IconMotionTier::M2.clamp_rotation_deg(-400.0, RotationExemption::Full360),
            -360.0
        );

        let state_morph = SemanticIconMotion::ExpandRotate.default_spec();
        assert_eq!(
            RotationExemption::for_spec_and_profile(state_morph, None),
            RotationExemption::Half180
        );

        let spin_profile = IconMotionProfile::Spin {
            direction: RotationDirection::Clockwise,
        };
        assert_eq!(
            RotationExemption::for_spec_and_profile(
                spin_profile.default_spec(),
                Some(spin_profile)
            ),
            RotationExemption::Full360
        );
        let half_profile = IconMotionProfile::HalfTurn {
            direction: RotationDirection::CounterClockwise,
        };
        assert_eq!(
            RotationExemption::for_spec_and_profile(
                half_profile.default_spec(),
                Some(half_profile)
            ),
            RotationExemption::Half180
        );
        let quarter_profile = IconMotionProfile::QuarterTurn {
            direction: RotationDirection::Clockwise,
        };
        assert_eq!(
            RotationExemption::for_spec_and_profile(
                quarter_profile.default_spec(),
                Some(quarter_profile)
            ),
            RotationExemption::Quarter90
        );

        let dwell_loop = SemanticIconMotion::HoverDwellPulse.default_spec();
        assert_eq!(
            RotationExemption::for_spec_and_profile(dwell_loop, Some(spin_profile)),
            RotationExemption::None
        );
        assert_eq!(
            RotationExemption::for_spec_and_profile(
                IconMotionProfile::Wiggle.default_spec(),
                Some(IconMotionProfile::Wiggle)
            ),
            RotationExemption::None
        );
    }

    #[test]
    fn icon_motion_profile_covers_directions_axes_and_override_resolution() {
        let cw_spin = IconMotionProfile::Spin {
            direction: RotationDirection::Clockwise,
        }
        .evaluate(1.0, IconMotionTier::M3);
        let ccw_spin = IconMotionProfile::Spin {
            direction: RotationDirection::CounterClockwise,
        }
        .evaluate(1.0, IconMotionTier::M3);
        assert_eq!(cw_spin.rotation_deg, 360.0);
        assert_eq!(ccw_spin.rotation_deg, -360.0);

        let ccw_half_profile = IconMotionProfile::HalfTurn {
            direction: RotationDirection::CounterClockwise,
        };
        assert_eq!(
            ccw_half_profile.evaluate(0.0, IconMotionTier::M3),
            IconMotionSample::IDENTITY
        );
        assert!(
            (ccw_half_profile
                .evaluate(0.5, IconMotionTier::M3)
                .rotation_deg
                + 180.0)
                .abs()
                < 1e-4
        );
        assert_eq!(
            ccw_half_profile.evaluate(1.0, IconMotionTier::M3),
            IconMotionSample::IDENTITY
        );

        let cw_quarter_profile = IconMotionProfile::QuarterTurn {
            direction: RotationDirection::Clockwise,
        };
        assert_eq!(
            cw_quarter_profile.evaluate(0.0, IconMotionTier::M2),
            IconMotionSample::IDENTITY
        );
        assert!(
            (cw_quarter_profile
                .evaluate(0.5, IconMotionTier::M2)
                .rotation_deg
                - 90.0)
                .abs()
                < 1e-4
        );
        assert_eq!(
            cw_quarter_profile.evaluate(1.0, IconMotionTier::M2),
            IconMotionSample::IDENTITY
        );

        for (dir, expected_sign) in [
            (NudgeDirection::Left, Vec2::new(-1.0, 0.0)),
            (NudgeDirection::Right, Vec2::new(1.0, 0.0)),
            (NudgeDirection::Up, Vec2::new(0.0, -1.0)),
            (NudgeDirection::Down, Vec2::new(0.0, 1.0)),
        ] {
            let s = IconMotionProfile::Nudge { direction: dir }
                .evaluate(ASYMMETRIC_ENVELOPE_PEAK, IconMotionTier::M2);
            assert!(
                s.translate_dp.x * expected_sign.x + s.translate_dp.y * expected_sign.y > 0.5,
                "nudge {dir:?} must move along its axis: {:?}",
                s.translate_dp
            );
            assert_eq!(
                IconMotionProfile::Nudge { direction: dir }.evaluate(1.0, IconMotionTier::M2),
                IconMotionSample::IDENTITY
            );
            assert_eq!(
                IconMotionProfile::Nudge { direction: dir }
                    .evaluate(ASYMMETRIC_ENVELOPE_PEAK, IconMotionTier::M0),
                IconMotionSample::IDENTITY
            );
        }

        let flip_h = IconMotionProfile::Flip {
            axis: FlipAxis::Horizontal,
        }
        .evaluate(ASYMMETRIC_ENVELOPE_PEAK, IconMotionTier::M2);
        assert!(flip_h.scale_xy.x < 1.0 && (flip_h.scale_xy.y - 1.0).abs() < 1e-6);
        let flip_v = IconMotionProfile::Flip {
            axis: FlipAxis::Vertical,
        }
        .evaluate(ASYMMETRIC_ENVELOPE_PEAK, IconMotionTier::M2);
        assert!(flip_v.scale_xy.y < 1.0 && (flip_v.scale_xy.x - 1.0).abs() < 1e-6);

        for profile in [IconMotionProfile::Bounce, IconMotionProfile::Wiggle] {
            assert_eq!(
                profile.evaluate(0.0, IconMotionTier::M3),
                IconMotionSample::IDENTITY
            );
            assert_eq!(
                profile.evaluate(1.0, IconMotionTier::M3),
                IconMotionSample::IDENTITY
            );
            assert_ne!(
                profile.evaluate(0.35, IconMotionTier::M3),
                IconMotionSample::IDENTITY
            );
        }

        let m0_slot = IconMotionSlot::new(IconMotionTier::M0);
        assert_eq!(
            m0_slot.resolve_override(
                SemanticIconMotion::ButtonLift,
                IconMotionOverride::Profile(IconMotionProfile::Spin {
                    direction: RotationDirection::Clockwise,
                })
            ),
            None
        );
        let m2_slot = IconMotionSlot::new(IconMotionTier::M2);
        let resolved = m2_slot
            .resolve_override(
                SemanticIconMotion::ButtonLift,
                IconMotionOverride::Profile(IconMotionProfile::Spin {
                    direction: RotationDirection::Clockwise,
                }),
            )
            .expect("Spin profile on M2 slot should clamp duration to Gentle");
        match resolved {
            IconMotionSpec::OneShot { duration, .. } => {
                assert_eq!(duration, DurationToken::Gentle);
            }
            other => panic!("expected OneShot, got {other:?}"),
        }
    }

    #[test]
    fn icon_spring_profile_travel_overshoot_reduced_motion_and_nan_defense() {
        let policy = MotionPolicy::normal();
        let t0 = Instant::now();

        let m2_spec = SemanticIconMotion::ExpandRotate.default_spec();
        let mut m2_state = IconMotionState::new(m2_spec)
            .with_spring_profile(IconSpringProfile::SpatialStandard, IconMotionTier::M2);
        let _ = m2_state.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            t0,
            policy,
            MotionCategory::Movement,
        );
        let mut m2_max = 0.0_f32;
        let mut m2_t90_ms = None;
        let mut settled = false;
        for step_idx in 1..=250 {
            let now = t0 + Duration::from_millis(step_idx * 4);
            let out = m2_state.step(0.004, now, policy, MotionCategory::Movement);
            m2_max = m2_max.max(out.progress);
            if m2_t90_ms.is_none() && out.progress >= 0.9 {
                m2_t90_ms = Some(step_idx * 4);
            }
            if !out.is_animating {
                assert_eq!(out.progress, 1.0);
                settled = true;
                break;
            }
        }
        assert!(settled, "M2 SpatialStandard must converge to Idle");
        assert!(
            m2_max <= 1.0 + 1e-6,
            "M2 SpatialStandard must enforce zero overshoot, got {m2_max}"
        );
        let t90 = m2_t90_ms.expect("M2 SpatialStandard must reach 90% travel");
        assert!(
            (100..=220).contains(&t90),
            "M2 SpatialStandard 90% travel should be legible (100..=220ms), got {t90}ms"
        );

        let m3_spec = SemanticIconMotion::SortArrows.default_spec();
        let mut m3_state = IconMotionState::new(m3_spec)
            .with_spring_profile(IconSpringProfile::SpatialExpressive, IconMotionTier::M3);
        let _ = m3_state.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            t0,
            policy,
            MotionCategory::Movement,
        );
        let mut m3_max = 0.0_f32;
        let mut m3_settled = false;
        for step_idx in 1..=300 {
            let now = t0 + Duration::from_millis(step_idx * 4);
            let out = m3_state.step(0.004, now, policy, MotionCategory::Movement);
            m3_max = m3_max.max(out.progress);
            if !out.is_animating {
                assert_eq!(out.progress, 1.0);
                m3_settled = true;
                break;
            }
        }
        assert!(m3_settled, "M3 SpatialExpressive must converge to Idle");
        assert!(
            m3_max > 1.005 && m3_max <= 1.08 + 1e-6,
            "M3 SpatialExpressive must overshoot within (0.5%, 8%], got {m3_max}"
        );

        let mut m2_clamped = IconMotionState::new(m3_spec)
            .with_spring_profile(IconSpringProfile::SpatialExpressive, IconMotionTier::M2);
        assert_eq!(
            m2_clamped.spring_profile(),
            IconSpringProfile::SpatialStandard
        );
        let _ = m2_clamped.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            t0,
            policy,
            MotionCategory::Movement,
        );
        for step_idx in 1..=250 {
            let now = t0 + Duration::from_millis(step_idx * 4);
            let out = m2_clamped.step(0.004, now, policy, MotionCategory::Movement);
            assert!(
                out.progress <= 1.0 + 1e-6,
                "M2 clamped spring must never overshoot, got {}",
                out.progress
            );
            if !out.is_animating {
                break;
            }
        }

        let fx_spec = IconMotionSpec::state_morph(
            MotionCategory::SurfaceFade,
            MorphTrigger::StateChange,
            DurationToken::PopupSlide,
            DurationToken::PopupSlide,
        );
        let mut fx_state = IconMotionState::new(fx_spec);
        assert_eq!(fx_state.spring_profile(), IconSpringProfile::EffectsFast);
        let _ = fx_state.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            t0,
            policy,
            MotionCategory::SurfaceFade,
        );
        let mut fx_max = 0.0_f32;
        for step_idx in 1..=200 {
            let now = t0 + Duration::from_millis(step_idx * 4);
            let out = fx_state.step(0.004, now, policy, MotionCategory::SurfaceFade);
            fx_max = fx_max.max(out.progress);
            if !out.is_animating {
                break;
            }
        }
        assert!(
            fx_max <= 1.0 + 1e-6,
            "EffectsFast must have zero overshoot, got {fx_max}"
        );

        let reduced = MotionPolicy::reduced();
        assert_eq!(
            IconSpringProfile::SpatialExpressive.resolve_for_policy(reduced),
            IconSpringProfile::EffectsFast
        );
        let mut rm_state = IconMotionState::new(m3_spec)
            .with_spring_profile(IconSpringProfile::SpatialExpressive, IconMotionTier::M3);
        let rm_out = rm_state.handle_event(
            IconMotionEvent::StateChange { target: 1.0 },
            t0,
            reduced,
            MotionCategory::Movement,
        );
        assert!(!rm_out.is_animating);
        assert_eq!(rm_out.progress, 1.0);

        assert_eq!(
            IconSpringProfile::SpatialExpressive
                .clamp_progress_for_tier(f32::NAN, IconMotionTier::M3),
            0.0
        );
        assert_eq!(
            IconSpringProfile::SpatialExpressive
                .clamp_progress_for_tier(f32::INFINITY, IconMotionTier::M3),
            0.0
        );
        assert_eq!(asymmetric_one_shot_envelope(f32::NAN), 0.0);
        assert_eq!(asymmetric_one_shot_envelope(f32::INFINITY), 0.0);
        assert_eq!(asymmetric_one_shot_envelope(f32::NEG_INFINITY), 0.0);
        let nan_spring =
            IconSpringProfile::SpatialExpressive.spring_for_duration(f32::NAN, f32::NAN);
        assert!(nan_spring.value.is_finite() && nan_spring.stiffness.is_finite());
        let mut nan_state = IconMotionState::new(m3_spec);
        let nan_out = nan_state.handle_event(
            IconMotionEvent::StateChange { target: f32::NAN },
            t0,
            policy,
            MotionCategory::Movement,
        );
        assert!(!nan_out.is_animating);
        assert_eq!(nan_out.progress, 0.0);
    }

    #[test]
    fn asymmetric_envelope_profiles_peak_at_35_percent_and_zero_at_endpoints() {
        assert_eq!(asymmetric_one_shot_envelope(0.0), 0.0);
        assert_eq!(asymmetric_one_shot_envelope(1.0), 0.0);
        assert!((asymmetric_one_shot_envelope(ASYMMETRIC_ENVELOPE_PEAK) - 1.0).abs() < 1e-6);
        assert!(asymmetric_one_shot_envelope(0.175) > 0.7);
        assert!(asymmetric_one_shot_envelope(0.675) > 0.45);
        assert!(asymmetric_one_shot_envelope(0.675) < asymmetric_one_shot_envelope(0.35));

        for profile in [
            IconMotionProfile::Lift,
            IconMotionProfile::Nudge {
                direction: NudgeDirection::Right,
            },
            IconMotionProfile::Flip {
                axis: FlipAxis::Horizontal,
            },
            IconMotionProfile::PulseScale,
        ] {
            assert_eq!(
                profile.evaluate(0.0, IconMotionTier::M2),
                IconMotionSample::IDENTITY,
                "{profile:?} must be identity at p=0.0"
            );
            assert_eq!(
                profile.evaluate(1.0, IconMotionTier::M2),
                IconMotionSample::IDENTITY,
                "{profile:?} must be identity at p=1.0"
            );
            let peak = profile.evaluate(ASYMMETRIC_ENVELOPE_PEAK, IconMotionTier::M2);
            assert_ne!(
                peak,
                IconMotionSample::IDENTITY,
                "{profile:?} must peak at p=0.35"
            );
        }

        let lift_peak =
            IconMotionProfile::Lift.evaluate(ASYMMETRIC_ENVELOPE_PEAK, IconMotionTier::M2);
        assert!((lift_peak.translate_dp.y - (-1.8)).abs() < 1e-5);
        assert!((lift_peak.scale_xy.x - 1.07).abs() < 1e-5);
        assert!((lift_peak.scale_xy.y - 1.07).abs() < 1e-5);
    }

    #[test]
    fn semantic_presets_fix_delay_inversion_use_play_once_linear_and_1200ms_active_spin() {
        match SemanticIconMotion::ButtonLift.default_spec() {
            IconMotionSpec::OneShot {
                duration,
                easing,
                enter_delay,
                ..
            } => {
                assert_eq!(duration, DurationToken::Gentle);
                assert_eq!(easing, EasingToken::Linear);
                assert_eq!(enter_delay, EnterDelayToken::Micro);
                assert_eq!(enter_delay.millis(), 24);
            }
            other => panic!("expected OneShot for ButtonLift, got {other:?}"),
        }

        match SemanticIconMotion::SubtlePress.default_spec() {
            IconMotionSpec::OneShot {
                duration,
                easing,
                enter_delay,
                ..
            } => {
                assert_eq!(duration, DurationToken::PopupSlide);
                assert_eq!(easing, EasingToken::Linear);
                assert_eq!(enter_delay, EnterDelayToken::None);
                assert_eq!(enter_delay.millis(), 0);
            }
            other => panic!("expected OneShot for SubtlePress, got {other:?}"),
        }

        for preset in [
            SemanticIconMotion::SemanticRig,
            SemanticIconMotion::EyeBlink,
        ] {
            match preset.default_spec() {
                IconMotionSpec::OneShot {
                    duration, easing, ..
                } => {
                    assert_eq!(duration, DurationToken::Moderate);
                    assert_eq!(easing, EasingToken::Linear);
                }
                other => panic!("expected OneShot for {preset:?}, got {other:?}"),
            }
        }

        match SemanticIconMotion::HoverDwellPulse.default_spec() {
            IconMotionSpec::AmbientLoop { cycle_duration, .. } => {
                assert_eq!(cycle_duration, LoopCycleToken::Gentle);
                assert_eq!(cycle_duration.millis(), 1500);
            }
            other => panic!("expected AmbientLoop for HoverDwellPulse, got {other:?}"),
        }

        let active_spec = SemanticIconMotion::ActiveSpin.default_spec();
        match active_spec {
            IconMotionSpec::AmbientLoop {
                kind: AmbientLoopKind::ActiveStateLoop,
                cycle_duration,
            } => {
                assert_eq!(cycle_duration, LoopCycleToken::Standard);
                assert_eq!(cycle_duration.millis(), 1200);
            }
            other => panic!("expected ActiveStateLoop for ActiveSpin, got {other:?}"),
        }
        let t0 = Instant::now();
        let policy = MotionPolicy::normal();
        let mut spin_state = IconMotionState::new(active_spec);
        let _ = spin_state.handle_event(
            IconMotionEvent::ActiveStarted,
            t0,
            policy,
            MotionCategory::Decorative,
        );
        let half = spin_state.step(
            0.6,
            t0 + Duration::from_millis(600),
            policy,
            MotionCategory::Decorative,
        );
        assert!(half.is_animating);
        assert!(
            (half.progress - 0.5).abs() < 1e-4,
            "ActiveSpin at 0.6s should be at phase 0.5 (1.2s/cycle), got {}",
            half.progress
        );
    }

    #[test]
    fn hover_one_shot_finish_current_survives_click_without_snapping() {
        let spec = IconMotionProfile::Spin {
            direction: RotationDirection::Clockwise,
        }
        .default_spec();
        let mut slot = IconMotionState::new(spec);
        let policy = MotionPolicy::normal();
        let cat = MotionCategory::Decorative;
        let t0 = Instant::now();

        let _ = slot.handle_event(IconMotionEvent::HoverEnter, t0, policy, cat);
        let t_fire = t0 + Duration::from_millis(60);
        let _ = slot.step(0.06, t_fire, policy, cat);
        let mid = slot.step(0.15, t_fire + Duration::from_millis(150), policy, cat);
        assert!(mid.is_animating && mid.progress > 0.0);

        let after_press = slot.handle_event(
            IconMotionEvent::Press,
            t_fire + Duration::from_millis(160),
            policy,
            cat,
        );
        assert!(after_press.is_animating);
        assert!(after_press.progress >= mid.progress);

        let after_release = slot.handle_event(
            IconMotionEvent::Release,
            t_fire + Duration::from_millis(200),
            policy,
            cat,
        );
        assert!(after_release.is_animating);

        let done = slot.step(0.5, t_fire + Duration::from_millis(700), policy, cat);
        assert!(!done.is_animating);
        assert_eq!(done.progress, 0.0);
    }

    #[test]
    fn ambient_loop_huge_dt_advances_in_o1_without_hanging() {
        let t0 = Instant::now();
        let policy = MotionPolicy::normal();

        let mut active = IconMotionState::new(SemanticIconMotion::ActiveSpin.default_spec());
        let _ = active.handle_event(
            IconMotionEvent::ActiveStarted,
            t0,
            policy,
            MotionCategory::Decorative,
        );
        for huge_dt in [1.0e9_f32, f32::MAX] {
            let out = active.step(huge_dt, t0, policy, MotionCategory::Decorative);
            assert!(out.is_animating);
            assert!(out.progress.is_finite() && out.progress >= 0.0 && out.progress < 1.0);
        }

        let mut dwell = IconMotionState::new(SemanticIconMotion::HoverDwellPulse.default_spec());
        let _ = dwell.handle_event(
            IconMotionEvent::HoverEnter,
            t0,
            policy,
            MotionCategory::Decorative,
        );
        let t1 = t0 + DwellToken::Standard.duration();
        let _ = dwell.step(0.0, t1, policy, MotionCategory::Decorative);
        let out = dwell.step(1.0e9_f32, t1, policy, MotionCategory::Decorative);
        assert!(!out.is_animating);
        assert_eq!(dwell.phase(), IconMotionPhase::CappedRest);
    }

    #[test]
    fn step_all_zero_alloc_enforces_hover_budget_when_multiple_slots_fire_together() {
        let t0 = Instant::now();
        let policy = MotionPolicy::normal();
        let spec = SemanticIconMotion::ButtonLift.default_spec();
        let mut mgr = IconHoverBudgetManager::new();

        for i in 1..=6u64 {
            let key = IconMotionSlotKey::new(i, 0);
            let _ = mgr.handle_event(
                key,
                spec,
                IconMotionEvent::HoverEnter,
                t0,
                policy,
                MotionCategory::Decorative,
            );
        }
        assert_eq!(mgr.active_hover_count(), 0);

        let t_fire = t0 + EnterDelayToken::Micro.duration();
        mgr.step_all(0.016, t_fire, policy, MotionCategory::Decorative);

        assert_eq!(mgr.active_hover_count(), MAX_CONCURRENT_HOVER_ICONS);
        assert_eq!(mgr.eviction_count(), 2);
        for i in 1..=2u64 {
            assert_eq!(
                mgr.slot_state(IconMotionSlotKey::new(i, 0))
                    .unwrap()
                    .phase(),
                IconMotionPhase::Idle
            );
        }
        for i in 3..=6u64 {
            assert!(matches!(
                mgr.slot_state(IconMotionSlotKey::new(i, 0))
                    .unwrap()
                    .phase(),
                IconMotionPhase::Playing { .. }
            ));
        }
    }
}
