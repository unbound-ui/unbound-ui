use serde::{Deserialize, Serialize};

pub const DEFAULT_OUTLINE_PRIMARY_WIDTH: f32 = 1.0;

pub const FOCUS_RING_SCALE_REFERENCE_WIDTH: f32 = 2.0;

pub const MIN_OUTLINE_PRIMARY_WIDTH: f32 = 1.0;

pub const MAX_OUTLINE_PRIMARY_WIDTH: f32 = 4.0;

pub const LIGHT_FOCUS_OUTLINE_WIDTH_RATIO: f32 = 0.75;

pub const DEFAULT_OUTLINE_OUTSET_GAP: f32 = 0.0;

pub const MIN_OUTLINE_OUTSET_GAP: f32 = 0.0;

pub const MAX_OUTLINE_OUTSET_GAP: f32 = 4.0;

pub const DEFAULT_FOCUS_RING_OUTER_BASE_WIDTH: f32 = 2.0;

pub const DEFAULT_FOCUS_RING_INNER_BASE_WIDTH: f32 = 1.0;

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlineSettings {
    pub primary_width: f32,
    pub outset_gap: f32,
}

impl Default for OutlineSettings {
    fn default() -> Self {
        Self {
            primary_width: DEFAULT_OUTLINE_PRIMARY_WIDTH,
            outset_gap: DEFAULT_OUTLINE_OUTSET_GAP,
        }
    }
}

impl OutlineSettings {
    #[must_use]
    pub fn clamped_primary_width(self) -> f32 {
        if self.primary_width.is_finite() {
            self.primary_width
                .clamp(MIN_OUTLINE_PRIMARY_WIDTH, MAX_OUTLINE_PRIMARY_WIDTH)
        } else {
            DEFAULT_OUTLINE_PRIMARY_WIDTH
        }
    }

    #[must_use]
    pub fn clamped_outset_gap(self) -> f32 {
        if self.outset_gap.is_finite() {
            self.outset_gap
                .clamp(MIN_OUTLINE_OUTSET_GAP, MAX_OUTLINE_OUTSET_GAP)
        } else {
            DEFAULT_OUTLINE_OUTSET_GAP
        }
    }

    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            primary_width: self.clamped_primary_width(),
            outset_gap: self.clamped_outset_gap(),
        }
    }

    #[must_use]
    pub fn metrics(self) -> OutlineMetrics {
        let selection_outline_width = self.clamped_primary_width();
        let light_focus_outline_width = selection_outline_width * LIGHT_FOCUS_OUTLINE_WIDTH_RATIO;
        let outset_gap = self.clamped_outset_gap();
        let focus_ring_scale = selection_outline_width / FOCUS_RING_SCALE_REFERENCE_WIDTH;
        let focus_ring_outer_width = DEFAULT_FOCUS_RING_OUTER_BASE_WIDTH * focus_ring_scale;
        let focus_ring_inner_width = DEFAULT_FOCUS_RING_INNER_BASE_WIDTH * focus_ring_scale;
        OutlineMetrics {
            selection_outline_width,
            light_focus_outline_width,
            outset_gap,
            focus_ring_scale,
            focus_ring_outer_width,
            focus_ring_inner_width,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct OutlineMetrics {
    pub selection_outline_width: f32,
    pub light_focus_outline_width: f32,
    pub outset_gap: f32,
    pub focus_ring_scale: f32,
    pub focus_ring_outer_width: f32,
    pub focus_ring_inner_width: f32,
}

impl Default for OutlineMetrics {
    fn default() -> Self {
        OutlineSettings::default().metrics()
    }
}

impl OutlineMetrics {
    #[must_use]
    pub fn safe_margin(self, default_margin: f32) -> f32 {
        let base = if default_margin.is_finite() {
            default_margin.max(0.0)
        } else {
            0.0
        };
        base.max(self.selection_outline_width + self.outset_gap)
    }
}

#[cfg(test)]
mod tests {
    use super::{FOCUS_RING_SCALE_REFERENCE_WIDTH, OutlineSettings};

    #[test]
    fn default_outline_metrics_match_1px_baseline_with_2px_focus_ring_reference() {
        let metrics = OutlineSettings::default().metrics();
        assert_eq!(FOCUS_RING_SCALE_REFERENCE_WIDTH, 2.0);
        assert_eq!(metrics.selection_outline_width, 1.0);
        assert_eq!(metrics.light_focus_outline_width, 0.75);
        assert_eq!(metrics.outset_gap, 0.0);
        assert_eq!(metrics.focus_ring_scale, 0.5);
        assert_eq!(metrics.focus_ring_outer_width, 1.0);
        assert_eq!(metrics.focus_ring_inner_width, 0.5);
        assert_eq!(metrics.safe_margin(0.5), 1.0);
        assert_eq!(metrics.safe_margin(4.0), 4.0);
    }

    #[test]
    fn focus_ring_scale_preserves_reference_invariants_across_widths() {
        for (width, expected_scale, expected_outer, expected_inner) in [
            (1.0_f32, 0.5_f32, 1.0_f32, 0.5_f32),
            (2.0, 1.0, 2.0, 1.0),
            (4.0, 2.0, 4.0, 2.0),
        ] {
            let metrics = OutlineSettings {
                primary_width: width,
                outset_gap: 0.0,
            }
            .metrics();
            assert_eq!(metrics.focus_ring_scale, expected_scale);
            assert_eq!(metrics.focus_ring_outer_width, expected_outer);
            assert_eq!(metrics.focus_ring_inner_width, expected_inner);
        }
    }

    #[test]
    fn outline_settings_clamps_bounds_and_non_finite_values() {
        let low = OutlineSettings {
            primary_width: 0.25,
            outset_gap: -2.0,
        };
        assert_eq!(low.clamped_primary_width(), 1.0);
        assert_eq!(low.clamped_outset_gap(), 0.0);
        let low_metrics = low.metrics();
        assert_eq!(low_metrics.selection_outline_width, 1.0);
        assert_eq!(low_metrics.light_focus_outline_width, 0.75);
        assert_eq!(low_metrics.focus_ring_scale, 0.5);
        assert_eq!(low_metrics.focus_ring_outer_width, 1.0);
        assert_eq!(low_metrics.focus_ring_inner_width, 0.5);

        let high = OutlineSettings {
            primary_width: 9.0,
            outset_gap: 12.0,
        };
        assert_eq!(high.clamped_primary_width(), 4.0);
        assert_eq!(high.clamped_outset_gap(), 4.0);
        let high_metrics = high.metrics();
        assert_eq!(high_metrics.selection_outline_width, 4.0);
        assert_eq!(high_metrics.light_focus_outline_width, 3.0);
        assert_eq!(high_metrics.focus_ring_scale, 2.0);
        assert_eq!(high_metrics.focus_ring_outer_width, 4.0);
        assert_eq!(high_metrics.focus_ring_inner_width, 2.0);
        assert_eq!(high_metrics.safe_margin(2.0), 8.0);

        let non_finite = OutlineSettings {
            primary_width: f32::NAN,
            outset_gap: f32::INFINITY,
        };
        assert_eq!(non_finite.sanitized(), OutlineSettings::default());
    }

    #[test]
    fn outline_settings_deserializes_missing_fields_to_default() {
        let parsed: OutlineSettings = serde_json::from_str("{}").expect("empty json");
        assert_eq!(parsed, OutlineSettings::default());
        assert_eq!(parsed.primary_width, 1.0);
        assert_eq!(parsed.outset_gap, 0.0);
    }
}
