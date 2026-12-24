//! Unbound 引擎的基础标量、向量、色彩与变换数学库。
//!
//! 本 crate 中的所有类型均为 `Copy`、零堆分配，并在跨 CPU/GPU 边界时
//! 标记 `#[repr(C)]`。刻意避免使用泛型标量 trait：渲染器在热路径上
//! 仅使用 `f32`：三个正交缩放层最终合并为单一的 `f32` 设备空间变换。
//!

#![forbid(unsafe_op_in_unsafe_fn)]
#![warn(missing_debug_implementations)]

pub mod anchor;
pub mod color;
pub mod corner;
pub mod f16;
pub mod rect;
pub mod transform;
pub mod vec2;

pub use anchor::RectAnchor;
pub use color::{Color, Oklab, Oklch, Srgba};
pub use corner::{
    CORNER_N_BEVEL, CORNER_N_IOS_SQUIRCLE, CORNER_N_MAX, CORNER_N_MIN, CORNER_N_ROUND,
    CORNER_N_XIAOMI, canonicalize_corner_n, corner_n_to_css_k, css_k_to_corner_n,
    decode_corner_n_u6, encode_corner_n_u6, sd_superellipse_box,
};
pub use f16::{f16_to_f32, f32_to_f16};
pub use rect::{Rect, project_rounded_radii};
pub use transform::Affine2;
pub use vec2::Vec2;

/// 单个画布分块在世界像素中的逻辑尺寸（4096² 网格）。
pub const CHUNK_SIZE: f32 = 4096.0;

/// [`CHUNK_SIZE`] 的倒数，预计算以确保与着色器端数学运算完全一致。
pub const INV_CHUNK_SIZE: f32 = 1.0 / CHUNK_SIZE;

/// 布局层与动画层共用的钳制辅助函数。
#[inline]
#[must_use]
pub fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// 无 panic 安全的浮点数钳制原语。
///
/// 与标准库 [`f32::clamp`] 不同，本函数绝不因 `min > max` 或 `NaN` 触发 panic，
/// 且在任何输入组合下均返回有限浮点数：
/// - 当 `min` 与 `max` 均非 `NaN` 且 `min > max` 时，视为可用空间上限不足，直接收敛至 `max`；
/// - 当 `val` 为 `NaN` 时，优先回退到有效下界，若边界均非有限则回退为 `0.0`；
/// - 当 `val` 为 `±Inf` 时，按有效有限边界截断，边界非有限时回退为 `0.0`；
/// - 当 `min` 或 `max` 为 `NaN` 时忽略该无效边界，仅应用另一侧有效边界。
#[inline]
#[must_use]
pub fn clamp_safe(val: f32, min: f32, max: f32) -> f32 {
    let has_min = !min.is_nan();
    let has_max = !max.is_nan();

    let (lo, hi) = match (has_min, has_max) {
        (true, true) => {
            if min > max {
                (max, max)
            } else {
                (min, max)
            }
        }
        (true, false) => (min, f32::INFINITY),
        (false, true) => (f32::NEG_INFINITY, max),
        (false, false) => {
            return if val.is_finite() { val } else { 0.0 };
        }
    };

    if val.is_nan() {
        if lo.is_finite() {
            return lo;
        }
        if hi.is_finite() {
            return hi;
        }
        return 0.0;
    }

    let clamped = if val < lo {
        lo
    } else if val > hi {
        hi
    } else {
        val
    };

    if clamped.is_finite() {
        clamped
    } else if lo.is_finite() {
        lo
    } else if hi.is_finite() {
        hi
    } else {
        0.0
    }
}

/// [`clamp_safe`] 的 `f64` 版本，供表单数值字段与高精度外部范围校验使用。
#[inline]
#[must_use]
pub fn clamp_safe_f64(val: f64, min: f64, max: f64) -> f64 {
    let has_min = !min.is_nan();
    let has_max = !max.is_nan();

    let (lo, hi) = match (has_min, has_max) {
        (true, true) => {
            if min > max {
                (max, max)
            } else {
                (min, max)
            }
        }
        (true, false) => (min, f64::INFINITY),
        (false, true) => (f64::NEG_INFINITY, max),
        (false, false) => {
            return if val.is_finite() { val } else { 0.0 };
        }
    };

    if val.is_nan() {
        if lo.is_finite() {
            return lo;
        }
        if hi.is_finite() {
            return hi;
        }
        return 0.0;
    }

    let clamped = if val < lo {
        lo
    } else if val > hi {
        hi
    } else {
        val
    };

    if clamped.is_finite() {
        clamped
    } else if lo.is_finite() {
        lo
    } else if hi.is_finite() {
        hi
    } else {
        0.0
    }
}

/// 纯线性插值：当 `t` 超出 `0..=1` 时不限制过冲——弹簧动画依赖过冲，
/// 因此此处保留朴素线性插值。
#[inline]
#[must_use]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 将设备空间坐标对齐到物理像素网格。
///
/// 用于静态 UI 节点：`round(pos * dpi) / dpi` 可使 1px
/// 边框保持锐利，避免跨越两个像素中心产生模糊。
#[inline]
#[must_use]
pub fn snap_to_pixel(v: f32, dpi_scale: f32) -> f32 {
    if !v.is_finite() {
        return 0.0;
    }
    if dpi_scale <= 0.0 || !dpi_scale.is_finite() {
        return v;
    }
    let scaled = v * dpi_scale;
    if !scaled.is_finite() {
        return v;
    }
    scaled.round() / dpi_scale
}

/// 将长度（宽度/高度）对齐到整物理像素，下限为一物理像素，
/// 以防对齐后的几何体退化为零。
#[inline]
#[must_use]
pub fn snap_size_to_pixel(v: f32, dpi_scale: f32) -> f32 {
    if dpi_scale <= 0.0 || !dpi_scale.is_finite() {
        return if v.is_finite() { v } else { 0.0 };
    }
    let inv_dpi = 1.0 / dpi_scale;
    if !v.is_finite() {
        return if inv_dpi.is_finite() { inv_dpi } else { 0.0 };
    }
    let scaled = v * dpi_scale;
    if !scaled.is_finite() {
        return if v > inv_dpi { v } else { inv_dpi };
    }
    let snapped = scaled.round();
    (if snapped < 1.0 { 1.0 } else { snapped }) * inv_dpi
}

/// 当 `v` 为可用的有限数值时返回 `true`（供布局合法性检查使用）。
#[inline]
#[must_use]
pub fn is_finite(v: f32) -> bool {
    v.is_finite()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_snap_rounds_to_device_grid() {
        // 1.5x DPI：10.2 逻辑像素 -> 15.3 物理像素 -> 15 -> 10.0 逻辑像素
        assert_eq!(snap_to_pixel(10.2, 1.5), 10.0);
        assert!((snap_to_pixel(10.34, 1.5) - 10.666_667).abs() < 1e-5);
        assert!((snap_to_pixel(10.4, 1.5) - 10.666_667).abs() < 1e-5);
        // 已对齐的值保持不变。
        assert_eq!(snap_to_pixel(12.0, 1.0), 12.0);
        assert_eq!(snap_to_pixel(12.0, 2.0), 12.0);
    }

    #[test]
    fn pixel_snap_survives_degenerate_dpi() {
        assert_eq!(snap_to_pixel(3.3, 0.0), 3.3);
        assert_eq!(snap_to_pixel(3.3, f32::NAN), 3.3);
        assert_eq!(snap_size_to_pixel(0.1, 0.0), 0.1);
    }

    #[test]
    fn sizes_never_collapse_to_zero() {
        assert_eq!(snap_size_to_pixel(0.1, 1.0), 1.0);
        assert_eq!(snap_size_to_pixel(0.4, 2.0), 0.5);
    }

    #[test]
    fn pixel_snap_sanitizes_non_finite_and_overflow_inputs() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(snap_to_pixel(bad, 2.0), 0.0);
            assert_eq!(snap_to_pixel(bad, 0.0), 0.0);
            assert_eq!(snap_size_to_pixel(bad, 2.0), 0.5);
            assert_eq!(snap_size_to_pixel(bad, 0.0), 0.0);
        }
        let huge = 1.0e38_f32;
        assert!(snap_to_pixel(huge, 4.0).is_finite());
        assert!(snap_size_to_pixel(huge, 4.0).is_finite());
    }

    #[test]
    fn chunk_constants_are_consistent() {
        assert_eq!(CHUNK_SIZE * INV_CHUNK_SIZE, 1.0);
        assert_eq!(CHUNK_SIZE, 4096.0);
    }

    #[test]
    fn clamp_safe_handles_normal_and_inverted_ranges() {
        assert_eq!(clamp_safe(5.0, 0.0, 10.0), 5.0);
        assert_eq!(clamp_safe(-2.0, 0.0, 10.0), 0.0);
        assert_eq!(clamp_safe(18.0, 0.0, 10.0), 10.0);

        // `min > max` 时不 panic，并尊重可用上限 `max`。
        assert_eq!(clamp_safe(50.0, 40.0, 36.0), 36.0);
        assert_eq!(clamp_safe(10.0, 40.0, 36.0), 36.0);
        assert_eq!(clamp_safe(38.0, 40.0, 36.0), 36.0);
    }

    #[test]
    fn clamp_safe_handles_nan_and_infinities_without_panicking() {
        assert_eq!(clamp_safe(f32::NAN, 10.0, 20.0), 10.0);
        assert_eq!(clamp_safe(f32::NAN, 40.0, 36.0), 36.0);
        assert_eq!(clamp_safe(f32::NAN, f32::NEG_INFINITY, 20.0), 20.0);
        assert_eq!(clamp_safe(f32::NAN, f32::NAN, f32::NAN), 0.0);

        assert_eq!(clamp_safe(f32::INFINITY, 10.0, 20.0), 20.0);
        assert_eq!(clamp_safe(f32::NEG_INFINITY, 10.0, 20.0), 10.0);
        assert_eq!(clamp_safe(f32::INFINITY, 10.0, f32::INFINITY), 10.0);
        assert_eq!(clamp_safe(f32::NEG_INFINITY, f32::NEG_INFINITY, 20.0), 20.0);
        assert_eq!(
            clamp_safe(f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY),
            0.0
        );

        assert_eq!(clamp_safe(5.0, f32::NAN, 10.0), 5.0);
        assert_eq!(clamp_safe(15.0, f32::NAN, 10.0), 10.0);
        assert_eq!(clamp_safe(5.0, 10.0, f32::NAN), 10.0);
        assert_eq!(clamp_safe(5.0, f32::NAN, f32::NAN), 5.0);

        // 穷举非有限组合均返回有限值。
        let samples = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -10.0, 0.0, 10.0];
        for &v in &samples {
            for &lo in &samples {
                for &hi in &samples {
                    assert!(
                        clamp_safe(v, lo, hi).is_finite(),
                        "clamp_safe({v}, {lo}, {hi}) must be finite"
                    );
                }
            }
        }
    }

    #[test]
    fn clamp_safe_f64_handles_inverted_and_non_finite_bounds() {
        assert_eq!(clamp_safe_f64(5.0, 0.0, 10.0), 5.0);
        assert_eq!(clamp_safe_f64(50.0, 100.0, 10.0), 10.0);
        assert_eq!(clamp_safe_f64(f64::NAN, 10.0, 20.0), 10.0);
        assert_eq!(clamp_safe_f64(f64::INFINITY, 10.0, 20.0), 20.0);
        assert_eq!(clamp_safe_f64(f64::NEG_INFINITY, 10.0, 20.0), 10.0);
        assert_eq!(
            clamp_safe_f64(f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY),
            0.0
        );
    }
}
