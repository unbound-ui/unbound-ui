//! 线性光色彩、sRGB 传输函数、Oklab 与 RGBA16F LUT 打包。
//!
//! 所有颜色标记均位于**线性空间**中，使半透明叠加、
//! 渐变插值与抗锯齿边缘按物理规律正确混合，避免产生暗边。提供 Oklab
//! 用于**调色**（感知均匀的亮度渐变），在送入 GPU 前均会转换回线性空间。
//!
//!

use bytemuck::{Pod, Zeroable};
use core::ops::{Add, Mul, Sub};

use crate::f16::f32_to_f16;

/// 8-bit sRGB 分量到线性光的编译期精确查找表（与 `srgb_to_linear(i as f32 / 255.0)` 逐位一致）。
const SRGB8_TO_LINEAR_LUT: [f32; 256] = [
    0.0_f32,
    0.000303527_f32,
    0.000607054_f32,
    0.000910581_f32,
    0.001214108_f32,
    0.001517635_f32,
    0.001821162_f32,
    0.0021246888_f32,
    0.002428216_f32,
    0.002731743_f32,
    0.00303527_f32,
    0.0033465356_f32,
    0.003676507_f32,
    0.004024717_f32,
    0.004391442_f32,
    0.0047769533_f32,
    0.005181517_f32,
    0.0056053917_f32,
    0.0060488326_f32,
    0.006512091_f32,
    0.00699541_f32,
    0.0074990317_f32,
    0.008023192_f32,
    0.008568125_f32,
    0.009134057_f32,
    0.009721218_f32,
    0.010329823_f32,
    0.010960094_f32,
    0.011612245_f32,
    0.012286487_f32,
    0.012983031_f32,
    0.013702081_f32,
    0.014443844_f32,
    0.015208514_f32,
    0.015996292_f32,
    0.016807375_f32,
    0.017641952_f32,
    0.018500218_f32,
    0.019382361_f32,
    0.020288562_f32,
    0.02121901_f32,
    0.022173883_f32,
    0.023153365_f32,
    0.02415763_f32,
    0.025186857_f32,
    0.026241222_f32,
    0.027320892_f32,
    0.028426038_f32,
    0.029556833_f32,
    0.03071344_f32,
    0.03189603_f32,
    0.033104762_f32,
    0.034339808_f32,
    0.035601314_f32,
    0.036889445_f32,
    0.038204364_f32,
    0.039546236_f32,
    0.0409152_f32,
    0.04231141_f32,
    0.043735027_f32,
    0.045186203_f32,
    0.046665084_f32,
    0.048171822_f32,
    0.049706563_f32,
    0.051269468_f32,
    0.052860655_f32,
    0.05448028_f32,
    0.056128494_f32,
    0.057805434_f32,
    0.05951124_f32,
    0.06124607_f32,
    0.06301003_f32,
    0.06480328_f32,
    0.06662595_f32,
    0.06847818_f32,
    0.07036011_f32,
    0.07227186_f32,
    0.07421358_f32,
    0.07618539_f32,
    0.07818743_f32,
    0.08021983_f32,
    0.082282715_f32,
    0.084376216_f32,
    0.086500466_f32,
    0.088655606_f32,
    0.09084173_f32,
    0.09305898_f32,
    0.095307484_f32,
    0.09758736_f32,
    0.09989874_f32,
    0.10224175_f32,
    0.10461649_f32,
    0.10702311_f32,
    0.10946172_f32,
    0.111932434_f32,
    0.11443538_f32,
    0.11697067_f32,
    0.119538434_f32,
    0.1221388_f32,
    0.12477184_f32,
    0.1274377_f32,
    0.13013649_f32,
    0.13286833_f32,
    0.13563335_f32,
    0.13843162_f32,
    0.1412633_f32,
    0.14412849_f32,
    0.14702728_f32,
    0.1499598_f32,
    0.15292616_f32,
    0.15592647_f32,
    0.15896086_f32,
    0.1620294_f32,
    0.16513222_f32,
    0.1682694_f32,
    0.1714411_f32,
    0.17464739_f32,
    0.17788841_f32,
    0.18116423_f32,
    0.18447499_f32,
    0.18782076_f32,
    0.19120167_f32,
    0.19461781_f32,
    0.1980693_f32,
    0.20155624_f32,
    0.2050787_f32,
    0.20863685_f32,
    0.21223073_f32,
    0.21586053_f32,
    0.21952623_f32,
    0.22322798_f32,
    0.22696589_f32,
    0.23074007_f32,
    0.23455065_f32,
    0.23839766_f32,
    0.2422812_f32,
    0.2462014_f32,
    0.25015837_f32,
    0.25415218_f32,
    0.2581829_f32,
    0.26225072_f32,
    0.26635566_f32,
    0.27049786_f32,
    0.27467737_f32,
    0.27889434_f32,
    0.2831488_f32,
    0.2874409_f32,
    0.2917707_f32,
    0.29613832_f32,
    0.30054384_f32,
    0.30498737_f32,
    0.30946895_f32,
    0.31398875_f32,
    0.31854683_f32,
    0.32314324_f32,
    0.32777813_f32,
    0.33245158_f32,
    0.33716366_f32,
    0.34191445_f32,
    0.3467041_f32,
    0.3515327_f32,
    0.35640025_f32,
    0.36130688_f32,
    0.3662527_f32,
    0.37123778_f32,
    0.37626222_f32,
    0.3813261_f32,
    0.38642952_f32,
    0.39157256_f32,
    0.3967553_f32,
    0.40197787_f32,
    0.4072403_f32,
    0.4125427_f32,
    0.41788515_f32,
    0.42326775_f32,
    0.42869055_f32,
    0.4341537_f32,
    0.43965724_f32,
    0.44520125_f32,
    0.45078585_f32,
    0.45641106_f32,
    0.46207705_f32,
    0.46778384_f32,
    0.47353154_f32,
    0.47932023_f32,
    0.48514998_f32,
    0.4910209_f32,
    0.49693304_f32,
    0.5028866_f32,
    0.50888145_f32,
    0.5149178_f32,
    0.5209957_f32,
    0.5271152_f32,
    0.5332765_f32,
    0.5394796_f32,
    0.5457246_f32,
    0.5520115_f32,
    0.5583405_f32,
    0.56471163_f32,
    0.5711249_f32,
    0.5775805_f32,
    0.5840785_f32,
    0.5906189_f32,
    0.5972019_f32,
    0.6038274_f32,
    0.6104956_f32,
    0.61720663_f32,
    0.62396044_f32,
    0.6307572_f32,
    0.63759696_f32,
    0.64447975_f32,
    0.6514057_f32,
    0.65837485_f32,
    0.66538733_f32,
    0.6724432_f32,
    0.67954254_f32,
    0.68668544_f32,
    0.6938719_f32,
    0.701102_f32,
    0.70837593_f32,
    0.71569365_f32,
    0.72305524_f32,
    0.7304609_f32,
    0.73791057_f32,
    0.74540436_f32,
    0.7529423_f32,
    0.76052463_f32,
    0.7681513_f32,
    0.77582234_f32,
    0.7835379_f32,
    0.79129803_f32,
    0.79910284_f32,
    0.80695236_f32,
    0.8148467_f32,
    0.82278585_f32,
    0.83076996_f32,
    0.8387991_f32,
    0.8468733_f32,
    0.8549927_f32,
    0.8631573_f32,
    0.8713672_f32,
    0.87962234_f32,
    0.8879232_f32,
    0.8962694_f32,
    0.90466136_f32,
    0.9130987_f32,
    0.92158204_f32,
    0.9301109_f32,
    0.9386859_f32,
    0.9473066_f32,
    0.9559735_f32,
    0.9646863_f32,
    0.9734455_f32,
    0.9822506_f32,
    0.9911022_f32,
    1.0_f32,
];

/// 线性光 RGBA，各分量标称范围为 `[0, 1]`，但不做截断，以便 HDR 广色域
/// 交换链承载大于 1 的值。
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable, serde::Serialize, serde::Deserialize)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Default for Color {
    fn default() -> Self {
        Self::TRANSPARENT
    }
}

impl Color {
    pub const TRANSPARENT: Self = Self::new(0.0, 0.0, 0.0, 0.0);
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0, 1.0);

    #[inline]
    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    #[inline]
    #[must_use]
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self::new(r, g, b, 1.0)
    }

    /// 从 8 位 **sRGB** 分量构建（即设计师输入的值）。
    #[inline]
    #[must_use]
    pub fn from_srgb8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self::new(
            SRGB8_TO_LINEAR_LUT[usize::from(r)],
            SRGB8_TO_LINEAR_LUT[usize::from(g)],
            SRGB8_TO_LINEAR_LUT[usize::from(b)],
            f32::from(a) * (1.0 / 255.0),
        )
    }

    /// 从 `#RRGGBB` / `#RRGGBBAA` 十六进制字面量（sRGB）构建。
    #[must_use]
    pub fn from_hex(hex: u32) -> Self {
        Self::from_srgb8(
            ((hex >> 16) & 0xff) as u8,
            ((hex >> 8) & 0xff) as u8,
            (hex & 0xff) as u8,
            255,
        )
    }

    #[inline]
    #[must_use]
    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    #[inline]
    #[must_use]
    pub fn scale_alpha(self, k: f32) -> Self {
        Self {
            a: self.a * k,
            ..self
        }
    }

    #[inline]
    #[must_use]
    pub fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// 预乘 Alpha 形式，用于直通 Alpha 混合管线。
    #[inline]
    #[must_use]
    pub fn premultiplied(self) -> Self {
        Self::new(self.r * self.a, self.g * self.a, self.b * self.a, self.a)
    }

    /// Oklab 表示形式（感知均匀）。
    #[must_use]
    pub fn to_oklab(self) -> Oklab {
        Oklab::from_linear(self)
    }

    /// 感知亮度，范围 `[0, 1]`（Oklab `L` 分量）。
    #[must_use]
    pub fn luminance_perceptual(self) -> f32 {
        self.to_oklab().l
    }

    /// 相对亮度（WCAG 标准），线性空间。
    #[must_use]
    pub fn luminance(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }

    /// 打包为四个 IEEE binary16 字——对应 `RGBA16F` 主题 LUT 元素布局
    /// （`theme_lut_bda`）。
    #[inline]
    #[must_use]
    pub fn to_rgba16f(self) -> [u16; 4] {
        [
            f32_to_f16(self.r),
            f32_to_f16(self.g),
            f32_to_f16(self.b),
            f32_to_f16(self.a),
        ]
    }

    /// 线性空间线性插值（切勿在 sRGB 中插值，否则会导致渐变发灰）。
    ///
    #[must_use]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self::new(
            crate::lerp(self.r, other.r, t),
            crate::lerp(self.g, other.g, t),
            crate::lerp(self.b, other.b, t),
            crate::lerp(self.a, other.a, t),
        )
    }

    /// Oklab 插值——用于渐变和主题过渡的感知均匀色阶。
    ///
    #[must_use]
    pub fn lerp_oklab(self, other: Self, t: f32) -> Self {
        self.to_oklab().lerp(other.to_oklab(), t).to_linear()
    }

    #[must_use]
    pub fn is_finite(self) -> bool {
        self.r.is_finite() && self.g.is_finite() && self.b.is_finite() && self.a.is_finite()
    }
}

impl Add for Color {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::new(
            self.r + rhs.r,
            self.g + rhs.g,
            self.b + rhs.b,
            self.a + rhs.a,
        )
    }
}

impl Mul<f32> for Color {
    type Output = Self;
    #[inline]
    fn mul(self, k: f32) -> Self {
        Self::new(self.r * k, self.g * k, self.b * k, self.a * k)
    }
}

impl Sub for Color {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self::new(
            self.r - rhs.r,
            self.g - rhs.g,
            self.b - rhs.b,
            self.a - rhs.a,
        )
    }
}

/// 8 位 sRGB 颜色，主题文件的编写与存储格式。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct Srgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Srgba {
    #[inline]
    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    #[inline]
    #[must_use]
    pub fn to_linear(self) -> Color {
        Color::from_srgb8(self.r, self.g, self.b, self.a)
    }
}

/// sRGB 电光传输函数（EOTF）。
#[inline]
#[must_use]
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// 逆 sRGB 传输函数（OETF）。
#[inline]
#[must_use]
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// 感知均匀的 Oklab 颜色。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Oklab {
    pub l: f32,
    pub a: f32,
    pub b: f32,
    pub alpha: f32,
}

impl Oklab {
    /// 将线性 sRGB 转换为 Oklab（Björn Ottosson 矩阵）。
    #[must_use]
    pub fn from_linear(c: Color) -> Self {
        let l = 0.412_221_47 * c.r + 0.536_332_55 * c.g + 0.051_445_99 * c.b;
        let m = 0.211_903_5 * c.r + 0.680_699_5 * c.g + 0.107_396_96 * c.b;
        let s = 0.088_302_46 * c.r + 0.281_718_85 * c.g + 0.629_978_7 * c.b;

        let l_ = l.cbrt();
        let m_ = m.cbrt();
        let s_ = s.cbrt();

        Self {
            l: 0.210_454_26 * l_ + 0.793_617_8 * m_ - 0.004_072_047 * s_,
            a: 1.977_998_5 * l_ - 2.428_592_2 * m_ + 0.450_593_7 * s_,
            b: 0.025_904_037 * l_ + 0.782_771_77 * m_ - 0.808_675_77 * s_,
            alpha: c.a,
        }
    }

    /// 转换回线性 sRGB。
    #[must_use]
    pub fn to_linear(self) -> Color {
        let l_ = self.l + 0.396_337_78 * self.a + 0.215_803_76 * self.b;
        let m_ = self.l - 0.105_561_346 * self.a - 0.063_854_17 * self.b;
        let s_ = self.l - 0.089_484_18 * self.a - 1.291_485_5 * self.b;

        let l = l_ * l_ * l_;
        let m = m_ * m_ * m_;
        let s = s_ * s_ * s_;

        Color::new(
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
            self.alpha,
        )
    }

    /// 在 Oklab 空间插值（用于渐变色阶与主题淡入淡出）。
    #[must_use]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            l: crate::lerp(self.l, other.l, t),
            a: crate::lerp(self.a, other.a, t),
            b: crate::lerp(self.b, other.b, t),
            alpha: crate::lerp(self.alpha, other.alpha, t),
        }
    }

    /// 感知亮度差——主题逻辑据此判断表面是否为“深色”，从而决定是否需要
    /// 笔画加粗补偿（stem darkening）。
    #[must_use]
    pub fn is_dark(self) -> bool {
        self.l < 0.5
    }
}

/// 极坐标形式的感知均匀色彩空间（OKLCH：亮度 `l`、色度 `c`、色相角 `h_deg` 度、透明度 `alpha`）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Oklch {
    pub l: f32,
    pub c: f32,
    pub h_deg: f32,
    pub alpha: f32,
}

impl Oklch {
    #[inline]
    #[must_use]
    pub const fn new(l: f32, c: f32, h_deg: f32, alpha: f32) -> Self {
        Self { l, c, h_deg, alpha }
    }

    /// 从 [`Oklab`] 转换至 [`Oklch`]。
    #[must_use]
    pub fn from_oklab(lab: Oklab) -> Self {
        let c_sq = lab.a * lab.a + lab.b * lab.b;
        let c = if c_sq.is_finite() {
            c_sq.sqrt()
        } else if lab.a.is_finite() && lab.b.is_finite() {
            lab.a.hypot(lab.b)
        } else {
            c_sq.sqrt()
        };
        let h_rad = lab.b.atan2(lab.a);
        let mut h_deg = h_rad.to_degrees();
        if h_deg < 0.0 {
            h_deg += 360.0;
        }
        Self {
            l: lab.l,
            c,
            h_deg,
            alpha: lab.alpha,
        }
    }

    /// 转换回 [`Oklab`]。
    #[inline]
    #[must_use]
    pub fn to_oklab(self) -> Oklab {
        let (sin_h, cos_h) = self.h_deg.to_radians().sin_cos();
        Oklab {
            l: self.l,
            a: self.c * cos_h,
            b: self.c * sin_h,
            alpha: self.alpha,
        }
    }

    /// 从线性 sRGB [`Color`] 构建。
    #[must_use]
    pub fn from_linear(c: Color) -> Self {
        Self::from_oklab(c.to_oklab())
    }

    /// 转换回线性 sRGB [`Color`]（超出色域时固定 `L` 与 `H` 二分降彩度，保色相映射至 sRGB 色域边界）。
    #[must_use]
    pub fn to_linear(self) -> Color {
        #[inline]
        fn in_srgb_gamut(c: Color) -> bool {
            c.r >= 0.0 && c.r <= 1.0 && c.g >= 0.0 && c.g <= 1.0 && c.b >= 0.0 && c.b <= 1.0
        }

        let alpha = Color::new(0.0, 0.0, 0.0, self.alpha).alpha_clamped();
        if self.l.is_nan() || self.l <= 0.0 {
            return Color::new(0.0, 0.0, 0.0, alpha);
        }
        if self.l >= 1.0 {
            return Color::new(1.0, 1.0, 1.0, alpha);
        }
        if self.c <= 0.0 || !self.c.is_finite() || !self.h_deg.is_finite() {
            let gray = Oklab {
                l: self.l,
                a: 0.0,
                b: 0.0,
                alpha,
            }
            .to_linear();
            return Color::new(
                gray.r.clamp(0.0, 1.0),
                gray.g.clamp(0.0, 1.0),
                gray.b.clamp(0.0, 1.0),
                alpha,
            );
        }

        // 仅计算一次 sin_cos 并复用于初始直算与超色域二分阶段。
        let (sin_h, cos_h) = self.h_deg.to_radians().sin_cos();
        let raw = Oklab {
            l: self.l,
            a: self.c * cos_h,
            b: self.c * sin_h,
            alpha,
        }
        .to_linear();
        if in_srgb_gamut(raw) {
            return Color::new(raw.r, raw.g, raw.b, alpha);
        }

        // 线性 RGB 超出 [0, 1] 时禁止直接逐通道 clamp（会导致高饱和红/橙/蓝明显偏色相），
        // 改为固定亮度 L 与色相 H，在 [0, min(self.c, 0.5)] 上二分查找 sRGB 色域边界最大合法彩度：
        // sRGB 色域在 Oklab 内的最大彩度不超过 ~0.35，将上界封顶于 0.5 可防止极大有限彩度
        // （如 1e30 / f32::MAX）引发中点溢出或 24 轮二分无法收敛而坍缩为灰色。

        let mut lo = 0.0_f32;
        let mut hi = self.c.min(0.5);
        let mut best = Oklab {
            l: self.l,
            a: 0.0,
            b: 0.0,
            alpha,
        }
        .to_linear();

        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            let candidate = Oklab {
                l: self.l,
                a: mid * cos_h,
                b: mid * sin_h,
                alpha,
            }
            .to_linear();
            if in_srgb_gamut(candidate) {
                lo = mid;
                best = candidate;
            } else {
                hi = mid;
            }
        }

        Color::new(
            best.r.clamp(0.0, 1.0),
            best.g.clamp(0.0, 1.0),
            best.b.clamp(0.0, 1.0),
            alpha,
        )
    }
}

impl Color {
    #[inline]
    #[must_use]
    pub const fn alpha_clamped(self) -> f32 {
        if self.a >= 0.0 {
            if self.a <= 1.0 { self.a } else { 1.0 }
        } else {
            0.0
        }
    }

    /// 从 [`Oklch`] 构建线性 [`Color`]。
    #[must_use]
    pub fn from_oklch(l: f32, c: f32, h_deg: f32, a: f32) -> Self {
        Oklch::new(l, c, h_deg, a).to_linear()
    }

    /// 转换至 [`Oklch`]。
    #[must_use]
    pub fn to_oklch(self) -> Oklch {
        Oklch::from_linear(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_transfer_round_trips() {
        for i in 0..=255u32 {
            let s = i as f32 / 255.0;
            let l = srgb_to_linear(s);
            assert!((linear_to_srgb(l) - s).abs() < 1e-5);
        }
    }

    #[test]
    fn mid_gray_is_linear_0_214() {
        assert!((srgb_to_linear(0.5) - 0.214_041_14).abs() < 1e-4);
    }

    #[test]
    fn hex_and_srgb8_agree() {
        assert_eq!(
            Color::from_hex(0xFF8800),
            Color::from_srgb8(255, 136, 0, 255)
        );
        assert!((Color::from_srgb8(255, 255, 255, 255) - Color::WHITE).luminance() < 1e-6);
    }

    #[test]
    fn oklab_round_trips_within_1e_4() {
        for c in [
            Color::from_srgb8(12, 34, 56, 255),
            Color::from_srgb8(250, 200, 100, 128),
            Color::BLACK,
            Color::WHITE,
            Color::new(0.5, 0.1, 0.9, 1.0),
        ] {
            let back = c.to_oklab().to_linear();
            assert!((back.r - c.r).abs() < 1e-4, "{c:?} -> {back:?}");
            assert!((back.g - c.g).abs() < 1e-4);
            assert!((back.b - c.b).abs() < 1e-4);
            assert!((back.a - c.a).abs() < 1e-6);
        }
    }

    #[test]
    fn oklab_lightness_is_monotonic() {
        let mut prev = -1.0;
        for i in 0..=15u32 {
            let v = (i * 17) as u8;
            let c = Color::from_srgb8(v, v, v, 255);
            let l = c.to_oklab().l;
            assert!(l > prev);
            prev = l;
        }
    }

    #[test]
    fn oklab_lightness_of_srgb_mid_grey_is_about_0_6() {
        // Oklab 的 L 为感知亮度，因此 sRGB 0.5 落在约 0.5987 而非 0.5——
        // 这正是将其用于渐变色阶的意义所在。
        let l = Color::from_srgb8(128, 128, 128, 255).to_oklab().l;
        assert!((l - 0.598_7).abs() < 0.01, "L = {l}");
    }

    #[test]
    fn interpolation_never_produces_dark_fringe() {
        // 黑到白的线性空间插值必须等于算术平均值。
        let mid = Color::BLACK.lerp(Color::WHITE, 0.5);
        assert!((mid.r - 0.5).abs() < 1e-6);
        // sRGB 空间插值会得到 0.5 sRGB == 0.214 线性值；断言当前结果
        // 明显高于该值。
        assert!(mid.r > srgb_to_linear(0.5));
    }

    #[test]
    fn rgba16f_packing_preserves_unit_range() {
        let c = Color::from_srgb8(200, 100, 50, 255);
        let packed = c.to_rgba16f();
        let unpacked = crate::f16::unpack_radii(packed);
        for (u, expected) in unpacked.iter().zip(c.to_array()) {
            assert!((u - expected).abs() < 1e-3);
        }
    }

    #[test]
    fn premultiply_is_componentwise() {
        let p = Color::new(0.8, 0.4, 0.2, 0.5).premultiplied();
        assert_eq!(p.to_array(), [0.4, 0.2, 0.1, 0.5]);
    }

    #[test]
    fn oklch_to_linear_preserves_hue_for_out_of_gamut_red_orange_blue() {
        fn hue_diff_deg(a: f32, b: f32) -> f32 {
            let d = (a - b).rem_euclid(360.0);
            d.min(360.0 - d)
        }

        // 高饱和红、橙、蓝在目标亮度下均超出 sRGB 色域，二分降彩度后应保持亮度与色相角不变。
        let cases = [
            ("red", Oklch::new(0.65, 0.30, 29.0, 1.0)),
            ("orange", Oklch::new(0.72, 0.26, 55.0, 1.0)),
            ("blue", Oklch::new(0.55, 0.32, 264.0, 1.0)),
        ];
        for (name, input) in cases {
            let mapped = input.to_linear();
            assert!(
                mapped.r >= 0.0
                    && mapped.r <= 1.0
                    && mapped.g >= 0.0
                    && mapped.g <= 1.0
                    && mapped.b >= 0.0
                    && mapped.b <= 1.0,
                "{name}: mapped color out of sRGB gamut: {mapped:?}"
            );
            let back = mapped.to_oklch();
            assert!(
                (back.l - input.l).abs() < 1e-3,
                "{name}: lightness drifted: expected {}, got {}",
                input.l,
                back.l
            );
            assert!(
                hue_diff_deg(back.h_deg, input.h_deg) < 0.2,
                "{name}: hue drifted: expected {}°, got {}°",
                input.h_deg,
                back.h_deg
            );
            assert!(
                back.c > 0.05 && back.c <= input.c + 1e-4,
                "{name}: chroma should stay vivid and within input bound: {}",
                back.c
            );
        }
    }

    #[test]
    fn oklch_to_linear_handles_in_gamut_and_achromatic_boundaries() {
        let in_gamut = Color::from_srgb8(0x00, 0x78, 0xD4, 255);
        let round_trip = in_gamut.to_oklch().to_linear();
        assert!((round_trip.r - in_gamut.r).abs() < 1e-4);
        assert!((round_trip.g - in_gamut.g).abs() < 1e-4);
        assert!((round_trip.b - in_gamut.b).abs() < 1e-4);

        assert_eq!(
            Oklch::new(0.0, 0.2, 30.0, 0.8).to_linear(),
            Color::new(0.0, 0.0, 0.0, 0.8)
        );
        assert_eq!(
            Oklch::new(1.0, 0.2, 30.0, 0.8).to_linear(),
            Color::new(1.0, 1.0, 1.0, 0.8)
        );
    }

    #[test]
    fn srgb8_lut_matches_transfer_function_and_non_finite_colors_are_safe() {
        for i in 0..=255u8 {
            let from_lut = Color::from_srgb8(i, i, i, i);
            let direct = srgb_to_linear(f32::from(i) / 255.0);
            assert_eq!(from_lut.r.to_bits(), direct.to_bits(), "mismatch at u8={i}");
        }

        assert_eq!(Color::new(0.0, 0.0, 0.0, f32::NAN).alpha_clamped(), 0.0);
        assert_eq!(
            Color::new(0.0, 0.0, 0.0, f32::INFINITY).alpha_clamped(),
            1.0
        );
        assert_eq!(
            Color::new(0.0, 0.0, 0.0, f32::NEG_INFINITY).alpha_clamped(),
            0.0
        );

        for bad in [
            Oklch::new(f32::NAN, 0.2, 30.0, 1.0),
            Oklch::new(0.5, f32::NAN, 30.0, f32::NAN),
            Oklch::new(0.5, 0.2, f32::INFINITY, 1.0),
            Oklch::new(f32::INFINITY, 0.2, 30.0, f32::INFINITY),
            Oklch::new(f32::NEG_INFINITY, 0.2, 30.0, f32::NEG_INFINITY),
        ] {
            let c = bad.to_linear();
            assert!(c.is_finite(), "Oklch::to_linear({bad:?}) must be finite");
            assert!((0.0..=1.0).contains(&c.a));
        }

        // 极大有限彩度（如 1e30 / f32::MAX）应收敛到 sRGB 色域边界而非溢出或坍缩为中性灰。
        for extreme_c in [1.0e30_f32, f32::MAX] {
            let mapped = Oklch::new(0.65, extreme_c, 30.0, 1.0).to_linear();
            assert!(mapped.is_finite());
            assert!((0.0..=1.0).contains(&mapped.r));
            assert!((0.0..=1.0).contains(&mapped.g));
            assert!((0.0..=1.0).contains(&mapped.b));
            // 30° 暖红色相在色域边界处 R 通道必须明显高于 B 通道，不得坍缩为灰色。
            assert!(
                mapped.r - mapped.b > 0.1,
                "extreme chroma {extreme_c} must map to gamut boundary, got {mapped:?}"
            );
        }

        // Oklab -> Oklch 在极大有限分量（平方溢出 f32::MAX）时仍应返回有限彩度。
        let huge_lab = Oklab {
            l: 0.5,
            a: 3.0e30,
            b: 4.0e30,
            alpha: 1.0,
        };
        let huge_lch = Oklch::from_oklab(huge_lab);
        assert!(huge_lch.c.is_finite());
        assert!((huge_lch.c - 5.0e30).abs() / 5.0e30 < 1e-5);
    }
}
