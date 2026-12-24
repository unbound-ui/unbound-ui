//! 超椭圆圆角数学模型、CSS `corner-shape` 指数映射、6-bit 编码与有向距离场（SDF）。
//!
//! 本模块为 CPU 命中测试、主题解析与 GPU 着色器提供单一事实源：
//! - 支持标准圆角（$n = 2$）、切角 Bevel（$n = 1$）、小米原研哉 Alive（$n = 3$）
//!   与 iOS Squircle（$n = 4.5$）以及 $[1.0, 10.0]$ 连续超椭圆指数；
//! - 6-bit 编解码确保 CPU 与 GPU 着色器对同一圆角指数的量化值完全一致；
//! - [`sd_superellipse_box`] 与 GLSL 端 `sd_superellipse_box` 按象限顺序和数值公式严格镜像。

/// 超椭圆指数最小允许值（切角 Bevel，$L_1$ 范数）。
pub const CORNER_N_MIN: f32 = 1.0;

/// 超椭圆指数最大允许值（近直角超椭圆）。
pub const CORNER_N_MAX: f32 = 10.0;

/// 切角（Bevel）对应的超椭圆指数（$n = 1.0$）。
pub const CORNER_N_BEVEL: f32 = 1.0;

/// 标准 CSS 圆弧对应的超椭圆指数（$n = 2.0$）。
pub const CORNER_N_ROUND: f32 = 2.0;

/// 小米原研哉 Alive 曲线对应的精确超椭圆指数（$n = 3.0$）。
pub const CORNER_N_XIAOMI: f32 = 3.0;

/// iOS Squircle 连续曲率圆角对应的精确超椭圆指数（$n = 4.5$）。
pub const CORNER_N_IOS_SQUIRCLE: f32 = 4.5;

/// 预设精确命中误差阈值。
const PRESET_EPSILON: f32 = 1e-3;

/// 6-bit 连续对数档位起始码（`0..=3` 为精确预设，`4..=63` 为 60 档对数刻度）。
const LOG_CODE_BASE: u8 = 4;

/// 6-bit 连续对数档位最大步进值（`63 - 4 = 59`）。
const LOG_CODE_STEPS: f32 = 59.0;

/// `1.0 / CORNER_N_MAX.log2()` 预计算倒数，避免编码热路径重复求对数与除法。
const INV_LOG2_CORNER_N_MAX: f32 = std::f32::consts::LOG10_2;

/// 6-bit 码值（`0..=63`）到超椭圆指数 `n` 的编译期精确查找表（零 `powf` 调用）。
const DECODE_CORNER_N_U6_LUT: [f32; 64] = [
    2.0_f32,
    1.0_f32,
    3.0_f32,
    4.5_f32,
    1.0_f32,
    1.0397984_f32,
    1.0811808_f32,
    1.12421_f32,
    1.1689519_f32,
    1.2154742_f32,
    1.2638482_f32,
    1.3141474_f32,
    1.3664484_f32,
    1.4208308_f32,
    1.4773777_f32,
    1.5361749_f32,
    1.5973122_f32,
    1.6608827_f32,
    1.7269832_f32,
    1.7957145_f32,
    1.8671811_f32,
    1.9414918_f32,
    2.0187602_f32,
    2.0991037_f32,
    2.1826446_f32,
    2.2695105_f32,
    2.3598335_f32,
    2.453751_f32,
    2.5514064_f32,
    2.6529486_f32,
    2.7585316_f32,
    2.8683167_f32,
    2.9824712_f32,
    3.1011686_f32,
    3.2245905_f32,
    3.3529239_f32,
    3.4863653_f32,
    3.625117_f32,
    3.7693906_f32,
    3.9194067_f32,
    4.0753927_f32,
    4.2375865_f32,
    4.406236_f32,
    4.5815973_f32,
    4.763938_f32,
    4.9535346_f32,
    5.1506777_f32,
    5.355667_f32,
    5.568814_f32,
    5.790444_f32,
    6.020894_f32,
    6.2605166_f32,
    6.5096745_f32,
    6.76875_f32,
    7.038136_f32,
    7.318242_f32,
    7.609496_f32,
    7.912341_f32,
    8.227241_f32,
    8.554672_f32,
    8.895134_f32,
    9.249146_f32,
    9.617248_f32,
    9.999999_f32,
];

/// 将超椭圆指数 $n \in [1.0, 10.0]$ 映射为 CSS `corner-shape: superellipse(K)` 参数 $K = \log_2 n$。
///
/// 非有限输入（`NaN`）安全回退至标准圆弧对应值 $K = 1.0$（$n = 2.0$）。
#[inline]
#[must_use]
pub fn corner_n_to_css_k(n: f32) -> f32 {
    if n.is_nan() {
        return 1.0;
    }
    n.clamp(CORNER_N_MIN, CORNER_N_MAX).log2()
}

/// 将 CSS `corner-shape: superellipse(K)` 参数 $K$ 逆映射为超椭圆指数 $n = 2^K \in [1.0, 10.0]$。
///
/// 非有限输入（`NaN`）安全回退至 [`CORNER_N_ROUND`]（$2.0$）。
#[inline]
#[must_use]
pub fn css_k_to_corner_n(k: f32) -> f32 {
    if k.is_nan() {
        return CORNER_N_ROUND;
    }
    2.0_f32.powf(k).clamp(CORNER_N_MIN, CORNER_N_MAX)
}

/// 将超椭圆指数 $n$ 编码为 6-bit 无符号码值（`0..=63`），供 GPU 图元实例打包传输。
///
/// 编码规则：
/// - `0`：默认 CSS 圆弧（$n = 2.0$）；非有限输入或 $|n - 2.0| < 10^{-3}$ 归入此码；
/// - `1`：切角 Bevel（$n = 1.0$）；
/// - `2`：小米原研哉 Alive（$n = 3.0$）；
/// - `3`：iOS Squircle（$n = 4.5$）；
/// - `4..=63`：在 $K = \log_2 n \in [0.0, \log_2(10.0)]$ 上均匀划分的 60 个对数档位。
#[inline]
#[must_use]
pub fn encode_corner_n_u6(n: f32) -> u8 {
    if !n.is_finite() {
        return 0;
    }
    let clamped = n.clamp(CORNER_N_MIN, CORNER_N_MAX);
    if (clamped - CORNER_N_ROUND).abs() < PRESET_EPSILON {
        return 0;
    }
    if (clamped - CORNER_N_BEVEL).abs() < PRESET_EPSILON {
        return 1;
    }
    if (clamped - CORNER_N_XIAOMI).abs() < PRESET_EPSILON {
        return 2;
    }
    if (clamped - CORNER_N_IOS_SQUIRCLE).abs() < PRESET_EPSILON {
        return 3;
    }
    let k = clamped.log2();
    let t = (k * INV_LOG2_CORNER_N_MAX).clamp(0.0, 1.0);
    let step = (t * LOG_CODE_STEPS).round() as u8;
    LOG_CODE_BASE + step.min(59)
}

/// 将 6-bit 码值（低 6 位有效）解码回超椭圆指数 $n \in [1.0, 10.0]$。
///
/// 解码公式与 GPU 着色器完全镜像，保证 CPU 命中测试与 GPU 光栅化零偏差。
#[inline]
#[must_use]
pub fn decode_corner_n_u6(code: u8) -> f32 {
    DECODE_CORNER_N_U6_LUT[usize::from(code & 0x3F)]
}

/// 将任意超椭圆指数规范化为经过 6-bit 量化往返后的精确值。
///
/// 在设置保存、主题解析与 CPU 命中测试中调用该函数，可确保 CPU 与 GPU 使用完全相同的 $n$。
#[inline]
#[must_use]
pub fn canonicalize_corner_n(n: f32) -> f32 {
    decode_corner_n_u6(encode_corner_n_u6(n))
}

/// 具有四角独立半径与超椭圆指数 $n$ 的圆角矩形有向距离场（SDF），内部为负、边界为零、外部为正。
///
/// 坐标系约定与 `common.glsl` 及 `unbound-input::hit` 完全一致：
/// - `p` 位于以矩形中心为原点的局部空间（`p[1] > 0.0` 为下方）；
/// - `radii` 顺序为 `[TL, TR, BR, BL]`（左上、右上、右下、左下）；
/// - 当 `r <= 1e-4`、`n <= 0.0`、`!n.is_finite()` 或 $|n - 2.0| < 10^{-3}$ 时走标准 $L_2$ 圆弧解析公式；
/// - 角部第一象限采用归一化梯度除法的数值稳定超椭圆距离近似。
#[inline]
#[must_use]
pub fn sd_superellipse_box(p: [f32; 2], half_size: [f32; 2], radii: [f32; 4], n: f32) -> f32 {
    if !p[0].is_finite()
        || !p[1].is_finite()
        || !half_size[0].is_finite()
        || !half_size[1].is_finite()
    {
        return f32::MAX;
    }
    // 按象限选取对应圆角半径，顺序与 GLSL `sd_rounded_box` 严格一致：
    // p.x > 0: p.y > 0 => BR (radii[2]), else TR (radii[1])
    // p.x <= 0: p.y > 0 => BL (radii[3]), else TL (radii[0])
    let r_raw = if p[0] > 0.0 {
        if p[1] > 0.0 { radii[2] } else { radii[1] }
    } else if p[1] > 0.0 {
        radii[3]
    } else {
        radii[0]
    };
    let r_safe = if r_raw.is_finite() { r_raw } else { 0.0 };
    let max_r = half_size[0].min(half_size[1]).max(0.0);
    let r = r_safe.max(0.0).min(max_r);

    let qx = p[0].abs() - half_size[0] + r;
    let qy = p[1].abs() - half_size[1] + r;

    // 退化为直角或标准 L2 圆弧（n == 2）时走标准欧氏圆弧公式。
    if r <= 1e-4 || !n.is_finite() || n <= 0.0 || (n - CORNER_N_ROUND).abs() < PRESET_EPSILON {
        let outside = qx.max(0.0).hypot(qy.max(0.0));
        let inside = qx.max(qy).min(0.0);
        let sd = outside + inside - r;
        return if sd.is_finite() { sd } else { f32::MAX };
    }

    if qx > 0.0 && qy > 0.0 {
        let n_clamped = n.clamp(CORNER_N_MIN, CORNER_N_MAX);
        // 直接以 max(qx, qy) 归一化，消除 `qx / r` 在小半径 + 远点下的溢出与 `Inf * 0 = NaN` 风险。
        let m_q = qx.max(qy);
        if m_q <= 1e-6 * r {
            return -r;
        }
        let inv_mq = 1.0 / m_q;
        let tx = qx * inv_mq;
        let ty = qy * inv_mq;
        let sum_t = tx.powf(n_clamped) + ty.powf(n_clamped);
        let norm_t = sum_t.powf(1.0 / n_clamped);
        let inv_norm_t = 1.0 / norm_t;
        let gx = (tx * inv_norm_t).powf(n_clamped - 1.0);
        let gy = (ty * inv_norm_t).powf(n_clamped - 1.0);
        let g = gx.hypot(gy);
        let sd = (m_q * norm_t - r) / g.max(1e-4);
        if sd.is_finite() { sd } else { f32::MAX }
    } else {
        let outside = qx.max(0.0).hypot(qy.max(0.0));
        let inside = qx.max(qy).min(0.0);
        let sd = outside + inside - r;
        if sd.is_finite() { sd } else { f32::MAX }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CORNER_N_BEVEL, CORNER_N_IOS_SQUIRCLE, CORNER_N_MAX, CORNER_N_MIN, CORNER_N_ROUND,
        CORNER_N_XIAOMI, canonicalize_corner_n, corner_n_to_css_k, css_k_to_corner_n,
        decode_corner_n_u6, encode_corner_n_u6, sd_superellipse_box,
    };

    /// 标准 L2 圆角矩形 SDF 参考实现（用于校验 n = 2 误差）。
    fn reference_sd_rounded_box(p: [f32; 2], half_size: [f32; 2], radii: [f32; 4]) -> f32 {
        let r = if p[0] > 0.0 {
            if p[1] > 0.0 { radii[2] } else { radii[1] }
        } else if p[1] > 0.0 {
            radii[3]
        } else {
            radii[0]
        };
        let r = r.max(0.0).min(half_size[0].min(half_size[1]).max(0.0));
        let qx = p[0].abs() - half_size[0] + r;
        let qy = p[1].abs() - half_size[1] + r;
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    }

    #[test]
    fn exact_presets_roundtrip_with_dedicated_codes() {
        let cases = [
            (CORNER_N_ROUND, 0_u8),
            (CORNER_N_BEVEL, 1_u8),
            (CORNER_N_XIAOMI, 2_u8),
            (CORNER_N_IOS_SQUIRCLE, 3_u8),
        ];
        for (n, expected_code) in cases {
            let code = encode_corner_n_u6(n);
            assert_eq!(code, expected_code, "preset n={n} must map to exact code");
            assert!(
                (decode_corner_n_u6(code) - n).abs() < 1e-6,
                "preset code={code} must decode back to exact n={n}"
            );
            assert!(
                (canonicalize_corner_n(n) - n).abs() < 1e-6,
                "canonicalize_corner_n must preserve preset n={n}"
            );
        }
        // 误差在 1e-3 以内的近预设值应命中精确预设码。
        assert_eq!(encode_corner_n_u6(2.0005), 0);
        assert_eq!(encode_corner_n_u6(1.0005), 1);
        assert_eq!(encode_corner_n_u6(2.9995), 2);
        assert_eq!(encode_corner_n_u6(4.5005), 3);
    }

    #[test]
    fn log_codes_are_strictly_monotonic_and_bounded() {
        let mut prev = decode_corner_n_u6(4);
        assert!((prev - CORNER_N_MIN).abs() < 1e-5);
        for code in 5_u8..=63_u8 {
            let cur = decode_corner_n_u6(code);
            assert!(
                cur > prev,
                "code {code} ({cur}) must exceed previous ({prev})"
            );
            assert!(
                (CORNER_N_MIN..=CORNER_N_MAX).contains(&cur),
                "decoded value {cur} out of range"
            );
            prev = cur;
        }
        assert!((prev - CORNER_N_MAX).abs() < 1e-4);

        // 高两位掩码安全截断。
        assert!((decode_corner_n_u6(0xC0) - CORNER_N_ROUND).abs() < 1e-6);
        assert!((decode_corner_n_u6(0xC2) - CORNER_N_XIAOMI).abs() < 1e-6);
    }

    #[test]
    fn non_finite_and_out_of_range_inputs_are_safe() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(encode_corner_n_u6(bad), 0);
            assert!((canonicalize_corner_n(bad) - CORNER_N_ROUND).abs() < 1e-6);
        }
        // 超出下界钳制到 Bevel，超出上界钳制到最大码 63。
        assert_eq!(encode_corner_n_u6(-5.0), 1);
        assert_eq!(encode_corner_n_u6(0.25), 1);
        assert_eq!(encode_corner_n_u6(42.0), 63);
        assert!((decode_corner_n_u6(63) - CORNER_N_MAX).abs() < 1e-4);

        // CSS K 转换在 NaN 与极值下均保持有限。
        assert!((corner_n_to_css_k(f32::NAN) - 1.0).abs() < 1e-6);
        assert!((css_k_to_corner_n(f32::NAN) - CORNER_N_ROUND).abs() < 1e-6);
        assert!((corner_n_to_css_k(CORNER_N_ROUND) - 1.0).abs() < 1e-6);
        assert!((css_k_to_corner_n(1.0) - CORNER_N_ROUND).abs() < 1e-6);
        assert!((corner_n_to_css_k(CORNER_N_BEVEL) - 0.0).abs() < 1e-6);
        assert!((css_k_to_corner_n(0.0) - CORNER_N_BEVEL).abs() < 1e-6);
        let k_xiaomi = corner_n_to_css_k(CORNER_N_XIAOMI);
        assert!((css_k_to_corner_n(k_xiaomi) - CORNER_N_XIAOMI).abs() < 1e-5);
    }

    #[test]
    fn canonicalize_corner_n_is_idempotent() {
        for i in 0..=100 {
            let n = CORNER_N_MIN + (CORNER_N_MAX - CORNER_N_MIN) * (i as f32 / 100.0);
            let once = canonicalize_corner_n(n);
            let twice = canonicalize_corner_n(once);
            assert!(
                (once - twice).abs() < 1e-6,
                "canonicalize must be idempotent at n={n}: once={once}, twice={twice}"
            );
        }
    }

    #[test]
    fn n_two_matches_standard_rounded_box_within_tolerance() {
        let half = [50.0, 30.0];
        let radii = [8.0, 12.0, 16.0, 4.0];
        let samples = [
            [0.0, 0.0],
            [45.0, 25.0],
            [-48.0, -28.0],
            [49.0, -29.0],
            [-49.0, 29.0],
            [52.0, 32.0],
            [40.0, 0.0],
            [0.0, 30.0],
        ];
        for p in samples {
            let got = sd_superellipse_box(p, half, radii, CORNER_N_ROUND);
            let expected = reference_sd_rounded_box(p, half, radii);
            assert!(
                (got - expected).abs() < 1e-5,
                "mismatch at {p:?}: got={got}, expected={expected}"
            );
        }
    }

    #[test]
    fn preset_boundaries_are_zero_and_signs_are_consistent() {
        let half = [40.0, 40.0];
        let r = 16.0;
        let radii = [r; 4];

        for n in [
            CORNER_N_BEVEL,
            CORNER_N_ROUND,
            CORNER_N_XIAOMI,
            CORNER_N_IOS_SQUIRCLE,
            8.0,
        ] {
            // 中心在内部（负值），角点外顶点在外部（正值）。
            assert!(
                sd_superellipse_box([0.0, 0.0], half, radii, n) < 0.0,
                "center must be inside for n={n}"
            );
            assert!(
                sd_superellipse_box([40.0, 40.0], half, radii, n) > 0.0,
                "outer corner must be outside for n={n}"
            );

            // 在 45 度角部边界上，u_x = u_y = 2^(-1/n)，精确满足 u_x^n + u_y^n = 1。
            let u_diag = 0.5_f32.powf(1.0 / n);
            let corner_origin = half[0] - r;
            let p_on_boundary = [corner_origin + r * u_diag, corner_origin + r * u_diag];
            let sd_boundary = sd_superellipse_box(p_on_boundary, half, radii, n);
            assert!(
                sd_boundary.abs() < 1e-4,
                "diagonal boundary point must have sd ~= 0 for n={n}, got {sd_boundary}"
            );

            // 沿对角线向内/向外偏移 1px 时符号必须正确。
            let p_in = [p_on_boundary[0] - 1.0, p_on_boundary[1] - 1.0];
            let p_out = [p_on_boundary[0] + 1.0, p_on_boundary[1] + 1.0];
            assert!(
                sd_superellipse_box(p_in, half, radii, n) < 0.0,
                "inner offset must be negative for n={n}"
            );
            assert!(
                sd_superellipse_box(p_out, half, radii, n) > 0.0,
                "outer offset must be positive for n={n}"
            );
        }
    }

    #[test]
    fn quadrant_radii_order_matches_tl_tr_br_bl() {
        let half = [50.0, 50.0];
        // 仅右下角（BR = radii[2]）具有大圆角，其余三角为直角。
        let radii = [0.0, 0.0, 20.0, 0.0];
        // 右下角 (p.x > 0, p.y > 0) 的外角点被裁掉，应为正值。
        assert!(sd_superellipse_box([49.0, 49.0], half, radii, CORNER_N_XIAOMI) > 0.0);
        // 其余三个直角象限的内侧邻近点均在矩形内部（负值）。
        assert!(sd_superellipse_box([-49.0, -49.0], half, radii, CORNER_N_XIAOMI) < 0.0);
        assert!(sd_superellipse_box([49.0, -49.0], half, radii, CORNER_N_XIAOMI) < 0.0);
        assert!(sd_superellipse_box([-49.0, 49.0], half, radii, CORNER_N_XIAOMI) < 0.0);
    }

    #[test]
    fn sd_superellipse_box_survives_non_finite_and_extreme_far_points() {
        let half = [50.0, 50.0];
        let radii = [12.0; 4];

        for bad_p in [
            [f32::NAN, 0.0],
            [0.0, f32::INFINITY],
            [f32::NEG_INFINITY, 1.0],
        ] {
            let sd = sd_superellipse_box(bad_p, half, radii, CORNER_N_XIAOMI);
            assert!(sd.is_finite() && sd > 0.0, "bad point {bad_p:?} got {sd}");
        }
        for bad_half in [[f32::NAN, 50.0], [50.0, f32::INFINITY]] {
            let sd = sd_superellipse_box([0.0, 0.0], bad_half, radii, CORNER_N_XIAOMI);
            assert!(sd.is_finite() && sd > 0.0, "bad half {bad_half:?} got {sd}");
        }

        // 小圆角半径 + 极远采样点（1e35）：旧实现 qx/r 溢出为 Inf 导致 NaN，新实现必须有限且为正。
        let far_sd =
            sd_superellipse_box([1.0e35, 1.0e35], [10.0, 10.0], [1e-3; 4], CORNER_N_XIAOMI);
        assert!(far_sd.is_finite() && far_sd > 0.0, "far_sd={far_sd}");
    }
}
