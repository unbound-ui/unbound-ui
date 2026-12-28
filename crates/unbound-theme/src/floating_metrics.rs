use serde::{Deserialize, Serialize};
use unbound_math::snap_to_pixel;

use crate::corner::{CornerContext, CornerRole, concentric_inner_radius};

pub const FLOATING_MIN_CTRL_HEIGHT: f32 = 24.0;
pub const FLOATING_MAX_CTRL_HEIGHT: f32 = 64.0;
pub const FLOATING_MIN_SEG_HEIGHT: f32 = 22.0;
pub const FLOATING_MAX_SEG_HEIGHT: f32 = 56.0;
pub const FLOATING_MIN_HIT_TARGET_HEIGHT: f32 = 28.0;
pub const FLOATING_MIN_PANEL_WIDTH: f32 = 200.0;
pub const FLOATING_MAX_PANEL_WIDTH: f32 = 640.0;
pub const FLOATING_MIN_DOCK_WIDTH: f32 = 180.0;
pub const FLOATING_MAX_DOCK_WIDTH: f32 = 640.0;
pub const FLOATING_MAX_SPACING: f32 = 96.0;
pub const FLOATING_MIN_DPI_SCALE: f32 = 0.5;
pub const FLOATING_MAX_DPI_SCALE: f32 = 8.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FloatingSpacingPreset {
    UltraCompact,
    Compact,
    #[default]
    Standard,
    Relaxed,
    Airy,
    Spacious,
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct FloatingMetricsBaseline {
    edge_inset: f32,
    bar_pad: f32,
    cluster_pad: f32,
    cluster_gap: f32,
    btn_gap: f32,
    ctrl_h: f32,
    btn_px: f32,
    panel_w: f32,
    panel_pad: f32,
    section_gap: f32,
    section_pad: f32,
    item_gap: f32,
    seg_h: f32,
    seg_pad: f32,
    seg_gap: f32,
    dock_w: f32,
    dock_py: f32,
    dock_px: f32,
}

impl FloatingSpacingPreset {
    pub const ALL: [Self; 6] = [
        Self::UltraCompact,
        Self::Compact,
        Self::Standard,
        Self::Relaxed,
        Self::Airy,
        Self::Spacious,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::UltraCompact => "ultra-compact",
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Relaxed => "relaxed",
            Self::Airy => "airy",
            Self::Spacious => "spacious",
        }
    }

    const fn baseline(self) -> FloatingMetricsBaseline {
        match self {
            Self::UltraCompact => FloatingMetricsBaseline {
                edge_inset: 12.0,
                bar_pad: 3.0,
                cluster_pad: 2.0,
                cluster_gap: 2.0,
                btn_gap: 1.0,
                ctrl_h: 26.0,
                btn_px: 7.0,
                panel_w: 262.0,
                panel_pad: 8.0,
                section_gap: 5.0,
                section_pad: 7.0,
                item_gap: 5.0,
                seg_h: 23.0,
                seg_pad: 2.0,
                seg_gap: 2.0,
                dock_w: 252.0,
                dock_py: 6.0,
                dock_px: 9.0,
            },
            Self::Compact => FloatingMetricsBaseline {
                edge_inset: 18.0,
                bar_pad: 4.0,
                cluster_pad: 2.0,
                cluster_gap: 2.0,
                btn_gap: 2.0,
                ctrl_h: 28.0,
                btn_px: 8.0,
                panel_w: 276.0,
                panel_pad: 10.0,
                section_gap: 7.0,
                section_pad: 8.0,
                item_gap: 6.0,
                seg_h: 24.0,
                seg_pad: 2.0,
                seg_gap: 2.0,
                dock_w: 268.0,
                dock_py: 7.0,
                dock_px: 11.0,
            },
            Self::Standard => FloatingMetricsBaseline {
                edge_inset: 24.0,
                bar_pad: 5.0,
                cluster_pad: 2.0,
                cluster_gap: 3.0,
                btn_gap: 3.0,
                ctrl_h: 32.0,
                btn_px: 10.0,
                panel_w: 292.0,
                panel_pad: 12.0,
                section_gap: 9.0,
                section_pad: 10.0,
                item_gap: 8.0,
                seg_h: 26.0,
                seg_pad: 3.0,
                seg_gap: 3.0,
                dock_w: 284.0,
                dock_py: 8.0,
                dock_px: 12.0,
            },
            Self::Relaxed => FloatingMetricsBaseline {
                edge_inset: 32.0,
                bar_pad: 6.0,
                cluster_pad: 2.0,
                cluster_gap: 5.0,
                btn_gap: 4.0,
                ctrl_h: 35.0,
                btn_px: 12.0,
                panel_w: 308.0,
                panel_pad: 14.0,
                section_gap: 11.0,
                section_pad: 12.0,
                item_gap: 9.0,
                seg_h: 28.0,
                seg_pad: 3.0,
                seg_gap: 4.0,
                dock_w: 304.0,
                dock_py: 10.0,
                dock_px: 14.0,
            },
            Self::Airy => FloatingMetricsBaseline {
                edge_inset: 42.0,
                bar_pad: 8.0,
                cluster_pad: 2.0,
                cluster_gap: 7.0,
                btn_gap: 6.0,
                ctrl_h: 38.0,
                btn_px: 14.0,
                panel_w: 324.0,
                panel_pad: 16.0,
                section_gap: 13.0,
                section_pad: 13.0,
                item_gap: 10.0,
                seg_h: 30.0,
                seg_pad: 4.0,
                seg_gap: 5.0,
                dock_w: 324.0,
                dock_py: 12.0,
                dock_px: 16.0,
            },
            Self::Spacious => FloatingMetricsBaseline {
                edge_inset: 54.0,
                bar_pad: 10.0,
                cluster_pad: 2.0,
                cluster_gap: 10.0,
                btn_gap: 8.0,
                ctrl_h: 42.0,
                btn_px: 16.0,
                panel_w: 340.0,
                panel_pad: 18.0,
                section_gap: 15.0,
                section_pad: 15.0,
                item_gap: 11.0,
                seg_h: 32.0,
                seg_pad: 4.0,
                seg_gap: 6.0,
                dock_w: 346.0,
                dock_py: 14.0,
                dock_px: 18.0,
            },
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FloatingMetricsInput {
    pub preset: FloatingSpacingPreset,
    pub edge_inset: Option<f32>,
    pub bar_pad: Option<f32>,
    pub cluster_pad: Option<f32>,
    pub cluster_gap: Option<f32>,
    pub btn_gap: Option<f32>,
    pub ctrl_h: Option<f32>,
    pub btn_px: Option<f32>,
    pub panel_w: Option<f32>,
    pub panel_pad: Option<f32>,
    pub section_gap: Option<f32>,
    pub section_pad: Option<f32>,
    pub item_gap: Option<f32>,
    pub seg_h: Option<f32>,
    pub seg_pad: Option<f32>,
    pub seg_gap: Option<f32>,
    pub dock_w: Option<f32>,
    pub dock_py: Option<f32>,
    pub dock_px: Option<f32>,
}

impl FloatingMetricsInput {
    #[must_use]
    pub const fn from_preset(preset: FloatingSpacingPreset) -> Self {
        Self {
            preset,
            edge_inset: None,
            bar_pad: None,
            cluster_pad: None,
            cluster_gap: None,
            btn_gap: None,
            ctrl_h: None,
            btn_px: None,
            panel_w: None,
            panel_pad: None,
            section_gap: None,
            section_pad: None,
            item_gap: None,
            seg_h: None,
            seg_pad: None,
            seg_gap: None,
            dock_w: None,
            dock_py: None,
            dock_px: None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloatingMetrics {
    pub preset: FloatingSpacingPreset,
    pub dpi_scale: f32,
    pub edge_inset: f32,
    pub bar_pad: f32,
    pub cluster_pad: f32,
    pub cluster_gap: f32,
    pub btn_gap: f32,
    pub ctrl_h: f32,
    pub ctrl_hit_expansion_y: f32,
    pub btn_px: f32,
    pub bar_h: f32,
    pub cluster_h: f32,
    pub panel_w: f32,
    pub panel_pad: f32,
    pub section_gap: f32,
    pub section_pad: f32,
    pub item_gap: f32,
    pub seg_h: f32,
    pub seg_hit_expansion_y: f32,
    pub seg_pad: f32,
    pub seg_gap: f32,
    pub seg_container_h: f32,
    pub dock_w: f32,
    pub dock_py: f32,
    pub dock_px: f32,
    pub corner_n: f32,
    pub bar_outer_radius: f32,
    pub cluster_radius: f32,
    pub ctrl_radius: f32,
    pub panel_outer_radius: f32,
    pub section_radius: f32,
    pub seg_container_radius: f32,
    pub seg_item_radius: f32,
    pub dock_outer_radius: f32,
}

fn sanitize_dpi_scale(dpi_scale: f32) -> f32 {
    if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale.clamp(FLOATING_MIN_DPI_SCALE, FLOATING_MAX_DPI_SCALE)
    } else {
        1.0
    }
}

fn resolve_clamped(override_val: Option<f32>, baseline: f32, min: f32, max: f32) -> f32 {
    match override_val {
        Some(v) if v.is_finite() => v.clamp(min, max),
        _ => baseline.clamp(min, max),
    }
}

fn snap_at_least(value: f32, min_value: f32, dpi_scale: f32) -> f32 {
    let clamped = value.max(min_value);
    let snapped = snap_to_pixel(clamped, dpi_scale);
    if snapped + 1e-4 >= min_value {
        snapped
    } else {
        (min_value * dpi_scale).ceil() / dpi_scale
    }
}

fn compute_hit_expansion_y(visual_h: f32, dpi_scale: f32) -> f32 {
    let deficit = (FLOATING_MIN_HIT_TARGET_HEIGHT - visual_h).max(0.0);
    if deficit <= 0.0 {
        return 0.0;
    }
    let half = deficit * 0.5;
    snap_at_least(half, half, dpi_scale)
}

impl FloatingMetrics {
    #[must_use]
    pub fn resolve(input: FloatingMetricsInput, corner_ctx: CornerContext, dpi_scale: f32) -> Self {
        let dpi = sanitize_dpi_scale(dpi_scale);
        let base = input.preset.baseline();

        let edge_inset = snap_to_pixel(
            resolve_clamped(input.edge_inset, base.edge_inset, 0.0, FLOATING_MAX_SPACING),
            dpi,
        );
        let bar_pad = snap_to_pixel(
            resolve_clamped(input.bar_pad, base.bar_pad, 0.0, FLOATING_MAX_SPACING),
            dpi,
        );
        let cluster_pad = snap_to_pixel(
            resolve_clamped(
                input.cluster_pad,
                base.cluster_pad,
                0.0,
                FLOATING_MAX_SPACING,
            ),
            dpi,
        );
        let cluster_gap = snap_to_pixel(
            resolve_clamped(
                input.cluster_gap,
                base.cluster_gap,
                0.0,
                FLOATING_MAX_SPACING,
            ),
            dpi,
        );
        let btn_gap = snap_to_pixel(
            resolve_clamped(input.btn_gap, base.btn_gap, 0.0, FLOATING_MAX_SPACING),
            dpi,
        );
        let ctrl_h = snap_at_least(
            resolve_clamped(
                input.ctrl_h,
                base.ctrl_h,
                FLOATING_MIN_CTRL_HEIGHT,
                FLOATING_MAX_CTRL_HEIGHT,
            ),
            FLOATING_MIN_CTRL_HEIGHT,
            dpi,
        );
        let ctrl_hit_expansion_y = compute_hit_expansion_y(ctrl_h, dpi);
        let btn_px = snap_to_pixel(
            resolve_clamped(input.btn_px, base.btn_px, 0.0, FLOATING_MAX_SPACING),
            dpi,
        );

        let cluster_h_raw = ctrl_h + 2.0 * cluster_pad;
        let cluster_h = snap_at_least(cluster_h_raw, cluster_h_raw, dpi);
        let bar_h_raw = ctrl_h + 2.0 * (bar_pad + cluster_pad);
        let bar_h = snap_at_least(bar_h_raw, bar_h_raw, dpi);

        let panel_w = snap_at_least(
            resolve_clamped(
                input.panel_w,
                base.panel_w,
                FLOATING_MIN_PANEL_WIDTH,
                FLOATING_MAX_PANEL_WIDTH,
            ),
            FLOATING_MIN_PANEL_WIDTH,
            dpi,
        );
        let panel_pad = snap_to_pixel(
            resolve_clamped(input.panel_pad, base.panel_pad, 0.0, FLOATING_MAX_SPACING),
            dpi,
        );
        let section_gap = snap_to_pixel(
            resolve_clamped(
                input.section_gap,
                base.section_gap,
                0.0,
                FLOATING_MAX_SPACING,
            ),
            dpi,
        );
        let section_pad = snap_to_pixel(
            resolve_clamped(
                input.section_pad,
                base.section_pad,
                0.0,
                FLOATING_MAX_SPACING,
            ),
            dpi,
        );
        let item_gap = snap_to_pixel(
            resolve_clamped(input.item_gap, base.item_gap, 0.0, FLOATING_MAX_SPACING),
            dpi,
        );

        let seg_h = snap_at_least(
            resolve_clamped(
                input.seg_h,
                base.seg_h,
                FLOATING_MIN_SEG_HEIGHT,
                FLOATING_MAX_SEG_HEIGHT,
            ),
            FLOATING_MIN_SEG_HEIGHT,
            dpi,
        );
        let seg_hit_expansion_y = compute_hit_expansion_y(seg_h, dpi);
        let seg_pad = snap_to_pixel(
            resolve_clamped(input.seg_pad, base.seg_pad, 0.0, FLOATING_MAX_SPACING),
            dpi,
        );
        let seg_gap = snap_to_pixel(
            resolve_clamped(input.seg_gap, base.seg_gap, 0.0, FLOATING_MAX_SPACING),
            dpi,
        );
        let seg_container_h_raw = seg_h + 2.0 * seg_pad;
        let seg_container_h = snap_at_least(seg_container_h_raw, seg_container_h_raw, dpi);

        let dock_w = snap_at_least(
            resolve_clamped(
                input.dock_w,
                base.dock_w,
                FLOATING_MIN_DOCK_WIDTH,
                FLOATING_MAX_DOCK_WIDTH,
            ),
            FLOATING_MIN_DOCK_WIDTH,
            dpi,
        );
        let dock_py = snap_to_pixel(
            resolve_clamped(input.dock_py, base.dock_py, 0.0, FLOATING_MAX_SPACING),
            dpi,
        );
        let dock_px = snap_to_pixel(
            resolve_clamped(input.dock_px, base.dock_px, 0.0, FLOATING_MAX_SPACING),
            dpi,
        );

        let overlay_corner = corner_ctx.resolve_role(CornerRole::Overlay);
        let corner_n = overlay_corner.corner_n;
        let overlay_outer = if corner_ctx.settings.is_sharp() {
            0.0
        } else {
            snap_to_pixel(overlay_corner.radii[0], dpi)
        };

        let bar_outer_radius = overlay_outer;
        let cluster_radius = snap_to_pixel(concentric_inner_radius(bar_outer_radius, bar_pad), dpi);
        let ctrl_radius = snap_to_pixel(
            concentric_inner_radius(bar_outer_radius, bar_pad + cluster_pad),
            dpi,
        );
        let panel_outer_radius = overlay_outer;
        let section_radius =
            snap_to_pixel(concentric_inner_radius(panel_outer_radius, panel_pad), dpi);
        let seg_container_radius = overlay_outer;
        let seg_item_radius =
            snap_to_pixel(concentric_inner_radius(seg_container_radius, seg_pad), dpi);
        let dock_outer_radius = overlay_outer;

        Self {
            preset: input.preset,
            dpi_scale: dpi,
            edge_inset,
            bar_pad,
            cluster_pad,
            cluster_gap,
            btn_gap,
            ctrl_h,
            ctrl_hit_expansion_y,
            btn_px,
            bar_h,
            cluster_h,
            panel_w,
            panel_pad,
            section_gap,
            section_pad,
            item_gap,
            seg_h,
            seg_hit_expansion_y,
            seg_pad,
            seg_gap,
            seg_container_h,
            dock_w,
            dock_py,
            dock_px,
            corner_n,
            bar_outer_radius,
            cluster_radius,
            ctrl_radius,
            panel_outer_radius,
            section_radius,
            seg_container_radius,
            seg_item_radius,
            dock_outer_radius,
        }
    }

    #[must_use]
    pub fn for_preset(
        preset: FloatingSpacingPreset,
        corner_ctx: CornerContext,
        dpi_scale: f32,
    ) -> Self {
        Self::resolve(
            FloatingMetricsInput::from_preset(preset),
            corner_ctx,
            dpi_scale,
        )
    }

    #[must_use]
    pub fn ctrl_hit_height(self) -> f32 {
        self.ctrl_h + 2.0 * self.ctrl_hit_expansion_y
    }

    #[must_use]
    pub fn seg_hit_height(self) -> f32 {
        self.seg_h + 2.0 * self.seg_hit_expansion_y
    }

    #[must_use]
    pub fn concentric_inner_radius(self, outer_radius: f32, inset: f32) -> f32 {
        snap_to_pixel(concentric_inner_radius(outer_radius, inset), self.dpi_scale)
    }

    #[must_use]
    pub fn hit_expansion_for_height(self, visual_h: f32) -> f32 {
        compute_hit_expansion_y(visual_h, self.dpi_scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corner::{CornerPreset, CornerRadiusScale, CornerSettings};

    fn assert_pixel_aligned(value: f32, dpi_scale: f32, label: &str) {
        let physical = value * dpi_scale;
        assert!(
            (physical - physical.round()).abs() < 1e-3,
            "{label} ({value}) at dpi {dpi_scale} -> {physical} is not aligned to physical pixel grid"
        );
    }

    #[test]
    fn preset_default_order_and_kebab_case_serde_roundtrip() {
        assert_eq!(
            FloatingSpacingPreset::default(),
            FloatingSpacingPreset::Standard
        );
        assert_eq!(FloatingSpacingPreset::ALL.len(), 6);

        for preset in FloatingSpacingPreset::ALL {
            let json = serde_json::to_string(&preset).expect("serialize FloatingSpacingPreset");
            assert_eq!(json, format!("\"{}\"", preset.name()));
            let back: FloatingSpacingPreset =
                serde_json::from_str(&json).expect("deserialize FloatingSpacingPreset");
            assert_eq!(back, preset);
        }

        let empty_input: FloatingMetricsInput =
            serde_json::from_str("{}").expect("empty FloatingMetricsInput must deserialize");
        assert_eq!(empty_input, FloatingMetricsInput::default());
        assert_eq!(empty_input.preset, FloatingSpacingPreset::Standard);

        let partial: FloatingMetricsInput =
            serde_json::from_str(r#"{"preset":"compact","ctrl_h":30.0,"panel_w":310.0}"#)
                .expect("partial FloatingMetricsInput must deserialize");
        assert_eq!(partial.preset, FloatingSpacingPreset::Compact);
        assert_eq!(partial.ctrl_h, Some(30.0));
        assert_eq!(partial.panel_w, Some(310.0));
        assert_eq!(partial.bar_pad, None);

        let resolved = FloatingMetrics::resolve(partial, CornerContext::default(), 1.0);
        let json = serde_json::to_string(&resolved).expect("serialize FloatingMetrics");
        let back: FloatingMetrics =
            serde_json::from_str(&json).expect("deserialize FloatingMetrics");
        assert_eq!(back, resolved);
    }

    #[test]
    fn standard_preset_matches_design_baseline_at_1x() {
        let m = FloatingMetrics::resolve(
            FloatingMetricsInput::default(),
            CornerContext::default(),
            1.0,
        );
        assert_eq!(m.preset, FloatingSpacingPreset::Standard);
        assert_eq!(m.edge_inset, 24.0);
        assert_eq!(m.bar_pad, 5.0);
        assert_eq!(m.cluster_pad, 2.0);
        assert_eq!(m.cluster_gap, 3.0);
        assert_eq!(m.btn_gap, 3.0);
        assert_eq!(m.ctrl_h, 32.0);
        assert_eq!(m.btn_px, 10.0);
        assert_eq!(m.panel_w, 292.0);
        assert_eq!(m.panel_pad, 12.0);
        assert_eq!(m.section_gap, 9.0);
        assert_eq!(m.section_pad, 10.0);
        assert_eq!(m.item_gap, 8.0);
        assert_eq!(m.seg_h, 26.0);
        assert_eq!(m.seg_pad, 3.0);
        assert_eq!(m.seg_gap, 3.0);
        assert_eq!(m.dock_w, 284.0);
        assert_eq!(m.dock_py, 8.0);
        assert_eq!(m.dock_px, 12.0);
        assert_eq!(m.bar_h, 46.0);
        assert_eq!(m.cluster_h, 36.0);
        assert_eq!(m.seg_container_h, 32.0);
        assert_eq!(m.ctrl_hit_expansion_y, 0.0);
        assert_eq!(m.seg_hit_expansion_y, 1.0);
    }

    #[test]
    fn six_presets_scale_monotonically_from_ultra_compact_to_spacious() {
        let resolved: Vec<FloatingMetrics> = FloatingSpacingPreset::ALL
            .into_iter()
            .map(|p| FloatingMetrics::for_preset(p, CornerContext::default(), 1.0))
            .collect();

        for pair in resolved.windows(2) {
            let a = pair[0];
            let b = pair[1];
            assert!(a.edge_inset < b.edge_inset);
            assert!(a.bar_pad < b.bar_pad);
            assert!(a.ctrl_h < b.ctrl_h);
            assert!(a.panel_w < b.panel_w);
            assert!(a.panel_pad < b.panel_pad);
            assert!(a.seg_h < b.seg_h);
            assert!(a.dock_w < b.dock_w);
        }
    }

    #[test]
    fn invariant_1_min_hit_target_height_and_invisible_hit_expansion() {
        let clamped_input = FloatingMetricsInput {
            preset: FloatingSpacingPreset::UltraCompact,
            ctrl_h: Some(12.0),
            seg_h: Some(10.0),
            ..FloatingMetricsInput::default()
        };
        let clamped = FloatingMetrics::resolve(clamped_input, CornerContext::default(), 1.0);
        assert_eq!(clamped.ctrl_h, FLOATING_MIN_CTRL_HEIGHT);
        assert_eq!(clamped.seg_h, FLOATING_MIN_SEG_HEIGHT);
        assert_eq!(clamped.ctrl_hit_expansion_y, 2.0);
        assert_eq!(clamped.seg_hit_expansion_y, 3.0);
        assert!(clamped.ctrl_hit_height() >= FLOATING_MIN_HIT_TARGET_HEIGHT);
        assert!(clamped.seg_hit_height() >= FLOATING_MIN_HIT_TARGET_HEIGHT);

        let non_finite_input = FloatingMetricsInput {
            preset: FloatingSpacingPreset::UltraCompact,
            ctrl_h: Some(f32::NAN),
            seg_h: Some(f32::NEG_INFINITY),
            ..FloatingMetricsInput::default()
        };
        let safe = FloatingMetrics::resolve(non_finite_input, CornerContext::default(), 1.0);
        assert_eq!(safe.ctrl_h, 26.0);
        assert_eq!(safe.ctrl_hit_expansion_y, 1.0);
        assert_eq!(safe.seg_h, 23.0);
        assert!(safe.seg_hit_expansion_y > 0.0);
        assert!(safe.seg_hit_height() >= FLOATING_MIN_HIT_TARGET_HEIGHT);

        for preset in FloatingSpacingPreset::ALL {
            for dpi in [1.0, 1.1, 1.25, 1.5, 1.75, 2.0] {
                let m = FloatingMetrics::for_preset(preset, CornerContext::default(), dpi);
                assert!(
                    m.ctrl_h + 1e-4 >= FLOATING_MIN_CTRL_HEIGHT,
                    "{preset:?}@{dpi}: ctrl_h={} < 24",
                    m.ctrl_h
                );
                assert!(
                    m.seg_h + 1e-4 >= FLOATING_MIN_SEG_HEIGHT,
                    "{preset:?}@{dpi}: seg_h={} < 22",
                    m.seg_h
                );
                if m.ctrl_h < FLOATING_MIN_HIT_TARGET_HEIGHT {
                    assert!(m.ctrl_hit_expansion_y > 0.0);
                    assert!(m.ctrl_hit_height() + 1e-4 >= FLOATING_MIN_HIT_TARGET_HEIGHT);
                } else {
                    assert_eq!(m.ctrl_hit_expansion_y, 0.0);
                }
                if m.seg_h < FLOATING_MIN_HIT_TARGET_HEIGHT {
                    assert!(m.seg_hit_expansion_y > 0.0);
                    assert!(m.seg_hit_height() + 1e-4 >= FLOATING_MIN_HIT_TARGET_HEIGHT);
                } else {
                    assert_eq!(m.seg_hit_expansion_y, 0.0);
                }
            }
        }
    }

    #[test]
    fn invariant_2_content_wrapping_formula_holds_for_all_presets_and_overrides() {
        let overrides = [
            FloatingMetricsInput::default(),
            FloatingMetricsInput {
                preset: FloatingSpacingPreset::Compact,
                bar_pad: Some(7.3),
                cluster_pad: Some(3.7),
                ctrl_h: Some(25.4),
                seg_h: Some(22.6),
                seg_pad: Some(4.2),
                ..FloatingMetricsInput::default()
            },
            FloatingMetricsInput {
                preset: FloatingSpacingPreset::Spacious,
                bar_pad: Some(0.0),
                cluster_pad: Some(0.0),
                ctrl_h: Some(64.0),
                seg_h: Some(56.0),
                seg_pad: Some(0.0),
                ..FloatingMetricsInput::default()
            },
        ];

        for preset in FloatingSpacingPreset::ALL {
            for dpi in [1.0, 1.25, 1.5, 1.75, 2.0] {
                let m = FloatingMetrics::for_preset(preset, CornerContext::default(), dpi);
                assert!(
                    m.bar_h + 1e-4 >= m.ctrl_h + 2.0 * (m.bar_pad + m.cluster_pad),
                    "bar_h wrapping failed for {preset:?}@{dpi}"
                );
                assert!(
                    m.cluster_h + 1e-4 >= m.ctrl_h + 2.0 * m.cluster_pad,
                    "cluster_h wrapping failed for {preset:?}@{dpi}"
                );
                assert!(
                    m.seg_container_h + 1e-4 >= m.seg_h + 2.0 * m.seg_pad,
                    "seg_container_h wrapping failed for {preset:?}@{dpi}"
                );
            }
        }

        for input in overrides {
            for dpi in [1.0, 1.1, 1.25, 1.5, 2.0] {
                let m = FloatingMetrics::resolve(input, CornerContext::default(), dpi);
                assert!(m.bar_h + 1e-4 >= m.ctrl_h + 2.0 * (m.bar_pad + m.cluster_pad));
                assert!(m.cluster_h + 1e-4 >= m.ctrl_h + 2.0 * m.cluster_pad);
                assert!(m.seg_container_h + 1e-4 >= m.seg_h + 2.0 * m.seg_pad);
            }
        }
    }

    #[test]
    fn invariant_3_concentric_corner_radii_follow_adr_0152_without_double_stroke_subtraction() {
        let standard_ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::CssRound,
            radius_scale: CornerRadiusScale::Standard,
            custom_n: 3.0,
        });
        let m = FloatingMetrics::for_preset(FloatingSpacingPreset::Standard, standard_ctx, 1.0);
        assert_eq!(m.bar_outer_radius, 8.0);
        assert_eq!(
            m.cluster_radius,
            concentric_inner_radius(m.bar_outer_radius, m.bar_pad)
        );
        assert_eq!(m.cluster_radius, 3.0);
        assert_eq!(
            m.ctrl_radius,
            concentric_inner_radius(m.bar_outer_radius, m.bar_pad + m.cluster_pad)
        );
        assert_eq!(m.ctrl_radius, 1.0);
        assert_eq!(
            m.seg_item_radius,
            concentric_inner_radius(m.seg_container_radius, m.seg_pad)
        );
        assert_eq!(m.seg_item_radius, 5.0);
        assert_eq!(m.section_radius, 0.0);

        let generous_ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::IosSquircle,
            radius_scale: CornerRadiusScale::Generous,
            custom_n: 3.0,
        });
        let mg = FloatingMetrics::for_preset(FloatingSpacingPreset::Compact, generous_ctx, 1.0);
        assert_eq!(mg.bar_outer_radius, 12.0);
        assert_eq!(mg.cluster_radius, 8.0);
        assert_eq!(mg.ctrl_radius, 6.0);
        assert_eq!(mg.section_radius, 2.0);
        assert_eq!(mg.seg_item_radius, 10.0);
        assert_eq!(mg.concentric_inner_radius(12.0, 4.0), 8.0);
        assert!((mg.corner_n - generous_ctx.settings.effective_n()).abs() < 1e-6);

        let sharp_ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::Sharp,
            radius_scale: CornerRadiusScale::Generous,
            custom_n: 3.0,
        });
        let ms = FloatingMetrics::for_preset(FloatingSpacingPreset::Standard, sharp_ctx, 1.0);
        assert_eq!(ms.bar_outer_radius, 0.0);
        assert_eq!(ms.cluster_radius, 0.0);
        assert_eq!(ms.ctrl_radius, 0.0);
        assert_eq!(ms.panel_outer_radius, 0.0);
        assert_eq!(ms.section_radius, 0.0);
        assert_eq!(ms.seg_container_radius, 0.0);
        assert_eq!(ms.seg_item_radius, 0.0);
        assert_eq!(ms.dock_outer_radius, 0.0);
    }

    #[test]
    fn invariant_4_all_geometric_fields_snap_to_physical_pixel_grid_across_dpis() {
        let fractional_input = FloatingMetricsInput {
            preset: FloatingSpacingPreset::Standard,
            edge_inset: Some(24.37),
            bar_pad: Some(5.19),
            cluster_pad: Some(2.61),
            cluster_gap: Some(3.43),
            btn_gap: Some(3.11),
            ctrl_h: Some(25.33),
            btn_px: Some(10.77),
            panel_w: Some(292.41),
            panel_pad: Some(12.29),
            section_gap: Some(9.63),
            section_pad: Some(10.17),
            item_gap: Some(8.49),
            seg_h: Some(23.17),
            seg_pad: Some(3.23),
            seg_gap: Some(3.81),
            dock_w: Some(284.53),
            dock_py: Some(8.27),
            dock_px: Some(12.71),
        };

        let ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Generous,
            custom_n: 3.0,
        });

        for dpi in [1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
            let m = FloatingMetrics::resolve(fractional_input, ctx, dpi);
            assert_eq!(m.dpi_scale, dpi);
            assert_pixel_aligned(m.edge_inset, dpi, "edge_inset");
            assert_pixel_aligned(m.bar_pad, dpi, "bar_pad");
            assert_pixel_aligned(m.cluster_pad, dpi, "cluster_pad");
            assert_pixel_aligned(m.cluster_gap, dpi, "cluster_gap");
            assert_pixel_aligned(m.btn_gap, dpi, "btn_gap");
            assert_pixel_aligned(m.ctrl_h, dpi, "ctrl_h");
            assert_pixel_aligned(m.ctrl_hit_expansion_y, dpi, "ctrl_hit_expansion_y");
            assert_pixel_aligned(m.btn_px, dpi, "btn_px");
            assert_pixel_aligned(m.bar_h, dpi, "bar_h");
            assert_pixel_aligned(m.cluster_h, dpi, "cluster_h");
            assert_pixel_aligned(m.panel_w, dpi, "panel_w");
            assert_pixel_aligned(m.panel_pad, dpi, "panel_pad");
            assert_pixel_aligned(m.section_gap, dpi, "section_gap");
            assert_pixel_aligned(m.section_pad, dpi, "section_pad");
            assert_pixel_aligned(m.item_gap, dpi, "item_gap");
            assert_pixel_aligned(m.seg_h, dpi, "seg_h");
            assert_pixel_aligned(m.seg_hit_expansion_y, dpi, "seg_hit_expansion_y");
            assert_pixel_aligned(m.seg_pad, dpi, "seg_pad");
            assert_pixel_aligned(m.seg_gap, dpi, "seg_gap");
            assert_pixel_aligned(m.seg_container_h, dpi, "seg_container_h");
            assert_pixel_aligned(m.dock_w, dpi, "dock_w");
            assert_pixel_aligned(m.dock_py, dpi, "dock_py");
            assert_pixel_aligned(m.dock_px, dpi, "dock_px");
            assert_pixel_aligned(m.bar_outer_radius, dpi, "bar_outer_radius");
            assert_pixel_aligned(m.cluster_radius, dpi, "cluster_radius");
            assert_pixel_aligned(m.ctrl_radius, dpi, "ctrl_radius");
            assert_pixel_aligned(m.panel_outer_radius, dpi, "panel_outer_radius");
            assert_pixel_aligned(m.section_radius, dpi, "section_radius");
            assert_pixel_aligned(m.seg_container_radius, dpi, "seg_container_radius");
            assert_pixel_aligned(m.seg_item_radius, dpi, "seg_item_radius");
            assert_pixel_aligned(m.dock_outer_radius, dpi, "dock_outer_radius");
        }

        let invalid_dpi = FloatingMetrics::resolve(fractional_input, ctx, 0.0);
        assert_eq!(invalid_dpi.dpi_scale, 1.0);
        let nan_dpi = FloatingMetrics::resolve(fractional_input, ctx, f32::NAN);
        assert_eq!(nan_dpi.dpi_scale, 1.0);
    }
}
