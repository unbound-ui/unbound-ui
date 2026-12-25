//! GPU 双纹理视觉对比与像素差值管线的高层描述符与 CPU 参考求值器（ADR-0144）。
//!
//! 本模块提供领域无关的 [`CompareDiffParams`] 配置结构、[`CompareDiffParams::to_gpu_params`]
//! 64B ABI 打包器，以及与片元着色器数学语义严格一致的纯函数参考求值器 [`evaluate_compare_texels`]。
//! 支持 5 档对比模式（Wipe / Blend / Blink / Checkerboard / Diff）、5 档差值算子
//! （Signed / Abs / Squared / RelAbs / Tolerance）、4 档视觉映射（Grayscale / PosNeg /
//! Turbo / FalseColorLog）、7 态通道掩码（先通道隔离再求差）、副源越界 UV 透明零值守卫
//! 与 sRGB / Linear 双色彩差值口径。

use crate::data::{
    COMPARE_COLORMAP_FALSE_COLOR_LOG, COMPARE_COLORMAP_GRAYSCALE, COMPARE_COLORMAP_POS_NEG,
    COMPARE_COLORMAP_TURBO, COMPARE_DIFF_OP_ABS, COMPARE_DIFF_OP_REL_ABS, COMPARE_DIFF_OP_SIGNED,
    COMPARE_DIFF_OP_SQUARED, COMPARE_DIFF_OP_TOLERANCE, COMPARE_FLAG_ALPHA_CHECKERBOARD,
    COMPARE_FLAG_COLORBLIND_SAFE, COMPARE_FLAG_LINEAR_DIFF_SPACE,
    COMPARE_FLAG_PRIMARY_LINEAR_SOURCE, COMPARE_FLAG_SCREEN_SPACE_WIPE,
    COMPARE_FLAG_SECOND_LINEAR_SOURCE, COMPARE_FLAG_SWAP_DIRECTION, COMPARE_FLAG_VERTICAL_WIPE,
    COMPARE_FLAG_WIPE_CLIP_RECT, COMPARE_MODE_BLEND, COMPARE_MODE_BLINK, COMPARE_MODE_CHECKERBOARD,
    COMPARE_MODE_DIFF, COMPARE_MODE_WIPE, GpuCompareDiffParams,
};
use crate::inspector::HdrChannelMode;

/// 差值指数增益下界（0 EV，乘数 `1.0`）。
pub const COMPARE_GAIN_EV_MIN: f32 = 0.0;
/// 差值指数增益上界（+8 EV，乘数 `256.0`）。
pub const COMPARE_GAIN_EV_MAX: f32 = 8.0;
/// 相对绝对误差算子（`RelAbs`）分母防除零极小值。
pub const COMPARE_REL_EPSILON: f32 = 1.0e-4;
/// 独立 Alpha 差异棋盘格背景浅灰亮度。
pub const COMPARE_ALPHA_CHECKER_LIGHT: f32 = 0.78;
/// 独立 Alpha 差异棋盘格背景深灰亮度。
pub const COMPARE_ALPHA_CHECKER_DARK: f32 = 0.52;
/// 独立 Alpha 差异棋盘格默认像素边长。
pub const COMPARE_ALPHA_CHECKER_CELL_PX: f32 = 8.0;

/// 双纹理视觉对比模式。
#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CompareMode {
    /// 卷帘分割（支持水平左右或垂直上下分割）。
    Wipe = COMPARE_MODE_WIPE,
    /// 洋葱皮线性叠加混合（`mix(A, B, split_or_alpha)`）。
    Blend = COMPARE_MODE_BLEND,
    /// 闪烁切换（`split_or_alpha < 0.5` 显示 A，否则显示 B）。
    Blink = COMPARE_MODE_BLINK,
    /// 棋盘格交错对比（按 `checker_size` 像素格交替显示 A/B）。
    Checkerboard = COMPARE_MODE_CHECKERBOARD,
    /// 像素差值可视化（结合算子、指数增益与视觉映射输出差值图）。
    #[default]
    Diff = COMPARE_MODE_DIFF,
}

impl CompareMode {
    /// 将枚举转换为 GPU 协议 `u32` 编码值。
    #[inline]
    #[must_use]
    pub const fn to_gpu_u32(self) -> u32 {
        self as u32
    }
}

/// 像素差值算子（5 档）。
#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CompareDiffOp {
    /// 有符号差值（`A - B`；启用 `swap_direction` 时为 `B - A`）。
    Signed = COMPARE_DIFF_OP_SIGNED,
    /// 绝对差值（`|A - B|`）。
    #[default]
    Abs = COMPARE_DIFF_OP_ABS,
    /// 平方差值（`(A - B)^2`）。
    Squared = COMPARE_DIFF_OP_SQUARED,
    /// 相对绝对差值（`|A - B| / (max(|A|, |B|) + eps)`）。
    RelAbs = COMPARE_DIFF_OP_REL_ABS,
    /// 容差阈值高亮（`|A - B| <= threshold` 归零，超限高亮为 `±1.0`）。
    Tolerance = COMPARE_DIFF_OP_TOLERANCE,
}

impl CompareDiffOp {
    /// 将枚举转换为 GPU 协议 `u32` 编码值。
    #[inline]
    #[must_use]
    pub const fn to_gpu_u32(self) -> u32 {
        self as u32
    }
}

/// 差值视觉映射调色板（4 档）。
#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CompareColorMap {
    /// 灰度映射（`Signed` 模式下零差值居中 `0.5`，其余无符号算子零差值为 `0.0`）。
    #[default]
    Grayscale = COMPARE_COLORMAP_GRAYSCALE,
    /// 正负双极映射（默认绿/红，启用 `colorblind_safe` 时切换蓝/橙色盲友好配色）。
    PosNeg = COMPARE_COLORMAP_POS_NEG,
    /// Turbo 感知平滑热力图（6 阶多项式拟合）。
    Turbo = COMPARE_COLORMAP_TURBO,
    /// HDR 对数假彩（覆盖 `1e-4..1e+2` 高动态差值区间）。
    FalseColorLog = COMPARE_COLORMAP_FALSE_COLOR_LOG,
}

impl CompareColorMap {
    /// 将枚举转换为 GPU 协议 `u32` 编码值。
    #[inline]
    #[must_use]
    pub const fn to_gpu_u32(self) -> u32 {
        self as u32
    }
}

/// 面向双纹理视觉对比与像素差值管线的高层配置描述符。
///
/// 通过 [`Self::to_gpu_params`] 打包为 64B [`GpuCompareDiffParams`] 上传至帧级 `scratch_bda4`
/// 缓冲，并可通过 [`evaluate_compare_texels`] 在 CPU 侧执行与片元着色器数学等价的参考求值。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CompareDiffParams {
    /// 对比模式（Wipe / Blend / Blink / Checkerboard / Diff）。
    pub mode: CompareMode,
    /// 像素差值算子（5 档）。
    pub diff_op: CompareDiffOp,
    /// 差值视觉映射（4 档）。
    pub color_map: CompareColorMap,
    /// 7 态通道隔离模式（遵循先通道掩码再求差语义）。
    pub channel_mode: HdrChannelMode,
    /// 副源采样 UV 起点 `(u0, v0)`（默认 `[0.0, 0.0]`）。
    pub second_uv0: [f32; 2],
    /// 副源采样 UV 终点 `(u1, v1)`（默认 `[1.0, 1.0]`）。
    pub second_uv1: [f32; 2],
    /// 副源 B 路亚像素对齐偏移 `(du, dv)`（默认 `[0.0, 0.0]`）。
    pub align_offset_uv: [f32; 2],
    /// 差值指数增益 EV（范围 `[0.0, +8.0]`，实际乘数 `2^gain_ev`）。
    pub gain_ev: f32,
    /// 卷帘位置 / 洋葱皮权重 / 闪烁切换相位（范围 `[0.0, 1.0]`）。
    pub split_or_alpha: f32,
    /// 容差阈值（用于 [`CompareDiffOp::Tolerance`]，默认 `0.0`）。
    pub threshold: f32,
    /// 棋盘格对比模式的单元格边长（像素，最小 `1.0`，默认 `16.0`）。
    pub checker_size: f32,
    /// 是否在线性浮点空间计算差值（`false` = 双 SDR 感知 sRGB 码值空间，`true` = 线性浮点空间）。
    pub linear_diff_space: bool,
    /// 是否翻转差值方向（`Signed` 模式下切换为 `B - A`）。
    pub swap_direction: bool,
    /// 是否在 `PosNeg` 视觉映射下启用蓝/橙色盲友好双极配色。
    pub colorblind_safe: bool,
    /// 独立 Alpha 差异可视化时是否叠加棋盘格背景。
    pub alpha_checkerboard: bool,
    /// 卷帘模式是否使用垂直上下分割（`false` = 水平左右分割）。
    pub vertical_wipe: bool,
    /// 卷帘模式是否在屏幕/视口空间裁切（`false` = 图元局部 UV 空间，`true` = `gl_FragCoord.xy / viewport_size`）。
    pub screen_space_wipe: bool,
    /// 可选子视口/舞台局部逻辑裁剪矩形 `[x, y, width, height]`（仅在 `CompareMode::Wipe` 生效）。
    ///
    /// 指定后，GPU 着色器会将 `gl_FragCoord.xy / pc.dpi_scale` 投影到该局部矩形内归一化，
    /// 彻底修复多窗格或带侧边栏布局下按整窗 `pc.viewport_size` 归一化导致的卷帘偏移。
    pub wipe_clip_rect: Option<[f32; 4]>,
    /// 主纹理采样值是否已为线性浮点空间（跨态混合采样时指导空间归一化）。
    pub primary_linear_source: bool,
    /// 副纹理采样值是否已为线性浮点空间（跨态混合采样时指导空间归一化）。
    pub second_linear_source: bool,
}

impl Default for CompareDiffParams {
    fn default() -> Self {
        Self {
            mode: CompareMode::Diff,
            diff_op: CompareDiffOp::Abs,
            color_map: CompareColorMap::Grayscale,
            channel_mode: HdrChannelMode::Rgba,
            second_uv0: [0.0, 0.0],
            second_uv1: [1.0, 1.0],
            align_offset_uv: [0.0, 0.0],
            gain_ev: 0.0,
            split_or_alpha: 0.5,
            threshold: 0.0,
            checker_size: 16.0,
            linear_diff_space: false,
            swap_direction: false,
            colorblind_safe: false,
            alpha_checkerboard: true,
            vertical_wipe: false,
            screen_space_wipe: false,
            wipe_clip_rect: None,
            primary_linear_source: false,
            second_linear_source: false,
        }
    }
}

impl CompareDiffParams {
    /// 计算钳位后的指数增益线性乘数 `2^clamp(gain_ev, 0.0, 8.0)`。
    #[inline]
    #[must_use]
    pub fn effective_gain(&self) -> f32 {
        let ev = if self.gain_ev.is_finite() {
            self.gain_ev.clamp(COMPARE_GAIN_EV_MIN, COMPARE_GAIN_EV_MAX)
        } else {
            0.0
        };
        if ev.abs() <= 1.0e-6 { 1.0 } else { ev.exp2() }
    }

    /// 将图元归一化局部 UV 映射到副源采样坐标；若任一分量越界 `[0.0, 1.0]` 或非有限则返回 `None`。
    #[inline]
    #[must_use]
    pub fn map_second_uv(&self, local_uv: [f32; 2]) -> Option<[f32; 2]> {
        map_second_uv_raw(
            self.second_uv0,
            self.second_uv1,
            self.align_offset_uv,
            local_uv,
        )
    }

    /// 绑定子视口/舞台局部逻辑裁剪矩形 `[x, y, width, height]`，并同步启用屏幕空间卷帘。
    #[inline]
    #[must_use]
    pub const fn with_wipe_clip_rect(mut self, clip_rect: [f32; 4]) -> Self {
        self.wipe_clip_rect = Some(clip_rect);
        self.screen_space_wipe = true;
        self
    }

    /// 求解与片元着色器 `compute_compare_wipe_coord` 严格一致的卷帘归一化坐标 `[0.0, 1.0]`。
    #[inline]
    #[must_use]
    pub fn compute_wipe_coord(
        &self,
        local_uv: [f32; 2],
        frag_xy: [f32; 2],
        viewport_size: Option<[f32; 2]>,
        dpi_scale: f32,
    ) -> f32 {
        if let Some([rx, ry, rw, rh]) = self.wipe_clip_rect {
            let extent = if self.vertical_wipe { rh } else { rw };
            let origin = if self.vertical_wipe { ry } else { rx };
            if origin.is_finite() && extent.is_finite() && extent > 1.0e-4 {
                let dpi = if dpi_scale.is_finite() && dpi_scale > 1.0e-4 {
                    dpi_scale
                } else {
                    1.0
                };
                let axis_pos = if self.vertical_wipe {
                    frag_xy[1] / dpi
                } else {
                    frag_xy[0] / dpi
                };
                return ((axis_pos - origin) / extent).clamp(0.0, 1.0);
            }
        }
        let wipe_uv = if self.screen_space_wipe {
            if let Some(vp) = viewport_size {
                [
                    (frag_xy[0] / vp[0].max(1.0)).clamp(0.0, 1.0),
                    (frag_xy[1] / vp[1].max(1.0)).clamp(0.0, 1.0),
                ]
            } else {
                local_uv
            }
        } else {
            local_uv
        };
        if self.vertical_wipe {
            wipe_uv[1]
        } else {
            wipe_uv[0]
        }
    }

    /// 将高层配置与副源 Bindless 纹理槽位打包为 64B [`GpuCompareDiffParams`]。
    #[must_use]
    pub fn to_gpu_params(&self, second_texture_slot: u32) -> GpuCompareDiffParams {
        let mut flags = 0u32;
        if self.linear_diff_space {
            flags |= COMPARE_FLAG_LINEAR_DIFF_SPACE;
        }
        if self.swap_direction {
            flags |= COMPARE_FLAG_SWAP_DIRECTION;
        }
        if self.colorblind_safe {
            flags |= COMPARE_FLAG_COLORBLIND_SAFE;
        }
        if self.alpha_checkerboard {
            flags |= COMPARE_FLAG_ALPHA_CHECKERBOARD;
        }
        if self.vertical_wipe {
            flags |= COMPARE_FLAG_VERTICAL_WIPE;
        }
        if self.screen_space_wipe {
            flags |= COMPARE_FLAG_SCREEN_SPACE_WIPE;
        }
        if self.second_linear_source {
            flags |= COMPARE_FLAG_SECOND_LINEAR_SOURCE;
        }
        if self.primary_linear_source {
            flags |= COMPARE_FLAG_PRIMARY_LINEAR_SOURCE;
        }

        let split_or_alpha = if self.split_or_alpha.is_finite() {
            self.split_or_alpha.clamp(0.0, 1.0)
        } else {
            0.5
        };
        let mut threshold = if self.threshold.is_finite() && self.threshold > 0.0 {
            self.threshold
        } else {
            0.0
        };
        let mut checker_size = if self.checker_size.is_finite() && self.checker_size >= 1.0 {
            self.checker_size
        } else {
            1.0
        };

        // 在 COMPARE_MODE_WIPE 下，`threshold` 与 `checker_size` 均闲置，
        // 复用为子视口卷帘轴向逻辑起点与跨度，严格维持 64B ABI 零膨胀。
        if self.mode == CompareMode::Wipe
            && let Some([rx, ry, rw, rh]) = self.wipe_clip_rect
        {
            let origin = if self.vertical_wipe { ry } else { rx };
            let extent = if self.vertical_wipe { rh } else { rw };
            if origin.is_finite() && extent.is_finite() && extent > 1.0e-4 {
                flags |= COMPARE_FLAG_WIPE_CLIP_RECT;
                threshold = origin;
                checker_size = extent;
            }
        }

        GpuCompareDiffParams {
            second_texture_slot,
            mode: self.mode.to_gpu_u32(),
            diff_op: self.diff_op.to_gpu_u32(),
            color_map: self.color_map.to_gpu_u32(),
            second_uv0: self.second_uv0,
            second_uv1: self.second_uv1,
            align_offset_uv: self.align_offset_uv,
            gain: self.effective_gain(),
            split_or_alpha,
            threshold,
            checker_size,
            channel_mode: self.channel_mode as u32,
            flags,
        }
    }
}

/// 根据 64B [`GpuCompareDiffParams`] 映射副源 UV，越界 `[0, 1]` 返回 `None`。
#[inline]
#[must_use]
pub fn map_second_uv_gpu(params: &GpuCompareDiffParams, local_uv: [f32; 2]) -> Option<[f32; 2]> {
    map_second_uv_raw(
        params.second_uv0,
        params.second_uv1,
        params.align_offset_uv,
        local_uv,
    )
}

#[inline]
fn map_second_uv_raw(
    uv0: [f32; 2],
    uv1: [f32; 2],
    align_offset: [f32; 2],
    local_uv: [f32; 2],
) -> Option<[f32; 2]> {
    let u = uv0[0] + (uv1[0] - uv0[0]) * local_uv[0] + align_offset[0];
    let v = uv0[1] + (uv1[1] - uv0[1]) * local_uv[1] + align_offset[1];
    if !u.is_finite() || !v.is_finite() || !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
        None
    } else {
        Some([u, v])
    }
}

/// 标准 IEC 61966-2-1 线性转 sRGB（自动净化非有限值并钳位至 `[0, 1]`）。
#[inline]
fn compare_linear_to_srgb(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        return 0.0;
    }
    if v >= 1.0 {
        return 1.0;
    }
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// 标准 IEC 61966-2-1 sRGB 转线性浮点（自动净化非有限值并钳位至 `[0, 1]`）。
#[inline]
fn compare_srgb_to_linear(v: f32) -> f32 {
    if !v.is_finite() || v <= 0.0 {
        return 0.0;
    }
    if v >= 1.0 {
        return 1.0;
    }
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn sanitize_finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn sanitize_alpha(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn rec709_luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// 将输入采样值按目标差值口径归一化到统一工作空间（sRGB 码值或线性浮点）。
fn normalize_source_rgba(
    raw: [f32; 4],
    source_is_linear: bool,
    linear_diff_space: bool,
) -> [f32; 4] {
    let r = sanitize_finite(raw[0]);
    let g = sanitize_finite(raw[1]);
    let b = sanitize_finite(raw[2]);
    let a = sanitize_alpha(raw[3]);

    if linear_diff_space {
        if source_is_linear {
            [r, g, b, a]
        } else {
            [
                compare_srgb_to_linear(r),
                compare_srgb_to_linear(g),
                compare_srgb_to_linear(b),
                a,
            ]
        }
    } else if source_is_linear {
        [
            compare_linear_to_srgb(r),
            compare_linear_to_srgb(g),
            compare_linear_to_srgb(b),
            a,
        ]
    } else {
        [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), a]
    }
}

/// 将工作空间 RGBA 编码为显示域 sRGB `[0.0, 1.0]` RGBA，并应用 7 态通道隔离。
fn display_channel_isolated(
    rgba: [f32; 4],
    linear_space: bool,
    channel_mode: HdrChannelMode,
) -> [f32; 4] {
    let rgb = if linear_space {
        [
            compare_linear_to_srgb(rgba[0]),
            compare_linear_to_srgb(rgba[1]),
            compare_linear_to_srgb(rgba[2]),
        ]
    } else {
        [
            rgba[0].clamp(0.0, 1.0),
            rgba[1].clamp(0.0, 1.0),
            rgba[2].clamp(0.0, 1.0),
        ]
    };
    let a = rgba[3].clamp(0.0, 1.0);
    match channel_mode {
        HdrChannelMode::Rgba => [rgb[0], rgb[1], rgb[2], a],
        HdrChannelMode::Rgb => [rgb[0], rgb[1], rgb[2], 1.0],
        HdrChannelMode::Red => [rgb[0], rgb[0], rgb[0], 1.0],
        HdrChannelMode::Green => [rgb[1], rgb[1], rgb[1], 1.0],
        HdrChannelMode::Blue => [rgb[2], rgb[2], rgb[2], 1.0],
        HdrChannelMode::Alpha => [a, a, a, 1.0],
        HdrChannelMode::Luma => {
            let l = rec709_luma(rgb).clamp(0.0, 1.0);
            [l, l, l, 1.0]
        }
    }
}

/// 计算 Turbo 感知平滑热力图（6 阶多项式拟合，输入自动钳位至 `[0, 1]`）。
#[must_use]
pub fn turbo_colormap(t: f32) -> [f32; 3] {
    let x = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let x2 = x * x;
    let x3 = x2 * x;
    let x4 = x2 * x2;
    let x5 = x4 * x;
    let r = (0.135_721_38 + 4.615_392_6 * x - 42.660_324 * x2 + 132.131_09 * x3 - 152.942_4 * x4
        + 59.286_38 * x5)
        .clamp(0.0, 1.0);
    let g = (0.091_402_61 + 2.194_188_4 * x + 4.842_966_6 * x2 - 14.185_033 * x3
        + 4.277_298_5 * x4
        + 2.829_566 * x5)
        .clamp(0.0, 1.0);
    let b = (0.106_673_3 + 12.641_946 * x - 60.582_047 * x2 + 110.362_77 * x3 - 89.903_11 * x4
        + 27.348_25 * x5)
        .clamp(0.0, 1.0);
    [r, g, b]
}

/// 计算 HDR 对数假彩映射（覆盖 `log2(m) ∈ [-12, +6]`，零差值映射为纯黑）。
#[must_use]
pub fn false_color_log_colormap(magnitude: f32) -> [f32; 3] {
    if !magnitude.is_finite() || magnitude <= 1.0e-6 {
        return [0.0, 0.0, 0.0];
    }
    const MIN_LOG2: f32 = -12.0;
    const MAX_LOG2: f32 = 6.0;
    let t = ((magnitude.log2() - MIN_LOG2) / (MAX_LOG2 - MIN_LOG2)).clamp(0.0, 1.0);

    // 6 段高对比停靠色：深靛 → 蓝 → 青 → 黄 → 红 → 白。
    const STOPS: [[f32; 3]; 6] = [
        [0.08, 0.02, 0.28],
        [0.05, 0.25, 0.85],
        [0.0, 0.80, 0.90],
        [0.98, 0.90, 0.12],
        [0.95, 0.15, 0.08],
        [1.0, 1.0, 1.0],
    ];
    let scaled = t * 5.0;
    let idx = (scaled.floor() as usize).min(4);
    let frac = (scaled - idx as f32).clamp(0.0, 1.0);
    let c0 = STOPS[idx];
    let c1 = STOPS[idx + 1];
    [
        c0[0] + (c1[0] - c0[0]) * frac,
        c0[1] + (c1[1] - c0[1]) * frac,
        c0[2] + (c1[2] - c0[2]) * frac,
    ]
}

/// 按 7 态通道掩码计算主/副纹素在当前口径下的原始差值统计量：
/// 返回 `(signed_diff, abs_diff, squared_diff, rel_abs_diff)`。
fn compute_channel_diff_metrics(
    a: [f32; 4],
    b: [f32; 4],
    channel_mode: HdrChannelMode,
    swap_direction: bool,
) -> (f32, f32, f32, f32) {
    let dir = |va: f32, vb: f32| -> f32 { if swap_direction { vb - va } else { va - vb } };
    let rel = |va: f32, vb: f32| -> f32 {
        (va - vb).abs() / (va.abs().max(vb.abs()) + COMPARE_REL_EPSILON)
    };

    match channel_mode {
        HdrChannelMode::Rgba => {
            let d0 = dir(a[0], b[0]);
            let d1 = dir(a[1], b[1]);
            let d2 = dir(a[2], b[2]);
            let d3 = dir(a[3], b[3]);
            let signed = (d0 + d1 + d2 + d3) * 0.25;
            let abs = d0.abs().max(d1.abs()).max(d2.abs()).max(d3.abs());
            let sq = (d0 * d0 + d1 * d1 + d2 * d2 + d3 * d3) * 0.25;
            let r = rel(a[0], b[0])
                .max(rel(a[1], b[1]))
                .max(rel(a[2], b[2]))
                .max(rel(a[3], b[3]));
            (signed, abs, sq, r)
        }
        HdrChannelMode::Rgb => {
            let d0 = dir(a[0], b[0]);
            let d1 = dir(a[1], b[1]);
            let d2 = dir(a[2], b[2]);
            let signed = (d0 + d1 + d2) / 3.0;
            let abs = d0.abs().max(d1.abs()).max(d2.abs());
            let sq = (d0 * d0 + d1 * d1 + d2 * d2) / 3.0;
            let r = rel(a[0], b[0]).max(rel(a[1], b[1])).max(rel(a[2], b[2]));
            (signed, abs, sq, r)
        }
        HdrChannelMode::Red => {
            let d = dir(a[0], b[0]);
            (d, d.abs(), d * d, rel(a[0], b[0]))
        }
        HdrChannelMode::Green => {
            let d = dir(a[1], b[1]);
            (d, d.abs(), d * d, rel(a[1], b[1]))
        }
        HdrChannelMode::Blue => {
            let d = dir(a[2], b[2]);
            (d, d.abs(), d * d, rel(a[2], b[2]))
        }
        HdrChannelMode::Alpha => {
            let d = dir(a[3], b[3]);
            (d, d.abs(), d * d, rel(a[3], b[3]))
        }
        HdrChannelMode::Luma => {
            let la = rec709_luma([a[0], a[1], a[2]]);
            let lb = rec709_luma([b[0], b[1], b[2]]);
            let d = dir(la, lb);
            (d, d.abs(), d * d, rel(la, lb))
        }
    }
}

/// 将差值结果 `(signed_val, magnitude)` 经视觉映射转换为显示域 sRGB `[f32; 3]`。
fn apply_color_map(
    signed_val: f32,
    magnitude: f32,
    diff_op: CompareDiffOp,
    color_map: CompareColorMap,
    colorblind_safe: bool,
) -> [f32; 3] {
    match color_map {
        CompareColorMap::Grayscale => {
            if diff_op == CompareDiffOp::Signed {
                let v = (0.5 + 0.5 * signed_val.clamp(-1.0, 1.0)).clamp(0.0, 1.0);
                [v, v, v]
            } else {
                let v = magnitude.clamp(0.0, 1.0);
                [v, v, v]
            }
        }
        CompareColorMap::PosNeg => {
            let s = signed_val.clamp(-1.0, 1.0);
            if colorblind_safe {
                if s >= 0.0 {
                    [0.0, 0.45 * s, 0.90 * s]
                } else {
                    let n = -s;
                    [0.95 * n, 0.50 * n, 0.0]
                }
            } else if s >= 0.0 {
                [0.0, s, 0.0]
            } else {
                [-s, 0.0, 0.0]
            }
        }
        CompareColorMap::Turbo => turbo_colormap(magnitude),
        CompareColorMap::FalseColorLog => false_color_log_colormap(magnitude),
    }
}

/// 纯函数 CPU 参考求值器：对主/副纹理采样值执行与片元着色器数学等价的双纹理对比与差值求值。
///
/// - `primary_rgba`: 主纹理采样值（按 `params.primary_linear_source` 解释为线性浮点或 sRGB 码值）。
/// - `second_rgba`: 副纹理采样值；若为 `None` 或 `local_uv` 映射后副源 UV 超出 `[0.0, 1.0]`，
///   自动回落为透明零值 `[0.0, 0.0, 0.0, 0.0]`（严禁边缘钳制伪差异）。
/// - `local_uv`: 图元归一化局部坐标 `[u, v]`（用于卷帘分割与副源 UV 越界守卫）。
/// - `frag_xy`: 片元屏幕像素坐标 `[x, y]`（用于棋盘格对比模式与独立 Alpha 差异棋盘格底）。
/// - `params`: 高层对比差值配置。
///
/// 返回显示域 sRGB `[0.0, 1.0]` RGBA，可直接与离屏 `*_SRGB` 回读字节逐像素比对。
#[must_use]
pub fn evaluate_compare_texels(
    primary_rgba: [f32; 4],
    second_rgba: Option<[f32; 4]>,
    local_uv: [f32; 2],
    frag_xy: [f32; 2],
    params: &CompareDiffParams,
) -> [f32; 4] {
    evaluate_compare_texels_in_viewport(primary_rgba, second_rgba, local_uv, frag_xy, None, params)
}

/// 在可选视口尺寸下执行与片元着色器数学等价的双纹理对比参考求值。
///
/// 当 `params.screen_space_wipe` 为 `true` 且提供了 `viewport_size` 时，卷帘模式使用
/// `clamp(frag_xy / max(viewport_size, 1.0), 0.0, 1.0)` 作为分割坐标，确保分割线始终
/// 锚定在屏幕/视口水平或垂直轴上，不随图元旋转或镜像翻转。
#[must_use]
pub fn evaluate_compare_texels_in_viewport(
    primary_rgba: [f32; 4],
    second_rgba: Option<[f32; 4]>,
    local_uv: [f32; 2],
    frag_xy: [f32; 2],
    viewport_size: Option<[f32; 2]>,
    params: &CompareDiffParams,
) -> [f32; 4] {
    evaluate_compare_texels_in_viewport_scaled(
        primary_rgba,
        second_rgba,
        local_uv,
        frag_xy,
        viewport_size,
        1.0,
        params,
    )
}

/// 在指定视口尺寸与 `dpi_scale` 下执行与片元着色器数学等价的双纹理对比参考求值。
///
/// 支持 `params.wipe_clip_rect` 子视口局部逻辑坐标归一化，确保在高 DPI（如 1.5x / 2.0x）
/// 与任意多窗格偏移下与 GPU `compute_compare_wipe_coord` 逐像素一致。
#[must_use]
pub fn evaluate_compare_texels_in_viewport_scaled(
    primary_rgba: [f32; 4],
    second_rgba: Option<[f32; 4]>,
    local_uv: [f32; 2],
    frag_xy: [f32; 2],
    viewport_size: Option<[f32; 2]>,
    dpi_scale: f32,
    params: &CompareDiffParams,
) -> [f32; 4] {
    let second_in_bounds = params.map_second_uv(local_uv).is_some();
    let raw_b = if second_in_bounds {
        second_rgba.unwrap_or([0.0; 4])
    } else {
        [0.0; 4]
    };

    let a = normalize_source_rgba(
        primary_rgba,
        params.primary_linear_source,
        params.linear_diff_space,
    );
    let b = normalize_source_rgba(raw_b, params.second_linear_source, params.linear_diff_space);

    match params.mode {
        CompareMode::Wipe => {
            let split = if params.split_or_alpha.is_finite() {
                params.split_or_alpha.clamp(0.0, 1.0)
            } else {
                0.5
            };
            let coord = params.compute_wipe_coord(local_uv, frag_xy, viewport_size, dpi_scale);
            let chosen = if coord < split { a } else { b };
            display_channel_isolated(chosen, params.linear_diff_space, params.channel_mode)
        }
        CompareMode::Blend => {
            let t = if params.split_or_alpha.is_finite() {
                params.split_or_alpha.clamp(0.0, 1.0)
            } else {
                0.5
            };
            let inv_t = 1.0 - t;
            let blended = [
                a[0] * inv_t + b[0] * t,
                a[1] * inv_t + b[1] * t,
                a[2] * inv_t + b[2] * t,
                a[3] * inv_t + b[3] * t,
            ];
            display_channel_isolated(blended, params.linear_diff_space, params.channel_mode)
        }
        CompareMode::Blink => {
            let show_a = !params.split_or_alpha.is_finite() || params.split_or_alpha < 0.5;
            let chosen = if show_a { a } else { b };
            display_channel_isolated(chosen, params.linear_diff_space, params.channel_mode)
        }
        CompareMode::Checkerboard => {
            let cell = if params.checker_size.is_finite() && params.checker_size >= 1.0 {
                params.checker_size
            } else {
                1.0
            };
            let cx = (frag_xy[0] / cell).floor() as i32;
            let cy = (frag_xy[1] / cell).floor() as i32;
            let pick_a = (cx.wrapping_add(cy) & 1) == 0;
            let chosen = if pick_a { a } else { b };
            display_channel_isolated(chosen, params.linear_diff_space, params.channel_mode)
        }
        CompareMode::Diff => {
            let (raw_signed, raw_abs, raw_sq, raw_rel) =
                compute_channel_diff_metrics(a, b, params.channel_mode, params.swap_direction);
            let gain = params.effective_gain();
            let threshold = if params.threshold.is_finite() && params.threshold > 0.0 {
                params.threshold
            } else {
                0.0
            };

            let (signed_val, magnitude) = match params.diff_op {
                CompareDiffOp::Signed => {
                    let s = raw_signed * gain;
                    (s, s.abs())
                }
                CompareDiffOp::Abs => {
                    let m = raw_abs * gain;
                    (m, m)
                }
                CompareDiffOp::Squared => {
                    let m = raw_sq * gain;
                    (m, m)
                }
                CompareDiffOp::RelAbs => {
                    let m = raw_rel * gain;
                    (m, m)
                }
                CompareDiffOp::Tolerance => {
                    if raw_abs <= threshold {
                        (0.0, 0.0)
                    } else {
                        let s = if raw_signed < 0.0 { -1.0 } else { 1.0 };
                        (s, 1.0)
                    }
                }
            };

            let mut rgb = apply_color_map(
                signed_val,
                magnitude,
                params.diff_op,
                params.color_map,
                params.colorblind_safe,
            );

            // 独立 Alpha 差异模式叠加棋盘格底，使透明差异与零差异在视觉上清晰可辨。
            if params.channel_mode == HdrChannelMode::Alpha && params.alpha_checkerboard {
                let cx = (frag_xy[0] / COMPARE_ALPHA_CHECKER_CELL_PX).floor() as i32;
                let cy = (frag_xy[1] / COMPARE_ALPHA_CHECKER_CELL_PX).floor() as i32;
                let bg = if (cx.wrapping_add(cy) & 1) == 0 {
                    COMPARE_ALPHA_CHECKER_LIGHT
                } else {
                    COMPARE_ALPHA_CHECKER_DARK
                };
                let weight = magnitude.clamp(0.0, 1.0);
                let inv = 1.0 - weight;
                rgb = [
                    bg * inv + rgb[0] * weight,
                    bg * inv + rgb[1] * weight,
                    bg * inv + rgb[2] * weight,
                ];
            }

            [rgb[0], rgb[1], rgb[2], 1.0]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn to_gpu_params_packs_all_fields_and_flags_accurately() {
        let params = CompareDiffParams {
            mode: CompareMode::Diff,
            diff_op: CompareDiffOp::Tolerance,
            color_map: CompareColorMap::PosNeg,
            channel_mode: HdrChannelMode::Luma,
            second_uv0: [0.1, 0.2],
            second_uv1: [0.9, 0.8],
            align_offset_uv: [0.02, -0.01],
            gain_ev: 3.0,
            split_or_alpha: 0.75,
            threshold: 0.05,
            checker_size: 24.0,
            linear_diff_space: true,
            swap_direction: true,
            colorblind_safe: true,
            alpha_checkerboard: true,
            vertical_wipe: true,
            screen_space_wipe: true,
            primary_linear_source: true,
            second_linear_source: true,
            wipe_clip_rect: None,
        };
        let gpu = params.to_gpu_params(77);
        assert_eq!(gpu.second_texture_slot, 77);
        assert_eq!(gpu.mode, COMPARE_MODE_DIFF);
        assert_eq!(gpu.diff_op, COMPARE_DIFF_OP_TOLERANCE);
        assert_eq!(gpu.color_map, COMPARE_COLORMAP_POS_NEG);
        assert_eq!(gpu.second_uv0, [0.1, 0.2]);
        assert_eq!(gpu.second_uv1, [0.9, 0.8]);
        assert_eq!(gpu.align_offset_uv, [0.02, -0.01]);
        assert!(approx_eq(gpu.gain, 8.0, 1e-5));
        assert!(approx_eq(gpu.split_or_alpha, 0.75, 1e-6));
        assert!(approx_eq(gpu.threshold, 0.05, 1e-6));
        assert!(approx_eq(gpu.checker_size, 24.0, 1e-6));
        assert_eq!(gpu.channel_mode, HdrChannelMode::Luma as u32);
        let expected_flags = COMPARE_FLAG_LINEAR_DIFF_SPACE
            | COMPARE_FLAG_SWAP_DIRECTION
            | COMPARE_FLAG_COLORBLIND_SAFE
            | COMPARE_FLAG_ALPHA_CHECKERBOARD
            | COMPARE_FLAG_VERTICAL_WIPE
            | COMPARE_FLAG_SCREEN_SPACE_WIPE
            | COMPARE_FLAG_SECOND_LINEAR_SOURCE
            | COMPARE_FLAG_PRIMARY_LINEAR_SOURCE;
        assert_eq!(gpu.flags, expected_flags);
    }

    #[test]
    fn gain_ev_is_clamped_to_zero_through_eight() {
        let mut p = CompareDiffParams {
            gain_ev: -4.0,
            ..Default::default()
        };
        assert!(approx_eq(p.effective_gain(), 1.0, 1e-6));
        p.gain_ev = 8.0;
        assert!(approx_eq(p.effective_gain(), 256.0, 1e-4));
        p.gain_ev = 20.0;
        assert!(approx_eq(p.effective_gain(), 256.0, 1e-4));
        p.gain_ev = f32::NAN;
        assert!(approx_eq(p.effective_gain(), 1.0, 1e-6));
    }

    #[test]
    fn diff_operators_all_five_behave_deterministically() {
        let a = [0.6, 0.6, 0.6, 1.0];
        let b = [0.2, 0.2, 0.2, 1.0];
        let uv = [0.5, 0.5];
        let xy = [4.0, 4.0];

        // 1. Signed (A - B = +0.4 -> Grayscale 0.5 + 0.2 = 0.7)
        let mut p = CompareDiffParams {
            mode: CompareMode::Diff,
            diff_op: CompareDiffOp::Signed,
            color_map: CompareColorMap::Grayscale,
            channel_mode: HdrChannelMode::Rgb,
            ..Default::default()
        };
        let out_pos = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert!(approx_eq(out_pos[0], 0.7, 1e-5));

        // Signed 方向翻转 (B - A = -0.4 -> Grayscale 0.5 - 0.2 = 0.3)
        p.swap_direction = true;
        let out_neg = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert!(approx_eq(out_neg[0], 0.3, 1e-5));

        // 2. Abs (|0.6 - 0.2| = 0.4)
        p.swap_direction = false;
        p.diff_op = CompareDiffOp::Abs;
        let out_abs = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert!(approx_eq(out_abs[0], 0.4, 1e-5));

        // 3. Squared (0.4^2 = 0.16)
        p.diff_op = CompareDiffOp::Squared;
        let out_sq = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert!(approx_eq(out_sq[0], 0.16, 1e-5));

        // 4. RelAbs (0.4 / (0.6 + 1e-4) ≈ 0.6665556)
        p.diff_op = CompareDiffOp::RelAbs;
        let out_rel = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert!(approx_eq(
            out_rel[0],
            0.4 / (0.6 + COMPARE_REL_EPSILON),
            1e-5
        ));

        // 5. Tolerance：容差内归零，超限高亮 1.0。
        p.diff_op = CompareDiffOp::Tolerance;
        p.threshold = 0.5;
        let out_tol_ok = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert_eq!(out_tol_ok, [0.0, 0.0, 0.0, 1.0]);
        p.threshold = 0.3;
        let out_tol_hit = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert_eq!(out_tol_hit, [1.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn color_maps_cover_posneg_colorblind_turbo_and_false_color_log() {
        let a = [0.8, 0.8, 0.8, 1.0];
        let b = [0.3, 0.3, 0.3, 1.0];
        let uv = [0.5, 0.5];
        let xy = [2.0, 2.0];

        // PosNeg 默认绿正红负
        let mut p = CompareDiffParams {
            mode: CompareMode::Diff,
            diff_op: CompareDiffOp::Signed,
            color_map: CompareColorMap::PosNeg,
            channel_mode: HdrChannelMode::Rgb,
            ..Default::default()
        };
        let pos_rg = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert!(approx_eq(pos_rg[0], 0.0, 1e-5));
        assert!(approx_eq(pos_rg[1], 0.5, 1e-5));
        assert!(approx_eq(pos_rg[2], 0.0, 1e-5));

        p.swap_direction = true;
        let neg_rg = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert!(approx_eq(neg_rg[0], 0.5, 1e-5));
        assert!(approx_eq(neg_rg[1], 0.0, 1e-5));
        assert!(approx_eq(neg_rg[2], 0.0, 1e-5));

        // PosNeg 色盲友好蓝正橙负
        p.colorblind_safe = true;
        p.swap_direction = false;
        let pos_cb = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert!(pos_cb[2] > pos_cb[1] && approx_eq(pos_cb[0], 0.0, 1e-5));

        p.swap_direction = true;
        let neg_cb = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert!(neg_cb[0] > neg_cb[1] && approx_eq(neg_cb[2], 0.0, 1e-5));

        // Turbo 在低/中/高差值产生区分明显的色彩且保持在 [0, 1]
        p.color_map = CompareColorMap::Turbo;
        p.diff_op = CompareDiffOp::Abs;
        let turbo_zero = evaluate_compare_texels(a, Some(a), uv, xy, &p);
        let turbo_mid = evaluate_compare_texels(a, Some(b), uv, xy, &p);
        assert_ne!(turbo_zero, turbo_mid);
        for c in turbo_mid {
            assert!((0.0..=1.0).contains(&c));
        }

        // FalseColorLog：零差值纯黑，微弱 SDR 1 LSB 与 HDR 强差值均有非黑区分。
        p.color_map = CompareColorMap::FalseColorLog;
        let log_zero = evaluate_compare_texels(a, Some(a), uv, xy, &p);
        assert_eq!(log_zero, [0.0, 0.0, 0.0, 1.0]);
        let log_small = evaluate_compare_texels(
            [1.0 / 255.0, 0.0, 0.0, 1.0],
            Some([0.0, 0.0, 0.0, 1.0]),
            uv,
            xy,
            &p,
        );
        assert!(log_small[0] + log_small[1] + log_small[2] > 0.1);
        p.linear_diff_space = true;
        p.primary_linear_source = true;
        p.second_linear_source = true;
        let log_hdr = evaluate_compare_texels(
            [32.0, 0.0, 0.0, 1.0],
            Some([0.0, 0.0, 0.0, 1.0]),
            uv,
            xy,
            &p,
        );
        assert!(log_hdr[0] > 0.9);
    }

    #[test]
    fn seven_channel_modes_mask_before_diff_and_alpha_uses_checkerboard() {
        let a = [1.0, 0.0, 0.5, 0.8];
        let b = [0.0, 0.0, 0.5, 0.8];
        let uv = [0.5, 0.5];

        let mut p = CompareDiffParams {
            mode: CompareMode::Diff,
            diff_op: CompareDiffOp::Abs,
            color_map: CompareColorMap::Grayscale,
            ..Default::default()
        };

        // 仅 R 通道有差异 1.0，G/B/A 完全相同。
        p.channel_mode = HdrChannelMode::Red;
        assert!(approx_eq(
            evaluate_compare_texels(a, Some(b), uv, [0.0, 0.0], &p)[0],
            1.0,
            1e-5
        ));
        p.channel_mode = HdrChannelMode::Green;
        assert!(approx_eq(
            evaluate_compare_texels(a, Some(b), uv, [0.0, 0.0], &p)[0],
            0.0,
            1e-5
        ));
        p.channel_mode = HdrChannelMode::Blue;
        assert!(approx_eq(
            evaluate_compare_texels(a, Some(b), uv, [0.0, 0.0], &p)[0],
            0.0,
            1e-5
        ));
        p.channel_mode = HdrChannelMode::Luma;
        assert!(approx_eq(
            evaluate_compare_texels(a, Some(b), uv, [0.0, 0.0], &p)[0],
            0.2126,
            1e-4
        ));
        p.channel_mode = HdrChannelMode::Rgb;
        assert!(approx_eq(
            evaluate_compare_texels(a, Some(b), uv, [0.0, 0.0], &p)[0],
            1.0,
            1e-5
        ));
        p.channel_mode = HdrChannelMode::Rgba;
        assert!(approx_eq(
            evaluate_compare_texels(a, Some(b), uv, [0.0, 0.0], &p)[0],
            1.0,
            1e-5
        ));

        // 独立 Alpha 模式：零差异时直接露出棋盘格底（相邻 8px 格亮度不同）。
        p.channel_mode = HdrChannelMode::Alpha;
        p.alpha_checkerboard = true;
        let cell_even = evaluate_compare_texels(a, Some(b), uv, [2.0, 2.0], &p);
        let cell_odd = evaluate_compare_texels(a, Some(b), uv, [10.0, 2.0], &p);
        assert!(approx_eq(cell_even[0], COMPARE_ALPHA_CHECKER_LIGHT, 1e-5));
        assert!(approx_eq(cell_odd[0], COMPARE_ALPHA_CHECKER_DARK, 1e-5));

        // Alpha 有明显差异时覆盖棋盘格底。
        let b_alpha_diff = [1.0, 0.0, 0.5, 0.0];
        let alpha_hit = evaluate_compare_texels(a, Some(b_alpha_diff), uv, [10.0, 2.0], &p);
        assert!(alpha_hit[0] > COMPARE_ALPHA_CHECKER_DARK + 0.2);
    }

    #[test]
    fn blend_wipe_blink_and_checkerboard_modes_work() {
        let a = [1.0, 0.0, 0.0, 1.0];
        let b = [0.0, 0.0, 1.0, 1.0];

        // Wipe 水平与垂直
        let mut p = CompareDiffParams {
            mode: CompareMode::Wipe,
            split_or_alpha: 0.5,
            ..Default::default()
        };
        assert_eq!(
            evaluate_compare_texels(a, Some(b), [0.25, 0.8], [0.0, 0.0], &p),
            a
        );
        assert_eq!(
            evaluate_compare_texels(a, Some(b), [0.75, 0.2], [0.0, 0.0], &p),
            b
        );
        p.vertical_wipe = true;
        assert_eq!(
            evaluate_compare_texels(a, Some(b), [0.75, 0.2], [0.0, 0.0], &p),
            a
        );
        assert_eq!(
            evaluate_compare_texels(a, Some(b), [0.25, 0.8], [0.0, 0.0], &p),
            b
        );

        // Blend 0.25
        p.mode = CompareMode::Blend;
        p.split_or_alpha = 0.25;
        let blended = evaluate_compare_texels(a, Some(b), [0.5, 0.5], [0.0, 0.0], &p);
        assert!(approx_eq(blended[0], 0.75, 1e-5));
        assert!(approx_eq(blended[2], 0.25, 1e-5));

        // Blink
        p.mode = CompareMode::Blink;
        p.split_or_alpha = 0.0;
        assert_eq!(
            evaluate_compare_texels(a, Some(b), [0.5, 0.5], [0.0, 0.0], &p),
            a
        );
        p.split_or_alpha = 1.0;
        assert_eq!(
            evaluate_compare_texels(a, Some(b), [0.5, 0.5], [0.0, 0.0], &p),
            b
        );

        // Checkerboard 16px
        p.mode = CompareMode::Checkerboard;
        p.checker_size = 16.0;
        assert_eq!(
            evaluate_compare_texels(a, Some(b), [0.5, 0.5], [4.0, 4.0], &p),
            a
        );
        assert_eq!(
            evaluate_compare_texels(a, Some(b), [0.5, 0.5], [20.0, 4.0], &p),
            b
        );
    }

    #[test]
    fn out_of_bounds_second_uv_falls_back_to_transparent_zero() {
        let a = [0.5, 0.5, 0.5, 1.0];
        let b = [0.5, 0.5, 0.5, 1.0];
        // 对齐偏移导致 local_uv = [0.9, 0.5] 映射到副源 u = 1.15 > 1.0（越界）。
        let p = CompareDiffParams {
            mode: CompareMode::Diff,
            diff_op: CompareDiffOp::Abs,
            color_map: CompareColorMap::Grayscale,
            channel_mode: HdrChannelMode::Rgb,
            align_offset_uv: [0.25, 0.0],
            ..Default::default()
        };
        assert!(p.map_second_uv([0.5, 0.5]).is_some());
        assert!(p.map_second_uv([0.9, 0.5]).is_none());

        // 界内相同像素差值为 0；越界后副源回落透明零值，差值应为 |0.5 - 0.0| = 0.5。
        let in_bounds = evaluate_compare_texels(a, Some(b), [0.5, 0.5], [0.0, 0.0], &p);
        assert!(approx_eq(in_bounds[0], 0.0, 1e-6));
        let oob = evaluate_compare_texels(a, Some(b), [0.9, 0.5], [0.0, 0.0], &p);
        assert!(approx_eq(oob[0], 0.5, 1e-5));
    }

    #[test]
    fn sdr_vs_linear_diff_space_produces_distinct_dark_tone_sensitivity() {
        // 暗部 1 LSB 码值差异（1/255 vs 0）在 sRGB 码值空间为 1/255 ≈ 0.00392，
        // 而在静态线性空间仅约 (1/255)/12.92 ≈ 0.000303，两者应严格区分。
        let a = [1.0 / 255.0, 0.0, 0.0, 1.0];
        let b = [0.0, 0.0, 0.0, 1.0];
        let mut p = CompareDiffParams {
            mode: CompareMode::Diff,
            diff_op: CompareDiffOp::Abs,
            color_map: CompareColorMap::Grayscale,
            channel_mode: HdrChannelMode::Red,
            gain_ev: 6.0, // 64x 增益以放大暗部差异
            linear_diff_space: false,
            ..Default::default()
        };
        let sdr_out = evaluate_compare_texels(a, Some(b), [0.5, 0.5], [0.0, 0.0], &p);
        p.linear_diff_space = true;
        let lin_out = evaluate_compare_texels(a, Some(b), [0.5, 0.5], [0.0, 0.0], &p);

        assert!(approx_eq(sdr_out[0], 64.0 / 255.0, 1e-4));
        assert!(lin_out[0] < sdr_out[0] * 0.15);
    }

    #[test]
    fn screen_space_wipe_stays_axis_aligned_across_rotations_and_mirrors() {
        let a = [1.0, 0.0, 0.0, 1.0];
        let b = [0.0, 0.0, 1.0, 1.0];
        let viewport = [1000.0, 500.0];
        let split = 0.4;

        // 覆盖 0°/90°/180°/270°/斜角 37° 旋转与水平/垂直镜像，模拟变换后的任意 local_uv。
        let rotated_or_mirrored_uvs = [
            ("0deg", [0.9, 0.8]),
            ("90deg", [0.8, 0.1]),
            ("180deg", [0.1, 0.2]),
            ("270deg", [0.2, 0.9]),
            ("oblique_37deg", [0.73, 0.19]),
            ("flip_x", [0.95, 0.5]),
            ("flip_y", [0.5, 0.95]),
            ("flip_xy", [0.05, 0.05]),
        ];

        // 水平卷帘（垂直分割线）：仅由 frag_xy.x / viewport.x 决定，与 local_uv 无关。
        let horiz = CompareDiffParams {
            mode: CompareMode::Wipe,
            split_or_alpha: split,
            vertical_wipe: false,
            screen_space_wipe: true,
            ..Default::default()
        };
        for (label, uv) in rotated_or_mirrored_uvs {
            assert_eq!(
                evaluate_compare_texels_in_viewport(
                    a,
                    Some(b),
                    uv,
                    [399.0, 450.0],
                    Some(viewport),
                    &horiz
                ),
                a,
                "horizontal screen-space wipe left side failed for {label}"
            );
            assert_eq!(
                evaluate_compare_texels_in_viewport(
                    a,
                    Some(b),
                    uv,
                    [401.0, 50.0],
                    Some(viewport),
                    &horiz
                ),
                b,
                "horizontal screen-space wipe right side failed for {label}"
            );
        }

        // 垂直卷帘（水平分割线）：仅由 frag_xy.y / viewport.y 决定，与 local_uv 无关。
        let vert = CompareDiffParams {
            vertical_wipe: true,
            ..horiz
        };
        for (label, uv) in rotated_or_mirrored_uvs {
            assert_eq!(
                evaluate_compare_texels_in_viewport(
                    a,
                    Some(b),
                    uv,
                    [900.0, 199.0],
                    Some(viewport),
                    &vert
                ),
                a,
                "vertical screen-space wipe top side failed for {label}"
            );
            assert_eq!(
                evaluate_compare_texels_in_viewport(
                    a,
                    Some(b),
                    uv,
                    [100.0, 201.0],
                    Some(viewport),
                    &vert
                ),
                b,
                "vertical screen-space wipe bottom side failed for {label}"
            );
        }

        // 默认关闭 screen_space_wipe 时仍保持既有局部 UV 卷帘语义（向后兼容）。
        let legacy = CompareDiffParams {
            mode: CompareMode::Wipe,
            split_or_alpha: 0.5,
            vertical_wipe: false,
            screen_space_wipe: false,
            ..Default::default()
        };
        assert_eq!(
            evaluate_compare_texels_in_viewport(
                a,
                Some(b),
                [0.2, 0.5],
                [900.0, 250.0],
                Some(viewport),
                &legacy
            ),
            a
        );
        assert_eq!(
            evaluate_compare_texels_in_viewport(
                a,
                Some(b),
                [0.8, 0.5],
                [100.0, 250.0],
                Some(viewport),
                &legacy
            ),
            b
        );
    }

    #[test]
    fn shaders_enforce_screen_space_wipe_and_secondary_rotation_contract() {
        let uber_common = include_str!("../shaders/uber_common.slang");
        let screen_wipe_checks = uber_common
            .matches("COMPARE_FLAG_SCREEN_SPACE_WIPE")
            .count();
        assert!(
            screen_wipe_checks >= 2,
            "uber_common.slang must check COMPARE_FLAG_SCREEN_SPACE_WIPE in compare wipe helper and evaluation paths"
        );
        assert!(
            uber_common.matches("compute_compare_wipe_coord(").count() >= 3,
            "uber_common.slang must define and call compute_compare_wipe_coord in both evaluate_compare_diff and evaluate_compare_with_inspector"
        );
        assert!(
            uber_common.contains("float2 second_tile = rotate_ccw90"),
            "uber_common.slang must rotate secondary compare source synchronously with rotate_ccw90"
        );
        assert!(
            uber_common.contains("* second_tile"),
            "uber_common.slang must map second_uv through second_tile rather than unrotated tile"
        );
        for (name, src) in [
            (
                "uber.frag.slang",
                include_str!("../shaders/uber.frag.slang"),
            ),
            (
                "exploded_uber.frag.slang",
                include_str!("../shaders/exploded_uber.frag.slang"),
            ),
        ] {
            assert!(
                src.contains("import uber_common;"),
                "{name} must import shared uber_common module"
            );
        }
        let common = include_str!("../shaders/common.slang");
        assert!(
            common.contains(
                "public static const uint COMPARE_FLAG_SCREEN_SPACE_WIPE     = (1u << 7);"
            )
        );
        assert!(
            common.contains(
                "public static const uint COMPARE_FLAG_WIPE_CLIP_RECT        = (1u << 8);"
            )
        );
        assert!(
            common.contains("public static const uint IMAGE_FLAG_TRANSPARENT_BORDER = (1u << 17);")
        );
        assert!(
            uber_common.contains("compute_compare_wipe_coord"),
            "uber_common.slang must route wipe coord through compute_compare_wipe_coord"
        );
        assert!(
            uber_common.contains("need_primary = coord < split;"),
            "uber_common.slang must prune opposite-side texture sampling in COMPARE_MODE_WIPE"
        );
    }

    #[test]
    fn sub_viewport_wipe_clip_rect_handles_offset_and_dpi_scale() {
        // 1920x1080 窗口内，左侧边栏宽 300dp，右侧子视口为 [300, 60, 800, 600]，dpi_scale = 2.0。
        let params = CompareDiffParams {
            mode: CompareMode::Wipe,
            split_or_alpha: 0.5,
            ..Default::default()
        }
        .with_wipe_clip_rect([300.0, 60.0, 800.0, 600.0]);

        let gpu = params.to_gpu_params(7);
        assert_eq!(std::mem::size_of::<GpuCompareDiffParams>(), 64);
        assert_ne!(gpu.flags & COMPARE_FLAG_WIPE_CLIP_RECT, 0);
        assert!((gpu.threshold - 300.0).abs() < 1e-4);
        assert!((gpu.checker_size - 800.0).abs() < 1e-4);

        // 逻辑 x = 699.0（物理 x = 1398.0）< 700.0（中线）=> 主源 A。
        let left = evaluate_compare_texels_in_viewport_scaled(
            [1.0, 0.0, 0.0, 1.0],
            Some([0.0, 0.0, 1.0, 1.0]),
            [0.5, 0.5],
            [1398.0, 600.0],
            Some([3840.0, 2160.0]),
            2.0,
            &params,
        );
        assert!(left[0] > 0.9 && left[2] < 0.1);

        // 逻辑 x = 701.0（物理 x = 1402.0）> 700.0（中线）=> 副源 B。
        let right = evaluate_compare_texels_in_viewport_scaled(
            [1.0, 0.0, 0.0, 1.0],
            Some([0.0, 0.0, 1.0, 1.0]),
            [0.5, 0.5],
            [1402.0, 600.0],
            Some([3840.0, 2160.0]),
            2.0,
            &params,
        );
        assert!(right[2] > 0.9 && right[0] < 0.1);
    }
}
