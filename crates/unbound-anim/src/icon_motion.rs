//! 图标交互微动效核心领域模型、M0–M4 硬钳制与悬停并发 LRU 状态机。
//!
//! 本模块保持纯数据层、零平台依赖、零外部依赖，完整落实：
//! - **M0–M4 分级克制与运行期硬钳制**：[`IconMotionTier`]、[`IconMotionLimits`]、
//!   [`IconMotionSlot`]、[`SemanticIconMotion`] 与 [`IconMotionOverride`]；
//! - **三族互斥 ADT 声明模型**：[`IconMotionSpec`]（`OneShot` / `StateMorph` / `AmbientLoop`），
//!   在编译期排除非法触发-行为组合，并通过 [`LoopCapToken`] 构造约束封顶悬停循环（`1..=3` 周期或 `<= 3s`）；
//! - **意图计时与播放时长解耦**：[`EnterDelayToken`]、[`DwellToken`]、[`CooldownToken`] 与
//!   [`LoopCapToken`] 不受 `MotionPolicy::speed_scale` 缩放，等待期仅返回 `wake_after: Some(..)`
//!   以维持 0-FPS 休眠，而播放时长统一走 [`DurationToken`] 并按 `speed_scale` 等比缩放；
//! - **显式策略透传（ADR-0123 / `#1890`）**：所有状态机与并发管理器步进/事件接口编译期强制显式传入
//!   [`MotionPolicy`] 与 [`MotionCategory`]，零隐式默认。

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use unbound_math::Vec2;

use crate::Spring;
use crate::tokens::{DurationToken, EasingToken, MotionCategory, MotionPolicy};

/// 单窗口悬停 `OneShot` 最大并发活跃槽位数（含 `Finishing` 收尾态）。
pub const MAX_CONCURRENT_HOVER_ICONS: usize = 4;

/// `HoverDwellLoop` 允许的最大循环周期数上限（含）。
pub const MAX_HOVER_LOOP_CYCLES: u8 = 3;

/// `HoverDwellLoop` 允许的最大持续时长上限（秒，含）。
pub const MAX_HOVER_LOOP_SECS: u8 = 3;

/// 交互意图防抖：微防抖阈值（毫秒，滤除单帧擦边）。
pub const ENTER_DELAY_MICRO_MS: u32 = 24;

/// 交互意图防抖：高密度容器意图确认阈值（毫秒）。
pub const ENTER_DELAY_INTENT_MS: u32 = 40;

/// 交互意图驻留：短驻留阈值（毫秒）。
pub const DWELL_SHORT_MS: u32 = 220;

/// 交互意图驻留：标准驻留阈值（毫秒）。
pub const DWELL_STANDARD_MS: u32 = 300;

/// 交互意图冷却：标准冷却窗口（毫秒）。
pub const COOLDOWN_STANDARD_MS: u32 = 400;

/// 交互意图冷却：长冷却窗口（毫秒，如密码框小眼睛眨眼）。
pub const COOLDOWN_LONG_MS: u32 = 700;

/// `StateMorph` 临界阻尼弹簧无量纲收敛时间常数（`(1 + ωt)e^(-ωt) <= 0.005` 对应 `ωt ≈ 7.4`）。
const CRITICALLY_DAMPED_SETTLE_OMEGA_T: f32 = 7.4;

/// 图标旋转角度的结构化豁免档位（ADR-0134）。
///
/// - M0 / M1 始终强制 `0°` 铁律，忽略任何豁免；
/// - M2 / M3 在 [`Self::None`] 下维持 `12°` / `25°` 硬钳制；
/// - 仅对 `StateMorph` 与显式旋转类 `OneShot::PlayOnce` 按档位放行 `90°` / `180°` / `360°`。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RotationExemption {
    /// 无豁免：遵循当前档位常规角度上限（M2 `12°` / M3 `25°`）。
    #[default]
    None,
    /// 放行至 `±90°`（如 `QuarterTurn` 或 90° 展开指示器）。
    Quarter90,
    /// 放行至 `±180°`（如 `HalfTurn` 或 180° 状态旋转）。
    Half180,
    /// 放行至 `±360°`（如 `Spin` 单次整圈旋转）。
    Full360,
}

impl RotationExemption {
    /// 返回该豁免档位对应的最大允许旋转角度（度）；[`Self::None`] 返回 `0.0`。
    #[must_use]
    pub const fn max_deg(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Quarter90 => 90.0,
            Self::Half180 => 180.0,
            Self::Full360 => 360.0,
        }
    }

    /// 依据 [`IconMotionSpec`] 与可选 [`IconMotionProfile`] 计算合法的结构化旋转豁免档位。
    ///
    /// 严格守住 ADR-0134 边界：
    /// - `StateMorph`：默认放行 [`Self::Half180`]（90° / 180° 状态旋转）；
    /// - `OneShot::PlayOnce`：仅当显式指定旋转类预设（`QuarterTurn` / `HalfTurn` / `Spin`）时放行对应档位；
    /// - `OneShot::PingPong`、`AmbientLoop` 及非旋转预设一律返回 [`Self::None`]。
    #[must_use]
    pub const fn for_spec_and_profile(
        spec: IconMotionSpec,
        profile: Option<IconMotionProfile>,
    ) -> Self {
        match spec {
            IconMotionSpec::StateMorph { .. } => Self::Half180,
            IconMotionSpec::OneShot {
                playback: OneShotPlayback::PlayOnce,
                ..
            } => match profile {
                Some(p) => p.rotation_exemption(),
                None => Self::None,
            },
            IconMotionSpec::OneShot {
                playback: OneShotPlayback::PingPong,
                ..
            }
            | IconMotionSpec::AmbientLoop { .. } => Self::None,
        }
    }
}

/// 旋转方向（用于 [`IconMotionProfile::Spin`] / `HalfTurn` / `QuarterTurn`）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RotationDirection {
    /// 顺时针旋转（正向角度）。
    #[default]
    Clockwise,
    /// 逆时针旋转（负向角度）。
    CounterClockwise,
}

impl RotationDirection {
    /// 返回旋转方向符号（顺时针 `+1.0`，逆时针 `-1.0`）。
    #[must_use]
    pub const fn sign(self) -> f32 {
        match self {
            Self::Clockwise => 1.0,
            Self::CounterClockwise => -1.0,
        }
    }
}

/// 四向轻推方向（用于 [`IconMotionProfile::Nudge`]）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NudgeDirection {
    /// 向左轻推（`-X`）。
    Left,
    /// 向右轻推（`+X`）。
    Right,
    /// 向上轻推（`-Y`）。
    Up,
    /// 向下轻推（`+Y`）。
    Down,
}

impl NudgeDirection {
    /// 返回单位方向向量。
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

/// 镜像翻转轴向（用于 [`IconMotionProfile::Flip`]）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FlipAxis {
    /// 水平翻转（沿 Y 轴镜像，缩放 X 轴）。
    #[default]
    Horizontal,
    /// 垂直翻转（沿 X 轴镜像，缩放 Y 轴）。
    Vertical,
}

/// Tier A 通用几何动作预设族（纯数据 `Copy`，与触发生命周期 [`IconMotionSpec`] 正交解耦）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconMotionProfile {
    /// 默认轻浮微缩（向上微抬 + 轻缩放）。
    #[default]
    Lift,
    /// 弹性微弹（轻压蓄力后上弹回落）。
    Bounce,
    /// 单次 360° 旋转（`OneShot::PlayOnce`，按方向顺/逆时针整圈回正）。
    Spin { direction: RotationDirection },
    /// 单次 ±180° 半圈翻转旋转（`OneShot::PlayOnce`）。
    HalfTurn { direction: RotationDirection },
    /// 单次 ±90° 四分之一圈旋转（`OneShot::PlayOnce`）。
    QuarterTurn { direction: RotationDirection },
    /// 阻尼轻摇摆（绕中心左右往返轻摆）。
    Wiggle,
    /// 四向轻推（沿指定方向轻移后回位）。
    Nudge { direction: NudgeDirection },
    /// 轴向缩放镜像翻转（沿指定轴收窄再展开）。
    Flip { axis: FlipAxis },
    /// 微脉冲缩放（中心轻度呼吸放大回位）。
    PulseScale,
}

impl IconMotionProfile {
    /// 返回该几何动作预设对应的结构化旋转豁免档位。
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

    /// 返回该几何动作预设的建议最低动效档位。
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

    /// 返回该几何动作预设对应的默认触发生命周期 [`IconMotionSpec`]。
    ///
    /// - 旋转类预设固定采用 `OneShot::PlayOnce`，以便在运行期合法命中 [`RotationExemption`]；
    /// - 非旋转类预设采用有界 `OneShot`（往返或首尾归零包络），绝不产生无界循环。
    #[must_use]
    pub const fn default_spec(self) -> IconMotionSpec {
        match self {
            Self::Lift => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PingPong,
                duration: DurationToken::Quick,
                easing: EasingToken::FastOutSlowIn,
                enter_delay: EnterDelayToken::None,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::Bounce | Self::Wiggle => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PlayOnce,
                duration: DurationToken::Medium,
                easing: EasingToken::Linear,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::Spin { .. } | Self::HalfTurn { .. } => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PlayOnce,
                duration: DurationToken::Medium,
                easing: EasingToken::FastOutSlowIn,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::QuarterTurn { .. } => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PlayOnce,
                duration: DurationToken::Short,
                easing: EasingToken::FastOutSlowIn,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::Nudge { .. } | Self::Flip { .. } | Self::PulseScale => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PingPong,
                duration: DurationToken::Short,
                easing: EasingToken::FastOutSlowIn,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
        }
    }

    /// 在归一化进度 `progress ∈ [0.0, 1.0]` 与指定档位上求值受钳制的 [`IconMotionSample`]。
    ///
    /// - `M0`、非有限进度或 `progress <= 0.0` 恒返回 [`IconMotionSample::IDENTITY`]；
    /// - 输出自动经过 `tier.clamp_sample(..., self.rotation_exemption())` 硬钳制。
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
                let (dy, ds) = if is_m1 { (-0.75, 0.03) } else { (-1.5, 0.06) };
                IconMotionSample {
                    translate_dp: Vec2::new(0.0, dy * p),
                    scale_xy: Vec2::new(1.0 + ds * p, 1.0 + ds * p),
                    rotation_deg: 0.0,
                    overshoot: 0.0,
                }
            }
            Self::Bounce => {
                if p >= 1.0 {
                    IconMotionSample::IDENTITY
                } else {
                    // 前 25% 微压蓄力，后 75% 弹性上跳回落，首尾严格归零。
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
                    // 单程悬停半转采用正弦往返包络，p=0.5 抵达 ±180° 峰值并在 p=0.0/1.0 平滑归零，避免末帧硬闪回 0°。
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
                    // 单程悬停四分之一转采用正弦往返包络，p=0.5 抵达 ±90° 峰值并在 p=0.0/1.0 平滑归零，避免末帧硬闪回 0°。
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
                let dist = if is_m1 { 0.8 } else { 1.8 };
                let dir = direction.unit_vec();
                IconMotionSample {
                    translate_dp: Vec2::new(dir.x * dist * p, dir.y * dist * p),
                    scale_xy: Vec2::ONE,
                    rotation_deg: 0.0,
                    overshoot: 0.0,
                }
            }
            Self::Flip { axis } => {
                let shrink = if is_m1 { 0.04 } else { 0.08 };
                let scale_xy = match axis {
                    FlipAxis::Horizontal => Vec2::new(1.0 - shrink * p, 1.0),
                    FlipAxis::Vertical => Vec2::new(1.0, 1.0 - shrink * p),
                };
                IconMotionSample {
                    translate_dp: Vec2::ZERO,
                    scale_xy,
                    rotation_deg: 0.0,
                    overshoot: 0.0,
                }
            }
            Self::PulseScale => {
                let ds = if is_m1 { 0.035 } else { 0.07 };
                IconMotionSample {
                    translate_dp: Vec2::ZERO,
                    scale_xy: Vec2::new(1.0 + ds * p, 1.0 + ds * p),
                    rotation_deg: 0.0,
                    overshoot: 0.0,
                }
            }
        };
        tier.clamp_sample(raw, self.rotation_exemption())
    }
}

/// 图标微动效分级克制矩阵（M0–M4）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum IconMotionTier {
    /// 静默禁动：高频列表实体图标、警报/状态徽章、窗口与弹窗关闭按钮、以及全部 `disabled` 控件。
    M0,
    /// 极微触感：高密度菜单独立快捷按钮、标签关闭 `×`、重复行容器内独立行操作按钮（严格零过冲）。
    M1,
    /// 克制交互入口：独立功能按钮、顶层导航控制、展开/折叠指示器、输入框内嵌按钮（严格零过冲）。
    M2,
    /// 专属语义动效：精选多部件刚体/解析矢量 Rig 及显式 opt-in 受控 `HoverDwellLoop`（过冲 `<= 8%`）。
    M3,
    /// 持续进行态与品牌 Hero：仅真实业务进行态（加载/同步/下载）或 `>= 48dp` Hero，严禁绑定悬停。
    M4,
}

/// 单个 [`IconMotionTier`] 的量化幅度、过冲与时长硬上限。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconMotionLimits {
    /// 最大位移幅度（dp）。
    pub max_translate_dp: f32,
    /// 最小缩放倍率。
    pub min_scale: f32,
    /// 最大缩放倍率。
    pub max_scale: f32,
    /// 非豁免场景下的最大单向旋转角度（度）。
    pub max_rotation_deg: f32,
    /// 允许的最大阻尼过冲比例（`0.0` 表示严格零过冲，`0.08` 表示 `<= 8%`）。
    pub max_overshoot: f32,
    /// 普通 `OneShot` / 循环单周期的最大允许 [`DurationToken`]。
    pub max_duration: DurationToken,
    /// `StateMorph` 方向/结构过渡的最大允许 [`DurationToken`]。
    pub max_state_morph_duration: DurationToken,
}

/// 待钳制的图标微动效瞬时几何采样（位移、缩放、旋转、过冲）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconMotionSample {
    /// 平移偏移（dp）。
    pub translate_dp: Vec2,
    /// X/Y 轴缩放倍率。
    pub scale_xy: Vec2,
    /// 旋转角度（度）。
    pub rotation_deg: f32,
    /// 过冲比例（`0.0` 表示无过冲）。
    pub overshoot: f32,
}

impl Default for IconMotionSample {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl IconMotionSample {
    /// 静息恒等采样（零位移、1.0 缩放、0° 旋转、零过冲）。
    pub const IDENTITY: Self = Self {
        translate_dp: Vec2::ZERO,
        scale_xy: Vec2::ONE,
        rotation_deg: 0.0,
        overshoot: 0.0,
    };
}

impl IconMotionTier {
    /// 返回该等级对应的量化红线上限表。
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
                max_duration: DurationToken::Quick,
                max_state_morph_duration: DurationToken::Quick,
            },
            Self::M2 => IconMotionLimits {
                max_translate_dp: 2.0,
                min_scale: 0.92,
                max_scale: 1.08,
                max_rotation_deg: 12.0,
                max_overshoot: 0.0,
                max_duration: DurationToken::Short,
                max_state_morph_duration: DurationToken::Medium,
            },
            Self::M3 => IconMotionLimits {
                max_translate_dp: 2.5,
                min_scale: 0.90,
                max_scale: 1.12,
                max_rotation_deg: 25.0,
                max_overshoot: 0.08,
                max_duration: DurationToken::Medium,
                max_state_morph_duration: DurationToken::Medium,
            },
            Self::M4 => IconMotionLimits {
                max_translate_dp: 2.5,
                min_scale: 0.90,
                max_scale: 1.12,
                max_rotation_deg: 360.0,
                max_overshoot: 0.08,
                max_duration: DurationToken::Slow,
                max_state_morph_duration: DurationToken::Slow,
            },
        }
    }

    /// 返回两个等级中更克制（更低）的一档。
    #[must_use]
    pub const fn min_tier(self, other: Self) -> Self {
        if (self as u8) <= (other as u8) {
            self
        } else {
            other
        }
    }

    /// 硬钳制位移向量（dp）；非有限值归零，超出模长上限时等比缩放保留方向。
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

    /// 硬钳制单轴缩放倍率；非有限值安全回退为 `1.0`。
    #[must_use]
    pub fn clamp_scale(self, scale: f32) -> f32 {
        let limits = self.limits();
        if !scale.is_finite() {
            return 1.0;
        }
        scale.clamp(limits.min_scale, limits.max_scale)
    }

    /// 硬钳制 X/Y 缩放向量；非有限分量安全回退为 `1.0`。
    #[must_use]
    pub fn clamp_scale_xy(self, scale: Vec2) -> Vec2 {
        Vec2::new(self.clamp_scale(scale.x), self.clamp_scale(scale.y))
    }

    /// 硬钳制旋转角度（度）。
    ///
    /// - M0 / M1 始终维持 `0°` 铁律（忽略任何豁免档位）；
    /// - M2 / M3 在 [`RotationExemption::None`] 下维持 `12°` / `25°` 硬钳制，仅在合法结构化豁免下放行至对应角度上限；
    /// - M4 不设单向角度截断（供真实业务进行态连续旋转）。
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

    /// 硬钳制旋转角度（弧度）。
    #[must_use]
    pub fn clamp_rotation_rad(self, rad: f32, exemption: RotationExemption) -> f32 {
        if !rad.is_finite() {
            return 0.0;
        }
        self.clamp_rotation_deg(rad.to_degrees(), exemption)
            .to_radians()
    }

    /// 硬钳制阻尼过冲比例；M0/M1/M2 严格归零，M3/M4 封顶 `0.08`（8%）。
    #[must_use]
    pub fn clamp_overshoot(self, overshoot: f32) -> f32 {
        let max_over = self.limits().max_overshoot;
        if max_over <= 0.0 || !overshoot.is_finite() || overshoot <= 0.0 {
            return 0.0;
        }
        overshoot.clamp(0.0, max_over)
    }

    /// 硬钳制播放时长令牌至当前等级允许上限。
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

    /// 对整组 [`IconMotionSample`] 执行一次性全维度硬钳制。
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

/// 语义图标微动效预设，供可交互控件通过 [`IconMotionOverride::Preset`] 收窄选用。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SemanticIconMotion {
    /// M1 极微按压触感（高密度行内按钮、标签关闭 `×`）。
    SubtlePress,
    /// M2 功能入口按钮轻浮/微缩反馈。
    ButtonLift,
    /// M2 展开/折叠指示器 90°/180° 状态旋转。
    ExpandRotate,
    /// M3 专属语义 Rig 悬停微动效（如铃铛/搜索/删除/设置）。
    SemanticRig,
    /// M3 密码框小眼睛眨眼微动效。
    EyeBlink,
    /// M3 表格排序双箭头反相错动。
    SortArrows,
    /// M3 复制→对勾状态形变。
    CopyCheck,
    /// M3 显式 opt-in 驻留受控循环（仅限 `HoverDwell` + `<= 3` 周期，严禁作为内置控件默认）。
    HoverDwellPulse,
    /// M4 真实业务进行态持续旋转（加载/同步/下载）。
    ActiveSpin,
}

impl SemanticIconMotion {
    /// 返回该预设的标称等级。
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

    /// 返回该预设对应的标准 [`IconMotionSpec`]。
    #[must_use]
    pub const fn default_spec(self) -> IconMotionSpec {
        match self {
            Self::SubtlePress => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::Press,
                playback: OneShotPlayback::PingPong,
                duration: DurationToken::Quick,
                easing: EasingToken::FastOutSlowIn,
                enter_delay: EnterDelayToken::Intent,
                cooldown: CooldownToken::None,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::ButtonLift => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PingPong,
                duration: DurationToken::Quick,
                easing: EasingToken::FastOutSlowIn,
                enter_delay: EnterDelayToken::None,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::ExpandRotate => IconMotionSpec::StateMorph {
                category: MotionCategory::Movement,
                trigger: MorphTrigger::StateChange,
                enter_duration: DurationToken::Medium,
                exit_duration: DurationToken::PanelCollapse,
                easing: EasingToken::FastOutSlowIn,
                interrupt: InterruptPolicy::ReverseSmooth,
            },
            Self::SemanticRig => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PingPong,
                duration: DurationToken::Short,
                easing: EasingToken::FastOutSlowIn,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Standard,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::EyeBlink => IconMotionSpec::OneShot {
                category: MotionCategory::Decorative,
                trigger: OneShotTrigger::HoverEnter,
                playback: OneShotPlayback::PlayOnce,
                duration: DurationToken::Medium,
                easing: EasingToken::FastOutSlowIn,
                enter_delay: EnterDelayToken::Micro,
                cooldown: CooldownToken::Long,
                interrupt: InterruptPolicy::FinishCurrent,
            },
            Self::SortArrows => IconMotionSpec::StateMorph {
                category: MotionCategory::Movement,
                trigger: MorphTrigger::StateChange,
                enter_duration: DurationToken::Short,
                exit_duration: DurationToken::Short,
                easing: EasingToken::FastOutSlowIn,
                interrupt: InterruptPolicy::ReverseSmooth,
            },
            Self::CopyCheck => IconMotionSpec::StateMorph {
                category: MotionCategory::Movement,
                trigger: MorphTrigger::StateChange,
                enter_duration: DurationToken::Short,
                exit_duration: DurationToken::Quick,
                easing: EasingToken::FastOutSlowIn,
                interrupt: InterruptPolicy::ReverseSmooth,
            },
            Self::HoverDwellPulse => IconMotionSpec::AmbientLoop {
                kind: AmbientLoopKind::HoverDwellLoop {
                    dwell: DwellToken::Standard,
                    cap: LoopCapToken::THREE_CYCLES,
                },
                cycle_duration: DurationToken::Slow,
            },
            Self::ActiveSpin => IconMotionSpec::AmbientLoop {
                kind: AmbientLoopKind::ActiveStateLoop,
                cycle_duration: DurationToken::Slow,
            },
        }
    }
}

/// 可交互控件面向业务侧暴露的收窄动效覆写枚举（纯 `Copy`，零堆分配）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconMotionOverride {
    /// 遵循控件槽位默认动效策略。
    #[default]
    Default,
    /// 显式禁用该图标槽位的微动效（静默归零）。
    Disabled,
    /// 指定 Tier A 通用几何动作预设族（受槽位 `max_tier` 与 [`RotationExemption`] 硬钳制）。
    Profile(IconMotionProfile),
    /// 指定受槽位 `max_tier` 封顶裁切的语义预设。
    Preset(SemanticIconMotion),
}

/// 控件内部声明的图标动效槽位描述符（自带 `max_tier` 编译期封顶）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconMotionSlot {
    max_tier: IconMotionTier,
}

impl IconMotionSlot {
    /// 构造受指定 [`IconMotionTier`] 封顶的图标动效槽位。
    #[must_use]
    pub const fn new(max_tier: IconMotionTier) -> Self {
        Self { max_tier }
    }

    /// 返回该槽位允许的最高动效等级。
    #[must_use]
    pub const fn max_tier(self) -> IconMotionTier {
        self.max_tier
    }

    /// 返回该槽位是否硬锁为 M0 静默禁动。
    #[must_use]
    pub const fn is_silent(self) -> bool {
        matches!(self.max_tier, IconMotionTier::M0)
    }

    /// 将请求的等级封顶至当前槽位的 `max_tier`。
    #[must_use]
    pub const fn effective_tier(self, requested: IconMotionTier) -> IconMotionTier {
        self.max_tier.min_tier(requested)
    }

    /// 按槽位 `max_tier` 裁切并校验一个 [`IconMotionSpec`]；若槽位硬锁 M0 或循环类别超档则返回 `None`。
    #[must_use]
    pub const fn clamp_spec(self, spec: IconMotionSpec) -> Option<IconMotionSpec> {
        if self.is_silent() {
            return None;
        }
        match spec {
            IconMotionSpec::OneShot {
                category,
                trigger,
                playback,
                duration,
                easing,
                enter_delay,
                cooldown,
                interrupt,
            } => Some(IconMotionSpec::OneShot {
                category,
                trigger,
                playback,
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
                easing,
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
                    easing,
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
                    cycle_duration: self.max_tier.clamp_duration(cycle_duration, false),
                })
            }
        }
    }

    /// 结合默认预设与业务侧 [`IconMotionOverride`] 解析最终生效的受钳制 [`IconMotionSpec`]。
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

/// 交互意图：悬停进入防抖令牌（不受 `speed_scale` 缩放，等待期仅走 `wake_after`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EnterDelayToken {
    /// 0 ms：低中密度主按钮即时跟手。
    None,
    /// 24 ms：滤除单帧擦边。
    Micro,
    /// 40 ms：高密度工具栏/菜单/行内操作按钮意图确认。
    Intent,
}

impl EnterDelayToken {
    /// 返回防抖毫秒数（独立于 `speed_scale`）。
    #[must_use]
    pub const fn millis(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Micro => ENTER_DELAY_MICRO_MS,
            Self::Intent => ENTER_DELAY_INTENT_MS,
        }
    }

    /// 返回防抖 [`Duration`]（独立于 `speed_scale`）。
    #[must_use]
    pub const fn duration(self) -> Duration {
        Duration::from_millis(self.millis() as u64)
    }
}

/// 交互意图：悬停驻留触发阈值（不受 `speed_scale` 缩放，等待期仅走 `wake_after`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DwellToken {
    /// 220 ms：短驻留阈值。
    Short,
    /// 300 ms：标准驻留阈值。
    Standard,
}

impl DwellToken {
    /// 返回驻留毫秒数（独立于 `speed_scale`）。
    #[must_use]
    pub const fn millis(self) -> u32 {
        match self {
            Self::Short => DWELL_SHORT_MS,
            Self::Standard => DWELL_STANDARD_MS,
        }
    }

    /// 返回驻留 [`Duration`]（独立于 `speed_scale`）。
    #[must_use]
    pub const fn duration(self) -> Duration {
        Duration::from_millis(self.millis() as u64)
    }
}

/// 交互意图：重复悬停冷却时间（不受 `speed_scale` 缩放，仅采用 `Instant` 懒比对）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CooldownToken {
    /// 0 ms：无冷却。
    None,
    /// 400 ms：标准悬停冷却窗口。
    Standard,
    /// 700 ms：长悬停冷却窗口（如密码框小眼睛眨眼）。
    Long,
}

impl CooldownToken {
    /// 返回冷却毫秒数（独立于 `speed_scale`）。
    #[must_use]
    pub const fn millis(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Standard => COOLDOWN_STANDARD_MS,
            Self::Long => COOLDOWN_LONG_MS,
        }
    }

    /// 返回冷却 [`Duration`]（独立于 `speed_scale`）。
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

/// 悬停循环硬停机上限（构造期严格约束在 `1..=3` 周期或 `1..=3` 秒以内，不受 `speed_scale` 缩放）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct LoopCapToken {
    inner: LoopCapInner,
}

impl LoopCapToken {
    /// 1 个循环周期上限。
    pub const ONE_CYCLE: Self = Self {
        inner: LoopCapInner::MaxCycles(1),
    };
    /// 2 个循环周期上限。
    pub const TWO_CYCLES: Self = Self {
        inner: LoopCapInner::MaxCycles(2),
    };
    /// 3 个循环周期上限（最大允许值）。
    pub const THREE_CYCLES: Self = Self {
        inner: LoopCapInner::MaxCycles(MAX_HOVER_LOOP_CYCLES),
    };
    /// 1 秒持续时长上限。
    pub const ONE_SEC: Self = Self {
        inner: LoopCapInner::MaxDurationSecs(1),
    };
    /// 2 秒持续时长上限。
    pub const TWO_SECS: Self = Self {
        inner: LoopCapInner::MaxDurationSecs(2),
    };
    /// 3 秒持续时长上限（最大允许值）。
    pub const THREE_SECS: Self = Self {
        inner: LoopCapInner::MaxDurationSecs(MAX_HOVER_LOOP_SECS),
    };

    /// 按周期数构造上限；仅接受 `1..=3`，越界返回 `None`。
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

    /// 按周期数构造上限，并将越界值钳制至 `1..=3`。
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

    /// 按持续秒数构造上限；仅接受 `1..=3`（`<= 3.0s`），越界返回 `None`。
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

    /// 按持续秒数构造上限，并将越界值钳制至 `1..=3`。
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

    /// 若为周期上限，返回最大周期数（必在 `1..=3`）。
    #[must_use]
    pub const fn as_max_cycles(self) -> Option<u8> {
        match self.inner {
            LoopCapInner::MaxCycles(c) => Some(c),
            LoopCapInner::MaxDurationSecs(_) => None,
        }
    }

    /// 若为时长上限，返回最大持续 [`Duration`]（必在 `1s..=3s`）。
    #[must_use]
    pub const fn as_max_duration(self) -> Option<Duration> {
        match self.inner {
            LoopCapInner::MaxCycles(_) => None,
            LoopCapInner::MaxDurationSecs(s) => Some(Duration::from_secs(s as u64)),
        }
    }

    /// 判断当前已完成的周期数或持续时长是否达到硬停机上限。
    #[must_use]
    pub fn is_reached(self, completed_cycles: u8, elapsed: Duration) -> bool {
        match self.inner {
            LoopCapInner::MaxCycles(max_c) => completed_cycles >= max_c,
            LoopCapInner::MaxDurationSecs(max_s) => elapsed >= Duration::from_secs(max_s as u64),
        }
    }
}

/// `OneShot` 族的离散触发源（编译期排除循环）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OneShotTrigger {
    /// 指针移入瞬间触发（可配 `EnterDelayToken` 防抖）。
    HoverEnter,
    /// 指针驻留达到 [`DwellToken`] 后触发。
    HoverDwell(DwellToken),
    /// 指针按下触发（100% 豁免冷却）。
    Press,
    /// 指针释放触发（100% 豁免冷却）。
    Release,
    /// 键盘焦点可见触发（100% 豁免冷却）。
    FocusVisible,
}

impl OneShotTrigger {
    /// 返回该触发源对应的抢占优先级。
    #[must_use]
    pub const fn priority(self) -> TriggerPriority {
        match self {
            Self::HoverEnter | Self::HoverDwell(_) | Self::FocusVisible => {
                TriggerPriority::HoverOrFocus
            }
            Self::Press | Self::Release => TriggerPriority::PressOrRelease,
        }
    }

    /// 返回该触发源是否受悬停冷却约束（仅 `HoverEnter` / `HoverDwell` 受冷却；
    /// `Press` / `Release` / `FocusVisible` 100% 豁免冷却）。
    #[must_use]
    pub const fn uses_cooldown(self) -> bool {
        matches!(self, Self::HoverEnter | Self::HoverDwell(_))
    }

    /// 返回该触发源是否计入每窗口悬停并发配额（`MAX_CONCURRENT_HOVER_ICONS`）。
    #[must_use]
    pub const fn counts_toward_hover_budget(self) -> bool {
        matches!(self, Self::HoverEnter | Self::HoverDwell(_))
    }
}

/// `OneShot` 族的播放形态（编译期禁止无界循环）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OneShotPlayback {
    /// 单程播放 `0.0 -> 1.0` 后复位归零。
    PlayOnce,
    /// 往返播放 `0.0 -> 1.0 -> 0.0` 后复位归零。
    PingPong,
}

/// `StateMorph` 族的双向状态触发源（天然绑定平滑折返，无 `Dwell`、无 `Cooldown`）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MorphTrigger {
    /// 语义状态翻转（如展开/折叠、勾选、排序方向、密码明暗文）。
    StateChange,
    /// 悬停保持态（移入趋近 `1.0`，移出趋近 `0.0`）。
    HoverHold,
    /// 按压保持态（按下趋近 `1.0`，松开趋近 `0.0`）。
    PressHold,
}

/// `AmbientLoop` 族的受控循环形态（编译期隔离悬停与业务进行态）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AmbientLoopKind {
    /// M3 显式 opt-in：必须经 [`DwellToken`] 驻留触发，并强制携带 [`LoopCapToken`] 硬上限。
    HoverDwellLoop {
        dwell: DwellToken,
        cap: LoopCapToken,
    },
    /// M4 真实业务进行态：严禁绑定悬停触发，仅响应 `ActiveStarted` / `ActiveEnded` 与 `HardSuppress`。
    ActiveStateLoop,
}

/// 动画中断策略（按行为族分治）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum InterruptPolicy {
    /// `OneShot` 默认：播完当前周期后归零，避免半途倒放抽搐。
    FinishCurrent,
    /// `StateMorph` 默认：保持当前进度与速度无缝折返。
    ReverseSmooth,
    /// 异常强制归零（`disabled`、策略关闭、`reduced_motion`、失焦、LRU 淘汰）。
    SnapReset,
}

/// 四级确定性抢占优先级（数值越大优先级越高）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum TriggerPriority {
    /// 最低级：悬停进入/驻留/焦点可见。
    HoverOrFocus = 1,
    /// 次高级：即时按压/释放（抢占待触发防抖与悬停播放）。
    PressOrRelease = 2,
    /// 高优先级：功能状态翻转与 M4 活跃态控制（抢占悬停与按压微动效）。
    StateChange = 3,
    /// 最高优先级：无条件硬抑制（`disabled` / 策略关闭 / `reduced_motion` / 窗口失焦 / 离屏）。
    HardSuppress = 4,
}

/// 三族互斥图标微动效声明模型（编译期排除非法触发-行为组合）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconMotionSpec {
    /// 离散触发的一次性微动效（编译期禁止循环）。
    OneShot {
        category: MotionCategory,
        trigger: OneShotTrigger,
        playback: OneShotPlayback,
        duration: DurationToken,
        easing: EasingToken,
        enter_delay: EnterDelayToken,
        cooldown: CooldownToken,
        interrupt: InterruptPolicy,
    },
    /// 双向状态平滑插值（`exit_duration <= enter_duration`，豁免冷却）。
    StateMorph {
        category: MotionCategory,
        trigger: MorphTrigger,
        enter_duration: DurationToken,
        exit_duration: DurationToken,
        easing: EasingToken,
        interrupt: InterruptPolicy,
    },
    /// 受控循环（固定归属 [`MotionCategory::Decorative`]）。
    AmbientLoop {
        kind: AmbientLoopKind,
        cycle_duration: DurationToken,
    },
}

/// 保证 `StateMorph` 退场时长不长于入场时长（`exit <= enter`）。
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
    /// 构造默认 `InterruptPolicy::FinishCurrent` 的 `OneShot` 声明。
    #[must_use]
    pub const fn one_shot(
        category: MotionCategory,
        trigger: OneShotTrigger,
        playback: OneShotPlayback,
        duration: DurationToken,
        easing: EasingToken,
        enter_delay: EnterDelayToken,
        cooldown: CooldownToken,
    ) -> Self {
        Self::OneShot {
            category,
            trigger,
            playback,
            duration,
            easing,
            enter_delay,
            cooldown,
            interrupt: InterruptPolicy::FinishCurrent,
        }
    }

    /// 构造 `StateMorph` 声明，自动强制 `exit_duration <= enter_duration` 并默认 `ReverseSmooth`。
    #[must_use]
    pub const fn state_morph(
        category: MotionCategory,
        trigger: MorphTrigger,
        enter_duration: DurationToken,
        exit_duration: DurationToken,
        easing: EasingToken,
    ) -> Self {
        Self::StateMorph {
            category,
            trigger,
            enter_duration,
            exit_duration: effective_exit_duration(enter_duration, exit_duration),
            easing,
            interrupt: InterruptPolicy::ReverseSmooth,
        }
    }

    /// 构造 M3 显式 opt-in `HoverDwellLoop` 声明（固定归属 `Decorative`）。
    #[must_use]
    pub const fn hover_dwell_loop(
        dwell: DwellToken,
        cap: LoopCapToken,
        cycle_duration: DurationToken,
    ) -> Self {
        Self::AmbientLoop {
            kind: AmbientLoopKind::HoverDwellLoop { dwell, cap },
            cycle_duration,
        }
    }

    /// 构造 M4 `ActiveStateLoop` 声明（固定归属 `Decorative`，严禁绑定悬停）。
    #[must_use]
    pub const fn active_state_loop(cycle_duration: DurationToken) -> Self {
        Self::AmbientLoop {
            kind: AmbientLoopKind::ActiveStateLoop,
            cycle_duration,
        }
    }

    /// 返回该声明所属的 [`MotionCategory`]（`AmbientLoop` 恒为 [`MotionCategory::Decorative`]）。
    #[must_use]
    pub const fn category(&self) -> MotionCategory {
        match self {
            Self::OneShot { category, .. } | Self::StateMorph { category, .. } => *category,
            Self::AmbientLoop { .. } => MotionCategory::Decorative,
        }
    }

    /// 返回该声明是否受每窗口悬停并发配额约束。
    #[must_use]
    pub const fn counts_toward_hover_budget(&self) -> bool {
        match self {
            Self::OneShot { trigger, .. } => trigger.counts_toward_hover_budget(),
            Self::StateMorph { .. } | Self::AmbientLoop { .. } => false,
        }
    }
}

/// 驱动单槽位图标动效状态机的输入事件。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum IconMotionEvent {
    /// 指针移入热区。
    HoverEnter,
    /// 指针移出热区。
    HoverLeave,
    /// 指针按下（100% 豁免冷却）。
    Press,
    /// 指针释放（100% 豁免冷却）。
    Release,
    /// 键盘焦点可见进入（100% 豁免冷却）。
    FocusVisible,
    /// 键盘焦点离开。
    FocusLeave,
    /// 语义状态翻转，目标进度自动钳制在 `[0.0, 1.0]`（100% 豁免冷却）。
    StateChange { target: f32 },
    /// M4 真实业务进行态启动。
    ActiveStarted,
    /// M4 真实业务进行态结束。
    ActiveEnded,
    /// 最高优先级强制抑制（`disabled` / 策略关闭 / `reduced_motion` / 失焦 / 离屏）。
    HardSuppress,
}

impl IconMotionEvent {
    /// 返回该事件的抢占优先级。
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

/// 单槽位图标微动效运行态（纯数据，零堆分配）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum IconMotionPhase {
    /// 静息态（0-FPS 休眠）。
    Idle,
    /// 等待 `EnterDelayToken` 到期（0-FPS，仅通过 `wake_after` 离散唤醒）。
    PendingDelay { fire_at: Instant },
    /// 等待 `DwellToken` 驻留到期（0-FPS，仅通过 `wake_after` 离散唤醒）。
    PendingDwell { fire_at: Instant },
    /// 正在播放 `OneShot`（连续驱动）。
    Playing {
        progress: f32,
        forward: bool,
        priority: TriggerPriority,
    },
    /// `OneShot` 离开后的 `FinishCurrent` 收尾态（连续驱动，属 LRU 优先淘汰候选）。
    Finishing { progress: f32, forward: bool },
    /// `StateMorph` 临界阻尼弹簧平滑插值中（连续驱动）。
    Morphing {
        progress: f32,
        velocity: f32,
        target: f32,
    },
    /// `AmbientLoop` 循环播放中（连续驱动）。
    Looping {
        phase: f32,
        completed_cycles: u8,
        started_at: Instant,
    },
    /// `HoverDwellLoop` 抵达 [`LoopCapToken`] 硬上限后的静息态（0-FPS，直至 `HoverLeave` 复位 `Idle`）。
    CappedRest,
}

impl IconMotionPhase {
    /// 返回当前阶段是否需要连续动画帧驱动。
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

    /// 返回当前阶段是否处于可被 LRU 优先淘汰的 `Finishing` 收尾态。
    #[must_use]
    pub const fn is_finishing(self) -> bool {
        matches!(self, Self::Finishing { .. })
    }
}

/// 单步推进或事件处理输出：显式驱动 `AnimationDemand` 与 `transform_idx == 0` 归零契约。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconMotionStepOutcome {
    /// 当前输出进度（`OneShot`/`AmbientLoop` 静息时严格为 `0.0`；`StateMorph` 静息时为终态 `0.0` 或 `1.0`）。
    pub progress: f32,
    /// 为 `true` 时渲染侧必须置位 `transform_idx != 0`；
    /// 为 `false` 时渲染侧必须严格复位 `transform_idx == 0` 恢复 1:1 物理像素对齐。
    pub is_animating: bool,
    /// 仅在 `PendingDelay` / `PendingDwell` 等待期返回 `Some(dur)`，对应 `AnimationDemand::After(dur)`；
    /// 其余阶段严格返回 `None`。
    pub wake_after: Option<Duration>,
}

/// 单槽位确定性图标微动效状态机。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconMotionState {
    spec: IconMotionSpec,
    phase: IconMotionPhase,
    stable_progress: f32,
    last_finished_at: Option<Instant>,
    hovered: bool,
    pressed: bool,
    focused: bool,
    active: bool,
    disabled: bool,
    suppress_hover_reentry: bool,
}

impl IconMotionState {
    /// 使用指定 [`IconMotionSpec`] 创建处于静息态（`Idle`）的状态机。
    #[must_use]
    pub const fn new(spec: IconMotionSpec) -> Self {
        Self {
            spec,
            phase: IconMotionPhase::Idle,
            stable_progress: 0.0,
            last_finished_at: None,
            hovered: false,
            pressed: false,
            focused: false,
            active: false,
            disabled: false,
            suppress_hover_reentry: false,
        }
    }

    /// 为 `StateMorph` 创建带有初始稳态进度（如已展开 `1.0`）的状态机。
    #[must_use]
    pub fn with_initial_progress(spec: IconMotionSpec, initial_progress: f32) -> Self {
        let mut state = Self::new(spec);
        if matches!(spec, IconMotionSpec::StateMorph { .. }) {
            state.stable_progress = sanitize_unit(initial_progress);
        }
        state
    }

    /// 返回当前绑定的 [`IconMotionSpec`]。
    #[must_use]
    pub const fn spec(&self) -> IconMotionSpec {
        self.spec
    }

    /// 返回当前运行阶段 [`IconMotionPhase`]。
    #[must_use]
    pub const fn phase(&self) -> IconMotionPhase {
        self.phase
    }

    /// 返回最近一次 `OneShot` 自然完成的时间戳（供懒冷却判定）。
    #[must_use]
    pub const fn last_finished_at(&self) -> Option<Instant> {
        self.last_finished_at
    }

    /// 设置控件是否处于禁用态；进入禁用态时立即执行最高优先级硬抑制归零。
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

    /// 设置是否抑制已激活态（`selected`/`checked`/`expanded`）的重复悬停入场动效。
    pub fn set_suppress_hover_reentry(&mut self, suppress: bool) {
        self.suppress_hover_reentry = suppress;
    }

    /// 强制执行 `SnapReset` 归零（用于并发 LRU 淘汰或异常中断）。
    pub fn snap_reset(&mut self) {
        self.phase = IconMotionPhase::Idle;
        if !matches!(self.spec, IconMotionSpec::StateMorph { .. }) {
            self.stable_progress = 0.0;
        }
    }

    /// 在显式 [`MotionPolicy`] 与 [`MotionCategory`] 下解析当前状态输出（不推进时间）。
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

    /// 在显式 [`MotionPolicy`] 与 [`MotionCategory`] 下处理输入事件。
    pub fn handle_event(
        &mut self,
        event: IconMotionEvent,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> IconMotionStepOutcome {
        // 同步基础交互标志（即使在抑制期也跟踪目标状态，以便状态不丢失）。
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

        // 检查全局/分类/无障碍/禁用硬抑制（P4）。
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

    /// 在显式 [`MotionPolicy`] 与 [`MotionCategory`] 下按时间增量 `dt`（秒）推进状态机。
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
                        forward: true,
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
                                forward: true,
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
            IconMotionPhase::Playing {
                progress,
                forward,
                priority,
            } => {
                if let IconMotionSpec::OneShot {
                    playback, duration, ..
                } = self.spec
                {
                    let eff_secs = policy.effective_duration_for(category, duration);
                    if eff_secs <= 0.0 {
                        self.finish_one_shot(now);
                    } else if clean_dt > 0.0 {
                        let (next_p, next_fwd, done) =
                            advance_one_shot(progress, forward, playback, clean_dt, eff_secs);
                        if done {
                            self.finish_one_shot(now);
                        } else {
                            self.phase = IconMotionPhase::Playing {
                                progress: next_p,
                                forward: next_fwd,
                                priority,
                            };
                        }
                    }
                } else {
                    self.phase = IconMotionPhase::Idle;
                }
            }
            IconMotionPhase::Finishing { progress, forward } => {
                if let IconMotionSpec::OneShot {
                    playback,
                    duration,
                    interrupt,
                    ..
                } = self.spec
                {
                    let eff_secs = policy.effective_duration_for(category, duration);
                    if eff_secs <= 0.0 {
                        self.finish_one_shot(now);
                    } else if clean_dt > 0.0 {
                        let (next_p, next_fwd, done) = match interrupt {
                            InterruptPolicy::ReverseSmooth => {
                                let step_p = clean_dt / eff_secs;
                                let p = (progress - step_p).max(0.0);
                                (p, false, p <= 0.0)
                            }
                            InterruptPolicy::FinishCurrent => {
                                advance_one_shot(progress, forward, playback, clean_dt, eff_secs)
                            }
                            InterruptPolicy::SnapReset => (0.0, false, true),
                        };
                        if done {
                            self.finish_one_shot(now);
                        } else {
                            self.phase = IconMotionPhase::Finishing {
                                progress: next_p,
                                forward: next_fwd,
                            };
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
                    let base_secs = base_token.secs();
                    if base_secs <= 0.0 {
                        self.stable_progress = target;
                        self.phase = IconMotionPhase::Idle;
                    } else if clean_dt > 0.0 {
                        let omega = CRITICALLY_DAMPED_SETTLE_OMEGA_T / base_secs;
                        let mut spring = Spring::critically_damped(omega * omega, progress);
                        spring.velocity = velocity;
                        spring.set_target(target);
                        let moving = spring.step_with_category(clean_dt, policy, category);
                        if moving {
                            self.phase = IconMotionPhase::Morphing {
                                progress: spring.value.clamp(0.0, 1.0),
                                velocity: spring.velocity,
                                target,
                            };
                        } else {
                            self.stable_progress = target;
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
                    let eff_secs = policy.effective_duration_for(category, cycle_duration);
                    if eff_secs <= 0.0 {
                        self.phase = IconMotionPhase::Idle;
                    } else {
                        let mut next_phase = phase + clean_dt / eff_secs;
                        let mut next_cycles = completed_cycles;
                        while next_phase >= 1.0 {
                            next_phase -= 1.0;
                            next_cycles = next_cycles.saturating_add(1);
                        }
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
        // 高优先级事件（StateChange / Press / Release）可抢占低优先级待触发或播放态。
        if let Some(active_prio) = self.current_active_priority()
            && event.priority() > active_prio
        {
            match event {
                IconMotionEvent::StateChange { .. } => {
                    self.phase = IconMotionPhase::Idle;
                    return;
                }
                IconMotionEvent::Press if trigger != OneShotTrigger::Press => {
                    self.phase = IconMotionPhase::Idle;
                    return;
                }
                IconMotionEvent::Release if trigger != OneShotTrigger::Release => {
                    self.phase = IconMotionPhase::Idle;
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
                                forward: true,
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
                    forward,
                    priority: TriggerPriority::HoverOrFocus,
                } => match interrupt {
                    InterruptPolicy::FinishCurrent => {
                        self.phase = IconMotionPhase::Finishing { progress, forward };
                    }
                    InterruptPolicy::ReverseSmooth => {
                        self.phase = IconMotionPhase::Finishing {
                            progress,
                            forward: false,
                        };
                    }
                    InterruptPolicy::SnapReset => {
                        self.phase = IconMotionPhase::Idle;
                    }
                },
                _ => {}
            },
            IconMotionEvent::Press => {
                if trigger == OneShotTrigger::Press {
                    // Press 100% 豁免冷却，并抢占同槽位低优先级状态。
                    self.phase = IconMotionPhase::Playing {
                        progress: 0.0,
                        forward: true,
                        priority: TriggerPriority::PressOrRelease,
                    };
                }
            }
            IconMotionEvent::Release => {
                if trigger == OneShotTrigger::Release {
                    // Release 100% 豁免冷却，并抢占同槽位低优先级状态。
                    self.phase = IconMotionPhase::Playing {
                        progress: 0.0,
                        forward: true,
                        priority: TriggerPriority::PressOrRelease,
                    };
                }
            }
            IconMotionEvent::FocusVisible => {
                if trigger == OneShotTrigger::FocusVisible && self.phase == IconMotionPhase::Idle {
                    // FocusVisible 100% 豁免冷却。
                    self.phase = IconMotionPhase::Playing {
                        progress: 0.0,
                        forward: true,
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
                    // 高优先级事件立即中断悬停循环等待或播放。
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
                // 严格隔离：M4 ActiveStateLoop 永不响应悬停事件。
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

/// 窗口级图标动效槽位稀疏主键（与 `AppRuntime` 托管表 `(owner_node_key, slot_id)` 一一对应）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IconMotionSlotKey {
    /// 宿主控件节点键。
    pub owner_node_key: u64,
    /// 同控件内的子槽位编号（如展开箭头、关闭按钮、小眼睛按钮）。
    pub slot_id: u16,
}

impl IconMotionSlotKey {
    /// 构造槽位主键。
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

/// 窗口级悬停并发配额与稀疏槽位 LRU 管理器（每窗软上限 [`MAX_CONCURRENT_HOVER_ICONS`] = 4）。
#[derive(Clone, Debug, Default)]
pub struct IconHoverBudgetManager {
    slots: BTreeMap<IconMotionSlotKey, ManagedSlot>,
    next_seq: u64,
    eviction_count: u64,
    current_frame: u64,
}

impl IconHoverBudgetManager {
    /// 创建空的窗口级并发配额管理器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 返回当前托管的稀疏槽位总数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// 返回当前管理器是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// 返回当前计入悬停配额的活跃 `OneShot` 槽位数（保证 `<= MAX_CONCURRENT_HOVER_ICONS`）。
    #[must_use]
    pub fn active_hover_count(&self) -> usize {
        self.slots
            .values()
            .filter(|entry| is_counted_hover_active(&entry.state))
            .count()
    }

    /// 返回累计触发的 LRU 淘汰次数。
    #[must_use]
    pub const fn eviction_count(&self) -> u64 {
        self.eviction_count
    }

    /// 返回是否存在任意需要连续动画帧驱动的槽位（并入 `has_active_animations()`）。
    #[must_use]
    pub fn has_continuous_animations(&self) -> bool {
        self.slots
            .values()
            .any(|entry| entry.state.phase().is_continuous())
    }

    /// 返回所有 `PendingDelay` / `PendingDwell` 槽位中最近的离散唤醒剩余时长（对应 `AnimationDemand::After`）。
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

    /// 推进当前帧纪元（供帧末 [`Self::gc_unseen`] 回收离屏或已卸载槽位）。
    pub fn begin_frame(&mut self, frame: u64) {
        self.current_frame = frame;
    }

    /// 注册或更新指定槽位（若已存在且 `spec` 相同则复用运行态并刷新当前帧纪元）。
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

    /// 查询指定槽位的当前状态引用。
    #[must_use]
    pub fn slot_state(&self, key: IconMotionSlotKey) -> Option<&IconMotionState> {
        self.slots.get(&key).map(|entry| &entry.state)
    }

    /// 在显式 [`MotionPolicy`] 与 [`MotionCategory`] 下向指定槽位派发事件，并在超限时执行优先淘汰 `Finishing` 的 LRU 裁剪。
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
        let outcome = {
            let entry = self.ensure_slot_mut(key, spec);
            entry.seen_frame = frame;
            let was_counted = is_counted_hover_active(&entry.state);
            let out = entry.state.handle_event(event, now, policy, category);
            if !was_counted && is_counted_hover_active(&entry.state) {
                entry.last_touched_seq = seq;
            }
            out
        };
        self.enforce_hover_budget(Some(key));
        outcome
    }

    /// 在显式 [`MotionPolicy`] 与 [`MotionCategory`] 下步进单个槽位并在防抖/驻留到期触发时执行 LRU 裁剪。
    pub fn step_slot(
        &mut self,
        key: IconMotionSlotKey,
        dt: f32,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) -> Option<IconMotionStepOutcome> {
        let seq = self.bump_seq();
        let outcome = {
            let entry = self.slots.get_mut(&key)?;
            let was_counted = is_counted_hover_active(&entry.state);
            let out = entry.state.step(dt, now, policy, category);
            if !was_counted && is_counted_hover_active(&entry.state) {
                entry.last_touched_seq = seq;
            }
            out
        };
        self.enforce_hover_budget(Some(key));
        Some(outcome)
    }

    /// 在显式 [`MotionPolicy`] 与 [`MotionCategory`] 下推进管理器中所有槽位一步。
    pub fn step_all(
        &mut self,
        dt: f32,
        now: Instant,
        policy: MotionPolicy,
        category: MotionCategory,
    ) {
        let keys: Vec<IconMotionSlotKey> = self.slots.keys().copied().collect();
        for key in keys {
            let _ = self.step_slot(key, dt, now, policy, category);
        }
    }

    /// 向全部托管槽位广播 `HardSuppress`（用于窗口失焦或最小化）。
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

    /// 移除指定槽位。
    pub fn remove_slot(&mut self, key: IconMotionSlotKey) -> bool {
        self.slots.remove(&key).is_some()
    }

    /// 帧末纪元 GC：回收 `seen_frame < current_frame` 的离屏或已卸载槽位。
    pub fn gc_unseen(&mut self, current_frame: u64) {
        self.slots
            .retain(|_, entry| entry.seen_frame >= current_frame);
    }

    fn bump_seq(&mut self) -> u64 {
        self.next_seq = self.next_seq.saturating_add(1);
        self.next_seq
    }

    /// 若活跃悬停 `OneShot` 超出 `MAX_CONCURRENT_HOVER_ICONS`，按 LRU 优先淘汰最旧 `Finishing` 槽位并立即 `SnapReset`。
    fn enforce_hover_budget(&mut self, protected: Option<IconMotionSlotKey>) {
        while self.active_hover_count() > MAX_CONCURRENT_HOVER_ICONS {
            // 第一优先级：最旧的 Finishing 槽位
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

            // 第二优先级：若无 Finishing，淘汰最旧的悬停 Playing 槽位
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

fn advance_one_shot(
    progress: f32,
    forward: bool,
    playback: OneShotPlayback,
    dt: f32,
    effective_secs: f32,
) -> (f32, bool, bool) {
    const EPS: f32 = 1e-5;
    match playback {
        OneShotPlayback::PlayOnce => {
            let next = progress + dt / effective_secs;
            if next >= 1.0 - EPS {
                (0.0, true, true)
            } else {
                (next, true, false)
            }
        }
        OneShotPlayback::PingPong => {
            let half_secs = (effective_secs * 0.5).max(1e-6);
            let step = dt / half_secs;
            if forward {
                let next = progress + step;
                if next >= 1.0 - EPS {
                    let overflow = (next - 1.0).max(0.0);
                    let back = 1.0 - overflow;
                    if back <= EPS {
                        (0.0, false, true)
                    } else {
                        (back, false, false)
                    }
                } else {
                    (next, true, false)
                }
            } else {
                let next = progress - step;
                if next <= EPS {
                    (0.0, false, true)
                } else {
                    (next, false, false)
                }
            }
        }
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
            translate_dp: Vec2::new(6.0, 8.0), // 模长 10dp
            scale_xy: Vec2::new(0.5, 1.5),
            rotation_deg: 90.0,
            overshoot: 0.35,
        };

        // M0：全维度归零（即使传入 Full360 豁免也严格归零）
        let m0 = IconMotionTier::M0.clamp_sample(extreme, RotationExemption::Full360);
        assert_eq!(m0, IconMotionSample::IDENTITY);
        assert_eq!(
            IconMotionTier::M0.clamp_duration(DurationToken::Slow, true),
            DurationToken::Instant
        );

        // M1：<= 1.0dp, 0.95..=1.04, 0°（即使传入 Full360 豁免也维持 0° 铁律）, 0% 过冲, <= Quick (90ms)
        let m1 = IconMotionTier::M1.clamp_sample(extreme, RotationExemption::Full360);
        assert!((m1.translate_dp.length() - 1.0).abs() < 1e-5);
        assert_eq!(m1.scale_xy, Vec2::new(0.95, 1.04));
        assert_eq!(m1.rotation_deg, 0.0);
        assert_eq!(m1.overshoot, 0.0);
        assert_eq!(
            IconMotionTier::M1.clamp_duration(DurationToken::Medium, false),
            DurationToken::Quick
        );

        // M2：<= 2.0dp, 0.92..=1.08, 非豁免 <= 12° / Half180 豁免放行 90°/180°, 0% 过冲
        let m2_normal = IconMotionTier::M2.clamp_sample(extreme, RotationExemption::None);
        assert!((m2_normal.translate_dp.length() - 2.0).abs() < 1e-5);
        assert_eq!(m2_normal.scale_xy, Vec2::new(0.92, 1.08));
        assert_eq!(m2_normal.rotation_deg, 12.0);
        assert_eq!(m2_normal.overshoot, 0.0);
        assert_eq!(
            IconMotionTier::M2.clamp_duration(DurationToken::Slow, false),
            DurationToken::Short
        );
        assert_eq!(
            IconMotionTier::M2.clamp_duration(DurationToken::Slow, true),
            DurationToken::Medium
        );
        let m2_morph = IconMotionTier::M2.clamp_sample(extreme, RotationExemption::Half180);
        assert_eq!(m2_morph.rotation_deg, 90.0);

        // M3：<= 2.5dp, <= 25°, 过冲 <= 8%, <= Medium (180ms)
        let m3 = IconMotionTier::M3.clamp_sample(extreme, RotationExemption::None);
        assert!((m3.translate_dp.length() - 2.5).abs() < 1e-5);
        assert_eq!(m3.rotation_deg, 25.0);
        assert_eq!(m3.overshoot, 0.08);
        assert_eq!(
            IconMotionTier::M3.clamp_duration(DurationToken::Slow, false),
            DurationToken::Medium
        );

        // 非有限值安全回退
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
        // M1 槽位不允许强升 M3 HoverDwellPulse 或 M4 ActiveSpin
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
        // M1 槽位裁切 M3 OneShot 时长至 Quick (90ms)
        let clamped = m1_slot
            .resolve_override(
                SemanticIconMotion::SubtlePress,
                IconMotionOverride::Preset(SemanticIconMotion::EyeBlink),
            )
            .expect("OneShot clamped to M1 should remain valid");
        match clamped {
            IconMotionSpec::OneShot { duration, .. } => assert_eq!(duration, DurationToken::Quick),
            other => panic!("expected OneShot, got {other:?}"),
        }
    }

    #[test]
    fn enter_delay_and_dwell_ignore_speed_scale_while_playback_scales() {
        let slow_policy = MotionPolicy::new(false, 0.05);
        let t0 = Instant::now();

        // 1) EnterDelayToken::Intent (40ms) 在 speed_scale=0.05 下保持 40ms，等待期 0-FPS
        let delay_spec = IconMotionSpec::one_shot(
            MotionCategory::Decorative,
            OneShotTrigger::HoverEnter,
            OneShotPlayback::PlayOnce,
            DurationToken::Quick, // 90ms -> 0.05x 下展开为 1800ms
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

        // 39ms 仍处于等待期，不触发连续帧
        let out_wait = state.step(
            0.039,
            t0 + Duration::from_millis(39),
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(!out_wait.is_animating);
        assert_eq!(out_wait.wake_after, Some(Duration::from_millis(1)));

        // 40ms 精确到期，切入 Playing
        let out_fire = state.step(
            0.001,
            t0 + Duration::from_millis(40),
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(out_fire.is_animating);
        assert_eq!(out_fire.wake_after, None);

        // 推进 900ms（0.05x 下 1800ms 的一半），应仍在播放且进度约 0.5
        let out_mid = state.step(
            0.9,
            t0 + Duration::from_millis(940),
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(out_mid.is_animating);
        assert!((out_mid.progress - 0.5).abs() < 1e-3);

        // 再推进 900ms 收敛归零
        let out_done = state.step(
            0.9,
            t0 + Duration::from_millis(1840),
            slow_policy,
            MotionCategory::Decorative,
        );
        assert!(!out_done.is_animating);
        assert_eq!(out_done.progress, 0.0);
        assert_eq!(out_done.wake_after, None);

        // 2) DwellToken::Standard (300ms) 在 speed_scale=0.05 下仍为 300ms
        let dwell_spec = IconMotionSpec::hover_dwell_loop(
            DwellToken::Standard,
            LoopCapToken::TWO_CYCLES,
            DurationToken::Quick,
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

        // HoverEnter 受 CooldownToken::Standard (400ms) 约束
        let hover_spec = IconMotionSpec::one_shot(
            MotionCategory::Decorative,
            OneShotTrigger::HoverEnter,
            OneShotPlayback::PlayOnce,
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

        // 冷却期内（+200ms < 400ms）再次 HoverEnter 被忽略，且无定时唤醒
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

        // 超过冷却期（+400ms）懒比对放行
        let o_after = hover_state.handle_event(
            IconMotionEvent::HoverEnter,
            t_done + Duration::from_millis(400),
            policy,
            MotionCategory::Decorative,
        );
        assert!(o_after.is_animating);

        // Press / Release / FocusVisible 即使配置了 CooldownToken::Long 也 100% 豁免冷却
        for (trigger, event) in [
            (OneShotTrigger::Press, IconMotionEvent::Press),
            (OneShotTrigger::Release, IconMotionEvent::Release),
            (OneShotTrigger::FocusVisible, IconMotionEvent::FocusVisible),
        ] {
            let spec = IconMotionSpec::one_shot(
                MotionCategory::Decorative,
                trigger,
                OneShotPlayback::PlayOnce,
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
            // 仅隔 1ms 立即再次触发，必须 100% 放行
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

        // StateChange 100% 豁免冷却
        let morph_spec = IconMotionSpec::state_morph(
            MotionCategory::Movement,
            MorphTrigger::StateChange,
            DurationToken::Short,
            DurationToken::Quick,
            EasingToken::FastOutSlowIn,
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
            OneShotPlayback::PingPong,
            DurationToken::Medium,
            EasingToken::FastOutSlowIn,
            EnterDelayToken::Intent,
            CooldownToken::None,
        );
        let mut state = IconMotionState::new(spec);

        // P1 PendingDelay 被 P2 Press 抢占取消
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

        // P1 Playing 被 P3 StateChange 抢占取消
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

        // M4 ActiveStateLoop 严格忽略 HoverEnter / HoverLeave，仅响应 ActiveStarted / HardSuppress
        let active_spec = IconMotionSpec::active_state_loop(DurationToken::Slow);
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
            OneShotPlayback::PingPong,
            DurationToken::Medium, // 180ms
            EasingToken::FastOutSlowIn,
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
                // 确认离开的槽位进入 Finishing（FinishCurrent）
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
        // 最早的 Finishing 槽位（0..8）已被立即 SnapReset 归零
        for evicted_id in 0u64..8 {
            let st = mgr
                .slot_state(IconMotionSlotKey::new(evicted_id, 0))
                .unwrap();
            assert_eq!(st.phase(), IconMotionPhase::Idle);
        }

        // 最后一个槽位离开后推进至完全收敛，回归 0-FPS 休眠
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
            // OneShot 强制归零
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

            // HoverDwellLoop 强制归零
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

        // StateMorph 在策略关闭 / 分类关闭 / reduced_motion 下立即瞬切至终态 1.0 且不产生连续帧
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
            DwellToken::Short, // 220ms
            LoopCapToken::TWO_CYCLES,
            DurationToken::Quick, // 90ms per cycle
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

        // 驻留满 220ms 开始循环
        let t1 = t0 + Duration::from_millis(220);
        let o1 = state.step(0.22, t1, policy, MotionCategory::Decorative);
        assert!(o1.is_animating);

        // 推进 2 个完整周期（180ms）后进入 CappedRest 并归还 0-FPS
        let t2 = t1 + Duration::from_millis(190);
        let o2 = state.step(0.19, t2, policy, MotionCategory::Decorative);
        assert_eq!(state.phase(), IconMotionPhase::CappedRest);
        assert!(!o2.is_animating);
        assert_eq!(o2.progress, 0.0);
        assert_eq!(o2.wake_after, None);

        // HoverLeave 后复位 Idle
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
        // M0/M1 即使传入 Full360 也必须严格归零 0°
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

        // M2/M3 无豁免保持 12°/25° 硬钳制，结构化豁免精准放行 90°/180°/360°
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

        // 仅 StateMorph 与显式旋转类 OneShot::PlayOnce 可获豁免；PingPong/AmbientLoop/非旋转预设恒为 None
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

        // PingPong 即使配合 Spin profile 也不得放行旋转豁免
        let ping_pong_spec = SemanticIconMotion::ButtonLift.default_spec();
        assert_eq!(
            RotationExemption::for_spec_and_profile(ping_pong_spec, Some(spin_profile)),
            RotationExemption::None
        );
        // HoverDwellLoop 严禁放行旋转豁免
        let dwell_loop = SemanticIconMotion::HoverDwellPulse.default_spec();
        assert_eq!(
            RotationExemption::for_spec_and_profile(dwell_loop, Some(spin_profile)),
            RotationExemption::None
        );
        // 非旋转 OneShot::PlayOnce（如 Wiggle / Bounce）返回 None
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
        // 旋转预设区分顺/逆时针并按豁免放行至目标角度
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

        // 四向轻推符号正确且 M0 恒归零
        for (dir, expected_sign) in [
            (NudgeDirection::Left, Vec2::new(-1.0, 0.0)),
            (NudgeDirection::Right, Vec2::new(1.0, 0.0)),
            (NudgeDirection::Up, Vec2::new(0.0, -1.0)),
            (NudgeDirection::Down, Vec2::new(0.0, 1.0)),
        ] {
            let s = IconMotionProfile::Nudge { direction: dir }.evaluate(1.0, IconMotionTier::M2);
            assert!(
                s.translate_dp.x * expected_sign.x + s.translate_dp.y * expected_sign.y > 0.5,
                "nudge {dir:?} must move along its axis: {:?}",
                s.translate_dp
            );
            assert_eq!(
                IconMotionProfile::Nudge { direction: dir }.evaluate(1.0, IconMotionTier::M0),
                IconMotionSample::IDENTITY
            );
        }

        // Flip 双轴独立缩放
        let flip_h = IconMotionProfile::Flip {
            axis: FlipAxis::Horizontal,
        }
        .evaluate(1.0, IconMotionTier::M2);
        assert!(flip_h.scale_xy.x < 1.0 && (flip_h.scale_xy.y - 1.0).abs() < 1e-6);
        let flip_v = IconMotionProfile::Flip {
            axis: FlipAxis::Vertical,
        }
        .evaluate(1.0, IconMotionTier::M2);
        assert!(flip_v.scale_xy.y < 1.0 && (flip_v.scale_xy.x - 1.0).abs() < 1e-6);

        // Bounce 与 Wiggle 在 p=0.0 和 p=1.0 严格归零恒等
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

        // IconMotionOverride::Profile 受 IconMotionSlot 封顶裁切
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
            .expect("Spin profile on M2 slot should clamp duration to Short");
        match resolved {
            IconMotionSpec::OneShot {
                playback, duration, ..
            } => {
                assert_eq!(playback, OneShotPlayback::PlayOnce);
                assert_eq!(duration, DurationToken::Short);
            }
            other => panic!("expected OneShot::PlayOnce, got {other:?}"),
        }
    }
}
