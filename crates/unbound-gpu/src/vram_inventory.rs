use crate::data::{ExternalTextureFilter, ImageChannelMask};
use crate::device::VramBudgetAvailability;
use crate::frame::GpuMemoryLedger;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum VramCategory {
    GlyphAtlas = 0,
    ImageAtlas = 1,
    TileAtlas = 2,
    Bc7Atlas = 3,
    ExternalTexture = 4,
    VideoSurface = 5,
    CustomViewport = 6,
    BackdropBlur = 7,
    Swapchain = 8,
    PersistentPool = 9,
    TransientRing = 10,
    Staging = 11,
}

impl VramCategory {
    pub const ALL: [Self; 12] = [
        Self::GlyphAtlas,
        Self::ImageAtlas,
        Self::TileAtlas,
        Self::Bc7Atlas,
        Self::ExternalTexture,
        Self::VideoSurface,
        Self::CustomViewport,
        Self::BackdropBlur,
        Self::Swapchain,
        Self::PersistentPool,
        Self::TransientRing,
        Self::Staging,
    ];

    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VramResourceKind {
    GlyphAtlasPage,
    ImageAtlasPage,
    TileAtlasPage,
    Bc7AtlasPage,
    Bc7ExternalImage,
    ExternalTexture,
    ExternalBlurTexture,
    VideoSurface,
    CustomViewport,
    BackdropBlurTarget,
    BackdropScratch,
    Swapchain,
    PersistentPool,
    TransientRing,
    StagingBuffer,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VramUnsampleableReason {
    DepthOrMsaaNoSampledUsage,
    SwapchainPresentOnly,
    BackdropScratchActiveTarget,
    BlurTargetGeneralLayout,
    VideoYuvPlanarSource,
    NonTextureBuffer,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct VramSubItemRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VramSubItem {
    pub label: String,
    pub pixel_rect: VramSubItemRect,
    pub uv_rect: [f32; 4],
    pub bytes: u64,
    pub meta: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VramResourceSummary {
    pub id: u64,
    pub kind: VramResourceKind,
    pub category: VramCategory,
    pub debug_label: Option<String>,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub allocation_bytes: u64,
    pub estimated_bytes: u64,
    pub is_estimated_only: bool,
    pub bindless_slot: Option<u32>,
    pub layer_index: Option<u32>,
    pub occupancy_ratio: Option<f32>,
    pub sub_item_count: u32,
    pub previewable: bool,
    pub unsampleable_reason: Option<VramUnsampleableReason>,
    pub generation: u64,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct VramStagingBreakdown {
    pub core_staging_bytes: u64,
    pub tile_atlas_staging_bytes: u64,
    pub bc7_atlas_staging_bytes: u64,
    pub video_staging_bytes: u64,
    pub atlas_staging_bytes: u64,
    pub deferred_staging_bytes: u64,
}

impl VramStagingBreakdown {
    #[must_use]
    pub const fn total_bytes(&self) -> u64 {
        self.core_staging_bytes
            .saturating_add(self.tile_atlas_staging_bytes)
            .saturating_add(self.bc7_atlas_staging_bytes)
            .saturating_add(self.video_staging_bytes)
            .saturating_add(self.atlas_staging_bytes)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VramBudgetSummary {
    pub tracked_total_bytes: u64,
    pub pipeline_internal_bytes: u64,
    pub suballocator_slack_bytes: u64,
    pub driver_usage_bytes: Option<u64>,
    pub driver_budget_bytes: Option<u64>,
    pub uncategorized_delta_bytes: Option<u64>,
    pub is_software_rasterizer: bool,
    pub availability: VramBudgetAvailability,
}

#[inline]
#[must_use]
pub const fn compute_uncategorized_delta_bytes(
    driver_usage_bytes: u64,
    tracked_total_bytes: u64,
    pipeline_internal_bytes: u64,
) -> u64 {
    driver_usage_bytes.saturating_sub(tracked_total_bytes.saturating_add(pipeline_internal_bytes))
}

#[inline]
#[must_use]
pub const fn compute_uncategorized_delta_with_slack(
    driver_usage_bytes: u64,
    tracked_total_bytes: u64,
    pipeline_internal_bytes: u64,
    suballocator_slack_bytes: u64,
) -> u64 {
    driver_usage_bytes.saturating_sub(
        tracked_total_bytes
            .saturating_add(pipeline_internal_bytes)
            .saturating_add(suballocator_slack_bytes),
    )
}

#[must_use]
pub fn aggregate_vram_inventory_snapshots(
    snapshots: &[&GpuVramInventorySnapshot],
) -> Option<GpuVramInventorySnapshot> {
    let first = *snapshots.first()?;
    if snapshots.len() == 1 {
        let mut single = first.clone();
        if let Some(usage) = single.budget.driver_usage_bytes {
            single.budget.uncategorized_delta_bytes = Some(compute_uncategorized_delta_with_slack(
                usage,
                single.budget.tracked_total_bytes,
                single.budget.pipeline_internal_bytes,
                single.budget.suballocator_slack_bytes,
            ));
        }
        return Some(single);
    }

    let mut ledger = GpuMemoryLedger::default();
    let mut pipeline_internal_bytes = 0u64;
    let mut suballocator_slack_bytes = 0u64;
    let mut staging_breakdown = VramStagingBreakdown::default();
    let mut transient_ring = TransientRingInventoryInfo::default();
    let mut driver_usage_bytes: Option<u64> = None;
    let mut driver_budget_bytes: Option<u64> = None;
    let mut is_software_rasterizer = false;
    let mut availability = first.budget.availability;
    let total_resources: usize = snapshots.iter().map(|s| s.resources.len()).sum();
    let mut resources = Vec::with_capacity(total_resources);

    for snap in snapshots {
        ledger.persistent_pool_bytes = ledger
            .persistent_pool_bytes
            .saturating_add(snap.ledger.persistent_pool_bytes);
        ledger.persistent_pool_used_bytes = ledger
            .persistent_pool_used_bytes
            .saturating_add(snap.ledger.persistent_pool_used_bytes);
        ledger.quarantined_bytes = ledger
            .quarantined_bytes
            .saturating_add(snap.ledger.quarantined_bytes);
        ledger.transient_ring_bytes = ledger
            .transient_ring_bytes
            .saturating_add(snap.ledger.transient_ring_bytes);
        ledger.transient_ring_used_bytes = ledger
            .transient_ring_used_bytes
            .saturating_add(snap.ledger.transient_ring_used_bytes);
        ledger.staging_bytes = ledger
            .staging_bytes
            .saturating_add(snap.ledger.staging_bytes);
        ledger.glyph_atlas_bytes = ledger
            .glyph_atlas_bytes
            .saturating_add(snap.ledger.glyph_atlas_bytes);
        ledger.image_atlas_bytes = ledger
            .image_atlas_bytes
            .saturating_add(snap.ledger.image_atlas_bytes);
        ledger.tile_atlas_bytes = ledger
            .tile_atlas_bytes
            .saturating_add(snap.ledger.tile_atlas_bytes);
        ledger.bc7_atlas_bytes = ledger
            .bc7_atlas_bytes
            .saturating_add(snap.ledger.bc7_atlas_bytes);
        ledger.external_texture_bytes = ledger
            .external_texture_bytes
            .saturating_add(snap.ledger.external_texture_bytes);
        ledger.custom_viewport_bytes = ledger
            .custom_viewport_bytes
            .saturating_add(snap.ledger.custom_viewport_bytes);
        ledger.backdrop_blur_bytes = ledger
            .backdrop_blur_bytes
            .saturating_add(snap.ledger.backdrop_blur_bytes);
        ledger.video_surface_bytes = ledger
            .video_surface_bytes
            .saturating_add(snap.ledger.video_surface_bytes);
        ledger.swapchain_bytes = ledger
            .swapchain_bytes
            .saturating_add(snap.ledger.swapchain_bytes);

        pipeline_internal_bytes =
            pipeline_internal_bytes.saturating_add(snap.pipeline_internal_bytes);
        suballocator_slack_bytes =
            suballocator_slack_bytes.max(snap.budget.suballocator_slack_bytes);

        staging_breakdown.core_staging_bytes = staging_breakdown
            .core_staging_bytes
            .saturating_add(snap.staging_breakdown.core_staging_bytes);
        staging_breakdown.tile_atlas_staging_bytes = staging_breakdown
            .tile_atlas_staging_bytes
            .saturating_add(snap.staging_breakdown.tile_atlas_staging_bytes);
        staging_breakdown.bc7_atlas_staging_bytes = staging_breakdown
            .bc7_atlas_staging_bytes
            .saturating_add(snap.staging_breakdown.bc7_atlas_staging_bytes);
        staging_breakdown.video_staging_bytes = staging_breakdown
            .video_staging_bytes
            .saturating_add(snap.staging_breakdown.video_staging_bytes);
        staging_breakdown.atlas_staging_bytes = staging_breakdown
            .atlas_staging_bytes
            .saturating_add(snap.staging_breakdown.atlas_staging_bytes);
        staging_breakdown.deferred_staging_bytes = staging_breakdown
            .deferred_staging_bytes
            .saturating_add(snap.staging_breakdown.deferred_staging_bytes);

        transient_ring.slot_capacity_bytes = transient_ring
            .slot_capacity_bytes
            .saturating_add(snap.transient_ring.slot_capacity_bytes);
        transient_ring.frames_in_flight = transient_ring
            .frames_in_flight
            .max(snap.transient_ring.frames_in_flight);
        transient_ring.frame_used_bytes = transient_ring
            .frame_used_bytes
            .saturating_add(snap.transient_ring.frame_used_bytes);
        transient_ring.high_water_bytes = transient_ring
            .high_water_bytes
            .saturating_add(snap.transient_ring.high_water_bytes);
        transient_ring.overflows = transient_ring
            .overflows
            .saturating_add(snap.transient_ring.overflows);

        if snap.budget.availability == VramBudgetAvailability::Available {
            availability = VramBudgetAvailability::Available;
            if driver_usage_bytes.is_none() {
                driver_usage_bytes = snap.budget.driver_usage_bytes;
            }
            if driver_budget_bytes.is_none() {
                driver_budget_bytes = snap.budget.driver_budget_bytes;
            }
        }
        is_software_rasterizer |= snap.budget.is_software_rasterizer;
        resources.extend(snap.resources.iter().cloned());
    }

    let tracked_total_bytes = ledger.total_tracked_bytes();
    let category_bytes = GpuVramInventorySnapshot::category_bytes_from_ledger(&ledger);
    let uncategorized_delta_bytes = driver_usage_bytes.map(|usage| {
        compute_uncategorized_delta_with_slack(
            usage,
            tracked_total_bytes,
            pipeline_internal_bytes,
            suballocator_slack_bytes,
        )
    });

    Some(GpuVramInventorySnapshot {
        ledger,
        category_bytes,
        pipeline_internal_bytes,
        staging_breakdown,
        budget: VramBudgetSummary {
            tracked_total_bytes,
            pipeline_internal_bytes,
            suballocator_slack_bytes,
            driver_usage_bytes,
            driver_budget_bytes,
            uncategorized_delta_bytes,
            is_software_rasterizer,
            availability,
        },
        transient_ring,
        resources,
    })
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SwapchainVramMeta {
    pub width: u32,
    pub height: u32,
    pub image_count: u32,
    pub format: ash::vk::Format,
    pub estimated_bytes: u64,
}

impl Default for SwapchainVramMeta {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            image_count: 0,
            format: ash::vk::Format::UNDEFINED,
            estimated_bytes: 0,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TransientRingInventoryInfo {
    pub slot_capacity_bytes: u32,
    pub frames_in_flight: u32,
    pub frame_used_bytes: u32,
    pub high_water_bytes: u32,
    pub overflows: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GpuVramInventorySnapshot {
    pub ledger: GpuMemoryLedger,
    pub category_bytes: [u64; 12],
    pub pipeline_internal_bytes: u64,
    pub staging_breakdown: VramStagingBreakdown,
    pub budget: VramBudgetSummary,
    pub transient_ring: TransientRingInventoryInfo,
    pub resources: Vec<VramResourceSummary>,
}

impl GpuVramInventorySnapshot {
    #[must_use]
    pub fn category_sum(&self) -> u64 {
        self.category_bytes
            .iter()
            .fold(0u64, |acc, &bytes| acc.saturating_add(bytes))
    }

    #[must_use]
    pub const fn bytes_for(&self, category: VramCategory) -> u64 {
        self.category_bytes[category.index()]
    }

    #[must_use]
    pub const fn category_bytes_from_ledger(ledger: &GpuMemoryLedger) -> [u64; 12] {
        [
            ledger.glyph_atlas_bytes,
            ledger.image_atlas_bytes,
            ledger.tile_atlas_bytes,
            ledger.bc7_atlas_bytes,
            ledger.external_texture_bytes,
            ledger.video_surface_bytes,
            ledger.custom_viewport_bytes,
            ledger.backdrop_blur_bytes,
            ledger.swapchain_bytes,
            ledger.persistent_pool_bytes,
            ledger.transient_ring_bytes,
            ledger.staging_bytes,
        ]
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ReadbackTextureSource {
    AtlasR8Layer(u32),
    AtlasRgba8Layer(u32),
    ExternalSlot(u32),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TextureReadbackRequest {
    pub source: ReadbackTextureSource,
    pub src_x: u32,
    pub src_y: u32,
    pub width: u32,
    pub height: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub channel_mask: ImageChannelMask,
    pub disable_alpha: bool,
    pub linear_source: bool,
    pub rotate_ccw90: bool,
    pub nearest_filter: bool,
}

impl TextureReadbackRequest {
    #[must_use]
    pub const fn full(source: ReadbackTextureSource, width: u32, height: u32) -> Self {
        Self {
            source,
            src_x: 0,
            src_y: 0,
            width,
            height,
            source_width: width,
            source_height: height,
            channel_mask: ImageChannelMask::Rgba,
            disable_alpha: false,
            linear_source: true,
            rotate_ccw90: false,
            nearest_filter: true,
        }
    }

    #[must_use]
    pub const fn payload_flags(&self) -> u32 {
        let mut flags = (self.channel_mask as u32) & crate::data::IMAGE_CHANNEL_MASK;
        if self.disable_alpha {
            flags |= crate::data::IMAGE_FLAG_DISABLE_ALPHA;
        }
        if self.nearest_filter {
            flags |= (ExternalTextureFilter::Nearest as u32) << crate::data::IMAGE_FILTER_SHIFT;
        }
        if self.rotate_ccw90 {
            flags |= crate::data::IMAGE_FLAG_ROTATE_CCW90;
        }
        if self.linear_source {
            flags |= crate::data::IMAGE_FLAG_LINEAR_SOURCE;
        }
        flags
    }

    #[must_use]
    pub fn uv_bounds(&self) -> ([f32; 2], [f32; 2]) {
        let sw = self.source_width.max(1) as f32;
        let sh = self.source_height.max(1) as f32;
        let u0 = (self.src_x as f32 / sw).clamp(0.0, 1.0);
        let v0 = (self.src_y as f32 / sh).clamp(0.0, 1.0);
        let u1 = ((self.src_x.saturating_add(self.width)) as f32 / sw).clamp(0.0, 1.0);
        let v1 = ((self.src_y.saturating_add(self.height)) as f32 / sh).clamp(0.0, 1.0);
        ([u0, v0], [u1, v1])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureReadbackResult {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

#[inline]
fn normalize_vram_format_token(fmt: &str) -> &str {
    let token = fmt.split_whitespace().next().unwrap_or("");
    let bytes = token.as_bytes();
    if bytes.len() >= 10 && bytes[..10].eq_ignore_ascii_case(b"VK_FORMAT_") {
        token.get(10..).unwrap_or(token)
    } else {
        token
    }
}

#[inline]
fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

#[must_use]
pub fn vram_format_is_single_channel_r8(fmt: &str) -> bool {
    let token = normalize_vram_format_token(fmt);
    let bytes = token.as_bytes();
    bytes.eq_ignore_ascii_case(b"R8")
        || (bytes.len() > 3 && bytes[..3].eq_ignore_ascii_case(b"R8_"))
}

#[must_use]
pub fn vram_format_needs_linear_source(fmt: &str) -> bool {
    if vram_format_is_single_channel_r8(fmt) {
        return true;
    }
    let token = normalize_vram_format_token(fmt);
    if token.is_empty() {
        return false;
    }
    if contains_ascii_case_insensitive(token, "SFLOAT")
        || contains_ascii_case_insensitive(token, "UFLOAT")
    {
        return true;
    }
    let bytes = token.as_bytes();
    let ends_with_srgb = bytes.len() > 5 && bytes[bytes.len() - 5..].eq_ignore_ascii_case(b"_SRGB");
    ends_with_srgb || contains_ascii_case_insensitive(token, "_SRGB_")
}

#[inline]
#[must_use]
pub const fn encode_vram_resource_id(category: VramCategory, sub_kind: u8, local_id: u64) -> u64 {
    ((category as u64) << 56) | ((sub_kind as u64) << 48) | (local_id & 0x0000_FFFF_FFFF_FFFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::IMAGE_FLAG_LINEAR_SOURCE;

    #[test]
    fn category_bytes_match_ledger_12_fields_exactly() {
        let ledger = GpuMemoryLedger {
            persistent_pool_bytes: 100,
            persistent_pool_used_bytes: 40,
            quarantined_bytes: 10,
            transient_ring_bytes: 200,
            transient_ring_used_bytes: 50,
            staging_bytes: 300,
            glyph_atlas_bytes: 400,
            image_atlas_bytes: 500,
            tile_atlas_bytes: 600,
            bc7_atlas_bytes: 700,
            external_texture_bytes: 800,
            custom_viewport_bytes: 900,
            backdrop_blur_bytes: 1000,
            video_surface_bytes: 1100,
            swapchain_bytes: 1200,
        };
        let cats = GpuVramInventorySnapshot::category_bytes_from_ledger(&ledger);
        let sum: u64 = cats.iter().sum();
        assert_eq!(sum, ledger.total_tracked_bytes());
        assert_eq!(cats[VramCategory::GlyphAtlas.index()], 400);
        assert_eq!(cats[VramCategory::Staging.index()], 300);
        assert_eq!(cats[VramCategory::Swapchain.index()], 1200);
    }

    #[test]
    fn readback_request_payload_flags_and_uv_bounds() {
        let mut req = TextureReadbackRequest::full(ReadbackTextureSource::ExternalSlot(48), 64, 32);
        req.src_x = 16;
        req.src_y = 8;
        req.source_width = 128;
        req.source_height = 64;
        req.channel_mask = ImageChannelMask::Red;
        req.disable_alpha = true;
        req.rotate_ccw90 = true;

        let flags = req.payload_flags();
        assert_eq!(flags & crate::data::IMAGE_CHANNEL_MASK, 1);
        assert_ne!(flags & crate::data::IMAGE_FLAG_DISABLE_ALPHA, 0);
        assert_ne!(flags & crate::data::IMAGE_FLAG_ROTATE_CCW90, 0);
        assert_ne!(flags & IMAGE_FLAG_LINEAR_SOURCE, 0);

        let (uv0, uv1) = req.uv_bounds();
        assert!((uv0[0] - 0.125).abs() < 1e-6);
        assert!((uv0[1] - 0.125).abs() < 1e-6);
        assert!((uv1[0] - 0.625).abs() < 1e-6);
        assert!((uv1[1] - 0.625).abs() < 1e-6);
    }

    #[test]
    fn vram_format_single_channel_r8_matches_only_single_channel_variants() {
        for matched in [
            "R8",
            "R8_UNORM",
            "R8_SRGB",
            "R8_SNORM",
            "R8_UINT",
            "r8_unorm",
            "  R8_UNORM  ",
            "VK_FORMAT_R8_UNORM",
            "R8_UNORM (x2)",
        ] {
            assert!(
                vram_format_is_single_channel_r8(matched),
                "expected single-channel R8 for {matched:?}"
            );
        }

        for rejected in [
            "",
            "R8_",
            "R8G8",
            "R8G8_UNORM",
            "R8G8B8_UNORM",
            "R8G8B8A8_UNORM",
            "R8G8B8A8_SRGB",
            "B8G8R8A8_UNORM",
            "R16_UNORM",
            "R32_SFLOAT",
            "BC7_UNORM_BLOCK",
            "RGBA8 + Nv12 (2 planes)",
        ] {
            assert!(
                !vram_format_is_single_channel_r8(rejected),
                "expected non-R8 for {rejected:?}"
            );
        }
    }

    #[test]
    fn vram_format_needs_linear_source_truth_table() {
        for linear in [
            "R8",
            "R8_UNORM",
            "R8_SRGB",
            "VK_FORMAT_R8_UNORM",
            "R16G16B16A16_SFLOAT",
            "R32_SFLOAT",
            "R16_SFLOAT",
            "B10G11R11_UFLOAT_PACK32",
            "R8G8B8A8_SRGB",
            "B8G8R8A8_SRGB",
            "B8G8R8A8_SRGB (x3)",
            "BC7_SRGB_BLOCK",
            "r16g16b16a16_sfloat",
        ] {
            assert!(
                vram_format_needs_linear_source(linear),
                "expected linear_source=true for {linear:?}"
            );
        }

        for srgb_encoded_unorm_or_non_texture in [
            "",
            "R8G8B8A8_UNORM",
            "B8G8R8A8_UNORM",
            "BC7_UNORM_BLOCK",
            "R8G8_UNORM",
            "RGBA8 + Nv12 (2 planes)",
            "RGBA8 + TYPE_4 + ReversedZ",
            "StorageBuffer (TLSF)",
            "HostVisible Transfer",
        ] {
            assert!(
                !vram_format_needs_linear_source(srgb_encoded_unorm_or_non_texture),
                "expected linear_source=false for {srgb_encoded_unorm_or_non_texture:?}"
            );
        }
    }

    #[test]
    fn vram_format_helpers_handle_multibyte_utf8_without_panic() {
        let zh_fmt = "\u{4E2D}\u{6587}\u{683C}\u{5F0F}\u{7EB9}\u{7406}";
        let emoji_fmt = "\u{1F3A8}\u{1F680}\u{7EB9}\u{7406}";
        let vk_zh = "VK_FORMAT_\u{4E2D}\u{6587}";
        let zh_srgb = "\u{4E2D}_SRGB";
        let emoji_r8 = "\u{1F680}R8_UNORM";
        let r8_zh = "R8_\u{4E2D}\u{6587}";
        let zh_srgb_block = "\u{7EB9}\u{7406}_SRGB_BLOCK";
        for fmt in [
            zh_fmt,
            emoji_fmt,
            vk_zh,
            zh_srgb,
            emoji_r8,
            r8_zh,
            zh_srgb_block,
        ] {
            let _ = vram_format_is_single_channel_r8(fmt);
            let _ = vram_format_needs_linear_source(fmt);
        }
        assert!(vram_format_is_single_channel_r8(r8_zh));
        assert!(vram_format_needs_linear_source(r8_zh));
        assert!(vram_format_needs_linear_source(zh_srgb));
        assert!(vram_format_needs_linear_source(zh_srgb_block));
        assert!(!vram_format_is_single_channel_r8(zh_fmt));
        assert!(!vram_format_needs_linear_source(emoji_fmt));
    }

    #[test]
    fn uncategorized_delta_bytes_subtracts_pipeline_internal_bytes() {
        assert_eq!(
            compute_uncategorized_delta_bytes(100 << 20, 40 << 20, 7 << 20),
            53 << 20
        );
        assert_eq!(compute_uncategorized_delta_bytes(47, 40, 7), 0);
        assert_eq!(compute_uncategorized_delta_bytes(30, 40, 7), 0);
        assert_eq!(compute_uncategorized_delta_bytes(100, u64::MAX, 10), 0);
    }

    #[test]
    fn aggregate_vram_inventory_snapshots_merges_multi_window_ledgers() {
        assert_eq!(aggregate_vram_inventory_snapshots(&[]), None);

        let main_ledger = GpuMemoryLedger {
            persistent_pool_bytes: 2 << 20,
            persistent_pool_used_bytes: 1 << 20,
            quarantined_bytes: 0,
            transient_ring_bytes: 512 << 10,
            transient_ring_used_bytes: 64 << 10,
            staging_bytes: 1 << 20,
            glyph_atlas_bytes: 4 << 20,
            image_atlas_bytes: 8 << 20,
            tile_atlas_bytes: 0,
            bc7_atlas_bytes: 0,
            external_texture_bytes: 2 << 20,
            custom_viewport_bytes: 0,
            backdrop_blur_bytes: 2 << 20,
            video_surface_bytes: 0,
            swapchain_bytes: 16 << 20,
        };
        let main_internal = 7 << 20;
        let shared_slack = 4 << 20;
        let driver_usage = 80 << 20;
        let driver_budget = 4096 << 20;
        let main_snap = GpuVramInventorySnapshot {
            ledger: main_ledger,
            category_bytes: GpuVramInventorySnapshot::category_bytes_from_ledger(&main_ledger),
            pipeline_internal_bytes: main_internal,
            staging_breakdown: VramStagingBreakdown {
                core_staging_bytes: 512 << 10,
                atlas_staging_bytes: 512 << 10,
                ..VramStagingBreakdown::default()
            },
            budget: VramBudgetSummary {
                tracked_total_bytes: main_ledger.total_tracked_bytes(),
                pipeline_internal_bytes: main_internal,
                suballocator_slack_bytes: shared_slack,
                driver_usage_bytes: Some(driver_usage),
                driver_budget_bytes: Some(driver_budget),
                uncategorized_delta_bytes: Some(
                    driver_usage.saturating_sub(main_ledger.total_tracked_bytes()),
                ),
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::Available,
            },
            transient_ring: TransientRingInventoryInfo {
                slot_capacity_bytes: 256 << 10,
                frames_in_flight: 2,
                frame_used_bytes: 64 << 10,
                high_water_bytes: 128 << 10,
                overflows: 1,
            },
            resources: Vec::new(),
        };

        let Some(single) = aggregate_vram_inventory_snapshots(&[&main_snap]) else {
            panic!("single snapshot aggregation should return Some");
        };
        assert_eq!(
            single.budget.uncategorized_delta_bytes,
            Some(driver_usage - main_ledger.total_tracked_bytes() - main_internal - shared_slack)
        );

        let devtools_ledger = GpuMemoryLedger {
            persistent_pool_bytes: 2 << 20,
            persistent_pool_used_bytes: 256 << 10,
            quarantined_bytes: 0,
            transient_ring_bytes: 512 << 10,
            transient_ring_used_bytes: 32 << 10,
            staging_bytes: 512 << 10,
            glyph_atlas_bytes: 4 << 20,
            image_atlas_bytes: 0,
            tile_atlas_bytes: 0,
            bc7_atlas_bytes: 0,
            external_texture_bytes: 1 << 20,
            custom_viewport_bytes: 0,
            backdrop_blur_bytes: 0,
            video_surface_bytes: 0,
            swapchain_bytes: 8 << 20,
        };
        let devtools_internal = 5 << 20;
        let devtools_snap = GpuVramInventorySnapshot {
            ledger: devtools_ledger,
            category_bytes: GpuVramInventorySnapshot::category_bytes_from_ledger(&devtools_ledger),
            pipeline_internal_bytes: devtools_internal,
            staging_breakdown: VramStagingBreakdown {
                core_staging_bytes: 256 << 10,
                atlas_staging_bytes: 256 << 10,
                ..VramStagingBreakdown::default()
            },
            budget: VramBudgetSummary {
                tracked_total_bytes: devtools_ledger.total_tracked_bytes(),
                pipeline_internal_bytes: devtools_internal,
                suballocator_slack_bytes: shared_slack,
                driver_usage_bytes: Some(driver_usage),
                driver_budget_bytes: Some(driver_budget),
                uncategorized_delta_bytes: Some(0),
                is_software_rasterizer: false,
                availability: VramBudgetAvailability::Available,
            },
            transient_ring: TransientRingInventoryInfo {
                slot_capacity_bytes: 256 << 10,
                frames_in_flight: 2,
                frame_used_bytes: 32 << 10,
                high_water_bytes: 64 << 10,
                overflows: 0,
            },
            resources: Vec::new(),
        };

        let Some(merged) = aggregate_vram_inventory_snapshots(&[&main_snap, &devtools_snap]) else {
            panic!("multi-window snapshot aggregation should return Some");
        };

        let expected_tracked =
            main_ledger.total_tracked_bytes() + devtools_ledger.total_tracked_bytes();
        let expected_internal = main_internal + devtools_internal;
        assert_eq!(merged.ledger.total_tracked_bytes(), expected_tracked);
        assert_eq!(merged.category_sum(), expected_tracked);
        assert_eq!(merged.pipeline_internal_bytes, expected_internal);
        assert_eq!(merged.budget.tracked_total_bytes, expected_tracked);
        assert_eq!(merged.budget.pipeline_internal_bytes, expected_internal);
        assert_eq!(merged.budget.suballocator_slack_bytes, shared_slack);
        assert_eq!(merged.ledger.swapchain_bytes, 24 << 20);
        assert_eq!(merged.staging_breakdown.total_bytes(), 1536 << 10);
        assert_eq!(merged.transient_ring.slot_capacity_bytes, 512 << 10);
        assert_eq!(merged.transient_ring.frames_in_flight, 2);
        assert_eq!(merged.transient_ring.overflows, 1);
        assert_eq!(merged.budget.driver_usage_bytes, Some(driver_usage));
        assert_eq!(merged.budget.driver_budget_bytes, Some(driver_budget));
        assert_eq!(
            merged.budget.uncategorized_delta_bytes,
            Some(driver_usage - expected_tracked - expected_internal - shared_slack)
        );
    }
}
