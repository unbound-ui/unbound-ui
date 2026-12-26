use std::f32::consts::{PI, TAU};

use unbound_anim::{
    DurationToken, EasingToken, FlipAxis, IconMotionProfile, NudgeDirection, RotationDirection,
};
use unbound_math::{Rect, Vec2};

use crate::duotone::DuotonePreset;
use crate::fluent::FluentIcon;
use crate::types::{
    AnimatedIconPreset, FillRule, IconLayer, IconLayerColor, IconLayerSource, IconLayerTransform,
    LayeredIconSource, LineCap, LineJoin, PathIconSource, PathPaint,
};

pub const RIG_VIEW_BOX_20: Rect = Rect::new(0.0, 0.0, 20.0, 20.0);

const FLUENT_STROKE_WIDTH: f32 = 1.5;

const fn deg_to_rad(deg: f32) -> f32 {
    deg * (PI / 180.0)
}

pub const MAX_KEYFRAMES: usize = 6;

#[inline]
fn sanitize_opacity_mul(opacity_mul: f32) -> f32 {
    if opacity_mul.is_finite() {
        opacity_mul.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

#[inline]
fn sanitize_time(t: f32) -> f32 {
    if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RigWaveform {
    Linear,
    #[default]
    PingPong,
    DampedSwing,
    BackOut,
    Spring,
    SquashStretch,
    Pulse,
    FullSpin,
}

impl RigWaveform {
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

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigKeyframe {
    pub t: f32,
    pub translate: Vec2,
    pub rotation_rad: f32,
    pub scale_xy: Vec2,
    pub opacity_mul: f32,
    pub easing: EasingToken,
}

impl RigKeyframe {
    pub const ZERO_ANCHOR: Self = Self {
        t: 0.0,
        translate: Vec2::ZERO,
        rotation_rad: 0.0,
        scale_xy: Vec2::ONE,
        opacity_mul: 1.0,
        easing: EasingToken::Linear,
    };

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

    #[must_use]
    pub const fn with_translate(mut self, translate: Vec2) -> Self {
        self.translate = translate;
        self
    }

    #[must_use]
    pub const fn with_rotation_rad(mut self, rotation_rad: f32) -> Self {
        self.rotation_rad = rotation_rad;
        self
    }

    #[must_use]
    pub const fn with_rotation_deg(mut self, deg: f32) -> Self {
        self.rotation_rad = deg_to_rad(deg);
        self
    }

    #[must_use]
    pub const fn with_scale(mut self, scale_xy: Vec2) -> Self {
        self.scale_xy = scale_xy;
        self
    }

    #[must_use]
    pub const fn with_uniform_scale(mut self, scale: f32) -> Self {
        self.scale_xy = Vec2::new(scale, scale);
        self
    }

    #[must_use]
    pub fn with_opacity_mul(mut self, opacity_mul: f32) -> Self {
        self.opacity_mul = sanitize_opacity_mul(opacity_mul);
        self
    }

    #[must_use]
    pub const fn with_easing(mut self, easing: EasingToken) -> Self {
        self.easing = easing;
        self
    }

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

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigLayerSample {
    pub transform: IconLayerTransform,
    pub opacity_mul: f32,
}

impl RigLayerSample {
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

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigLayerMotion {
    pub translate_peak: Vec2,
    pub rotation_peak_rad: f32,
    pub scale_delta_peak: Vec2,
    pub opacity_delta_peak: f32,
    pub pivot: Vec2,
    pub phase_offset: f32,
    pub waveform: RigWaveform,
    keyframes: [RigKeyframe; MAX_KEYFRAMES],
    keyframe_count: u8,
}

impl RigLayerMotion {
    pub const MAX_KEYFRAMES: usize = MAX_KEYFRAMES;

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

    #[must_use]
    pub const fn new() -> Self {
        Self::STATIC
    }

    #[must_use]
    pub const fn with_translate(mut self, translate_peak: Vec2) -> Self {
        self.translate_peak = translate_peak;
        self
    }

    #[must_use]
    pub const fn with_rotation_rad(mut self, rotation_peak_rad: f32) -> Self {
        self.rotation_peak_rad = rotation_peak_rad;
        self
    }

    #[must_use]
    pub const fn with_rotation_deg(mut self, deg: f32) -> Self {
        self.rotation_peak_rad = deg_to_rad(deg);
        self
    }

    #[must_use]
    pub const fn with_scale_delta(mut self, scale_delta_peak: Vec2) -> Self {
        self.scale_delta_peak = scale_delta_peak;
        self
    }

    #[must_use]
    pub const fn with_uniform_scale_delta(mut self, delta: f32) -> Self {
        self.scale_delta_peak = Vec2::new(delta, delta);
        self
    }

    #[must_use]
    pub const fn with_opacity_delta(mut self, opacity_delta_peak: f32) -> Self {
        self.opacity_delta_peak = opacity_delta_peak;
        self
    }

    #[must_use]
    pub const fn with_pivot(mut self, pivot: Vec2) -> Self {
        self.pivot = pivot;
        self
    }

    #[must_use]
    pub const fn with_phase_offset(mut self, phase_offset: f32) -> Self {
        self.phase_offset = if phase_offset.is_nan() || phase_offset < 0.0 {
            0.0
        } else if phase_offset > 0.5 {
            0.5
        } else {
            phase_offset
        };
        self
    }

    #[must_use]
    pub const fn with_waveform(mut self, waveform: RigWaveform) -> Self {
        self.waveform = waveform;
        self
    }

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

    #[must_use]
    pub fn with_keyframes(mut self, keyframes: &[RigKeyframe]) -> Self {
        self.keyframes = [RigKeyframe::ZERO_ANCHOR; MAX_KEYFRAMES];
        self.keyframe_count = 0;
        for &kf in keyframes.iter().take(MAX_KEYFRAMES) {
            self = self.with_keyframe(kf);
        }
        self
    }

    #[must_use]
    pub fn keyframes(&self) -> &[RigKeyframe] {
        &self.keyframes[..self.keyframe_count as usize]
    }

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

    #[must_use]
    pub fn evaluate_sample(self, progress: f32) -> RigLayerSample {
        if self.is_static() || !progress.is_finite() {
            return RigLayerSample::IDENTITY;
        }
        let p = progress.clamp(0.0, 1.0);
        if p <= 0.0 {
            return RigLayerSample::IDENTITY;
        }
        let offset = if self.phase_offset.is_finite() {
            self.phase_offset.clamp(0.0, 0.5)
        } else {
            0.0
        };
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
        if !w.is_finite() || w.abs() <= IconLayerTransform::IDENTITY_EPSILON {
            return RigLayerSample::IDENTITY;
        }
        let finite_or = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        let transform = IconLayerTransform {
            translate: Vec2::new(
                finite_or(self.translate_peak.x * w, 0.0),
                finite_or(self.translate_peak.y * w, 0.0),
            ),
            rotation_rad: finite_or(self.rotation_peak_rad * w, 0.0),
            scale_xy: Vec2::new(
                finite_or(1.0 + self.scale_delta_peak.x * w, 1.0),
                finite_or(1.0 + self.scale_delta_peak.y * w, 1.0),
            ),
            pivot: Vec2::new(finite_or(self.pivot.x, 0.5), finite_or(self.pivot.y, 0.5)),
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

    #[must_use]
    pub fn evaluate(self, progress: f32) -> IconLayerTransform {
        self.evaluate_sample(progress).transform
    }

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

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigLayerPathSpec {
    pub data: &'static str,
    pub stroke_width: f32,
    pub is_filled: bool,
}

impl RigLayerPathSpec {
    #[must_use]
    pub const fn stroke(data: &'static str) -> Self {
        Self {
            data,
            stroke_width: FLUENT_STROKE_WIDTH,
            is_filled: false,
        }
    }

    #[must_use]
    pub const fn filled(data: &'static str) -> Self {
        Self {
            data,
            stroke_width: 0.0,
            is_filled: true,
        }
    }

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

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigLayerSpec {
    pub name: &'static str,
    pub path: RigLayerPathSpec,
    pub color: IconLayerColor,
    pub motion: RigLayerMotion,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayeredRigSpec {
    pub id: &'static str,
    pub view_box: Rect,
    pub layers: &'static [RigLayerSpec],
}

impl LayeredRigSpec {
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

    #[must_use]
    pub fn to_static_layered_source(&self) -> LayeredIconSource {
        self.to_layered_source(0.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomIconRigLayer {
    pub source: IconLayerSource,
    pub color: IconLayerColor,
    pub opacity: f32,
    pub offset: Vec2,
    pub scale: f32,
    pub motion: RigLayerMotion,
}

impl CustomIconRigLayer {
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

    #[must_use]
    pub const fn from_source(source: IconLayerSource) -> Self {
        Self::new(source, IconLayerColor::Foreground, RigLayerMotion::STATIC)
    }

    #[must_use]
    pub const fn from_path(path: PathIconSource) -> Self {
        Self::from_source(IconLayerSource::Path(path))
    }

    #[must_use]
    pub const fn with_color(mut self, color: IconLayerColor) -> Self {
        self.color = color;
        self
    }

    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = sanitize_opacity_mul(opacity);
        self
    }

    #[must_use]
    pub const fn with_offset(mut self, offset: Vec2) -> Self {
        self.offset = offset;
        self
    }

    #[must_use]
    pub const fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    #[must_use]
    pub const fn with_motion(mut self, motion: RigLayerMotion) -> Self {
        self.motion = motion;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomIconRig {
    layers: Vec<CustomIconRigLayer>,
    preferred_duration: Option<DurationToken>,
}

impl CustomIconRig {
    pub const MAX_LAYERS: usize = 8;

    #[must_use]
    pub fn new(mut layers: Vec<CustomIconRigLayer>) -> Self {
        layers.truncate(Self::MAX_LAYERS);
        Self {
            layers,
            preferred_duration: None,
        }
    }

    #[must_use]
    pub fn builder() -> Self {
        Self {
            layers: Vec::new(),
            preferred_duration: None,
        }
    }

    #[must_use]
    pub const fn with_duration(mut self, duration: DurationToken) -> Self {
        self.preferred_duration = Some(duration);
        self
    }

    #[must_use]
    pub const fn preferred_duration(&self) -> Option<DurationToken> {
        self.preferred_duration
    }

    #[must_use]
    pub fn with_layer(mut self, layer: CustomIconRigLayer) -> Self {
        if self.layers.len() < Self::MAX_LAYERS {
            self.layers.push(layer);
        }
        self
    }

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

    #[must_use]
    pub fn layers(&self) -> &[CustomIconRigLayer] {
        &self.layers
    }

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

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum IconMotionRig {
    Layered(&'static LayeredRigSpec),
    Analytic(AnimatedIconPreset),
}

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
                .with_pivot(Vec2::new(0.325, 0.5))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "up_arrow",
            path: RigLayerPathSpec::stroke("M13.5 16V4M11 6.5L13.5 4L16 6.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.1125))
                .with_pivot(Vec2::new(0.675, 0.5))
                .with_phase_offset(0.12)
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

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
                .with_pivot(Vec2::new(0.325, 0.5))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "bar_top",
            path: RigLayerPathSpec::stroke("M11.5 7H16.5"),
            color: IconLayerColor::Secondary,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.05))
                .with_scale_delta(Vec2::new(0.06, 0.0))
                .with_pivot(Vec2::new(0.575, 0.35))
                .with_phase_offset(0.08)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "bar_mid",
            path: RigLayerPathSpec::stroke("M11.5 10.5H15"),
            color: IconLayerColor::Secondary,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.035))
                .with_scale_delta(Vec2::new(0.04, 0.0))
                .with_pivot(Vec2::new(0.575, 0.525))
                .with_phase_offset(0.16)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "bar_bottom",
            path: RigLayerPathSpec::stroke("M11.5 14H13.5"),
            color: IconLayerColor::Secondary,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.025))
                .with_scale_delta(Vec2::new(0.03, 0.0))
                .with_pivot(Vec2::new(0.575, 0.70))
                .with_phase_offset(0.24)
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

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
                .with_pivot(Vec2::new(0.325, 0.5))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "bar_top",
            path: RigLayerPathSpec::stroke("M11.5 7H16.5"),
            color: IconLayerColor::Secondary,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, 0.025))
                .with_scale_delta(Vec2::new(-0.04, 0.0))
                .with_pivot(Vec2::new(0.575, 0.35))
                .with_phase_offset(0.24)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "bar_mid",
            path: RigLayerPathSpec::stroke("M11.5 10.5H15"),
            color: IconLayerColor::Secondary,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, 0.035))
                .with_scale_delta(Vec2::new(-0.04, 0.0))
                .with_pivot(Vec2::new(0.575, 0.525))
                .with_phase_offset(0.16)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "bar_bottom",
            path: RigLayerPathSpec::stroke("M11.5 14H13.5"),
            color: IconLayerColor::Secondary,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, 0.05))
                .with_scale_delta(Vec2::new(-0.06, 0.0))
                .with_pivot(Vec2::new(0.575, 0.70))
                .with_phase_offset(0.08)
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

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

pub const RIG_FILTER: LayeredRigSpec = LayeredRigSpec {
    id: "filter",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "funnel_top",
            path: RigLayerPathSpec::stroke("M3.5 5H16.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_deg(8.0)
                .with_pivot(Vec2::new(0.5, 0.25))
                .with_waveform(RigWaveform::DampedSwing),
        },
        RigLayerSpec {
            name: "funnel_mid",
            path: RigLayerPathSpec::stroke("M6 10H14"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_deg(-6.0)
                .with_pivot(Vec2::new(0.5, 0.5))
                .with_phase_offset(0.08)
                .with_waveform(RigWaveform::DampedSwing),
        },
        RigLayerSpec {
            name: "droplet",
            path: RigLayerPathSpec::stroke("M8.5 15H11.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, 0.09))
                .with_opacity_delta(-0.25)
                .with_pivot(Vec2::new(0.5, 0.75))
                .with_phase_offset(0.14)
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

pub const RIG_SLIDERS: LayeredRigSpec = LayeredRigSpec {
    id: "sliders",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "tracks",
            path: RigLayerPathSpec::stroke("M3.5 6H16.5M3.5 10H16.5M3.5 14H16.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
        RigLayerSpec {
            name: "knob_top",
            path: RigLayerPathSpec::stroke("M7 4.5V7.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.10, 0.0))
                .with_pivot(Vec2::new(0.35, 0.30))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "knob_mid",
            path: RigLayerPathSpec::stroke("M13 8.5V11.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(-0.10, 0.0))
                .with_pivot(Vec2::new(0.65, 0.50))
                .with_phase_offset(0.10)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "knob_bottom",
            path: RigLayerPathSpec::stroke("M8.5 12.5V15.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.09, 0.0))
                .with_pivot(Vec2::new(0.425, 0.70))
                .with_phase_offset(0.20)
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

pub const RIG_GROUP: LayeredRigSpec = LayeredRigSpec {
    id: "group",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "corner_tl",
            path: RigLayerPathSpec::stroke("M3.5 3.5H7M3.5 3.5V7"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.06, 0.06))
                .with_pivot(Vec2::new(0.26, 0.26))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "corner_tr",
            path: RigLayerPathSpec::stroke("M16.5 3.5H13M16.5 3.5V7"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(-0.06, 0.06))
                .with_pivot(Vec2::new(0.74, 0.26))
                .with_phase_offset(0.06)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "corner_bl",
            path: RigLayerPathSpec::stroke("M3.5 16.5H7M3.5 16.5V13"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.06, -0.06))
                .with_pivot(Vec2::new(0.26, 0.74))
                .with_phase_offset(0.06)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "corner_br",
            path: RigLayerPathSpec::stroke("M16.5 16.5H13M16.5 16.5V13"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(-0.06, -0.06))
                .with_pivot(Vec2::new(0.74, 0.74))
                .with_phase_offset(0.12)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "center_block",
            path: RigLayerPathSpec::stroke("M7 7H13V13H7Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
    ],
};

pub const RIG_LOCK: LayeredRigSpec = LayeredRigSpec {
    id: "lock",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "lock_body",
            path: RigLayerPathSpec::stroke(
                "M5.5 9H14.5A1.5 1.5 0 0 1 16 10.5V15A1.5 1.5 0 0 1 14.5 16.5H5.5A1.5 1.5 0 0 1 4 15V10.5A1.5 1.5 0 0 1 5.5 9Z",
            ),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
        RigLayerSpec {
            name: "shackle",
            path: RigLayerPathSpec::stroke("M7 9V6.5A3 3 0 0 1 13 6.5V9"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.08))
                .with_rotation_deg(-6.0)
                .with_pivot(Vec2::new(0.35, 0.45))
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

pub const RIG_UNLOCK: LayeredRigSpec = LayeredRigSpec {
    id: "unlock",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "lock_body",
            path: RigLayerPathSpec::stroke(
                "M5.5 9H14.5A1.5 1.5 0 0 1 16 10.5V15A1.5 1.5 0 0 1 14.5 16.5H5.5A1.5 1.5 0 0 1 4 15V10.5A1.5 1.5 0 0 1 5.5 9Z",
            ),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
        RigLayerSpec {
            name: "shackle",
            path: RigLayerPathSpec::stroke("M7 9V6.5A3 3 0 0 1 12.8 5.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, 0.07))
                .with_rotation_deg(8.0)
                .with_pivot(Vec2::new(0.35, 0.45))
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

pub const RIG_SHIELD: LayeredRigSpec = LayeredRigSpec {
    id: "shield",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "shield_frame",
            path: RigLayerPathSpec::stroke(
                "M10 3L4.2 5.4V10.2C4.2 13.8 6.8 16.2 10 17.2C13.2 16.2 15.8 13.8 15.8 10.2V5.4L10 3Z",
            ),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_uniform_scale_delta(0.05)
                .with_pivot(Vec2::new(0.5, 0.5))
                .with_waveform(RigWaveform::Pulse),
        },
        RigLayerSpec {
            name: "emblem",
            path: RigLayerPathSpec::stroke("M7.8 10.2L9.4 11.8L12.4 8.6"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.03))
                .with_uniform_scale_delta(0.10)
                .with_pivot(Vec2::new(0.5, 0.5))
                .with_phase_offset(0.10)
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

pub const RIG_FULLSCREEN: LayeredRigSpec = LayeredRigSpec {
    id: "fullscreen",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "corner_tl",
            path: RigLayerPathSpec::stroke("M3.5 7.5V3.5H7.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(-0.06, -0.06))
                .with_pivot(Vec2::new(0.275, 0.275))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "corner_tr",
            path: RigLayerPathSpec::stroke("M12.5 3.5H16.5V7.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.06, -0.06))
                .with_pivot(Vec2::new(0.725, 0.275))
                .with_phase_offset(0.06)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "corner_br",
            path: RigLayerPathSpec::stroke("M16.5 12.5V16.5H12.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.06, 0.06))
                .with_pivot(Vec2::new(0.725, 0.725))
                .with_phase_offset(0.06)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "corner_bl",
            path: RigLayerPathSpec::stroke("M7.5 16.5H3.5V12.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(-0.06, 0.06))
                .with_pivot(Vec2::new(0.275, 0.725))
                .with_phase_offset(0.12)
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

pub const RIG_FIT_TO_SCREEN: LayeredRigSpec = LayeredRigSpec {
    id: "fit_to_screen",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "corner_tl",
            path: RigLayerPathSpec::stroke("M3.5 7V4.5A1 1 0 0 1 4.5 3.5H7"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.06, 0.06))
                .with_pivot(Vec2::new(0.26, 0.26))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "corner_tr",
            path: RigLayerPathSpec::stroke("M13 3.5H15.5A1 1 0 0 1 16.5 4.5V7"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(-0.06, 0.06))
                .with_pivot(Vec2::new(0.74, 0.26))
                .with_phase_offset(0.06)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "corner_br",
            path: RigLayerPathSpec::stroke("M16.5 13V15.5A1 1 0 0 1 15.5 16.5H13"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(-0.06, -0.06))
                .with_pivot(Vec2::new(0.74, 0.74))
                .with_phase_offset(0.06)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "corner_bl",
            path: RigLayerPathSpec::stroke("M7 16.5H4.5A1 1 0 0 1 3.5 15.5V13"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.06, -0.06))
                .with_pivot(Vec2::new(0.26, 0.74))
                .with_phase_offset(0.12)
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "center_frame",
            path: RigLayerPathSpec::stroke("M7.5 7.5H12.5V12.5H7.5Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
    ],
};

pub const RIG_ZOOM_IN: LayeredRigSpec = LayeredRigSpec {
    id: "zoom_in",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "lens_frame",
            path: RigLayerPathSpec::stroke("M9 3.5A5.5 5.5 0 1 0 9.01 3.5ZM13.2 13.2L17 17"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
        RigLayerSpec {
            name: "plus_sign",
            path: RigLayerPathSpec::stroke("M9 6.5V11.5M6.5 9H11.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_uniform_scale_delta(0.14)
                .with_pivot(Vec2::new(0.45, 0.45))
                .with_waveform(RigWaveform::Pulse),
        },
    ],
};

pub const RIG_ZOOM_OUT: LayeredRigSpec = LayeredRigSpec {
    id: "zoom_out",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "lens_frame",
            path: RigLayerPathSpec::stroke("M9 3.5A5.5 5.5 0 1 0 9.01 3.5ZM13.2 13.2L17 17"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
        RigLayerSpec {
            name: "minus_sign",
            path: RigLayerPathSpec::stroke("M6.5 9H11.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_scale_delta(Vec2::new(-0.14, 0.0))
                .with_pivot(Vec2::new(0.45, 0.45))
                .with_waveform(RigWaveform::Pulse),
        },
    ],
};

pub const RIG_VOLUME: LayeredRigSpec = LayeredRigSpec {
    id: "volume",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "speaker",
            path: RigLayerPathSpec::stroke("M3.5 8H6.5L10.5 4.5V15.5L6.5 12H3.5V8Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
        RigLayerSpec {
            name: "wave_inner",
            path: RigLayerPathSpec::stroke("M13.5 7.5C14.8 8.7 14.8 11.3 13.5 12.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.04, 0.0))
                .with_uniform_scale_delta(0.08)
                .with_opacity_delta(-0.35)
                .with_pivot(Vec2::new(0.68, 0.5))
                .with_waveform(RigWaveform::Pulse),
        },
        RigLayerSpec {
            name: "wave_outer",
            path: RigLayerPathSpec::stroke("M15.8 5.5C18 7.8 18 12.2 15.8 14.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.07, 0.0))
                .with_uniform_scale_delta(0.10)
                .with_opacity_delta(-0.45)
                .with_pivot(Vec2::new(0.80, 0.5))
                .with_phase_offset(0.16)
                .with_waveform(RigWaveform::Pulse),
        },
    ],
};

pub const RIG_VOLUME_MUTE: LayeredRigSpec = LayeredRigSpec {
    id: "volume_mute",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "speaker",
            path: RigLayerPathSpec::stroke("M3.5 8H6.5L10.5 4.5V15.5L6.5 12H3.5V8Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
        RigLayerSpec {
            name: "mute_cross",
            path: RigLayerPathSpec::stroke("M13.5 8L17 12M17 8L13.5 12"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.05, 0.0))
                .with_rotation_deg(10.0)
                .with_pivot(Vec2::new(0.76, 0.5))
                .with_waveform(RigWaveform::DampedSwing),
        },
    ],
};

pub const RIG_SUN: LayeredRigSpec = LayeredRigSpec {
    id: "sun",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "core",
            path: RigLayerPathSpec::stroke("M10 6.5A3.5 3.5 0 1 0 10.01 6.5Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
        RigLayerSpec {
            name: "rays",
            path: RigLayerPathSpec::stroke(
                "M10 2.5V4M10 16V17.5M2.5 10H4M16 10H17.5M4.7 4.7L5.8 5.8M14.2 14.2L15.3 15.3M15.3 4.7L14.2 5.8M5.8 14.2L4.7 15.3",
            ),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_deg(24.0)
                .with_uniform_scale_delta(0.05)
                .with_pivot(Vec2::new(0.5, 0.5))
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

pub const RIG_SPARKLES: LayeredRigSpec = LayeredRigSpec {
    id: "sparkles",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "main_star",
            path: RigLayerPathSpec::stroke(
                "M10 2.8L11.5 7.5L16.2 9L11.5 10.5L10 15.2L8.5 10.5L3.8 9L8.5 7.5L10 2.8Z",
            ),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_deg(12.0)
                .with_uniform_scale_delta(0.10)
                .with_opacity_delta(-0.25)
                .with_pivot(Vec2::new(0.5, 0.45))
                .with_waveform(RigWaveform::Pulse),
        },
        RigLayerSpec {
            name: "sub_star",
            path: RigLayerPathSpec::stroke(
                "M15.2 13.2L15.9 15.1L17.8 15.8L15.9 16.5L15.2 18.4L14.5 16.5L12.6 15.8L14.5 15.1L15.2 13.2Z",
            ),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_deg(-16.0)
                .with_uniform_scale_delta(0.14)
                .with_opacity_delta(-0.45)
                .with_pivot(Vec2::new(0.76, 0.79))
                .with_phase_offset(0.18)
                .with_waveform(RigWaveform::Pulse),
        },
    ],
};

pub const RIG_DOWNLOAD: LayeredRigSpec = LayeredRigSpec {
    id: "download",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "arrow",
            path: RigLayerPathSpec::stroke("M10 3.5V12.5M6.5 9.5L10 13L13.5 9.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, 0.10))
                .with_pivot(Vec2::new(0.5, 0.42))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "tray",
            path: RigLayerPathSpec::stroke("M4 16H16"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
    ],
};

pub const RIG_UPLOAD: LayeredRigSpec = LayeredRigSpec {
    id: "upload",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "arrow",
            path: RigLayerPathSpec::stroke("M10 13.5V4.5M6.5 7.5L10 4L13.5 7.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.10))
                .with_pivot(Vec2::new(0.5, 0.42))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "tray",
            path: RigLayerPathSpec::stroke("M4 16H16"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
    ],
};

pub const RIG_PIN: LayeredRigSpec = LayeredRigSpec {
    id: "pin",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "pin_head",
            path: RigLayerPathSpec::stroke("M7 4H13L12.2 8.5L14.8 11.2V12.5H5.2V11.2L7.8 8.5L7 4Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(-0.04, 0.08))
                .with_rotation_deg(-12.0)
                .with_pivot(Vec2::new(0.5, 0.85))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "needle",
            path: RigLayerPathSpec::stroke("M10 12.5V17"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
    ],
};

pub const RIG_CUT: LayeredRigSpec = LayeredRigSpec {
    id: "cut",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "ring_left",
            path: RigLayerPathSpec::stroke("M6 13A2 2 0 1 0 6.01 13Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_deg(12.0)
                .with_pivot(Vec2::new(0.5, 0.45))
                .with_waveform(RigWaveform::PingPong),
        },
        RigLayerSpec {
            name: "ring_right",
            path: RigLayerPathSpec::stroke("M14 13A2 2 0 1 0 14.01 13Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_deg(-12.0)
                .with_pivot(Vec2::new(0.5, 0.45))
                .with_waveform(RigWaveform::PingPong),
        },
        RigLayerSpec {
            name: "blade_right",
            path: RigLayerPathSpec::stroke("M7.2 13.5L14.5 4"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_deg(12.0)
                .with_pivot(Vec2::new(0.5, 0.45))
                .with_waveform(RigWaveform::PingPong),
        },
        RigLayerSpec {
            name: "blade_left",
            path: RigLayerPathSpec::stroke("M12.8 13.5L5.5 4"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_rotation_deg(-12.0)
                .with_pivot(Vec2::new(0.5, 0.45))
                .with_waveform(RigWaveform::PingPong),
        },
    ],
};

pub const RIG_LAYERS: LayeredRigSpec = LayeredRigSpec {
    id: "layers",
    view_box: RIG_VIEW_BOX_20,
    layers: &[
        RigLayerSpec {
            name: "top_sheet",
            path: RigLayerPathSpec::stroke("M10 3.5L17 7L10 10.5L3 7L10 3.5Z"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, -0.09))
                .with_pivot(Vec2::new(0.5, 0.35))
                .with_waveform(RigWaveform::BackOut),
        },
        RigLayerSpec {
            name: "mid_sheet",
            path: RigLayerPathSpec::stroke("M3 10.5L10 14L17 10.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC,
        },
        RigLayerSpec {
            name: "bottom_sheet",
            path: RigLayerPathSpec::stroke("M3 13.8L10 17.3L17 13.8"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion::STATIC
                .with_translate(Vec2::new(0.0, 0.08))
                .with_pivot(Vec2::new(0.5, 0.78))
                .with_phase_offset(0.12)
                .with_waveform(RigWaveform::BackOut),
        },
    ],
};

impl FluentIcon {
    #[must_use]
    pub const fn motion_rig(self) -> Option<IconMotionRig> {
        match self {
            Self::Sort => Some(IconMotionRig::Layered(&RIG_SORT)),
            Self::SortAsc => Some(IconMotionRig::Layered(&RIG_SORT_ASC)),
            Self::SortDesc => Some(IconMotionRig::Layered(&RIG_SORT_DESC)),
            Self::Bell => Some(IconMotionRig::Layered(&RIG_BELL)),
            Self::Delete | Self::Trash => Some(IconMotionRig::Layered(&RIG_DELETE)),
            Self::Search => Some(IconMotionRig::Layered(&RIG_SEARCH)),
            Self::Settings => Some(IconMotionRig::Layered(&RIG_SETTINGS)),
            Self::Filter => Some(IconMotionRig::Layered(&RIG_FILTER)),
            Self::Sliders => Some(IconMotionRig::Layered(&RIG_SLIDERS)),
            Self::Group => Some(IconMotionRig::Layered(&RIG_GROUP)),
            Self::Lock => Some(IconMotionRig::Layered(&RIG_LOCK)),
            Self::Unlock => Some(IconMotionRig::Layered(&RIG_UNLOCK)),
            Self::Shield => Some(IconMotionRig::Layered(&RIG_SHIELD)),
            Self::Fullscreen | Self::Maximize => Some(IconMotionRig::Layered(&RIG_FULLSCREEN)),
            Self::Minimize | Self::FitToScreen | Self::FullscreenExit => {
                Some(IconMotionRig::Layered(&RIG_FIT_TO_SCREEN))
            }
            Self::ZoomIn => Some(IconMotionRig::Layered(&RIG_ZOOM_IN)),
            Self::ZoomOut => Some(IconMotionRig::Layered(&RIG_ZOOM_OUT)),
            Self::Volume => Some(IconMotionRig::Layered(&RIG_VOLUME)),
            Self::VolumeMute => Some(IconMotionRig::Layered(&RIG_VOLUME_MUTE)),
            Self::Sun => Some(IconMotionRig::Layered(&RIG_SUN)),
            Self::Sparkles => Some(IconMotionRig::Layered(&RIG_SPARKLES)),
            Self::Download => Some(IconMotionRig::Layered(&RIG_DOWNLOAD)),
            Self::Upload => Some(IconMotionRig::Layered(&RIG_UPLOAD)),
            Self::Pin => Some(IconMotionRig::Layered(&RIG_PIN)),
            Self::Cut => Some(IconMotionRig::Layered(&RIG_CUT)),
            Self::Layers => Some(IconMotionRig::Layered(&RIG_LAYERS)),

            Self::Eye => Some(IconMotionRig::Analytic(AnimatedIconPreset::EyeBlink {
                slash_progress: 0.0,
            })),
            Self::EyeOff => Some(IconMotionRig::Analytic(AnimatedIconPreset::EyeBlink {
                slash_progress: 1.0,
            })),
            Self::Check => Some(IconMotionRig::Analytic(AnimatedIconPreset::CheckmarkDraw)),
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

            _ => None,
        }
    }

    #[must_use]
    pub const fn default_motion_profile(self) -> IconMotionProfile {
        match self {
            Self::Refresh | Self::RotateCw | Self::Sync | Self::Repeat | Self::Radar => {
                IconMotionProfile::Spin {
                    direction: RotationDirection::Clockwise,
                }
            }
            Self::RotateCcw | Self::ResetView | Self::History => IconMotionProfile::Spin {
                direction: RotationDirection::CounterClockwise,
            },
            Self::Settings
            | Self::Sun
            | Self::Clock
            | Self::Globe
            | Self::Shuffle
            | Self::Redo
            | Self::SelectInvert => IconMotionProfile::QuarterTurn {
                direction: RotationDirection::Clockwise,
            },
            Self::Undo | Self::Moon => IconMotionProfile::QuarterTurn {
                direction: RotationDirection::CounterClockwise,
            },

            Self::FlipHorizontal
            | Self::PanelLeft
            | Self::PanelRight
            | Self::PreviewPane
            | Self::DistributeH
            | Self::AlignCenterH
            | Self::FitWidth
            | Self::LayoutRow => IconMotionProfile::Flip {
                axis: FlipAxis::Horizontal,
            },
            Self::FlipVertical
            | Self::PanelBottom
            | Self::DistributeV
            | Self::AlignCenterV
            | Self::FitHeight
            | Self::LayoutColumn => IconMotionProfile::Flip {
                axis: FlipAxis::Vertical,
            },

            Self::Back
            | Self::ArrowLeft
            | Self::ChevronLeft
            | Self::ChevronsLeft
            | Self::SkipBack
            | Self::AlignLeft
            | Self::SendBackward
            | Self::SendToBack => IconMotionProfile::Nudge {
                direction: NudgeDirection::Left,
            },
            Self::ArrowRight
            | Self::ChevronRight
            | Self::SkipForward
            | Self::Play
            | Self::ExternalLink
            | Self::Link
            | Self::AlignRight
            | Self::BringForward
            | Self::BringToFront => IconMotionProfile::Nudge {
                direction: NudgeDirection::Right,
            },
            Self::ArrowUp
            | Self::ChevronUp
            | Self::Upload
            | Self::Share
            | Self::SortAsc
            | Self::Extract
            | Self::Rocket
            | Self::AlignTop
            | Self::Unpin
            | Self::FolderOpen => IconMotionProfile::Nudge {
                direction: NudgeDirection::Up,
            },
            Self::ArrowDown
            | Self::ChevronDown
            | Self::Download
            | Self::SortDesc
            | Self::Pin
            | Self::Save
            | Self::SaveAs
            | Self::AlignBottom
            | Self::Filter => IconMotionProfile::Nudge {
                direction: NudgeDirection::Down,
            },

            Self::ZoomIn
            | Self::ZoomOut
            | Self::Fullscreen
            | Self::FullscreenExit
            | Self::Maximize
            | Self::Minimize
            | Self::FitToScreen
            | Self::ActualSize
            | Self::Plus
            | Self::Minus
            | Self::AddCircle
            | Self::Heart
            | Self::Star
            | Self::StarFilled
            | Self::Sparkles
            | Self::Pulse
            | Self::Bolt
            | Self::Shield
            | Self::Eye
            | Self::EyeOff
            | Self::Dot
            | Self::Wifi
            | Self::Bluetooth
            | Self::Search
            | Self::Inspect
            | Self::AllApps
            | Self::Grid
            | Self::LargeIconsView
            | Self::DotGrid
            | Self::Masonry
            | Self::Minimap
            | Self::Group
            | Self::Ungroup
            | Self::SelectAll
            | Self::Volume
            | Self::Accessibility
            | Self::GitBranch => IconMotionProfile::PulseScale,

            Self::Bell
            | Self::BellOff
            | Self::Warning
            | Self::Error
            | Self::Help
            | Self::Info
            | Self::Lock
            | Self::Unlock
            | Self::Delete
            | Self::Trash
            | Self::Cut
            | Self::VolumeMute
            | Self::Close
            | Self::Edit
            | Self::Rename
            | Self::Palette
            | Self::Beaker
            | Self::Tag
            | Self::Snap
            | Self::DragHandle => IconMotionProfile::Wiggle,

            Self::Check
            | Self::Copy
            | Self::Duplicate
            | Self::Paste
            | Self::Sort
            | Self::Sliders
            | Self::Layers
            | Self::FolderAdd
            | Self::Archive
            | Self::Package
            | Self::Bookmark
            | Self::Calendar
            | Self::Chart
            | Self::Dashboard
            | Self::Pause
            | Self::Stop
            | Self::Music
            | Self::Audio
            | Self::Video
            | Self::Videos
            | Self::Image
            | Self::Pictures
            | Self::Subtitles
            | Self::Checkbox
            | Self::User
            | Self::Users
            | Self::Home => IconMotionProfile::Bounce,

            Self::Menu
            | Self::MoreHorizontal
            | Self::MoreVertical
            | Self::Ellipsis
            | Self::Folder
            | Self::File
            | Self::FileCode
            | Self::FileText
            | Self::Documents
            | Self::Drive
            | Self::Computer
            | Self::Desktop
            | Self::Cloud
            | Self::Bold
            | Self::Italic
            | Self::Underline
            | Self::Terminal
            | Self::Code
            | Self::Cpu
            | Self::GpuChip
            | Self::EnvVars
            | Self::Keyboard
            | Self::Window
            | Self::Restore
            | Self::Display
            | Self::List
            | Self::DetailsView
            | Self::ViewOptions
            | Self::Square => IconMotionProfile::Lift,
        }
    }
}

impl DuotonePreset {
    #[must_use]
    pub const fn motion_rig(self) -> Option<IconMotionRig> {
        match self {
            Self::Sort => Some(IconMotionRig::Layered(&RIG_SORT)),
            Self::Delete | Self::EmptyTrash => Some(IconMotionRig::Layered(&RIG_DELETE)),
            Self::Search | Self::Loupe => Some(IconMotionRig::Layered(&RIG_SEARCH)),
            Self::Filter => Some(IconMotionRig::Layered(&RIG_FILTER)),
            Self::Properties => Some(IconMotionRig::Layered(&RIG_SLIDERS)),
            Self::Fullscreen => Some(IconMotionRig::Layered(&RIG_FULLSCREEN)),
            Self::FitToScreen => Some(IconMotionRig::Layered(&RIG_FIT_TO_SCREEN)),
            Self::ZoomIn => Some(IconMotionRig::Layered(&RIG_ZOOM_IN)),
            Self::ZoomOut => Some(IconMotionRig::Layered(&RIG_ZOOM_OUT)),
            Self::Pin => Some(IconMotionRig::Layered(&RIG_PIN)),
            Self::Cut => Some(IconMotionRig::Layered(&RIG_CUT)),
            _ => None,
        }
    }

    #[must_use]
    pub const fn default_motion_profile(self) -> IconMotionProfile {
        match self {
            Self::Refresh => IconMotionProfile::Spin {
                direction: RotationDirection::Clockwise,
            },
            Self::Restore => IconMotionProfile::Spin {
                direction: RotationDirection::CounterClockwise,
            },
            Self::RotateLeft => IconMotionProfile::QuarterTurn {
                direction: RotationDirection::CounterClockwise,
            },
            Self::RotateRight => IconMotionProfile::QuarterTurn {
                direction: RotationDirection::Clockwise,
            },

            Self::FlipHorizontal
            | Self::NavigationPane
            | Self::PreviewPane
            | Self::DetailsPane
            | Self::InspectorPane
            | Self::SplitView => IconMotionProfile::Flip {
                axis: FlipAxis::Horizontal,
            },
            Self::FlipVertical | Self::CompactView => IconMotionProfile::Flip {
                axis: FlipAxis::Vertical,
            },

            Self::Share => IconMotionProfile::Nudge {
                direction: NudgeDirection::Up,
            },
            Self::OpenExternal | Self::PlayPause | Self::Slideshow => IconMotionProfile::Nudge {
                direction: NudgeDirection::Right,
            },
            Self::Filter => IconMotionProfile::Nudge {
                direction: NudgeDirection::Down,
            },

            Self::ZoomIn
            | Self::ZoomOut
            | Self::FitToScreen
            | Self::ActualSize
            | Self::Fullscreen
            | Self::SelectAll
            | Self::Search
            | Self::Loupe
            | Self::Minimap
            | Self::HiddenItems
            | Self::NewAdd
            | Self::NewFolder
            | Self::Star => IconMotionProfile::PulseScale,

            Self::Delete
            | Self::EmptyTrash
            | Self::Cut
            | Self::Rename
            | Self::Tag
            | Self::Info
            | Self::Pin => IconMotionProfile::Wiggle,

            Self::Sort
            | Self::Copy
            | Self::CopyPath
            | Self::Paste
            | Self::Properties
            | Self::ItemCheckboxes
            | Self::FolderAccent => IconMotionProfile::Bounce,

            Self::FileNameExtensions | Self::ViewOptions | Self::MoreActions => {
                IconMotionProfile::Lift
            }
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

        let within_eps = IconLayerTransform {
            translate: Vec2::new(5e-5, -5e-5),
            rotation_rad: 5e-5,
            scale_xy: Vec2::new(1.0 + 5e-5, 1.0 - 5e-5),
            pivot: Vec2::new(0.78, 0.25),
        };
        assert!(within_eps.is_identity());

        assert!(!IconLayerTransform::translation(Vec2::new(0.01, 0.0)).is_identity());
        assert!(!IconLayerTransform::rotation(0.01, Vec2::new(0.5, 0.5)).is_identity());
        assert!(
            !IconLayerTransform::scale(Vec2::new(1.02, 1.0), Vec2::new(0.5, 0.5)).is_identity()
        );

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
        assert!(size_of::<FluentIcon>() <= 2);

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
        assert_eq!(FluentIcon::Copy.motion_rig(), None);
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

            let combined: String = spec.layers.iter().map(|layer| layer.path.data).collect();
            assert_eq!(
                combined,
                icon.spec().regular_d,
                "Tier B rig {} static geometry must match native FluentIcon::{:?}",
                spec.id,
                icon
            );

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

        assert!(RigWaveform::BackOut.sample(0.38) > 1.0);
        assert!(RigWaveform::Spring.sample(0.16) > 0.5);
        assert!(RigWaveform::Spring.sample(0.50) < -0.1);
        assert!(RigWaveform::SquashStretch.sample(0.125) < -0.2);
        assert!(RigWaveform::SquashStretch.sample(0.625) > 0.9);
        assert!((RigWaveform::Pulse.sample(0.5) - 1.0).abs() < 1e-6);
        assert!(RigWaveform::FullSpin.sample(0.75) > RigWaveform::FullSpin.sample(0.25));
        assert_eq!(RigWaveform::FullSpin.sample(1.0), 0.0);
    }

    #[test]
    fn rig_keyframes_enforce_max_bound_opacity_clamp_easing_and_oneshot_identity() {
        use unbound_anim::EasingToken;

        use crate::rig::{MAX_KEYFRAMES, RigKeyframe, RigLayerSample};

        assert_eq!(MAX_KEYFRAMES, 6);

        let input = [
            RigKeyframe::at(0.8)
                .with_translate(Vec2::new(0.0, -0.05))
                .with_opacity_mul(0.6)
                .with_easing(EasingToken::Decelerate),
            RigKeyframe::at(0.2)
                .with_translate(Vec2::new(0.0, -0.12))
                .with_rotation_deg(15.0)
                .with_uniform_scale(1.08)
                .with_opacity_mul(1.8)
                .with_easing(EasingToken::FastOutSlowIn),
            RigKeyframe::at(0.5)
                .with_opacity_mul(-0.5)
                .with_easing(EasingToken::Accelerate),
            RigKeyframe::at(0.35).with_opacity_mul(f32::NAN),
            RigKeyframe::at(0.65).with_opacity_mul(0.4),
            RigKeyframe::at(0.9).with_opacity_mul(0.8),
            RigKeyframe::at(0.95).with_opacity_mul(0.2),
            RigKeyframe::at(0.99).with_opacity_mul(0.1),
        ];
        let motion = RigLayerMotion::new().with_keyframes(&input);
        assert_eq!(motion.keyframes().len(), MAX_KEYFRAMES);
        assert!(motion.keyframes().windows(2).all(|w| w[0].t <= w[1].t));
        assert_eq!(motion.keyframes()[0].opacity_mul, 1.0);
        assert_eq!(motion.keyframes()[1].opacity_mul, 1.0);
        assert_eq!(motion.keyframes()[2].opacity_mul, 0.0);

        assert_eq!(motion.evaluate_sample(0.0), RigLayerSample::IDENTITY);
        assert_eq!(motion.evaluate_sample(1.0), RigLayerSample::IDENTITY);

        let at_half = motion.evaluate_sample(0.5);
        assert!((at_half.opacity_mul - 0.0).abs() < 1e-5);
        let at_20 = motion.evaluate_sample(0.2);
        assert!((at_20.transform.translate.y - (-0.12)).abs() < 1e-5);
        assert!((at_20.transform.scale_xy.x - 1.08).abs() < 1e-5);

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

        let mid = rig_a.evaluate(0.5);
        assert!((mid.layers[0].opacity - 0.4).abs() < 1e-5);
        assert!((mid.layers[1].opacity - 0.5).abs() < 1e-5);

        for p in [0.0_f32, 1.0_f32] {
            let boundary = rig_a.evaluate(p);
            assert!((boundary.layers[0].opacity - 0.8).abs() < 1e-5);
            assert!((boundary.layers[1].opacity - 1.0).abs() < 1e-5);
            assert!(boundary.layers[0].transform.is_identity());
            assert!(boundary.layers[1].transform.is_identity());
        }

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
        assert!(DuotonePreset::Star.motion_rig().is_none());
        assert_eq!(
            DuotonePreset::Star.default_motion_profile(),
            unbound_anim::IconMotionProfile::PulseScale
        );

        let path = PathIconSource::new("M4 10H16", RIG_VIEW_BOX_20).with_stroke(1.5);
        let rig = CustomIconRig::builder().with_layer(CustomIconRigLayer::from_path(path));
        let rig_source = IconSource::rig(rig.clone());
        assert!(matches!(rig_source, IconSource::Rig(_)));
        assert_eq!(IconSource::from(rig), rig_source);
    }

    #[test]
    fn expanded_tier_b_rigs_meet_layer_keyframe_identity_and_optical_alignment_contracts() {
        use crate::rig::{
            LayeredRigSpec, MAX_KEYFRAMES, RIG_CUT, RIG_DOWNLOAD, RIG_FILTER, RIG_FIT_TO_SCREEN,
            RIG_FULLSCREEN, RIG_GROUP, RIG_LAYERS, RIG_LOCK, RIG_PIN, RIG_SHIELD, RIG_SLIDERS,
            RIG_SPARKLES, RIG_SUN, RIG_UNLOCK, RIG_UPLOAD, RIG_VOLUME, RIG_VOLUME_MUTE,
            RIG_ZOOM_IN, RIG_ZOOM_OUT,
        };

        assert_eq!(RIG_SORT_ASC.layers.len(), 4);
        assert_eq!(RIG_SORT_DESC.layers.len(), 4);
        assert!(RIG_SORT_ASC.layers.iter().all(|l| !l.motion.is_static()));
        assert!(RIG_SORT_DESC.layers.iter().all(|l| !l.motion.is_static()));

        let exact_match_rigs: [(FluentIcon, &'static LayeredRigSpec); 18] = [
            (FluentIcon::Filter, &RIG_FILTER),
            (FluentIcon::Sliders, &RIG_SLIDERS),
            (FluentIcon::Group, &RIG_GROUP),
            (FluentIcon::Lock, &RIG_LOCK),
            (FluentIcon::Unlock, &RIG_UNLOCK),
            (FluentIcon::Fullscreen, &RIG_FULLSCREEN),
            (FluentIcon::FitToScreen, &RIG_FIT_TO_SCREEN),
            (FluentIcon::ZoomIn, &RIG_ZOOM_IN),
            (FluentIcon::ZoomOut, &RIG_ZOOM_OUT),
            (FluentIcon::Volume, &RIG_VOLUME),
            (FluentIcon::VolumeMute, &RIG_VOLUME_MUTE),
            (FluentIcon::Sun, &RIG_SUN),
            (FluentIcon::Sparkles, &RIG_SPARKLES),
            (FluentIcon::Download, &RIG_DOWNLOAD),
            (FluentIcon::Upload, &RIG_UPLOAD),
            (FluentIcon::Pin, &RIG_PIN),
            (FluentIcon::Cut, &RIG_CUT),
            (FluentIcon::Layers, &RIG_LAYERS),
        ];

        for (icon, spec) in exact_match_rigs {
            assert_eq!(icon.motion_rig(), Some(IconMotionRig::Layered(spec)));
            let combined: String = spec.layers.iter().map(|layer| layer.path.data).collect();
            assert_eq!(
                combined,
                icon.spec().regular_d,
                "Tier B rig {} static geometry must match native FluentIcon::{:?}",
                spec.id,
                icon
            );
        }

        assert_eq!(
            FluentIcon::Shield.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_SHIELD))
        );
        assert_eq!(
            RIG_SHIELD.layers[0].path.data,
            FluentIcon::Shield.spec().regular_d
        );

        assert_eq!(
            FluentIcon::Maximize.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_FULLSCREEN))
        );
        assert_eq!(
            FluentIcon::Minimize.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_FIT_TO_SCREEN))
        );
        assert_eq!(
            FluentIcon::FullscreenExit.motion_rig(),
            Some(IconMotionRig::Layered(&RIG_FIT_TO_SCREEN))
        );

        let all_expanded: [&'static LayeredRigSpec; 22] = [
            &RIG_SORT,
            &RIG_SORT_ASC,
            &RIG_SORT_DESC,
            &RIG_FILTER,
            &RIG_SLIDERS,
            &RIG_GROUP,
            &RIG_LOCK,
            &RIG_UNLOCK,
            &RIG_SHIELD,
            &RIG_FULLSCREEN,
            &RIG_FIT_TO_SCREEN,
            &RIG_ZOOM_IN,
            &RIG_ZOOM_OUT,
            &RIG_VOLUME,
            &RIG_VOLUME_MUTE,
            &RIG_SUN,
            &RIG_SPARKLES,
            &RIG_DOWNLOAD,
            &RIG_UPLOAD,
            &RIG_PIN,
            &RIG_CUT,
            &RIG_LAYERS,
        ];

        for spec in all_expanded {
            assert_eq!(spec.view_box, RIG_VIEW_BOX_20);
            assert!(
                (2..=CustomIconRig::MAX_LAYERS).contains(&spec.layers.len()),
                "rig {} layer count {} out of 2..=8",
                spec.id,
                spec.layers.len()
            );
            for layer_spec in spec.layers {
                assert!(layer_spec.motion.keyframes().len() <= MAX_KEYFRAMES);
                let path = layer_spec.path.to_path_source();
                assert_eq!(path.view_box, RIG_VIEW_BOX_20);
                for dim in [16_u32, 20_u32] {
                    let mask = rasterize_path_r8(&path, dim, dim);
                    assert!(
                        mask.as_ref().is_some_and(|buf| buf.iter().any(|&a| a > 0)),
                        "rig {} layer {} failed to rasterize at {dim}px",
                        spec.id,
                        layer_spec.name
                    );
                }
            }

            for boundary_p in [0.0_f32, 1.0_f32] {
                let layered = spec.to_layered_source(boundary_p);
                for layer in &layered.layers {
                    assert_eq!(layer.offset, Vec2::ZERO);
                    assert_eq!(layer.scale, 1.0);
                    assert!((layer.opacity - 1.0).abs() < 1e-5);
                    assert!(
                        layer.transform.is_identity(),
                        "rig {} must converge to identity at progress={boundary_p}",
                        spec.id
                    );
                }
            }

            let mid = spec.to_layered_source(0.35);
            assert!(
                mid.layers.iter().any(|l| !l.transform.is_identity()),
                "rig {} must animate at mid progress",
                spec.id
            );
        }

        let vol_mid = RIG_VOLUME.to_layered_source(0.5);
        assert!(vol_mid.layers[1].opacity < 0.9);
        assert!(vol_mid.layers[2].opacity < 0.9);
        let spark_mid = RIG_SPARKLES.to_layered_source(0.5);
        assert!(spark_mid.layers[0].opacity < 0.9);
        assert!(spark_mid.layers[1].opacity < 0.9);
    }

    #[test]
    fn all_179_fluent_icons_and_47_duotone_presets_have_const_semantic_default_routing() {
        use std::collections::HashSet;

        use unbound_anim::{FlipAxis, IconMotionProfile, NudgeDirection, RotationDirection};

        use crate::duotone::DuotonePreset;

        assert_eq!(FluentIcon::ALL.len(), 180);
        assert_eq!(DuotonePreset::ALL.len(), 47);

        const ROTATE_CCW_PROFILE: IconMotionProfile =
            FluentIcon::RotateCcw.default_motion_profile();
        const FLIP_H_PROFILE: IconMotionProfile =
            FluentIcon::FlipHorizontal.default_motion_profile();
        const DUOTONE_REFRESH_PROFILE: IconMotionProfile =
            DuotonePreset::Refresh.default_motion_profile();
        const DUOTONE_FILTER_RIG: Option<IconMotionRig> = DuotonePreset::Filter.motion_rig();

        assert_eq!(
            ROTATE_CCW_PROFILE,
            IconMotionProfile::Spin {
                direction: RotationDirection::CounterClockwise,
            }
        );
        assert_eq!(
            FLIP_H_PROFILE,
            IconMotionProfile::Flip {
                axis: FlipAxis::Horizontal,
            }
        );
        assert_eq!(
            DUOTONE_REFRESH_PROFILE,
            IconMotionProfile::Spin {
                direction: RotationDirection::Clockwise,
            }
        );
        assert!(matches!(
            DUOTONE_FILTER_RIG,
            Some(IconMotionRig::Layered(_))
        ));

        let mut fluent_profiles = HashSet::new();
        let mut fluent_rig_count = 0usize;
        for &icon in FluentIcon::ALL {
            if icon.motion_rig().is_some() {
                fluent_rig_count += 1;
            }
            fluent_profiles.insert(icon.default_motion_profile());
        }
        assert!(
            fluent_rig_count >= 35,
            "expected >= 35 FluentIcons with dedicated Tier B/C rigs, got {fluent_rig_count}"
        );
        assert!(
            fluent_profiles.len() >= 10,
            "expected rich semantic profile diversity across 179 FluentIcons, got {}",
            fluent_profiles.len()
        );

        assert_eq!(
            FluentIcon::ArrowLeft.default_motion_profile(),
            IconMotionProfile::Nudge {
                direction: NudgeDirection::Left,
            }
        );
        assert_eq!(
            FluentIcon::ArrowRight.default_motion_profile(),
            IconMotionProfile::Nudge {
                direction: NudgeDirection::Right,
            }
        );
        assert_eq!(
            FluentIcon::Undo.default_motion_profile(),
            IconMotionProfile::QuarterTurn {
                direction: RotationDirection::CounterClockwise,
            }
        );
        assert_eq!(
            FluentIcon::Redo.default_motion_profile(),
            IconMotionProfile::QuarterTurn {
                direction: RotationDirection::Clockwise,
            }
        );
        assert_eq!(
            FluentIcon::Warning.default_motion_profile(),
            IconMotionProfile::Wiggle
        );

        let mut duotone_profiles = HashSet::new();
        let mut duotone_rig_count = 0usize;
        for &preset in DuotonePreset::ALL {
            if preset.motion_rig().is_some() {
                duotone_rig_count += 1;
            }
            duotone_profiles.insert(preset.default_motion_profile());
        }
        assert!(
            duotone_rig_count >= 12,
            "expected >= 12 DuotonePresets sharing Tier B rigs, got {duotone_rig_count}"
        );
        assert!(
            duotone_profiles.len() >= 8,
            "expected rich semantic profile diversity across 47 DuotonePresets, got {}",
            duotone_profiles.len()
        );
        for shared in [
            DuotonePreset::Sort,
            DuotonePreset::Filter,
            DuotonePreset::Properties,
            DuotonePreset::Fullscreen,
            DuotonePreset::FitToScreen,
            DuotonePreset::ZoomIn,
            DuotonePreset::ZoomOut,
            DuotonePreset::Pin,
            DuotonePreset::Cut,
        ] {
            assert!(
                matches!(shared.motion_rig(), Some(IconMotionRig::Layered(_))),
                "DuotonePreset::{shared:?} must share a Tier B LayeredRigSpec"
            );
        }
    }

    #[test]
    fn custom_icon_rig_with_duration_builder_default_none_and_partial_eq() {
        use unbound_anim::DurationToken;

        let path = PathIconSource::new("M4 10H16", RIG_VIEW_BOX_20);
        let layer = CustomIconRigLayer::from_path(path);

        let rig_default_builder = CustomIconRig::builder().with_layer(layer.clone());
        let rig_default_new = CustomIconRig::new(vec![layer.clone()]);
        assert_eq!(rig_default_builder.preferred_duration(), None);
        assert_eq!(rig_default_new.preferred_duration(), None);
        assert_eq!(rig_default_builder, rig_default_new);

        let rig_moderate = rig_default_builder
            .clone()
            .with_duration(DurationToken::Moderate);
        let rig_expressive = rig_default_builder
            .clone()
            .with_duration(DurationToken::Expressive);
        assert_eq!(
            rig_moderate.preferred_duration(),
            Some(DurationToken::Moderate)
        );
        assert_eq!(
            rig_expressive.preferred_duration(),
            Some(DurationToken::Expressive)
        );
        assert_ne!(rig_default_builder, rig_moderate);
        assert_ne!(rig_moderate, rig_expressive);

        let rig_moderate_2 = CustomIconRig::new(vec![layer]).with_duration(DurationToken::Moderate);
        assert_eq!(rig_moderate, rig_moderate_2);
    }

    #[test]
    fn rig_layer_motion_sanitizes_nan_phase_offset_and_non_finite_peaks() {
        let motion = RigLayerMotion::new()
            .with_translate(Vec2::new(f32::NAN, f32::INFINITY))
            .with_rotation_rad(f32::NEG_INFINITY)
            .with_scale_delta(Vec2::new(f32::NAN, f32::INFINITY))
            .with_pivot(Vec2::new(f32::NAN, f32::INFINITY))
            .with_phase_offset(f32::NAN);

        assert_eq!(motion.phase_offset, 0.0);
        let sample = motion.evaluate_sample(0.5);
        assert!(sample.transform.translate.x.is_finite());
        assert!(sample.transform.translate.y.is_finite());
        assert!(sample.transform.rotation_rad.is_finite());
        assert!(sample.transform.scale_xy.x.is_finite());
        assert!(sample.transform.scale_xy.y.is_finite());
        assert!(sample.transform.pivot.x.is_finite());
        assert!(sample.transform.pivot.y.is_finite());
        assert!(sample.opacity_mul.is_finite());
    }
}
