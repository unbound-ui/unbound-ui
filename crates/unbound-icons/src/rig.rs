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

use unbound_math::{Rect, Vec2};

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

/// 受限声明式刚体轨迹波形（全部在 `[0.0, 1.0]` 有界进度内闭式求值，无无界循环）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum RigWaveform {
    /// 单调线性过渡（`0.0 → 1.0`，适用于 `StateMorph`）。
    Linear,
    /// 单峰往返（`sin(π·u)`，首尾 `0.0` 与 `1.0` 严格归零，适用于 `OneShot::PingPong`）。
    #[default]
    PingPong,
    /// 阻尼往返双摆（`sin(2π·u) · (1 - 0.5·u)`，首尾 `0.0` 与 `1.0` 严格归零，适用于 `Bell`）。
    DampedSwing,
}

impl RigWaveform {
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
        }
    }
}

/// 单个刚体子层的受限声明式运动轨迹参数（纯数据 `Copy`，无闭包、无无界循环）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RigLayerMotion {
    /// 相对图标矩形的归一化平移峰值偏移。
    pub translate_peak: Vec2,
    /// 绕 `pivot` 旋转峰值弧度。
    pub rotation_peak_rad: f32,
    /// 缩放增量峰值（`Vec2::ZERO` 表示保持 `1.0`，最终 `scale_xy = Vec2::ONE + scale_delta_peak * w`）。
    pub scale_delta_peak: Vec2,
    /// 归一化枢轴点（默认 `(0.5, 0.5)`）。
    pub pivot: Vec2,
    /// 相对整体进度的相位起始偏移（钳制于 `0.0..=0.5`，用于错峰/滞后摆动）。
    pub phase_offset: f32,
    /// 闭式有界波形种类。
    pub waveform: RigWaveform,
}

impl RigLayerMotion {
    /// 静止子层轨迹（恒输出 `IconLayerTransform::IDENTITY`，例如垃圾桶桶身或齿轮中心轴孔）。
    pub const STATIC: Self = Self {
        translate_peak: Vec2::ZERO,
        rotation_peak_rad: 0.0,
        scale_delta_peak: Vec2::ZERO,
        pivot: Vec2::new(0.5, 0.5),
        phase_offset: 0.0,
        waveform: RigWaveform::PingPong,
    };

    /// 判断轨迹是否为恒静止（零平移、零旋转、零缩放增量）。
    #[must_use]
    pub fn is_static(self) -> bool {
        self.translate_peak.x.abs() <= IconLayerTransform::IDENTITY_EPSILON
            && self.translate_peak.y.abs() <= IconLayerTransform::IDENTITY_EPSILON
            && self.rotation_peak_rad.abs() <= IconLayerTransform::IDENTITY_EPSILON
            && self.scale_delta_peak.x.abs() <= IconLayerTransform::IDENTITY_EPSILON
            && self.scale_delta_peak.y.abs() <= IconLayerTransform::IDENTITY_EPSILON
    }

    /// 在归一化进度 `progress ∈ [0.0, 1.0]` 上求值动态刚体变换。
    ///
    /// - 静止轨迹、`progress <= 0.0` 或非法非有限浮点输入恒返回 `IconLayerTransform::IDENTITY`；
    /// - `PingPong` 与 `DampedSwing` 在 `progress >= 1.0` 时严格收敛回 `IconLayerTransform::IDENTITY`。
    #[must_use]
    pub fn evaluate(self, progress: f32) -> IconLayerTransform {
        if self.is_static() || !progress.is_finite() {
            return IconLayerTransform::IDENTITY;
        }
        let p = progress.clamp(0.0, 1.0);
        if p <= 0.0 {
            return IconLayerTransform::IDENTITY;
        }
        let offset = self.phase_offset.clamp(0.0, 0.5);
        let local_u = if offset > 0.0 {
            if p <= offset {
                return IconLayerTransform::IDENTITY;
            }
            ((p - offset) / (1.0 - offset)).clamp(0.0, 1.0)
        } else {
            p
        };
        let w = self.waveform.sample(local_u);
        if w.abs() <= IconLayerTransform::IDENTITY_EPSILON {
            return IconLayerTransform::IDENTITY;
        }
        IconLayerTransform {
            translate: Vec2::new(self.translate_peak.x * w, self.translate_peak.y * w),
            rotation_rad: self.rotation_peak_rad * w,
            scale_xy: Vec2::new(
                1.0 + self.scale_delta_peak.x * w,
                1.0 + self.scale_delta_peak.y * w,
            ),
            pivot: self.pivot,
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
                IconLayer::new(
                    IconLayerSource::Path(spec.path.to_path_source()),
                    spec.color,
                )
                .with_transform(spec.motion.evaluate(progress))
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

    /// 设置子层不透明度（钳制至 `0.0..=1.0`）。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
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
}

/// 面向 Facade 开放的受限声明式自定义多图层刚体 Rig（Spec #1918 / 裁决 #1913 Q5）。
///
/// 仅支持有限静态图层列表（上限 `MAX_LAYERS = 8`）与有界刚体轨迹参数，
/// 不包含任何函数指针、闭包回调或无界循环构造入口；运行时仍受槽位档位与策略硬钳制。
#[derive(Clone, Debug, PartialEq)]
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

    /// 返回只读子层切片。
    #[must_use]
    pub fn layers(&self) -> &[CustomIconRigLayer] {
        &self.layers
    }

    /// 在归一化进度 `progress ∈ [0.0, 1.0]` 上纯声明式求值为 `LayeredIconSource`。
    ///
    /// 严格保持静态光栅布局基线（`offset`/`scale`）不变，仅写入动态 `transform`。
    #[must_use]
    pub fn evaluate(&self, progress: f32) -> LayeredIconSource {
        let layers = self
            .layers
            .iter()
            .map(|layer| {
                IconLayer::new(layer.source.clone(), layer.color)
                    .with_opacity(layer.opacity)
                    .with_offset(layer.offset)
                    .with_scale(layer.scale)
                    .with_transform(layer.motion.evaluate(progress))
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
            motion: RigLayerMotion {
                translate_peak: Vec2::new(0.0, 0.1125),
                rotation_peak_rad: 0.0,
                scale_delta_peak: Vec2::ZERO,
                pivot: Vec2::new(0.325, 0.5),
                phase_offset: 0.0,
                waveform: RigWaveform::PingPong,
            },
        },
        RigLayerSpec {
            name: "up_arrow",
            path: RigLayerPathSpec::stroke("M13.5 16V4M11 6.5L13.5 4L16 6.5"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion {
                translate_peak: Vec2::new(0.0, -0.1125),
                rotation_peak_rad: 0.0,
                scale_delta_peak: Vec2::ZERO,
                pivot: Vec2::new(0.675, 0.5),
                phase_offset: 0.12,
                waveform: RigWaveform::PingPong,
            },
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
            motion: RigLayerMotion {
                translate_peak: Vec2::new(0.0, -0.1125),
                rotation_peak_rad: 0.0,
                scale_delta_peak: Vec2::ZERO,
                pivot: Vec2::new(0.325, 0.5),
                phase_offset: 0.0,
                waveform: RigWaveform::PingPong,
            },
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
            motion: RigLayerMotion {
                translate_peak: Vec2::new(0.0, 0.1125),
                rotation_peak_rad: 0.0,
                scale_delta_peak: Vec2::ZERO,
                pivot: Vec2::new(0.325, 0.5),
                phase_offset: 0.0,
                waveform: RigWaveform::PingPong,
            },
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
            motion: RigLayerMotion {
                translate_peak: Vec2::ZERO,
                rotation_peak_rad: deg_to_rad(12.0),
                scale_delta_peak: Vec2::ZERO,
                pivot: Vec2::new(0.5, 0.15),
                phase_offset: 0.0,
                waveform: RigWaveform::DampedSwing,
            },
        },
        RigLayerSpec {
            name: "clapper",
            path: RigLayerPathSpec::stroke("M8.5 16A1.7 1.7 0 0 0 11.5 16"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion {
                translate_peak: Vec2::ZERO,
                rotation_peak_rad: deg_to_rad(18.0),
                scale_delta_peak: Vec2::ZERO,
                pivot: Vec2::new(0.5, 0.15),
                phase_offset: 0.14,
                waveform: RigWaveform::DampedSwing,
            },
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
            motion: RigLayerMotion {
                translate_peak: Vec2::new(0.0, -0.05),
                rotation_peak_rad: deg_to_rad(14.0),
                scale_delta_peak: Vec2::ZERO,
                pivot: Vec2::new(0.78, 0.25),
                phase_offset: 0.0,
                waveform: RigWaveform::PingPong,
            },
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
            motion: RigLayerMotion {
                translate_peak: Vec2::new(0.06, 0.06),
                rotation_peak_rad: deg_to_rad(10.0),
                scale_delta_peak: Vec2::ZERO,
                pivot: Vec2::new(0.44, 0.44),
                phase_offset: 0.0,
                waveform: RigWaveform::PingPong,
            },
        },
        RigLayerSpec {
            name: "handle",
            path: RigLayerPathSpec::stroke("M13.2 13.2L17 17"),
            color: IconLayerColor::Foreground,
            motion: RigLayerMotion {
                translate_peak: Vec2::new(0.06, 0.06),
                rotation_peak_rad: deg_to_rad(10.0),
                scale_delta_peak: Vec2::ZERO,
                pivot: Vec2::new(0.44, 0.44),
                phase_offset: 0.0,
                waveform: RigWaveform::PingPong,
            },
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
            motion: RigLayerMotion {
                translate_peak: Vec2::ZERO,
                rotation_peak_rad: deg_to_rad(25.0),
                scale_delta_peak: Vec2::ZERO,
                pivot: Vec2::new(0.5, 0.5),
                phase_offset: 0.0,
                waveform: RigWaveform::PingPong,
            },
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
                    RigLayerMotion {
                        translate_peak: Vec2::new(0.0, -0.08),
                        rotation_peak_rad: 0.0,
                        scale_delta_peak: Vec2::ZERO,
                        pivot: Vec2::new(0.5, 0.5),
                        phase_offset: 0.0,
                        waveform: RigWaveform::PingPong,
                    }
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
}
