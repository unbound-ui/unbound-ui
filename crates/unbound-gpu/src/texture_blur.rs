//! 外部纹理与视频表面零拷贝 GPU 高斯模糊参数、Dual-Kawase 规划器与槽位复用跟踪器。
//!
//! 本模块复用 `unbound-gpu` 现有 Dual-Kawase 计算管线（`blur_down.comp` / `blur_up.comp`）范式，
//! 为任意外部纹理槽位与视频表面提供：
//!
//! * [`TextureBlurParams`]：模糊半径与暗化层叠加参数契约；`radius <= 0.0` 时零拷贝直通原纹理；
//! * [`TextureBlurPlan`]：按连续半径自动推导 Dual-Kawase 迭代轮数、金字塔层级尺寸与每步偏移权重；
//! * [`TextureBlurSlotTracker`]：跟踪源纹理槽位与模糊输出槽位映射，确保视频表面逐帧更新时直接复用
//!   同一份 GPU 显存纹理，避免重复分配与 CPU 回读。

use std::collections::HashMap;

use crate::data::pack_rgba8;

/// 默认允许的最大逻辑像素模糊半径上限。
pub const DEFAULT_MAX_BLUR_RADIUS: f32 = 128.0;

/// 复用现有 `blur_sets[0..12]` 描述符池的最大 Dual-Kawase 迭代轮数（每轮最多 4 步，共 12 步）。
pub const MAX_KAWASE_ROUNDS: u32 = 3;

/// 单轮启用双级金字塔（half + quarter）所需的最小源纹理边长（像素）。
pub const MIN_TWO_LEVEL_EXTENT: u32 = 8;

/// 图集子区域零拷贝模糊缓存默认最大常驻槽位数（超出按 LRU 淘汰旧子区域输出槽位）。
pub const MAX_SUB_REGION_BLUR_SLOTS: usize = 8;

fn normalize_uv_bits(value: f32) -> u32 {
    let cleaned = if value == 0.0 || !value.is_finite() {
        0.0
    } else {
        value
    };
    cleaned.to_bits()
}

/// 将模糊半径归一化并按 `0.01` 逻辑像素步进量化（`0..=12800`），避免浮点微抖导致缓存键抖动。
#[must_use]
pub fn quantize_blur_radius(radius: f32) -> u32 {
    let clamped = if radius.is_finite() {
        radius.clamp(0.0, DEFAULT_MAX_BLUR_RADIUS)
    } else {
        0.0
    };
    (clamped * 100.0).round() as u32
}

/// 零拷贝纹理模糊输出分辨率与金字塔抗混叠质量档位。
///
/// 默认档位为 [`Self::Low`]（`512px`），保持既有非视频调用方的显存开销；
/// 高分辨率动态源可显式切换至 [`Self::Medium`] 或 [`Self::High`]，输出尺寸始终按源尺寸
/// 等比钳制，不会放大低分辨率源图。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BlurQualityTier {
    /// 超低档位：输出长边上限 `256px`。
    UltraLow,
    /// 低档位（默认）：输出长边上限 `512px`。
    #[default]
    Low,
    /// 中档位：输出长边上限 `1024px`。
    Medium,
    /// 高档位：输出长边上限 `1920px`，并收敛降采样策略与采样偏移以抑制动态边缘混叠。
    High,
}

impl BlurQualityTier {
    /// 返回当前档位允许的模糊输出纹理最大长边像素数。
    #[must_use]
    pub const fn max_output_extent(self) -> u32 {
        match self {
            Self::UltraLow => 256,
            Self::Low => 512,
            Self::Medium => 1024,
            Self::High => 1920,
        }
    }

    /// 是否为高画质低混叠档位（[`Self::Medium`] 或 [`Self::High`]）。
    #[must_use]
    pub const fn is_low_aliasing(self) -> bool {
        matches!(self, Self::Medium | Self::High)
    }
}

/// 零拷贝模糊源纹理缓存键：区分源纹理槽位、图集页内归一化 UV 子区域、量化模糊半径与质量档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureBlurSourceKey {
    /// 源纹理 Bindless 槽位索引。
    pub source_slot: u32,
    /// 归一化源区域 `[u, v, w, h]` 的 IEEE-754 位模式（`-0.0` 已归一化为 `0.0`）。
    pub uv_rect_bits: [u32; 4],
    /// 归一化并按 `0.01` 逻辑像素量化后的模糊半径（`0` 表示未指定半径或直通）。
    pub radius_centipx: u32,
    /// 零拷贝模糊质量档位（避免不同输出上限或抗混叠规划彼此命中陈旧缓存）。
    pub quality_tier: BlurQualityTier,
}

impl TextureBlurSourceKey {
    /// 全幅归一化 UV 矩形常量 `[0.0, 0.0, 1.0, 1.0]`。
    pub const FULL_UV_RECT: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    /// 构造整张纹理（全幅 `[0.0, 0.0, 1.0, 1.0]`）对应的默认模糊缓存键（`radius_centipx = 0`，[`BlurQualityTier::Low`]）。
    #[must_use]
    pub fn full(source_slot: u32) -> Self {
        Self::full_with_radius_and_tier(source_slot, 0.0, BlurQualityTier::Low)
    }

    /// 构造整张纹理（全幅 `[0.0, 0.0, 1.0, 1.0]`）及指定模糊半径对应的缓存键（默认 [`BlurQualityTier::Low`]）。
    #[must_use]
    pub fn full_with_radius(source_slot: u32, radius: f32) -> Self {
        Self::full_with_radius_and_tier(source_slot, radius, BlurQualityTier::Low)
    }

    /// 构造整张纹理、指定模糊半径与质量档位对应的缓存键。
    #[must_use]
    pub fn full_with_radius_and_tier(
        source_slot: u32,
        radius: f32,
        quality_tier: BlurQualityTier,
    ) -> Self {
        Self {
            source_slot,
            uv_rect_bits: Self::FULL_UV_RECT.map(f32::to_bits),
            radius_centipx: quantize_blur_radius(radius),
            quality_tier,
        }
    }

    /// 构造指定图集子区域对应的默认模糊缓存键（自动将 `-0.0` 与非有限值归一化为 `0.0`）。
    #[must_use]
    pub fn sub_rect(source_slot: u32, uv_rect: [f32; 4]) -> Self {
        Self::sub_rect_with_radius_and_tier(source_slot, uv_rect, 0.0, BlurQualityTier::Low)
    }

    /// 构造指定图集子区域及模糊半径对应的缓存键（自动将 `-0.0` 与非有限值归一化为 `0.0`）。
    #[must_use]
    pub fn sub_rect_with_radius(source_slot: u32, uv_rect: [f32; 4], radius: f32) -> Self {
        Self::sub_rect_with_radius_and_tier(source_slot, uv_rect, radius, BlurQualityTier::Low)
    }

    /// 构造指定图集子区域、模糊半径及质量档位对应的缓存键。
    #[must_use]
    pub fn sub_rect_with_radius_and_tier(
        source_slot: u32,
        uv_rect: [f32; 4],
        radius: f32,
        quality_tier: BlurQualityTier,
    ) -> Self {
        Self {
            source_slot,
            uv_rect_bits: uv_rect.map(normalize_uv_bits),
            radius_centipx: quantize_blur_radius(radius),
            quality_tier,
        }
    }

    /// 附带量化模糊半径返回新的缓存键。
    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius_centipx = quantize_blur_radius(radius);
        self
    }

    /// 附带质量档位返回新的缓存键。
    #[must_use]
    pub const fn with_quality_tier(mut self, quality_tier: BlurQualityTier) -> Self {
        self.quality_tier = quality_tier;
        self
    }

    /// 当前键是否指向全幅 `[0.0, 0.0, 1.0, 1.0]` 源纹理。
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.uv_rect_bits == Self::FULL_UV_RECT.map(f32::to_bits)
    }

    /// 还原归一化源区域 `[u, v, w, h]`。
    #[must_use]
    pub fn uv_rect(&self) -> [f32; 4] {
        self.uv_rect_bits.map(f32::from_bits)
    }

    /// 还原量化后的逻辑像素模糊半径。
    #[must_use]
    pub fn radius(&self) -> f32 {
        self.radius_centipx as f32 / 100.0
    }
}

/// 外部纹理与视频表面的 GPU 高斯模糊及暗化叠加参数。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextureBlurParams {
    /// 逻辑像素模糊半径；`<= 0.0` 时零拷贝直通原纹理（不执行降采样与模糊计算）。
    pub radius: f32,
    /// 叠加在模糊结果之上的暗化层不透明度（归一化至 `0.0..=1.0`；`<= 0.0` 表示不暗化）。
    pub darken_alpha: f32,
    /// 暗化层 RGBA8 颜色（默认纯黑 `[0, 0, 0, 255]`）。
    pub darken_color: [u8; 4],
    /// 零拷贝模糊质量档位（默认 [`BlurQualityTier::Low`]，即 `512px` 输出长边上限）。
    pub quality_tier: BlurQualityTier,
}

impl Default for TextureBlurParams {
    fn default() -> Self {
        Self::NONE
    }
}

impl TextureBlurParams {
    /// 禁用模糊与暗化（零拷贝直通原纹理）。
    pub const NONE: Self = Self {
        radius: 0.0,
        darken_alpha: 0.0,
        darken_color: [0, 0, 0, 255],
        quality_tier: BlurQualityTier::Low,
    };

    /// 以指定模糊半径构造参数，默认无暗化叠加且质量档位为 [`BlurQualityTier::Low`]。
    #[must_use]
    pub const fn new(radius: f32) -> Self {
        Self {
            radius,
            darken_alpha: 0.0,
            darken_color: [0, 0, 0, 255],
            quality_tier: BlurQualityTier::Low,
        }
    }

    /// 设置暗化层不透明度与 RGBA8 颜色。
    #[must_use]
    pub const fn with_darken(mut self, alpha: f32, color: [u8; 4]) -> Self {
        self.darken_alpha = alpha;
        self.darken_color = color;
        self
    }

    /// 仅设置暗化层不透明度（保留当前暗化颜色）。
    #[must_use]
    pub const fn with_darken_alpha(mut self, alpha: f32) -> Self {
        self.darken_alpha = alpha;
        self
    }

    /// 仅设置暗化层 RGBA8 颜色（保留当前暗化不透明度）。
    #[must_use]
    pub const fn with_darken_color(mut self, color: [u8; 4]) -> Self {
        self.darken_color = color;
        self
    }

    /// 设置零拷贝模糊质量档位。
    #[must_use]
    pub const fn with_quality_tier(mut self, quality_tier: BlurQualityTier) -> Self {
        self.quality_tier = quality_tier;
        self
    }

    /// 返回当前参数允许的最大模糊输出长边像素数。
    #[must_use]
    pub const fn max_output_extent(self) -> u32 {
        self.quality_tier.max_output_extent()
    }

    /// 返回清理非有限值与越界值后的归一化参数。
    #[must_use]
    pub fn normalized(self) -> Self {
        let radius = if self.radius.is_finite() {
            self.radius.clamp(0.0, DEFAULT_MAX_BLUR_RADIUS)
        } else {
            0.0
        };
        let darken_alpha = if self.darken_alpha.is_finite() {
            self.darken_alpha.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            radius,
            darken_alpha,
            darken_color: self.darken_color,
            quality_tier: self.quality_tier,
        }
    }

    /// 当归一化模糊半径 `<= 0.0` 时返回 `true`，表示可零拷贝直通原纹理。
    #[must_use]
    pub fn is_passthrough(self) -> bool {
        self.normalized().radius <= 0.0
    }

    /// 计算结合 `darken_alpha` 与 `darken_color[3]` 后的实际暗化不透明度（`0.0..=1.0`）。
    #[must_use]
    pub fn effective_darken_alpha(self) -> f32 {
        let norm = self.normalized();
        let color_alpha = f32::from(norm.darken_color[3]) / 255.0;
        (norm.darken_alpha * color_alpha).clamp(0.0, 1.0)
    }

    /// 是否需要叠加可见暗化层。
    #[must_use]
    pub fn has_darken(self) -> bool {
        self.effective_darken_alpha() > 1e-4
    }

    /// 将有效暗化层颜色打包为直通 RGBA8 `u32`（`0xRRGGBBAA`），供图元直接着色使用。
    #[must_use]
    pub fn effective_darken_rgba_u32(self) -> u32 {
        let norm = self.normalized();
        let alpha_u8 = (self.effective_darken_alpha() * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        pack_rgba8([
            norm.darken_color[0],
            norm.darken_color[1],
            norm.darken_color[2],
            alpha_u8,
        ])
    }

    /// 在 CPU 上对单个 RGBA8 像素执行源上暗化层（source-over）参考混合，供无头校验与测试使用。
    #[must_use]
    pub fn apply_darken_rgba8(self, src: [u8; 4]) -> [u8; 4] {
        let a = self.effective_darken_alpha();
        if a <= 0.0 {
            return src;
        }
        let inv = 1.0 - a;
        let blend = |dst: u8, over: u8| -> u8 {
            (f32::from(dst) * inv + f32::from(over) * a)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        [
            blend(src[0], self.darken_color[0]),
            blend(src[1], self.darken_color[1]),
            blend(src[2], self.darken_color[2]),
            src[3],
        ]
    }
}

/// Dual-Kawase 模糊链路中的单个计算阶段类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KawasePassKind {
    /// 降采样阶段（对应 `blur_down.comp`）。
    Downsample,
    /// 升采样阶段（对应 `blur_up.comp`）。
    Upsample,
}

/// Dual-Kawase 模糊链路中的单步调度描述。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct KawasePassStep {
    /// 阶段类型（降采样或升采样）。
    pub kind: KawasePassKind,
    /// 当前步骤使用的 `blur_sets` 描述符集索引（`0..12`）。
    pub descriptor_set_index: usize,
    /// 当前步骤源图像尺寸（像素）。
    pub src_size: (u32, u32),
    /// 当前步骤目标存储图像尺寸（像素）。
    pub dst_size: (u32, u32),
    /// 传给 `BlurPush.radius` 的连续缩放偏移权重。
    pub offset_radius: f32,
    /// 当前金字塔层级迭代编号（`0` 为 half 层级，`1` 为 quarter 层级）。
    pub iteration: u32,
}

/// 面向单张外部纹理或视频表面的零拷贝 Dual-Kawase 模糊执行计划。
#[derive(Clone, Debug, PartialEq)]
pub struct TextureBlurPlan {
    /// 为 `true` 时表示零拷贝直通原纹理，不分配中间显存且不调度计算着色器。
    pub passthrough: bool,
    /// 源纹理像素尺寸。
    pub source_size: (u32, u32),
    /// 半分辨率中间纹理尺寸。
    pub half_size: (u32, u32),
    /// 可选四分之一分辨率中间纹理尺寸（启用双级金字塔时为 `Some`）。
    pub quarter_size: Option<(u32, u32)>,
    /// Dual-Kawase 迭代轮数（直通时为 `0`，模糊时为 `1..=MAX_KAWASE_ROUNDS`）。
    pub rounds: u32,
    /// 是否启用 half + quarter 双级金字塔。
    pub use_two_levels: bool,
    /// 基础每步连续采样偏移权重。
    pub step_radius: f32,
    /// 按执行顺序排列的全部降采/升采步骤。
    pub steps: Vec<KawasePassStep>,
    /// 归一化后的有效暗化层不透明度。
    pub darken_alpha: f32,
    /// 暗化层 RGBA8 颜色。
    pub darken_color: [u8; 4],
    /// 生成该计划时使用的质量档位。
    pub quality_tier: BlurQualityTier,
}

impl TextureBlurPlan {
    /// 依据源纹理像素尺寸与 [`TextureBlurParams`] 计算确定性 Dual-Kawase 执行计划。
    #[must_use]
    pub fn compute(source_width: u32, source_height: u32, params: TextureBlurParams) -> Self {
        let norm = params.normalized();
        let darken_alpha = norm.effective_darken_alpha();
        if source_width == 0 || source_height == 0 || norm.radius <= 0.0 {
            return Self {
                passthrough: true,
                source_size: (source_width, source_height),
                half_size: (source_width.max(1), source_height.max(1)),
                quarter_size: None,
                rounds: 0,
                use_two_levels: false,
                step_radius: 0.0,
                steps: Vec::new(),
                darken_alpha,
                darken_color: norm.darken_color,
                quality_tier: norm.quality_tier,
            };
        }

        let r = norm.radius;
        let can_two_levels =
            source_width >= MIN_TWO_LEVEL_EXTENT && source_height >= MIN_TWO_LEVEL_EXTENT;
        let source_size = (source_width, source_height);
        let half_res = ((source_width / 2).max(1), (source_height / 2).max(1));
        // 连续半径分段映射：
        // - 微弱模糊（<= 4.0）：保持全分辨率 1 轮轻量柔化与亚像素偏移，避免小半径一上来就因降采样而过糊；
        // - 轻中模糊（4.0..=18.0）：半分辨率 1 轮平滑过渡；
        // - 中高模糊（18.0..=48.0）：2 轮金字塔拉开中段层次（High 档位收敛为单级半分辨率抑制时间混叠）；
        // - 重度模糊（> 48.0）：3 轮双级金字塔持续扩展大范围散焦光晕，High/Medium 收敛采样偏移上限。
        let (rounds, use_two_levels, half_size, step_radius) = match norm.quality_tier {
            BlurQualityTier::High => {
                if r <= 4.0 {
                    (1, false, source_size, (r * 0.25).clamp(0.08, 1.0))
                } else if r <= 18.0 {
                    (1, false, half_res, (0.35 + (r - 4.0) * 0.07).min(1.35))
                } else if r <= 48.0 {
                    (2, false, half_res, (0.70 + (r - 18.0) * 0.022).min(1.35))
                } else {
                    (
                        MAX_KAWASE_ROUNDS,
                        can_two_levels,
                        half_res,
                        (0.95 + (r - 48.0) * 0.005).min(1.35),
                    )
                }
            }
            BlurQualityTier::Medium => {
                if r <= 4.0 {
                    (1, false, source_size, (r * 0.25).clamp(0.08, 1.0))
                } else if r <= 18.0 {
                    (1, false, half_res, (0.35 + (r - 4.0) * 0.08).min(1.35))
                } else if r <= 48.0 {
                    (
                        2,
                        can_two_levels,
                        half_res,
                        (0.65 + (r - 18.0) * 0.023).min(1.35),
                    )
                } else {
                    (
                        MAX_KAWASE_ROUNDS,
                        can_two_levels,
                        half_res,
                        (1.05 + (r - 48.0) * 0.004).min(1.45),
                    )
                }
            }
            BlurQualityTier::Low | BlurQualityTier::UltraLow => {
                if r <= 4.0 {
                    (1, false, source_size, (r * 0.25).clamp(0.08, 1.0))
                } else if r <= 18.0 {
                    (1, false, half_res, 0.35 + (r - 4.0) * 0.14)
                } else if r <= 48.0 {
                    (2, can_two_levels, half_res, 0.75 + (r - 18.0) * 0.075)
                } else {
                    (
                        MAX_KAWASE_ROUNDS,
                        can_two_levels,
                        half_res,
                        1.6 + (r - 48.0) * 0.075,
                    )
                }
            }
        };
        let quarter_size =
            use_two_levels.then_some(((source_width / 4).max(1), (source_height / 4).max(1)));

        let steps_per_round = if use_two_levels { 4 } else { 2 };
        let mut steps = Vec::with_capacity((rounds as usize) * steps_per_round);
        for round in 0..rounds {
            let base = (round as usize) * 4;
            // 随着轮次推进微调采样核偏移，衰减高频棋盘格伪影；
            // 高画质档位收敛单步偏移上限，避免动态视频边缘跨纹素欠采样产生闪烁。
            let round_offset = if norm.quality_tier.is_low_aliasing() {
                (step_radius * (1.0 + round as f32 * 0.10)).min(1.75)
            } else {
                step_radius * (1.0 + round as f32 * 0.15)
            };
            steps.push(KawasePassStep {
                kind: KawasePassKind::Downsample,
                descriptor_set_index: base,
                src_size: source_size,
                dst_size: half_size,
                offset_radius: round_offset,
                iteration: 0,
            });
            if let Some(q_size) = quarter_size {
                steps.push(KawasePassStep {
                    kind: KawasePassKind::Downsample,
                    descriptor_set_index: base + 1,
                    src_size: half_size,
                    dst_size: q_size,
                    offset_radius: round_offset,
                    iteration: 1,
                });
                steps.push(KawasePassStep {
                    kind: KawasePassKind::Upsample,
                    descriptor_set_index: base + 2,
                    src_size: q_size,
                    dst_size: half_size,
                    offset_radius: round_offset,
                    iteration: 1,
                });
                steps.push(KawasePassStep {
                    kind: KawasePassKind::Upsample,
                    descriptor_set_index: base + 3,
                    src_size: half_size,
                    dst_size: source_size,
                    offset_radius: round_offset,
                    iteration: 0,
                });
            } else {
                steps.push(KawasePassStep {
                    kind: KawasePassKind::Upsample,
                    descriptor_set_index: base + 1,
                    src_size: half_size,
                    dst_size: source_size,
                    offset_radius: round_offset,
                    iteration: 0,
                });
            }
        }

        Self {
            passthrough: false,
            source_size,
            half_size,
            quarter_size,
            rounds,
            use_two_levels,
            step_radius,
            steps,
            darken_alpha,
            darken_color: norm.darken_color,
            quality_tier: norm.quality_tier,
        }
    }
}

/// 零拷贝模糊目标同步决策结果。
#[derive(Clone, Debug, PartialEq)]
pub enum TextureBlurSyncDecision {
    /// `radius <= 0.0` 时零拷贝直通原纹理槽位，无需调度模糊 Pass。
    Passthrough {
        /// 直接供采样使用的源 Bindless 纹理槽位。
        source_slot: u32,
    },
    /// 源代次、尺寸与模糊参数均未变化，直接复用缓存的模糊输出槽位。
    Cached {
        /// 已同步的最新模糊输出 Bindless 纹理槽位。
        output_slot: u32,
    },
    /// 视频帧或源纹理原地更新：复用同一份 GPU 显存纹理槽位执行零拷贝模糊刷新。
    ReuseAndBlur {
        /// 原地复用的模糊输出 Bindless 纹理槽位。
        output_slot: u32,
        /// 本次需要调度的 Dual-Kawase 执行计划。
        plan: TextureBlurPlan,
    },
    /// 首次请求模糊或源尺寸发生变化：需要分配新输出纹理槽位并执行模糊。
    AllocateAndBlur {
        /// 若存在旧尺寸的输出槽位，交由调用方延迟销毁。
        stale_output_slot: Option<u32>,
        /// 本次需要调度的 Dual-Kawase 执行计划。
        plan: TextureBlurPlan,
    },
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct BlurredSlotEntry {
    output_slot: u32,
    width: u32,
    height: u32,
    source_generation: u64,
    params: TextureBlurParams,
    last_used_seq: u64,
}

/// 源纹理槽位（及图集子区域）与模糊输出槽位映射跟踪器。
///
/// 当外部纹理或 `VideoSurfaceHandle` 对应的 GPU 槽位逐帧原地更新（`source_generation` 递增）时，
/// 跟踪器自动决定原地复用同一份模糊输出 GPU 显存纹理，实现零重新分配、零拷贝同步；
/// 针对图集子区域提供有界 LRU 淘汰机制，避免外部模糊输出槽位无限增长。
#[derive(Debug)]
pub struct TextureBlurSlotTracker {
    entries: HashMap<TextureBlurSourceKey, BlurredSlotEntry>,
    sub_region_limit: usize,
    access_seq: u64,
}

impl Default for TextureBlurSlotTracker {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            sub_region_limit: MAX_SUB_REGION_BLUR_SLOTS,
            access_seq: 0,
        }
    }
}

impl TextureBlurSlotTracker {
    /// 创建空的模糊槽位跟踪器（默认子区域上限为 [`MAX_SUB_REGION_BLUR_SLOTS`]）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 自定义图集子区域 LRU 缓存上限（最小为 `1`）。
    #[must_use]
    pub fn with_sub_region_limit(mut self, limit: usize) -> Self {
        self.sub_region_limit = limit.max(1);
        self
    }

    /// 评估指定全幅源槽位在当前帧的零拷贝同步决策。
    #[must_use]
    pub fn evaluate(
        &self,
        source_slot: u32,
        width: u32,
        height: u32,
        source_generation: u64,
        params: TextureBlurParams,
    ) -> TextureBlurSyncDecision {
        self.evaluate_region(
            TextureBlurSourceKey::full_with_radius_and_tier(
                source_slot,
                params.radius,
                params.quality_tier,
            ),
            width,
            height,
            source_generation,
            params,
        )
    }

    /// 评估指定源槽位及图集子区域键在当前帧的零拷贝同步决策。
    #[must_use]
    pub fn evaluate_region(
        &self,
        key: TextureBlurSourceKey,
        width: u32,
        height: u32,
        source_generation: u64,
        params: TextureBlurParams,
    ) -> TextureBlurSyncDecision {
        let norm = params.normalized();
        let plan = TextureBlurPlan::compute(width, height, norm);
        if plan.passthrough {
            return TextureBlurSyncDecision::Passthrough {
                source_slot: key.source_slot,
            };
        }
        if let Some(entry) = self.entries.get(&key) {
            if entry.width == width && entry.height == height {
                if entry.source_generation == source_generation
                    && quantize_blur_radius(entry.params.radius)
                        == quantize_blur_radius(norm.radius)
                    && entry.params.quality_tier == norm.quality_tier
                {
                    return TextureBlurSyncDecision::Cached {
                        output_slot: entry.output_slot,
                    };
                }
                return TextureBlurSyncDecision::ReuseAndBlur {
                    output_slot: entry.output_slot,
                    plan,
                };
            }
            return TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: Some(entry.output_slot),
                plan,
            };
        }
        TextureBlurSyncDecision::AllocateAndBlur {
            stale_output_slot: None,
            plan,
        }
    }

    /// 刷新已缓存条目的最近使用序号，避免活跃子区域被 LRU 误淘汰。
    pub fn touch_region(&mut self, key: TextureBlurSourceKey) {
        self.access_seq = self.access_seq.saturating_add(1);
        let seq = self.access_seq;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used_seq = seq;
        }
    }

    /// 在 GPU 模糊 Pass 成功提交后记录全幅源槽位与输出槽位的同步状态。
    pub fn commit(
        &mut self,
        source_slot: u32,
        output_slot: u32,
        width: u32,
        height: u32,
        source_generation: u64,
        params: TextureBlurParams,
    ) {
        let _ = self.commit_region(
            TextureBlurSourceKey::full_with_radius_and_tier(
                source_slot,
                params.radius,
                params.quality_tier,
            ),
            output_slot,
            width,
            height,
            source_generation,
            params,
        );
    }

    /// 在 GPU 模糊 Pass 成功提交后记录源子区域与输出槽位的同步状态。
    ///
    /// 若子区域缓存数量超过 `sub_region_limit`，按 LRU 淘汰最久未使用的子区域并返回
    /// 被淘汰的 `(key, output_slot)` 列表供调用方释放外部输出纹理槽位。
    pub fn commit_region(
        &mut self,
        key: TextureBlurSourceKey,
        output_slot: u32,
        width: u32,
        height: u32,
        source_generation: u64,
        params: TextureBlurParams,
    ) -> Vec<(TextureBlurSourceKey, u32)> {
        self.access_seq = self.access_seq.saturating_add(1);
        let seq = self.access_seq;
        self.entries.insert(
            key,
            BlurredSlotEntry {
                output_slot,
                width,
                height,
                source_generation,
                params: params.normalized(),
                last_used_seq: seq,
            },
        );
        if key.is_full() {
            return Vec::new();
        }
        let mut evicted = Vec::new();
        while self.sub_region_len() > self.sub_region_limit {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| !k.is_full() && **k != key)
                .min_by_key(|(_, entry)| entry.last_used_seq)
                .map(|(k, _)| *k);
            let Some(victim_key) = victim else {
                break;
            };
            if let Some(removed) = self.entries.remove(&victim_key) {
                evicted.push((victim_key, removed.output_slot));
            }
        }
        evicted
    }

    /// 查询全幅源槽位当前绑定的模糊输出槽位（存在多半径/多档位时返回最近使用的全幅条目）。
    #[must_use]
    pub fn output_slot_for(&self, source_slot: u32) -> Option<u32> {
        self.entries
            .iter()
            .filter(|(k, _)| k.source_slot == source_slot && k.is_full())
            .max_by_key(|(_, entry)| entry.last_used_seq)
            .map(|(_, entry)| entry.output_slot)
    }

    /// 按源槽位查询上一有效模糊输出槽位（在质量档位切换或半径重算尚未提交前保留旧槽位）。
    ///
    /// 优先返回最近使用的全幅条目；若无全幅条目，则退回该源槽位最近使用的任意有效模糊条目。
    #[must_use]
    pub fn previous_output_slot_for(&self, source_slot: u32) -> Option<u32> {
        self.output_slot_for(source_slot).or_else(|| {
            self.entries
                .iter()
                .filter(|(k, _)| k.source_slot == source_slot)
                .max_by_key(|(_, entry)| entry.last_used_seq)
                .map(|(_, entry)| entry.output_slot)
        })
    }

    /// 按指定模糊半径查询全幅源槽位当前绑定的模糊输出槽位（默认 [`BlurQualityTier::Low`]）。
    #[must_use]
    pub fn output_slot_for_radius(&self, source_slot: u32, radius: f32) -> Option<u32> {
        self.output_slot_for_radius_and_tier(source_slot, radius, BlurQualityTier::Low)
    }

    /// 按指定模糊半径与质量档位查询全幅源槽位当前绑定的模糊输出槽位。
    #[must_use]
    pub fn output_slot_for_radius_and_tier(
        &self,
        source_slot: u32,
        radius: f32,
        quality_tier: BlurQualityTier,
    ) -> Option<u32> {
        self.output_slot_for_region(TextureBlurSourceKey::full_with_radius_and_tier(
            source_slot,
            radius,
            quality_tier,
        ))
    }

    /// 查询指定源子区域键当前绑定的模糊输出槽位。
    #[must_use]
    pub fn output_slot_for_region(&self, key: TextureBlurSourceKey) -> Option<u32> {
        self.entries.get(&key).map(|entry| entry.output_slot)
    }

    /// 移除指定全幅源槽位的一条映射并返回需要延迟销毁的模糊输出槽位；
    /// 若同一源槽位存在多半径或子区域缓存，请使用 [`Self::remove_all_for_source`]。
    pub fn remove_source(&mut self, source_slot: u32) -> Option<u32> {
        let victim = self
            .entries
            .iter()
            .filter(|(k, _)| k.source_slot == source_slot && k.is_full())
            .max_by_key(|(_, entry)| entry.last_used_seq)
            .map(|(k, _)| *k)?;
        self.entries.remove(&victim).map(|entry| entry.output_slot)
    }

    /// 移除指定源槽位下的全部全幅及子区域映射，并返回全部待销毁的模糊输出槽位。
    pub fn remove_all_for_source(&mut self, source_slot: u32) -> Vec<u32> {
        let keys: Vec<TextureBlurSourceKey> = self
            .entries
            .keys()
            .copied()
            .filter(|k| k.source_slot == source_slot)
            .collect();
        let mut removed = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some(entry) = self.entries.remove(&key) {
                removed.push(entry.output_slot);
            }
        }
        removed
    }

    /// 当前活跃的子区域模糊输出槽位数量。
    #[must_use]
    pub fn sub_region_len(&self) -> usize {
        self.entries.keys().filter(|k| !k.is_full()).count()
    }

    /// 当前活跃的模糊输出槽位映射数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 是否不存在任何模糊输出槽位映射。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_and_non_positive_radius_is_passthrough() {
        assert!(TextureBlurParams::NONE.is_passthrough());
        assert!(TextureBlurParams::new(0.0).is_passthrough());
        assert!(TextureBlurParams::new(-12.5).is_passthrough());
        assert!(TextureBlurParams::new(f32::NAN).is_passthrough());
        assert!(TextureBlurParams::new(f32::INFINITY).is_passthrough());

        let plan = TextureBlurPlan::compute(1920, 1080, TextureBlurParams::new(0.0));
        assert!(plan.passthrough);
        assert_eq!(plan.rounds, 0);
        assert!(plan.steps.is_empty());
        assert_eq!(plan.quarter_size, None);
    }

    #[test]
    fn continuous_radius_scales_rounds_and_step_weights_monotonically() {
        let gentle = TextureBlurPlan::compute(1280, 720, TextureBlurParams::new(1.0));
        assert!(!gentle.passthrough);
        assert_eq!(gentle.rounds, 1);
        assert!(!gentle.use_two_levels);
        assert_eq!(gentle.steps.len(), 2);
        assert_eq!(gentle.half_size, (1280, 720));
        assert_eq!(gentle.quarter_size, None);
        assert!(gentle.step_radius < 0.5);

        let small = TextureBlurPlan::compute(1280, 720, TextureBlurParams::new(8.0));
        assert!(!small.passthrough);
        assert_eq!(small.rounds, 1);
        assert!(!small.use_two_levels);
        assert_eq!(small.steps.len(), 2);
        assert_eq!(small.half_size, (640, 360));
        assert_eq!(small.quarter_size, None);
        assert!(small.step_radius > gentle.step_radius);

        let medium = TextureBlurPlan::compute(1280, 720, TextureBlurParams::new(28.0));
        assert!(!medium.passthrough);
        assert_eq!(medium.rounds, 2);
        assert!(medium.use_two_levels);
        assert_eq!(medium.steps.len(), 8);
        assert_eq!(medium.quarter_size, Some((320, 180)));

        let large = TextureBlurPlan::compute(1280, 720, TextureBlurParams::new(64.0));
        assert!(!large.passthrough);
        assert_eq!(large.rounds, MAX_KAWASE_ROUNDS);
        assert!(large.use_two_levels);
        assert_eq!(large.steps.len(), 12);
        assert!(large.step_radius > medium.step_radius);

        let extra_large = TextureBlurPlan::compute(1280, 720, TextureBlurParams::new(100.0));
        assert_eq!(extra_large.rounds, MAX_KAWASE_ROUNDS);
        assert!(extra_large.step_radius > large.step_radius);

        // 校验每条描述符集索引均处于 `blur_sets[0..12]` 安全范围内。
        for step in &large.steps {
            assert!(step.descriptor_set_index < 12);
            assert!(step.offset_radius > 0.0);
        }
        // 最后一步升采样必须回写至完整源分辨率。
        assert_eq!(large.steps.last().map(|s| s.dst_size), Some((1280, 720)));
    }

    #[test]
    fn tiny_textures_fallback_to_single_level_pyramid() {
        let plan = TextureBlurPlan::compute(4, 4, TextureBlurParams::new(64.0));
        assert!(!plan.passthrough);
        assert!(!plan.use_two_levels);
        assert_eq!(plan.quarter_size, None);
        assert_eq!(plan.rounds, MAX_KAWASE_ROUNDS);
        assert_eq!(plan.steps.len(), (MAX_KAWASE_ROUNDS as usize) * 2);
        assert_eq!(plan.steps.last().map(|s| s.dst_size), Some((4, 4)));
    }

    #[test]
    fn darken_params_normalize_pack_and_blend_accurately() {
        let params = TextureBlurParams::new(24.0).with_darken(1.5, [10, 20, 30, 128]);
        let norm = params.normalized();
        assert!((norm.darken_alpha - 1.0).abs() < 1e-6);
        assert!(params.has_darken());
        let expected_alpha = 128.0 / 255.0;
        assert!((params.effective_darken_alpha() - expected_alpha).abs() < 1e-5);

        let packed = params.effective_darken_rgba_u32();
        assert_eq!(packed, pack_rgba8([10, 20, 30, 128]));

        let half_black = TextureBlurParams::new(0.0).with_darken(0.5, [0, 0, 0, 255]);
        assert!(half_black.is_passthrough());
        assert!(half_black.has_darken());
        let darkened = half_black.apply_darken_rgba8([200, 100, 50, 255]);
        assert_eq!(darkened, [100, 50, 25, 255]);

        let invalid = TextureBlurParams::new(10.0).with_darken(f32::NAN, [0, 0, 0, 255]);
        assert!(!invalid.has_darken());
        assert_eq!(
            invalid.apply_darken_rgba8([120, 80, 40, 255]),
            [120, 80, 40, 255]
        );
    }

    #[test]
    fn slot_tracker_reuses_gpu_texture_across_video_frame_updates() {
        let mut tracker = TextureBlurSlotTracker::new();
        let params = TextureBlurParams::new(18.0).with_darken_alpha(0.35);

        // 1. 半径为 0 时零拷贝直通。
        assert_eq!(
            tracker.evaluate(48, 1920, 1080, 1, TextureBlurParams::NONE),
            TextureBlurSyncDecision::Passthrough { source_slot: 48 }
        );

        // 2. 首次模糊需分配新输出槽位。
        match tracker.evaluate(48, 1920, 1080, 1, params) {
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                plan,
            } => assert!(!plan.passthrough),
            other => panic!("expected AllocateAndBlur, got {other:?}"),
        }
        tracker.commit(48, 49, 1920, 1080, 1, params);

        // 3. 同帧代次与参数不变时直接命中缓存。
        assert_eq!(
            tracker.evaluate(48, 1920, 1080, 1, params),
            TextureBlurSyncDecision::Cached { output_slot: 49 }
        );

        // 4. 视频表面逐帧更新（代次递增，尺寸不变）时原地复用同一 GPU 槽位 49。
        match tracker.evaluate(48, 1920, 1080, 2, params) {
            TextureBlurSyncDecision::ReuseAndBlur { output_slot, plan } => {
                assert_eq!(output_slot, 49);
                assert!(!plan.passthrough);
            }
            other => panic!("expected ReuseAndBlur, got {other:?}"),
        }
        tracker.commit(48, 49, 1920, 1080, 2, params);

        // 5. 分辨率变化时回收旧输出槽位并分配新槽位。
        match tracker.evaluate(48, 1280, 720, 3, params) {
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: Some(49),
                plan,
            } => assert_eq!(plan.source_size, (1280, 720)),
            other => panic!("expected AllocateAndBlur with stale slot, got {other:?}"),
        }

        // 6. 释放源槽位时返回对应模糊输出槽位。
        assert_eq!(tracker.remove_source(48), Some(49));
        assert!(tracker.is_empty());
    }

    #[test]
    fn source_key_normalizes_negative_zero_and_isolates_sub_rects() {
        let full = TextureBlurSourceKey::full(50);
        let neg_zero_full = TextureBlurSourceKey::sub_rect(50, [-0.0, -0.0, 1.0, 1.0]);
        assert_eq!(full, neg_zero_full);
        assert!(full.is_full());
        assert_eq!(full.uv_rect(), TextureBlurSourceKey::FULL_UV_RECT);

        let region_a = TextureBlurSourceKey::sub_rect(50, [0.0, 0.0, 0.25, 0.25]);
        let region_b = TextureBlurSourceKey::sub_rect(50, [0.25, 0.0, 0.25, 0.25]);
        assert!(!region_a.is_full());
        assert_ne!(region_a, region_b);
        assert_ne!(region_a, full);

        let mut tracker = TextureBlurSlotTracker::new();
        let params = TextureBlurParams::new(16.0);
        assert!(matches!(
            tracker.evaluate_region(region_a, 256, 256, 1, params),
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                ..
            }
        ));
        assert!(
            tracker
                .commit_region(region_a, 60, 256, 256, 1, params)
                .is_empty()
        );

        // 同槽位不同子区域互不冲突，需独立分配模糊输出槽位。
        assert!(matches!(
            tracker.evaluate_region(region_b, 256, 256, 1, params),
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                ..
            }
        ));
        assert!(
            tracker
                .commit_region(region_b, 61, 256, 256, 1, params)
                .is_empty()
        );

        // 相同子区域命中缓存复用。
        assert_eq!(
            tracker.evaluate_region(region_a, 256, 256, 1, params),
            TextureBlurSyncDecision::Cached { output_slot: 60 }
        );
        assert_eq!(
            tracker.evaluate_region(region_b, 256, 256, 1, params),
            TextureBlurSyncDecision::Cached { output_slot: 61 }
        );
    }

    #[test]
    fn sub_region_tracker_evicts_least_recently_used_slots_beyond_limit() {
        let mut tracker = TextureBlurSlotTracker::new().with_sub_region_limit(2);
        let params = TextureBlurParams::new(12.0);

        // 全幅槽位不受子区域 LRU 上限影响。
        tracker.commit(48, 59, 512, 512, 1, params);

        let key_a = TextureBlurSourceKey::sub_rect(50, [0.0, 0.0, 0.25, 0.25]);
        let key_b = TextureBlurSourceKey::sub_rect(50, [0.25, 0.0, 0.25, 0.25]);
        let key_c = TextureBlurSourceKey::sub_rect(50, [0.5, 0.0, 0.25, 0.25]);

        assert!(
            tracker
                .commit_region(key_a, 60, 256, 256, 1, params)
                .is_empty()
        );
        assert!(
            tracker
                .commit_region(key_b, 61, 256, 256, 1, params)
                .is_empty()
        );
        // 刷新 key_a 的访问序，使 key_b 成为最久未使用的子区域。
        tracker.touch_region(key_a);

        let evicted = tracker.commit_region(key_c, 62, 256, 256, 1, params);
        assert_eq!(evicted, vec![(key_b, 61)]);
        assert_eq!(tracker.sub_region_len(), 2);
        assert_eq!(tracker.output_slot_for(48), Some(59));
        assert_eq!(tracker.output_slot_for_region(key_a), Some(60));
        assert_eq!(tracker.output_slot_for_region(key_b), None);
        assert_eq!(tracker.output_slot_for_region(key_c), Some(62));

        let mut removed = tracker.remove_all_for_source(50);
        removed.sort_unstable();
        assert_eq!(removed, vec![60, 62]);
        assert_eq!(tracker.output_slot_for(48), Some(59));
    }

    #[test]
    fn source_key_isolates_different_radii_and_reuses_same_quantized_radius() {
        let k_small = TextureBlurSourceKey::full_with_radius(50, 8.0);
        let k_small_jitter = TextureBlurSourceKey::full_with_radius(50, 8.0004);
        let k_large = TextureBlurSourceKey::full_with_radius(50, 56.0);
        assert_eq!(k_small, k_small_jitter);
        assert_ne!(k_small, k_large);
        assert_eq!(k_small.radius_centipx, 800);
        assert_eq!(k_large.radius_centipx, 5600);
        assert!((k_large.radius() - 56.0).abs() < 1e-4);

        // 非有限与负半径均归一化为 0，超上限半径钳位到 DEFAULT_MAX_BLUR_RADIUS。
        assert_eq!(quantize_blur_radius(-4.0), 0);
        assert_eq!(quantize_blur_radius(f32::NAN), 0);
        assert_eq!(
            quantize_blur_radius(DEFAULT_MAX_BLUR_RADIUS + 40.0),
            quantize_blur_radius(DEFAULT_MAX_BLUR_RADIUS)
        );

        let mut tracker = TextureBlurSlotTracker::new();
        let params_small = TextureBlurParams::new(8.0);
        let params_large = TextureBlurParams::new(56.0);
        let params_small_dark = TextureBlurParams::new(8.0002).with_darken_alpha(0.4);

        assert!(matches!(
            tracker.evaluate(50, 1280, 720, 1, params_small),
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                ..
            }
        ));
        tracker.commit(50, 70, 1280, 720, 1, params_small);

        // 同源不同半径必须独立分配，不得覆写或复用 8.0 的槽位。
        assert!(matches!(
            tracker.evaluate(50, 1280, 720, 1, params_large),
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                ..
            }
        ));
        tracker.commit(50, 71, 1280, 720, 1, params_large);

        // 两个半径各自 100% 命中缓存（含微小浮点抖动及不同暗化叠层）。
        assert_eq!(
            tracker.evaluate(50, 1280, 720, 1, params_small),
            TextureBlurSyncDecision::Cached { output_slot: 70 }
        );
        assert_eq!(
            tracker.evaluate(50, 1280, 720, 1, params_small_dark),
            TextureBlurSyncDecision::Cached { output_slot: 70 }
        );
        assert_eq!(
            tracker.evaluate(50, 1280, 720, 1, params_large),
            TextureBlurSyncDecision::Cached { output_slot: 71 }
        );
        assert_eq!(tracker.output_slot_for_radius(50, 8.0), Some(70));
        assert_eq!(tracker.output_slot_for_radius(50, 56.0), Some(71));

        // 源槽位释放时一次性清理全部半径的输出槽位。
        let mut removed = tracker.remove_all_for_source(50);
        removed.sort_unstable();
        assert_eq!(removed, vec![70, 71]);
        assert!(tracker.is_empty());
    }

    #[test]
    fn quality_tier_max_output_extents_and_default_compatibility() {
        assert_eq!(BlurQualityTier::default(), BlurQualityTier::Low);
        assert_eq!(BlurQualityTier::UltraLow.max_output_extent(), 256);
        assert_eq!(BlurQualityTier::Low.max_output_extent(), 512);
        assert_eq!(BlurQualityTier::Medium.max_output_extent(), 1024);
        assert_eq!(BlurQualityTier::High.max_output_extent(), 1920);
        assert!(!BlurQualityTier::UltraLow.is_low_aliasing());
        assert!(!BlurQualityTier::Low.is_low_aliasing());
        assert!(BlurQualityTier::Medium.is_low_aliasing());
        assert!(BlurQualityTier::High.is_low_aliasing());

        assert_eq!(TextureBlurParams::NONE.quality_tier, BlurQualityTier::Low);
        assert_eq!(TextureBlurParams::NONE.max_output_extent(), 512);
        let high = TextureBlurParams::new(24.0).with_quality_tier(BlurQualityTier::High);
        assert_eq!(high.quality_tier, BlurQualityTier::High);
        assert_eq!(high.max_output_extent(), 1920);
        assert_eq!(high.normalized().quality_tier, BlurQualityTier::High);
    }

    #[test]
    fn high_and_medium_tiers_converge_step_radius_and_downsample_levels() {
        let low_mid = TextureBlurPlan::compute(
            1920,
            1080,
            TextureBlurParams::new(32.0).with_quality_tier(BlurQualityTier::Low),
        );
        let high_mid = TextureBlurPlan::compute(
            1920,
            1080,
            TextureBlurParams::new(32.0).with_quality_tier(BlurQualityTier::High),
        );
        assert!(low_mid.use_two_levels);
        assert!(!high_mid.use_two_levels);
        assert_eq!(high_mid.quarter_size, None);
        assert_eq!(high_mid.rounds, 2);
        assert_eq!(high_mid.steps.len(), 4);
        assert!(high_mid.step_radius < low_mid.step_radius);
        for step in &high_mid.steps {
            assert!(step.offset_radius <= 1.75);
            assert!(step.descriptor_set_index < 12);
        }

        let low_large = TextureBlurPlan::compute(
            1920,
            1080,
            TextureBlurParams::new(96.0).with_quality_tier(BlurQualityTier::Low),
        );
        let medium_large = TextureBlurPlan::compute(
            1920,
            1080,
            TextureBlurParams::new(96.0).with_quality_tier(BlurQualityTier::Medium),
        );
        let high_large = TextureBlurPlan::compute(
            1920,
            1080,
            TextureBlurParams::new(96.0).with_quality_tier(BlurQualityTier::High),
        );
        assert_eq!(high_large.quality_tier, BlurQualityTier::High);
        assert_eq!(medium_large.quality_tier, BlurQualityTier::Medium);
        assert!(high_large.step_radius < low_large.step_radius);
        assert!(medium_large.step_radius < low_large.step_radius);
        for step in high_large.steps.iter().chain(medium_large.steps.iter()) {
            assert!(step.offset_radius <= 1.75);
            assert!(step.descriptor_set_index < 12);
        }
        assert_eq!(
            high_large.steps.last().map(|s| s.dst_size),
            Some((1920, 1080))
        );
    }

    #[test]
    fn slot_tracker_isolates_quality_tiers_and_retains_previous_slot_during_switch() {
        let mut tracker = TextureBlurSlotTracker::new();
        let low = TextureBlurParams::new(24.0).with_quality_tier(BlurQualityTier::Low);
        let high = TextureBlurParams::new(24.0).with_quality_tier(BlurQualityTier::High);

        let key_low =
            TextureBlurSourceKey::full_with_radius_and_tier(48, 24.0, BlurQualityTier::Low);
        let key_high =
            TextureBlurSourceKey::full_with_radius_and_tier(48, 24.0, BlurQualityTier::High);
        assert_ne!(key_low, key_high);

        // 先提交 Low 档位模糊槽位 80。
        tracker.commit(48, 80, 1920, 1080, 1, low);
        assert_eq!(
            tracker.output_slot_for_radius_and_tier(48, 24.0, BlurQualityTier::Low),
            Some(80)
        );
        assert_eq!(tracker.previous_output_slot_for(48), Some(80));

        // 切换至 High 档位时不得命中 Low 缓存，且不得提前将旧槽位 80 标为 stale。
        assert!(matches!(
            tracker.evaluate(48, 1920, 1080, 1, high),
            TextureBlurSyncDecision::AllocateAndBlur {
                stale_output_slot: None,
                ..
            }
        ));
        assert_eq!(tracker.previous_output_slot_for(48), Some(80));
        assert_eq!(
            tracker.output_slot_for_radius_and_tier(48, 24.0, BlurQualityTier::High),
            None
        );

        // High 档位提交槽位 81 后，上一有效槽位更新为 81，且 Low 槽位仍可按档位精确查询。
        tracker.commit(48, 81, 1920, 1080, 1, high);
        assert_eq!(
            tracker.evaluate(48, 1920, 1080, 1, high),
            TextureBlurSyncDecision::Cached { output_slot: 81 }
        );
        assert_eq!(
            tracker.evaluate(48, 1920, 1080, 1, low),
            TextureBlurSyncDecision::Cached { output_slot: 80 }
        );
        assert_eq!(tracker.previous_output_slot_for(48), Some(81));

        let mut removed = tracker.remove_all_for_source(48);
        removed.sort_unstable();
        assert_eq!(removed, vec![80, 81]);
        assert_eq!(tracker.previous_output_slot_for(48), None);
    }
}
