use std::time::{Duration, Instant};

use unbound_gpu::device::{Gpu, GpuVramTelemetry, VramBudgetAvailability};
use unbound_gpu::pipeline::EXTERNAL_TEXTURE_SLOTS;
use unbound_platform::{
    HostMemoryTelemetry, query_host_memory_telemetry, query_process_ram_detailed,
};

pub use unbound_widgets::{
    AllocatorStatsSnapshot, MetricAvailability, RamLedger, VramLedgerSnapshot,
};

use crate::assets::AssetHub;

pub const DEFAULT_TELEMETRY_SAMPLE_INTERVAL: Duration = Duration::from_millis(1500);
pub const DEFAULT_RAM_SAMPLE_INTERVAL: Duration = Duration::from_millis(250);
pub const DEFAULT_RAM_SAMPLE_INTERVAL_MS: f64 = 250.0;

pub trait AllocatorStatsProvider: Send + Sync {
    fn sample_allocator_stats(&self) -> AllocatorStatsSnapshot;
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameworkRamBreakdown {
    pub ui_world_bytes: u64,
    pub layout_cache_bytes: u64,
    pub glyph_cache_bytes: u64,
    pub scene_buffer_bytes: u64,
    pub resource_cache_bytes: u64,
}

#[must_use]
pub fn sample_process_ram() -> RamLedger {
    match query_process_ram_detailed() {
        Ok(sample) => RamLedger {
            process_availability: MetricAvailability::Available,
            working_set_bytes: Some(sample.working_set_bytes),
            peak_working_set_bytes: Some(sample.peak_working_set_bytes),
            private_bytes: sample.private_bytes,
            virtual_bytes: sample.virtual_bytes,
            rss_file_bytes: sample.rss_file_bytes,
            ui_world_bytes: 0,
            layout_cache_bytes: 0,
            glyph_cache_bytes: 0,
            scene_buffer_bytes: 0,
            resource_cache_bytes: 0,
            allocator: AllocatorStatsSnapshot::default(),
        },
        Err(reason) => RamLedger {
            process_availability: MetricAvailability::unavailable(reason),
            working_set_bytes: None,
            peak_working_set_bytes: None,
            private_bytes: None,
            virtual_bytes: None,
            rss_file_bytes: None,
            ui_world_bytes: 0,
            layout_cache_bytes: 0,
            glyph_cache_bytes: 0,
            scene_buffer_bytes: 0,
            resource_cache_bytes: 0,
            allocator: AllocatorStatsSnapshot::default(),
        },
    }
}

#[must_use]
pub fn collect_ram_ledger(
    framework: FrameworkRamBreakdown,
    allocator: Option<&dyn AllocatorStatsProvider>,
) -> RamLedger {
    let mut ledger = sample_process_ram();
    ledger.ui_world_bytes = framework.ui_world_bytes;
    ledger.layout_cache_bytes = framework.layout_cache_bytes;
    ledger.glyph_cache_bytes = framework.glyph_cache_bytes;
    ledger.scene_buffer_bytes = framework.scene_buffer_bytes;
    ledger.resource_cache_bytes = framework.resource_cache_bytes;
    if let Some(provider) = allocator {
        ledger.allocator = provider.sample_allocator_stats();
    }
    ledger
}

#[derive(Clone, Debug)]
pub struct ProcessRamSampler {
    interval: Duration,
    last_sampled_at: Option<Instant>,
    cached: Option<RamLedger>,
}

impl Default for ProcessRamSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessRamSampler {
    #[must_use]
    pub const fn new() -> Self {
        Self::with_interval(DEFAULT_RAM_SAMPLE_INTERVAL)
    }

    #[must_use]
    pub const fn with_interval(interval: Duration) -> Self {
        Self {
            interval,
            last_sampled_at: None,
            cached: None,
        }
    }

    #[must_use]
    pub const fn interval(&self) -> Duration {
        self.interval
    }

    #[must_use]
    pub const fn cached(&self) -> Option<&RamLedger> {
        self.cached.as_ref()
    }

    #[must_use]
    pub fn sample_throttled(
        &mut self,
        now: Instant,
        framework: FrameworkRamBreakdown,
        allocator: Option<&dyn AllocatorStatsProvider>,
    ) -> RamLedger {
        if let (Some(last), Some(cached)) = (self.last_sampled_at, self.cached.as_ref()) {
            if now.saturating_duration_since(last) < self.interval {
                return cached.clone();
            }
        }
        let ledger = collect_ram_ledger(framework, allocator);
        self.last_sampled_at = Some(now);
        self.cached = Some(ledger.clone());
        ledger
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ResourceTelemetrySnapshot {
    pub host: HostMemoryTelemetry,
    pub gpu: GpuVramTelemetry,
    pub external_slots_used: u32,
    pub external_slots_capacity: u32,
    pub rgba_atlas_pages: u32,
    pub bc7_vram_bytes: u64,
    pub bc7_active_pages: u32,
    pub tile_atlas_vram_bytes: u64,
    pub staging_buffer_bytes: u64,
    pub sampled_at: Instant,
}

impl ResourceTelemetrySnapshot {
    #[must_use]
    pub const fn empty(sampled_at: Instant) -> Self {
        Self {
            host: HostMemoryTelemetry {
                total_physical_bytes: 0,
                available_physical_bytes: 0,
                process_rss_bytes: 0,
                logical_cpu_cores: 0,
            },
            gpu: GpuVramTelemetry {
                device_local_total_bytes: 0,
                budget_bytes: 0,
                usage_bytes: 0,
                supports_memory_budget_ext: false,
                max_image_dimension_2d: 0,
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::ExtensionUnsupported,
            },
            external_slots_used: 0,
            external_slots_capacity: EXTERNAL_TEXTURE_SLOTS,
            rgba_atlas_pages: 0,
            bc7_vram_bytes: 0,
            bc7_active_pages: 0,
            tile_atlas_vram_bytes: 0,
            staging_buffer_bytes: 0,
            sampled_at,
        }
    }

    #[must_use]
    pub const fn from_parts(
        host: HostMemoryTelemetry,
        input: ResourceTelemetryInput,
        sampled_at: Instant,
    ) -> Self {
        let external_slots_capacity = if input.external_slots_capacity == 0 {
            EXTERNAL_TEXTURE_SLOTS
        } else {
            input.external_slots_capacity
        };
        Self {
            host,
            gpu: input.gpu,
            external_slots_used: input.external_slots_used,
            external_slots_capacity,
            rgba_atlas_pages: input.rgba_atlas_pages,
            bc7_vram_bytes: input.bc7_vram_bytes,
            bc7_active_pages: input.bc7_active_pages,
            tile_atlas_vram_bytes: input.tile_atlas_vram_bytes,
            staging_buffer_bytes: input.staging_buffer_bytes,
            sampled_at,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceTelemetryInput {
    pub gpu: GpuVramTelemetry,
    pub external_slots_used: u32,
    pub external_slots_capacity: u32,
    pub rgba_atlas_pages: u32,
    pub bc7_vram_bytes: u64,
    pub bc7_active_pages: u32,
    pub tile_atlas_vram_bytes: u64,
    pub staging_buffer_bytes: u64,
}

impl ResourceTelemetryInput {
    #[must_use]
    pub fn collect(
        assets: &AssetHub,
        gpu: Option<&Gpu>,
        external_slots_used: u32,
        tile_atlas_vram_bytes: u64,
    ) -> Self {
        let rgba_atlas_pages = assets.rgba_atlas_pages();
        let bc7_vram_bytes = assets.bc7_vram_bytes();
        let bc7_active_pages = u32::try_from(assets.bc7_active_pages()).unwrap_or(u32::MAX);
        let tracked_vram_bytes = assets
            .estimated_tracked_vram_bytes()
            .saturating_add(tile_atlas_vram_bytes);
        let gpu_telemetry = gpu
            .map(|device| device.query_vram_telemetry(tracked_vram_bytes))
            .unwrap_or_default();

        Self {
            gpu: gpu_telemetry,
            external_slots_used,
            external_slots_capacity: EXTERNAL_TEXTURE_SLOTS,
            rgba_atlas_pages,
            bc7_vram_bytes,
            bc7_active_pages,
            tile_atlas_vram_bytes,
            staging_buffer_bytes: 0,
        }
    }

    #[inline]
    #[must_use]
    pub const fn with_staging_buffer_bytes(mut self, staging_buffer_bytes: u64) -> Self {
        self.staging_buffer_bytes = staging_buffer_bytes;
        self
    }
}

#[derive(Clone, Debug)]
pub struct ResourceTelemetrySampler {
    interval: Duration,
    cached: Option<ResourceTelemetrySnapshot>,
}

impl Default for ResourceTelemetrySampler {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourceTelemetrySampler {
    #[must_use]
    pub const fn new() -> Self {
        Self::with_interval(DEFAULT_TELEMETRY_SAMPLE_INTERVAL)
    }

    #[must_use]
    pub const fn with_interval(interval: Duration) -> Self {
        Self {
            interval,
            cached: None,
        }
    }

    #[must_use]
    pub const fn interval(&self) -> Duration {
        self.interval
    }

    pub fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
    }

    #[must_use]
    pub const fn cached(&self) -> Option<&ResourceTelemetrySnapshot> {
        self.cached.as_ref()
    }

    pub fn invalidate_cache(&mut self) {
        self.cached = None;
    }

    #[must_use]
    pub fn sample_throttled(
        &mut self,
        assets: &AssetHub,
        gpu: Option<&Gpu>,
        external_slots_used: u32,
        tile_atlas_vram_bytes: u64,
    ) -> ResourceTelemetrySnapshot {
        self.sample_throttled_at(Instant::now(), || {
            (
                query_host_memory_telemetry(),
                ResourceTelemetryInput::collect(
                    assets,
                    gpu,
                    external_slots_used,
                    tile_atlas_vram_bytes,
                ),
            )
        })
    }

    #[must_use]
    pub fn sample_now(
        &mut self,
        assets: &AssetHub,
        gpu: Option<&Gpu>,
        external_slots_used: u32,
        tile_atlas_vram_bytes: u64,
    ) -> ResourceTelemetrySnapshot {
        self.sample_now_at(Instant::now(), || {
            (
                query_host_memory_telemetry(),
                ResourceTelemetryInput::collect(
                    assets,
                    gpu,
                    external_slots_used,
                    tile_atlas_vram_bytes,
                ),
            )
        })
    }

    #[must_use]
    pub fn sample_throttled_at<F>(&mut self, now: Instant, collect: F) -> ResourceTelemetrySnapshot
    where
        F: FnOnce() -> (HostMemoryTelemetry, ResourceTelemetryInput),
    {
        if let Some(snapshot) = self.cached {
            if now.saturating_duration_since(snapshot.sampled_at) < self.interval {
                return snapshot;
            }
        }
        self.sample_now_at(now, collect)
    }

    #[must_use]
    pub fn sample_now_at<F>(&mut self, now: Instant, collect: F) -> ResourceTelemetrySnapshot
    where
        F: FnOnce() -> (HostMemoryTelemetry, ResourceTelemetryInput),
    {
        let (host, input) = collect();
        let snapshot = ResourceTelemetrySnapshot::from_parts(host, input, now);
        self.cached = Some(snapshot);
        snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AllocatorStatsProvider, AllocatorStatsSnapshot, FrameworkRamBreakdown, MetricAvailability,
        collect_ram_ledger, sample_process_ram,
    };

    struct MockAllocatorProvider;

    impl AllocatorStatsProvider for MockAllocatorProvider {
        fn sample_allocator_stats(&self) -> AllocatorStatsSnapshot {
            AllocatorStatsSnapshot {
                availability: MetricAvailability::Available,
                allocator_name: Some("mock_mimalloc".to_owned()),
                allocated_bytes: Some(16 * 1024 * 1024),
                committed_bytes: Some(24 * 1024 * 1024),
                peak_allocated_bytes: Some(32 * 1024 * 1024),
            }
        }
    }

    #[test]
    fn sample_process_ram_reports_valid_availability_on_current_platform() {
        let ledger = sample_process_ram();
        #[cfg(any(windows, target_os = "linux"))]
        {
            assert_eq!(ledger.process_availability, MetricAvailability::Available);
            assert!(ledger.working_set_bytes.is_some_and(|b| b > 0));
            assert!(ledger.peak_working_set_bytes.is_some_and(|b| b > 0));
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            assert!(matches!(
                ledger.process_availability,
                MetricAvailability::Unavailable { .. }
            ));
            assert!(ledger.working_set_bytes.is_none());
        }
        assert!(!ledger.allocator.availability.is_available());
    }

    #[test]
    fn collect_ram_ledger_combines_framework_breakdown_and_optional_allocator() {
        let breakdown = FrameworkRamBreakdown {
            ui_world_bytes: 1024,
            layout_cache_bytes: 2048,
            glyph_cache_bytes: 4096,
            scene_buffer_bytes: 8192,
            resource_cache_bytes: 16_384,
        };
        let without_alloc = collect_ram_ledger(breakdown, None);
        assert_eq!(without_alloc.framework_tracked_total_bytes(), 31_744);
        assert!(!without_alloc.allocator.availability.is_available());

        let provider = MockAllocatorProvider;
        let with_alloc = collect_ram_ledger(breakdown, Some(&provider));
        assert!(with_alloc.allocator.availability.is_available());
        assert_eq!(
            with_alloc.allocator.allocator_name.as_deref(),
            Some("mock_mimalloc")
        );
        assert_eq!(with_alloc.allocator.allocated_bytes, Some(16 * 1024 * 1024));
    }
}
