
use super::PerfSeverity;
use serde::{Deserialize, Serialize};
use unbound_gpu::{GpuMemoryLedger, GpuVramTelemetry, VramBudgetAvailability};

pub const DEFAULT_OVERDRAW_GRID_COLS: u32 = 32;
pub const DEFAULT_OVERDRAW_GRID_ROWS: u32 = 18;
pub const DEFAULT_MAX_CAPTURED_PRIMITIVES: usize = 2048;

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricThreshold {
    pub warn: f32,
    pub critical: f32,
    pub higher_is_worse: bool,
}

impl MetricThreshold {
    #[must_use]
    pub const fn new(warn: f32, critical: f32, higher_is_worse: bool) -> Self {
        Self {
            warn,
            critical,
            higher_is_worse,
        }
    }

    #[must_use]
    pub const fn higher_is_worse(warn: f32, critical: f32) -> Self {
        Self::new(warn, critical, true)
    }

    #[must_use]
    pub const fn lower_is_worse(warn: f32, critical: f32) -> Self {
        Self::new(warn, critical, false)
    }

    #[must_use]
    pub fn evaluate(&self, value: f32) -> PerfSeverity {
        if value.is_nan() || !self.warn.is_finite() || !self.critical.is_finite() {
            return PerfSeverity::Idle;
        }
        if self.higher_is_worse {
            if value >= self.critical {
                PerfSeverity::Critical
            } else if value >= self.warn {
                PerfSeverity::Caution
            } else {
                PerfSeverity::Good
            }
        } else if value <= self.critical {
            PerfSeverity::Critical
        } else if value <= self.warn {
            PerfSeverity::Caution
        } else {
            PerfSeverity::Good
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MetricAvailability {
    Available,
    Unavailable {
        reason: String,
    },
}

impl Default for MetricAvailability {
    fn default() -> Self {
        Self::Unavailable {
            reason: "not_sampled".to_owned(),
        }
    }
}

impl MetricAvailability {
    #[must_use]
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self::Unavailable {
            reason: reason.into(),
        }
    }

    #[must_use]
    pub const fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TelemetryMode {
    #[default]
    Off,
    Live,
    Recording,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllocatorStatsSnapshot {
    pub availability: MetricAvailability,
    pub allocator_name: Option<String>,
    pub allocated_bytes: Option<u64>,
    pub committed_bytes: Option<u64>,
    pub peak_allocated_bytes: Option<u64>,
}

impl Default for AllocatorStatsSnapshot {
    fn default() -> Self {
        Self {
            availability: MetricAvailability::unavailable("allocator_not_instrumented"),
            allocator_name: None,
            allocated_bytes: None,
            committed_bytes: None,
            peak_allocated_bytes: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RamLedger {
    pub process_availability: MetricAvailability,
    pub working_set_bytes: Option<u64>,
    pub peak_working_set_bytes: Option<u64>,
    pub private_bytes: Option<u64>,
    pub virtual_bytes: Option<u64>,
    pub rss_file_bytes: Option<u64>,
    pub ui_world_bytes: u64,
    pub layout_cache_bytes: u64,
    pub glyph_cache_bytes: u64,
    pub scene_buffer_bytes: u64,
    pub resource_cache_bytes: u64,
    pub allocator: AllocatorStatsSnapshot,
}

impl RamLedger {
    #[must_use]
    pub const fn framework_tracked_total_bytes(&self) -> u64 {
        self.ui_world_bytes
            .saturating_add(self.layout_cache_bytes)
            .saturating_add(self.glyph_cache_bytes)
            .saturating_add(self.scene_buffer_bytes)
            .saturating_add(self.resource_cache_bytes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VramLedgerSnapshot {
    #[serde(with = "gpu_memory_ledger_serde")]
    pub ledger: GpuMemoryLedger,
    #[serde(with = "gpu_vram_telemetry_serde")]
    pub vram: GpuVramTelemetry,
    pub availability: MetricAvailability,
    pub is_software_rasterizer: bool,
}

impl Default for VramLedgerSnapshot {
    fn default() -> Self {
        Self::unavailable("not_sampled")
    }
}

impl VramLedgerSnapshot {
    #[must_use]
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            ledger: GpuMemoryLedger::default(),
            vram: GpuVramTelemetry::default(),
            availability: MetricAvailability::unavailable(reason),
            is_software_rasterizer: false,
        }
    }

    #[must_use]
    pub fn from_gpu(ledger: GpuMemoryLedger, vram: GpuVramTelemetry) -> Self {
        let availability = match vram.availability {
            VramBudgetAvailability::Available => MetricAvailability::Available,
            VramBudgetAvailability::SoftwareRasterizer => {
                MetricAvailability::unavailable("software_rasterizer")
            }
            VramBudgetAvailability::ExtensionUnsupported => {
                MetricAvailability::unavailable("extension_unsupported")
            }
        };
        Self {
            ledger,
            vram,
            availability,
            is_software_rasterizer: vram.is_software_rasterizer,
        }
    }

    #[must_use]
    pub const fn tracked_total_bytes(&self) -> u64 {
        self.ledger.total_tracked_bytes()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CapturedPass {
    pub name: String,
    pub layer: String,
    pub primitive_count: u32,
    pub draw_calls: u32,
    pub gpu_ms: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CapturedPrimitive {
    pub index: u32,
    pub prim_type: String,
    pub layer: String,
    pub bounds: [f32; 4],
    pub node_key: Option<u64>,
    pub source_location: Option<String>,
    pub culled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OverdrawSummary {
    pub grid_cols: u32,
    pub grid_rows: u32,
    pub avg_overdraw: f32,
    pub max_overdraw: u32,
    pub hotspot_cell: [u32; 2],
    pub cells: Vec<u16>,
}

impl Default for OverdrawSummary {
    fn default() -> Self {
        Self {
            grid_cols: DEFAULT_OVERDRAW_GRID_COLS,
            grid_rows: DEFAULT_OVERDRAW_GRID_ROWS,
            avg_overdraw: 0.0,
            max_overdraw: 0,
            hotspot_cell: [0, 0],
            cells: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapturedResourcePreview {
    pub name: String,
    pub category: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FrameCaptureSnapshot {
    pub frame_id: u64,
    pub viewport: [f32; 2],
    pub cpu_total_ms: f32,
    pub gpu_total_ms: Option<f32>,
    pub incremental_upload: bool,
    pub total_primitives: u32,
    pub visible_primitives: u32,
    pub culled_primitives: u32,
    pub recorded_draw_calls: u32,
    pub indirect_draw_runs: u32,
    pub passes: Vec<CapturedPass>,
    pub primitives: Vec<CapturedPrimitive>,
    pub truncated: bool,
    pub overdraw: OverdrawSummary,
    pub resources: Vec<CapturedResourcePreview>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DroppedFrameSpike {
    pub frame_index: u32,
    pub timestamp_ms: f64,
    pub work_ms: f32,
    pub gpu_ms: Option<f32>,
    pub primitives: u32,
    pub draw_calls: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PerformanceRecordingSummary {
    pub label: Option<String>,
    pub started_at_ms: f64,
    pub ended_at_ms: f64,
    pub duration_ms: f64,
    pub frame_count: u32,
    pub active_frame_count: u32,
    pub dropped_frame_count: u32,
    pub budget_ms: f32,
    pub avg_fps: f32,
    pub fps_1_percent_low: f32,
    pub avg_work_ms: f32,
    pub p95_work_ms: f32,
    pub max_work_ms: f32,
    pub avg_gpu_ms: Option<f32>,
    pub max_gpu_ms: Option<f32>,
    pub peak_primitives: u32,
    pub peak_draw_calls: u32,
    pub total_upload_bytes: u64,
    pub spikes: Vec<DroppedFrameSpike>,
    pub peak_ram_working_set_bytes: Option<u64>,
    pub peak_vram_used_bytes: Option<u64>,
    pub has_frame_capture: bool,
    pub has_tlsf_topology: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PerformanceBaselineSample {
    pub name: String,
    pub captured_at_ms: f64,
    pub fps: f32,
    pub fps_1_percent_low: f32,
    pub frame_ms_avg: f32,
    pub frame_ms_p95: f32,
    pub gpu_ms: Option<f32>,
    pub submitted_primitives: u32,
    pub visible_primitives: u32,
    pub draw_calls: u32,
    pub upload_bytes: u32,
    pub glyph_count: u32,
    pub ram_working_set_bytes: Option<u64>,
    pub vram_tracked_bytes: u64,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PerformanceMetricDelta {
    pub before: f64,
    pub after: f64,
    pub delta: f64,
    pub delta_percent: Option<f64>,
}

impl PerformanceMetricDelta {
    #[must_use]
    pub fn compute(before: f64, after: f64) -> Self {
        if !before.is_finite() || !after.is_finite() {
            return Self {
                before: 0.0,
                after: 0.0,
                delta: 0.0,
                delta_percent: None,
            };
        }
        let raw_delta = after - before;
        let delta = if raw_delta.is_finite() {
            raw_delta
        } else {
            0.0
        };
        let delta_percent = if before.abs() > 1e-9 {
            let pct = (delta / before) * 100.0;
            pct.is_finite().then_some(pct)
        } else {
            None
        };
        Self {
            before,
            after,
            delta,
            delta_percent,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PerformanceDiffReport {
    pub baseline_name: String,
    pub fps: PerformanceMetricDelta,
    pub fps_1_percent_low: PerformanceMetricDelta,
    pub frame_ms_avg: PerformanceMetricDelta,
    pub frame_ms_p95: PerformanceMetricDelta,
    pub gpu_ms: Option<PerformanceMetricDelta>,
    pub submitted_primitives: PerformanceMetricDelta,
    pub visible_primitives: PerformanceMetricDelta,
    pub draw_calls: PerformanceMetricDelta,
    pub upload_bytes: PerformanceMetricDelta,
    pub glyph_count: PerformanceMetricDelta,
    pub ram_working_set_bytes: Option<PerformanceMetricDelta>,
    pub vram_tracked_bytes: PerformanceMetricDelta,
}

mod gpu_memory_ledger_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use unbound_gpu::GpuMemoryLedger;

    #[derive(Serialize, Deserialize)]
    struct GpuMemoryLedgerRepr {
        persistent_pool_bytes: u64,
        persistent_pool_used_bytes: u64,
        quarantined_bytes: u64,
        transient_ring_bytes: u64,
        transient_ring_used_bytes: u64,
        staging_bytes: u64,
        glyph_atlas_bytes: u64,
        image_atlas_bytes: u64,
        tile_atlas_bytes: u64,
        bc7_atlas_bytes: u64,
        external_texture_bytes: u64,
        custom_viewport_bytes: u64,
        backdrop_blur_bytes: u64,
        video_surface_bytes: u64,
        swapchain_bytes: u64,
    }

    pub fn serialize<S>(ledger: &GpuMemoryLedger, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let repr = GpuMemoryLedgerRepr {
            persistent_pool_bytes: ledger.persistent_pool_bytes,
            persistent_pool_used_bytes: ledger.persistent_pool_used_bytes,
            quarantined_bytes: ledger.quarantined_bytes,
            transient_ring_bytes: ledger.transient_ring_bytes,
            transient_ring_used_bytes: ledger.transient_ring_used_bytes,
            staging_bytes: ledger.staging_bytes,
            glyph_atlas_bytes: ledger.glyph_atlas_bytes,
            image_atlas_bytes: ledger.image_atlas_bytes,
            tile_atlas_bytes: ledger.tile_atlas_bytes,
            bc7_atlas_bytes: ledger.bc7_atlas_bytes,
            external_texture_bytes: ledger.external_texture_bytes,
            custom_viewport_bytes: ledger.custom_viewport_bytes,
            backdrop_blur_bytes: ledger.backdrop_blur_bytes,
            video_surface_bytes: ledger.video_surface_bytes,
            swapchain_bytes: ledger.swapchain_bytes,
        };
        repr.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<GpuMemoryLedger, D::Error>
    where
        D: Deserializer<'de>,
    {
        let repr = GpuMemoryLedgerRepr::deserialize(deserializer)?;
        Ok(GpuMemoryLedger {
            persistent_pool_bytes: repr.persistent_pool_bytes,
            persistent_pool_used_bytes: repr.persistent_pool_used_bytes,
            quarantined_bytes: repr.quarantined_bytes,
            transient_ring_bytes: repr.transient_ring_bytes,
            transient_ring_used_bytes: repr.transient_ring_used_bytes,
            staging_bytes: repr.staging_bytes,
            glyph_atlas_bytes: repr.glyph_atlas_bytes,
            image_atlas_bytes: repr.image_atlas_bytes,
            tile_atlas_bytes: repr.tile_atlas_bytes,
            bc7_atlas_bytes: repr.bc7_atlas_bytes,
            external_texture_bytes: repr.external_texture_bytes,
            custom_viewport_bytes: repr.custom_viewport_bytes,
            backdrop_blur_bytes: repr.backdrop_blur_bytes,
            video_surface_bytes: repr.video_surface_bytes,
            swapchain_bytes: repr.swapchain_bytes,
        })
    }
}

mod gpu_vram_telemetry_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use unbound_gpu::{GpuVramTelemetry, VramBudgetAvailability};

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum VramBudgetAvailabilityRepr {
        Available,
        ExtensionUnsupported,
        SoftwareRasterizer,
    }

    #[derive(Serialize, Deserialize)]
    struct GpuVramTelemetryRepr {
        device_local_total_bytes: u64,
        budget_bytes: u64,
        usage_bytes: u64,
        supports_memory_budget_ext: bool,
        max_image_dimension_2d: u32,
        is_software_rasterizer: bool,
        availability: VramBudgetAvailabilityRepr,
    }

    pub fn serialize<S>(vram: &GpuVramTelemetry, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let availability = match vram.availability {
            VramBudgetAvailability::Available => VramBudgetAvailabilityRepr::Available,
            VramBudgetAvailability::ExtensionUnsupported => {
                VramBudgetAvailabilityRepr::ExtensionUnsupported
            }
            VramBudgetAvailability::SoftwareRasterizer => {
                VramBudgetAvailabilityRepr::SoftwareRasterizer
            }
        };
        let repr = GpuVramTelemetryRepr {
            device_local_total_bytes: vram.device_local_total_bytes,
            budget_bytes: vram.budget_bytes,
            usage_bytes: vram.usage_bytes,
            supports_memory_budget_ext: vram.supports_memory_budget_ext,
            max_image_dimension_2d: vram.max_image_dimension_2d,
            is_software_rasterizer: vram.is_software_rasterizer,
            availability,
        };
        repr.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<GpuVramTelemetry, D::Error>
    where
        D: Deserializer<'de>,
    {
        let repr = GpuVramTelemetryRepr::deserialize(deserializer)?;
        let availability = match repr.availability {
            VramBudgetAvailabilityRepr::Available => VramBudgetAvailability::Available,
            VramBudgetAvailabilityRepr::ExtensionUnsupported => {
                VramBudgetAvailability::ExtensionUnsupported
            }
            VramBudgetAvailabilityRepr::SoftwareRasterizer => {
                VramBudgetAvailability::SoftwareRasterizer
            }
        };
        Ok(GpuVramTelemetry {
            device_local_total_bytes: repr.device_local_total_bytes,
            budget_bytes: repr.budget_bytes,
            usage_bytes: repr.usage_bytes,
            supports_memory_budget_ext: repr.supports_memory_budget_ext,
            max_image_dimension_2d: repr.max_image_dimension_2d,
            is_software_rasterizer: repr.is_software_rasterizer,
            availability,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metric_threshold_evaluates_higher_is_worse_ranges_and_boundaries() {
        let latency = MetricThreshold::higher_is_worse(12.5, 16.6);
        assert_eq!(latency.evaluate(0.0), PerfSeverity::Good);
        assert_eq!(latency.evaluate(12.49), PerfSeverity::Good);
        assert_eq!(latency.evaluate(12.5), PerfSeverity::Caution);
        assert_eq!(latency.evaluate(15.0), PerfSeverity::Caution);
        assert_eq!(latency.evaluate(16.6), PerfSeverity::Critical);
        assert_eq!(latency.evaluate(33.3), PerfSeverity::Critical);
    }

    #[test]
    fn metric_threshold_evaluates_lower_is_worse_ranges_and_boundaries() {
        let throughput = MetricThreshold::lower_is_worse(55.0, 30.0);
        assert_eq!(throughput.evaluate(120.0), PerfSeverity::Good);
        assert_eq!(throughput.evaluate(55.01), PerfSeverity::Good);
        assert_eq!(throughput.evaluate(55.0), PerfSeverity::Caution);
        assert_eq!(throughput.evaluate(45.0), PerfSeverity::Caution);
        assert_eq!(throughput.evaluate(30.0), PerfSeverity::Critical);
        assert_eq!(throughput.evaluate(10.0), PerfSeverity::Critical);
    }

    #[test]
    fn metric_threshold_handles_non_finite_values_and_thresholds() {
        let rising = MetricThreshold::higher_is_worse(10.0, 20.0);
        assert_eq!(rising.evaluate(f32::NAN), PerfSeverity::Idle);
        assert_eq!(rising.evaluate(f32::INFINITY), PerfSeverity::Critical);
        assert_eq!(rising.evaluate(f32::NEG_INFINITY), PerfSeverity::Good);

        let falling = MetricThreshold::lower_is_worse(60.0, 30.0);
        assert_eq!(falling.evaluate(f32::NAN), PerfSeverity::Idle);
        assert_eq!(falling.evaluate(f32::INFINITY), PerfSeverity::Good);
        assert_eq!(falling.evaluate(f32::NEG_INFINITY), PerfSeverity::Critical);

        let nan_warn = MetricThreshold::new(f32::NAN, 20.0, true);
        assert_eq!(nan_warn.evaluate(15.0), PerfSeverity::Idle);

        let inf_critical = MetricThreshold::new(10.0, f32::INFINITY, true);
        assert_eq!(inf_critical.evaluate(15.0), PerfSeverity::Idle);
    }

    #[test]
    fn metric_threshold_constructors_and_equality() {
        assert_eq!(
            MetricThreshold::higher_is_worse(12.0, 16.0),
            MetricThreshold::new(12.0, 16.0, true)
        );
        assert_eq!(
            MetricThreshold::lower_is_worse(55.0, 30.0),
            MetricThreshold::new(55.0, 30.0, false)
        );
    }
}
