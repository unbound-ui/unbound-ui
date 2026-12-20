//! 全子系统显存分类账与持久化池内存水位快照。
//!
//! 本模块为纯 CPU 数据结构，零 Vulkan 设备依赖，可在任意无 GPU 环境下独立单测。

/// 渲染器持久缓冲池与 TLSF 分配器水位快照，供实时性能监测展示。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct GpuMemoryWatermark {
    /// 持久场景池当前活跃字节数。
    pub pool_live_bytes: u32,
    /// 持久场景池总容量（字节）。
    pub pool_capacity_bytes: u32,
    /// 持久场景池活跃槽位数。
    pub pool_live_slots: u32,
    /// TLSF 分配器已分配字节数。
    pub tlsf_allocated_bytes: u32,
    /// TLSF 分配器总容量（字节）。
    pub tlsf_capacity_bytes: u32,
    /// TLSF 空闲碎片率（`0.0..=1.0`）。
    pub tlsf_fragmentation: f32,
    /// 当前处于 Epoch 隔离队列等待 GPU 退役的载荷总字节数。
    pub quarantined_bytes: u64,
}

/// 全子系统 GPU 显存与宿主可见 Staging 缓冲分类账快照。
///
/// 其中 `persistent_pool_used_bytes`、`quarantined_bytes` 为 `persistent_pool_bytes` 内部的子口径，
/// `transient_ring_used_bytes` 为 `transient_ring_bytes` 内部的子口径，`staging_bytes` 不含
/// `transient_ring_bytes` 以避免重复计账。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuMemoryLedger {
    /// 持久化场景池设备缓冲总容量（字节）。
    pub persistent_pool_bytes: u64,
    /// 持久化场景池当前活跃已用字节数（子口径，包含于 `persistent_pool_bytes` 内）。
    pub persistent_pool_used_bytes: u64,
    /// 持久化场景池 Epoch 隔离队列中等待退役的字节数（子口径，包含于 `persistent_pool_bytes` 内）。
    pub quarantined_bytes: u64,
    /// 逐帧瞬态上传环总容量（字节）。
    pub transient_ring_bytes: u64,
    /// 逐帧瞬态上传环当前活跃槽位已用字节数（子口径，包含于 `transient_ring_bytes` 内）。
    pub transient_ring_used_bytes: u64,
    /// 非瞬态环的宿主可见 Staging 缓冲总字节数（含通用回读 Staging、瓦片/BC7/视频/同步图集 Staging）。
    pub staging_bytes: u64,
    /// 同步字形图集（R8）显存字节数。
    pub glyph_atlas_bytes: u64,
    /// 同步图像图集（RGBA8）显存字节数。
    pub image_atlas_bytes: u64,
    /// 动态 RGBA8 瓦片图集池显存字节数。
    pub tile_atlas_bytes: u64,
    /// 动态 BC7 压缩图集与独立 BC7 纹理显存字节数。
    pub bc7_atlas_bytes: u64,
    /// 渲染器托管外部 RGBA8 纹理显存字节数。
    pub external_texture_bytes: u64,
    /// 离屏 3D 视口（Resolve + MSAA + Depth）显存字节数。
    pub custom_viewport_bytes: u64,
    /// 背景亚克力模糊池与中转附件显存字节数。
    pub backdrop_blur_bytes: u64,
    /// 视频表面目标纹理与源平面显存字节数。
    pub video_surface_bytes: u64,
    /// 外部窗口交换链估算显存字节数（由调用方传入）。
    pub swapchain_bytes: u64,
}

impl GpuMemoryLedger {
    /// 计算全部互不重叠的已追踪底层显存与 Staging 缓冲总字节数（不含子口径重复项）。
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
