#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct GpuMemoryWatermark {
    pub pool_live_bytes: u32,
    pub pool_capacity_bytes: u32,
    pub pool_live_slots: u32,
    pub tlsf_allocated_bytes: u32,
    pub tlsf_capacity_bytes: u32,
    pub tlsf_fragmentation: f32,
    pub quarantined_bytes: u64,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuMemoryLedger {
    pub persistent_pool_bytes: u64,
    pub persistent_pool_used_bytes: u64,
    pub quarantined_bytes: u64,
    pub transient_ring_bytes: u64,
    pub transient_ring_used_bytes: u64,
    pub staging_bytes: u64,
    pub glyph_atlas_bytes: u64,
    pub image_atlas_bytes: u64,
    pub tile_atlas_bytes: u64,
    pub bc7_atlas_bytes: u64,
    pub external_texture_bytes: u64,
    pub custom_viewport_bytes: u64,
    pub backdrop_blur_bytes: u64,
    pub video_surface_bytes: u64,
    pub swapchain_bytes: u64,
}

impl GpuMemoryLedger {
    #[must_use]
    pub const fn total_tracked_bytes(&self) -> u64 {
        self.persistent_pool_bytes
            .saturating_add(self.transient_ring_bytes)
            .saturating_add(self.staging_bytes)
            .saturating_add(self.glyph_atlas_bytes)
            .saturating_add(self.image_atlas_bytes)
            .saturating_add(self.tile_atlas_bytes)
            .saturating_add(self.bc7_atlas_bytes)
            .saturating_add(self.external_texture_bytes)
            .saturating_add(self.custom_viewport_bytes)
            .saturating_add(self.backdrop_blur_bytes)
            .saturating_add(self.video_surface_bytes)
            .saturating_add(self.swapchain_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::{GpuMemoryLedger, GpuMemoryWatermark};

    #[test]
    fn gpu_memory_ledger_total_tracked_bytes_sums_disjoint_subsystems_without_double_counting() {
        let ledger = GpuMemoryLedger {
            persistent_pool_bytes: 64 * 1024 * 1024,
            persistent_pool_used_bytes: 12 * 1024 * 1024,
            quarantined_bytes: 2 * 1024 * 1024,
            transient_ring_bytes: 4 * 1024 * 1024,
            transient_ring_used_bytes: 512 * 1024,
            staging_bytes: 16 * 1024 * 1024,
            glyph_atlas_bytes: 4 * 1024 * 1024,
            image_atlas_bytes: 16 * 1024 * 1024,
            tile_atlas_bytes: 8 * 1024 * 1024,
            bc7_atlas_bytes: 4 * 1024 * 1024,
            external_texture_bytes: 2 * 1024 * 1024,
            custom_viewport_bytes: 32 * 1024 * 1024,
            backdrop_blur_bytes: 6 * 1024 * 1024,
            video_surface_bytes: 10 * 1024 * 1024,
            swapchain_bytes: 24 * 1024 * 1024,
        };
        let expected = (64 + 4 + 16 + 4 + 16 + 8 + 4 + 2 + 32 + 6 + 10 + 24) * 1024 * 1024;
        assert_eq!(ledger.total_tracked_bytes(), expected);
    }

    #[test]
    fn gpu_memory_ledger_total_tracked_bytes_saturates_on_overflow() {
        let ledger = GpuMemoryLedger {
            persistent_pool_bytes: u64::MAX,
            transient_ring_bytes: 1,
            ..GpuMemoryLedger::default()
        };
        assert_eq!(ledger.total_tracked_bytes(), u64::MAX);
    }

    #[test]
    fn gpu_memory_watermark_default_is_zeroed() {
        let watermark = GpuMemoryWatermark::default();
        assert_eq!(watermark.pool_live_bytes, 0);
        assert_eq!(watermark.pool_capacity_bytes, 0);
        assert_eq!(watermark.pool_live_slots, 0);
        assert_eq!(watermark.tlsf_allocated_bytes, 0);
        assert_eq!(watermark.tlsf_capacity_bytes, 0);
        assert_eq!(watermark.tlsf_fragmentation, 0.0);
        assert_eq!(watermark.quarantined_bytes, 0);
    }
}
