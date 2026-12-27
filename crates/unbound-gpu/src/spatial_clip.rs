use core::f32::consts::{PI, TAU};

use crate::data::{
    GpuSpatialClipParams, SPATIAL_CLIP_FLAG_ANTI_ALIAS, SPATIAL_CLIP_FLAG_LOWER_OPEN,
    SPATIAL_CLIP_FLAG_NORMALIZED_RECT, SPATIAL_CLIP_FLAG_UPPER_OPEN, SPATIAL_CLIP_MODE_LINEAR_BAND,
    SPATIAL_CLIP_MODE_NONE, SPATIAL_CLIP_MODE_RADIAL_WEDGE,
};

#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SpatialClipMode {
    #[default]
    None = SPATIAL_CLIP_MODE_NONE,
    LinearBand = SPATIAL_CLIP_MODE_LINEAR_BAND,
    RadialWedge = SPATIAL_CLIP_MODE_RADIAL_WEDGE,
}

impl SpatialClipMode {
    #[inline]
    #[must_use]
    pub const fn to_gpu_u32(self) -> u32 {
        self as u32
    }

    #[inline]
    #[must_use]
    pub const fn from_u32(v: u32) -> Self {
        match v {
            SPATIAL_CLIP_MODE_LINEAR_BAND => Self::LinearBand,
            SPATIAL_CLIP_MODE_RADIAL_WEDGE => Self::RadialWedge,
            _ => Self::None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SpatialClipParams {
    pub mode: SpatialClipMode,
    pub rect: [f32; 4],
    pub normalized_rect: bool,
    pub anchor_or_center: [f32; 2],
    pub theta_rad: f32,
    pub t_min: Option<f32>,
    pub t_max: Option<f32>,
    pub start_angle_rad: f32,
    pub end_angle_rad: f32,
    pub full_circle: bool,
    pub feather_px: f32,
}

impl Default for SpatialClipParams {
    fn default() -> Self {
        Self::none()
    }
}

impl SpatialClipParams {
    #[must_use]
    pub const fn none() -> Self {
        Self {
            mode: SpatialClipMode::None,
            rect: [0.0, 0.0, 0.0, 0.0],
            normalized_rect: false,
            anchor_or_center: [0.5, 0.5],
            theta_rad: 0.0,
            t_min: None,
            t_max: None,
            start_angle_rad: 0.0,
            end_angle_rad: 0.0,
            full_circle: false,
            feather_px: 0.0,
        }
    }

    #[must_use]
    pub const fn linear_band(
        rect: [f32; 4],
        theta_rad: f32,
        t_min: Option<f32>,
        t_max: Option<f32>,
    ) -> Self {
        Self {
            mode: SpatialClipMode::LinearBand,
            rect,
            normalized_rect: true,
            anchor_or_center: [0.5, 0.5],
            theta_rad,
            t_min,
            t_max,
            start_angle_rad: 0.0,
            end_angle_rad: 0.0,
            full_circle: false,
            feather_px: 0.0,
        }
    }

    #[must_use]
    pub const fn linear_band_logical(
        anchor: [f32; 2],
        theta_rad: f32,
        t_min: Option<f32>,
        t_max: Option<f32>,
    ) -> Self {
        Self {
            mode: SpatialClipMode::LinearBand,
            rect: [0.0, 0.0, 0.0, 0.0],
            normalized_rect: false,
            anchor_or_center: anchor,
            theta_rad,
            t_min,
            t_max,
            start_angle_rad: 0.0,
            end_angle_rad: 0.0,
            full_circle: false,
            feather_px: 0.0,
        }
    }

    #[must_use]
    pub const fn radial_wedge(
        rect: [f32; 4],
        center_norm: [f32; 2],
        start_angle_rad: f32,
        end_angle_rad: f32,
    ) -> Self {
        Self {
            mode: SpatialClipMode::RadialWedge,
            rect,
            normalized_rect: true,
            anchor_or_center: center_norm,
            theta_rad: 0.0,
            t_min: None,
            t_max: None,
            start_angle_rad,
            end_angle_rad,
            full_circle: false,
            feather_px: 0.0,
        }
    }

    #[must_use]
    pub const fn radial_wedge_logical(
        center: [f32; 2],
        start_angle_rad: f32,
        end_angle_rad: f32,
    ) -> Self {
        Self {
            mode: SpatialClipMode::RadialWedge,
            rect: [0.0, 0.0, 0.0, 0.0],
            normalized_rect: false,
            anchor_or_center: center,
            theta_rad: 0.0,
            t_min: None,
            t_max: None,
            start_angle_rad,
            end_angle_rad,
            full_circle: false,
            feather_px: 0.0,
        }
    }

    #[inline]
    #[must_use]
    pub const fn with_anti_alias(mut self, feather_px: f32) -> Self {
        self.feather_px = feather_px;
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_anchor(mut self, anchor_or_center: [f32; 2]) -> Self {
        self.anchor_or_center = anchor_or_center;
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_full_circle(mut self, full_circle: bool) -> Self {
        self.full_circle = full_circle;
        self
    }

    #[must_use]
    pub fn to_gpu_params(&self) -> GpuSpatialClipParams {
        let feather = sanitize_non_negative(self.feather_px);
        let mut flags = 0u32;
        if feather > 0.0 {
            flags |= SPATIAL_CLIP_FLAG_ANTI_ALIAS;
        }
        if self.normalized_rect {
            flags |= SPATIAL_CLIP_FLAG_NORMALIZED_RECT;
        }
        let rect_origin = [sanitize_finite(self.rect[0]), sanitize_finite(self.rect[1])];
        let rect_size = [
            sanitize_non_negative(self.rect[2]),
            sanitize_non_negative(self.rect[3]),
        ];
        let origin_or_center = [
            sanitize_finite(self.anchor_or_center[0]),
            sanitize_finite(self.anchor_or_center[1]),
        ];

        match self.mode {
            SpatialClipMode::None => GpuSpatialClipParams::default(),
            SpatialClipMode::LinearBand => {
                let theta = sanitize_finite(self.theta_rad);
                let (sin_t, cos_t) = theta.sin_cos();
                let t_min = match self.t_min {
                    Some(v) if v.is_finite() => v,
                    _ => {
                        flags |= SPATIAL_CLIP_FLAG_LOWER_OPEN;
                        0.0
                    }
                };
                let t_max = match self.t_max {
                    Some(v) if v.is_finite() => v,
                    _ => {
                        flags |= SPATIAL_CLIP_FLAG_UPPER_OPEN;
                        0.0
                    }
                };
                GpuSpatialClipParams {
                    mode: SPATIAL_CLIP_MODE_LINEAR_BAND,
                    flags,
                    feather_px: feather,
                    _pad0: 0,
                    rect_origin,
                    rect_size,
                    origin_or_center,
                    dir_or_bounds: [cos_t, sin_t],
                    band_range: [t_min, t_max],
                    _reserved: [0, 0],
                }
            }
            SpatialClipMode::RadialWedge => {
                let start = wrap_angle_tau(sanitize_finite(self.start_angle_rad));
                let end_raw = sanitize_finite(self.end_angle_rad);
                let end = wrap_angle_tau(end_raw);
                let sweep = if self.full_circle {
                    TAU
                } else {
                    let raw_delta = end_raw - sanitize_finite(self.start_angle_rad);
                    if raw_delta >= TAU - 1.0e-5 {
                        TAU
                    } else if raw_delta.abs() <= 1.0e-7 {
                        0.0
                    } else {
                        wrap_angle_tau(end - start)
                    }
                };
                GpuSpatialClipParams {
                    mode: SPATIAL_CLIP_MODE_RADIAL_WEDGE,
                    flags,
                    feather_px: feather,
                    _pad0: 0,
                    rect_origin,
                    rect_size,
                    origin_or_center,
                    dir_or_bounds: [start, sweep],
                    band_range: [start, end],
                    _reserved: [0, 0],
                }
            }
        }
    }
}

#[must_use]
pub fn build_parallel_stripe_clips(
    rect: [f32; 4],
    theta_rad: f32,
    splits: &[f32],
) -> Vec<SpatialClipParams> {
    if splits.is_empty() {
        return vec![SpatialClipParams::none()];
    }
    let layer_count = splits.len() + 1;
    let mut out = Vec::with_capacity(layer_count);
    for idx in 0..layer_count {
        let t_min = if idx == 0 {
            None
        } else {
            Some(splits[idx - 1])
        };
        let t_max = if idx + 1 == layer_count {
            None
        } else {
            Some(splits[idx])
        };
        out.push(SpatialClipParams::linear_band(
            rect, theta_rad, t_min, t_max,
        ));
    }
    out
}

#[must_use]
pub fn build_radial_pie_clips(
    rect: [f32; 4],
    center_norm: [f32; 2],
    ray_angles_rad: &[f32],
) -> Vec<SpatialClipParams> {
    if ray_angles_rad.len() < 2 {
        return vec![SpatialClipParams::none()];
    }
    let mut sorted: Vec<f32> = ray_angles_rad
        .iter()
        .map(|&a| wrap_angle_tau(sanitize_finite(a)))
        .collect();
    sorted.sort_by(f32::total_cmp);
    let count = sorted.len();
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let start = sorted[i];
        let end = sorted[(i + 1) % count];
        out.push(SpatialClipParams::radial_wedge(
            rect,
            center_norm,
            start,
            end,
        ));
    }
    out
}

#[inline]
fn sanitize_finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn sanitize_non_negative(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
#[must_use]
pub fn wrap_angle_tau(angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    let mut wrapped = angle.rem_euclid(TAU);
    if wrapped >= TAU || wrapped < 0.0 {
        wrapped = 0.0;
    }
    wrapped
}

#[must_use]
pub fn evaluate_spatial_clip_coverage(
    frag_xy: [f32; 2],
    dpi_scale: f32,
    params: &GpuSpatialClipParams,
) -> f32 {
    if params.mode == SPATIAL_CLIP_MODE_NONE {
        return 1.0;
    }
    let dpi = if dpi_scale.is_finite() && dpi_scale > 1.0e-4 {
        dpi_scale
    } else {
        1.0
    };
    let logical_x = sanitize_finite(frag_xy[0]) / dpi;
    let logical_y = sanitize_finite(frag_xy[1]) / dpi;

    let normalized_rect = (params.flags & SPATIAL_CLIP_FLAG_NORMALIZED_RECT) != 0;
    let anti_alias = (params.flags & SPATIAL_CLIP_FLAG_ANTI_ALIAS) != 0;
    let feather = sanitize_non_negative(params.feather_px);
    let use_aa = anti_alias && feather > 0.0;

    if params.mode == SPATIAL_CLIP_MODE_LINEAR_BAND {
        let lower_open = (params.flags & SPATIAL_CLIP_FLAG_LOWER_OPEN) != 0;
        let upper_open = (params.flags & SPATIAL_CLIP_FLAG_UPPER_OPEN) != 0;
        if lower_open && upper_open {
            return 1.0;
        }
        let raw_nx = sanitize_finite(params.dir_or_bounds[0]);
        let raw_ny = sanitize_finite(params.dir_or_bounds[1]);
        let n_len = raw_nx.hypot(raw_ny);
        let (nx, ny) = if n_len > 1.0e-6 {
            (raw_nx / n_len, raw_ny / n_len)
        } else {
            (1.0, 0.0)
        };
        let t_min = sanitize_finite(params.band_range[0]);
        let t_max = sanitize_finite(params.band_range[1]);
        if !lower_open && !upper_open && t_min >= t_max {
            return 0.0;
        }

        let (anchor_x, anchor_y, span) = if normalized_rect {
            let rx = sanitize_finite(params.rect_origin[0]);
            let ry = sanitize_finite(params.rect_origin[1]);
            let rw = sanitize_non_negative(params.rect_size[0]);
            let rh = sanitize_non_negative(params.rect_size[1]);
            let ax = rx + sanitize_finite(params.origin_or_center[0]) * rw;
            let ay = ry + sanitize_finite(params.origin_or_center[1]) * rh;
            let s = (nx.abs() * rw + ny.abs() * rh).max(1.0e-4);
            (ax, ay, s)
        } else {
            (
                sanitize_finite(params.origin_or_center[0]),
                sanitize_finite(params.origin_or_center[1]),
                1.0,
            )
        };

        let proj = (logical_x - anchor_x) * nx + (logical_y - anchor_y) * ny;
        let val = if normalized_rect {
            proj / span + 0.5
        } else {
            proj
        };

        if !use_aa {
            let pass_lo = lower_open || val >= t_min;
            let pass_hi = upper_open || val < t_max;
            return if pass_lo && pass_hi { 1.0 } else { 0.0 };
        }

        let dist_lo = (val - t_min) * span;
        let dist_hi = (t_max - val) * span;
        let cov_lo = if lower_open {
            1.0
        } else {
            (0.5 + dist_lo / feather).clamp(0.0, 1.0)
        };
        let cov_hi = if upper_open {
            1.0
        } else {
            (0.5 + dist_hi / feather).clamp(0.0, 1.0)
        };
        return cov_lo.min(cov_hi);
    }

    if params.mode == SPATIAL_CLIP_MODE_RADIAL_WEDGE {
        let start = wrap_angle_tau(sanitize_finite(params.dir_or_bounds[0]));
        let sweep = sanitize_non_negative(params.dir_or_bounds[1]);
        if sweep <= 1.0e-7 {
            return 0.0;
        }
        if sweep >= TAU - 1.0e-5 {
            return 1.0;
        }

        let (cx, cy) = if normalized_rect {
            let rx = sanitize_finite(params.rect_origin[0]);
            let ry = sanitize_finite(params.rect_origin[1]);
            let rw = sanitize_non_negative(params.rect_size[0]);
            let rh = sanitize_non_negative(params.rect_size[1]);
            (
                rx + sanitize_finite(params.origin_or_center[0]) * rw,
                ry + sanitize_finite(params.origin_or_center[1]) * rh,
            )
        } else {
            (
                sanitize_finite(params.origin_or_center[0]),
                sanitize_finite(params.origin_or_center[1]),
            )
        };

        let dx = logical_x - cx;
        let dy = logical_y - cy;

        if !use_aa {
            let r = dx.hypot(dy);
            let mut phi = if r <= 1.0e-6 { 0.0 } else { dy.atan2(dx) };
            if phi < 0.0 {
                phi += TAU;
            }
            if phi >= TAU {
                phi = 0.0;
            }
            let mut rel = phi - start;
            if rel < 0.0 {
                rel += TAU;
            }
            if rel >= TAU {
                rel -= TAU;
            }
            return if rel < sweep { 1.0 } else { 0.0 };
        }

        let end = wrap_angle_tau(start + sweep);
        let (s0, c0) = start.sin_cos();
        let (s1, c1) = end.sin_cos();
        let sd_start = -dx * s0 + dy * c0;
        let sd_end = dx * s1 - dy * c1;
        let sd_wedge = if sweep <= PI {
            sd_start.min(sd_end)
        } else {
            sd_start.max(sd_end)
        };
        return (0.5 + sd_wedge / feather).clamp(0.0, 1.0);
    }

    1.0
}

#[must_use]
pub fn evaluate_spatial_clip_params(
    frag_xy: [f32; 2],
    dpi_scale: f32,
    params: &SpatialClipParams,
) -> f32 {
    let gpu = params.to_gpu_params();
    evaluate_spatial_clip_coverage(frag_xy, dpi_scale, &gpu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_mode_passes_through_everywhere() {
        let p = SpatialClipParams::none().to_gpu_params();
        assert_eq!(p.mode, SPATIAL_CLIP_MODE_NONE);
        for &(x, y) in &[
            (-100.5, -50.5),
            (0.5, 0.5),
            (512.5, 384.5),
            (4096.5, 2160.5),
        ] {
            assert_eq!(evaluate_spatial_clip_coverage([x, y], 1.0, &p), 1.0);
            assert_eq!(evaluate_spatial_clip_coverage([x, y], 1.5, &p), 1.0);
            assert_eq!(evaluate_spatial_clip_coverage([x, y], 2.0, &p), 1.0);
        }
    }

    #[test]
    fn linear_band_horizontal_vertical_and_arbitrary_angles() {
        let rect = [100.0, 50.0, 400.0, 200.0];
        let left = SpatialClipParams::linear_band(rect, 0.0, None, Some(0.5)).to_gpu_params();
        let right = SpatialClipParams::linear_band(rect, 0.0, Some(0.5), None).to_gpu_params();
        assert_eq!(
            evaluate_spatial_clip_coverage([299.5, 150.5], 1.0, &left),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([299.5, 150.5], 1.0, &right),
            0.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([300.0, 150.5], 1.0, &left),
            0.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([300.0, 150.5], 1.0, &right),
            1.0
        );

        let top = SpatialClipParams::linear_band(rect, 90.0_f32.to_radians(), None, Some(0.5))
            .to_gpu_params();
        let bottom = SpatialClipParams::linear_band(rect, 90.0_f32.to_radians(), Some(0.5), None)
            .to_gpu_params();
        assert_eq!(
            evaluate_spatial_clip_coverage([300.5, 149.5], 1.0, &top),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([300.5, 149.5], 1.0, &bottom),
            0.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([300.5, 150.5], 1.0, &top),
            0.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([300.5, 150.5], 1.0, &bottom),
            1.0
        );

        for &dpi in &[1.0_f32, 1.5, 2.0] {
            assert_eq!(
                evaluate_spatial_clip_coverage([299.5 * dpi, 150.5 * dpi], dpi, &left),
                1.0
            );
            assert_eq!(
                evaluate_spatial_clip_coverage([300.5 * dpi, 150.5 * dpi], dpi, &right),
                1.0
            );
        }
    }

    #[test]
    fn linear_band_seamless_partition_across_angles_and_layer_counts() {
        let rect = [40.0, 20.0, 200.0, 160.0];
        let angles_deg = [0.0_f32, 37.5, 45.0, 90.0, 180.0, 270.0, 359.9];
        let dpis = [1.0_f32, 1.5, 2.0];

        for &deg in &angles_deg {
            let theta = deg.to_radians();
            for n in 2..=8usize {
                let splits: Vec<f32> = (1..n).map(|k| k as f32 / n as f32).collect();
                let clips: Vec<GpuSpatialClipParams> =
                    build_parallel_stripe_clips(rect, theta, &splits)
                        .into_iter()
                        .map(|c| c.to_gpu_params())
                        .collect();
                assert_eq!(clips.len(), n);

                for &dpi in &dpis {
                    for py in 0..24 {
                        for px in 0..24 {
                            let frag = [
                                (rect[0] + (px as f32 + 0.5) * (rect[2] / 24.0)) * dpi,
                                (rect[1] + (py as f32 + 0.5) * (rect[3] / 24.0)) * dpi,
                            ];
                            let mut hits = 0usize;
                            let mut sum = 0.0_f32;
                            for c in &clips {
                                let cov = evaluate_spatial_clip_coverage(frag, dpi, c);
                                assert!(cov == 0.0 || cov == 1.0);
                                if cov > 0.5 {
                                    hits += 1;
                                }
                                sum += cov;
                            }
                            assert_eq!(
                                hits, 1,
                                "angle={deg} n={n} dpi={dpi} px={px} py={py} expected exactly 1 hit"
                            );
                            assert!((sum - 1.0).abs() < 1.0e-6);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn linear_band_anti_alias_complements_across_shared_seam() {
        let rect = [0.0, 0.0, 200.0, 100.0];
        let theta = 37.5_f32.to_radians();
        let a = SpatialClipParams::linear_band(rect, theta, None, Some(0.4))
            .with_anti_alias(1.5)
            .to_gpu_params();
        let b = SpatialClipParams::linear_band(rect, theta, Some(0.4), None)
            .with_anti_alias(1.5)
            .to_gpu_params();

        for py in 0..20 {
            for px in 0..20 {
                let frag = [px as f32 * 10.0 + 0.5, py as f32 * 5.0 + 0.5];
                let ca = evaluate_spatial_clip_coverage(frag, 1.0, &a);
                let cb = evaluate_spatial_clip_coverage(frag, 1.0, &b);
                assert!((0.0..=1.0).contains(&ca));
                assert!((0.0..=1.0).contains(&cb));
                assert!(
                    (ca + cb - 1.0).abs() < 1.0e-5,
                    "ca={ca} cb={cb} at {frag:?}"
                );
            }
        }
    }

    #[test]
    fn radial_wedge_cross_zero_and_cross_pi_wraparound() {
        let rect = [0.0, 0.0, 200.0, 200.0];
        let center = [0.5, 0.5];

        let cross_zero = SpatialClipParams::radial_wedge(
            rect,
            center,
            359.0_f32.to_radians(),
            15.0_f32.to_radians(),
        )
        .to_gpu_params();
        assert_eq!(
            evaluate_spatial_clip_coverage([150.5, 100.0], 1.0, &cross_zero),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([150.5, 99.5], 1.0, &cross_zero),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([150.5, 105.0], 1.0, &cross_zero),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([100.0, 150.5], 1.0, &cross_zero),
            0.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([50.0, 100.0], 1.0, &cross_zero),
            0.0
        );

        let cross_pi = SpatialClipParams::radial_wedge(
            rect,
            center,
            170.0_f32.to_radians(),
            (-170.0_f32).to_radians(),
        )
        .to_gpu_params();
        assert_eq!(
            evaluate_spatial_clip_coverage([50.0, 100.0], 1.0, &cross_pi),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([50.0, 102.0], 1.0, &cross_pi),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([50.0, 98.0], 1.0, &cross_pi),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([150.0, 100.0], 1.0, &cross_pi),
            0.0
        );
    }

    #[test]
    fn radial_wedge_seamless_partition_for_2_to_8_rays_and_offset_centers() {
        let rect = [20.0, 30.0, 240.0, 180.0];
        let centers = [[0.5_f32, 0.5], [0.25, 0.75], [0.8, 0.2]];
        let base_rotations_deg = [0.0_f32, 37.5, 90.0, 180.0, 270.0, 359.0];

        for &center in &centers {
            for &rot_deg in &base_rotations_deg {
                for n in 2..=8usize {
                    let rays: Vec<f32> = (0..n)
                        .map(|k| (rot_deg + 360.0 * k as f32 / n as f32).to_radians())
                        .collect();
                    let clips: Vec<GpuSpatialClipParams> =
                        build_radial_pie_clips(rect, center, &rays)
                            .into_iter()
                            .map(|c| c.to_gpu_params())
                            .collect();
                    assert_eq!(clips.len(), n);

                    for &dpi in &[1.0_f32, 1.5, 2.0] {
                        let cx_phys = (rect[0] + center[0] * rect[2]) * dpi;
                        let cy_phys = (rect[1] + center[1] * rect[3]) * dpi;
                        let center_hits: usize = clips
                            .iter()
                            .filter(|c| {
                                evaluate_spatial_clip_coverage([cx_phys, cy_phys], dpi, c) > 0.5
                            })
                            .count();
                        assert_eq!(center_hits, 1);

                        for py in 0..16 {
                            for px in 0..16 {
                                let frag = [
                                    (rect[0] + (px as f32 + 0.5) * (rect[2] / 16.0)) * dpi,
                                    (rect[1] + (py as f32 + 0.5) * (rect[3] / 16.0)) * dpi,
                                ];
                                let hits: usize = clips
                                    .iter()
                                    .filter(|c| evaluate_spatial_clip_coverage(frag, dpi, c) > 0.5)
                                    .count();
                                assert_eq!(
                                    hits, 1,
                                    "center={center:?} rot={rot_deg} n={n} dpi={dpi} px={px} py={py}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn radial_wedge_anti_alias_convex_and_concave_and_boundary_cases() {
        let convex =
            SpatialClipParams::radial_wedge_logical([100.0, 100.0], 0.0, 90.0_f32.to_radians())
                .with_anti_alias(2.0)
                .to_gpu_params();
        assert_eq!(
            evaluate_spatial_clip_coverage([120.0, 120.0], 1.0, &convex),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([80.0, 80.0], 1.0, &convex),
            0.0
        );
        let on_ray = evaluate_spatial_clip_coverage([140.0, 100.0], 1.0, &convex);
        assert!((on_ray - 0.5).abs() < 1.0e-5);

        let concave =
            SpatialClipParams::radial_wedge_logical([100.0, 100.0], 0.0, 270.0_f32.to_radians())
                .with_anti_alias(2.0)
                .to_gpu_params();
        assert_eq!(
            evaluate_spatial_clip_coverage([120.0, 120.0], 1.0, &concave),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([80.0, 120.0], 1.0, &concave),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([80.0, 80.0], 1.0, &concave),
            1.0
        );
        assert_eq!(
            evaluate_spatial_clip_coverage([120.0, 80.0], 1.0, &concave),
            0.0
        );

        let full = SpatialClipParams::radial_wedge_logical([100.0, 100.0], 0.0, 0.0)
            .with_full_circle(true)
            .to_gpu_params();
        assert_eq!(
            evaluate_spatial_clip_coverage([10.0, 10.0], 1.0, &full),
            1.0
        );

        let empty =
            SpatialClipParams::radial_wedge_logical([100.0, 100.0], 1.0, 1.0).to_gpu_params();
        assert_eq!(
            evaluate_spatial_clip_coverage([120.0, 120.0], 1.0, &empty),
            0.0
        );

        let empty_band =
            SpatialClipParams::linear_band_logical([0.0, 0.0], 0.0, Some(10.0), Some(5.0))
                .to_gpu_params();
        assert_eq!(
            evaluate_spatial_clip_coverage([7.0, 0.0], 1.0, &empty_band),
            0.0
        );
    }

    #[test]
    fn shader_spatial_clip_constants_and_struct_mirror_rust() {
        let common = include_str!("../shaders/common.slang");
        assert!(common.contains("public static const uint CLIP_FLAG_SPATIAL_CLIP"));
        assert!(common.contains("public static const uint SPATIAL_CLIP_MODE_NONE"));
        assert!(common.contains("public static const uint SPATIAL_CLIP_MODE_LINEAR_BAND"));
        assert!(common.contains("public static const uint SPATIAL_CLIP_MODE_RADIAL_WEDGE"));
        assert!(common.contains("public struct SpatialClipParams"));
        let uber = include_str!("../shaders/uber_common.slang");
        assert!(uber.contains("evaluate_spatial_clip("));
    }
}
