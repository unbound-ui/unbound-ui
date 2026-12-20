//! 全局外框与焦点度量模型（ADR-0124）。
//!
//! 定义跨 `unbound-theme`、`unbound-widgets`、`unbound-app` 与 `unbound-settings` 共享的
//! 选中外框与焦点环几何度量契约：
//! - [`OutlineSettings`]：可序列化的主外框宽度与外扩贴合间距配置；
//! - [`OutlineMetrics`]：[`crate::ThemeState`] 暴露的标准化只读度量
//!   （选中外框 `1.0x`、轻焦点 `0.75x`、外扩贴合间距、焦点环双层线宽缩放）。

use serde::{Deserialize, Serialize};

/// 选中外框与焦点外框主宽度默认值（逻辑像素）。
pub const DEFAULT_OUTLINE_PRIMARY_WIDTH: f32 = 1.0;

/// 焦点环双层线宽缩放的参考基准宽度（逻辑像素，独立固定为 `2.0px`，避免默认值调整导致缩放倍率失真）。
pub const FOCUS_RING_SCALE_REFERENCE_WIDTH: f32 = 2.0;

/// 选中外框与焦点外框主宽度最小值（逻辑像素）。
pub const MIN_OUTLINE_PRIMARY_WIDTH: f32 = 1.0;

/// 选中外框与焦点外框主宽度最大值（逻辑像素）。
pub const MAX_OUTLINE_PRIMARY_WIDTH: f32 = 4.0;

/// 轻焦点派生外框宽度相对主宽度的比例系数（`0.75x`）。
pub const LIGHT_FOCUS_OUTLINE_WIDTH_RATIO: f32 = 0.75;

/// 外框相对内层控件边界外扩贴合间距默认值（逻辑像素，`0.0` 表示紧贴外沿）。
pub const DEFAULT_OUTLINE_OUTSET_GAP: f32 = 0.0;

/// 外框外扩贴合间距最小值（逻辑像素）。
pub const MIN_OUTLINE_OUTSET_GAP: f32 = 0.0;

/// 外框外扩贴合间距最大值（逻辑像素）。
pub const MAX_OUTLINE_OUTSET_GAP: f32 = 4.0;

/// Win11 双层焦点环外层主描边基准宽度（对应 `1.0x` 缩放时的 `2.0px`）。
pub const DEFAULT_FOCUS_RING_OUTER_BASE_WIDTH: f32 = 2.0;

/// Win11 双层焦点环内层衬边基准宽度（对应 `1.0x` 缩放时的 `1.0px`）。
pub const DEFAULT_FOCUS_RING_INNER_BASE_WIDTH: f32 = 1.0;

/// 主题级外框几何偏好设置（主外框宽度与外扩贴合间距）。
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlineSettings {
    /// 选中外框主宽度（逻辑像素，钳制至 `1.0..=4.0`，默认 `1.0`）。
    pub primary_width: f32,
    /// 外框相对内层控件边界的外扩贴合间距（逻辑像素，钳制至 `0.0..=4.0`，默认 `0.0`）。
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
    /// 返回钳制到 [`MIN_OUTLINE_PRIMARY_WIDTH`]..=[`MAX_OUTLINE_PRIMARY_WIDTH`]（`1.0..=4.0px`）的
    /// 主外框宽度；非有限值（`NaN` / `±inf`）回退至默认值 `1.0`。
    #[must_use]
    pub fn clamped_primary_width(self) -> f32 {
        if self.primary_width.is_finite() {
            self.primary_width
                .clamp(MIN_OUTLINE_PRIMARY_WIDTH, MAX_OUTLINE_PRIMARY_WIDTH)
        } else {
            DEFAULT_OUTLINE_PRIMARY_WIDTH
        }
    }

    /// 返回钳制到 [`MIN_OUTLINE_OUTSET_GAP`]..=[`MAX_OUTLINE_OUTSET_GAP`]（`0.0..=4.0px`）的
    /// 外扩贴合间距；非有限值（`NaN` / `±inf`）回退至默认值 `0.0`。
    #[must_use]
    pub fn clamped_outset_gap(self) -> f32 {
        if self.outset_gap.is_finite() {
            self.outset_gap
                .clamp(MIN_OUTLINE_OUTSET_GAP, MAX_OUTLINE_OUTSET_GAP)
        } else {
            DEFAULT_OUTLINE_OUTSET_GAP
        }
    }

    /// 返回经过有限性与范围钳制后的规范化配置。
    #[must_use]
    pub fn sanitized(self) -> Self {
        Self {
            primary_width: self.clamped_primary_width(),
            outset_gap: self.clamped_outset_gap(),
        }
    }

    /// 推导当前配置对应的标准化只读运行时度量。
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

/// [`crate::ThemeState`] 对外暴露的标准化外框与焦点只读度量。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct OutlineMetrics {
    /// 选中外框宽度（主宽度的 `1.0x`，范围 `1.0..=4.0px`，默认 `1.0px`）。
    pub selection_outline_width: f32,
    /// 轻焦点派生外框宽度（主宽度的 `0.75x`，范围 `0.75..=3.0px`，默认 `0.75px`）。
    pub light_focus_outline_width: f32,
    /// 外框相对内层控件边界的外扩贴合间距（范围 `0.0..=4.0px`，默认 `0.0px`）。
    pub outset_gap: f32,
    /// 焦点环双层线宽缩放倍率（以 [`FOCUS_RING_SCALE_REFERENCE_WIDTH`] `2.0px` 为基准 `1.0x`，默认 `0.5x`，范围 `0.5..=2.0`）。
    pub focus_ring_scale: f32,
    /// 缩放后的焦点环外层主描边宽度（`2.0 * focus_ring_scale`，默认 `1.0px`）。
    pub focus_ring_outer_width: f32,
    /// 缩放后的焦点环内层衬边宽度（`1.0 * focus_ring_scale`，默认 `0.5px`）。
    pub focus_ring_inner_width: f32,
}

impl Default for OutlineMetrics {
    fn default() -> Self {
        OutlineSettings::default().metrics()
    }
}

impl OutlineMetrics {
    /// 计算滚动容器或宿主页在贴边选中外框场景下的动态安全留白（ADR-0124）：
    /// 取 `default_margin` 与 `selection_outline_width + outset_gap` 的较大值。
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
