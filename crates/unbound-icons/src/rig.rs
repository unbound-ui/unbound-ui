//! 图标微动效编译期 Rig 注册表与受限声明式自定义刚体轨迹（Spec #1918 / #1920）。
//!
//! 本模块实现两项核心能力：
//! 1. **Tier B 多部件刚体拆层规范（`LayeredRigSpec`）**：共享 `20×20` 归一化视口静态
//!    `PathIconSource` 常量与精确 `pivot`，运动期仅求值 `IconLayerTransform`、绝不改写
//!    静态光栅布局基线（`offset`/`scale`），保障运动期零重光栅化。
//! 2. **编译期零堆分配查找（`FluentIcon::motion_rig`）**：保持 `FluentIcon` 为轻量 `Copy`
//!    枚举零体积膨胀，覆盖首批 8 个核心专属 Rig（5 Tier B + 3 Tier C）与既有预设收编，
//!    其余图标返回 `None` 以平滑降级 Tier A 整体微动效。
//! 3. **受限声明式 `CustomIconRig`**：面向 Facade 开放有限多图层刚体轨迹参数，不包含任何
//!    函数指针、闭包或无界循环构造入口。

use std::f32::consts::{PI, TAU};

use unbound_anim::EasingToken;
use unbound_math::{Rect, Vec2};

use crate::duotone::DuotonePreset;
use crate::fluent::FluentIcon;
use crate::types::{
    AnimatedIconPreset, FillRule, IconLayer, IconLayerColor, IconLayerSource, IconLayerTransform,
    LayeredIconSource, LineCap, LineJoin, PathIconSource, PathPaint,
};

/// Tier B 内置刚体拆层共享的 `20×20` 归一化视口常量（对齐 `FluentIcon` 光学网格）。
pub const RIG_VIEW_BOX_20: Rect = Rect::new(0.0, 0.0, 20.0, 20.0);

/// Fluent 20×20 线性图标标准描边宽度。
const FLUENT_STROKE_WIDTH: f32 = 1.5;

/// 角度转弧度（编译期常量辅助）。
const fn deg_to_rad(deg: f32) -> f32 {
    deg * (PI / 180.0)
}

/// 关键帧轨道的最大帧数上限（硬上限，保障纯值 `Copy` 与 O(1) 确定性求值）。
pub const MAX_KEYFRAMES: usize = 6;

/// 将动态不透明度乘子钳制至 `[0.0, 1.0]`；非有限值安全回退为 `1.0`。
#[inline]
fn sanitize_opacity_mul(opacity_mul: f32) -> f32 {
    if opacity_mul.is_finite() {
        opacity_mul.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// 将关键帧时间戳钳制至 `[0.0, 1.0]`；非有限值安全回退为 `0.0`。
#[inline]
fn sanitize_time(t: f32) -> f32 {
    if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// 受限声明式刚体轨迹波形（全部 8 种均在 `[0.0, 1.0]` 有界进度内闭式求值，无无界循环）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RigWaveform {
    /// 单调线性过渡（`0.0 → 1.0`，适用于 `StateMorph`）。
    Linear,
    /// 单峰往返（`sin(π·u)`，首尾 `0.0` 与 `1.0` 严格归零，适用于 `OneShot`）。
    #[default]
    PingPong,
    /// 阻尼往返双摆（`sin(2π·u) · (1 - 0.5·u)`，首尾 `0.0` 与 `1.0` 严格归零，适用于 `Bell`）。
    DampedSwing,
    /// 过冲回弹（前段轻度过冲超过 `1.0` 后柔和回落，首尾 `0.0` 与 `1.0` 严格归零）。
    BackOut,
    /// 阻尼弹簧（正向首峰后伴随小幅反向回弹并衰减归零，首尾 `0.0` 与 `1.0` 严格归零）。
    Spring,
    /// 挤压拉伸（前 25% 负向蓄力挤压、后 75% 正向弹起拉伸，首尾 `0.0` 与 `1.0` 严格归零）。
    SquashStretch,
    /// 平滑呼吸脉冲（`sin²(π·u)`，起止切线水平且严格归零，峰值 `1.0` 在中点）。
    Pulse,
    /// 整圈单程旋转（`u ∈ (0, 1)` 单调推进、`u = 0.0 / 1.0` 严格归零以恢复 1:1 像素对齐）。
    FullSpin,
}

impl RigWaveform {
    /// 全部 8 种内置闭式波形常量数组。
    pub const ALL: [Self; 8] = [
        Self::Linear,
        Self::PingPong,
        Self::DampedSwing,
        Self::BackOut,
        Self::Spring,
        Self::SquashStretch,
        Self::Pulse,
        Self::FullSpin,
    ];

    /// 在有界归一化进度 `u ∈ [0.0, 1.0]` 上求值波形幅值（保证有界且有限）。
    #[must_use]
    pub fn sample(self, u: f32) -> f32 {
        if !u.is_finite() {
            return 0.0;
        }
        let t = u.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::PingPong => {
                if t <= 0.0 || t >= 1.0 {
                    0.0
                } else {
                    (PI * t).sin()
                }
            }
            Self::DampedSwing => {
                if t <= 0.0 || t >= 1.0 {
                    0.0
                } else {
                    (TAU * t).sin() * (1.0 - 0.5 * t)
                }
            }
            Self::BackOut => {
                if t <= 0.0 || t >= 1.0 {
                    0.0
                } else {
                    (PI * t).sin() * (1.0 + 0.16 * (TAU * t).sin())
                }
            }
            Self::Spring => {
                if t <= 0.0 || t >= 1.0 {
                    0.0
                } else {
                    1.82 * (-2.5 * t).exp() * (3.0 * PI * t).sin() * (1.0 - t)
                }
            }
            Self::SquashStretch => {
                if t <= 0.0 || t >= 1.0 {
                    0.0
                } else if t < 0.25 {
                    -0.3 * (PI * (t / 0.25)).sin()
                } else {
                    let s = (t - 0.25) / 0.75;
                    (PI * s).sin()
                }
            }
            Self::Pulse => {
                if t <= 0.0 || t >= 1.0 {
                    0.0
                } else {
                    let s = (PI * t).sin();
                    s * s
                }
            }
            Self::FullSpin => {
                if t <= 0.0 || t >= 1.0 {
                    0.0
                } else {
                    t
                }
            }
        }
    }
}

/// 刚体子层关键帧轨道中的单个关键帧（纯数据 `Copy`，零闭包）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigKeyframe {
    /// 归一化时间戳 `t ∈ [0.0, 1.0]`。
    pub t: f32,
    /// 相对图标矩形的归一化平移偏移。
    pub translate: Vec2,
    /// 绕图层 `pivot` 的旋转弧度。
    pub rotation_rad: f32,
    /// X/Y 轴缩放倍率（默认 `Vec2::ONE`）。
    pub scale_xy: Vec2,
    /// 子层动态不透明度乘子（严格钳制于 `0.0..=1.0`，默认 `1.0`）。
    pub opacity_mul: f32,
    /// 从本帧插值至下一帧所使用的段间缓动令牌（末帧忽略）。
    pub easing: EasingToken,
}

impl RigKeyframe {
    /// 归一化起点恒等关键帧常量（亦用作未使用轨道槽位的规范填充值）。
    pub const ZERO_ANCHOR: Self = Self {
        t: 0.0,
        translate: Vec2::ZERO,
        rotation_rad: 0.0,
        scale_xy: Vec2::ONE,
        opacity_mul: 1.0,
        easing: EasingToken::Linear,
    };

    /// 在归一化时间 `t ∈ [0.0, 1.0]` 构造恒等关键帧（默认 `EasingToken::FastOutSlowIn`）。
    #[must_use]
    pub fn at(t: f32) -> Self {
        Self {
            t: sanitize_time(t),
            translate: Vec2::ZERO,
            rotation_rad: 0.0,
            scale_xy: Vec2::ONE,
            opacity_mul: 1.0,
            easing: EasingToken::FastOutSlowIn,
        }
    }

    /// 设置归一化平移偏移。
    #[must_use]
    pub const fn with_translate(mut self, translate: Vec2) -> Self {
        self.translate = translate;
        self
    }

    /// 设置旋转角度（弧度）。
    #[must_use]
    pub const fn with_rotation_rad(mut self, rotation_rad: f32) -> Self {
        self.rotation_rad = rotation_rad;
        self
    }

    /// 设置旋转角度（度）。
    #[must_use]
    pub const fn with_rotation_deg(mut self, deg: f32) -> Self {
        self.rotation_rad = deg_to_rad(deg);
        self
    }

    /// 设置 X/Y 轴缩放倍率。
    #[must_use]
    pub const fn with_scale(mut self, scale_xy: Vec2) -> Self {
        self.scale_xy = scale_xy;
        self
    }

    /// 设置等比缩放倍率。
    #[must_use]
    pub const fn with_uniform_scale(mut self, scale: f32) -> Self {
        self.scale_xy = Vec2::new(scale, scale);
        self
    }

    /// 设置动态不透明度乘子（钳制至 `0.0..=1.0`，非有限值回退 `1.0`）。
    #[must_use]
    pub fn with_opacity_mul(mut self, opacity_mul: f32) -> Self {
        self.opacity_mul = sanitize_opacity_mul(opacity_mul);
        self
    }

    /// 设置从本帧到下一帧的段间缓动令牌。
    #[must_use]
    pub const fn with_easing(mut self, easing: EasingToken) -> Self {
        self.easing = easing;
        self
    }

    /// 规范化内部浮点字段，保证时间戳与不透明度乘子均处于合法有限区间。
    #[must_use]
    fn sanitized(self) -> Self {
        Self {
            t: sanitize_time(self.t),
            translate: Vec2::new(
                if self.translate.x.is_finite() {
                    self.translate.x
                } else {
                    0.0
                },
                if self.translate.y.is_finite() {
                    self.translate.y
                } else {
                    0.0
                },
            ),
            rotation_rad: if self.rotation_rad.is_finite() {
                self.rotation_rad
            } else {
                0.0
            },
            scale_xy: Vec2::new(
                if self.scale_xy.x.is_finite() {
                    self.scale_xy.x
                } else {
                    1.0
                },
                if self.scale_xy.y.is_finite() {
                    self.scale_xy.y
                } else {
                    1.0
                },
            ),
            opacity_mul: sanitize_opacity_mul(self.opacity_mul),
            easing: self.easing,
        }
    }
}

impl Default for RigKeyframe {
    fn default() -> Self {
        Self::ZERO_ANCHOR
    }
}

/// 单个刚体子层在某进度下的求值采样（动态刚体变换 + 动态不透明度乘子）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigLayerSample {
    /// 动态刚体变换（恒等表示静止基线）。
    pub transform: IconLayerTransform,
    /// 动态不透明度乘子（严格位于 `0.0..=1.0`，`1.0` 表示保持图层基础不透明度）。
    pub opacity_mul: f32,
}

impl RigLayerSample {
    /// 静息恒等采样（恒等变换、`opacity_mul = 1.0`）。
    pub const IDENTITY: Self = Self {
        transform: IconLayerTransform::IDENTITY,
        opacity_mul: 1.0,
    };
}

impl Default for RigLayerSample {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// 单个刚体子层的受限声明式运动轨迹参数（纯数据 `Copy`，支持 8 种闭式波形与最多 6 帧关键帧轨道，无闭包、无无界循环）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigLayerMotion {
    /// 相对图标矩形的归一化平移峰值偏移（波形模式）。
    pub translate_peak: Vec2,
    /// 绕 `pivot` 旋转峰值弧度（波形模式）。
    pub rotation_peak_rad: f32,
    /// 缩放增量峰值（波形模式，`Vec2::ZERO` 表示保持 `1.0`）。
    pub scale_delta_peak: Vec2,
    /// 不透明度增量峰值（波形模式，默认 `0.0`，求值后钳制至 `0.0..=1.0`）。
    pub opacity_delta_peak: f32,
    /// 归一化枢轴点（默认 `(0.5, 0.5)`）。
    pub pivot: Vec2,
    /// 相对整体进度的相位起始偏移（钳制于 `0.0..=0.5`，用于错峰/滞后摆动）。
    pub phase_offset: f32,
    /// 闭式有界波形种类（关键帧模式下亦决定末帧是否保持终态：`Linear` 保持，其余 `OneShot` 在 `p = 0/1` 严格归零）。
    pub waveform: RigWaveform,
    keyframes: [RigKeyframe; MAX_KEYFRAMES],
    keyframe_count: u8,
}

impl RigLayerMotion {
    /// 单子层允许的最大关键帧数量上限。
    pub const MAX_KEYFRAMES: usize = MAX_KEYFRAMES;

    /// 静止子层轨迹（恒输出 `IconLayerTransform::IDENTITY` 与 `opacity_mul = 1.0`）。
    pub const STATIC: Self = Self {
        translate_peak: Vec2::ZERO,
        rotation_peak_rad: 0.0,
        scale_delta_peak: Vec2::ZERO,
        opacity_delta_peak: 0.0,
        pivot: Vec2::new(0.5, 0.5),
        phase_offset: 0.0,
        waveform: RigWaveform::PingPong,
        keyframes: [RigKeyframe::ZERO_ANCHOR; MAX_KEYFRAMES],
        keyframe_count: 0,
    };

    /// 构造默认静止轨迹起点，便于链式 Builder 编排。
    #[must_use]
    pub const fn new() -> Self {
        Self::STATIC
    }

    /// 设置归一化平移峰值偏移（波形模式）。
    #[must_use]
    pub const fn with_translate(mut self, translate_peak: Vec2) -> Self {
        self.translate_peak = translate_peak;
        self
    }

    /// 设置旋转峰值弧度（波形模式）。
    #[must_use]
    pub const fn with_rotation_rad(mut self, rotation_peak_rad: f32) -> Self {
        self.rotation_peak_rad = rotation_peak_rad;
        self
    }

    /// 设置旋转峰值角度（度，波形模式）。
    #[must_use]
    pub const fn with_rotation_deg(mut self, deg: f32) -> Self {
        self.rotation_peak_rad = deg_to_rad(deg);
        self
    }

    /// 设置 X/Y 轴缩放增量峰值（波形模式）。
    #[must_use]
    pub const fn with_scale_delta(mut self, scale_delta_peak: Vec2) -> Self {
        self.scale_delta_peak = scale_delta_peak;
        self
    }

    /// 设置等比缩放增量峰值（波形模式）。
    #[must_use]
    pub const fn with_uniform_scale_delta(mut self, delta: f32) -> Self {
        self.scale_delta_peak = Vec2::new(delta, delta);
        self
    }

    /// 设置动态不透明度增量峰值（波形模式，如 `-0.4` 表示峰值处降至 `0.6`）。
    #[must_use]
    pub const fn with_opacity_delta(mut self, opacity_delta_peak: f32) -> Self {
        self.opacity_delta_peak = opacity_delta_peak;
        self
    }

    /// 设置归一化枢轴点（默认 `(0.5, 0.5)`）。
    #[must_use]
    pub const fn with_pivot(mut self, pivot: Vec2) -> Self {
        self.pivot = pivot;
        self
    }

    /// 设置相对整体进度的相位起始偏移（自动钳制于 `0.0..=0.5`）。
    #[must_use]
    pub const fn with_phase_offset(mut self, phase_offset: f32) -> Self {
        self.phase_offset = if phase_offset < 0.0 {
            0.0
        } else if phase_offset > 0.5 {
            0.5
        } else {
            phase_offset
        };
        self
    }

    /// 设置闭式波形种类。
    #[must_use]
    pub const fn with_waveform(mut self, waveform: RigWaveform) -> Self {
        self.waveform = waveform;
        self
    }

    /// 向有界关键帧轨道追加单个关键帧（按 `t` 升序稳定插入，超出 `MAX_KEYFRAMES = 6` 自动忽略）。
    #[must_use]
    pub fn with_keyframe(mut self, keyframe: RigKeyframe) -> Self {
        let len = self.keyframe_count as usize;
        if len >= MAX_KEYFRAMES {
            return self;
        }
        let kf = keyframe.sanitized();
        let mut insert_idx = len;
        while insert_idx > 0 && self.keyframes[insert_idx - 1].t > kf.t {
            self.keyframes[insert_idx] = self.keyframes[insert_idx - 1];
            insert_idx -= 1;
        }
        self.keyframes[insert_idx] = kf;
        self.keyframe_count = (len + 1) as u8;
        self
    }

    /// 以切片批量写入有界关键帧轨道（自动按 `t` 升序排序，超出 `MAX_KEYFRAMES = 6` 的尾部帧截断）。
    #[must_use]
    pub fn with_keyframes(mut self, keyframes: &[RigKeyframe]) -> Self {
        self.keyframes = [RigKeyframe::ZERO_ANCHOR; MAX_KEYFRAMES];
        self.keyframe_count = 0;
        for &kf in keyframes.iter().take(MAX_KEYFRAMES) {
            self = self.with_keyframe(kf);
        }
        self
    }

    /// 返回当前已注册的只读关键帧切片（按 `t` 升序排列，长度 `<= MAX_KEYFRAMES`）。
    #[must_use]
    pub fn keyframes(&self) -> &[RigKeyframe] {
        &self.keyframes[..self.keyframe_count as usize]
    }

    /// 判断轨迹是否为恒静止（无关键帧且零平移、零旋转、零缩放增量、零不透明度增量）。
    #[must_use]
    pub fn is_static(self) -> bool {
        self.keyframe_count == 0
            && self.translate_peak.x.abs() <= IconLayerTransform::IDENTITY_EPSILON
            && self.translate_peak.y.abs() <= IconLayerTransform::IDENTITY_EPSILON
            && self.rotation_peak_rad.abs() <= IconLayerTransform::IDENTITY_EPSILON
            && self.scale_delta_peak.x.abs() <= IconLayerTransform::IDENTITY_EPSILON
            && self.scale_delta_peak.y.abs() <= IconLayerTransform::IDENTITY_EPSILON
            && self.opacity_delta_peak.abs() <= IconLayerTransform::IDENTITY_EPSILON
    }

    /// 在归一化进度 `progress ∈ [0.0, 1.0]` 上求值动态刚体变换与动态不透明度乘子。
    ///
    /// - 静止轨迹、`progress <= 0.0` 或非法非有限浮点输入恒返回 [`RigLayerSample::IDENTITY`]；
    /// - 所有非 `Linear` 的 `OneShot` 波形与关键帧轨道在 `progress >= 1.0` 时严格归零为 [`RigLayerSample::IDENTITY`]；
    /// - `Linear` 波形（用于 `StateMorph`）在 `progress >= 1.0` 时保持终态。
    #[must_use]
    pub fn evaluate_sample(self, progress: f32) -> RigLayerSample {
        if self.is_static() || !progress.is_finite() {
            return RigLayerSample::IDENTITY;
        }
        let p = progress.clamp(0.0, 1.0);
        if p <= 0.0 {
            return RigLayerSample::IDENTITY;
        }
        let offset = self.phase_offset.clamp(0.0, 0.5);
        let local_u = if offset > 0.0 {
            if p <= offset {
                return RigLayerSample::IDENTITY;
            }
            ((p - offset) / (1.0 - offset)).clamp(0.0, 1.0)
        } else {
            p
        };

        if self.keyframe_count > 0 {
            return self.evaluate_keyframes(local_u);
        }

        let w = self.waveform.sample(local_u);
        if w.abs() <= IconLayerTransform::IDENTITY_EPSILON {
            return RigLayerSample::IDENTITY;
        }
        let transform = IconLayerTransform {
            translate: Vec2::new(self.translate_peak.x * w, self.translate_peak.y * w),
            rotation_rad: self.rotation_peak_rad * w,
            scale_xy: Vec2::new(
                1.0 + self.scale_delta_peak.x * w,
                1.0 + self.scale_delta_peak.y * w,
            ),
            pivot: self.pivot,
        };
        let opacity_mul = sanitize_opacity_mul(1.0 + self.opacity_delta_peak * w);
        RigLayerSample {
            transform: if transform.is_identity() {
                IconLayerTransform::IDENTITY
            } else {
                transform
            },
            opacity_mul,
        }
    }

    /// 在归一化进度 `progress ∈ [0.0, 1.0]` 上求值动态刚体变换。
    #[must_use]
    pub fn evaluate(self, progress: f32) -> IconLayerTransform {
        self.evaluate_sample(progress).transform
    }

    /// 在有界关键帧轨道上按段间 `EasingToken` 确定性插值求值。
    fn evaluate_keyframes(self, local_u: f32) -> RigLayerSample {
        let is_state_morph = matches!(self.waveform, RigWaveform::Linear);
        if local_u <= 0.0 || (!is_state_morph && local_u >= 1.0) {
            return RigLayerSample::IDENTITY;
        }
        let frames = self.keyframes();
        if frames.is_empty() {
            return RigLayerSample::IDENTITY;
        }

        let start_anchor = RigKeyframe {
            t: 0.0,
            easing: EasingToken::FastOutSlowIn,
            ..RigKeyframe::ZERO_ANCHOR
        };
        let end_anchor = RigKeyframe {
            t: 1.0,
            easing: EasingToken::Linear,
            ..RigKeyframe::ZERO_ANCHOR
        };

        let first = frames[0];
        let last = frames[frames.len() - 1];

        let (a, b) = if local_u < first.t {
            (start_anchor, first)
        } else if local_u >= last.t {
            if is_state_morph {
                (last, last)
            } else {
                (last, end_anchor)
            }
        } else {
            let mut seg = (first, last);
            for pair in frames.windows(2) {
                if local_u >= pair[0].t && local_u <= pair[1].t {
                    seg = (pair[0], pair[1]);
                    break;
                }
            }
            seg
        };

        let span = b.t - a.t;
        let eased = if span <= 1e-6 {
            1.0
        } else {
            let seg_t = ((local_u - a.t) / span).clamp(0.0, 1.0);
            a.easing.sample(seg_t)
        };

        let lerp = |from: f32, to: f32| from + (to - from) * eased;
        let transform = IconLayerTransform {
            translate: Vec2::new(
                lerp(a.translate.x, b.translate.x),
                lerp(a.translate.y, b.translate.y),
            ),
            rotation_rad: lerp(a.rotation_rad, b.rotation_rad),
            scale_xy: Vec2::new(
                lerp(a.scale_xy.x, b.scale_xy.x),
                lerp(a.scale_xy.y, b.scale_xy.y),
            ),
            pivot: self.pivot,
        };
        let opacity_mul = sanitize_opacity_mul(lerp(a.opacity_mul, b.opacity_mul));
        RigLayerSample {
            transform: if transform.is_identity() {
                IconLayerTransform::IDENTITY
            } else {
                transform
            },
            opacity_mul,
        }
    }
}

impl Default for RigLayerMotion {
    fn default() -> Self {
        Self::STATIC
    }
}

/// Tier B 内置静态子层的 `20×20` 归一化视口路径描述符（零堆分配、`Copy`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigLayerPathSpec {
    /// `20×20` 归一化视口下的 SVG path `d` 字符串。
    pub data: &'static str,
    /// 描边宽度（当 `is_filled == false` 时生效，默认 `1.5`）。
    pub stroke_width: f32,
    /// 是否采用实心填充（`false` 为圆头圆角描边）。
    pub is_filled: bool,
}

impl RigLayerPathSpec {
    /// 构造标准 `1.5px` 描边子层路径。
    #[must_use]
    pub const fn stroke(data: &'static str) -> Self {
        Self {
            data,
            stroke_width: FLUENT_STROKE_WIDTH,
            is_filled: false,
        }
    }

    /// 构造实心填充子层路径。
    #[must_use]
    pub const fn filled(data: &'static str) -> Self {
        Self {
            data,
            stroke_width: 0.0,
            is_filled: true,
        }
    }

    /// 转换为共享 `RIG_VIEW_BOX_20` 的 `PathIconSource`（零拷贝借用静态路径字符串）。
    #[must_use]
    pub const fn to_path_source(self) -> PathIconSource {
        let paint = if self.is_filled {
            PathPaint::Fill {
                fill_rule: FillRule::NonZero,
            }
        } else {
            PathPaint::Stroke {
                width: self.stroke_width,
                cap: LineCap::Round,
                join: LineJoin::Round,
            }
        };
        PathIconSource::new(self.data, RIG_VIEW_BOX_20).with_paint(paint)
    }
}

/// Tier B 内置静态拆层中的单个子部件描述（零堆分配、`Copy`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigLayerSpec {
    /// 子部件语义名称（如 `"down_arrow"`、`"bell_body"`、`"lid"`）。
    pub name: &'static str,
    /// 共享 `20×20` 归一化视口的静态路径常量。
    pub path: RigLayerPathSpec,
    /// 子层默认语义着色角色。
    pub color: IconLayerColor,
    /// 受限声明式刚体运动轨迹。
    pub motion: RigLayerMotion,
}

/// Tier B 内置静态多部件刚体 Rig 规范（零堆分配、`Copy`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayeredRigSpec {
    /// Rig 规范唯一标识。
    pub id: &'static str,
    /// 统一归一化视口（恒为 `20×20`）。
    pub view_box: Rect,
    /// 按绘制顺序排列的静态子部件切片。
    pub layers: &'static [RigLayerSpec],
}

impl LayeredRigSpec {
    /// 在指定归一化进度 `progress ∈ [0.0, 1.0]` 上求值为 `LayeredIconSource`。
    ///
    /// 严格遵循静/动分离：各子层静态光栅基线恒保持 `offset = Vec2::ZERO`、`scale = 1.0`，
    /// 仅更新动态刚体字段 `transform`，保障运动期零重光栅化。
    #[must_use]
    pub fn to_layered_source(&self, progress: f32) -> LayeredIconSource {
        let layers = self
            .layers
            .iter()
            .map(|spec| {
                let sample = spec.motion.evaluate_sample(progress);
                IconLayer::new(
                    IconLayerSource::Path(spec.path.to_path_source()),
                    spec.color,
                )
                .with_opacity(sample.opacity_mul)
                .with_transform(sample.transform)
            })
            .collect();
        LayeredIconSource::new(layers)
    }

    /// 构造静止基线态 `LayeredIconSource`（全部子层 `transform == IconLayerTransform::IDENTITY`）。
    #[must_use]
    pub fn to_static_layered_source(&self) -> LayeredIconSource {
        self.to_layered_source(0.0)
    }
}

/// 受限声明式自定义 Rig 的单个子层定义（仅静态源 + 静态布局 + 有界刚体轨迹）。
#[derive(Clone, Debug, PartialEq)]
pub struct CustomIconRigLayer {
    /// 静态图层源。
    pub source: IconLayerSource,
    /// 图层语义色彩角色。
    pub color: IconLayerColor,
    /// 图层独立不透明度（`0.0..=1.0`）。
    pub opacity: f32,
    /// 静态光栅布局基线偏移（运动期绝不改写）。
    pub offset: Vec2,
    /// 静态光栅布局基线缩放（运动期绝不改写）。
    pub scale: f32,
    /// 受限声明式刚体运动轨迹。
    pub motion: RigLayerMotion,
}

impl CustomIconRigLayer {
    /// 构造默认不透明、静止布局基线与指定刚体轨迹的自定义子层。
    #[must_use]
    pub const fn new(
        source: IconLayerSource,
        color: IconLayerColor,
        motion: RigLayerMotion,
    ) -> Self {
        Self {
            source,
            color,
            opacity: 1.0,
            offset: Vec2::ZERO,
            scale: 1.0,
            motion,
        }
    }

    /// 从任意 [`IconLayerSource`] 构造默认前景色与静止轨迹的自定义子层（便于链式 Builder）。
    #[must_use]
    pub const fn from_source(source: IconLayerSource) -> Self {
        Self::new(source, IconLayerColor::Foreground, RigLayerMotion::STATIC)
    }

    /// 从 [`PathIconSource`] 构造默认前景色与静止轨迹的自定义子层（便于链式 Builder）。
    #[must_use]
    pub const fn from_path(path: PathIconSource) -> Self {
        Self::from_source(IconLayerSource::Path(path))
    }

    /// 设置子层语义色彩角色。
    #[must_use]
    pub const fn with_color(mut self, color: IconLayerColor) -> Self {
        self.color = color;
        self
    }

    /// 设置子层基础不透明度（钳制至 `0.0..=1.0`，非有限值回退 `1.0`）。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = sanitize_opacity_mul(opacity);
        self
    }

    /// 设置子层静态光栅布局基线偏移。
    #[must_use]
    pub const fn with_offset(mut self, offset: Vec2) -> Self {
        self.offset = offset;
        self
    }

    /// 设置子层静态光栅布局基线缩放。
    #[must_use]
    pub const fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// 设置子层动态刚体与不透明度轨迹。
    #[must_use]
    pub const fn with_motion(mut self, motion: RigLayerMotion) -> Self {
        self.motion = motion;
        self
    }
}

/// 面向 Facade 开放的受限声明式自定义多图层刚体 Rig（Spec #1918 / #1962）。
///
/// 仅支持有限静态图层列表（上限 `MAX_LAYERS = 8`）与有界刚体/关键帧轨迹参数，
/// 不包含任何函数指针、闭包回调或无界循环构造入口；运行时仍受槽位档位与策略硬钳制。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomIconRig {
    layers: Vec<CustomIconRigLayer>,
}

impl CustomIconRig {
    /// 自定义 Rig 允许的最大图层数量（硬上限，防无界图元膨胀）。
    pub const MAX_LAYERS: usize = 8;

    /// 构造受限声明式自定义 Rig（超出 `MAX_LAYERS` 的尾部图层自动截断）。
    #[must_use]
    pub fn new(mut layers: Vec<CustomIconRigLayer>) -> Self {
        layers.truncate(Self::MAX_LAYERS);
        Self { layers }
    }

    /// 构造空的自定义 Rig 起点，供链式 Builder 逐层追加。
    #[must_use]
    pub fn builder() -> Self {
        Self { layers: Vec::new() }
    }

    /// 链式追加单个自定义子层（达到 `MAX_LAYERS = 8` 后静默截断）。
    #[must_use]
    pub fn with_layer(mut self, layer: CustomIconRigLayer) -> Self {
        if self.layers.len() < Self::MAX_LAYERS {
            self.layers.push(layer);
        }
        self
    }

    /// 链式批量追加多个自定义子层（总层数严格封顶 `MAX_LAYERS = 8`）。
    #[must_use]
    pub fn with_layers(mut self, layers: impl IntoIterator<Item = CustomIconRigLayer>) -> Self {
        for layer in layers {
            if self.layers.len() >= Self::MAX_LAYERS {
                break;
            }
            self.layers.push(layer);
        }
        self
    }

    /// 返回只读子层切片。
    #[must_use]
    pub fn layers(&self) -> &[CustomIconRigLayer] {
        &self.layers
    }

    /// 在归一化进度 `progress ∈ [0.0, 1.0]` 上纯声明式求值为 `LayeredIconSource`。
    ///
    /// 严格保持静态光栅布局基线（`offset`/`scale`）不变，仅写入动态 `transform` 与乘算后的 `opacity`。
    #[must_use]
    pub fn evaluate(&self, progress: f32) -> LayeredIconSource {
        let layers = self
            .layers
            .iter()
            .map(|layer| {
                let sample = layer.motion.evaluate_sample(progress);
                let eff_opacity = sanitize_opacity_mul(layer.opacity) * sample.opacity_mul;
                IconLayer::new(layer.source.clone(), layer.color)
                    .with_opacity(eff_opacity)
                    .with_offset(layer.offset)
                    .with_scale(layer.scale)
                    .with_transform(sample.transform)
            })
            .collect();
        LayeredIconSource::new(layers)
    }
}

/// `FluentIcon` 编译期静态专属动效描述符（零堆分配、`Copy`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum IconMotionRig {
    /// Tier B：多部件刚体拆层（共享 20×20 视口静态路径，运动期零重光栅化）。
    Layered(&'static LayeredRigSpec),
    /// Tier C：解析矢量路径形变（恒定图元数，直通 CPU Tier 2 DirectPatch）。
    Analytic(AnimatedIconPreset),
}

// ── 首批 5 个 Tier B 核心专属 Rig 静态定义（共享 20×20 视口，静止态与原生 FluentIcon 100% 对齐） ──

/// 1a. `FluentIcon::Sort`：左右双箭头反相错动（原型 #1915 实证参数）。
pub const RIG_SORT: LayeredRigSpec = LayeredRigSpec {
    id: "sort",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "down_arrow",
            path: RigLayerPathSpec::stroke("M6.5 4V16M4 13.5L6.5 16L9 13.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, 0.1125))
                .with_pivot(Vec2::new(0.325, 0.5)),
        },
        RigLayerSpec {
            name: "up_arrow",
            path: RigLayerPathSpec::stroke("M13.5 16V4M11 6.5L13.5 4L16 6.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.1125))
                .with_pivot(Vec2::new(0.675, 0.5))
                .with_phase_offset(0.12),
        },
    ],
};

/// 1b. `FluentIcon::SortAsc`：升序箭头轻抬 + 右侧分级条静止弱化。
pub const RIG_SORT_ASC: LayeredRigSpec = LayeredRigSpec {
    id: "sort_asc",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "up_arrow",
            path: RigLayerPathSpec::stroke("M6.5 16V4M4 6.5L6.5 4L9 6.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.1125))
                .with_pivot(Vec2::new(0.325, 0.5)),
        },
        RigLayerSpec {
            name: "bars",
            path: RigLayerPathSpec::stroke("M11.5 7H16.5M11.5 10.5H15M11.5 14H13.5"),
            color: IconLayerColor::Secondary,
            motion: RigLayerMotion::STATIC,
        },
    ],
};

/// 1c. `FluentIcon::SortDesc`：降序箭头轻探 + 右侧分级条静止弱化。
pub const RIG_SORT_DESC: LayeredRigSpec = LayeredRigSpec {
    id: "sort_desc",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "down_arrow",
            path: RigLayerPathSpec::stroke("M6.5 4V16M4 13.5L6.5 16L9 13.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, 0.1125))
                .with_pivot(Vec2::new(0.325, 0.5)),
        },
        RigLayerSpec {
            name: "bars",
            path: RigLayerPathSpec::stroke("M11.5 7H16.5M11.5 10.5H15M11.5 14H13.5"),
            color: IconLayerColor::Secondary,
            motion: RigLayerMotion::STATIC,
        },
    ],
};

/// 2. `FluentIcon::Bell`：钟身绕顶部枢轴 `(0.5, 0.15)` 轻摆 `±12°` + 底部铃舌滞后摆动 `±18°`。
pub const RIG_BELL: LayeredRigSpec = LayeredRigSpec {
    id: "bell",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "bell_body",
            path: RigLayerPathSpec::stroke(
                "M10 3.5A4.5 4.5 0 0 0 5.5 8V11.5L4 13.8H16L14.5 11.5V8A4.5 4.5 0 0 0 10 3.5Z",
            ),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_rad(deg_to_rad(12.0))
                .with_pivot(Vec2::new(0.5, 0.15))
                .with_waveform(RigWaveform::DampedSwing),
        },
        RigLayerSpec {
            name: "clapper",
            path: RigLayerPathSpec::stroke("M8.5 16A1.7 1.7 0 0 0 11.5 16"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_rad(deg_to_rad(18.0))
                .with_pivot(Vec2::new(0.5, 0.15))
                .with_phase_offset(0.14)
                .with_waveform(RigWaveform::DampedSwing),
        },
    ],
};

/// 3. `FluentIcon::Delete` / `FluentIcon::Trash`：桶盖绕右上枢轴 `(0.78, 0.25)` 微掀 `14°` 上提 + 桶身静止。
pub const RIG_DELETE: LayeredRigSpec = LayeredRigSpec {
    id: "delete",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "lid",
            path: RigLayerPathSpec::stroke(
                "M4 5.5H16M7.5 5.5V4A1 1 0 0 1 8.5 3H11.5A1 1 0 0 1 12.5 4V5.5",
            ),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.05))
                .with_rotation_rad(deg_to_rad(14.0))
                .with_pivot(Vec2::new(0.78, 0.25)),
        },
        RigLayerSpec {
            name: "can_body",
            path: RigLayerPathSpec::stroke(
                "M5.5 5.5L6.2 15.5A1.2 1.2 0 0 0 7.4 16.7H12.6A1.2 1.2 0 0 0 13.8 15.5L14.5 5.5M8.5 8.8V13.8M11.5 8.8V13.8",
            ),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
    ],
};

/// 4. `FluentIcon::Search`：镜圈与手柄绕镜心枢轴 `(0.44, 0.44)` 微倾 `10°` 并右下轻探。
pub const RIG_SEARCH: LayeredRigSpec = LayeredRigSpec {
    id: "search",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "lens",
            path: RigLayerPathSpec::stroke("M9 3.5A5.5 5.5 0 1 0 9.01 3.5Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.06, 0.06))
                .with_rotation_rad(deg_to_rad(10.0))
                .with_pivot(Vec2::new(0.44, 0.44)),
        },
        RigLayerSpec {
            name: "handle",
            path: RigLayerPathSpec::stroke("M13.2 13.2L17 17"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.06, 0.06))
                .with_rotation_rad(deg_to_rad(10.0))
                .with_pivot(Vec2::new(0.44, 0.44)),
        },
    ],
};

/// 5. `FluentIcon::Settings`：齿轮外圈绕中心 `(0.5, 0.5)` 轻旋 `25°` 往返 + 中心轴孔静止。
pub const RIG_SETTINGS: LayeredRigSpec = LayeredRigSpec {
    id: "settings",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "gear_wheel",
            path: RigLayerPathSpec::stroke(
                "M8.6 2.5H11.4L12 4.7C12.6 4.9 13.2 5.2 13.7 5.6L15.8 4.8L17.2 7.2L15.6 8.8C15.7 9.6 15.7 10.4 15.6 11.2L17.2 12.8L15.8 15.2L13.7 14.4C13.2 14.8 12.6 15.1 12 15.3L11.4 17.5H8.6L8 15.3C7.4 15.1 6.8 14.8 6.3 14.4L4.2 15.2L2.8 12.8L4.4 11.2C4.3 10.4 4.3 9.6 4.4 8.8L2.8 7.2L4.2 4.8L6.3 5.6C6.8 5.2 7.4 4.9 8 4.7L8.6 2.5Z",
            ),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC.with_rotation_rad(deg_to_rad(25.0)),
        },
        RigLayerSpec {
            name: "center_hub",
            path: RigLayerPathSpec::stroke("M10 7.4A2.6 2.6 0 1 0 10 12.6A2.6 2.6 0 1 0 10 7.4Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
    ],
};

impl FluentIcon {
    /// 编译期零堆分配静态查询当前图标是否注册了专属 M3/Tier B/Tier C 动效 Rig。
    ///
    /// - 返回 `Some(IconMotionRig::Layered(..))`：命中 5 个 Tier B 多部件刚体拆层 Rig；
    /// - 返回 `Some(IconMotionRig::Analytic(..))`：命中 3 个 Tier C 核心 Rig 或既有解析预设；
    /// - 返回 `None`：在允许动效的槽位中平滑降级为 Tier A 整体仿射微动效。
    #[must_use]
    pub const fn motion_rig(self) -> Option<IconMotionRig> {
        match self {
            // ── Tier B（5 个核心多部件刚体拆层）──
            Self::Sort => Some(IconMotionRig::Layered(&RIG_SORT)),
            Self::SortAsc => Some(IconMotionRig::Layered(&RIG_SORT_ASC)),
            Self::SortDesc => Some(IconMotionRig::Layered(&RIG_SORT_DESC)),
            Self::Bell => Some(IconMotionRig::Layered(&RIG_BELL)),
            Self::Delete | Self::Trash => Some(IconMotionRig::Layered(&RIG_DELETE)),
            Self::Search => Some(IconMotionRig::Layered(&RIG_SEARCH)),
            Self::Settings => Some(IconMotionRig::Layered(&RIG_SETTINGS)),

            // ── Tier C（3 个核心解析形变 + 既有预设收编）──
            Self::Eye => Some(IconMotionRig::Analytic(AnimatedIconPreset::EyeBlink {
                slash_progress: 0.0,
            })),
            Self::EyeOff => Some(IconMotionRig::Analytic(AnimatedIconPreset::EyeBlink {
                slash_progress: 1.0,
            })),
            Self::Copy | Self::Check => {
                Some(IconMotionRig::Analytic(AnimatedIconPreset::CheckmarkDraw))
            }
            Self::Star | Self::StarFilled => {
                Some(IconMotionRig::Analytic(AnimatedIconPreset::StarPop))
            }
            Self::Heart => Some(IconMotionRig::Analytic(AnimatedIconPreset::HeartBeat)),
            Self::Menu => Some(IconMotionRig::Analytic(AnimatedIconPreset::MenuToBack)),
            Self::Refresh | Self::RotateCw => {
                Some(IconMotionRig::Analytic(AnimatedIconPreset::RefreshSpin))
            }
            Self::Sync => Some(IconMotionRig::Analytic(AnimatedIconPreset::SyncSpin)),
            Self::Pulse => Some(IconMotionRig::Analytic(AnimatedIconPreset::Pulse)),

            // ── 其余图标返回 None，自动平滑降级 Tier A ──
            _ => None,
        }
    }
}

impl DuotonePreset {
    /// 编译期零堆分配静态查询当前双色预设是否绑定专属 Tier B/C 动效 Rig。
    ///
    /// - 命中 Tier B 刚体拆层时，控制器将在保留 `ICON_PRIMARY` / `ICON_ACCENT` 双色着色的前提下求值；
    /// - 返回 `None` 时自动走 Tier A 整体仿射微动效，完整保留双色预设原貌。
    #[must_use]
    pub const fn motion_rig(self) -> Option<IconMotionRig> {
        match self {
            Self::Sort => Some(IconMotionRig::Layered(&RIG_SORT)),
            Self::Delete | Self::EmptyTrash => Some(IconMotionRig::Layered(&RIG_DELETE)),
            Self::Search | Self::Loupe => Some(IconMotionRig::Layered(&RIG_SEARCH)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;

    use unbound_math::Vec2;

    use crate::fluent::FluentIcon;
    use crate::raster::rasterize_path_r8;
    use crate::rig::{
        CustomIconRig, CustomIconRigLayer, IconMotionRig, RIG_BELL, RIG_DELETE, RIG_SEARCH,
        RIG_SETTINGS, RIG_SORT, RIG_SORT_ASC, RIG_SORT_DESC, RIG_VIEW_BOX_20, RigLayerMotion,
        RigWaveform,
    };
    use crate::types::{
        AnimatedIconPreset, AnimatedIconSource, IconLayer, IconLayerColor, IconLayerSource,
        IconLayerTransform, IconVariant, PathIconSource,
    };

    #[test]
    fn icon_layer_transform_identity_tolerance_and_static_separation() {
        assert!(IconLayerTransform::IDENTITY.is_identity());
        assert!(IconLayerTransform::default().is_identity());

        // 容差边界内仍视为恒等，且 pivot 不影响恒等判定
        let within_eps = IconLayerTransform {
            translate: Vec2::new(5e-5, -5e-5),
            rotation_rad: 5e-5,
            scale_xy: Vec2::new(1.0 + 5e-5, 1.0 - 5e-5),
            pivot: Vec2::new(0.78, 0.25),
        };
        assert!(within_eps.is_identity());

        // 任一维度超过容差即非恒等
        assert!(!IconLayerTransform::translation(Vec2::new(0.01, 0.0)).is_identity());
        assert!(!IconLayerTransform::rotation(0.01, Vec2::new(0.5, 0.5)).is_identity());
        assert!(
            !IconLayerTransform::scale(Vec2::new(1.02, 1.0), Vec2::new(0.5, 0.5)).is_identity()
        );

        // 非有限浮点值严禁误判为恒等
        let nan_tf = IconLayerTransform {
            translate: Vec2::new(f32::NAN, 0.0),
            ..IconLayerTransform::IDENTITY
        };
        assert!(!nan_tf.is_identity());
        let inf_tf = IconLayerTransform {
            rotation_rad: f32::INFINITY,
            ..IconLayerTransform::IDENTITY
        };
        assert!(!inf_tf.is_identity());

        // 静/动分离：修改 transform 绝不影响静态 offset/scale
        let dynamic_tf = IconLayerTransform::rotation(0.25, Vec2::new(0.5, 0.15));
        let layer = IconLayer::new(
            IconLayerSource::Fluent {
                icon: FluentIcon::Bell,
                variant: IconVariant::Regular,
            },
            IconLayerColor::Foreground,
        )
        .with_offset(Vec2::new(0.1, -0.05))
        .with_scale(0.9)
        .with_transform(dynamic_tf);

        assert_eq!(layer.offset, Vec2::new(0.1, -0.05));
        assert_eq!(layer.scale, 0.9);
        assert_eq!(layer.transform, dynamic_tf);
    }

    #[test]
    fn fluent_icon_remains_compact_copy_and_const_motion_rig_lookup() {
        // FluentIcon 保持轻量 Copy 零体积膨胀（<= 2 字节）
        assert!(size_of::<FluentIcon>() <= 2);

        // 验证 motion_rig 可在编译期 const 上下文中零堆分配求值
        const SORT_RIG: Option<IconMotionRig> = FluentIcon::Sort.motion_rig();
        const EYE_RIG: Option<IconMotionRig> = FluentIcon::Eye.motion_rig();
        const EYE_OFF_RIG: Option<IconMotionRig> = FluentIcon::EyeOff.motion_rig();
        const HOME_RIG: Option<IconMotionRig> = FluentIcon::Home.motion_rig();

        assert_eq!(SORT_RIG, Some(IconMotionRig::Layered(&RIG_SORT)));
        assert_eq!(
            EYE_RIG,
            Some(IconMotionRig::Analytic(AnimatedIconPreset::EyeBlink {
                slash_progress: 0.0,
            }))
        );
        assert_eq!(
            EYE_OFF_RIG,
            Some(IconMotionRig::Analytic(AnimatedIconPreset::EyeBlink {
                slash_progress: 1.0,
            }))
        );
        assert_eq!(HOME_RIG, None);

        // 核对全部首批 8 个核心专属 Rig 与既有预设收编
        assert_eq!(
            FluentIcon::SortAsc.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_SORT_ASC))
        );
        assert_eq!(
            FluentIcon::SortDesc.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_SORT_DESC))
        );
        assert_eq!(
            FluentIcon::Bell.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_BELL))
        );
        assert_eq!(
            FluentIcon::Delete.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_DELETE))
        );
        assert_eq!(
            FluentIcon::Trash.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_DELETE))
        );
        assert_eq!(
            FluentIcon::Search.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_SEARCH))
        );
        assert_eq!(
            FluentIcon::Settings.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_SETTINGS))
        );
        assert_eq!(
            FluentIcon::Copy.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::CheckmarkDraw))
        );
        assert_eq!(
            FluentIcon::Check.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::CheckmarkDraw))
        );
        assert_eq!(
            FluentIcon::Star.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::StarPop))
        );
        assert_eq!(
            FluentIcon::StarFilled.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::StarPop))
        );
        assert_eq!(
            FluentIcon::Heart.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::HeartBeat))
        );
        assert_eq!(
            FluentIcon::Menu.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::MenuToBack))
        );
        assert_eq!(
            FluentIcon::Refresh.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::RefreshSpin))
        );
        assert_eq!(
            FluentIcon::Sync.motion_rig(),
            Some(IconMotionRig::Analytic(AnimatedIconPreset::SyncSpin))
        );

        // 未注册 Rig 的图标平滑降级 Tier A（返回 None）
        for non_rig in [
            FluentIcon::Home,
            FluentIcon::Folder,
            FluentIcon::Info,
            FluentIcon::Warning,
            FluentIcon::Error,
            FluentIcon::Save,
        ] {
            assert_eq!(non_rig.motion_rig(), None);
        }
    }

    #[test]
    fn tier_b_rigs_share_20x20_viewport_align_with_native_fluent_and_rasterize() {
        let cases = [
            (FluentIcon::Sort, &RIG_SORT),
            (FluentIcon::SortAsc, &RIG_SORT_ASC),
            (FluentIcon::SortDesc, &RIG_SORT_DESC),
            (FluentIcon::Bell, &RIG_BELL),
            (FluentIcon::Delete, &RIG_DELETE),
            (FluentIcon::Search, &RIG_SEARCH),
            (FluentIcon::Settings, &RIG_SETTINGS),
        ];

        for (icon, spec) in cases {
            assert_eq!(spec.view_box, RIG_VIEW_BOX_20);
            assert!(
                spec.layers.len() >= 2,
                "Tier B rig {} must have at least 2 layers",
                spec.id
            );

            // 拼接全部子层路径，验证静止态与原生 FluentIcon 光学路径 100% 逐字符对齐
            let combined: String = spec.layers.iter().map(|layer| layer.path.data).collect();
            assert_eq!(
                combined,
                icon.spec().regular_d,
                "Tier B rig {} static geometry must match native FluentIcon::{:?}",
                spec.id,
                icon
            );

            // 静止基线态与收敛末帧均严格回归恒等变换且静态布局基线恒不变
            for boundary_p in [0.0_f32, 1.0_f32] {
                let layered = spec.to_layered_source(boundary_p);
                assert_eq!(layered.layers.len(), spec.layers.len());
                for layer in &layered.layers {
                    assert_eq!(layer.offset, Vec2::ZERO);
                    assert_eq!(layer.scale, 1.0);
                    assert!(
                        layer.transform.is_identity(),
                        "rig {} must converge to identity at progress={boundary_p}",
                        spec.id
                    );
                }
            }

            // 运动中至少存在一个非恒等动态层，且静态 offset/scale 严禁被修改
            let mid = spec.to_layered_source(0.35);
            assert!(
                mid.layers
                    .iter()
                    .any(|layer| !layer.transform.is_identity()),
                "rig {} must animate at mid progress",
                spec.id
            );
            for layer in &mid.layers {
                assert_eq!(layer.offset, Vec2::ZERO);
                assert_eq!(layer.scale, 1.0);
            }

            // 每个子部件均能在 16px 与 20px 下通过 R8 光栅化产出非空像素掩码
            for layer_spec in spec.layers {
                let path = layer_spec.path.to_path_source();
                assert_eq!(path.view_box, RIG_VIEW_BOX_20);
                for dim in [16_u32, 20_u32] {
                    let mask = rasterize_path_r8(&path, dim, dim);
                    assert!(
                        mask.as_ref().is_some_and(|buf| buf.iter().any(|&a| a > 0)),
                        "rig {} layer {} failed to produce non-empty mask at {dim}px",
                        spec.id,
                        layer_spec.name
                    );
                }
            }
        }
    }

    #[test]
    fn animated_icon_preset_tier_c_reduced_motion_and_continuity() {
        let eye = AnimatedIconPreset::EyeBlink {
            slash_progress: 0.75,
        };
        assert!(!eye.is_continuous());
        assert!(!AnimatedIconPreset::StarPop.is_continuous());
        assert!(!AnimatedIconPreset::HeartBeat.is_continuous());

        // reduced_motion 下一次性悬停/眨眼/轻弹 100% 静默归零
        assert_eq!(
            AnimatedIconSource::new(eye, 0.6).effective_progress(true),
            0.0
        );
        assert_eq!(
            AnimatedIconSource::new(AnimatedIconPreset::StarPop, 0.8).effective_progress(true),
            0.0
        );
        assert_eq!(
            AnimatedIconSource::new(AnimatedIconPreset::HeartBeat, 0.8).effective_progress(true),
            0.0
        );

        // EyeBlink 的状态斜杠通道在 reduced_motion 下瞬切至终态 0.0 / 1.0
        assert_eq!(
            AnimatedIconPreset::EyeBlink {
                slash_progress: 0.75
            }
            .effective_slash_progress(true),
            Some(1.0)
        );
        assert_eq!(
            AnimatedIconPreset::EyeBlink {
                slash_progress: 0.25
            }
            .effective_slash_progress(true),
            Some(0.0)
        );
        assert_eq!(
            AnimatedIconPreset::EyeBlink {
                slash_progress: 0.4
            }
            .effective_slash_progress(false),
            Some(0.4)
        );
    }

    #[test]
    fn custom_icon_rig_enforces_bounded_layers_and_static_dynamic_separation() {
        // 超过 MAX_LAYERS 时自动截断，防止无界膨胀
        let raw_layers: Vec<CustomIconRigLayer> = (0..12)
            .map(|idx| {
                let path = PathIconSource::new("M4 10H16", RIG_VIEW_BOX_20).with_stroke(1.5);
                let motion = if idx % 2 == 0 {
                    RigLayerMotion::STATIC.with_translate(Vec2::new(0.0, -0.08))
                } else {
                    RigLayerMotion::STATIC
                };
                CustomIconRigLayer::new(
                    IconLayerSource::Path(path),
                    IconLayerColor::Foreground,
                    motion,
                )
                .with_offset(Vec2::new(0.05, 0.0))
                .with_scale(0.95)
            })
            .collect();

        let rig = CustomIconRig::new(raw_layers);
        assert_eq!(rig.layers().len(), CustomIconRig::MAX_LAYERS);

        // 求值期间保持静态 offset/scale 严格不变，仅动态层更新 transform
        let mid = rig.evaluate(0.5);
        assert_eq!(mid.layers.len(), CustomIconRig::MAX_LAYERS);
        for (idx, layer) in mid.layers.iter().enumerate() {
            assert_eq!(layer.offset, Vec2::new(0.05, 0.0));
            assert_eq!(layer.scale, 0.95);
            if idx % 2 == 0 {
                assert!(!layer.transform.is_identity());
            } else {
                assert!(layer.transform.is_identity());
            }
        }

        // 收敛态归零
        let end = rig.evaluate(1.0);
        for layer in &end.layers {
            assert!(layer.transform.is_identity());
        }
    }

    #[test]
    fn all_eight_waveforms_are_bounded_deterministic_and_zero_at_oneshot_endpoints() {
        use crate::rig::RigWaveform;

        assert_eq!(RigWaveform::ALL.len(), 8);
        for wf in RigWaveform::ALL {
            assert_eq!(wf.sample(f32::NAN), 0.0);
            assert_eq!(wf.sample(f32::INFINITY), 0.0);
            assert_eq!(wf.sample(0.0), 0.0);
            if wf == RigWaveform::Linear {
                assert_eq!(wf.sample(1.0), 1.0);
            } else {
                // 所有 OneShot 波形在 p=0.0 与 p=1.0 严格归零恒等
                assert_eq!(wf.sample(1.0), 0.0, "{wf:?} must return 0.0 at u=1.0");
            }
            for step in 1..20 {
                let u = step as f32 / 20.0;
                let v = wf.sample(u);
                assert!(v.is_finite(), "{wf:?} produced non-finite at u={u}");
                assert!(
                    v.abs() <= 1.25,
                    "{wf:?} exceeded safe envelope at u={u}: {v}"
                );
            }
        }

        // BackOut 在前半段产生受控过冲（> 1.0）
        assert!(RigWaveform::BackOut.sample(0.38) > 1.0);
        // Spring 存在正向首峰与负向回弹
        assert!(RigWaveform::Spring.sample(0.16) > 0.5);
        assert!(RigWaveform::Spring.sample(0.50) < -0.1);
        // SquashStretch 前 25% 负向蓄力挤压、后 75% 正向弹起
        assert!(RigWaveform::SquashStretch.sample(0.125) < -0.2);
        assert!(RigWaveform::SquashStretch.sample(0.625) > 0.9);
        // Pulse 钟形峰值 1.0 在中点
        assert!((RigWaveform::Pulse.sample(0.5) - 1.0).abs() < 1e-6);
        // FullSpin 在 (0, 1) 单调递增且末帧严格归零
        assert!(RigWaveform::FullSpin.sample(0.75) > RigWaveform::FullSpin.sample(0.25));
        assert_eq!(RigWaveform::FullSpin.sample(1.0), 0.0);
    }

    #[test]
    fn rig_keyframes_enforce_max_bound_opacity_clamp_easing_and_oneshot_identity() {
        use unbound_anim::EasingToken;

        use crate::rig::{MAX_KEYFRAMES, RigKeyframe, RigLayerSample};

        assert_eq!(MAX_KEYFRAMES, 6);

        // 乱序写入 8 帧：仅保留前 6 帧并自动按 t 升序稳定排列
        let input = [
            RigKeyframe::at(0.8)
                .with_translate(Vec2::new(0.0, -0.05))
                .with_opacity_mul(0.6)
                .with_easing(EasingToken::Decelerate),
            RigKeyframe::at(0.2)
                .with_translate(Vec2::new(0.0, -0.12))
                .with_rotation_deg(15.0)
                .with_uniform_scale(1.08)
                .with_opacity_mul(1.8) // 越界应钳制至 1.0
                .with_easing(EasingToken::FastOutSlowIn),
            RigKeyframe::at(0.5)
                .with_opacity_mul(-0.5) // 负值应钳制至 0.0
                .with_easing(EasingToken::Accelerate),
            RigKeyframe::at(0.35).with_opacity_mul(f32::NAN), // 非有限回退 1.0
            RigKeyframe::at(0.65).with_opacity_mul(0.4),
            RigKeyframe::at(0.9).with_opacity_mul(0.8),
            RigKeyframe::at(0.95).with_opacity_mul(0.2), // 第 7 帧截断
            RigKeyframe::at(0.99).with_opacity_mul(0.1), // 第 8 帧截断
        ];
        let motion = RigLayerMotion::new().with_keyframes(&input);
        assert_eq!(motion.keyframes().len(), MAX_KEYFRAMES);
        assert!(motion.keyframes().windows(2).all(|w| w[0].t <= w[1].t));
        assert_eq!(motion.keyframes()[0].opacity_mul, 1.0); // t=0.2
        assert_eq!(motion.keyframes()[1].opacity_mul, 1.0); // t=0.35 (NaN -> 1.0)
        assert_eq!(motion.keyframes()[2].opacity_mul, 0.0); // t=0.5 (-0.5 -> 0.0)

        // OneShot 关键帧在 p=0.0 与 p=1.0 严格归零恒等
        assert_eq!(motion.evaluate_sample(0.0), RigLayerSample::IDENTITY);
        assert_eq!(motion.evaluate_sample(1.0), RigLayerSample::IDENTITY);

        // 中段插值准确反映动态不透明度与变换
        let at_half = motion.evaluate_sample(0.5);
        assert!((at_half.opacity_mul - 0.0).abs() < 1e-5);
        let at_20 = motion.evaluate_sample(0.2);
        assert!((at_20.transform.translate.y - (-0.12)).abs() < 1e-5);
        assert!((at_20.transform.scale_xy.x - 1.08).abs() < 1e-5);

        // StateMorph（Linear）关键帧轨道在 p=1.0 保持末帧终态
        let morph_motion = RigLayerMotion::new()
            .with_waveform(RigWaveform::Linear)
            .with_keyframe(
                RigKeyframe::at(0.0)
                    .with_opacity_mul(1.0)
                    .with_easing(EasingToken::Linear),
            )
            .with_keyframe(
                RigKeyframe::at(1.0)
                    .with_translate(Vec2::new(0.1, 0.0))
                    .with_opacity_mul(0.25),
            );
        let morph_end = morph_motion.evaluate_sample(1.0);
        assert!((morph_end.transform.translate.x - 0.1).abs() < 1e-5);
        assert!((morph_end.opacity_mul - 0.25).abs() < 1e-5);

        // 段间 EasingToken 影响中点插值（Accelerate 与 Decelerate 在中点产出不同数值）
        let accel = RigLayerMotion::new()
            .with_keyframe(
                RigKeyframe::at(0.0)
                    .with_translate(Vec2::ZERO)
                    .with_easing(EasingToken::Accelerate),
            )
            .with_keyframe(RigKeyframe::at(0.8).with_translate(Vec2::new(0.2, 0.0)));
        let decel = RigLayerMotion::new()
            .with_keyframe(
                RigKeyframe::at(0.0)
                    .with_translate(Vec2::ZERO)
                    .with_easing(EasingToken::Decelerate),
            )
            .with_keyframe(RigKeyframe::at(0.8).with_translate(Vec2::new(0.2, 0.0)));
        assert!(decel.evaluate(0.4).translate.x > accel.evaluate(0.4).translate.x);
    }

    #[test]
    fn custom_icon_rig_builder_enforces_partial_eq_max_layers_and_opacity_mul() {
        use crate::rig::RigKeyframe;

        let path = PathIconSource::new("M4 10H16", RIG_VIEW_BOX_20).with_stroke(1.5);
        let build_sample_rig = || {
            CustomIconRig::builder()
                .with_layer(
                    CustomIconRigLayer::from_path(path.clone())
                        .with_color(IconLayerColor::Accent)
                        .with_opacity(0.8)
                        .with_motion(
                            RigLayerMotion::new()
                                .with_translate(Vec2::new(0.0, -0.06))
                                .with_opacity_delta(-0.5)
                                .with_waveform(RigWaveform::Pulse),
                        ),
                )
                .with_layer(CustomIconRigLayer::from_path(path.clone()).with_motion(
                    RigLayerMotion::new().with_keyframe(RigKeyframe::at(0.5).with_opacity_mul(0.5)),
                ))
        };

        let rig_a = build_sample_rig();
        let rig_b = build_sample_rig();
        assert_eq!(rig_a, rig_b);

        // 运动期 opacity_mul 直接乘入 IconLayer::opacity
        let mid = rig_a.evaluate(0.5);
        assert!((mid.layers[0].opacity - 0.4).abs() < 1e-5); // 0.8 * (1.0 - 0.5)
        assert!((mid.layers[1].opacity - 0.5).abs() < 1e-5); // 1.0 * 0.5

        // p=0.0 与 p=1.0 恢复基础不透明度与恒等变换
        for p in [0.0_f32, 1.0_f32] {
            let boundary = rig_a.evaluate(p);
            assert!((boundary.layers[0].opacity - 0.8).abs() < 1e-5);
            assert!((boundary.layers[1].opacity - 1.0).abs() < 1e-5);
            assert!(boundary.layers[0].transform.is_identity());
            assert!(boundary.layers[1].transform.is_identity());
        }

        // 链式 with_layer / with_layers 严格封顶 MAX_LAYERS = 8
        let mut big = CustomIconRig::builder();
        for _ in 0..12 {
            big = big.with_layer(CustomIconRigLayer::from_path(path.clone()));
        }
        assert_eq!(big.layers().len(), CustomIconRig::MAX_LAYERS);
    }

    #[test]
    fn icon_source_duotone_and_rig_preserve_first_class_identity() {
        use crate::duotone::DuotonePreset;
        use crate::types::IconSource;

        let duotone = IconSource::duotone(DuotonePreset::Delete);
        assert!(matches!(
            duotone,
            IconSource::Duotone(DuotonePreset::Delete)
        ));
        assert_eq!(IconSource::from(DuotonePreset::Delete), duotone);

        assert!(DuotonePreset::Sort.motion_rig().is_some());
        assert!(DuotonePreset::Delete.motion_rig().is_some());
        assert!(DuotonePreset::EmptyTrash.motion_rig().is_some());
        assert!(DuotonePreset::Search.motion_rig().is_some());
        assert!(DuotonePreset::Loupe.motion_rig().is_some());
        assert!(DuotonePreset::NavigationPane.motion_rig().is_none());

        let path = PathIconSource::new("M4 10H16", RIG_VIEW_BOX_20).with_stroke(1.5);
        let rig = CustomIconRig::builder().with_layer(CustomIconRigLayer::from_path(path));
        let rig_source = IconSource::rig(rig.clone());
        assert!(matches!(rig_source, IconSource::Rig(_)));
        assert_eq!(IconSource::from(rig), rig_source);
    }
}
